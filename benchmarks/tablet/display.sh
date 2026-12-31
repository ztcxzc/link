#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Decoded -> on screen, from SurfaceFlinger's own present times. Run while a paced decoder job is playing.
# Usage: display.sh <adb serial> <seconds>
# Bench.java passes "decoded at" as each frame's desired present time (column 1); column 2 is the actual present.
export MSYS_NO_PATHCONV=1
adb="${ADB:-$LOCALAPPDATA/Android/Sdk/platform-tools/adb.exe}"
"$adb" -s "$1" shell "end=\$((\$(date +%s)+$2)); while [ \$(date +%s) -lt \$end ]; do
  l=\$(dumpsys SurfaceFlinger --list | grep 'SurfaceView\[dev.lanremote.*(BLAST)' | tail -1); [ -n \"\$l\" ] && dumpsys SurfaceFlinger --latency \"\$l\"; sleep 0.4; done" |
python -I -c '
import sys
rows, period = {}, 0
for l in sys.stdin:
    p = l.split()
    if len(p) == 1: period = int(p[0])
    if len(p) == 3:
        d, a, r = map(int, p)
        if d > 0 and 0 < a < 2**62: rows[d] = a
v = sorted((a - d) / 1e6 for d, a in rows.items())
gaps = sorted(rows.values()); gaps = sorted((b - a) / 1e6 for a, b in zip(gaps, gaps[1:]) if b - a < 200e6)
q = lambda s, p: s[min(len(s) - 1, round(p * (len(s) - 1)))]
if not v: sys.exit("no frames seen")
print(f"display period {period/1e6:.2f} ms, {len(v)} frames shown")
print("decoded -> on screen  min %.2f  p50 %.2f  p95 %.2f  p99 %.2f  max %.2f ms" % tuple(q(v, p) for p in (0, .5, .95, .99, 1)))
print("gap between frames    p50 %.2f  p95 %.2f  p99 %.2f  max %.2f ms" % tuple(q(gaps, p) for p in (.5, .95, .99, 1)))
'
