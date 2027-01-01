# SPDX-FileCopyrightText: 2027 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
"""Runs series with windows-host/examples/encoder_lab and scores the pictures.

    python tools/encoder_lab.py quality RESULT.jsonl "codec=hevc mbps=50,80 scene=1-5" "codec=av1 ..." ...
    python tools/encoder_lab.py time    RESULT.jsonl "codec=hevc HevcQualityPreset=5,10" ...   [--load] [--repeat N]
    python tools/encoder_lab.py show    RESULT.jsonl

A comma tries several values, a - a range of numbers. Scores: VMAF (model vmaf_4k_v0.6.1), SSIM and PSNR of the brightness, from ffmpeg,
over every picture (VMAF: every third), and CAMBI for visible steps in smooth areas (0 is none).
With LAB_BITS=10 everything is compared with an original of 10 bits. Smaller videos are enlarged like a display does it (bilinear). All scenes are drawn ones, see examples/encoder_lab/scenes.hlsl.
Build first: cargo build --release -p lan-remote --features lan-remote/trace --example encoder_lab --target-dir target/trace
"""
import collections, itertools, json, os, re, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LAB = os.path.join(ROOT, "target", "trace", "release", "examples", "encoder_lab.exe")
WORK = os.path.join(tempfile.gettempdir(), "encoder_lab")
SCENES = ["desktop", "turning", "running", "cuts", "night", "detail"]
SIZE, FRAMES = os.environ.get("LAB_SIZE", "2560x1600"), int(os.environ.get("LAB_FRAMES", 72))
TEN = os.environ.get("LAB_BITS") == "10"


def each(spec):
    """All combinations a line stands for."""
    options = []
    for word in spec.split():
        k, v = word.split("=", 1)
        values = []
        for part in v.split(","):
            m = None if k == "lose" else re.fullmatch(r"(\d+)-(\d+)", part)
            values += [str(n) for n in range(int(m[1]), int(m[2]) + 1)] if m else [part]
        options.append([f"{k}={x}" for x in values])
    return [list(c) for c in itertools.product(*options)]


def lab(args):
    out = subprocess.run([LAB, "run", f"size={SIZE}", *args], capture_output=True, text=True).stdout.strip()
    return json.loads(out.splitlines()[-1]) if out else {"error": "no answer", "extra": " ".join(args)}


def reference(scene, fps):
    path = os.path.join(WORK, f"s{scene}-{SIZE}-{fps}-{FRAMES}.{'p010' if TEN else 'nv12'}")
    want = eval(SIZE.replace("x", "*")) * 3 // 2 * FRAMES * (2 if TEN else 1)
    if not os.path.exists(path) or os.path.getsize(path) != want:
        subprocess.run([LAB, "reference", path, f"scene={scene}", f"size={SIZE}", f"fps={fps}", f"frames={FRAMES}", f"bits={10 if TEN else 8}"], check=True)
    return path


def score(job):
    n, args = job
    get = lambda k, d: next((a.split("=")[1] for a in args if a.startswith(k + "=")), d)
    codec, scene, fps = get("codec", "hevc"), get("scene", "2"), get("fps", "120")
    video = os.path.join(WORK, f"{os.getpid()}-{n}." + {"hevc": "hevc", "h264": "h264", "av1": "obu"}[codec])
    log = f"{os.getpid()}-{n}.json"
    r = lab([*args, f"frames={FRAMES}", f"out={video}"])
    if "error" not in r:
        # Pictures left out on purpose are left out of the original too.
        gap = get("lose", None)
        skip = f"select=not(between(n\\,{gap.split('-')[0]}\\,{gap.split('-')[1]}))," if gap else ""
        dots = "yuv420p10le" if TEN else "yuv420p"
        graph = f"[0:v]scale={SIZE.replace('x', ':')}:flags=bilinear,settb=1/1000,setpts=N*10,format={dots}[a];[1:v]{skip}settb=1/1000,setpts=N*10,format={dots}[b];[a][b]libvmaf=model=version=vmaf_4k_v0.6.1:n_threads=5:n_subsample={1 if gap else 3}:feature=name=psnr|name=float_ssim|name=cambi:log_fmt=json:log_path={log}"
        p = subprocess.run(["ffmpeg", "-v", "error", "-i", video, "-f", "rawvideo", "-pix_fmt", "p010le" if TEN else "nv12", "-s", SIZE, "-i", reference(scene, fps), "-lavfi", graph, "-f", "null", "-"], capture_output=True, text=True, cwd=WORK)
        try:
            with open(os.path.join(WORK, log)) as f: d = json.load(f)
            if gap:
                at = [x["metrics"]["psnr_y"] for x in d["frames"]]
                a = int(gap.split("-")[0])
                if len(at) < a + 13: raise ValueError(f"only {len(at)} pictures came out of the decoder")
                r.update(psnr_before=round(sum(at[a - 6:a]) / 6, 2), psnr_first=round(at[a], 2), psnr_after=round(sum(at[a + 1:a + 13]) / 12, 2))
            v = sorted(x["metrics"]["vmaf"] for x in d["frames"][1:])
            m = d["pooled_metrics"]
            r.update(vmaf=round(sum(v) / len(v), 2), vmaf_p5=round(v[len(v) // 20], 2), psnr=round(m["psnr_y"]["mean"], 2), ssim=round(m["float_ssim"]["mean"], 4), cambi=round(m["cambi"]["mean"], 2))
        except (OSError, KeyError, ValueError) as e: r["error"] = f"{e!r} {p.stderr[-200:]}"
    for f in (video, os.path.join(WORK, log)):
        if os.path.exists(f): os.remove(f)
    return r


def in_session():
    """Whether somebody is using this PC through LAN Remote, which shares the encoder with these tests."""
    out = subprocess.run(["netstat", "-n", "-p", "TCP"], capture_output=True, text=True).stdout
    return any(":52712 " in l and "ESTABLISHED" in l and "127.0.0.1" not in l for l in out.splitlines())


def write(path, rows):
    with open(path, "a", newline="\n") as f:
        for r in rows: f.write(json.dumps(r) + "\n")


def show(rows):
    for r in rows:
        if "error" in r: print(f"{r.get('codec', '?'):5}{r.get('extra', '')}: {r['error']}"); continue
        e, b = r["encode_us"], r["bytes"]
        line = f"{r['codec']:5}{SCENES[r['scene']]:8}{r['size']:>10}@{r['fps']:<4}{r['mbps']:4.0f}/{r['real_mbps']:5.1f} Mbps  "
        line += f"vmaf {r['vmaf']:5.1f} (5 %: {r['vmaf_p5']:5.1f}) ssim {r['ssim']:.4f} psnr {r['psnr']:5.2f} steps {r.get('cambi', 0):5.2f} {r.get('bits', 8)} bit {r.get('to', '')}" if "vmaf" in r else f"encode {e['p50']:5}/{e['p95']:5}/{e['p99']:5}/{e['max']:5} us"
        if "psnr_first" in r: line += f"  psnr before {r['psnr_before']} first {r['psnr_first']} then {r['psnr_after']}, first picture {r['after_loss_bytes']} bytes"
        print(line + f"  bytes {b['p50']:6}/{b['max']:6} start {r['key_bytes']:6} {'load ' if r.get('load') else ''}{'SESSION ' if r.get('session') else ''}{r.get('path', '')} {'class ' + r['gpu'] if r.get('gpu') else ''} {'priority ' + r['priority'] if r.get('priority') else ''} {r['extra']}")


def main():
    mode, path, *specs = sys.argv[1:]
    if mode == "show": return show([json.loads(l) for l in open(path)])
    load, repeat = "--load" in specs, 1
    if "--repeat" in specs: i = specs.index("--repeat"); repeat = int(specs[i + 1]); del specs[i:i + 2]
    jobs = [c for s in specs if s != "--load" for c in each(s)]
    os.makedirs(WORK, exist_ok=True)
    began = time.time()
    if mode == "quality":
        for s, f in sorted({(next((a[6:] for a in j if a.startswith("scene=")), "2"), next((a[4:] for a in j if a.startswith("fps=")), "120")) for j in jobs}): reference(s, f)
        # Scores do not depend on time, so several may run at once.
        with ThreadPoolExecutor(3) as pool: rows = list(pool.map(score, enumerate(jobs)))
    else:
        rows = []
        # Alternating instead of one after the other, so that a warmer chip does not favour anybody.
        for _ in range(repeat):
            for j in jobs:
                burn = subprocess.Popen([LAB, "burn", "60"], stdout=subprocess.DEVNULL) if load else None
                if burn: time.sleep(1.5)
                try: r = lab([*j, "paced", f"frames={os.environ.get('LAB_TIME', 360)}"])
                finally:
                    if burn: burn.kill(); burn.wait()
                r.update(load=load, session=in_session())
                rows.append(r)
    write(path, rows)
    show(rows)
    print(f"{len(rows)} runs in {time.time() - began:.0f} s", file=sys.stderr)


if __name__ == "__main__": main()
