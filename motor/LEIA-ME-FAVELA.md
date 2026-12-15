# Código-fonte do motor FAVELA / FAVELA engine source

Esta pasta é o **código-fonte correspondente** ao `favela-motor.exe` do instalador **0.6.17** (motor **FAVELA-33**), como exige a GPL-3.0. É a árvore do commit **0a4e615** (`0a4e615e34ffb9b7268d16ecac68aa332632ad67`) do ramo de integração do projeto (apenas os arquivos versionados), **sem** `target/`, sem tabelas BCPack, sem shaders do jogo (nem corrigidos nem traduzidos) e sem arquivos de nenhum jogo.

This folder is the **corresponding source** of the `favela-motor.exe` in installer **0.6.17** (engine **FAVELA-33**), as the GPL-3.0 requires: the tree of commit **0a4e615** (`0a4e615e34ffb9b7268d16ecac68aa332632ad67`) of the project's integration branch (tracked files only), **without** `target/`, BCPack tables, any of the game's shaders (corrected or translated) and any game file.

Diferenças em relação ao commit (só textos, para não publicar caminhos do PC de desenvolvimento): (1) um texto de teste em `crates/larp-hle/src/modules/saveinfo.rs` perdeu o nome de uma pasta de pacote do Windows; (2) em `crates/larp-gpu/src/achievements.rs`, `overlay.rs`, `splash.rs` e `framewarp.rs` (um teste), em comentários de `crates/larp-game/src/profiles.rs` e `perfis-qualidade.ini` e em `crates/larp-gpu/src/menu/marcas/LEIA.md`, os caminhos de desenvolvimento `D:\…` viraram `X:\favela\…`; (3) os finais de linha estão em LF. O `perfis-qualidade.ini` entra no executável (`include_str!`): no binário, essa linha de comentário ainda traz o caminho original; os valores são os mesmos.

Differences from the commit (text only, so that no development-PC paths are published): (1) a test string in `saveinfo.rs` lost a Windows package folder name; (2) in `achievements.rs`, `overlay.rs`, `splash.rs` and `framewarp.rs` (one test), in comments of `profiles.rs` and `perfis-qualidade.ini`, and in `menu/marcas/LEIA.md`, development paths `D:\…` became `X:\favela\…`; (3) line endings are LF. `perfis-qualidade.ini` is embedded in the executable (`include_str!`): in the binary that comment line still has the original path; the values are the same.

## Compilar / Build

- Rust na versão de `rust-toolchain.toml`, ferramentas C++ do MSVC e um Windows SDK. Veja `README.md` e `docs/setup-and-quickstart.md` (herdados do ReLarpory).
- O binário do instalador foi compilado com `cargo build --locked --release -p larp --features external-tables --target x86_64-pc-windows-msvc` e `RUSTFLAGS` com `--remap-path-prefix` (para não gravar a pasta do usuário). Isso muda só os textos de caminho dentro do binário, não o funcionamento.
- A compilação precisa de uma **tabela BCPack sua**, em `crates/larp-formats/src/bcpack-tables.bin` (ignorada pelo git), ou compile com `--features external-tables` e ponha a tabela ao lado do executável (ou em `%LOCALAPPDATA%\FAVELA\bcpack\`). A tabela **não** é distribuída aqui.
