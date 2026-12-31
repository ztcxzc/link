# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only

"""Draws the logo for every platform from the outlines below: python tools/make_icons.py

Writes the PC's app.ico and live.ico, Android's icon, the website's icons and documentation/brand/*.svg."""
import math, os, re
from PIL import Image, ImageDraw

os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

# The symbol in a field of 125.6 x 116.8 with its content from (9.1, 11.4) to (116.5, 105.4).
MONITOR = "M99.2 33.3V21.9A10.5 10.5 0 0 0 88.7 11.4H19.6A10.5 10.5 0 0 0 9.1 21.9V70.5A10.5 10.5 0 0 0 19.6 81H43.6C43.2 85.5 42.2 90.6 38.2 90.6H36.9A2.9 2.9 0 0 0 36.9 96.4H67V70.6H19.1A2.5 2.5 0 0 1 16.6 68.1V21.3A2.5 2.5 0 0 1 19.1 18.8H89.1A2.5 2.5 0 0 1 91.6 21.3V33.3Z"
PHONE = "M72.2 50.2V46.7A8.5 8.5 0 0 1 80.7 38.2H108A8.5 8.5 0 0 1 116.5 46.7V96.9A8.5 8.5 0 0 1 108 105.4H80.7A8.5 8.5 0 0 1 72.2 96.9V67.7L78.7 71.5V92.1A2.3 2.3 0 0 0 81 94.4H107.7A2.3 2.3 0 0 0 110 92.1V47.3A2.3 2.3 0 0 0 107.7 45H81A2.3 2.3 0 0 0 78.7 47.3V53.8Z"
# Two dots of radius 8 and the bar of 5.2 between them.
A, B, R, BAR = (54.1, 47.7), (94.2, 71.7), 8.0, 5.2
def link():
    (ax, ay), (bx, by) = A, B
    t = math.atan2(by - ay, bx - ax)
    s = math.asin(BAR / 2 / R)
    p = lambda c, a: f"{c[0] + R * math.cos(a):.2f} {c[1] + R * math.sin(a):.2f}"
    return f"M{p(A, t + s)}A{R} {R} 0 1 1 {p(A, t - s)}L{p(B, t + math.pi + s)}A{R} {R} 0 1 1 {p(B, t + math.pi - s)}Z"
LINK = link()
CENTRE = ((9.1 + 116.5) / 2, (11.4 + 105.4) / 2)
TILE, INK = ("#2A2D35", "#17181C"), ("#FFFFFF", "#CDD3DC")

def flat(d):
    """An outline of M, H, V, L, C, A and Z as points."""
    out, i = [], 0
    t = re.findall(r"[MHVLCAZ]|-?[\d.]+", d)
    x = y = 0.0
    c = ""
    def num(n):
        nonlocal i
        v = [float(k) for k in t[i:i + n]]
        i += n
        return v
    while i < len(t):
        if t[i].isalpha(): c = t[i]; i += 1
        if c == "Z": continue
        if c == "H": x, = num(1)
        elif c == "V": y, = num(1)
        elif c in "ML": x, y = num(2)
        elif c == "C":
            x1, y1, x2, y2, x3, y3 = num(6)
            for k in range(1, 16):
                u = k / 16; w = 1 - u
                out.append((w**3 * x + 3 * w * w * u * x1 + 3 * w * u * u * x2 + u**3 * x3, w**3 * y + 3 * w * w * u * y1 + 3 * w * u * u * y2 + u**3 * y3))
            x, y = x3, y3
        elif c == "A":
            r, _, _, large, sweep, x2, y2 = num(7)
            dx, dy = x2 - x, y2 - y
            h = math.hypot(dx, dy)
            k = math.sqrt(max(0.0, r * r - h * h / 4)) / h * (1 if large == sweep else -1)
            cx, cy = (x + x2) / 2 + dy * k, (y + y2) / 2 - dx * k
            a, b = math.atan2(y - cy, x - cx), math.atan2(y2 - cy, x2 - cx)
            if sweep and b < a: b += 2 * math.pi
            if not sweep and b > a: b -= 2 * math.pi
            out += [(cx + r * math.cos(a + (b - a) * j / 40), cy + r * math.sin(a + (b - a) * j / 40)) for j in range(1, 40)]
            x, y = x2, y2
        out.append((x, y))
    return out

def shade(size, colours):
    a, b = ([int(c[i:i + 2], 16) for i in (1, 3, 5)] for c in colours)
    im = Image.new("RGB", (1, 256))
    im.putdata([tuple(round(p + (q - p) * i / 255) for p, q in zip(a, b)) for i in range(256)])
    return im.resize(size)

def draw(n, live=False, round_=0.24, wide=None, tile=True):
    """The icon at n pixels. `wide` is the share of the width that the symbol takes; small ones get a larger one."""
    s = n * 8
    wide = wide or (0.80 if n <= 24 else 0.74 if n <= 40 else 0.67)
    k = s * wide / 107.4
    at = lambda p: (s / 2 + (p[0] - CENTRE[0]) * k, s / 2 + (p[1] - CENTRE[1]) * k)
    ink = Image.new("L", (s, s), 0)
    for d in (MONITOR, PHONE, LINK): ImageDraw.Draw(ink).polygon([at(p) for p in flat(d)], fill=255)
    back = Image.new("L", (s, s), 0)
    if tile: ImageDraw.Draw(back).rounded_rectangle((0, 0, s - 1, s - 1), s * round_, fill=255)
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    im.paste(shade((s, s), TILE), (0, 0), back)
    im.paste(shade((s, s), INK), (0, 0), ink)
    if live:
        d, r = ImageDraw.Draw(im), s * (0.24 if n <= 24 else 0.19)
        d.ellipse((s - 2 * r, 0, s - 1, 2 * r), fill="#3DC47E", outline=TILE[1], width=round(r / 4))
    return im.resize((n, n), Image.LANCZOS)

def ico(path, live, sizes=(16, 20, 24, 28, 32, 40, 48, 64, 256)):
    ims = [draw(n, live) for n in sizes]
    ims[-1].save(path, sizes=[(n, n) for n in sizes], append_images=ims[:-1])

def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    open(path, "w", encoding="utf8", newline="\n").write(text)

NOTE = "<!-- Written by tools/make_icons.py -->\n"
SPDX = "<!-- SPDX-FileCopyrightText: 2027 ztcxzc -->\n<!-- SPDX-License-Identifier: GPL-3.0-only -->\n"
paths = lambda colour: "".join(f'<path fill="{colour}" d="{d}"/>' for d in (MONITOR, PHONE, LINK))
def svg_symbol(colour): return f'{SPDX}{NOTE}<svg xmlns="http://www.w3.org/2000/svg" viewBox="9.1 11.4 107.4 94">{paths(colour)}</svg>\n'
def svg_tile():
    k = 512 * 0.67 / 107.4
    stops = lambda i, c: f'<linearGradient id="{i}" x1="0" y1="0" x2="0" y2="1"><stop stop-color="{c[0]}"/><stop offset="1" stop-color="{c[1]}"/></linearGradient>'
    ink = f'<linearGradient id="i" gradientUnits="userSpaceOnUse" x1="0" y1="11.4" x2="0" y2="105.4"><stop stop-color="{INK[0]}"/><stop offset="1" stop-color="{INK[1]}"/></linearGradient>'
    return f'{SPDX}{NOTE}<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><defs>{stops("t", TILE)}{ink}</defs><rect width="512" height="512" rx="123" fill="url(#t)"/><g transform="translate({256 - CENTRE[0] * k:.3f} {256 - CENTRE[1] * k:.3f}) scale({k:.4f})">{paths("url(#i)")}</g></svg>\n'
def vector(size, field, k, colour="#FFFFFF", gradient=False):
    move = f'android:scaleX="{k:.4f}" android:scaleY="{k:.4f}" android:translateX="{field / 2 - CENTRE[0] * k:.3f}" android:translateY="{field / 2 - CENTRE[1] * k:.3f}"'
    if gradient:
        fill = f'<aapt:attr name="android:fillColor"><gradient android:type="linear" android:startX="0" android:startY="11.4" android:endX="0" android:endY="105.4" android:startColor="{INK[0]}" android:endColor="{INK[1]}" /></aapt:attr>'
        body = "".join(f'        <path android:pathData="{d}">{fill}</path>\n' for d in (MONITOR, PHONE, LINK))
    else: body = "".join(f'        <path android:pathData="{d}" android:fillColor="{colour}" />\n' for d in (MONITOR, PHONE, LINK))
    ns = ' xmlns:aapt="http://schemas.android.com/aapt"' if gradient else ""
    return f'{NOTE}<vector xmlns:android="http://schemas.android.com/apk/res/android"{ns} android:width="{size}dp" android:height="{size}dp" android:viewportWidth="{field}" android:viewportHeight="{field}">\n    <group {move}>\n{body}    </group>\n</vector>\n'

if __name__ == "__main__":
    ico("windows-host/res/app.ico", False)
    ico("windows-host/res/live.ico", True)
    res = "android-client/app/src/main/res/drawable"
    # Android shows the middle 72 of 108 and may cut that to a circle of 66.
    write(f"{res}/ic_front.xml", vector(108, 108, 50 / 107.4, gradient=True))
    write(f"{res}/ic_mono.xml", vector(108, 108, 50 / 107.4))
    write(f"{res}/ic_back.xml", f'{NOTE}<shape xmlns:android="http://schemas.android.com/apk/res/android">\n    <gradient android:angle="270" android:startColor="{TILE[0]}" android:endColor="{TILE[1]}" />\n</shape>\n')
    for folder in ("documentation/brand", "website/assets"): write(f"{folder}/icon.svg", svg_tile())
    write("documentation/brand/symbol-dark.svg", svg_symbol("#121316"))
    write("documentation/brand/symbol-light.svg", svg_symbol("#FFFFFF"))
    draw(512).save("documentation/brand/icon-512.png", optimize=True)
    draw(180, round_=0).convert("RGB").save("website/assets/apple-touch-icon.png", optimize=True)
    ico("website/favicon.ico", False, (16, 32, 48))
