# Créditos e licenças / Credits and licenses

O motor FAVELA é **trabalho de outras pessoas com mais coisas por cima**. Sem esses projetos, nada disto existiria. / The FAVELA engine is **other people's work with more on top**. Without these projects none of this would exist.

## A cadeia do motor / The engine's chain (GPL-3.0)

| Projeto / Project | Quem / Who | O que veio de lá / What came from there |
|---|---|---|
| [VIctory](https://github.com/Marvisak/VIctory) | Marvisak e colaboradores | A base: carregador, serviços de execução, back end Direct3D 12 e recompilador de shaders / the base: loader, runtime services, Direct3D 12 back end and shader recompiler |
| [larp](https://github.com/gamingwithhomie/larp) (também em / also at [larpcity/larp](https://github.com/larpcity/larp)) | gamingwithhomie, larpcity | O motor "LARP", em que o FAVELA se baseia / the "LARP" engine FAVELA builds on |
| [larp-amd](https://github.com/iceboerg00/larp-amd) | iceboerg00 | Fork para placas AMD / fork for AMD cards |
| [ReLarpory](https://github.com/benni2250/ReLarpory) | benni2250 | Fork com ultrawide Hor+ e otimizações de CPU/GPU / fork with Hor+ ultrawide and CPU/GPU optimizations |
| [Darner](https://github.com/tyr0nsur/Darner) | tyr0nsur e colaboradores / contributors | Mouse e teclado, e a cadeia de ray tracing por hardware que o motor cita / mouse and keyboard, and the hardware ray-tracing chain the engine cites |
| [ReVIctory](https://github.com/ReTerryDavis/ReVIctory) | ReTerryDavis | Fork de que o README do motor também parte / fork the engine's README also comes from |
| [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide) | outcome | Ideia de ultrawide / ultrawide idea |

O histórico de commits em [`motor/`](motor/) e o `README.md` e o `CHANGELOG.md` do motor, dentro dessa pasta, trazem os nomes e os créditos mais detalhados. Foram trechos portados com crédito do VIctory-NVIDIA (GPL-3.0), que também é citado lá. / The commit history in [`motor/`](motor/) and the engine's own `README.md` and `CHANGELOG.md` inside it carry the more detailed names and credits. Some parts were ported with credit from VIctory-NVIDIA (GPL-3.0), also cited there.

## Outros / Others

- **Z-ROX / XTrainerVI** (Zettrox): o carregador de mods e o suporte a trainers citam o trabalho do Z-ROX e de XTrainerVI (via Darner) nos comentários do código. / The mods loader and trainer support cite the work of Z-ROX and XTrainerVI (via Darner) in the code comments.
- **Controle DualSense**: o código de HID do PlayStation do motor cita o trabalho da comunidade sobre dongles e efeitos adaptativos (DS5Dongle/SAxense, conforme o comentário de cada arquivo). / The engine's PlayStation HID code cites community work on dongles and adaptive effects (DS5Dongle/SAxense, as each file's comment says).
- **D3D12 Memory Allocator** (AMD GPUOpen, MIT), **SDL3** (zlib), **DirectX Shader Compiler** (LLVM/UIUC): bibliotecas usadas / libraries used. A lista completa das bibliotecas Rust, com a licença de cada uma, vai no instalador em `licenses\bibliotecas-rust.txt`.
- **NVIDIA Streamline** (MIT) e as DLLs **DLSS / DLSS Frame Generation / Reflex** (licença própria da NVIDIA): ver `licenses\nvidia\` no instalador. As `nvngx_*` não vêm no instalador. / See `licenses\nvidia\` in the installer. The `nvngx_*` files are not in the installer.
- **Manrope** (fonte / font): SIL Open Font License 1.1.
- Partes do FAVELA foram escritas com ajuda de ferramentas de IA (Claude, da Anthropic, e OpenAI Codex). A arte do lançador foi desenhada em código ou gerada com ferramenta de IA generativa, com personagens originais; **nenhuma captura nem arte de jogo foi usada**. / Parts of FAVELA were written with the help of AI tools (Claude by Anthropic, and OpenAI Codex). The launcher art was drawn in code or generated with a generative-AI tool, with original characters; **no game screenshot or art was used**.

## Licença / License

- **Motor / Engine:** GPL-3.0-or-later ([LICENSE](LICENSE)).
- **Instalador e lançador:** veja `licenses\` dentro da instalação. / See `licenses\` inside the installation.

Se faltar o seu crédito, abra uma issue e corrigimos. / If your credit is missing, open an issue and we will fix it.
