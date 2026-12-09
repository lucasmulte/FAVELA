# Código-fonte do motor FAVELA / FAVELA engine source

Esta pasta é o **código-fonte correspondente** ao `favela-motor.exe` do instalador **0.6.3** (motor FAVELA-12), como exige a GPL-3.0. É a árvore do commit **aa642a3** do ramo `favela/larp-portes` do projeto (apenas os arquivos versionados), **sem** `target/`, sem tabelas BCPack, sem shaders corrigidos do jogo e sem arquivos de nenhum jogo.

This folder is the **corresponding source** of the `favela-motor.exe` in installer **0.6.3** (engine FAVELA-12), as the GPL-3.0 requires: the tree of commit **aa642a3** of the project's `favela/larp-portes` branch (tracked files only), **without** `target/`, BCPack tables, the game's corrected shaders and any game file.

Diferenças em relação ao commit (só textos, para não publicar caminhos do PC de desenvolvimento): (1) um texto de teste em `crates/larp-hle/src/modules/saveinfo.rs` perdeu o nome de uma pasta de pacote do Windows; (2) em `crates/larp-gpu/src/achievements.rs`, `overlay.rs` e `splash.rs`, os caminhos de desenvolvimento `D:\GAME\…` (pastas de teste e de imagem de prévia) viraram `X:avela\…`. / Differences from the commit (text only, so that no development-PC paths are published): (1) a test string in `saveinfo.rs` lost a Windows package folder name; (2) in `achievements.rs`, `overlay.rs` and `splash.rs`, development paths `D:\GAME\…` became `X:avela\…`.

## Compilar / Build

- Rust na versão de `rust-toolchain.toml`, ferramentas C++ do MSVC e um Windows SDK. Veja `README.md` e `docs/setup-and-quickstart.md` (herdados do ReLarpory).
- A compilação precisa de uma **tabela BCPack sua**, em `crates/larp-formats/src/bcpack-tables.bin` (ignorada pelo git), ou compile com `--features external-tables` e ponha a tabela ao lado do executável. A tabela **não** é distribuída aqui.
- Os arquivos `by_hash/code.rs`, `by_hash/defrag_scan.rs` e `sites/table.rs` são propositalmente (quase) vazios: nenhuma tabela de código do jogo é guardada.

O `README.md`, o `CHANGELOG.md` e os `docs/` desta pasta são do projeto de origem (ReLarpory), com a sua licença e os seus créditos; veja também [CREDITOS.md](../CREDITOS.md).
