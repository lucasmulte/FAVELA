#!/usr/bin/env python3
"""Mede os pares antes/depois do estagio 3 do DLSS 5 (LARP_DLSS5=3 + LARP_DLSS5_PROVA=1).

Uso:  python -I mede.py <pasta da prova> [--saida <pasta>] [--imagens N] [--passo P]
      python -I mede.py <pasta da prova> --filme     pares de quadros seguidos (LARP_DLSS5_PROVA_SEGUIDOS): o tremor e o video antes|depois
      python -I mede.py --autoteste

Precisa so de numpy. Le, da pasta que o motor gravou:
  par-NNNN-antes.bin / -depois.bin  o MESMO quadro, antes e depois do passe, sem compressao:
                                    linhas sem folga, 4 bytes por pixel, como a tela recebe;
  par-NNNN.json                     tamanho, formato e parametros (escrito por ultimo: sem ele o par esta incompleto);
  presents.csv, passes.csv          o tempo de cada quadro e o custo de cada passe na placa.

COMO A CAPTURA DE HDR E LIDA
  HDR10 e R10G10B10A2: 10 bits por canal, codigo PQ (SMPTE ST 2084), primarias BT.2020. O codigo e quase uniforme
  para o olho, entao o dB e contado NELE, como na regua da casa (que guarda os 8 bits mais altos de cada canal e
  compara de 0 a 255: coluna `dB_casa`, a unica comparavel ao piso de 28,8 dB). `dB` usa os 10 bits inteiros.
  O tom por canal e dado tambem em luz (nits, depois de desfazer a PQ), porque "vermelho +20 %" so tem sentido em luz.
  Os PNG sao so para olhar: luz / branco de papel, BT.709, o mesmo ombro do motor, curva sRGB. Nao se mede neles.
  SDR (R8G8B8A8 / B8G8R8A8) ja e o que a tela mostra: entra como esta, e a luz sai da curva sRGB com branco = 1.

COMO LER
  Uma rede que muda a imagem de proposito nunca da dB infinito, e dB baixo sozinho nao diz se ela erra ou se embeleza.
  Por isso a diferenca e separada, em tres partes que SOMAM o erro quadratico total:
    cor global  o que uma unica formula de cor, igual para o quadro inteiro, explica (tom vermelho, sombra levantada);
    tom local   do que sobra, o que e suave no espaco (iluminacao mudada por area);
    detalhe     do que sobra, o que e fino (textura, borda, ruido).
  A parte "cor global" e DEFEITO neste uso: a rede nao foi chamada para recolorir. `dB_sem_cor` e o dB com ela retirada.
  `nitidez` e a energia fina depois / antes (1 = igual, >1 = mais detalhe ou mais ruido) e `estrutura` e a correlacao
  entre o fino de antes e o de depois (perto de 1: o mesmo desenho; baixa: desenho inventado). So a foto separa detalhe de ruido.
  O piso (28,8 dB) e o ruido entre duas corridas; aqui os pares sao do mesmo quadro, entao o piso proprio e infinito:
  rede que nada muda devolve os mesmos bits. A regua da casa NAO muda por causa deste script.
"""
import argparse
import csv
import json
import math
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

import numpy as np

PISO_CASA = 28.8
PARA_709 = np.array([[1.6604910, -0.5876411, -0.0728499], [-0.1245505, 1.1328999, -0.0083494], [-0.0181508, -0.1005789, 1.1187297]], np.float32)
LUMA_2020 = np.array([0.2627, 0.6780, 0.0593], np.float32)
LUMA_709 = np.array([0.2126, 0.7152, 0.0722], np.float32)
CANAIS = ("R", "G", "B")


def pq_nits(v):
    p = np.power(np.maximum(v, 0), 1 / 78.84375)
    return 10000 * np.power(np.maximum(p - 0.8359375, 0) / (18.8515625 - 18.6875 * p), 1 / 0.1593017578125)


def nits_pq(n):
    y = np.power(np.clip(n / 10000, 0, 1), 0.1593017578125)
    return np.power((0.8359375 + 18.8515625 * y) / (1 + 18.6875 * y), 78.84375)


def srgb(x):
    return np.where(x <= 0.0031308, x * 12.92, 1.055 * np.power(np.maximum(x, 1e-9), 1 / 2.4) - 0.055)


def de_srgb(y):
    return np.where(y <= 0.04045, y / 12.92, np.power((np.maximum(y, 0) + 0.055) / 1.055, 2.4))


def ombro(x, branco, pico, joelho):
    """A curva do motor (nr_final.rs, `curve`): identidade ate o joelho, o pico em 1."""
    m = max((max(pico / branco, 1.0) - joelho) / (1 - joelho), 1e-3)
    t = np.minimum(np.maximum(x - joelho, 0) / (1 - joelho), m)
    return np.where(x <= joelho, x, joelho + (1 - joelho) * t * (1 + 1 / m) / (1 + t))


def abre(caminho, meta):
    """Os codigos da tela (inteiros) de uma captura, e quantos niveis ha: (altura, largura, 3)."""
    largura, altura, formato = meta["largura"], meta["altura"], meta["formato"]
    v = np.fromfile(caminho, "<u4")
    if v.size != largura * altura:
        raise ValueError(f"{caminho.name}: {v.size} pixels, esperados {largura * altura}")
    v = v.reshape(altura, largura)
    if formato in (23, 24, 25):
        return np.stack([v & 1023, v >> 10 & 1023, v >> 20 & 1023], -1).astype(np.uint16), 1023
    if formato in range(27, 33):
        return np.stack([v & 255, v >> 8 & 255, v >> 16 & 255], -1).astype(np.uint16), 255
    if formato in (87, 90, 91):
        return np.stack([v >> 16 & 255, v >> 8 & 255, v & 255], -1).astype(np.uint16), 255
    raise ValueError(f"formato {formato} nao lido")


def luz(sinal, meta):
    return pq_nits(sinal) if meta["hdr10"] else de_srgb(sinal)


def db(erro2):
    return math.inf if erro2 <= 0 else -10 * math.log10(erro2)


def casa8(codigo, niveis):
    """Os 8 bits da regua da casa (`capture.rs` guarda os 8 mais altos de 10)."""
    return (codigo >> 2 if niveis == 1023 else codigo).astype(np.float32)


def base_de_cor(s):
    """Termos da formula de cor global: constante, canais, quadrados, produtos e cubos (13 por pixel)."""
    r, g, b = s[..., 0], s[..., 1], s[..., 2]
    return np.stack([np.ones_like(r), r, g, b, r * r, g * g, b * b, r * g, g * b, r * b, r**3, g**3, b**3], -1)


def cor_global(antes, depois):
    """A formula de cor que melhor leva `antes` em `depois`, do quadro inteiro."""
    a, d = antes.reshape(-1, 3), depois.reshape(-1, 3)
    soma, alvo = np.zeros((13, 13)), np.zeros((13, 3))
    for i in range(0, len(a), 1 << 18):
        x = base_de_cor(a[i : i + (1 << 18)].astype(np.float64))
        soma += x.T @ x
        alvo += x.T @ d[i : i + (1 << 18)].astype(np.float64)
    return np.linalg.lstsq(soma, alvo, rcond=1e-12)[0]


def aplica_cor(formula, s):
    saida = np.empty_like(s)
    for y in range(0, s.shape[0], 128):
        saida[y : y + 128] = base_de_cor(s[y : y + 128].astype(np.float64)) @ formula
    return saida


def suave(x, raio):
    """Media de caixa, com a borda repetida."""
    for eixo in (0, 1):
        x = np.moveaxis(x, eixo, 0)
        c = np.cumsum(np.concatenate([np.repeat(x[:1], raio + 1, 0), x, np.repeat(x[-1:], raio, 0)]), 0, dtype=np.float64)
        x = np.moveaxis(((c[2 * raio + 1 :] - c[: -2 * raio - 1]) / (2 * raio + 1)).astype(np.float32), 0, eixo)
    return x


def regioes(luma, colunas=4, linhas=3):
    """Recortes em grade e mascaras por brilho (a luminancia de ANTES)."""
    h, w = luma.shape
    for j in range(linhas):
        for i in range(colunas):
            yield f"grade_{j + 1}{i + 1}", (slice(j * h // linhas, (j + 1) * h // linhas), slice(i * w // colunas, (i + 1) * w // colunas))
    baixo, alto = np.quantile(luma, [0.25, 0.9])
    yield "sombras (25% mais escuros)", luma <= baixo
    yield "meios-tons", (luma > baixo) & (luma < alto)
    yield "altas luzes (10% mais claros)", luma >= alto


def mede_par(pasta, meta, passo=1):
    nome = f"par-{meta['par']:04d}"
    (ca, niveis), (cd, _) = (abre(pasta / f"{nome}-{q}.bin", meta) for q in ("antes", "depois"))
    ca, cd = ca[::passo, ::passo], cd[::passo, ::passo]
    a, d = ca.astype(np.float32) / niveis, cd.astype(np.float32) / niveis
    dif = d - a
    total = float(np.mean(np.square(dif, dtype=np.float64)))
    c8 = casa8(cd, niveis) - casa8(ca, niveis)
    la, ld = luz(a, meta), luz(d, meta)
    luma_a = la @ (LUMA_2020 if meta["hdr10"] else LUMA_709)

    sem_cor = d - aplica_cor(cor_global(a, d), a)
    resto = float(np.mean(np.square(sem_cor, dtype=np.float64)))
    raio = max(2, round(16 * a.shape[0] / 2160))
    local = suave(sem_cor, raio)
    fino = sem_cor - local
    e_local, e_fino = (float(np.mean(np.square(x, dtype=np.float64))) for x in (local, fino))
    # (local e fino quase nao se cruzam; o pouco que cruza e repartido para a soma fechar)
    escala = resto / (e_local + e_fino) if e_local + e_fino > 0 else 0.0
    parte = lambda e: 0.0 if total == 0 else 100 * e / total

    ya, yd = a.mean(-1), d.mean(-1)
    ga, gd = ya - suave(ya, 2), yd - suave(yd, 2)
    ea, ed = float(np.mean(ga * ga)), float(np.mean(gd * gd))

    def tom(m):
        base = la[m].reshape(-1, 3).mean(0), ld[m].reshape(-1, 3).mean(0)
        return {
            "sinal": [round(float(x) * 255, 2) for x in dif[m].reshape(-1, 3).mean(0, dtype=np.float64)],
            "luz_%": [round(100 * (float(y) / max(float(x), 1e-6) - 1), 1) for x, y in zip(*base)],
        }

    r = {
        "par": meta["par"], "quadro": meta["quadro"], "interface": meta["interface"], "planos": meta.get("planos"), "hdr10": meta["hdr10"],
        "forcas": {k: meta[k] for k in ("intensidade", "tom", "estrutura", "pele", "preset", "mascara_automatica", "altas_luzes") if k in meta},
        "dB_casa": db(float(np.mean(np.square(c8, dtype=np.float64))) / 255**2),
        "dB": db(total), "mae_255": float(np.mean(np.abs(dif), dtype=np.float64)) * 255,
        "dB_canal": [db(float(np.mean(np.square(dif[..., c], dtype=np.float64)))) for c in range(3)],
        "tom": tom(...),
        "dB_sem_cor": db(resto),
        "parte_cor_%": parte(max(total - resto, 0.0)), "parte_local_%": parte(e_local * escala), "parte_detalhe_%": parte(e_fino * escala),
        "nitidez": ed / ea if ea > 0 else 1.0,
        "estrutura": float(np.mean(ga * gd)) / math.sqrt(ea * ed) if ea > 0 and ed > 0 else 1.0,
        "iguais_%": float(100 * np.mean(np.all(ca == cd, -1))),
        "custo_ms": [meta[k] for k in ("ida_ms", "rede_ms", "volta_ms")],
        "regioes": {},
    }
    if meta["hdr10"]:
        # O que a rede nao viu: cor fora do BT.709 ou luz acima do pico, cortadas na copia que ela leu.
        em709 = la @ PARA_709.T
        r["fora_do_proxy_%"] = float(100 * np.mean(np.any((em709 < -0.01 * luma_a[..., None] - 0.05) | (em709 > meta["pico"]), -1)))
    for rotulo, m in regioes(luma_a):
        if isinstance(m, np.ndarray) and not m.any():
            continue
        r["regioes"][rotulo] = {
            "dB": db(float(np.mean(np.square(dif[m], dtype=np.float64)))),
            "mae_255": float(np.mean(np.abs(dif[m]), dtype=np.float64)) * 255,
            "dB_sem_cor": db(float(np.mean(np.square(sem_cor[m], dtype=np.float64)))),
            **tom(m),
        }
    return r, (a, d)


def para_ver(sinal, meta):
    x = sinal
    if meta["hdr10"]:
        x = srgb(ombro(np.maximum(pq_nits(x) @ PARA_709.T / meta["branco"], 0), meta["branco"], meta["pico"], meta["joelho"]))
    return (np.clip(x, 0, 1) * 255 + 0.5).astype(np.uint8)


def png(caminho, rgb):
    h, w, _ = rgb.shape
    linhas = np.concatenate([np.zeros((h, 1), np.uint8), rgb.reshape(h, w * 3)], 1).tobytes()
    bloco = lambda t, c: struct.pack(">I", len(c)) + t + c + struct.pack(">I", zlib.crc32(t + c))
    caminho.write_bytes(
        b"\x89PNG\r\n\x1a\n" + bloco(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + bloco(b"IDAT", zlib.compress(linhas, 3)) + bloco(b"IEND", b"")
    )


def sequencias(metas):
    """Os pares em trechos de quadros seguidos (2 ou mais): so neles um tremor aparece."""
    trechos = []
    for m in sorted(metas, key=lambda m: m["quadro"]):
        if trechos and m["quadro"] == trechos[-1][-1]["quadro"] + 1:
            trechos[-1].append(m)
        else:
            trechos.append([m])
    return [t for t in trechos if len(t) > 1]


def tremor(a0, d0, a1, d1, parado=2 / 255):
    """De um quadro ao seguinte, em niveis de 255: quanto o EFEITO da rede (depois - antes) muda onde a cena nao mudou, e no quadro inteiro.

    `parado`: o que muda onde o jogo esta parado (o jogo ali muda menos que isto por definicao; `jogo` diz quanto). `pulso`: a media do efeito
    no quadro inteiro, que sobe e desce junto quando a rede "respira". Os dois perto de 0: efeito firme."""
    cena, efeito = np.abs(a1 - a0).max(-1), np.abs((d1 - a1) - (d0 - a0))
    quieto = cena < parado
    n = int(quieto.sum())
    return {
        "parado": float(efeito[quieto].mean() * 255) if n else math.nan, "parado_p99": float(np.percentile(efeito[quieto], 99) * 255) if n else math.nan,
        "jogo": float(np.abs(a1 - a0)[quieto].mean() * 255) if n else math.nan, "pixels_parados_%": 100 * n / quieto.size,
        "pulso": float(np.abs(((d1 - a1) - (d0 - a0)).mean((0, 1))).max() * 255),
    }


def filme(pasta, metas, saida, passo=2):
    """O tremor de cada trecho e o video lado a lado (antes | depois, metade do tamanho). mp4 com o ffmpeg do imageio_ffmpeg; sem ele, os PNG."""
    try:
        import imageio_ffmpeg
        ffmpeg = imageio_ffmpeg.get_ffmpeg_exe()
    except (ImportError, RuntimeError):
        ffmpeg = None
    tudo = []
    for i, trecho in enumerate(sequencias(metas), 1):
        velho, linhas, video = None, [], None
        for k, meta in enumerate(trecho):
            a, d = (abre(pasta / f"par-{meta['par']:04d}-{q}.bin", meta) for q in ("antes", "depois"))
            a, d = (x[::passo, ::passo].astype(np.float32) / n for x, n in (a, d))
            if velho is not None and not meta["reinicio"]:
                linhas.append(tremor(*velho, a, d))
            velho = (a, d)
            quadro = np.concatenate([para_ver(a, meta), para_ver(d, meta)], 1)
            quadro = quadro[: quadro.shape[0] // 2 * 2, : quadro.shape[1] // 2 * 2]
            if ffmpeg is None:
                png(saida / f"filme-{i}-{k:03d}.png", quadro)
                continue
            if video is None:
                video = subprocess.Popen([ffmpeg, "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{quadro.shape[1]}x{quadro.shape[0]}", "-r", "12", "-i", "-",
                                          "-c:v", "libx264", "-crf", "14", "-pix_fmt", "yuv420p", str(saida / f"filme-{i}.mp4")], stdin=subprocess.PIPE)
            video.stdin.write(quadro.tobytes())
        if video is not None:
            video.stdin.close()
            if video.wait() != 0:
                print(f"filme {i}: o ffmpeg falhou ({video.returncode})", file=sys.stderr)
        r = {"trecho": i, "quadros": len(trecho), **{k: float(np.nanmedian([x[k] for x in linhas])) for k in (linhas[0] if linhas else {})},
             **({"pior_pulso": max(x["pulso"] for x in linhas)} if linhas else {})}
        print(f"filme {i}: {len(trecho)} quadros seguidos | onde a cena esta parada ({num(r.get('pixels_parados_%', math.nan), 0)}% da tela) o efeito muda "
              f"{num(r.get('parado', math.nan))} de 255 por quadro (p99 {num(r.get('parado_p99', math.nan))}; o jogo sozinho {num(r.get('jogo', math.nan))}) | pulso {num(r.get('pulso', math.nan))} (pior {num(r.get('pior_pulso', math.nan))})")
        tudo.append(r)
    if not tudo:
        print("filme: nenhum trecho de quadros seguidos (LARP_DLSS5_PROVA_SEGUIDOS)")
    return tudo


def colunas(caminho):
    if not caminho.is_file():
        return {}
    with caminho.open(newline="", encoding="ascii") as f:
        linhas = [x for x in csv.DictReader(f) if None not in x.values() and "" not in x.values()]
    return {k: np.array([float(x[k]) for x in linhas]) for k in (linhas[0] if linhas else {})}


def custo(pasta, borda=4):
    """O custo, de dois jeitos: o passe medido na placa, e o quadro inteiro nos blocos com contra sem, na mesma corrida."""
    r = {}
    p = colunas(pasta / "passes.csv")
    if p:
        soma = p["ida_ms"] + p["rede_ms"] + p["volta_ms"]
        r["passe_na_placa_ms"] = {
            "avaliacoes": len(soma), "mediana": float(np.median(soma)), "p95": float(np.quantile(soma, 0.95)),
            **{k[:-3]: float(np.median(p[k])) for k in ("ida_ms", "rede_ms", "volta_ms")},
        }
    q = colunas(pasta / "presents.csv")
    if q and len(q["n"]) > 4 * borda:
        liga = q["avaliado"].astype(int)
        quadro = np.diff(q["t_us"]) / 1000
        muda = np.flatnonzero(np.diff(liga)) + 1
        blocos = {0: [], 1: []}
        for i, f in zip([0, *muda], [*muda, len(liga)]):
            # as bordas saem: o que se apresenta atrasa um pouco em relacao ao que se grava. O 1o trecho (carga) tambem sai.
            if i > 0 and f - i > 2 * borda:
                blocos[liga[i]].append((i, float(np.median(quadro[i + borda - 1 : f - borda - 1]))))
        # cada bloco com a avaliacao contra o bloco sem ela logo antes: a cena quase nao andou
        pares = [m - s for i, m in blocos[1] for j, s in [max((b for b in blocos[0] if b[0] < i), default=(None, None))] if j is not None]
        if pares:
            r["quadro_inteiro_ms"] = {
                "blocos": len(pares), "sem": float(np.median([m for _, m in blocos[0]])), "com": float(np.median([m for _, m in blocos[1]])),
                "diferenca_mediana": float(np.median(pares)), "diferenca_p25_p75": [float(x) for x in np.quantile(pares, [0.25, 0.75])],
            }
        else:
            r["quadro_inteiro_ms"] = "sem blocos longos bastante (com LARP_DLSS5_PROVA_BLOCO=1 o tempo de quadro nao separa; use 32)"
    return r


def num(x, casas=2):
    return "inf" if math.isinf(x) else f"{x:.{casas}f}"


def mostra(r):
    cor = r["tom"]["luz_%"]
    print(f"par {r['par']:4d} quadro {r['quadro']:6d}{'  COM INTERFACE NA REDE' if r['interface'] else ''}")
    if r["forcas"]:
        print("  " + " ".join(f"{k}={v}" for k, v in r["forcas"].items()))
    print(f"  dB_casa {num(r['dB_casa'])} (piso {PISO_CASA}) | dB {num(r['dB'])} | erro medio {r['mae_255']:.2f}/255 | por canal {' '.join(c + ' ' + num(x) for c, x in zip(CANAIS, r['dB_canal']))}")
    print(f"  tom (luz) {' '.join(f'{c} {x:+.1f}%' for c, x in zip(CANAIS, cor))} | sem a cor global: {num(r['dB_sem_cor'])} dB")
    print(f"  do erro: cor global {r['parte_cor_%']:.0f}%, tom local {r['parte_local_%']:.0f}%, detalhe {r['parte_detalhe_%']:.0f}% | nitidez {r['nitidez']:.2f} estrutura {r['estrutura']:.3f}" + (f" | fora do que a rede viu {r['fora_do_proxy_%']:.1f}%" if "fora_do_proxy_%" in r else ""))


def main(argv):
    ap = argparse.ArgumentParser(description="dB, erro medio e tom dos pares do DLSS 5 (estagio 3)")
    ap.add_argument("pasta", type=Path)
    ap.add_argument("--saida", type=Path, help="onde gravar medidas.json e os PNG (padrao: <pasta>/medidas)")
    ap.add_argument("--imagens", type=int, default=6, help="de quantos pares gravar antes|depois|diferenca x4 (padrao 6)")
    ap.add_argument("--passo", type=int, default=1, help="mede 1 pixel em cada P por eixo (rapido; a nitidez deixa de valer)")
    ap.add_argument("--filme", action="store_true", help="dos quadros seguidos: o tremor do efeito e o video antes|depois")
    op = ap.parse_args(argv)
    metas = sorted(op.pasta.glob("par-*.json"))
    if not metas:
        print(f"nenhum par inteiro em {op.pasta}", file=sys.stderr)
        return 2
    saida = op.saida or op.pasta / "medidas"
    saida.mkdir(parents=True, exist_ok=True)
    fotos = {int(i) for i in np.linspace(0, len(metas) - 1, min(max(op.imagens, 0), len(metas)))}
    todos = []
    for i, caminho in enumerate(metas):
        meta = json.loads(caminho.read_text(encoding="utf-8"))
        r, (a, d) = mede_par(op.pasta, meta, op.passo)
        todos.append(r)
        mostra(r)
        if i in fotos:
            va, vd = para_ver(a, meta), para_ver(d, meta)
            dif = np.clip(128 + 4 * (vd.astype(np.int16) - va), 0, 255).astype(np.uint8)
            for q, x in (("antes", va), ("depois", vd), ("diferenca-x4", dif)):
                png(saida / f"par-{meta['par']:04d}-{q}.png", x)
    filmes = filme(op.pasta, [json.loads(m.read_text(encoding="utf-8")) for m in metas], saida) if op.filme else []
    med = lambda k: float(np.median([r[k] for r in todos]))
    resumo = {
        "pares": len(todos), "pares_com_interface": sum(r["interface"] for r in todos),
        **{k: med(k) for k in ("dB_casa", "dB", "mae_255", "dB_sem_cor", "parte_cor_%", "parte_local_%", "parte_detalhe_%", "nitidez", "estrutura")},
        "pior_dB_casa": min(r["dB_casa"] for r in todos),
        "tom_luz_%": [float(np.median([r["tom"]["luz_%"][c] for r in todos])) for c in range(3)],
        "custo": custo(op.pasta), "filmes": filmes,
    }
    print("\nMEDIANAS", len(todos), "pares,", resumo["pares_com_interface"], "com a interface dentro da rede")
    print(f"  dB_casa {num(resumo['dB_casa'])} (pior {num(resumo['pior_dB_casa'])}; piso {PISO_CASA}: {'acima' if resumo['dB_casa'] >= PISO_CASA else 'ABAIXO'}) | sem a cor global {num(resumo['dB_sem_cor'])} dB")
    print(f"  do erro: cor global {resumo['parte_cor_%']:.0f}%, tom local {resumo['parte_local_%']:.0f}%, detalhe {resumo['parte_detalhe_%']:.0f}%")
    print(f"  tom (luz) {' '.join(f'{c} {x:+.1f}%' for c, x in zip(CANAIS, resumo['tom_luz_%']))}")
    print("  custo:", json.dumps(resumo["custo"], ensure_ascii=False))
    print("  (dB abaixo do piso nao condena nem dB acima aprova: olhe as fotos e a parte de cor global.)")
    (saida / "medidas.json").write_text(json.dumps({"resumo": resumo, "pares": todos}, ensure_ascii=False, indent=1), encoding="utf-8")
    print("gravado em", saida)
    return 0


def autoteste():
    """Pares sinteticos com resposta conhecida, e a ida e volta da cor do motor."""
    sorte = np.random.default_rng(5)
    h, w = 216, 384
    y, x = np.mgrid[0:h, 0:w]
    cena = 0.3 + 0.15 * np.sin(x / 40)[..., None] * [1, 0.9, 0.8] + 0.05 * sorte.random((h, w, 1)) + 0.1 * (y / h)[..., None]
    meta = {"largura": w, "altura": h, "formato": 24, "hdr10": True, "interface": False, "reinicio": False, "quadro": 1,
            "branco": 203.0, "pico": 1000.0, "joelho": 0.5, "ida_ms": 0.1, "rede_ms": 9.0, "volta_ms": 0.1}
    empacota = lambda s: (lambda c: c[..., 0] | c[..., 1] << 10 | c[..., 2] << 20 | 3 << 30)((np.clip(s, 0, 1) * 1023 + 0.5).astype(np.uint32)).astype("<u4")
    ruido = sorte.normal(0, 0.02, (h, w, 1))
    casos = {1: cena, 2: cena * [1.15, 0.97, 0.95] + 0.01, 3: cena + (ruido - suave(ruido.astype(np.float32), 4)), 4: cena + 0.03 * np.sin(y / 9)[..., None] * np.cos(x / 9)[..., None]}
    with tempfile.TemporaryDirectory() as t:
        pasta, r = Path(t), {}
        for n, depois in casos.items():
            empacota(cena).tofile(pasta / f"par-{n:04d}-antes.bin")
            empacota(depois).tofile(pasta / f"par-{n:04d}-depois.bin")
            (pasta / f"par-{n:04d}.json").write_text(json.dumps({**meta, "par": n}), encoding="utf-8")
            r[n], _ = mede_par(pasta, {**meta, "par": n})
        assert math.isinf(r[1]["dB"]) and r[1]["iguais_%"] == 100, r[1]
        assert r[2]["parte_cor_%"] > 95 and r[2]["tom"]["luz_%"][0] > 20 > 0 > r[2]["tom"]["luz_%"][2], r[2]
        assert r[2]["dB_sem_cor"] > r[2]["dB"] + 12, r[2]
        assert r[3]["parte_detalhe_%"] > 90 and r[3]["nitidez"] > 1.1 and abs(r[3]["dB"] - 34.0) < 1, r[3]
        assert r[4]["parte_local_%"] > 80, r[4]
        for k in r:
            soma = sum(r[k][f"parte_{q}_%"] for q in ("cor", "local", "detalhe"))
            assert r[k]["dB"] == math.inf or abs(soma - 100) < 0.01, (k, soma)
        # Quadros seguidos: um efeito firme nao treme; um que pulsa 4 niveis de 255 a cada quadro, sim.
        for nome, pulso in (("firme", 0.0), ("treme", 4 / 255)):
            sub = pasta / nome
            sub.mkdir()
            for n in range(1, 5):
                empacota(cena).tofile(sub / f"par-{n:04d}-antes.bin")
                empacota(cena + 0.02 + pulso * (n % 2)).tofile(sub / f"par-{n:04d}-depois.bin")
                (sub / f"par-{n:04d}.json").write_text(json.dumps({**meta, "par": n, "quadro": 10 + n}), encoding="utf-8")
            f = filme(sub, [json.loads(j.read_text(encoding="utf-8")) for j in sorted(sub.glob("*.json"))], sub)
            assert len(f) == 1 and f[0]["quadros"] == 4 and all(abs(f[0][k] - pulso * 255) < 0.3 for k in ("parado", "pulso")), f
            assert list(sub.glob("filme-1*"))
        assert not sequencias([{"quadro": 1}, {"quadro": 3}])
        # 6 blocos de 32, 30 ms sem e 39 ms com
        liga = [(i // 32) % 2 for i in range(224)]
        t_us = np.cumsum([39000 if x else 30000 for x in liga])
        (pasta / "presents.csv").write_text("n,t_us,avaliado\n" + "".join(f"{i},{t},{x}\n" for i, (t, x) in enumerate(zip(t_us, liga))), encoding="ascii")
        c = custo(pasta)["quadro_inteiro_ms"]
        assert abs(c["diferenca_mediana"] - 9) < 0.01 and c["blocos"] == 2, c  # (o 1o trecho, a carga, fica fora)
        assert main([str(pasta), "--imagens", "1"]) == 0
        assert (pasta / "medidas" / "par-0001-antes.png").stat().st_size > 1000
    # PQ ida e volta em 10 bits, e o ombro: crescente, 1 no pico, e o inverso do motor o desfaz
    codigos = np.arange(1024) / 1023
    assert np.array_equal(np.round(nits_pq(pq_nits(codigos)) * 1023), np.arange(1024))
    luzes = np.linspace(0, 1000 / 203, 5000)
    c = ombro(luzes, 203.0, 1000.0, 0.5)
    assert np.all(np.diff(c) > 0) and abs(c[-1] - 1) < 1e-9 and np.array_equal(c[luzes <= 0.5], luzes[luzes <= 0.5])
    m = (1000 / 203 - 0.5) / 0.5
    u = np.maximum(c - 0.5, 0) / 0.5
    volta = np.where(c <= 0.5, c, 0.5 + 0.5 * u / np.maximum(1 + 1 / m - u, 1e-6))
    assert np.max(np.abs(volta - luzes)) < 1e-9
    print("autoteste: ok")
    return 0


if __name__ == "__main__":
    sys.exit(autoteste() if sys.argv[1:] == ["--autoteste"] else main(sys.argv[1:]))
