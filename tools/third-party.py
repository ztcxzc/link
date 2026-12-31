# SPDX-FileCopyrightText: 2027 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only

"""Lists the libraries that are really part of the two apps, with their licenses.

    python tools/third-party.py            rewrites the tables in THIRD-PARTY.md and the licenses each app carries
    python tools/third-party.py --check    only says whether they are up to date

The licenses are in windows-host/res/licenses.txt and android-client/app/src/main/assets/licenses.txt. Both apps show
them, so the form matters: a line of RULE, name and version, "License: ", "By: ", "Source: ", RULE, then the text.

Needs cargo and Gradle, and the internet for descriptions that are not in Gradle's cache.
"""
import glob, html, json, os, re, shutil, subprocess, sys, urllib.request
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PERMISSIVE = {"MIT", "Apache-2.0", "BSD-3-Clause", "ISC", "Unlicense", "Unicode-3.0"}
RULE = "=" * 100
APACHE = "Apache License 2.0"

def read(path):
    return open(os.path.join(ROOT, path), encoding="utf8", errors="replace").read().replace("\r\n", "\n").strip("\n\f")

def entry(name, license, by, source, text):
    return "\n".join([RULE, name, f"License: {license}", f"By: {by}", f"Source: {source}", RULE, "", text.strip("\n"), ""])

def short(text):
    """Points to the one full copy of the Apache License instead of repeating it."""
    whole = r"[ \t]*Apache License\s+Version 2\.0, January 2004.*?END OF TERMS AND CONDITIONS(?:\s+APPENDIX: How to apply.*?limitations under the License\.)?"
    return re.sub(whole, f'[The {APACHE}, in full under "{APACHE}"]', text, flags=re.S)

def metadata(target):
    r = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target], cwd=ROOT, capture_output=True, check=True)
    return json.loads(r.stdout)

def walk(target, root):
    """Two sets of package ids: what ends up in the app, and what only helps to build it."""
    m = metadata(target)
    packages = {p["id"]: p for p in m["packages"]}
    nodes = {n["id"]: n for n in m["resolve"]["nodes"]}
    macro = lambda i: any("proc-macro" in t["kind"] for t in packages[i]["targets"])
    linked, build = set(), set()
    def visit(i, inside):
        seen = linked if inside else build
        if i in seen: return
        seen.add(i)
        for d in nodes[i]["deps"]:
            for k in {k["kind"] for k in d["dep_kinds"]}:
                if k == "dev": continue
                visit(d["pkg"], inside and k is None and not macro(d["pkg"]))
    visit(next(i for i in m["workspace_members"] if packages[i]["name"] == root), True)
    own = set(m["workspace_members"])
    return packages, linked - own, build - linked - own

def texts(p):
    """Every license file of a package, also of what it has taken in from others."""
    folder, found = os.path.dirname(p["manifest_path"]), []
    for where, _, names in sorted(os.walk(folder)):
        for n in sorted(names):
            if re.match(r"(LICEN[SC]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)", n, re.I) and not n.endswith((".rs", ".py")):
                path = os.path.join(where, n)
                found.append((os.path.relpath(path, folder).replace("\\", "/"), read(path)))
    return found

def holder(p):
    """Who the package names as its authors, or the first copyright notice in it."""
    if p["name"] == "ring": return "Brian Smith, The BoringSSL Authors and others" # names nobody, and has many notices
    if p["authors"]: return ", ".join(a.split(" <")[0] for a in p["authors"])
    for _, t in texts(p):
        for line in t.splitlines():
            m = re.match(r"\s*Copyright.*?((?:19|20)\d\d.*)", line, re.I)
            if m and "[yyyy]" not in line: return re.sub(r"^[\d, -]+", "", m[1]).strip(" .").replace("|", "/")
    return "Not named in the package"

def header(p):
    """The license at the start of the source, for packages without a file for it."""
    lines = open(os.path.join(os.path.dirname(p["manifest_path"]), "src", "lib.rs"), encoding="utf8").read().replace("\r\n", "\n")
    m = re.match(r"/\*(.*?)\*/", lines, re.S)
    return re.sub(r"(?m)^ \* ?", "", m[1]).strip() if m and "Permission is hereby granted" in m[1] else None

def spdx(p):
    e = p["license"].replace("/", " OR ")
    unknown = set(re.findall(r"[A-Za-z][\w.-]+", e)) - {"OR", "AND"} - PERMISSIVE
    if unknown: raise SystemExit(f"{p['name']}: check whether {', '.join(sorted(unknown))} may be combined with GPL-3.0-only")
    return e

def pom(g, a, v):
    cached = glob.glob(os.path.expanduser(f"~/.gradle/caches/modules-2/files-2.1/{g}/{a}/{v}/*/*.pom"))
    if cached: return open(cached[0], "rb").read()
    server = "https://dl.google.com/dl/android/maven2" if g.startswith("androidx.") else "https://repo1.maven.org/maven2"
    return urllib.request.urlopen(f"{server}/{g.replace('.', '/')}/{a}/{v}/{a}-{v}.pom", timeout=30).read()

def declared(g, a, v):
    """Names and addresses of the licenses a library declares, or else its parent."""
    root = ET.fromstring(pom(g, a, v))
    names = [e.text for l in root.iter() if l.tag.endswith("}license") for e in l]
    up = next((e for e in root if e.tag.endswith("}parent")), None)
    if names or up is None: return names
    part = {e.tag.split("}")[1]: e.text for e in up}
    return declared(part["groupId"], part["artifactId"], part["version"])

def android():
    """What the release app resolves to, with the license each library declares itself."""
    r = subprocess.run([shutil.which("bash"), "android-client/gradle.sh", "-q", ":app:dependencies", "--configuration", "releaseRuntimeClasspath"], cwd=ROOT, capture_output=True, text=True, check=True)
    found = {}
    for g, a, v, new in re.findall(r"([\w.-]+):([\w.-]+):([\w.-]+)(?: -> ([\w.-]+))?", r.stdout): found[g, a] = new or v
    for (g, a), v in sorted(found.items()):
        if a.endswith("-bom"): continue
        names = declared(g, a, v)
        yield g, a, v, any("apache" in (n or "").lower() for n in names)

def rustc(what):
    return subprocess.run(["rustc", *what], capture_output=True, text=True, check=True).stdout.strip()

def rust_version():
    return rustc(["--version"]).split()[1]

def rust_library():
    """What Rust itself says about its standard library, without the page around it."""
    page = open(os.path.join(rustc(["--print", "sysroot"]), "share/doc/rust/COPYRIGHT-library.html"), encoding="utf8").read()
    page = re.sub(r"<head>.*?</head>|<ul>.*?</ul>", "", page, flags=re.S)
    text = html.unescape(re.sub(r"<[^>]+>", "", page)).replace("\U0001F4E6 ", "Package: ").replace("\r\n", "\n")
    text = "\n".join(l.rstrip() for l in text.splitlines() if l.strip() != "Table of Contents")
    return short(re.sub(r"\n{3,}", "\n\n", text)).strip()

def main():
    win = walk("x86_64-pc-windows-msvc", "lan-remote")
    droid = walk("aarch64-linux-android", "lanremote-android")
    packages = {**win[0], **droid[0]}
    linked = win[1] | droid[1]
    build = (win[2] | droid[2]) - linked
    order = lambda ids: sorted(ids, key=lambda i: (packages[i]["name"], packages[i]["version"]))
    row = lambda i, where: "| [{name}](https://crates.io/crates/{name}/{version}) | {version} | {h} | {l} | {w} |".format(**{k: packages[i][k] for k in ("name", "version")}, h=holder(packages[i]), l=spdx(packages[i]), w=where)
    table = ["| Crate | Version | Authors | License | In |", "|---|---|---|---|---|"]
    table += [row(i, " and ".join(n for n, s in (("PC", win[1]), ("Android", droid[1])) if i in s)) for i in order(linked)]
    table += ["", "Only used while building, and not part of the apps: " + ", ".join(f"{packages[i]['name']} {packages[i]['version']} ({spdx(packages[i])})" for i in order(build)) + "."]

    groups = {}
    for g, a, v, apache in android():
        if not apache: raise SystemExit(f"{g}:{a}:{v} does not declare the Apache License; look at it")
        groups.setdefault((g, v), []).append(a)
    libs = ["| Group | Version | Libraries |", "|---|---|---|"] + [f"| {g} | {v} | {', '.join(a)} |" for (g, v), a in sorted(groups.items())]

    def crates(ids):
        for i in order(ids):
            p = packages[i]
            found = texts(p)
            if not found and not header(p) and "Apache-2.0" not in spdx(p): raise SystemExit(f"{p['name']} comes without a license text")
            body = "\n\n".join(f"--- {n} ---\n\n{short(t)}" for n, t in found) or header(p) or f'The package contains no license file. Used under the {APACHE}, in full under "{APACHE}".'
            yield entry(f"{p['name']} {p['version']}", spdx(p), holder(p), p["repository"], body)
    apache = next(t for i in order(linked) for n, t in texts(packages[i]) if n == "LICENSE-APACHE" and "APPENDIX" in t)
    unicode = next(t for i in build for n, t in texts(packages[i]) if n == "LICENSE-UNICODE")
    third = lambda path: read("windows-host/third_party/" + path)
    ofl = lambda name: read(f"documentation/design/OFL-{name}.txt")
    common = lambda: [
        entry(f"Rust standard library {rust_version()}", "(MIT OR Apache-2.0) AND others, see below", "The Rust Project contributors", "https://github.com/rust-lang/rust", rust_library() + "\n\n--- Unicode data in the library ---\n\n" + unicode),
        entry(APACHE, "Apache-2.0", "The Apache Software Foundation", "https://www.apache.org/licenses/LICENSE-2.0", apache)]
    ours = entry("LAN Remote", "GPL-3.0-only", "ztcxzc and the LAN Remote contributors", "https://github.com/ztcxzc/link",
        read("COPYRIGHT").split("LICENSE NOTICE\n")[1].split("This notice covers")[0].strip() + "\n\nEverything listed after this entry is the work of others, under its own license.\n\n\n" + read("LICENSE"))
    windows = [ours,
        entry("AMD AMF headers 1.5.3", "MIT", "Advanced Micro Devices, Inc.", "https://github.com/GPUOpen-LibrariesAndSDKs/AMF", third("amf/LICENSE.txt")),
        entry("AMD ADLX headers 2.0.0.125", "MIT", "Advanced Micro Devices, Inc.", "https://github.com/GPUOpen-LibrariesAndSDKs/ADLX", third("adlx/LICENSE.txt")),
        entry("Barlow 1.408 (font)", "OFL-1.1", "The Barlow Project Authors", "https://github.com/jpt/barlow", ofl("Barlow")),
        entry("IBM Plex Mono 2.3 (font)", "OFL-1.1", "IBM Corp.", "https://github.com/IBM/plex", ofl("IBMPlexMono")),
        *crates(win[1]), *common()]
    phone = [ours,
        entry("Lucide and Feather icons", "ISC AND MIT", "Lucide Icons and Contributors, Cole Bemis", "https://github.com/lucide-icons/lucide", "Some of the icons in this app are theirs, partly changed.\n\n" + read("documentation/licenses/Lucide-and-Feather.txt")),
        entry("Schibsted Grotesk 1.100 (font)", "OFL-1.1", "The Schibsted-Grotesk Project Authors", "https://github.com/schibsted/schibsted-grotesk", ofl("SchibstedGrotesk"))]
    makers = {"androidx": ("The Android Open Source Project", "https://github.com/androidx/androidx"), "org.jetbrains": ("JetBrains s.r.o. and contributors", "https://github.com/JetBrains"),
        "com.google": ("The Guava Authors", "https://github.com/google/guava"), "org.jspecify": ("The JSpecify Authors", "https://github.com/jspecify/jspecify")}
    for (g, v), a in sorted(groups.items()):
        by, source = next(m for k, m in makers.items() if g.startswith(k))
        kotlin = g == "org.jetbrains.kotlin"
        body = "Contains: " + ", ".join(a) + f'\n\nUnder the {APACHE}, in full under "{APACHE}".' + ("\n\nParts of it come from others, with these notices:\n\n" + read("documentation/licenses/Kotlin.txt") if kotlin else "")
        phone.append(entry(f"{g} {v}", "Apache-2.0 AND BSD-3-Clause AND BSL-1.0" if kotlin else "Apache-2.0", by, source, body))
    phone += [*crates(droid[1]), *common()]

    changed = []
    def put(path, new):
        path = os.path.join(ROOT, path)
        old = open(path, encoding="utf8").read() if os.path.exists(path) else ""
        if old != new:
            changed.append(path)
            if "--check" not in sys.argv: os.makedirs(os.path.dirname(path), exist_ok=True); open(path, "w", encoding="utf8", newline="\n").write(new)
    page = open(os.path.join(ROOT, "THIRD-PARTY.md"), encoding="utf8").read()
    for name, lines in (("crates", table), ("android", libs)):
        page, n = re.subn(rf"(<!-- {name} -->\n).*?(<!-- /{name} -->)", lambda m: m[1] + "\n".join(lines) + "\n" + m[2], page, flags=re.S)
        if n != 1: raise SystemExit(f"THIRD-PARTY.md has no place for {name}")
    put("THIRD-PARTY.md", page)
    put("windows-host/res/licenses.txt", "\n".join(windows))
    put("android-client/app/src/main/assets/licenses.txt", "\n".join(phone))
    print(f"{len(linked)} crates in the apps, {len(build)} for building, {sum(map(len, groups.values()))} Android libraries.", "Changed: " + ", ".join(map(os.path.basename, changed)) if changed else "Up to date.")
    if changed and "--check" in sys.argv: raise SystemExit(1)

main()
