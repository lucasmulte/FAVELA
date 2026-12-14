# Código-fonte do motor FAVELA / FAVELA engine source

Esta pasta é o **código-fonte correspondente** ao `favela-motor.exe` do instalador **0.6.15** (motor **FAVELA-32**), como exige a GPL-3.0. É a árvore do commit **724bac8** (`724bac84e4ccd95f70bfeac404d05b8846a43988`) do ramo de integração do projeto (apenas os arquivos versionados), **sem** `target/`, sem tabelas BCPack, sem shaders do jogo (nem corrigidos nem traduzidos) e sem arquivos de nenhum jogo.

This folder is the **corresponding source** of the `favela-motor.exe` in installer **0.6.15** (engine **FAVELA-32**), as the GPL-3.0 requires: the tree of commit **724bac8** (`724bac84e4ccd95f70bfeac404d05b8846a43988`) of the project's integration branch (tracked files only), **without** `target/`, BCPack tables, any of the game's shaders (corrected or translated) and any game file.

Diferenças em relação ao commit (só textos, para não publicar caminhos do PC de desenvolvimento): (1) um texto de teste em `crates/larp-hle/src/modules/saveinfo.rs` perdeu o nome de uma pasta de pacote do Windows; (2) em `crates/larp-gpu/src/achievements.rs`, `overlay.rs`, `splash.rs` e `framewarp.rs` (um teste), em comentários de `crates/larp-game/src/profiles.rs` e `perfis-qualidade.ini` e em `crates/larp-gpu/src/menu/marcas/LEIA.md`, os caminhos de desenvolvimento `D:\…` viraram `X:\favela\…`; (3) os finais de linha estão em LF. O `perfis-qualidade.ini` entra no executável (`include_str!`): no binário, essa linha de comentário ainda traz o caminho original; os valores são os mesmos.

Differences from the commit (text only, so that no development-PC paths are published): (1) a test string in `saveinfo.rs` lost a Windows package folder name; (2) in `achievements.rs`, `overlay.rs`, `splash.rs` and `framewarp.rs` (one test), in comments of `profiles.rs` and `perfis-qualidade.ini`, and in `menu/marcas/LEIA.md`, development paths `D:\…` became `X:\favela\…`; (3) line endings are LF. `perfis-qualidade.ini` is embedded in the executable (`include_str!`): in the binary that comment line still has the original path; the values are the same.

## Compilar / Build

- Rust na versão de `rust-toolchain.toml`, ferramentas C++ do MSVC e um Windows SDK. Veja `README.md` e `docs/setup-and-quickstart.md` (herdados do ReLarpory).
- O binário do instalador foi compilado com `cargo build --locked --release -p larp --features external-tables --target x86_64-pc-windows-msvc` e `RUSTFLAGS` com `--remap-path-prefix` (para não gravar a pasta do usuário). Isso muda só os textos de caminho dentro do binário, não o funcionamento.
- A compilação precisa de uma **tabela BCPack sua**, em `crates/larp-formats/src/bcpack-tables.bin` (ignorada pelo git), ou compile com `--features external-tables` e ponha a tabela ao lado do executável (ou em `%LOCALAPPDATA%\FAVELA\bcpack\`). A tabela **não** é distribuída aqui.
- Os arquivos `by_hash/code.rs`, `by_hash/defrag_scan.rs` e `sites/table.rs` são propositalmente (quase) vazios: nenhuma tabela de código do jogo é guardada.

## Portes desta versão / Ports in this version

O motor FAVELA-32 traz portes (GPL-3.0) de [larpcity/larp](https://github.com/larpcity/larp), de [skuza-oss/vodka](https://github.com/skuza-oss/vodka) (v0.7.1), de [iceboerg00/larp-amd](https://github.com/iceboerg00/larp-amd) e de VGLALALA/vodka-rdna (GPL-3.0-or-later). Cada commit diz de onde veio e quem escreveu; a lista está em [CREDITOS.md](../CREDITOS.md). Os nomes e hashes dos comandos de script e dos modelos usados pelos mods do F10 (`crates/larp-hle/src/natives.rs` e `mods_peds.rs`) vêm do NativeDB do ScriptHook VI (CC BY 4.0); as marcas brancas em `crates/larp-gpu/src/menu/marcas/` são desenhos próprios do passe de design 042 do Codex (traços numa grade 24 × 24, não os logotipos das empresas; nas versões anteriores eram do Simple Icons, CC0).

The FAVELA-32 engine carries ports (GPL-3.0) from larpcity/larp, skuza-oss/vodka (v0.7.1), iceboerg00/larp-amd and VGLALALA/vodka-rdna (GPL-3.0-or-later); each commit names its source and author, and the list is in [CREDITOS.md](../CREDITOS.md). The script command and model names and hashes used by the F10 mods come from ScriptHook VI's NativeDB (CC BY 4.0); the white marks in `crates/larp-gpu/src/menu/marcas/` are our own drawings from Codex's design pass 042 (strokes on a 24 × 24 grid, not the companies' logos; in earlier versions they were Simple Icons, CC0).

## Intel XeSS

Os arquivos `crates/larp-gpu/src/xess.rs` (XeSS Super Resolution) e `crates/larp-gpu/src/xefg.rs` (XeSS Frame Generation com XeLL) só **carregam as DLLs oficiais do XeSS da Intel** (`libxess.dll`, `libxess_fg.dll`, `libxell.dll`), que o lançador baixa do lançamento oficial da Intel ([intel/xess](https://github.com/intel/xess)), sem modificar, com a licença da Intel ao lado. As DLLs **nunca** vêm nesta pasta nem no instalador. As estruturas foram conferidas com os cabeçalhos MIT da Intel, sem copiar o texto deles. Intel, XeSS e o logotipo da Intel são marcas da Intel Corporation; o FAVELA não é patrocinado nem endossado pela Intel.

`crates/larp-gpu/src/xess.rs` (XeSS Super Resolution) and `crates/larp-gpu/src/xefg.rs` (XeSS Frame Generation with XeLL) only **load Intel's official XeSS DLLs** (`libxess.dll`, `libxess_fg.dll`, `libxell.dll`), which the launcher downloads from Intel's official release ([intel/xess](https://github.com/intel/xess)), unmodified, with Intel's licence beside them. The DLLs are **never** in this folder or in the installer. The structures were checked against Intel's MIT headers without copying their text. Intel, XeSS and the Intel logo are trademarks of Intel Corporation; FAVELA is neither sponsored nor endorsed by Intel.

## Extras não oficiais / Unofficial extras

O arquivo `crates/larp-gpu/src/extras.rs` só carrega dois extras **não oficiais** que o jogador baixa por conta própria das páginas dos próprios projetos (o DLSS INT8 Accelerator de sdli1995, `sdli1995/dlssg_for_sm86`, e o Universal MFG-Unlocker de dashdogy, `dashdogy/MFG-Unlocker`), conferidos pelo SHA-256 antes de carregar e desligados por padrão. Fora das placas que os autores suportam, só com `LARP_EXTRAS_ANY_GPU=1`, que o lançador põe depois de o jogador confirmar um aviso, e só em placa NVIDIA. Nenhum dos dois está nesta pasta nem no instalador.

`crates/larp-gpu/src/extras.rs` only loads two **unofficial** extras the player downloads on their own from the projects' own pages (sdli1995's DLSS INT8 Accelerator, `sdli1995/dlssg_for_sm86`, and dashdogy's Universal MFG-Unlocker, `dashdogy/MFG-Unlocker`), checked by SHA-256 before loading and off by default. Outside the cards their authors support, only with `LARP_EXTRAS_ANY_GPU=1`, which the launcher sets after the player confirms a warning, and only on an NVIDIA card. Neither is in this folder or in the installer.

O `README.md`, o `CHANGELOG.md` e os `docs/` desta pasta são do projeto de origem (ReLarpory), com a sua licença e os seus créditos; veja também [CREDITOS.md](../CREDITOS.md).
