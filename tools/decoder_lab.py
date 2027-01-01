# SPDX-FileCopyrightText: 2027 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
"""Times the decoder of a connected Android device, with 8 and 10 bits, several sizes and data rates.

    python tools/decoder_lab.py ADB-SERIAL RESULT.jsonl [REPEAT]

Close LAN Remote on the device first, both would share the decoder. Clips come from this PC's AMD encoder in the settings
for games, see examples/encoder_lab. They are decoded at 120 per second into a surface nobody looks at, in turns.
"""
import json, os, re, struct, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LAB = os.path.join(ROOT, "target", "trace", "release", "examples", "encoder_lab.exe")
SDK = os.environ.get("ANDROID_HOME") or os.path.join(os.environ["LOCALAPPDATA"], "Android", "Sdk")
ADB, WORK, THERE = os.path.join(SDK, "platform-tools", "adb.exe"), os.path.join(tempfile.gettempdir(), "decoder_lab"), "/data/local/tmp/decoder_lab"
HEVC, AVC = ("c2.qti.hevc.decoder.low_latency", "video/hevc"), ("c2.qti.avc.decoder.low_latency", "video/avc")
TEN = ["bits=10", "HevcProfile=2", "HevcColorBitDepth=10"]
CLIPS = {
    "hevc-8bit-80": (HEVC, 2560, 1600, 80, []), "hevc-10bit-80": (HEVC, 2560, 1600, 80, TEN),
    "hevc-8bit-40": (HEVC, 2560, 1600, 40, []), "hevc-8bit-150": (HEVC, 2560, 1600, 150, []), "hevc-10bit-150": (HEVC, 2560, 1600, 150, TEN),
    "hevc-1920-80": (HEVC, 1920, 1200, 80, ["path=compute", "to=1920x1200"]), "hevc-1600-80": (HEVC, 1600, 1000, 80, ["path=compute", "to=1600x1000"]),
    "h264-80": (AVC, 2560, 1600, 80, ["codec=h264"]),
}


def cut(b, avc):
    """One picture per slice, with the headers before it."""
    at = [m.start() for m in re.finditer(rb"\x00?\x00\x00\x01", b)] + [len(b)]
    out, head = [], b""
    for a, e in zip(at, at[1:]):
        kind = b[b.index(b"\1", a) + 1]
        head += b[a:e]
        if (kind & 31) in (1, 5) if avc else (kind >> 1 & 63) < 32: out.append(head); head = b""
    return out


def main():
    serial, result, repeat = sys.argv[1], sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else "3"
    os.makedirs(WORK, exist_ok=True)
    adb = lambda *a: subprocess.run([ADB, "-s", serial, *a], check=True, capture_output=True, text=True).stdout
    tool = os.path.join(WORK, "decoder_lab")
    ndk = os.path.join(SDK, "ndk", "28.2.13676358", "toolchains", "llvm", "prebuilt", "windows-x86_64", "bin", "clang++.exe")
    subprocess.run([ndk, "--target=aarch64-linux-android29", "-std=c++20", "-O2", "-static-libstdc++", os.path.join(ROOT, "tools", "decoder_lab.cpp"), "-o", tool, "-lmediandk", "-lnativewindow"], check=True)
    adb("shell", "mkdir", "-p", THERE)
    adb("push", tool, THERE)
    words = []
    for name, ((decoder, mime), w, h, mbps, extra) in CLIPS.items():
        raw, clip = os.path.join(WORK, name + ".raw"), os.path.join(WORK, name + ".bin")
        if not os.path.exists(clip):
            subprocess.run([LAB, "run", "scene=2", "frames=240", f"mbps={mbps}", *extra, f"out={raw}"], check=True, capture_output=True)
            with open(raw, "rb") as f: pictures = cut(f.read(), mime == AVC[1])
            assert len(pictures) == 240, (name, len(pictures))
            with open(clip, "wb") as f:
                for p in pictures: f.write(struct.pack("<I", len(p)) + p)
            os.remove(raw)
        adb("push", clip, THERE)
        words += [decoder, mime, str(w), str(h), f"{THERE}/{name}.bin"]
    adb("shell", "chmod", "755", THERE + "/decoder_lab")
    # On its own, because a wireless connection may break meanwhile. The display stays on: without it the chip saves power.
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    adb("shell", f"cd {THERE}; rm -f done; (setsid sh -c './decoder_lab {repeat} 120 {' '.join(words)} > out 2> err; touch done' > /dev/null 2>&1 &)")
    end, text = time.time() + 60 + int(repeat) * len(CLIPS) * 5, ""
    while time.time() < end:
        time.sleep(5)
        try:
            adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
            text = adb("shell", f"cat {THERE}/out; ls {THERE}")
        except subprocess.CalledProcessError: subprocess.run([ADB, "connect", serial], capture_output=True)
        if "\ndone" in text: break
    rows = [json.loads(l) for l in text.splitlines() if l.startswith("{")]
    if "\ndone" not in text: print("The device was gone before the end. What it did until then:")
    with open(result, "a", newline="\n") as f:
        for r in rows: f.write(json.dumps(r) + "\n")
    subprocess.run([ADB, "-s", serial, "shell", "rm", "-r", THERE], capture_output=True)
    for name in CLIPS:
        print(f"{name:16}", "  ".join(r.get("error") or "{p50:5}/{p95:5}/{p99:5}".format(**r["decode_us"]) + f" ({r['pictures']})" for r in rows if r.get("clip") == name))


if __name__ == "__main__": main()
