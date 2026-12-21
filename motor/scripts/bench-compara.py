"""Compara braços do benchmark por cenas (resultado.json de LARP_BENCH_ROUTE).

uso: python -I scripts/bench-compara.py A/resultado.json B/resultado.json [...] [--desenhos-pct 3]

O primeiro braço é a base. Uma cena só é comparada se for válida em todos e se
os braços estiveram no mesmo lugar: personagem, câmera, relógio, clima e
desenhos por quadro. Sai com 0 se todas as cenas são comparáveis, 1 se alguma
não é (com o motivo), 2 com arquivo ou argumento errado.
"""
import argparse
import json
import math
import sys

PERTO_M = 0.75      # personagem e câmera, entre braços
GIRO_GRAUS = 2.0    # rotação da câmera, entre braços


def longe(a, b):
    if not a or not b:
        return None
    return math.dist(a, b)


def giro(a, b, radianos):
    if not a or not b:
        return None
    k = 180 / math.pi if radianos else 1.0
    return max(abs(((y - x) * k + 180) % 360 - 180) for x, y in zip(a, b))


def minutos(texto):
    h, m = texto.split(":")
    return int(h) * 60 + int(m)


def diferencas(base, outra, radianos, desenhos_pct):
    """Por que `outra` não é a mesma cena que `base` (vazio: é)."""
    por = []
    for c in (base, outra):
        if c.get("estado") != "valida":
            por.append(f"{c.get('estado')}: {c.get('motivo')}")
    if por:
        return por
    ba, oa = (c.get("ancora") or {} for c in (base, outra))
    for quando in ("inicio", "fim"):
        b, o = ba.get(quando) or {}, oa.get(quando) or {}
        for nome in ("jogador", "camera"):
            d = longe(b.get(nome), o.get(nome))
            if d is None:
                por.append(f"{nome} sem leitura no {quando}")
            elif d > PERTO_M:
                por.append(f"{nome} a {d:.2f} m da base no {quando}")
        g = giro(b.get("camera_rot"), o.get("camera_rot"), radianos)
        if g is not None and g > GIRO_GRAUS:
            por.append(f"câmera girada {g:.1f} graus no {quando}")
        if b.get("dentro") != o.get("dentro"):
            por.append(f"interior {o.get('dentro')}, na base {b.get('dentro')}")
    br, outro = base.get("relogio_lido"), outra.get("relogio_lido")
    if br and outro:
        d = abs(minutos(br) - minutos(outro)) % 1440
        if min(d, 1440 - d) > 4:
            por.append(f"relógio {outro}, na base {br}")
    elif br != outro:
        por.append("relógio sem leitura num dos braços")
    if base.get("clima_lido") != outra.get("clima_lido"):
        por.append(f"clima {outra.get('clima_lido')}, na base {base.get('clima_lido')}")
    db, do = (c["estatisticas"]["desenhos_por_quadro"]["mediana"] for c in (base, outra))
    pct = 100 * (do - db) / db if db else (0 if do == db else math.inf)
    if abs(pct) > desenhos_pct:
        por.append(f"desenhos por quadro {do}, na base {db} ({pct:+.1f}%)")
    return por


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("arquivos", nargs="+")
    p.add_argument("--desenhos-pct", type=float, default=3.0)
    a = p.parse_args()
    if len(a.arquivos) < 2:
        p.error("dois resultado.json ou mais")
    bracos = []
    for f in a.arquivos:
        try:
            with open(f, encoding="utf-8") as h:
                r = json.load(h)
            if r.get("formato") != "favela-bench-resultado":
                raise ValueError("não é um resultado do benchmark")
        except (OSError, ValueError) as e:
            print(f"{f}: {e}", file=sys.stderr)
            return 2
        bracos.append(r)
        print(f"braço {len(bracos)}: {f}  estado {r['estado']} (código {r['codigo_saida']}) {r['motivo']}")
    base = bracos[0]
    falhou = False
    if len({(b["rota"], b["revisao"]) for b in bracos}) > 1:
        print("NÃO COMPARÁVEL: rotas ou revisões diferentes")
        falhou = True
    ids = [c["id"] for c in base["cenas"]]
    for b in bracos[1:]:
        ids += [c["id"] for c in b["cenas"] if c["id"] not in ids]
    if not ids:
        print("NÃO COMPARÁVEL: nenhuma cena medida")
        return 1
    print(f"\n{'cena':<16}{'braço':>6}{'mediana':>10}{'p90':>9}{'p99':>9}{'desenhos':>10}{'dif. mediana':>14}")
    for i in ids:
        cenas = [next((c for c in b["cenas"] if c["id"] == i), None) for b in bracos]
        for n, c in enumerate(cenas, 1):
            e = (c or {}).get("estatisticas")
            if not e:
                print(f"{i:<16}{n:>6}  sem medida: {(c or {}).get('motivo', 'a corrida acabou antes')}")
                continue
            t = e["tempo_quadro_ms"]
            num = lambda v: f"{v:.2f}" if v is not None else "-"
            b0 = (cenas[0] or {}).get("estatisticas")
            dif = f"{t['mediana'] - b0['tempo_quadro_ms']['mediana']:+.2f} ms" if n > 1 and b0 else ""
            print(f"{i:<16}{n:>6}{num(t['mediana']):>10}{num(t['p90']):>9}{num(t['p99']):>9}{(e['desenhos_por_quadro'] or {}).get('mediana', '-'):>10}{dif:>14}")
        for n, c in enumerate(cenas[1:], 2):
            if not cenas[0] or not c:
                por = ["a cena falta num dos braços"]
            else:
                radianos = bracos[n - 1]["camera"].get("rotacao") == "radianos"
                por = diferencas(cenas[0], c, radianos, a.desenhos_pct)
            if por:
                falhou = True
                print(f"  NÃO COMPARÁVEL (braço {n}): {'; '.join(por)}")
    return 1 if falhou else 0


if __name__ == "__main__":
    sys.exit(main())
