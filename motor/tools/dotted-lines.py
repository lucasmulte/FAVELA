#!/usr/bin/env python3
"""FAVELA: how broken the thin wires against the sky are, in anchored pictures.

    python tools/dotted-lines.py <picture.png> [...] [--box x0,y0,x1,y1]

The box (in 3840x2160 pixels; the built-in one is the wires of varanda_210,
left of the lamp's post excluded) holds near-level dark wires on a bright sky.
For each column what the wires darken is summed over the rows; a whole wire
darkens every column about alike, a dotted one in turns. `broken` is the
deviation of that sum from its own slow mean, as a share of the mean (0: whole),
over steps of up to `--span` pixels. Compare only pictures of one size, camera
and scene. Needs numpy and Pillow.
"""
import argparse

import numpy as np
from PIL import Image

p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("pictures", nargs="+")
p.add_argument("--box", default="135,820,315,870")
p.add_argument("--span", type=int, default=36)
a = p.parse_args()
box = tuple(int(v) for v in a.box.split(","))
for path in a.pictures:
    with Image.open(path) as picture:
        w, h = picture.size
        g = np.asarray(picture.convert("L").crop((box[0] * w // 3840, box[1] * h // 2160, box[2] * w // 3840, box[3] * h // 2160)), float)
    dark = np.maximum(np.quantile(g, 0.9, axis=0, keepdims=True) - g, 0).sum(axis=0)
    pad = a.span // 2
    slow = np.convolve(np.pad(dark, pad, mode="reflect"), np.ones(2 * pad + 1) / (2 * pad + 1), "valid")
    print(f"{path}: broken {np.std(dark - slow) / max(np.mean(dark), 1e-6):.3f} (darkened {np.mean(dark):.0f})")
