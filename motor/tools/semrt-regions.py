#!/usr/bin/env python3
"""FAVELA: light and colour by region, a picture without host ray tracing
against the same anchored camera with it.

    python tools/semrt-regions.py <captures> [--scene varanda_210-01.png]
        [--arms off,A,B] [--reference on] [--profiles high,low] [--csv out.csv]
        [--regions regions.json]

`<captures>/<profile>-<arm>/capturas/<scene>` are the pictures. Each region is
a box in shares of a 3840x2160 picture; its pixels are taken to linear light
(sRGB's curve; the capture's own tone curve is not undone, so a ratio is of the
picture, not of the engine's light) and averaged without its darkest and
brightest tenth. Columns, arm over reference:
  Y      brightness ratio (1: the same)
  Y/sun  the same with the sunlit ground's own ratio taken out (exposure)
  b/r    blue over red, ratio of the two pictures' (under 1: yellower)
  g/m    green over the mean of red and blue, likewise (over 1: greener)
The last line of an arm is its error: the mean over the shaded regions of
|log2 Y| and |log2 b/r| (0: the reference). Needs numpy and Pillow.
"""
import argparse, csv, json, math, os, sys

import numpy as np
from PIL import Image

W, H = 3840, 2160
VARANDA = {  # name: (x0, y0, x1, y1), whether it is judged (in shade)
    "ceu": ((500, 300, 900, 420), False),
    "chao_sol": ((100, 1750, 700, 1900), False),
    "arvore": ((900, 520, 1200, 800), False),
    "viga_perto": ((2260, 230, 2700, 360), True),
    "teto_placas": ((2180, 480, 2600, 600), True),
    "viga_fundo": ((1860, 650, 2560, 690), True),
    "parede_esq": ((2510, 900, 2610, 1300), True),
    "parede_dir": ((2740, 1300, 2900, 1650), True),
    "porta_alto": ((3100, 760, 3350, 900), True),
    "porta_baixo": ((3100, 1250, 3400, 1500), True),
    "chao_sombra": ((1950, 1800, 2450, 1980), True),
    "chao_canto": ((2440, 1300, 2480, 1480), True),
    "poca": ((1250, 1760, 1400, 1950), True),
}


def linear(picture):
    v = np.asarray(picture, dtype=np.float64) / 255.0
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


def mean(picture, box):
    w, h = picture.size
    box = (box[0] * w // W, box[1] * h // H, box[2] * w // W, box[3] * h // H)
    px = linear(picture.crop(box)).reshape(-1, 3)
    y = px @ (0.2126, 0.7152, 0.0722)
    low, high = np.quantile(y, (0.1, 0.9))
    return px[(y >= low) & (y <= high)].mean(axis=0)


def facts(c):
    y = float(c @ (0.2126, 0.7152, 0.0722))
    return y, float(c[2] / max(c[0], 1e-9)), float(2 * c[1] / max(c[0] + c[2], 1e-9))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("captures")
    p.add_argument("--scene", default="varanda_210-01.png")
    p.add_argument("--reference", default="on")
    p.add_argument("--arms", default="off")
    p.add_argument("--profiles", default="extreme,ultra,high,medium,low,minimo,xbox360")
    p.add_argument("--regions", help='JSON: {"name": [[x0, y0, x1, y1], judged], ...} in 3840x2160 pixels')
    p.add_argument("--csv")
    a = p.parse_args()
    regions = json.load(open(a.regions, encoding="utf-8")) if a.regions else VARANDA
    if "varanda_210" not in a.scene and not a.regions:
        sys.exit("the boxes built in are of varanda_210: give --regions for another scene")
    rows = []
    for profile in a.profiles.split(","):
        def picture(arm):
            path = os.path.join(a.captures, f"{profile}-{arm}", "capturas", a.scene)
            return Image.open(path).convert("RGB") if os.path.isfile(path) else None
        ref = picture(a.reference)
        if ref is None:
            print(f"{profile}: no reference picture")
            continue
        ref = {n: facts(mean(ref, b)) for n, (b, _) in regions.items()}
        for arm in a.arms.split(","):
            shot = picture(arm)
            if shot is None:
                print(f"{profile}-{arm}: no picture")
                continue
            got = {n: facts(mean(shot, b)) for n, (b, _) in regions.items()}
            sun = got["chao_sol"][0] / ref["chao_sol"][0] if "chao_sol" in regions else 1.0
            print(f"\n{profile}: {arm} / {a.reference}\n{'region':<13}{'Y':>7}{'Y/sun':>7}{'b/r':>7}{'g/m':>7}")
            ey, ec = [], []
            for n, (_, judged) in regions.items():
                y, br, gm = (got[n][i] / max(ref[n][i], 1e-9) for i in range(3))
                print(f"{n:<13}{y:>7.2f}{y / sun:>7.2f}{br:>7.2f}{gm:>7.2f}")
                rows.append([profile, arm, n, f"{y:.4f}", f"{y / sun:.4f}", f"{br:.4f}", f"{gm:.4f}", int(judged)])
                if judged:
                    ey.append(abs(math.log2(max(y, 1e-6))))
                    ec.append(abs(math.log2(max(br, 1e-6))))
            print(f"error: brightness {np.mean(ey):.3f} stops, colour {np.mean(ec):.3f} stops")
            rows.append([profile, arm, "ERROR", f"{np.mean(ey):.4f}", "", f"{np.mean(ec):.4f}", "", 1])
    if a.csv:
        with open(a.csv, "w", newline="", encoding="utf-8") as f:
            csv.writer(f).writerows([["profile", "arm", "region", "Y", "Y_sun", "b_r", "g_m", "judged"], *rows])


if __name__ == "__main__":
    main()
