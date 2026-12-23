#!/usr/bin/env python3
"""Writes favela-velocidade-v1.json from the camera path of VIrage's `fast-drive` zone (GPL-3.0,
github.com/VIrage-bench/VIrage, tracks/zones/fast-drive.toml): the same path, at the same speed and
with the same clock (noon, 22 h, noon, 22 h), as four scenes of our own runner.

    python gera-velocidade.py fast-drive.toml favela-velocidade-v1.json

The path has a sample every 0.1 s; the route keeps one every STEP seconds, all equally apart (the
runner's curve holds the speed only between equal steps), and the script refuses to write when the
curve through them leaves the path by more than MOST_M metres or MOST_DEG degrees anywhere.
"""
import json
import math
import re
import sys

STEPS = [1.0, 0.5, 0.2, 0.1]
MOST_M, MOST_DEG = 0.25, 1.0
# seconds of the flight, id, names, hour, what it weighs on
PARTS = [
    (0.0, 30.0, "estrada_dia_a", "Estrada a 180 km/h, dia", "Road at 180 km/h, day", 12),
    (30.0, 60.0, "estrada_noite_a", "Estrada a 180 km/h, noite", "Road at 180 km/h, night", 22),
    (60.0, 90.0, "estrada_dia_b", "Chegando à cidade a 180 km/h, dia", "Into the city at 180 km/h, day", 12),
    # (0.7 s short of the path's end: a whole number of equal steps.)
    (90.0, 171.0, "cidade_noite", "Ruas da cidade a 180 km/h, noite", "City streets at 180 km/h, night", 22),
]


def turn(a, b):
    return (b - a + 540.0) % 360.0 - 180.0


def curve(keys, t):
    """`pose_at` of crates/larp-hle/src/bench/route.rs."""
    n = len(keys)
    i = next((i for i in range(n - 1) if keys[i][0] <= t < keys[i + 1][0]), n - 2)
    a, b = keys[i], keys[i + 1]
    u = (t - a[0]) / (b[0] - a[0])
    p1, p2 = a[1:4], b[1:4]
    p0 = keys[i - 1][1:4] if i > 0 else [2 * p1[c] - p2[c] for c in range(3)]
    p3 = keys[i + 2][1:4] if i + 2 < n else [2 * p2[c] - p1[c] for c in range(3)]
    pos = [0.5 * (2 * p1[c] + (p2[c] - p0[c]) * u + (2 * p0[c] - 5 * p1[c] + 4 * p2[c] - p3[c]) * u * u
                  + (-p0[c] + 3 * p1[c] - 3 * p2[c] + p3[c]) * u ** 3) for c in range(3)]
    return pos, a[5] + turn(a[5], b[5]) * u, a[4] + (b[4] - a[4]) * u


def fit(samples):
    """The keys of one part, the widest step that stays on the path; with the largest errors."""
    for step in STEPS:
        every = round(step * 10)
        keys = samples[::every]
        if keys[-1] is not samples[-1]:
            continue
        off = turned = 0.0
        for s in samples:
            pos, heading, pitch = curve(keys, s[0])
            off = max(off, math.dist(pos, s[1:4]))
            turned = max(turned, abs(turn(heading, s[5])), abs(pitch - s[4]))
        if off <= MOST_M and turned <= MOST_DEG:
            return keys, step, off, turned
    sys.exit("no step keeps to the path")


def main():
    source, out = sys.argv[1:3]
    row = re.compile(r"^\s*\[" + r",\s*".join([r"(-?[\d.]+)"] * 6) + r"\],?\s*$", re.M)
    path = [[float(x) for x in m] for m in row.findall(open(source, encoding="utf-8").read())]
    assert len(path) > 1000 and all(abs(b[0] - a[0] - 0.1) < 1e-6 for a, b in zip(path, path[1:]))
    scenes, total = [], 0.0
    for begin, end, ident, name, name_en, hour in PARTS:
        part = [[round(s[0] - begin, 3), *s[1:]] for s in path if s[0] >= begin - 1e-6 and s[0] <= end + 1e-6]
        keys, step, off, turned = fit(part)
        length = part[-1][0]
        total += length
        metres = sum(math.dist(a[1:4], b[1:4]) for a, b in zip(part, part[1:]))
        print(f"{ident}: {length} s, {metres:.0f} m, {metres / length * 3.6:.0f} km/h, {len(keys)} keys every {step} s, off by {off:.2f} m and {turned:.2f} deg")
        scenes.append({
            "id": ident, "nome": name, "nome_en": name_en, "tipo": "alta_velocidade", "mede": "cpu",
            "duracao_s": length, "assentar_s": 40, "assentar_max_s": 150, "capturas": 0,
            "relogio": {"hora": hour, "minuto": 0}, "clima": "sunny", "chuva": None,
            "densidade": {"veiculos": 1, "veiculos_aleatorios": 1, "estacionados": 1, "pessoas": 1, "pessoas_cenario": 1},
            "camera": {"fov": 60, "foco": "camera+jogador",
                       "chaves": [{"t": k[0], "pos": k[1:4], "rumo": round(k[5] % 360.0, 3), "inclinacao": k[4]} for k in keys]},
            "nota": f"{metres:.0f} m do caminho fast-drive do VIrage, de {begin:g} s a {begin + length:g} s.",
        })
    route = {
        "versao": 1, "rota": "favela-velocidade-v1", "revisao": "1-rc1",
        "nome": f"Benchmark de velocidade: 8,5 km a 180 km/h ({total:g} s medidos)",
        "nome_en": f"Speed benchmark: 8.5 km at 180 km/h ({total:g} s measured)",
        "total_s": round(total, 3), "meta_fps": 30, "espera_mundo_s": 20,
        "creditos": "Caminho da camera: zona fast-drive do VIrage (github.com/VIrage-bench/VIrage), GPL-3.0; dividido em quatro lugares e reduzido por docs/bench/gera-velocidade.py.",
        "cenas": scenes,
    }
    text = json.dumps(route, ensure_ascii=False, indent=1)
    # One key a line.
    text = re.sub(r"\{\s*\"t\": ([^\]]*?)\"pos\": \[\s*([^\]]*?)\s*\],\s*([^}]*?)\s*\}", lambda m: "{" + re.sub(r"\s+", " ", f'"t": {m[1]}"pos": [{m[2]}], {m[3]}') + "}", text)
    assert json.loads(text) == route
    open(out, "w", encoding="utf-8", newline="\n").write(text + "\n")


if __name__ == "__main__":
    main()
