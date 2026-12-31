"""Lists the libraries that are really part of the two apps, with their licenses.

    python tools/third-party.py            rewrites the tables in THIRD-PARTY.md and documentation/licenses/libraries.txt
    python tools/third-party.py --check    only says whether they are up to date

Needs cargo and Gradle, and the internet for descriptions that are not in Gradle's cache.
"""
import glob, json, os, re, shutil, subprocess, sys, urllib.request
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PERMISSIVE = {"MIT", "Apache-2.0", "BSD-3-Clause", "ISC", "Unlicense", "Unicode-3.0"}
RULE = "=" * 100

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
    folder = os.path.dirname(p["manifest_path"])
    names = [n for n in sorted(os.listdir(folder)) if re.match(r"(LICEN[SC]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)", n, re.I) and os.path.isfile(os.path.join(folder, n))]
    return [(n, open(os.path.join(folder, n), encoding="utf8", errors="replace").read().replace("\r\n", "\n").strip()) for n in names]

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

    out = ["LICENSES OF THE RUST LIBRARIES IN LAN REMOTE", "", "Written by tools/third-party.py from the libraries' own files. THIRD-PARTY.md lists everything else.", ""]
    apache = None
    for i in order(linked):
        p = packages[i]
        out += [RULE, f"{p['name']} {p['version']}", f"License: {spdx(p)}", f"Source: {p['repository']}", RULE, ""]
        found = texts(p)
        if not found:
            if not header(p) and "Apache-2.0" not in spdx(p): raise SystemExit(f"{p['name']} comes without a license text")
            out += [header(p) or f"By {holder(p)}. The package contains no license file. Used under the Apache License 2.0, at the end of this file.", ""]
        for n, t in found:
            if "Apache License" in t and "TERMS AND CONDITIONS" in t:
                if len(t) > 9000 and apache is None: apache = t
                extra = t.split("limitations under the License.")[-1].strip()
                out += [f"[{n}: the Apache License 2.0, at the end of this file]", ""] + ([extra, ""] if extra and len(extra) < 4000 else [])
            else: out += [t, ""]
    out += [RULE, "Apache License 2.0", RULE, "", apache, ""]

    changed = []
    def put(path, new):
        path = os.path.join(ROOT, path)
        old = open(path, encoding="utf8").read() if os.path.exists(path) else ""
        if old != new:
            changed.append(path)
            if "--check" not in sys.argv: open(path, "w", encoding="utf8", newline="\n").write(new)
    page = open(os.path.join(ROOT, "THIRD-PARTY.md"), encoding="utf8").read()
    for name, lines in (("crates", table), ("android", libs)):
        page, n = re.subn(rf"(<!-- {name} -->\n).*?(<!-- /{name} -->)", lambda m: m[1] + "\n".join(lines) + "\n" + m[2], page, flags=re.S)
        if n != 1: raise SystemExit(f"THIRD-PARTY.md has no place for {name}")
    put("THIRD-PARTY.md", page)
    put("documentation/licenses/libraries.txt", "\n".join(out))
    print(f"{len(linked)} crates in the apps, {len(build)} for building, {sum(map(len, groups.values()))} Android libraries.", "Changed: " + ", ".join(map(os.path.basename, changed)) if changed else "Up to date.")
    if changed and "--check" in sys.argv: raise SystemExit(1)

main()
