# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only

"""Draws app.ico and live.ico. Run once after changing the design: python make_icons.py"""
from PIL import Image, ImageDraw

def draw(n, live):
    k = 8
    s = n * k
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    big = n >= 40
    if big:
        d.rounded_rectangle((0, 0, s - 1, s - 1), s * 0.16, fill="#1B1E20", outline="#30353A", width=max(1, s // 64))
    u = s / 24
    m = 1.0 if not big else 0.72
    p = lambda x, y: (s / 2 + (x - 12) * u * m, s / 2 + (y - 12) * u * m)
    w = round(max(1.35 * k, 1.7 * u * m))
    d.rounded_rectangle((*p(2, 4), *p(22, 17)), 1.6 * u * m, outline="#E6E8E9", width=w)
    d.line((*p(8, 21), *p(16, 21)), fill="#E6E8E9", width=w)
    d.line((*p(12, 17), *p(12, 21)), fill="#E6E8E9", width=w)
    if live:
        d.ellipse((*p(13, 11), *p(24, 22)), fill="#6FB58A", outline="#141617", width=max(1, w // 2))
    else:
        d.polygon([p(9, 7), p(15.4, 10.8), p(12.4, 11.5), p(11, 14)], fill="#7DB3D9")
    return im.resize((n, n), Image.LANCZOS)

for name, live in (("app", False), ("live", True)):
    sizes = [16, 20, 24, 28, 32, 40, 48, 64, 256]
    ims = [draw(n, live) for n in sizes]
    ims[-1].save(f"{name}.ico", sizes=[(n, n) for n in sizes], append_images=ims[:-1])
