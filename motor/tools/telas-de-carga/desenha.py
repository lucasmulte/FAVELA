"""Draws FAVELA's own loading pictures (crates/larp-gpu/src/splash/telas/*.png): three original scenes,
made here from shapes alone (no photograph, no font, no game's picture). Run it again to make the same files.

    python tools/telas-de-carga/desenha.py crates/larp-gpu/src/splash/telas

Needs Pillow. GPL-3.0-or-later, as this repository."""
import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

W, H = 2560, 1440
S = 2  # drawn twice as large, then reduced: smooth edges


def sky(stops):
    """A vertical gradient through `stops` (height 0 to 1, colour)."""
    column = Image.new("RGB", (1, H * S))
    for y in range(H * S):
        v = y / (H * S - 1)
        for (a, ca), (b, cb) in zip(stops, stops[1:]):
            if v <= b:
                t = (v - a) / max(b - a, 1e-6)
                column.putpixel((0, y), tuple(round(p + (q - p) * t) for p, q in zip(ca, cb)))
                break
    return column.resize((W * S, H * S))


def glow(img, x, y, r, colour, most):
    """A soft light round (`x`, `y`)."""
    small = Image.new("L", (W // 4, H // 4), 0)
    d = ImageDraw.Draw(small)
    for k in range(40, 0, -1):
        q = r * k / 40 / 4
        d.ellipse([x / 4 - q, y / 4 - q, x / 4 + q, y / 4 + q], fill=round(most * (1 - k / 40) ** 2))
    mask = small.filter(ImageFilter.GaussianBlur(6)).resize(img.size, Image.BICUBIC)
    img.paste(Image.new("RGB", img.size, colour), (0, 0), mask)


def p(*xy):
    return [(x * S, y * S) for x, y in xy]


def box(d, x0, y0, x1, y1, fill):
    d.rectangle([x0 * S, y0 * S, x1 * S, y1 * S], fill=fill)


def ridge(d, base, high, step, seed, fill, foot=None):
    """Hills far away: a smooth line of sines, down to `foot` (none: the picture's)."""
    foot = H if foot is None else foot
    r = random.Random(seed)
    waves = [(r.uniform(0.6, 1.4) * f, r.uniform(0, 6.28), 1 / f) for f in (1, 2.3, 4.1)]
    top = [(x, base - high * (0.5 + 0.5 * sum(a * math.sin(x / step * f + o) for f, o, a in waves) / 1.7)) for x in range(0, W + 9, 8)]
    d.polygon(p((0, foot), *top, (W, foot)), fill=fill)


def mix(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def house(d, r, x, y, w, h, wall, dark, light, lit):
    """A house of the hill: its wall, the side in shade, windows, and what stands on the roof."""
    box(d, x, y, x + w, y + h, wall)
    box(d, x + w * 0.72, y, x + w, y + h, mix(wall, dark, 0.45))
    box(d, x - 3, y - 5, x + w + 3, y, mix(wall, dark, 0.6))
    ww, wh = max(7, w * 0.13), max(9, h * 0.22)
    for row in range(max(1, int(h // (wh * 2.1)))):
        for col in range(max(1, int(w * 0.66 // (ww * 2.2)))):
            wx, wy = x + ww * 0.8 + col * ww * 2.2, y + wh * 0.6 + row * wh * 2.1
            if wy + wh < y + h - 3:
                box(d, wx, wy, wx + ww, wy + wh, light if r.random() < lit else mix(wall, dark, 0.8))
    roof = r.random()
    ink = mix(wall, dark, 0.75)
    if roof < 0.28:  # a water tank
        tw, th = w * 0.3, h * 0.2
        tx = x + w * r.uniform(0.1, 0.5)
        box(d, tx, y - 5 - th, tx + tw, y - 5, mix(dark, (52, 84, 128), 0.55))
        box(d, tx - 2, y - 8 - th, tx + tw + 2, y - 4 - th, mix(dark, (70, 104, 150), 0.6))
    elif roof < 0.46:  # an aerial
        ax = x + w * r.uniform(0.2, 0.8)
        d.line(p((ax, y - 5), (ax, y - 5 - h * 0.42)), fill=ink, width=2 * S)
        for k in range(3):
            q = y - 8 - h * (0.22 + 0.08 * k)
            d.line(p((ax - 9 + 2 * k, q), (ax + 9 - 2 * k, q)), fill=ink, width=2 * S)
    elif roof < 0.6:  # clothes on a line
        ya = y - 5 - h * 0.18
        d.line(p((x + 4, y - 5), (x + 4, ya), (x + w - 4, ya), (x + w - 4, y - 5)), fill=ink, width=S)
        for k in range(4):
            cx = x + 10 + (w - 26) * k / 4
            box(d, cx, ya, cx + w * 0.12, ya + h * 0.11, mix(r.choice([(214, 115, 124), (243, 165, 108), (169, 215, 181), (199, 180, 178)]), dark, 0.45))


def hill(d, r, line, size, walls, dark, light, lit, depth):
    """Houses one over the other down a hill whose top is `line(x)`, the farthest first."""
    rows = []
    y = 0.0
    while y < depth:
        rows.append(y)
        y += size * 0.62
    for n, down in enumerate(rows):
        t = n / max(len(rows) - 1, 1)
        x = -size + r.uniform(0, size)
        while x < W + size:
            w = size * r.uniform(0.75, 1.35) * (0.8 + 0.5 * t)
            h = size * r.uniform(0.8, 1.45) * (0.8 + 0.5 * t)
            top = line(x + w / 2) + down + r.uniform(-size * 0.18, size * 0.18)
            if top < H + size:
                house(d, r, x, top, w, h + size, mix(r.choice(walls), dark, 0.18 + 0.30 * r.random()), dark, light, lit)
            x += w * r.uniform(0.86, 1.02)


def foot(img, dark, start=0.70, most=235):
    """Darker toward the foot, where the words go."""
    mask = Image.new("L", (1, H * S))
    for y in range(H * S):
        t = max(0.0, (y / (H * S) - start) / (1 - start))
        mask.putpixel((0, y), round(most * min(1.0, t) ** 1.4))
    img.paste(Image.new("RGB", img.size, dark), (0, 0), mask.resize(img.size))


def palm(d, x, y, high, lean, ink, r):
    top = (x + lean, y - high)
    trunk = []
    for k in range(13):
        t = k / 12
        trunk.append((x + lean * t * t, y - high * t, 13 - 7 * t))
    d.polygon(p(*[(a - w, b) for a, b, w in trunk], *[(a + w, b) for a, b, w in reversed(trunk)]), fill=ink)
    for k in range(11):
        a = math.pi * (0.02 + 0.96 * k / 10) + r.uniform(-0.08, 0.08)
        reach, up = high * r.uniform(0.34, 0.44), high * 0.16
        spine = [(top[0] + math.cos(a) * reach * t, top[1] - math.sin(a) * up * 2.2 * t + high * 0.34 * t * t) for t in [q / 14 for q in range(15)]]
        d.line(p(*spine), fill=ink, width=4 * S)
        for q in range(2, 15):
            (sx, sy), t = spine[q], q / 14
            leaf = high * 0.10 * (1 - 0.55 * t)
            side = math.copysign(1, math.cos(a)) * leaf * 0.5
            d.polygon(p((sx - 3, sy), (sx + 4, sy), (sx + side, sy + leaf)), fill=ink)


def entardecer():
    """The hill at sunset, over the bay."""
    r = random.Random(7)
    img = sky([(0, (43, 24, 66)), (0.30, (122, 47, 98)), (0.52, (226, 104, 84)), (0.66, (250, 178, 108)), (1, (250, 190, 120))])
    glow(img, 760, 800, 1000, (255, 196, 128), 170)
    d = ImageDraw.Draw(img)
    d.ellipse([(760 - 84) * S, (790 - 84) * S, (760 + 84) * S, (790 + 84) * S], fill=(255, 226, 168))
    for k in range(9):  # long flat clouds
        cy, cx, cw = 250 + 52 * k, r.uniform(0, W), r.uniform(260, 620)
        for q in range(3):
            o = r.uniform(-90, 90)
            d.rounded_rectangle([(cx + o - cw * (1 - q * 0.22)) * S, (cy + q * 9) * S, (cx + o + cw * (1 - q * 0.22)) * S, (cy + q * 9 + 8) * S], 4 * S, fill=mix((168, 66, 100), (255, 170, 120), k / 9))
    box(d, 0, 890, W, H, (196, 92, 92))
    for k in range(46):  # the sun on the water
        y = 896 + k * 7
        w = 70 + k * 5 + r.uniform(-30, 30)
        d.rounded_rectangle([(760 - w + r.uniform(-24, 24)) * S, y * S, (760 + w) * S, (y + 3) * S], S, fill=(255, 200, 140))
    ridge(d, 905, 120, 520, 3, (142, 60, 98), 905)
    # Two tall rocks over the bay.
    for cx, w, h, c in [(1280, 190, 330, (104, 44, 88)), (1480, 260, 190, (92, 40, 84))]:
        d.polygon(p(*[(cx + w * math.sin(a), 910 - h * max(0.0, math.cos(a)) ** 0.62) for a in [(-90 + 3 * q) * math.pi / 180 for q in range(61)]]), fill=c)
    walls = [(206, 108, 84), (226, 150, 92), (178, 84, 104), (132, 96, 122), (214, 178, 136), (120, 128, 128)]
    hill(d, r, lambda x: 1010 - 620 * (1 / (1 + math.exp(-(x - 1900) / 300))), 92, walls, (44, 20, 52), (255, 214, 138), 0.30, 900)
    foot(img, (21, 15, 28), 0.66, 215)
    return img


def noite():
    """The hill at night, its windows lit, the cable car over it."""
    r = random.Random(21)
    img = sky([(0, (9, 10, 28)), (0.45, (28, 24, 62)), (0.75, (74, 40, 86)), (1, (96, 50, 88))])
    glow(img, 2010, 300, 620, (150, 150, 214), 120)
    d = ImageDraw.Draw(img)
    for _ in range(420):
        x, y, q = r.uniform(0, W), r.uniform(0, 760) ** 1.0, r.choice([1, 1, 1, 2])
        d.ellipse([x * S, y * S, x * S + q * S, y * S + q * S], fill=mix((90, 90, 140), (240, 236, 255), r.random()))
    d.ellipse([(2010 - 70) * S, 230 * S, (2010 + 70) * S, 370 * S], fill=(238, 232, 246))
    for cx, cy, q in [(1988, 284, 13), (2032, 318, 18), (2022, 268, 8), (1984, 332, 9)]:
        d.ellipse([(cx - q) * S, (cy - q) * S, (cx + q) * S, (cy + q) * S], fill=(214, 206, 230))
    ridge(d, 900, 210, 430, 9, (34, 24, 58))
    walls = [(96, 62, 92), (74, 58, 104), (112, 74, 88), (64, 66, 104), (88, 84, 112)]
    hill(d, r, lambda x: 1080 - 520 * math.exp(-((x - 620) / 720) ** 2) - 250 * math.exp(-((x - 2350) / 420) ** 2), 84, walls, (15, 11, 30), (255, 206, 124), 0.52, 900)
    # The cable and its cabins, from the top of one hill to the other.
    a, b = (640, 470), (2360, 720)
    for o in (0, 16):
        d.line(p(*[(a[0] + (b[0] - a[0]) * t, a[1] + o + (b[1] - a[1]) * t + 150 * 4 * t * (1 - t) * 0.5) for t in [k / 60 for k in range(61)]]), fill=(20, 15, 36), width=3 * S)
    for t in (0.30, 0.62):
        x, y = a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t + 300 * t * (1 - t)
        d.line(p((x, y), (x, y + 34)), fill=(20, 15, 36), width=4 * S)
        d.rounded_rectangle([(x - 42) * S, (y + 34) * S, (x + 42) * S, (y + 92) * S], 12 * S, fill=(214, 92, 88))
        for k in range(3):
            box(d, x - 33 + 23 * k, y + 44, x - 33 + 23 * k + 18, y + 66, (255, 222, 150))
    foot(img, (12, 10, 22), 0.66, 215)
    return img


def litoral():
    """The coast road at first light, between palms."""
    r = random.Random(40)
    img = sky([(0, (38, 58, 106)), (0.30, (112, 98, 148)), (0.50, (238, 148, 128)), (0.60, (255, 206, 150)), (1, (255, 206, 150))])
    glow(img, 1500, 800, 860, (255, 224, 170), 180)
    d = ImageDraw.Draw(img)
    d.ellipse([(1500 - 60) * S, 758 * S, (1500 + 60) * S, 878 * S], fill=(255, 240, 200))
    box(d, 0, 840, W, H, (74, 122, 150))
    for k in range(60):
        y = 846 + k * 5
        for _ in range(4):
            x, w = r.uniform(0, W), r.uniform(40, 200) * (0.4 + k / 60)
            d.rounded_rectangle([(x - w) * S, y * S, (x + w) * S, (y + 2) * S], S, fill=mix((120, 160, 176), (255, 214, 170), max(0.0, 1 - abs(x - 1500) / 620)))
    ridge(d, 842, 90, 380, 5, (112, 96, 138), 842)
    # The land, the road going to the point under the sun, its line.
    d.polygon(p((0, 905), (700, 862), (1330, 842), (1420, 842), (1980, 1120), (W, 1330), (W, H), (0, H)), fill=(64, 52, 84))
    d.polygon(p((1338, 846), (1368, 846), (1860, H), (560, H)), fill=(46, 40, 62))
    for k in range(9):
        t0, t1 = (k / 9) ** 1.9, ((k + 0.45) / 9) ** 1.9
        at = lambda t, o: (1353 + (1210 - 1353) * t + o * (1 + 22 * t), 846 + (H - 846) * t)
        d.polygon(p(at(t0, -0.5), at(t0, 0.5), at(t1, 0.5), at(t1, -0.5)), fill=(255, 206, 146))
    # Beach houses on the land side.
    walls = [(226, 150, 92), (178, 84, 104), (132, 96, 122), (214, 178, 136)]
    for k in range(9):
        w = 120 + 40 * r.random()
        house(d, r, -20 + k * 92, 800 + 14 * math.sin(k) - (9 - k) * 9, w * 0.8, 120, mix(r.choice(walls), (44, 30, 62), 0.35), (44, 30, 62), (255, 214, 138), 0.4)
    for t, side in [(0.05, 1), (0.10, -1), (0.17, 1), (0.28, -1), (0.42, 1), (0.60, -1)]:
        y = 846 + (H - 846) * t
        half = 15 + 635 * t
        x = 1353 - 143 * t + side * (half + 40 + 160 * t)
        palm(d, x, y, 130 + 1150 * t, side * -(20 + 120 * t), mix((70, 54, 92), (24, 20, 38), min(1, t * 2)), r)
    foot(img, (18, 16, 30), 0.70, 205)
    return img


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for name, scene in [("entardecer", entardecer), ("noite", noite), ("litoral", litoral)]:
        img = scene().resize((W, H), Image.LANCZOS)
        # (Few colours, without noise: a small file; the splash draws it at any size.)
        img = img.quantize(256, method=Image.MEDIANCUT, dither=Image.Dither.FLOYDSTEINBERG) if "--paleta" in sys.argv else img
        path = out / f"{name}.png"
        img.save(path, optimize=True)
        print(path, path.stat().st_size)


main()
