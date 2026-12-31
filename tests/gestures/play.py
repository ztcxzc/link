# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only

"""Plays touches, mouse and keyboard on the tablet, as devices plugged into it would.

play.py [--adb PATH] command ...   Positions are pixels of the tablet held sideways (2560x1600).
  tap FINGERS X Y            slide FINGERS X1 Y1 X2 Y2 MS      pinch X Y FROM TO MS
  mouse DX DY                click left|right|middle|back|forward     wheel NOTCHES [horizontal: hwheel]
  key NAME[+NAME...]         text LETTERS                       sleep MS
Uses Android's own `uinput` tool; nothing is installed.
"""
import json, os, subprocess, sys

W, H = 2560, 1600
EV_KEY, EV_REL, EV_ABS = 1, 2, 3
KEYS = dict(zip("1234567890", range(2, 12))) | dict(zip("qwertyuiop", range(16, 26))) | dict(zip("asdfghjkl", range(30, 39))) | dict(zip("zxcvbnm", range(44, 51)))
KEYS |= {"esc": 1, "-": 12, "=": 13, "backspace": 14, "tab": 15, "enter": 28, "ctrl": 29, ";": 39, "'": 40, "shift": 42, "\\": 43, ",": 51, ".": 52, "/": 53,
         "alt": 56, " ": 57, "space": 57, "f1": 59, "f2": 60, "f5": 63, "home": 102, "up": 103, "pageup": 104, "left": 105, "right": 106, "end": 107, "down": 108, "pagedown": 109, "delete": 111, "win": 125}
SHIFTED = dict(zip("!@#$%^&*()_+:\"<>?", "1234567890-=;',./"))
BUTTONS = {"left": 272, "right": 273, "middle": 274, "back": 275, "forward": 276}
TOUCH, MOUSE, BOARD = 1, 2, 3
out = []
used = []

def register(id, name, setup, absolute=()):
    out.append({"id": id, "command": "register", "name": name, "vid": 0x18d1, "pid": 0xabc0 + id, "bus": "usb",
                "configuration": [{"type": t, "data": d} for t, d in setup],
                "abs_info": [{"code": c, "info": {"value": 0, "minimum": 0, "maximum": m, "fuzz": 0, "flat": 0, "resolution": 0}} for c, m in absolute]})
def put(id, *events): out.append({"id": id, "command": "inject", "events": [v for e in (*events, (0, 0, 0)) for v in e]})
def wait(ms):
    # Every device keeps its own time, so all of them wait together.
    for id in used: out.append({"id": id, "command": "delay", "duration": int(ms)})
def at(x, y):
    # The panel counts from the tablet's upright position.
    return (EV_ABS, 53, int(H - 1 - y)), (EV_ABS, 54, int(x))

def fingers(a, b, ms):
    for i, (x, y) in enumerate(a):
        put(TOUCH, (EV_ABS, 47, i), (EV_ABS, 57, i + 1), *at(x, y), *([(EV_KEY, 330, 1)] if i == 0 else []))
    steps = max(1, ms // 8)
    for k in range(1, steps + 1):
        wait(8)
        if a != b: put(TOUCH, *[e for i, (p, q) in enumerate(zip(a, b)) for e in ((EV_ABS, 47, i), *at(p[0] + (q[0] - p[0]) * k / steps, p[1] + (q[1] - p[1]) * k / steps))])
    for i in range(len(a)): put(TOUCH, (EV_ABS, 47, i), (EV_ABS, 57, -1), *([(EV_KEY, 330, 0)] if i == len(a) - 1 else []))
def row(n, x, y): return [(x + i * 160, y) for i in range(n)]
def press(names):
    for n in names: put(BOARD, (EV_KEY, KEYS[n], 1))
    wait(15)
    for n in reversed(names): put(BOARD, (EV_KEY, KEYS[n], 0))
    wait(15)

def main(a):
    adb = os.path.expandvars(r"%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe")
    if a[:1] == ["--adb"]: adb = a[1]; a = a[2:]
    words = set(a)
    if words & {"tap", "slide", "pinch"}:
        register(TOUCH, "Test touchscreen", [(100, [EV_KEY, EV_ABS]), (101, [330]), (103, [47, 53, 54, 57]), (110, [1])], [(47, 9), (53, H - 1), (54, W - 1), (57, 65535)])
    if words & {"mouse", "click", "wheel", "hwheel"}: register(MOUSE, "Test mouse", [(100, [EV_KEY, EV_REL]), (101, list(BUTTONS.values())), (102, [0, 1, 6, 8])])
    if words & {"key", "text"}: register(BOARD, "Test keyboard", [(100, [EV_KEY]), (101, list(range(1, 128)))])
    used.extend(r["id"] for r in out)
    wait(1500)
    i = 0
    def take(n):
        nonlocal i
        i += n; return a[i - n:i]
    while i < len(a):
        c, = take(1)
        if c == "sleep": wait(take(1)[0])
        elif c == "tap": n, x, y = map(int, take(3)); fingers(row(n, x, y), row(n, x, y), 50)
        elif c == "slide": n, x, y, u, v, ms = map(int, take(6)); fingers(row(n, x, y), row(n, u, v), ms)
        elif c == "pinch": x, y, r, t, ms = map(int, take(5)); fingers([(x - r / 2, y), (x + r / 2, y)], [(x - t / 2, y), (x + t / 2, y)], ms)
        elif c == "mouse": x, y = map(int, take(2)); put(MOUSE, (EV_REL, 0, x), (EV_REL, 1, y))
        elif c == "click": b = BUTTONS[take(1)[0]]; put(MOUSE, (EV_KEY, b, 1)); wait(40); put(MOUSE, (EV_KEY, b, 0))
        elif c in ("wheel", "hwheel"): v, = map(int, take(1)); [(put(MOUSE, (EV_REL, 8 if c == "wheel" else 6, 1 if v > 0 else -1)), wait(20)) for _ in range(abs(v))]
        elif c == "key": press(take(1)[0].split("+"))
        elif c == "text":
            for l in take(1)[0]: press((["shift"] if l.isupper() or l in SHIFTED else []) + [SHIFTED.get(l, l.lower())])
        else: sys.exit(f"unknown command {c}")
    wait(300)
    subprocess.run([adb, "shell", "uinput -"], input="\n".join(map(json.dumps, out)).encode(), check=True)

main(sys.argv[1:])
