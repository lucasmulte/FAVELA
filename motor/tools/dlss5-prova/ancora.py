#!/usr/bin/env python3
"""A ancora de tom do DLSS 5 (`LARP_DLSS5_ANCORA`, crates/larp-gpu/src/nr_final.rs) aplicada fora do jogo a pares ja gravados.

  python -I tools/dlss5-prova/ancora.py <pasta da prova> [--pares 1,5,9] [--fotos <pasta>]

Refaz a conta do motor (proxy sRGB, 64 brilhos, um pixel em 8x8) sobre `par-NNNN-antes/depois.bin` em HDR10 e diz, para a ancora 0,
0,5 e 1, quanto a luz de cada faixa muda e quanto da mudanca LOCAL sobra. So numpy; as fotos (metade do tamanho) pedem Pillow.
"""
import argparse
import json
from pathlib import Path

import numpy as np

A709 = np.array([[1.6604910, -0.5876411, -0.0728499], [-0.1245505, 1.1328999, -0.0083494], [-0.0181508, -0.1005789, 1.1187297]], np.float32)
A2020 = np.array([[0.6274039, 0.3292830, 0.0433131], [0.0690973, 0.9195404, 0.0113623], [0.0163914, 0.0880133, 0.8955953]], np.float32)
LUZ = np.array([0.2126, 0.7152, 0.0722], np.float32)
FAIXAS = [(0, 1), (1, 5), (5, 20), (20, 80), (80, 203), (203, 10000)]


def nits(v):
    p = np.power(np.maximum(v, 0), 1 / 78.84375)
    return 10000 * np.power(np.maximum(p - 0.8359375, 0) / (18.8515625 - 18.6875 * p), 1 / 0.1593017578125)


def srgb(x):
    return np.where(x <= 0.0031308, x * 12.92, 1.055 * np.power(np.maximum(x, 1e-9), 1 / 2.4) - 0.055)


def unsrgb(y):
    return np.where(y <= 0.04045, y / 12.92, np.power(np.maximum((y + 0.055) / 1.055, 1e-9), 2.4))


class Curva:
    def __init__(self, j):
        self.branco, self.joelho = j["branco"], j["joelho"]
        self.m = max((max(j["pico"] / self.branco, 1) - self.joelho) / (1 - self.joelho), 1e-3)

    def ida(self, n):
        x, k, m = np.maximum(n @ A709.T / self.branco, 0), self.joelho, self.m
        t = np.minimum(np.maximum(x - k, 0) / (1 - k), m)
        return srgb(np.where(x <= k, x, k + (1 - k) * t * (1 + 1 / m) / (1 + t)))

    def volta(self, p):
        y, k = unsrgb(p), self.joelho
        u = np.maximum(y - k, 0) / (1 - k)
        return np.where(y <= k, y, k + (1 - k) * u / np.maximum(1 + 1 / self.m - u, 1e-6)) * self.branco


def le(arquivo, j):
    v = np.fromfile(arquivo, np.uint32).reshape(j["altura"], j["largura"])
    return np.stack([(v >> s & 1023) for s in (0, 10, 20)], -1).astype(np.float32) / 1023


def ancora(de, para):
    """A mudanca media do modelo em cada brilho, e onde cada pixel esta."""
    muda = (para - de)[4::8, 4::8].reshape(-1, 3)
    b = np.clip(de @ LUZ, 0, 1) * 63
    a = b[4::8, 4::8].ravel()
    baixo = np.minimum(a.astype(int), 62)
    soma = np.zeros((64, 4), np.float64)
    for i, w in ((0, 1 - (a - baixo)), (1, a - baixo)):
        for c, valor in enumerate([w, *(muda[:, k] * w for k in range(3))]):
            soma[:, c] += np.bincount(baixo + i, valor, 64)
    d = np.arange(64)[:, None] - np.arange(64)[None]
    soma = np.where(np.abs(d) <= 6, np.exp(-d * d / 8), 0) @ soma
    media = soma[:, 1:] / np.maximum(soma[:, :1], 1e-3) * (soma[:, :1] / (soma[:, :1] + 1))
    baixo = np.minimum(b.astype(int), 62)
    f = (b - baixo)[..., None]
    return (media[baixo] * (1 - f) + media[baixo + 1] * f).astype(np.float32)


def local(y, lado=64):
    """O logaritmo da luz sem a media de blocos de `lado` pixels."""
    h, w = (s // lado * lado for s in y.shape)
    q = np.log2(y[:h, :w] + 0.05).reshape(h // lado, lado, w // lado, lado)
    return q - q.mean((1, 3), keepdims=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("pasta", type=Path)
    p.add_argument("--pares", default="1,5,9")
    p.add_argument("--fotos", type=Path)
    a = p.parse_args()
    for n in map(int, a.pares.split(",")):
        nome = a.pasta / f"par-{n:04}"
        j = json.loads(nome.with_suffix(".json").read_text(encoding="utf-8"))
        assert j["hdr10"] and j["cor"] == "srgb", "so pares em HDR10 com o proxy sRGB"
        c = Curva(j)
        antes, depois = (nits(le(f"{nome}-{q}.bin", j)) for q in ("antes", "depois"))
        de, para = c.ida(antes), np.clip(c.ida(depois), 0, 1)
        tira = ancora(de, para)
        y0 = antes @ A709.T @ LUZ
        luz = lambda forca: np.maximum(antes + (c.volta(np.clip(para - forca * tira, 0, 1)) - c.volta(de)) @ A2020.T, 0)
        cheio = None
        print(f"par {n}: luz de cada faixa (nits do original), mudanca em %")
        print("  ancora " + "".join(f"{f'{x}-{y}':>10}" for x, y in FAIXAS) + "   R/G/B total   local que sobra")
        for forca in (0, 0.5, 1):
            v = luz(forca)
            y1 = v @ A709.T @ LUZ
            linha = ""
            for x, y in FAIXAS:
                m = (y0 >= x) & (y0 < y)
                linha += f"{(y1[m].mean() / y0[m].mean() - 1) * 100:>10.1f}" if m.sum() > 1000 else f"{'-':>10}"
            muda = (local(np.maximum(y1, 0)) - local(np.maximum(y0, 0))).ravel()
            cheio = muda if cheio is None else cheio
            sobra = float((muda * cheio).sum() / max((cheio * cheio).sum(), 1e-9))
            cor = (v.mean((0, 1)) / antes.mean((0, 1)) - 1) * 100
            print(f"  {forca:<6} {linha}   {cor[0]:+.1f}/{cor[1]:+.1f}/{cor[2]:+.1f}   {sobra:.2f}")
            if a.fotos and forca != 0.5:
                salva(a.fotos / f"par-{n:04}-ancora-{forca}.png", c.ida(v))
        if a.fotos:
            salva(a.fotos / f"par-{n:04}-antes.png", de)


def salva(arquivo, proxy):
    from PIL import Image
    arquivo.parent.mkdir(parents=True, exist_ok=True)
    h, w = (s // 2 * 2 for s in proxy.shape[:2])
    q = proxy[:h, :w].reshape(h // 2, 2, w // 2, 2, 3).mean((1, 3))
    Image.fromarray((np.clip(q, 0, 1) * 255 + 0.5).astype(np.uint8)).save(arquivo)


if __name__ == "__main__":
    main()
