"""Escreve o VERSAO.txt do motor nativo que vai no pacote.

    python -I scripts/favela-versao.py favela-0.7.0-1 FAVELA-700 <pasta do pacote>

A versão e o número do motor são os do pacote; o resto sai desta árvore: o commit, o jogo e o Direct3D do código, e os recursos de
favela-recursos.txt. Com arquivos rastreados mudados e sem commit ele não escreve, porque o commit mentiria.
Sem argumentos, confere só se tudo pode ser lido."""
import re
import subprocess
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BASE = "Tequila 2.0.0 415e0594 + Tequila-FPS onda 6 94215122 + consertos do Vodka Continued 1.1.6-beta.2"
# O pacote da Microsoft de onde vem o D3D12Core.dll. (O número do meio é o que o código exige.)
DIRECT3D = "1.620.2"


def git(*args):
    return subprocess.run(["git", "-C", str(RAIZ), *args], check=True, capture_output=True, text=True, encoding="utf-8").stdout.strip()


def do_codigo(arquivo, padrao):
    achado = re.search(padrao, (RAIZ / arquivo).read_text(encoding="utf-8"))
    if not achado:
        raise SystemExit(f"{arquivo}: não achei {padrao}")
    return achado.group(1)


def recursos():
    linhas = (RAIZ / "scripts/favela-recursos.txt").read_text(encoding="utf-8").splitlines()
    linhas = [linha.strip() for linha in linhas if linha.strip() and not linha.startswith("#")]
    for linha in linhas:
        if not re.fullmatch(r"[A-Za-z0-9_-]+=([01]|favela-[a-z0-9,-]+)", linha) or linha.startswith("nativo="):
            raise SystemExit(f"favela-recursos.txt: {linha}")
    if len({linha.split("=")[0] for linha in linhas}) != len(linhas):
        raise SystemExit("favela-recursos.txt: chave repetida")
    return linhas


def texto(versao, motor):
    if not re.match(r"^favela-\d+\.\d+\.\d+", versao) or not re.fullmatch(r"FAVELA-[\w.]+", motor):
        raise SystemExit("a versão é favela-X.Y.Z-N e o motor é FAVELA-<n>")
    if do_codigo("apps/larp/src/native/parts.rs", r"const DIRECT3D: u32 = (\d+);") != DIRECT3D.split(".")[1]:
        raise SystemExit(f"o código pede outro Direct3D, e não o {DIRECT3D}")
    linhas = [
        versao,
        f"motor={motor}",
        "familia=nativo",
        f"base={BASE}",
        "licenca=GPL-3.0-or-later",
        f"commit={git('rev-parse', 'HEAD')}",
        f"jogo={do_codigo('apps/larp/src/native.rs', r'const BUILD: &str = \"([0-9a-f]{64})\"')}",
        f"d3d12core={DIRECT3D}",
        "processador=x86-64-v3",
        *recursos(),
    ]
    if len(linhas) > 80:
        raise SystemExit("o lançador lê até 80 linhas")
    return "\n".join(linhas) + "\n"


def main():
    if len(sys.argv) == 1:
        print(texto("favela-0.0.0-0", "FAVELA-0"), end="")
        return
    if len(sys.argv) != 4:
        raise SystemExit(__doc__)
    if git("status", "--porcelain", "--untracked-files=no"):
        raise SystemExit("há mudanças sem commit nesta árvore")
    versao, motor, pasta = sys.argv[1:]
    saida = Path(pasta) / "VERSAO.txt"
    saida.write_text(texto(versao, motor), encoding="utf-8", newline="\n")
    print(saida)


main()
