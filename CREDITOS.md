# Créditos e licenças / Credits and licenses

O motor FAVELA é **trabalho de outras pessoas com mais coisas por cima**. Sem esses projetos, nada disto existiria. / The FAVELA engine is **other people's work with more on top**. Without these projects none of this would exist.

## A cadeia do motor / The engine's chain (GPL-3.0)

| Projeto / Project | Quem / Who | O que veio de lá / What came from there |
|---|---|---|
| VIctory | Marvisak e colaboradores | A base: carregador, serviços de execução, back end Direct3D 12 e recompilador de shaders / the base: loader, runtime services, Direct3D 12 back end and shader recompiler |
| larp (também em / also at larpcity/larp) | gamingwithhomie, larpcity | O motor "LARP", em que o FAVELA se baseia / the "LARP" engine FAVELA builds on |
| larp-amd | iceboerg00 | Fork para placas AMD / fork for AMD cards |
| [ReLarpory](https://github.com/benni2250/ReLarpory) | benni2250 | Fork com ultrawide Hor+ e otimizações de CPU/GPU / fork with Hor+ ultrawide and CPU/GPU optimizations |
| Darner | tyr0nsur e colaboradores / contributors | Mouse e teclado, e a cadeia de ray tracing por hardware que o motor cita / mouse and keyboard, and the hardware ray-tracing chain the engine cites |
| ReVIctory | ReTerryDavis | Fork de que o README do motor também parte / fork the engine's README also comes from |
| [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide) | outcome | Ideia de ultrawide / ultrawide idea |
| vodka | skuza-oss e colaboradores / contributors | Projeto da família larp: ideias e trechos portados com crédito (Reflex 2, reflexos, barras de cinema), ver abaixo / larp-family project: ideas and parts ported with credit, see below |

O histórico de commits em [`motor/`](motor/) e o `README.md` e o `CHANGELOG.md` do motor, dentro dessa pasta, trazem os nomes e os créditos mais detalhados. Foram trechos portados com crédito do VIctory-NVIDIA (GPL-3.0), que também é citado lá. / The commit history in [`motor/`](motor/) and the engine's own `README.md` and `CHANGELOG.md` inside it carry the more detailed names and credits. Some parts were ported with credit from VIctory-NVIDIA (GPL-3.0), also cited there.

## Portes da 0.6.19 à 0.7.2 / Ports from 0.6.19 to 0.7.2

Motor da 0.7.2 / engine of 0.7.2: <!--motor-0.7.2-->FAVELA nativo / native (commit [`e7959c9`](motor-nativo/LEIA-ME-FAVELA.md)); reserva / reserve: **FAVELA-50** (commit [`2d17f32`](motor/LEIA-ME-FAVELA.md))<!--/motor-->. Motor da 0.7.1 / engine of 0.7.1: FAVELA nativo / native (commit [`32e435d`](https://github.com/lucasmulte/FAVELA/tree/v0.7.1/motor-nativo)); reserva / reserve: **FAVELA-50** (commit [`2d17f32`](https://github.com/lucasmulte/FAVELA/tree/v0.7.1/motor)). Motor da 0.7.0 / engine of 0.7.0: FAVELA nativo / native (commit [`2362a1c`](https://github.com/lucasmulte/FAVELA/tree/v0.7.0/motor-nativo)); reserva / reserve: **FAVELA-50** (commit [`2d17f32`](https://github.com/lucasmulte/FAVELA/tree/v0.7.0/motor)). Motor da 0.6.33 / engine of 0.6.33: **FAVELA-49** (commit [`83f45e1`](https://github.com/lucasmulte/FAVELA/tree/v0.6.33/motor)). Motor da 0.6.32 / engine of 0.6.32: **FAVELA-48** (commit [`2b54490`](https://github.com/lucasmulte/FAVELA/tree/v0.6.32/motor)). Motor da 0.6.31 / engine of 0.6.31: **FAVELA-47** (commit [`519084c`](motor/LEIA-ME-FAVELA.md)). Motor da 0.6.30 / engine of 0.6.30: **FAVELA-46** (commit [`3be5951`](motor/LEIA-ME-FAVELA.md)). Motor da 0.6.29 / engine of 0.6.29: **FAVELA-45** (commit [`9ff13c6`](https://github.com/lucasmulte/FAVELA/tree/v0.6.29/motor)). Motor da 0.6.28 / engine of 0.6.28: **FAVELA-44** (commit [`3b22a16`](https://github.com/lucasmulte/FAVELA/tree/v0.6.28/motor)). Motor da 0.6.26 / engine of 0.6.26: **FAVELA-42** (commit [`c3c112a`](https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor)) (nenhum porte novo; as três mudanças são código nosso / no new port; the three changes are our own code). Motor da 0.6.25 / engine of 0.6.25: **FAVELA-40** (commit [`783df3d`](https://github.com/lucasmulte/FAVELA/tree/v0.6.25/motor)). Tudo GPL-3.0 ou GPL-3.0-or-later, salvo onde diz outra licença. "Ideia" quer dizer que o código é nosso. / All GPL-3.0 or GPL-3.0-or-later unless another licence is named. "Idea" means the code is ours.

| Área / Area | Origem / Source |
|---|---|
| Reflexos em Ultra: memória dos filtros temporais / Reflections at Ultra: the temporal filters' cache (`LARP_GI_ULTRA_CACHE`) | defeito e desenho / defect and layout: **zeldapkmn**, larpcity/larp#5225; também em / also in skuza-oss/vodka#902 |
| Reflexos em Ultra: filtros espaciais / Reflections at Ultra: spatial filters (`LARP_GI_ULTRA_FILTER`) | observação em / first noted in skuza-oss/vodka#902; código nosso / our code |
| Valores da iluminação global em Ultra e água / Global illumination values at Ultra, and water (`LARP_GI_ULTRA_FIX`, `LARP_WATER_RESOLVE`) | **aqu1nex**, skuza-oss/vodka#533, porte de / port of **Nerr/larp-nerr** f73e22b; linha protegida como em / row guarded as in larp-rt-ultra (**sov87**) |
| Trava de leitura da memória / Memory read lock (`wcheap`) | larpcity/larp#5466 |
| Efeitos de câmera / Camera effects (`LARP_VIGNETTE`, `LARP_DARK_EDGES`, `LARP_HEAT_HAZE`, `LARP_DEPTH_OF_FIELD`, `LARP_AIM_VIGNETTE`) | onde ficam os efeitos / where the effects are: **Darner** (TrustNo1), como publicado em / as released in skuza-oss/vodka; antes dele / before it, **VIda** e/and **VI-Patch** (ZiZc3). Código nosso / our code |
| Preparo de CPU / CPU preparation (`LARP_VODKA_STRIPES`, `LARP_VODKA_SAFECOPY`, `LARP_USED_LATELY`, `LARP_CARD_CLOCK`) | skuza-oss/vodka v0.7.7 (8a34cee8, 294efd7e), **skuzadev** e colaboradores / and contributors |
| Amostradores de comparação, desligado / Comparison samplers, off (`LARP_COMPARE_REDUCTION`) | defeito e ideia / defect and idea: **VGLALALA** (vodka-rdna bee70e6; skuza-oss/vodka#4573), por / by way of larp-more-better v0.6.3 |
| Luz das partículas, desligado / Particle light, off (`LARP_LIGHT_ATLAS_GROUPS`) | defeito achado por / found by **mirjomi** (skuza-oss/vodka#2652); código nosso / our code |
| Distância dos reflexos para o Ray Reconstruction, desligado / Reflection distance for Ray Reconstruction, off (`LARP_RR_HIT_SOURCE=resolve`) | skuza-oss/vodka PR 4029 (issue 4000) |
| Alocador de 16 bytes, desligado / 16-byte allocator, off (`LARP_ALLOC16_RACE_FIX`) | ideia / idea: VIctory-xmem (PR 466, **vMohammad24**) |
| Perfis por fabricante (AMD e Intel), barreira das estruturas de raios, fila de envio / Per-vendor profiles (AMD and Intel), ray structure barrier, upload lanes (`LARP_VENDOR_AS`, `LARP_RT_GATHER_BARRIER`, `LARP_ARC_EXPOSURE_WAIT`, `LARP_COMPILER_SET_ASIDE`, `LARP_FEED_LANES`; ideia / idea: `LARP_RQ_BRANCH`) | **Kelvaroq** e colaboradores / and contributors; não testado em AMD nem Intel / not tested on AMD or Intel |
| Deslocamentos no tradutor, desligado / Inline shifts in the translator, off (`LARP_INLINE_SHIFTS`) | ideia / idea: skuza-oss/vodka#3386; larpcity/larp#6605 |
| Guarda de produtos no tradutor, desligada / Product guard in the translator, off (`LARP_LEGACY_DENOM_FLOOR`) | ideia / idea: **cesar51**, skuza-oss/vodka#2991 |
| Leitura da árvore de raios e falha rápida, desligadas / Ray tree reads and fast fault, off (`LARP_BVH_SAME_PAGE`, `LARP_MEMORY_FAST_FAULT`) | ideia / idea: funk-larp (368ca8bb, 5baa3ad3) |
| Leitura rápida da memória em uso, desligada / Fast commit reading, off (`LARP_FAST_COMMIT`) | ideia / idea: **gamingwithhomie** e/and **Sergey Aksenov**, larpcity/larp#6845 |
| Contagem exata nas malhas, só AMD / Exact mesh counts, AMD only (`LARP_MESH_COUNTS`) | porte de / port of **Darner** |
| Zerar texturas descartadas, desligado / Zeroing discarded textures, off (`LARP_DISCARD_ZERO`) | ideia / idea: OBERON-gg/miranda (4e916347) |
| Filtro de nitidez CAS, opcional / CAS sharpening, optional | **AMD FidelityFX CAS**, licença MIT / MIT licence ([texto / text](motor/crates/larp-gpu/src/cas/LICENSE.txt)) |
| Sombra dos faróis: ajuste da profundidade de 16 bits, desligado / Headlight shadows: 16-bit depth bias, off (`LARP_D16_BIAS`) | porte de / port of **Beer**, larp-more-better v0.8.1 (82a3657), GPL-3.0 |
| Lugares novos do benchmark, ainda escondidos / New benchmark places, still hidden | [Open GTA 6 Map](https://github.com/fbritoferreira/gta6) (e3fea66), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), convertidos por nós para metros / converted to metres by us; conferidos com / checked against **AvixWinner**/open-all-interiors (f7cbb49), GPL-3.0 |
| Formato da tela: câmera, painel, menus e mapa fora do 16:9 / Screen shape: camera, HUD, menus and map off 16:9 (`LARP_ULTRAWIDE_PATCHES`) | [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide) de / by **outcome** (9f5c60f), MIT; lista de tamanhos e jeito de rodar no motor / list of sizes and the way it runs in the engine: skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later |
| Chuva do passeio livre, opção desligada / Free roam rain, an option, off (`LARP_RAIN_FIX`) | [Larp Universal Rain Fix](https://github.com/KetcappDev/Larp-Universal-Rain-Fix) de / by **KetcappDev**, MIT; Enlil, kGierek (#1652, #2326) e / and CUWF (#4407), por / by way of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later |
| Consertos de imagem, desligados / Picture fixes, off | portes de / ports of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later: iPixzl (maquiagem / make-up), TibixDev (água / water), rison1337 (asfalto / road), PandaChanMan (lâmpadas / lamps), BUZZARDGTA e / and Obuk0 (janelas / windows), sanleesam, pedrovl97-netizen, fromthemoonx e / and 1tsethan (cabelo / hair), notgoodatstocks (retângulos / rectangles; JAXE), subbon, shiroaki193 e / and Cheetostain (constantes / constants) |
| Reconstrução de Raios, consertos desligados / Ray Reconstruction, fixes, off | portes de / ports of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later: Rohan03x (#4251), ryacos (#4202), Finesse9x (#4265); recompdev/tequila (531b151), GPL-3.0 |
| Opções de imagem do F10, desligadas / F10 picture options, off (`LARP_SECONDARY_MIP_BIAS`, `LARP_ANISO_16`, `LARP_FULL_REFLECTIONS`) | portes de / ports of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later: ilovetoscam (#1099), PowerGame2002 (#3853), xdNevermore (#1415), hodenbaer (#1578), freyandere (#5090); **Beer** e / and larp-more-better, GPL-3.0 |
| Quadros em intervalos iguais, opção desligada / Even frame intervals, an option, off (`LARP_FRAME_PACING`) | porte de / port of **MiB119** (#2566), por / by way of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later |
| Constância do quadro, memória e cache do driver, desligados, fora o que liga sozinho em outros PCs / Frame evenness, memory and driver cache, off, except what turns on by itself on other PCs | portes de / ports of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later: harkis123 (#4842), justlacia (#4378, #4381), lixonik (#3351), notgoodatstocks (#4882), fromthemoonx (#4984); larp-more-better v0.8.0, GPL-3.0 |
| Texturas incompletas, histórico e câmera da geração de quadros, desligados / Incomplete textures, history and camera of frame generation, off | porte e ideias de / port and ideas of larp-more-better v0.8.1 (82a3657), GPL-3.0 |
| Ajustes por marca de placa e de processador / Settings by brand of card and processor | ideias e portes de / ideas and ports of **VIctory Bogdy** 2.7.0, GPL-3.0-only; skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later, com / with justlacia (#4687), shadow9owo (larp-amd #873) e / and VGLALALA; larp-more-better, GPL-3.0 |
| Onde o jogo mostra as legendas (só o conhecimento) / Where the game shows its subtitles (knowledge only) | **VISE** de / by letilav0, MIT |
| Voz por IA local, baixada pelo jogador e fora do pacote / Local AI voice, downloaded by the player and not in the package | Piper, MIT, com / with eSpeak NG, GPL-3.0; voz / voice "faber" (piper-voices v1.0.0), gravações em / recordings under CC0, domínio público / public domain |
| Fila de cenas e som da convolução, desligados / Scene queue and convolution sound, off | achado de / finding by **alien** (973e0a6) e ideia da issue / and idea of issue b666414, PengVIn, GPL-3.0-or-later; código nosso / our code |
| Contagem da malha pelos escalares do programa, desligada / Mesh counts from the program's scalars, off (`LARP_MESH_COUNTS_FOLD`) | porte de / port of **Kelvaroq**, GPL-3.0-or-later |
| Threads de gravação, desligadas; poucos núcleos, que liga sozinho só nesses PCs; seções do menu F10 / Recording threads, off; few cores, which turns on by itself only on those PCs; sections of the F10 menu | portes e ideias de / ports and ideas of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later |
| Rota de velocidade do benchmark, ainda escondida, e leitura de resultados / Benchmark speed route, still hidden, and reading of results | caminho da câmera do / camera path of **VIrage** (VIrage-bench/VIrage), GPL-3.0; formato lido, não executado / format read, not run |
| Lançador: conferências antes de jogar, botões depois de uma falha, ajustes com nome, registro do jogo, controle no lançador e outros / Launcher: checks before playing, buttons after a failure, named settings, game log, controller in the launcher and others | ideias, listas e números de / ideas, lists and numbers of skuza-oss/vodka 0.9.0 (e71f45a), GPL-3.0-or-later; larp-more-better v0.8.1, GPL-3.0; PengVIn, GPL-3.0-or-later; código nosso / our code |
| Proteções contra paradas e travamentos do jogo / Protections against the game's stops and freezes | **PengVIn** 0.3.3 (868b0c82), GPL-3.0-or-later; **Darner** (TrustNo1), GPL-3.0-or-later; **VODKA** 1.0 e / and **vodka-continued**, GPL-3.0-or-later, com / with sanleesam, grosterr, Sanjxz e / and trustno1-coder; **Tequila**, GPL-3.0; **Leonida**, de / by Mandy, GPL-3.0-or-later; **QFV**, **LarpCity** e / and **LarpSandwich**, GPL-3.0-or-later. Um por um em / one by one in [motor/CREDITOS.md](motor/CREDITOS.md) |
| Mais objetos em movimento no ray tracing médio / More moving objects on medium ray tracing (`LARP_RT_ROOM`) | larp-more-better 0.9.0, **Tequila** 0.7.2 e / and **NEAT**, GPL-3.0 |
| Páginas de imagens comparadas de outro jeito, sem medida nossa / Picture pages compared another way, not measured by us (`LARP_SHARED_PAGES`) | porte de / port of **champagne** (LarpSandwich), GPL-3.0 |
| Leitura de arquivos em paralelo, sem medida nossa / Parallel file reads, not measured by us (`LARP_DSTORAGE_OWN_HANDLES`) | porte de / port of **Darner** 447b9cb1, Dr.Jumbled (#3951), GPL-3.0-or-later |
| Salvamento terminado quando a placa cai / A save finished when the card is lost (`LARP_SAVE_ON_CARD_LOSS`) | **LarpCity** (fdcc2f0), iTwiixZ e / and Sinkleberg, GPL-3.0-or-later |
| Trabalho em paralelo na placa, desligado / Parallel work on the card, off (`LARP_PARALLEL_COMPUTE`) | porte de / port of **Darner** (pedidos / pull requests 1351 e / and 1388, dude-VIctory-lmao), com partes do / with parts of **PengVIn**, GPL-3.0-or-later |
| Primeiras ligações de programas em fila e vidro das RTX 50, desligados / First program binds in turn and RTX 50 glass, off (`LARP_PSO_FIRST_BIND_LOCK`, `LARP_RTX50_SKIP_GLASS`) | **vodka-continued**, ClemEsBot1 e / and HombaGay420, GPL-3.0-or-later; **Clancy**, GPL-3.0-or-later |
| Vozes por IA local, baixadas pelo jogador e fora do pacote / Local AI voices, downloaded by the player and not in the package | **Piper** 2023.11.14-2, de / by Michael Hansen (Rhasspy), MIT, com / with eSpeak NG (GPL-3.0) e / and ONNX Runtime (MIT); Faber, Cadu e / and Jeff, de / from rhasspy/piper-voices (gravações em / recordings under CC0); Dii, de / by **TigreGotico**, publicada por / published by **OpenVoiceOS**, CC BY-NC-ND 4.0, uso não comercial / non-commercial use |
| Base dos mods, lista da comunidade e mod de online, fora do pacote / Mod base, community list and online mod, not in the package | **ViceHook**, de / by 0x000NULL, MIT; **PortWatch**; **AVIator**, de / by larrys-systems, MIT; **FasterMP**, de / by traidy2222, GPL-3.0 |
| **Motor nativo da 0.7.0 / native engine of 0.7.0** (`motor-nativo/`) | parte de / starts from **Tequila-FPS** 1.0 (`582d2f7`), GPL-3.0-or-later. Um por um em / one by one in [motor-nativo/CREDITS.md](motor-nativo/CREDITS.md) |
| Consertos e proteções do motor nativo / Fixes and protections of the native engine | **Mandy** (Leonida): OreoFR, underlight3d e / and MoonEyes; **Clancy** 3.1.11; **Xiaohu Native** e / and **Suspect**, GPL-3.0-or-later |
| Menos trabalho do processador / Less work for the processor | **Mandy** (`leonida-sooner`, OreoFR), **NEAT** (clemthohere), **Hustler AMD** e / and **Clancy**, GPL-3.0-or-later |
| Mods de pessoas, carros e do mundo / Mods of people, cars and the world | **ReVIctory**, **XTrainerVI**, **VilocityMod** e / and **PengVIn**, GPL-3.0-or-later; **ScriptHook VI** de / by modpapi, GPL-3.0, e o seu / and its NativeDB, CC BY 4.0 |
| Campo de visão em 3ª pessoa / Field of view in third person | **larpcity/larp**, GPL-3.0: PsyX84, reqlay e / and stygia |
| Placas AMD e Intel / AMD and Intel cards | **kelvaroq** (fablinoo) e / and **VODKA** (skuza-oss), GPL-3.0-or-later; Anti-Lag 2 da / by AMD, MIT |
| Câmera do benchmark e modelo do DLSS pela placa / Benchmark camera and DLSS model by the card | **PengVIn**; **VODKA** 0.9.0; perfil do driver de / driver profile by **Darner**, GPL-3.0-or-later |
| **Motor nativo da 0.7.1 / native engine of 0.7.1** (`motor-nativo/`) | consertos e melhorias do / fixes and improvements of **Tequila** 1.0.1 e / and 1.1.0, de / by **recompdev**, e as ondas 4 a 6 do / and waves 4 to 6 of **Tequila-FPS**, de / by **Skalle-Per**, GPL-3.0-or-later. Um por um em / one by one in [motor-nativo/CREDITS.md](motor-nativo/CREDITS.md) e / and [motor-nativo/ATTRIBUTION.md](motor-nativo/ATTRIBUTION.md) |
| **Motor nativo da 0.7.2 / native engine of 0.7.2** (`motor-nativo/`) | consertos e melhorias do / fixes and improvements of **Tequila** 2.0.0, de / by **recompdev**, e consertos do / and fixes of **Vodka Continued** 1.1.6 Beta 2, de / by **ClemEsBot1**, GPL-3.0. Um por um em / one by one in [motor-nativo/CREDITS.md](motor-nativo/CREDITS.md) e / and [motor-nativo/ATTRIBUTION.md](motor-nativo/ATTRIBUTION.md) |

## Portes da 0.6.18 (motor FAVELA-34) / Ports in 0.6.18 (engine FAVELA-34)

Seis correções do larpcity/larp, GPL-3.0, com o autor e o PR na mensagem de cada commit em [`motor/`](motor/). / Six fixes from larpcity/larp, GPL-3.0; each commit in [`motor/`](motor/) names the author and the PR.

### larpcity/larp

| Área / Area | PRs |
|---|---|
| Geometria de ray tracing sem triângulos empacotados nem índices não lê endereço inválido / A ray-tracing geometry with no packed triangles and no indices no longer reads an invalid address | larpcity/larp#6856 (ExzoTikStyle) |
| Contagem dos envios em partes sem apagar reservas em leitura; espera por espaço acorda na hora / Piecewise upload accounting keeps reservations still being read; waits for room wake at once | larpcity/larp#6855 (ExzoTikStyle) |
| Resolves de MSAA conferidos; casos inválidos pulados com aviso (`LARP_LIST_GUARDS`) / MSAA resolves validated; invalid cases skipped with a warning (`LARP_LIST_GUARDS`) | larpcity/larp#6862 (ExzoTikStyle) |
| Espera de cerca cumprida mesmo se um sinal posterior volta o valor (`LARP_FENCE_THRESHOLDS`) / A fence wait stays fulfilled when a later signal winds the value back (`LARP_FENCE_THRESHOLDS`) | larpcity/larp#6859 (ExzoTikStyle) |
| Na escala 1, todo upscaler recebe o tamanho real da saída / At scale 1 every upscaler gets the real output size | larpcity/larp#6803 (tasoby, carrying #3690 by xmorvay) |
| Alocador das texturas colocadas tenta de novo depois de uma falha / The placed-texture allocator retries after a failure | larpcity/larp#4950 (saurabhbhoir456) |

## Portes da 0.6.17 (motor FAVELA-33) / Ports in 0.6.17 (engine FAVELA-33)

O motor FAVELA-33 traz as ligações promovidas do vodka e dois portes do larpcity/larp. / The FAVELA-33 engine brings vodka's promoted bindings and two larpcity/larp ports.

### vodka (skuza-oss)

| Área / Area | PRs |
|---|---|
| Ligações promovidas: visões constantes estáticas das tabelas viram visões de raiz (root CBVs) no tamanho exato de cada visão, guardadas por lista de comandos; guarda exata da assinatura de raiz; os dois programas de computação do bloco do sol fora das promovidas; correção das leituras constantes sobre bytes escritos na mesma lista / Promoted bindings: static constant views from descriptor tables become root CBVs at each view's exact size, cached per command list; exact root-signature guard; the sun block's two compute programs excluded; fix for constant reads over bytes written by the same list | vodka v0.7.2 (commit 60e4ffd2) — "promoted bindings" (Whiskey) |

### larpcity/larp

| Área / Area | PRs |
|---|---|
| Cadeia de eliminação (culling) protegida das chaves de pular pipelines; um pipeline base da cadeia nunca é descartado pelo orçamento de espera na primeira utilização / The culling chain protected from the pipeline-skip switches; a base pipeline of the chain is never dropped by the wait budget on first use | larpcity/larp#6576 (vanya890) |
| Janelas soltas de sombra recusam faixas já tomadas antes de alocar, atrás de `LARP_TAKEN_WINDOWS` (desligado por padrão) / Loose shadow windows refuse already-taken ranges before allocating, behind `LARP_TAKEN_WINDOWS` (off by default) | larpcity/larp#6706 (vanya890; supersedes #392 by Lakanya) |

## Portes da 0.6.15 (motor FAVELA-32) / Ports in 0.6.15 (engine FAVELA-32)

Todos GPL-3.0 (ou GPL-3.0-or-later), com o autor e o PR ou commit de origem na mensagem de cada commit em [`motor/`](motor/). / All GPL-3.0 (or GPL-3.0-or-later); each commit in [`motor/`](motor/) names the author and the source PR or commit.

**larpcity/larp**, pull requests e autores / pull requests and authors:

| Área / Area | PRs ou commits (autor / author) |
|---|---|
| Limite das construções de ray tracing, revisão que entrou / ray-tracing build bound, merged revision (`LARP_RT_BUILD_BOUND`) | #6369 (correção de / fix by DixonEurAnoos, PR e continuação de / PR and follow-up by gamingwithhomie) |
| Vista de buffer liberada mantida enquanto segurada / freed buffer view slot kept while held back (`LARP_SLOTFREE_BUFFER_HOLD`) | #6652 (aptenstudio) |
| Escritas de arquivo, DirectStorage e memória chegam ao heap alimentado / file, storage and in-memory writes reach the fed heap (`LARP_WATCH_TOLD_FEED`) | #6653 (aptenstudio) |
| Tamanho de render dentro dos 256 blocos da iluminação / render size held to the lighting's 256 tiles | #6127 (jfm1894, b6326a02; issue #6093) |
| Esperas pela placa com limite e checagem de remoção / bounded card waits with device-removal checks | #3372 (larping-clanker, merge 11d75f2a) |
| Vistas antigas do heap sobre buffers da placa adiadas / untouched pre-reset heap slots over GPU-taken buffers deferred (`LARP_HEAP_TAKEN_DEFER`) | #5071 (larping-clanker, merge 3d4ebb94) |
| Heaps próprios para render targets, opcional e desligado / placed heaps for committed render targets, opt-in, off (`LARP_COMMITTED_RT_PLACED_TEST`) | #4573 (Rohan03x, merge ffd9efe9) |
| Envios grandes partidos em grupos fechados, opcional e desligado / large late submissions split into closed groups, opt-in, off (`LARP_SEND_PREP`) | #3326 (larping-clanker, merge e1a64d2c) |
| Barreira global da fila de cópia desligada na AMD / COPY-queue GLOBAL barrier off on AMD (`LARP_COPY_ENHANCED_BARRIER`) | #2593 (mynzjerko, merge cf59e510); leitor de três estados / three-state reader c092ebec (lysergia25) |
| Carregador reaproveita o buffer do PE / loader reuses the owned PE buffer | #3078 (vanya890, merge 29b8c18b) |
| Esperas da fila de cópia por tipo de cópia / copy-queue waits by copy class (`LARP_CARD_TIMES`) | #6532 (ExzoTikStyle, 4009a7ec; substitui / supersedes #2003) |
| Capturas em tamanho cheio / full-size captures (`LARP_CAPTURE_FULL`) | #6507 (ExzoTikStyle, 3e8f1ecf; substitui / supersedes #2448) |
| Texturas com apelido copiadas de novo depois de uma escrita da origem / texture aliases refreshed after source writes (`LARP_ALIAS_REFRESH`) | #6697 (vanya890, merge 98b6413d) |
| Carregador de mods nativos: os `.asi` ao lado do `ViceHook.dll` ficam para o ViceHook / native mod loader: the `.asi` files beside `ViceHook.dll` are left to ViceHook | #2741 (VicO, 95974ea7); a linha de registro por arquivo é nossa / the per-file log line is ours |

**skuza-oss/vodka v0.7.1** (commit de lançamento / release commit 0585b408) e colaboradores / and contributors:

- **Correção das partículas: programas de onda partida em pares de lanes** / particle fix: split-wave hazards run as lane pairs (`LARP_SPLIT_PAIRS`): LarpCity #6131 de / by **lysergia25** (substitui / supersedes #4326 de / by **brunofgmag**) e / and #6509 de / by **Yahiake**, revisão de / review by **christopear**.
- Modos do tradutor restaurados também numa falha / translation modes restored on unwind: VODKA #1505 de / by **hodenbaer** (bbc49597).
- Shader traduzido devolvido da memória quando o cache não grava / translation handed back when the cache cannot store it: **Whiskey v0.1.1** de / by **frizzynero** (nerofrizzy/Whiskey, GPL-3.0), como citado nas notas do vodka v0.7.1 / as credited in vodka v0.7.1's notes.
- Resolve da água: pixel do histórico e gravações em resolução cheia / water resolve: history pixel and full-resolution stores: VODKA #1285 de / by **PoolBoyVI** e o vodka v0.7.1; registro no buffer executado e divisão além do limite de grupos / record in the executed buffer and split past the group limit: Nerr/larp-nerr f73e22b, via #533 de / by **aqu1nex**.
- Fechar o F10 com analógico com drift / closing F10 with a drifting stick: VODKA #1078 de / by **chooranBaba** e / and #1118 de / by **oVolkra**.
- Geração de quadros sem entradas velhas / no stale frame-generation inputs: VODKA #1143 de / by **ilovetoscam** (sem as partes de Frame Warp / without its Frame Warp parts).
- Toques expirados antes de uma pressão nova / taps expired before a new press; textura completa mantida, opcional / complete texture kept, opt-in (`LARP_MIPS_KEEP_WHOLE`): vodka v0.7.1.
- Faixa de tags recusada / tag range refused: VODKA #1397 de / by **pLexiiCoGrapher**. Testes de texturas 3D grossas GFX10 / GFX10 thick 3D tests: #991 de / by **oVolkra**, larpcity/larp #3845 e / and #4123, caso do addrlib de / addrlib case by **Altroo**.
- **Intel XeSS SR e XeSS-FG + XeLL** (`crates/larp-gpu/src/xess.rs`, `xefg.rs`): portados do vodka 0585b4086b; o `xefg.rs` do vodka credita / vodka's `xefg.rs` credits **MrEikka/jaxe** (`crates/jaxe-gpu/src/xefg.rs`, GPL-3.0).
- Ideia do botão **Instalar recomendados** do lançador / idea of the launcher's **Install recommended** button: o lançador do vodka / vodka's launcher (código nosso / our own code).

**iceboerg00/larp-amd** (GPL-3.0-or-later) e colaboradores / and contributors:

| Área / Area | Commits (autor ou origem / author or source) |
|---|---|
| Geração da placa AMD pelo id do dispositivo / AMD generation by PCI device id (`LARP_AMD_GEN`) | 9e3068f7 (larp-amd #80) |
| Shaders sem quads vivos / no live quads (`LARP_NO_LIVE_QUADS`) | 5d8a17b0, 1b44bb3d, a36fdaf6, 434ceb09 (**Dyll-Dot**, #353, #430); padrão da Intel / Intel default: issues 619, 346, 433 |
| Visões coerentes / globally coherent views (`LARP_COHERENT_VIEWS`) | df507746, 470523ce, 3c1bfa59 (#1119, de / from blueoutpost/CNF-Larp-linux-amd) |
| Proteção do compilador da AMD / AMD compiler guard (`LARP_COMPILER_GUARD`) | fdfe2bd8 (PR 584, **Gabriel**), escopo de / scope from 470523ce |
| Tarefas de pipeline e limite 8 na AMD / pipeline workers and AMD cap 8 (`LARP_PIPELINE_WORKERS`) | fdfe2bd8, 76d0bb80 (gamingwithhomie/larp v1.1.12-amd, larp #208) |
| Mesh deixado de fora nas RX 9000 / mesh left out on RX 9000 (`LARP_AMD_LEAVE_OUT`) | a8ec6b5a (cherry-pick de / of 6d86e7c7) |
| Geração de quadros do FSR pela swap chain da AMD, opcional / FSR frame generation through AMD's swap chain, opt-in (`LARP_FSR_FG_PROXY`) | a4d98c24 (PR 622, **fernandosutter**), 72e34e07 (de / from larp-linux e312bb6, e61c944, 5e91246), 2d8dbefa, 7c64f489, 7fdb03ca |

**VGLALALA/vodka-rdna** (GPL-3.0-or-later): manter o layout de leitura das texturas, opcional / keep the title's SHADER_RESOURCE layout, opt-in (`LARP_KEEP_SRV_LAYOUT`): 098203d (pull request 78, **Sting Zhang**; larpcity/larp pull request 5502, **vezlin1**).

**Intel XeSS:** as estruturas foram conferidas com os cabeçalhos MIT da Intel ([intel/xess](https://github.com/intel/xess) de0fb9c1, `inc/xess`), sem copiar o texto deles. As DLLs do XeSS (`libxess.dll`, `libxess_fg.dll`, `libxell.dll`, do XeSS SDK 3.0.2) **não são distribuídas** pelo FAVELA: o lançador as baixa do lançamento oficial da Intel, sem modificar, sob a licença da Intel (Intel Simplified Software License), com `LICENSE.txt` e `third-party-programs.txt` ao lado. A geração de quadros fica em 2x fora das placas Intel, como a licença pede. Intel, XeSS e o logotipo da Intel são marcas da Intel Corporation; o FAVELA não é patrocinado nem endossado pela Intel. A marca da Intel no F10 e no lançador é um desenho nosso (passe de design 042), não o logotipo da Intel. / The structures were checked against Intel's MIT headers without copying their text. The XeSS DLLs (XeSS SDK 3.0.2) are **not distributed** by FAVELA: the launcher downloads them from Intel's official release, unmodified, under Intel's licence (Intel Simplified Software License), with `LICENSE.txt` and `third-party-programs.txt` beside them. Frame generation stays at 2x outside Intel cards, as the licence asks. Intel, XeSS and the Intel logo are trademarks of Intel Corporation; FAVELA is neither sponsored nor endorsed by Intel. The Intel mark in F10 and in the launcher is our own drawing (design pass 042), not Intel's logo.

**Apoie o FAVELA / Support FAVELA:** o QR do LivePix no lançador foi feito e conferido pelo Codex (OpenAI). / The LivePix QR in the launcher was made and checked by Codex (OpenAI).

**Catálogo de mods da comunidade / Community mod catalogue:** a lista de mods da aba Mods vem do catálogo público do **PortWatch** ([portwatch-vi.xyz](https://portwatch-vi.xyz)), que o lançador **só lê** (`data/mods.json`, com cópia guardada). Cada mod continua sendo do seu autor, com a sua licença; o lançador baixa só do lançamento no GitHub do próprio mod e não redistribui nada. / The Mods tab's list comes from **PortWatch**'s public catalogue, which the launcher **only reads** (`data/mods.json`, with a saved copy). Each mod stays its author's, under its own licence; the launcher downloads only from the mod's own GitHub release and redistributes nothing. **ViceHook** (0x000NULL/vicehook, MIT) não vem com o FAVELA; o motor só deixa para ele os plugins da pasta dele. / **ViceHook** does not come with FAVELA; the engine only leaves the plugins in its folder to it.

**Marcas e desenho / Marks and design:** as marcas do lançador e do F10 (NVIDIA, AMD, Intel, DirectX 12, Discord, GitHub, Google, PlayStation, Xbox e outras), a janela de idioma, as janelas de consentimento e confirmação e as imagens do instalador são do passe de design 042 do Codex (OpenAI): desenhos próprios numa grade 24 × 24, não os logotipos das empresas, sempre com o nome escrito ao lado; o FAVELA não é patrocinado nem endossado por nenhuma delas. / The launcher's and F10's marks, the language window, the consent and confirmation windows and the installer images are from Codex's (OpenAI) design pass 042: our own drawings on a 24 × 24 grid, not the companies' logos, always with the name beside them; FAVELA is not sponsored or endorsed by any of these companies.

## Portes da 0.6.14 (motor FAVELA-31) / Ports in 0.6.14 (engine FAVELA-31)

Todos GPL-3.0 (ou GPL-3.0-or-later), com o autor e o PR ou commit de origem na mensagem de cada commit em [`motor/`](motor/). / All GPL-3.0 (or GPL-3.0-or-later); each commit in [`motor/`](motor/) names the author and the source PR or commit.

**larpcity/larp**, pull requests e autores / pull requests and authors:

| Área / Area | PRs ou commits (autor / author) |
|---|---|
| Proteções em comandos D3D12 (cópias sobre si mesmas, limpezas vazias, consultas, desenhos indiretos) / D3D12 command guards (self-copies, empty clears, query resolve, ExecuteIndirect bounds) (`LARP_LIST_GUARDS`) | #6533 (ExzoTikStyle, f9b22d54; substitui / supersedes #2010) |
| Samplers saneados e mips pontuais no anisotrópico / sanitized samplers and point mips on anisotropic samplers (`LARP_ANISO_POINT_MIP`) | #6531 (ExzoTikStyle, 300595df; substitui / supersedes #2001) |
| Tela de controle desconectado do jogo / the title's controller-disconnected screen (`LARP_PAD_DROP_SCREEN`) | #6582 (tasoby, 09efe789), o trabalho de / LloydNicholson's work (#4737; issue #4735) |
| Página pequena nova contada com os blocos do mapa / new small page charged with the map's blocks (`LARP_PAGER_PAGE_CHARGE`) | #6584 (mihalij, 252bb4ff; continuação do / follow-up to #6541) |
| Limite dos pipelines do mundo pela memória, lugares atômicos (opcional) / world-load pipeline cap by headroom, atomic places (opt-in) (`LARP_KEEP_WORLD_LOAD`) | #6458 (aptenstudio, 41ad4993), sem a mudança de padrão / without its default change |
| Escala única da distância de visão no F10 / unified draw-distance scale in F10 (`draw_scale`) | #6574 (vanya890, 52e4d429) |
| Preset K do DLSS nas RTX 20/30 / DLSS preset K on RTX 20/30 | #6611 (aptenstudio, Dr.Jumbled; eeac3417) |
| Desenhos descartados contados por lista / dropped draws counted per list | #6453 (aptenstudio, 0761c8d9) |

**skuza-oss/vodka** e colaboradores / and contributors:

- **Ray Reconstruction (DLSS)**, experimental e desligado por padrão / experimental and off by default (`ray_reconstruction`, `LARP_DLSS_RR`): 779af6e4 (só a parte do Ray Reconstruction / its Ray Reconstruction part only), 08aa0a43 e o estado da / and the state of v0.7.0 ad61e457. É o porte do / It is the port of **larpcity/larp PR #930** de / by **wh1te-rgb** (commits de / by **Swaizhd**; a ordem dos campos das normais octaédricas de / the octahedral normals' field order by BrandonCasa), com a vida dos guias de / with the guide lifetime of Tequila (94e3ef8) e a função de Super Resolution residente de / and the resident Super Resolution feature of Xmarc (recompdev).
- Carregamento dos extras não oficiais, arquivos e SHA-256 / loading of the unofficial extras, their files and SHA-256 (`crates/larp-gpu/src/extras.rs`): 779af6e4 e / and main 18918459 (`load_dlss_int8`, `load_mfg_unlocker`, #198).

**Extras não oficiais, baixados à parte (não distribuídos) / Unofficial extras, downloaded separately (not distributed):**

O FAVELA **não distribui** nenhum dos dois. O lançador os deixa escondidos e desligados por padrão; quem quiser baixa das páginas dos próprios projetos, por conta própria, com as licenças e os termos deles. Não são da NVIDIA nem do FAVELA. / FAVELA **distributes neither**. The launcher keeps them hidden and off by default; a player who wants them downloads them from the projects' own pages, at their own risk, under those projects' licenses and terms. They are made neither by NVIDIA nor by FAVELA.

- **DLSS INT8 Accelerator** (0.4.3-bugfix2), de / by **sdli1995**: [sdli1995/dlssg_for_sm86](https://github.com/sdli1995/dlssg_for_sm86). Só RTX 20/30 / RTX 20/30 only.
- **Universal MFG-Unlocker** (1.7.3), de / by **dashdogy**: [dashdogy/MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker). Só RTX 20/30/40 / RTX 20/30/40 only.

## Portes da 0.6.13 (motor FAVELA-30) / Ports in 0.6.13 (engine FAVELA-30)

Todos GPL-3.0 (ou GPL-3.0-or-later), com o autor e o PR ou commit de origem na mensagem de cada commit em [`motor/`](motor/). / All GPL-3.0 (or GPL-3.0-or-later); each commit in [`motor/`](motor/) names the author and the source PR or commit.

**larpcity/larp**, pull requests e autores / pull requests and authors:

| Área / Area | PRs ou commits (autor / author) |
|---|---|
| Vistas RGB32 do heap gráfico, sombra do sol / RGB32 views of the fed graphics heap, sun shadow (`LARP_LOOSE_RGB32`) | a582c51 (#827, smacket-dev) |
| Limites e contas do paginador / pager bounds and counter arithmetic | #6541 (ExzoTikStyle; substitui / supersedes #4177) |
| Vistas aposentadas quando a textura é liberada / staged views retired on resource release | #6491 (ExzoTikStyle; substitui / supersedes #4831 de / by ZorionTen, com a correção de ordem das travas de / with the lock-order fix by Altroo; issue #4810) |
| Leitura de mips com AVX2 / AVX2 mip reads (`LARP_MIP_AVX2`) | #6555 (vanya890), com a otimização original de / carrying the original optimization by ows (#4969) |

**skuza-oss/vodka** e colaboradores / and contributors:

- Linhas de sobra antes da cópia para as vistas RGB32 / spare lines before the copy for RGB32 views: #1615 (hodenbaer), a mesma ideia do / the same idea as larpcity/larp a582c51.
- `LARP_COPY_SLAB=0`, cada cópia reservada sozinha / each owned copy committed on its own: #1634 (VGLALALA; de / from VGLALALA/vodka-rdna v1.4.0).

## Portes da 0.6.12 (motor FAVELA-29) / Ports in 0.6.12 (engine FAVELA-29)

Todos GPL-3.0 (ou GPL-3.0-or-later), com o autor e o PR ou commit de origem na mensagem de cada commit e nos comentários do código em [`motor/`](motor/). / All GPL-3.0 (or GPL-3.0-or-later); each commit and the code comments in [`motor/`](motor/) name the author and the source PR or commit.

**larpcity/larp**, pull requests e autores / pull requests and authors:

| Área / Area | PRs ou commits (autor / author) |
|---|---|
| Texturas 3D grossas, nuvens em degraus / thick 3D textures, stepped clouds | 98afe781 (#4123, oVolkra; bisect de / by garlique, #3845) |
| Afinidade das threads / thread affinity (`SetThreadAffinityMask`) | #6542 (ExzoTikStyle) |
| Geometrias do BLAS saneadas / BLAS geometry sanitizing | #6551 (s3lverd) |
| Barras da janela para o Streamline / window bars told to Streamline | #5190 (RiceDee; commits 8f2fc9392a, e3bf5308) |
| Passes de IR do DXIL, orçamentos BDD, atalhos exatos (partes) / DXIL IR passes, BDD budgets, exact shortcuts (parts) | #5478 (Koscheiles) |
| f32 → f16 arredondado ao par mais próximo / to nearest even | #3825 (AritoUser) |
| Junções EXECZ escalares e barreiras / EXECZ scalar joins and barriers | #4114 (Xyzstk) |
| Phis tentados de novo num lote / phis retried in one batch | #3426 (aleonenko-us) |
| Rodadas de alargamento / widening rounds | #3265 (Lesloo) |
| Malhas numa onda de 32 / mesh shaders as one wave of 32 | #5449 (BeegSchmooze), com a dobra do / with the fold of #773 (Bud-Open) |
| Neblina em blocos / fog tile bounds | #2998 (geektechniquestudios), pelo / via vodka #1225 |
| Pré-passes do SSR em onda inteira / SSR pre-passes wave-wide | #4059 (TallTeezSteez) |
| Pirâmide min/max da sombra do sol / sun shadow min/max pyramid | ca44ba5e, 58dfff38, 1972ba2e, ec74bad9 (aptenstudio), pelo / via vodka #1246 (startRED) |
| Prioridade das threads que gravam as listas / recording threads' priority | #6004 (Yahiake) |
| Instruções do console trocadas no lugar / console instructions patched in place | #4581 (aptenstudio), #5559 (Noologos), #5616 (kdima8398-ctrl), como empacotado no / as packaged in vodka #1252 (startRED) |
| DPI por monitor / per-monitor DPI | ideia, `declare()` e testes do / idea, `declare()` and tests of #2600 (BeegSchmooze); medida de / measurement from iceboerg00/larp-amd #1169 |

**skuza-oss/vodka** e colaboradores / and contributors:

- Espera do contexto no "batch take" (queda 0x80000003) / batch take waits for a context: #1428 (switchboy), bug larpcity/larp #2989.
- Piso de prioridade das threads do jogo / title threads' priority floor: #1588 (marquezinii).
- DLAA no Series S / Series S DLAA: bc10254c; lista de saídas depois do / output list after #233 (SixEyedVixen).
- Plano de interface em 4K / 4K UI plane: #1402, parte 1 / part 1 (vht24531).
- Vistas de memória devolvidas quando a junção falha / views put back when a joined map fails: #1393 (pLexiiCoGrapher).
- Limites de texturas, prioridade do armazenamento, índice das peças / texture job limits, storage priority, pieces index: #1296, #1276, #1294 (marquezinii).
- FMA separado nas sombras em mosaico / FMA split in the tiled shadows: #1225 (Jaerin; ideia do fork "bandaid" do larp / idea from the "bandaid" larp fork).
- Água preta com GI Ultra / black water at GI Ultra: #533 (aqu1nex), porte de / port of Nerr/larp-nerr f73e22b; a linha do Ultra protegida como no / the Ultra row guarded as in larp-rt-ultra (sov87).
- Estruturas de topo para traçar rápido / top levels built for fast trace: f12cd372; ideia e medida de / idea and measurement from bullee04-glitch/larp-cnf (834e46a1, 47e08385).

**Outros / Others (0.6.12):**

- **ScriptHook VI** (modpapi/scripthook-vi, GPL-3.0): lugares e ideias (não código) para os mods do F10; os nomes, hashes e contagens de células dos comandos de script e os nomes dos modelos vêm do **NativeDB** do ScriptHook VI (**CC BY 4.0**). / Places and ideas (not code) for the F10 mods; script command names, hashes and cell counts and model names come from ScriptHook VI's **NativeDB** (**CC BY 4.0**).
- **Simple Icons** 11.15.0 (CC0 1.0): os desenhos das marcas do F10 e do lançador até a 0.6.14; na 0.6.15 elas foram trocadas pelos desenhos próprios do passe 042. / The marks' paths in the F10 menu and the launcher up to 0.6.14; in 0.6.15 they were replaced by design pass 042's own drawings.

## Portes da 0.6.11 (motor FAVELA-28) / Ports in 0.6.11 (engine FAVELA-28)

Todos GPL-3.0, com o autor e o commit de origem na mensagem de cada commit em [`motor/`](motor/). / All GPL-3.0; each commit in [`motor/`](motor/) names its author and source commit.

**larpcity/larp**, pull requests e autores / pull requests and authors:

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

**skuza-oss/vodka** e colaboradores / and contributors:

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
