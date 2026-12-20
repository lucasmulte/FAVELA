# Código-fonte do motor FAVELA / FAVELA engine source

Esta pasta é o **código-fonte correspondente** ao `favela-motor.exe` do instalador **0.6.20** e do **0.6.21** (motor **FAVELA-37**), como exige a GPL-3.0. É a árvore do commit **3067ab3** (`3067ab39851572f401c2eb2b66f6d81e000d9f3f`) do ramo de integração do projeto (apenas os arquivos versionados), **sem** `target/`, sem tabelas BCPack, sem shaders do jogo (nem corrigidos nem traduzidos) e sem arquivos de nenhum jogo.

This folder is the **corresponding source** of the `favela-motor.exe` in installer **0.6.20** and **0.6.21** (engine **FAVELA-37**), as the GPL-3.0 requires: the tree of commit **3067ab3** (`3067ab39851572f401c2eb2b66f6d81e000d9f3f`) of the project's integration branch (tracked files only), **without** `target/`, BCPack tables, any of the game's shaders (corrected or translated) and any game file.

Diferenças em relação ao commit (só textos, para não publicar caminhos do PC de desenvolvimento): os caminhos de desenvolvimento `D:\…` viraram `X:\favela…` (comentários, documentação e alguns testes), um texto de teste perdeu o nome de uma pasta de pacote do Windows, e os finais de linha estão em LF. O `perfis-qualidade.ini` entra no executável (`include_str!`): no binário, essa linha de comentário ainda traz o caminho original; os valores são os mesmos. Arquivos tocados:

Differences from the commit (text only, so that no development-PC paths are published): development paths `D:\…` became `X:\favela…` (comments, docs and a few tests), a test string lost a Windows package folder name, and line endings are LF. `perfis-qualidade.ini` is embedded in the executable (`include_str!`): in the binary that comment line still has the original path; the values are the same. Files touched:

- `crates/larp-game/src/perfis-qualidade.ini`: caminho de desenvolvimento -> X:/favela (1x)
- `crates/larp-game/src/profiles.rs`: caminho de desenvolvimento -> X:/favela (1x)
- `crates/larp-game/src/prompts/TECLAS-LEIA.md`: caminho de desenvolvimento -> X:\favela (2x)
- `crates/larp-game/src/prompts/svg.rs`: caminho de desenvolvimento -> X:\favela (1x)
- `crates/larp-gpu/src/achievements.rs`: caminho de desenvolvimento -> X:\favela (1x)
- `crates/larp-gpu/src/framewarp.rs`: caminho de desenvolvimento -> X:\favela (1x)
- `crates/larp-gpu/src/menu/look.rs`: caminho de desenvolvimento -> X:\favela (1x)
- `crates/larp-gpu/src/menu/marcas/LEIA.md`: caminho de desenvolvimento -> X:/favela (1x)
- `crates/larp-gpu/src/menu/render_check.rs`: caminho de desenvolvimento -> X:\favela (1x)
- `crates/larp-gpu/src/overlay.rs`: caminho de desenvolvimento -> X:\favela (2x)
- `crates/larp-gpu/src/splash.rs`: caminho de desenvolvimento -> X:\favela (3x)
- `crates/larp-hle/src/modules/saveinfo.rs`: pasta de pacote do Windows -> App_x (1x)
- `docs/f10-inventario.md`: caminho de desenvolvimento -> X:\favela (1x)

Fora desta pasta / Left out of this folder:

- `docs/dlss5-design.md`: documento de projeto de uma função desligada; não entra na compilação

## Compilar / Build

- Rust na versão de `rust-toolchain.toml`, ferramentas C++ do MSVC e um Windows SDK. Veja `README.md` e `docs/setup-and-quickstart.md` (herdados do ReLarpory).
- Esta fonte foi publicada depois do instalador, na 0.6.25. O binário foi compilado com `cargo build --locked --release -p larp --features external-tables --target x86_64-pc-windows-msvc`.
- A compilação precisa de uma **tabela BCPack sua**, em `crates/larp-formats/src/bcpack-tables.bin` (ignorada pelo git), ou compile com `--features external-tables` e ponha a tabela ao lado do executável (ou em `%LOCALAPPDATA%\FAVELA\bcpack\`). A tabela **não** é distribuída aqui.

- Rust at the version in `rust-toolchain.toml`, the MSVC C++ tools and a Windows SDK. See `README.md` and `docs/setup-and-quickstart.md` (inherited from ReLarpory).
- This source was published after the installer, with 0.6.25. The binary was built with `cargo build --locked --release -p larp --features external-tables --target x86_64-pc-windows-msvc`.
- Building needs **your own BCPack table** in `crates/larp-formats/src/bcpack-tables.bin` (ignored by git), or build with `--features external-tables` and put the table beside the executable (or in `%LOCALAPPDATA%\FAVELA\bcpack\`). The table is **not** distributed here.
