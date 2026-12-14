# Código-fonte do motor FAVELA / FAVELA engine source

Esta pasta é o **código-fonte correspondente** ao `favela-motor.exe` do instalador **0.6.14** (motor **FAVELA-31**), como exige a GPL-3.0. É a árvore do commit **e9e8a21** (`e9e8a21a1a829744aed8614995cea09ad2eac82e`) do ramo de integração do projeto (apenas os arquivos versionados), **sem** `target/`, sem tabelas BCPack, sem shaders do jogo (nem corrigidos nem traduzidos) e sem arquivos de nenhum jogo.

This folder is the **corresponding source** of the `favela-motor.exe` in installer **0.6.14** (engine **FAVELA-31**), as the GPL-3.0 requires: the tree of commit **e9e8a21** (`e9e8a21a1a829744aed8614995cea09ad2eac82e`) of the project's integration branch (tracked files only), **without** `target/`, BCPack tables, any of the game's shaders (corrected or translated) and any game file.

Diferenças em relação ao commit (só textos, para não publicar caminhos do PC de desenvolvimento): (1) um texto de teste em `crates/larp-hle/src/modules/saveinfo.rs` perdeu o nome de uma pasta de pacote do Windows; (2) em `crates/larp-gpu/src/achievements.rs`, `overlay.rs`, `splash.rs` e `framewarp.rs` (um teste), e em comentários de `crates/larp-game/src/profiles.rs` e `perfis-qualidade.ini`, os caminhos de desenvolvimento `D:\…` viraram `X:\favela\…`. O `perfis-qualidade.ini` entra no executável (`include_str!`): no binário, essa linha de comentário ainda traz o caminho original; os valores são os mesmos.

Differences from the commit (text only, so that no development-PC paths are published): (1) a test string in `saveinfo.rs` lost a Windows package folder name; (2) in `achievements.rs`, `overlay.rs`, `splash.rs` and `framewarp.rs` (one test), and in comments of `profiles.rs` and `perfis-qualidade.ini`, development paths `D:\…` became `X:\favela\…`. `perfis-qualidade.ini` is embedded in the executable (`include_str!`): in the binary that comment line still has the original path; the values are the same.

## Compilar / Build

- Rust na versão de `rust-toolchain.toml`, ferramentas C++ do MSVC e um Windows SDK. Veja `README.md` e `docs/setup-and-quickstart.md` (herdados do ReLarpory).
- O binário do instalador foi compilado com `cargo build --locked --release -p larp --features external-tables --target x86_64-pc-windows-msvc` e `RUSTFLAGS` com `--remap-path-prefix` (para não gravar a pasta do usuário). Isso muda só os textos de caminho dentro do binário, não o funcionamento.
- A compilação precisa de uma **tabela BCPack sua**, em `crates/larp-formats/src/bcpack-tables.bin` (ignorada pelo git), ou compile com `--features external-tables` e ponha a tabela ao lado do executável (ou em `%LOCALAPPDATA%\FAVELA\bcpack\`). A tabela **não** é distribuída aqui.
- Os arquivos `by_hash/code.rs`, `by_hash/defrag_scan.rs` e `sites/table.rs` são propositalmente (quase) vazios: nenhuma tabela de código do jogo é guardada.

## Portes desta versão / Ports in this version

O motor FAVELA-31 traz portes (GPL-3.0) de [larpcity/larp](https://github.com/larpcity/larp) e ideias e trechos de [skuza-oss/vodka](https://github.com/skuza-oss/vodka). Cada commit diz de onde veio e quem escreveu; a lista está em [CREDITOS.md](../CREDITOS.md). Os nomes e hashes dos comandos de script e dos modelos usados pelos mods do F10 (`crates/larp-hle/src/natives.rs` e `mods_peds.rs`) vêm do NativeDB do ScriptHook VI (CC BY 4.0); as marcas brancas em `crates/larp-gpu/src/menu/marcas/` são do Simple Icons (CC0).

The FAVELA-31 engine carries ports (GPL-3.0) from larpcity/larp and ideas and parts from skuza-oss/vodka; each commit names its source and author, and the list is in [CREDITOS.md](../CREDITOS.md). The script command and model names and hashes used by the F10 mods come from ScriptHook VI's NativeDB (CC BY 4.0); the white marks in `crates/larp-gpu/src/menu/marcas/` are from Simple Icons (CC0).

O arquivo `crates/larp-gpu/src/extras.rs` só carrega dois extras **não oficiais** que o jogador baixa por conta própria das páginas dos próprios projetos (o DLSS INT8 Accelerator de sdli1995, `sdli1995/dlssg_for_sm86`, e o Universal MFG-Unlocker de dashdogy, `dashdogy/MFG-Unlocker`), conferidos pelo SHA-256 antes de carregar e desligados por padrão. Nenhum dos dois está nesta pasta nem no instalador.

`crates/larp-gpu/src/extras.rs` only loads two **unofficial** extras the player downloads on their own from the projects' own pages (sdli1995's DLSS INT8 Accelerator, `sdli1995/dlssg_for_sm86`, and dashdogy's Universal MFG-Unlocker, `dashdogy/MFG-Unlocker`), checked by SHA-256 before loading and off by default. Neither is in this folder or in the installer.

O `README.md`, o `CHANGELOG.md` e os `docs/` desta pasta são do projeto de origem (ReLarpory), com a sua licença e os seus créditos; veja também [CREDITOS.md](../CREDITOS.md).
