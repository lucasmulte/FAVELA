#!/usr/bin/env python3
"""Escreve os planos de bracos do DLSS 5 (estagio 3), no formato da fila de cenas, ao lado deste arquivo.

  python -I tools/dlss5-prova/planos.py

Motores (pastas em integ/cenas/motores): `dlss5` e `dlss5b` tem o MESMO executavel deste ramo com `dlss5-experimento`; em
`dlss5` o modelo ja esta ao lado dele, em `dlss5b` nao. `dlss5p` e o deste ramo SEM o recurso, e `dlss5base` o de favela/s19-junta.
"""
import json
from pathlib import Path

AQUI = Path(__file__).resolve().parent
ROTAS = "X:\\favela\\integ\\cenas\\rotas\\"
MODELO = "X:\\favela\\builds\\favela-0618-dlss5-payload\\emulador"
COMUM = {"LARP_BENCH_SEM_FOCO": "1", "LARP_BENCH_CONTINUAR": "1", "LARP_FRAME_CHAIN": "1"}
LIGADO = {"LARP_DLSS5": "3"}
PARES = {**LIGADO, "LARP_DLSS5_PROVA": "1"}
REMIX = {"LARP_DLSS5_INTENSIDADE": "1", "LARP_DLSS5_TOM": "0.3", "LARP_DLSS5_ESTRUTURA": "0.7", "LARP_DLSS5_PELE": "0.5"}
SEM_RR = {"ray_reconstruction": "off"}
NGX = {"frame_generation": "2x", "frame_generation_backend": "ngx"}


def braco(id, env=None, ajustes=None, motor="dlss5", rota="reguaA", save="c33p"):
    return {"id": id, "motor": motor, "save": save, "rota": ROTAS + rota + ".json", "env": {**COMUM, **(env or {})}, "ajustes": ajustes or {}}


def um(**x):
    """As quatro forcas em 1, como em toda corrida ate 20/12 13:38, e o que mais for pedido."""
    return {**PARES, "LARP_DLSS5_TUNE": "1", **x}


LOG = {"LARP_DLSS_LOG": "1", "LARP_STREAMLINE_LOG": "X:\\favela\\integ\\cenas\\logs\\d5sl"}
PLANOS = {
    # 1. Com os ajustes do dono (Streamline, geracao dinamica da NVIDIA e RR) a rede e criada? Um braco so de cada coisa.
    "plano-1-streamline": [
        braco("S1-dono", {**PARES, **LOG}),
        braco("S2-semRR", {**PARES, **LOG}, SEM_RR),
        braco("S3-pasta", {**PARES, **LOG, "LARP_DLSS5_PASTA": MODELO}, motor="dlss5b"),
        braco("S4-ngx", {**PARES, **LOG}, NGX),
    ],
    # 2. De onde vem a compressao de contraste: uma chave por vez contra o controle.
    "plano-2-cor": [
        braco("C0-controle", um()),
        braco("C1-tom03", um(LARP_DLSS5_TOM="0.3")),
        braco("C2-tom0", um(LARP_DLSS5_TOM="0")),
        braco("C3-remix", {**PARES, **REMIX}),
        braco("C4-linear", um(LARP_DLSS5_COR="linear")),
        braco("C5-crua", um(LARP_DLSS5_COR="crua")),
        braco("C6-mascara", {**PARES, **REMIX, "LARP_DLSS5_AUTO_MASK": "1"}),
        braco("C7-luzes", {**PARES, **REMIX, "LARP_DLSS5_ALTAS_LUZES": "300,600"}),
        braco("C8-preset2", {**PARES, **REMIX, "LARP_DLSS5_PRESET": "2"}),
    ],
    # 3. O que um quadro parado nao mostra.
    "plano-3-movimento-gente-noite": [
        braco("M1-movimento-gente", {**PARES, **REMIX, "LARP_DLSS5_PROVA_CADA_S": "3"}, rota="movimento"),
        braco("M2-movimento-sem", {}, rota="movimento"),
        braco("M3-pele", {**PARES, **REMIX}, save="e1pele"),
        braco("M4-noite", {**PARES, **REMIX}, rota="reguaB"),
        braco("M5-cidade", {**PARES, **REMIX}, rota="favela-v2-fotos-cidade"),
        braco("M6-sdr", {**PARES, **REMIX}, {"hdr": "off"}),
        braco("M7-1440p", {**PARES, **REMIX}, {"resolution": "2560x1440"}),
        braco("M8-4k-semFG", {**PARES, **REMIX}, {"frame_generation": "off"}),
    ],
    # 4. Tempo, sem a prova: ABBA, e a rede leve (se `2` for ela).
    "plano-4-tempo": [
        braco("T-0a"),
        braco("T-3a", {**LIGADO, **REMIX}),
        braco("T-P2a", {**LIGADO, **REMIX, "LARP_DLSS5_PRESET": "2"}),
        braco("T-P2b", {**LIGADO, **REMIX, "LARP_DLSS5_PRESET": "2"}),
        braco("T-3b", {**LIGADO, **REMIX}),
        braco("T-0b"),
    ],
    # 5. Desligado e igual a antes: o motor de produto contra o da base, duas vezes cada. Nenhuma variavel do DLSS 5.
    "plano-5-desligado": [
        braco("N-base-a", motor="dlss5base"),
        braco("N-novo-a", motor="dlss5p"),
        braco("N-novo-b", motor="dlss5p", ajustes={"dlss5": "on"}),
        braco("N-base-b", motor="dlss5base"),
    ],
}

if __name__ == "__main__":
    for nome, bracos in PLANOS.items():
        ids = [b["id"] for b in bracos]
        assert len(set(ids)) == len(ids), nome
        (AQUI / f"{nome}.json").write_text(json.dumps({"rota": "nenhuma", "bracos": bracos}, indent=1) + "\n", encoding="utf-8")
        print(nome, len(bracos), "bracos")
