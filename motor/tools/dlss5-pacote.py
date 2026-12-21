#!/usr/bin/env python3
"""DLSS 5 no pacote: as linhas do VERSAO.txt e a trava do empacotador.

  python -I tools/dlss5-pacote.py linhas              as linhas deste codigo, para o VERSAO.txt
  python -I tools/dlss5-pacote.py confere <pasta>     a pasta final, antes do instalador (e o instalador extraido, depois)
  python -I tools/dlss5-pacote.py autoteste

`dlss5=1`: o motor entende a chave `dlss5` e o lancador mostra a linha. `dlss5_imagem=1`: a imagem foi provada e a chave
pode ser ligada; so sai com `PICTURE_PROVEN = true` em crates/larp-gpu/src/nr.rs.

`confere` recusa a pasta (saida 1) se houver nela um arquivo do DLSS 5, com qualquer nome (pelo nome, pelos hashes
conhecidos ou pelo nome interno da DLL), um motor compilado com `dlss5-experimento`, ou se o VERSAO.txt disser outra coisa que o codigo. Nenhuma rota de
distribuicao esta aprovada: por isso nao ha excecao aqui.
"""
import hashlib
import re
import sys
import tempfile
from pathlib import Path

CODIGO = Path(__file__).resolve().parent.parent / "crates/larp-gpu/src/nr.rs"
NOMES = re.compile(r"dlss[_.-]?nr", re.I)
HASHES = {
    "2bc19bc09a7b89dd44f73e2ac0108fcc586e2154bdd0830f242f4f040e28789f",  # nvngx_dlssnr.dll 310.9.16.0
    "a300806215c0cada2de0bec822b30b62a0d12ed583ad827982056b9c6781d7c1",  # sl.dlss_nr.dll 2.14.16.0
}
# So o motor do experimento tem este nome dentro (nr_final/proof.rs): ele passa por cima da trava da opcao.
EXPERIMENTO = b"LARP_DLSS5_PROVA_CADA_S"
# O nome interno ("InternalName"/"OriginalFilename") fica em UTF-16 no recurso de versao da DLL, mesmo renomeada.
INTERNOS = [f"{campo}\0".encode("utf-16-le") for campo in ("InternalName", "OriginalFilename", "FileDescription")]


def provada(codigo):
    m = re.search(r"^pub const PICTURE_PROVEN: bool = (true|false);", codigo, re.M)
    if not m:
        raise SystemExit("PICTURE_PROVEN nao achado em nr.rs")
    return m.group(1) == "true"


def linhas(codigo):
    return ["dlss5=1"] + (["dlss5_imagem=1"] if provada(codigo) else [])


def nome_interno(dados):
    for campo in INTERNOS:
        i = dados.find(campo)
        while i >= 0:
            if NOMES.search(dados[i : i + 200].decode("utf-16-le", "ignore")):
                return True
            i = dados.find(campo, i + 2)
    return False


def confere(pasta, codigo):
    erros, versoes = [], []
    for f in sorted(p for p in pasta.rglob("*") if p.is_file()):
        rel = f.relative_to(pasta)
        if f.name.lower() == "versao.txt":
            versoes.append((rel, f.read_text(encoding="utf-8-sig", errors="replace").splitlines()))
            continue
        if NOMES.search(f.name):
            erros.append(f"{rel}: arquivo do DLSS 5 no pacote (nome)")
            continue
        dados = f.read_bytes()
        if hashlib.sha256(dados).hexdigest() in HASHES:
            erros.append(f"{rel}: arquivo do DLSS 5 no pacote (hash)")
        elif dados[:2] == b"MZ" and nome_interno(dados):
            erros.append(f"{rel}: arquivo do DLSS 5 no pacote (nome interno)")
        elif EXPERIMENTO in dados:
            erros.append(f"{rel}: motor compilado com dlss5-experimento, que nunca vai no pacote")
    if not versoes:
        erros.append("sem VERSAO.txt")
    certas = set(linhas(codigo))
    for rel, texto in versoes:
        # (O lancador nao distingue maiusculas nem espacos em volta do `=`.)
        tem = {"=".join(p.strip().lower() for p in x.split("=", 1)) for x in texto if x.strip().lower().startswith("dlss5")}
        # Sem linha nenhuma o lancador nao mostra a opcao: permitido. `dlss5_imagem` sem `dlss5`, nunca.
        if tem and tem != certas:
            erros.append(f"{rel}: diz {sorted(tem)}, o codigo diz {sorted(certas)}")
    return erros


def autoteste():
    nao, sim = "x\npub const PICTURE_PROVEN: bool = false;\n", "pub const PICTURE_PROVEN: bool = true;\n"
    assert linhas(nao) == ["dlss5=1"] and linhas(sim) == ["dlss5=1", "dlss5_imagem=1"]
    assert linhas(CODIGO.read_text(encoding="utf-8"))[0] == "dlss5=1"
    interno = b"MZ" + bytes(64) + INTERNOS[0] + "nvngx_dlssnr\0".encode("utf-16-le")
    outra = b"MZ" + bytes(64) + INTERNOS[0] + "nvngx_dlss\0".encode("utf-16-le")
    casos = [
        ("limpo", {"VERSAO.txt": b"favela\ndlss5=1\n", "emulador/nvngx.txt": b"a", "outra.dll": outra}, nao, 0),
        ("sem a linha", {"VERSAO.txt": b"favela\n"}, nao, 0),
        ("pelo nome", {"VERSAO.txt": b"favela\n", "emulador/nvngx_dlssnr.dll": b"MZ"}, nao, 1),
        ("o plugin", {"VERSAO.txt": b"favela\n", "emulador/streamline/sl.dlss_nr.dll": b"MZ"}, nao, 1),
        ("renomeado", {"VERSAO.txt": b"favela\n", "dados.bin": interno}, nao, 1),
        ("imagem sem prova", {"VERSAO.txt": b"favela\r\ndlss5=1\r\ndlss5_imagem=1\r\n"}, nao, 1),
        ("imagem sem prova, escrita de outro jeito", {"VERSAO.txt": b"favela\ndlss5=1\nDLSS5_IMAGEM = 1\n"}, nao, 1),
        ("motor do experimento", {"VERSAO.txt": b"favela\n", "emulador/favela-motor.exe": b"MZ" + EXPERIMENTO}, nao, 1),
        ("prova sem a linha", {"VERSAO.txt": b"favela\ndlss5=1\n"}, sim, 1),
        ("provada", {"VERSAO.txt": b"favela\ndlss5=1\ndlss5_imagem=1\n"}, sim, 0),
        ("sem VERSAO", {"a.txt": b"a"}, nao, 1),
    ]
    for nome, arquivos, codigo, erros in casos:
        with tempfile.TemporaryDirectory() as t:
            for rel, dados in arquivos.items():
                (Path(t) / rel).parent.mkdir(parents=True, exist_ok=True)
                (Path(t) / rel).write_bytes(dados)
            achou = confere(Path(t), codigo)
            assert len(achou) == erros, (nome, achou)
    print(f"autoteste: ok ({len(casos)} pastas)")


def main(argv):
    if argv == ["autoteste"]:
        autoteste()
    elif argv == ["linhas"]:
        print("\n".join(linhas(CODIGO.read_text(encoding="utf-8"))))
    elif len(argv) == 2 and argv[0] == "confere" and Path(argv[1]).is_dir():
        erros = confere(Path(argv[1]), CODIGO.read_text(encoding="utf-8"))
        print("\n".join(erros) or "DLSS 5: pasta limpa, VERSAO.txt de acordo com o codigo")
        return 1 if erros else 0
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
