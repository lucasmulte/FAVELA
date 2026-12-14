# Marcas do menu F10 (14/12/2026, desenho 042)

Imagens brancas com transparência, 64 × 64 px, embutidas no programa (`MARKS` em `crates/larp-gpu/src/menu.rs`). O menu as pinta na cor do texto, translúcidas, sobre o painel escuro opaco do F10 (nunca sobre cena clara sem base): 16 pontos ao lado do nome da aba e 18 ao lado do rótulo da opção (`MARK_TAB` e `MARK_LINE` em `menu/look.rs`).

- Desenhos próprios do Codex (pedido 042 de design, `X:/favela/codex/respostas/042-design/icones/F10/*.svg` e `icones/geometrias.json`): traços numa grade 24 × 24, linha de 1,85 unidades, pontas e junções redondas, sem preenchimento. Não são os logotipos oficiais das empresas; só identificam a tecnologia de cada opção (NVIDIA, AMD, Intel, Xbox, PlayStation, PC), sempre com o nome escrito junto, sem sugerir parceria, patrocínio nem endosso.
- Arquivos: `marca-nvidia.png` (`nvidia`), `marca-amd.png` (`amd`), `marca-intel.png` (`intel`), `marca-xbox.png` (`xbox`), `marca-ps.png` (`ps`), `marca-pc.png` (`pc`).
- Até 13/12 eram os caminhos do Simple Icons 11.15.0 (CC0), 64 px de altura com largura variável; trocados pelos quadrados do desenho 042.

Feitas com o WPF (PowerShell `-STA`): o `path` de cada chave de `geometrias.json` vira `Geometry`, escalado 64/24, com um retângulo transparente 24 × 24 para manter a margem da grade, traçado por uma `Pen` branca de 1,85 (pontas e junções `Round`) num `RenderTargetBitmap` Pbgra32 de 64 × 64 e salvo em PNG RGBA.
