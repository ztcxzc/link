# SPDX-FileCopyrightText: 2027 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
"""Makes the short clips with which the Android app measures its decoders, see android-client/native/src/trial.rs.

    python tools/clips.py

Eight pictures of a drawn scene in fast motion per format, encoded like a game. File: for each picture its length
(4 bytes, little endian) and its data. 1920x1072 suits every decoder for 1080p, and AMD's AV1 encoder, which wants
steps of 64x16. Build examples/encoder_lab first, see tools/encoder_lab.py.
"""
import os, struct, subprocess, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LAB = os.path.join(ROOT, "target", "trace", "release", "examples", "encoder_lab.exe")
TO = os.path.join(ROOT, "android-client", "app", "src", "main", "assets", "clips")


def nals(b):
    at = [i for i in range(len(b) - 3) if b[i] == 0 and b[i + 1] == 0 and b[i + 2] == 1]
    at = [i - 1 if i and b[i - 1] == 0 else i for i in at]
    return [b[a:e] for a, e in zip(at, at[1:] + [len(b)])]


def pictures(codec, b):
    """Cuts a stream into pictures."""
    out = []
    if codec == "av1":
        i = 0
        while i < len(b):
            kind, n, shift, j = b[i] >> 3 & 15, 0, 0, i + 1 + (b[i] >> 2 & 1)
            while True:
                n |= (b[j] & 127) << shift
                shift, j = shift + 7, j + 1
                if not b[j - 1] & 128: break
            if kind == 2 or not out: out.append(b"")
            out[-1] += b[i:j + n]
            i = j + n
        return out
    drawn = True
    for n in nals(b):
        h = n[n.index(1) + 1]
        kind = h >> 1 & 63 if codec == "hevc" else h & 31
        slice = kind < 32 if codec == "hevc" else kind in (1, 5)
        if drawn and not slice or not out: out.append(b""); drawn = False
        drawn = drawn or slice
        out[-1] += n
    return out


os.makedirs(TO, exist_ok=True)
for codec in ("hevc", "av1", "h264"):
    f = os.path.join(tempfile.mkdtemp(), codec)
    subprocess.run([LAB, "run", f"codec={codec}", "scene=3", "size=1920x1072", "fps=120", "mbps=60", "frames=8", f"out={f}"], check=True, capture_output=True)
    p = pictures(codec, open(f, "rb").read())
    assert len(p) == 8, (codec, len(p))
    with open(os.path.join(TO, codec + ".bin"), "wb") as o:
        for x in p: o.write(struct.pack("<I", len(x)) + x)
    print(codec, [len(x) for x in p])
