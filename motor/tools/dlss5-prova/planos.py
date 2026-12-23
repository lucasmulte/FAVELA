#!/usr/bin/env python3
"""Escreve os planos de bracos do DLSS 5 (estagio 3), no formato da fila de cenas, ao lado deste arquivo.

  python -I tools/dlss5-prova/planos.py [--cor LARP_DLSS5_ANCORA=1 ...]

`--cor`: o que o plano 2 escolheu, somado as forcas do Remix nos planos 3 e 4.

Motores (pastas em integ/cenas/motores): `dlss5` e `dlss5b` sao os de 20/12 (o plano 1 os usa: a parte do Streamline nao mudou
desde entao); em `dlss5` o modelo ja esta ao lado do executavel, em `dlss5b` nao. `dlss5c` e o deste ramo com `dlss5-experimento`,
sem modelo ao lado: le o da pasta em que ele ja esta, sem copia. `dlss5q` e o deste ramo SEM o recurso, o de produto, e
`s27junta` o da ponta de que o ramo saiu.
"""
import json
import sys
from pathlib import Path

AQUI = Path(__file__).resolve().parent
ROTAS = "X:\\favela\\integ\\cenas\\rotas\\"
MODELO = "X:\\favela\\builds\\favela-0618-dlss5-payload\\emulador"
COMUM = {"LARP_BENCH_SEM_FOCO": "1", "LARP_BENCH_CONTINUAR": "1", "LARP_FRAME_CHAIN": "1"}
LIGADO = {"LARP_DLSS5": "3", "LARP_DLSS5_PASTA": MODELO}
PARES = {**LIGADO, "LARP_DLSS5_PROVA": "1"}
REMIX = {"LARP_DLSS5_INTENSIDADE": "1", "LARP_DLSS5_TOM": "0.3", "LARP_DLSS5_ESTRUTURA": "0.7", "LARP_DLSS5_PELE": "0.5"}
# Dois filmes dos mesmos 24 quadros (uns 1,6 GB): um por braco.
# Os ajustes: uma COPIA fixa dos do dono, com Streamline, geracao dinamica da NVIDIA e RR ligados. O settings.ini dele so e lido pela fila.
AJUSTES = "X:\\favela\\integ\\cenas\\perfis\\dlss5-dono-streamline-rr.ini"
MINUTOS_POR_BRACO = 4  # 20/12: 3 min 20 s de registro cada, mais a copia dos dados
FILME = {"LARP_DLSS5_PROVA_BLOCO": "64", "LARP_DLSS5_PROVA_SEGUIDOS": "24", "LARP_DLSS5_PROVA_PARES": "24"}
SEM_RR = {"ray_reconstruction": "off"}
NGX = {"frame_generation": "2x", "frame_generation_backend": "ngx"}


def braco(id, env=None, ajustes=None, motor="dlss5c", rota="reguaA", save="c33p"):
    return {"id": id, "motor": motor, "save": save, "rota": ROTAS + rota + ".json", "ini": AJUSTES, "env": {**COMUM, **(env or {})}, "ajustes": ajustes or {}}


def um(**x):
    """As quatro forcas em 1, como em toda corrida ate 20/12 13:38, e o que mais for pedido."""
    return {**PARES, "LARP_DLSS5_TUNE": "1", **x}


def planos(cor):
    escolhida = {**REMIX, **cor}
    ao_lado = {"LARP_DLSS5": "3", "LARP_DLSS5_PROVA": "1", "LARP_DLSS_LOG": "1", "LARP_STREAMLINE_LOG": "X:\\favela\\integ\\cenas\\logs\\d5sl"}
    return {
        # 1. Com os ajustes do dono (Streamline, geracao dinamica da NVIDIA e RR) a rede e criada? Um braco so de cada coisa.
        # S3 roda sempre: a pasta indicada e o caminho dos outros jogadores. S4 so se S1 e S2 forem recusados.
        "plano-1a-streamline": [
            braco("S1-dono", ao_lado, motor="dlss5"),
            braco("S2-semRR", ao_lado, SEM_RR, motor="dlss5"),
        ],
        "plano-1b-pasta": [
            braco("S3-pasta", {**ao_lado, "LARP_DLSS5_PASTA": MODELO}, motor="dlss5b"),
        ],
        "plano-1c-ngx": [
            braco("S4-ngx", ao_lado, NGX, motor="dlss5"),
        ],
        # 2. De onde vem a compressao de contraste, e o que a tira: uma chave por vez contra o controle.
        "plano-2-cor": [
            braco("C0-controle", um()),
            braco("C1-tom03", um(LARP_DLSS5_TOM="0.3")),
            braco("C2-tom0", um(LARP_DLSS5_TOM="0")),
            braco("C3-remix", {**PARES, **REMIX}),
            braco("C4-ancora-um", um(LARP_DLSS5_ANCORA="1")),
            braco("C5-ancora-remix", {**PARES, **REMIX, "LARP_DLSS5_ANCORA": "1"}),
            braco("C6-linear", um(LARP_DLSS5_COR="linear")),
            braco("C7-crua", um(LARP_DLSS5_COR="crua")),
            braco("C8-preset2", {**PARES, **REMIX, "LARP_DLSS5_PRESET": "2"}),
        ],
        # 3. O que um quadro parado nao mostra.
        "plano-3-movimento-gente-noite": [
            braco("M1-movimento-gente", {**PARES, **escolhida, "LARP_DLSS5_PROVA_CADA_S": "3"}, rota="movimento"),
            braco("M2-filme-movimento", {**PARES, **escolhida, **FILME}, rota="movimento"),
            braco("M3-pele", {**PARES, **escolhida}, save="e1pele"),
            braco("M4-noite", {**PARES, **escolhida}, rota="reguaB"),
            braco("M5-filme-noite", {**PARES, **escolhida, **FILME}, rota="reguaB"),
            braco("M6-cidade", {**PARES, **escolhida}, rota="favela-v2-fotos-cidade"),
            braco("M7-sdr", {**PARES, **escolhida}, {"hdr": "off"}),
            braco("M8-1440p", {**PARES, **escolhida}, {"resolution": "2560x1440"}),
        ],
        # 4. Tempo, sem a prova: ABBA, e a rede leve (se `2` for ela).
        "plano-4-tempo": [
            braco("T-0a"),
            braco("T-3a", {**LIGADO, **escolhida}),
            braco("T-P2a", {**LIGADO, **escolhida, "LARP_DLSS5_PRESET": "2"}),
            braco("T-P2b", {**LIGADO, **escolhida, "LARP_DLSS5_PRESET": "2"}),
            braco("T-3b", {**LIGADO, **escolhida}),
            braco("T-0b"),
        ],
        # 5. Desligado e igual a antes: o motor de produto contra o da base, duas vezes cada. Nenhuma variavel do DLSS 5.
        "plano-5-desligado": [
            braco("N-base-a", motor="s27junta"),
            braco("N-novo-a", motor="dlss5q"),
            braco("N-novo-b", motor="dlss5q", ajustes={"dlss5": "on"}),
            braco("N-base-b", motor="s27junta"),
        ],
    }


ACEITO = ("No registro (larp_gpu): ACEITO = 'DLSS 5: neural rendering feature made (NGX feature 18)' e depois 'first finished frame evaluated'; "
          "RECUSADO = 'the core refused the neural rendering feature (NGX feature 18)' com o codigo em result=. A linha 'DLSS 5 state: ... code=...' repete o resultado. ")
PARA = "Recusado: para, registra o codigo e nao tenta contornar. A DLL nao e copiada nem empacotada."
ACEITES = {
    "plano-1a-streamline": ACEITO + "S1 = ajustes do dono (Streamline, geracao dinamica e RR); S2 = o mesmo sem RR. Um aceito basta. " + PARA,
    "plano-1b-pasta": ACEITO + "Roda sempre: o modelo lido da pasta indicada, sem copia ao lado do programa. " + PARA,
    "plano-1c-ngx": "SO RODA SE S1 E S2 FOREM RECUSADOS. " + ACEITO + "Geracao de quadros pelo NGX, sem Streamline (aceito em 20/12). " + PARA,
}


if __name__ == "__main__":
    pedido = sys.argv[1:]
    assert not pedido or pedido[0] == "--cor", __doc__
    cor = dict(par.split("=", 1) for par in pedido[1:])
    assert all(chave.startswith("LARP_DLSS5_") for chave in cor), cor
    for nome, bracos in planos(cor).items():
        ids = [b["id"] for b in bracos]
        assert len(set(ids)) == len(ids), nome
        (AQUI / f"{nome}.json").write_text(json.dumps({"rota": "nenhuma", "minutos": MINUTOS_POR_BRACO * len(bracos), **({"aceite": ACEITES[nome]} if nome in ACEITES else {}), "bracos": bracos}, indent=1) + "\n", encoding="utf-8")
        print(nome, len(bracos), "bracos")
