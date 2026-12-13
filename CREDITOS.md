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
| [vodka](https://github.com/skuza-oss/vodka) | skuza-oss e colaboradores / contributors | Projeto da família larp: ideias e trechos portados com crédito (Reflex 2, reflexos, barras de cinema), ver abaixo / larp-family project: ideas and parts ported with credit, see below |

O histórico de commits em [`motor/`](motor/) e o `README.md` e o `CHANGELOG.md` do motor, dentro dessa pasta, trazem os nomes e os créditos mais detalhados. Foram trechos portados com crédito do VIctory-NVIDIA (GPL-3.0), que também é citado lá. / The commit history in [`motor/`](motor/) and the engine's own `README.md` and `CHANGELOG.md` inside it carry the more detailed names and credits. Some parts were ported with credit from VIctory-NVIDIA (GPL-3.0), also cited there.

## Portes da 0.6.11 (motor FAVELA-28) / Ports in 0.6.11 (engine FAVELA-28)

Todos GPL-3.0, com o autor e o commit de origem na mensagem de cada commit em [`motor/`](motor/). / All GPL-3.0; each commit in [`motor/`](motor/) names its author and source commit.

**[larpcity/larp](https://github.com/larpcity/larp)**, pull requests e autores / pull requests and authors:

| Área / Area | PRs (autor / author) |
|---|---|
| Cache do subrender / subrender cache | #2697 (DriifterSelf) |
| Estabilidade do ray tracing / ray-tracing stability | #5484 (kdima8398-ctrl), #2389 (vanya890), #2911 (Jordanmuss99), #2004 (egemego) |
| Passagem dos heaps / heap pass | #5504 e #5664 (kdima8398-ctrl), #2839 (TreXito) |
| Views de descritores / descriptor views | #5522 (Ortomanic), #3438 (BeegSchmooze), #4910 (s3lverd) |
| Espera dos compiladores e memória / pipeline waits and memory | #4283 (jfm1894), #2469 (BeegSchmooze), #3700 (popgirl993), #3130 (liandraraiane) |
| Mips de texturas / texture mips | #3035 (Anon0ne), #4448 (owsware), #6276 (Yahiake), #4404 (RodriMora), #3092 (muffincobra) |
| Cópias na placa / card copies | #5119 (liam-mcelhaney122), #4620 (cjt42554-crypto), #5399 (qwe4559999), #5470 e #5561 (kdima8398-ctrl), #5400 (qwe4559999) |
| Streamline | #4409 (chrisohearn), #4335 (naitangs) |
| Primeira pessoa / first person | #2767 (reqlay; primeira versão / first version SheppardX, #86) |
| Campo de visão / field of view | `fov.rs` de PsyX84 (#3929, commit de DrinkYourKoolAid, no main por #5804), com as bases por vista da issue #5886 (reqlay, stygia) |
| Câmera do veículo ao centro / vehicle camera auto-center | #134 (r32601366), #153 (greedtv92), linha do Darner |
| Densidade de pedestres e trânsito / crowd and traffic density | #2563 (ZerefDragnee1l) |
| Placas pequenas / small cards | #4574 (iguessrob); medidas de #5887 (Aduh17) e #5256 |
| XAsync | #4913 (s3lverd), que corrige / fixing #4902 |
| Luz indireta em 4 partes / indirect light in four parts | commits de java1202 (2c855224ac e testes) |
| Toques de teclado e mouse / keyboard and mouse taps | commits de Lesloo (7b047157, 34a14b85, a5be5808), correção de byburak3525 (#3364), primeira forma de yyc160, testes de mihalij (#3596); ideia de #3364 e #146 |
| Limite das construções de ray tracing / ray-tracing build bound | #6369 (correção de / fix by DixonEurAnoos, PR de / by gamingwithhomie) |
| Barreiras agrupadas, reserva de buffers do RT, alvos repetidos (chaves desligadas) / barrier coalescing, RT buffer pool, RTV dedup (switches off) | #6316 (Koscheiles) |
| Escritas pequenas no heap numa cópia só (chave desligada) / small heap writes in one copy (switch off) | #6315 (Koscheiles) |
| Amostradores de reserva do heap / sampler heap fallbacks | #4133 (ZerefDragnee1l, da861bfd), pelo porte do vodka #1272 (hajrs) / as ported to vodka #1272 (hajrs) |
| Trava da distância de detalhe / world LOD scale hold | #1937 (deebsy, 58a733c) e a continuação / and its follow-up 68ea643b (Aiden); lugares e variáveis do jogo de / game places and globals from ToLIManl/VIctory-Hydra (ecbd78be7); o limite pela memória da placa veio da medida do / the card-memory cap follows the measurement in #6083 |
| Ideias / ideas | gravação do cache de tradução em segundo plano (depois do / after #6202, 6499127f); guardar todos os pipelines já desenhados (`drawn_before`) / keep every drawn pipeline |

**[skuza-oss/vodka](https://github.com/skuza-oss/vodka)** e colaboradores / and contributors:

- **Reflex 2 (Frame Warp):** ideia e caminho do `framewarp.rs` do vodka; o componente da NVIDIA vem do driver. / idea and approach from vodka's `framewarp.rs`; the NVIDIA component comes from the driver.
- Qualidade de reflexo na próxima partida (commit ad61e457, issue #931). / Reflection quality at the next start.
- Sem barras de cinema: #340 (weedude12), lugar achado pelo DriveLab (MIT). / No cinema bars.
- Trava do nativo no Series S (5fc8088). / Native guard on the Series S.
- Os portes de toques, luz indireta e densidade também saíram no vodka (v0.7.0 e 225e47f8). / The taps, indirect-light and density ports also shipped in vodka.
- Cache de pipelines no disco sem cópia extra / pipeline disk hits borrowed, not copied: #1321 (borxR).
- Fila dos gravadores de pipelines limitada em bytes / pipeline writers' queue capped in bytes: 9ce1d887.
- Variantes de máscara adivinhadas pelos alvos (`LARP_QUAD_PREWARM=targets`) / guessed quad-mask variants by target set: depois do / after vodka's `listed`.
- `LARP_LATE_MOST` e / and `LARP_RELAY_NO_ECOQOS`: ideia do / idea of #1210 (ciaosss322-prog), reescrita aqui / rewritten here.
- Testes do halo da geração de quadros (`LARP_SL_TAG_NOW` e outras) / frame-generation halo switches: desenho do `tag()` do vodka v0.5.2 / design of vodka v0.5.2's `tag()`.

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
