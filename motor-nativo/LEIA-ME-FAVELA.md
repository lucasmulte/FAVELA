# Código-fonte do motor nativo do FAVELA / FAVELA native engine source

Código-fonte correspondente ao `emulador/nativo/favela-nativo.exe` do instalador **0.7.2**, commit `e7959c9694ee4718513eee0333a7d48da25ca3c9`, como exige a GPL-3.0. Feito a partir do Tequila e do Tequila-FPS (GPL-3.0-or-later); autores e licenças em `CREDITS.md`, `ATTRIBUTION.md` e `LICENSE`. O que mudou está em `FAVELA-LEIA.md`.

Corresponding source of `emulador/nativo/favela-nativo.exe` in the **0.7.2** installer, commit `e7959c9694ee4718513eee0333a7d48da25ca3c9`, as the GPL-3.0 requires. Based on Tequila and Tequila-FPS (GPL-3.0-or-later); authors and licences in `CREDITS.md`, `ATTRIBUTION.md` and `LICENSE`.

## Compilar / Build

Três passos, com `--locked --release --target x86_64-pc-windows-msvc`: em `native/`, `cargo build -p tequila-game --lib` e `cargo build -p tequila-game --bin tequila-native` (`RUSTFLAGS=-C target-cpu=x86-64-v3`); depois, na raiz, `cargo build -p larp --features native-pack` com `TEQUILA_NATIVE_DIR` apontando para a pasta com `tequila_native.dll` e `tequila-native.exe`.

Three steps, same flags: the library and the tool in `native/`, then the root with `TEQUILA_NATIVE_DIR` set to the folder holding both files.

Caminhos do PC de desenvolvimento foram trocados em / Development-PC paths were replaced in: `native/crates/tequila-pc/src/funcoes/saveinfo.rs`.
