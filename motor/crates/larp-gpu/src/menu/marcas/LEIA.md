# Marcas do menu F10 (13/12/2026)

Imagens brancas com transparência, 64 px de altura, embutidas no programa (`MARKS` em `crates/larp-gpu/src/menu.rs`). O menu as pinta na cor do texto, translúcidas.

- `marca-nvidia.png`, `marca-amd.png`, `marca-xbox.png`, `marca-ps.png`: os caminhos SVG do Simple Icons 11.15.0 (CC0 1.0, https://github.com/simple-icons/simple-icons), os mesmos que o lançador desenha (`Favela.Launcher/UI/Marcas.cs`). As marcas identificam os produtos das empresas donas delas.
- `marca-pc.png`: um monitor desenhado por nós.

Feitas com o WPF (PowerShell `-STA`): cada caminho vira `Geometry`, escalado para 64 px de altura sem margem, preenchido de branco num `RenderTargetBitmap` Pbgra32 e salvo em PNG.
