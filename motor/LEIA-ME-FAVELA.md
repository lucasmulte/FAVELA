# Código-fonte do motor FAVELA / FAVELA engine source

Esta pasta é o **código-fonte correspondente** ao `favela-motor.exe` do instalador **0.6.29** (motor **FAVELA-45**), como exige a GPL-3.0. É a árvore do commit **9ff13c6** (`9ff13c6049d485ad7dd6f769e54827cc9615bb89`) do ramo de integração do projeto (apenas os arquivos versionados), **sem** `target/`, sem tabelas BCPack, sem shaders do jogo (nem corrigidos nem traduzidos) e sem arquivos de nenhum jogo.

This folder is the **corresponding source** of the `favela-motor.exe` in installer **0.6.29** (engine **FAVELA-45**), as the GPL-3.0 requires: the tree of commit **9ff13c6** (`9ff13c6049d485ad7dd6f769e54827cc9615bb89`) of the project's integration branch (tracked files only), **without** `target/`, BCPack tables, any of the game's shaders (corrected or translated) and any game file.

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
- `crates/larp-hle/src/audio_watch/patience.rs`: caminho de desenvolvimento -> X:/favela (1x)
- `crates/larp-hle/src/audio_watch/route.rs`: caminho de desenvolvimento -> X:/favela (1x)
- `crates/larp-hle/src/modules/saveinfo.rs`: pasta de pacote do Windows -> App_x (1x)
- `crates/larp-hle/src/settings/menu/desenho/tests.rs`: caminho de desenvolvimento -> X:\favela (1x)
- `crates/larp-hle/src/settings/menu/inicio/tests.rs`: caminho de desenvolvimento -> X:\favela (3x)
- `crates/larp-hle/src/settings/menu/instalados.rs`: caminho de desenvolvimento -> X:\favela (1x)
- `docs/dlss5-design.md`: caminho de desenvolvimento -> X:\favela (1x)
- `tools/dlss5-prova/plano-1a-streamline.json`: caminho de desenvolvimento -> X:\favela (6x)
- `tools/dlss5-prova/plano-1b-pasta.json`: caminho de desenvolvimento -> X:\favela (4x)
- `tools/dlss5-prova/plano-1c-ngx.json`: caminho de desenvolvimento -> X:\favela (3x)
- `tools/dlss5-prova/plano-2-cor.json`: caminho de desenvolvimento -> X:\favela (27x)
- `tools/dlss5-prova/plano-3-movimento-gente-noite.json`: caminho de desenvolvimento -> X:\favela (24x)
- `tools/dlss5-prova/plano-4-tempo.json`: caminho de desenvolvimento -> X:\favela (16x)
- `tools/dlss5-prova/plano-5-desligado.json`: caminho de desenvolvimento -> X:\favela (8x)
- `tools/dlss5-prova/planos.py`: caminho de desenvolvimento -> X:\favela (4x)

## Compilar / Build

- Rust na versão de `rust-toolchain.toml`, ferramentas C++ do MSVC e um Windows SDK. Veja `README.md` e `docs/setup-and-quickstart.md` (herdados do ReLarpory).
- O binário do instalador foi compilado com `cargo build --locked --release -p larp --features external-tables --target x86_64-pc-windows-msvc`, `CARGO_PROFILE_RELEASE_DEBUG=0`, `CARGO_PROFILE_RELEASE_STRIP=symbols` e `RUSTFLAGS` com `--remap-path-prefix` (para não gravar a pasta do usuário). Isso muda só os textos de caminho dentro do binário, não o funcionamento.
- A compilação precisa de uma **tabela BCPack sua**, em `crates/larp-formats/src/bcpack-tables.bin` (ignorada pelo git), ou compile com `--features external-tables` e ponha a tabela ao lado do executável (ou em `%LOCALAPPDATA%\FAVELA\bcpack\`). A tabela **não** é distribuída aqui.

- Rust at the version in `rust-toolchain.toml`, the MSVC C++ tools and a Windows SDK. See `README.md` and `docs/setup-and-quickstart.md` (inherited from ReLarpory).
- The installer's binary was built with `cargo build --locked --release -p larp --features external-tables --target x86_64-pc-windows-msvc`, `CARGO_PROFILE_RELEASE_DEBUG=0`, `CARGO_PROFILE_RELEASE_STRIP=symbols` and `RUSTFLAGS` with `--remap-path-prefix` (so the user's folder is not recorded). That changes only the path strings inside the binary, not how it works.
- Building needs **your own BCPack table** in `crates/larp-formats/src/bcpack-tables.bin` (ignored by git), or build with `--features external-tables` and put the table beside the executable (or in `%LOCALAPPDATA%\FAVELA\bcpack\`). The table is **not** distributed here.
