# Créditos de código de terceiros (GPL-3.0)

O motor FAVELA é GPL-3.0. Trechos portados de forks GPL-3.0 ficam listados aqui, com o commit de origem e a chave que os liga.

## skuza-oss/vodka (GPL-3.0), v0.7.7: preparo de CPU, porte de 17/12/2026

Copyright (C) os autores da vodka (skuzadev e colaboradores). Portado sob a GPL-3.0, adaptado ao nosso motor.

- `LARP_VODKA_STRIPES`: 4096 listras com hash para os registros de descritor, leitor que estaciona em `WaitOnAddress` e listras com hash para os locks de make-slot. Origem: 8a34cee8 ("hashed 4096 stripes") e o protocolo de `read_striped`/`wait_for_writer` da v0.7.7 (`crates/larp-gpu/src/descriptor.rs`, `renderopt.rs`).
- `LARP_VODKA_SAFECOPY`: cópia de memória do título em SSE sem estado AVX (<64 B) e AVX2 (≥64 B), com o handler cobrindo as faixas de instrução. Origem: 8a34cee8 B7 ("zero-vzeroupper safecopy") (`crates/larp-gpu/src/safecopy.rs`).
- `LARP_FEED_AHEAD_BRIDGE` (22/12/2026): a ideia de o juntador do heap alimentado unir trechos com buraco de até 2048 bytes, lendo o buraco da memória do título só onde a CPU é dona, e de um plano de cópias próprio em vez de reordenar tudo no envio (`LARP_FEED_AHEAD_RECORD`). Origem: 7fc1ea06, `heapfeed.rs` e `host/copy_stream.rs`, pelo estudo `muse/relatorios/re-preparo-anexo-vodka-2026-12-22.md`. Só a ideia e o limite; o código é nosso (`crates/larp-gpu/src/heapfeed.rs`, `host.rs`, `feedahead.rs`), sobre a ponte que já tínhamos de larpcity/larp#6315.

## Kelvaroq (GPL-3.0-or-later): contagem da malha tirada dos escalares do programa, 17/12 e 22/12/2026

Portado de `kelvaroq-shader`, `emit/mesh_counts.rs`: a caminhada que lê a contagem dos dois escalares do pedido de alocação (sem memória de grupo e sem barreira) e a subida até o bloco por onde toda linha passa. Sem a prova de uniformidade deles. A dobra por baixo, a parada das voltas vazias e a leitura única são nossas.

- `LARP_MESH_COUNTS_FOLD` (`on` e `lean`): `crates/larp-shader/src/emit/lower.rs` e `crates/larp-shader/src/emit/bitcode.rs`.

## Darner (TrustNo1, GPL-3.0), como publicado na skuza-oss/vodka (GPL-3.0): efeitos de câmera, 19/12/2026

Só o conhecimento de onde os efeitos estão nos programas e no código do jogo; o código é nosso. Antes do Darner, o VIda e o VI-Patch de ZiZc3.

- `vignette`, `dark_edges`, `heat_haze`, `depth_of_field` (`LARP_VIGNETTE`, `LARP_DARK_EDGES`, `LARP_HEAT_HAZE`, `LARP_DEPTH_OF_FIELD`): `crates/larp-gpu/src/camera.rs`.
- `aim_vignette` (`LARP_AIM_VIGNETTE`): `crates/larp-hle/src/mechanics/aimvignette.rs`.

## VGLALALA, vodka-rdna e skuza-oss/vodka PR #4573 (GPL-3.0), vindo de larp-more-better v0.6.3: redução do amostrador que compara, 20/12/2026

O defeito e a ideia do conserto são deles; o código é nosso.

- `LARP_COMPARE_REDUCTION`: a comparação toma o lugar do campo de redução do `D3D12_FILTER` em vez de só somar o bit 0x80. Origem: VGLALALA/vodka-rdna `bee70e6` (`crates/larp-shader/src/emit/sampler.rs`, `by_hash.rs`).
- `LARP_ALLOC16_RACE_FIX`: a trava do próprio alocador em volta do teste de tamanho. A ideia veio da descrição do VIctory-xmem (PR #466, vMohammad24); endereços conferidos nas instruções do jogo, código nosso.
- `LARP_ALLOC16_WATCH`: a ideia de vigiar os conjuntos de registros veio de descrições de outros forks; o limite e o código são nossos, lidos nas instruções do jogo. Só avisa.

## Lugares das rotas do benchmark, 20/12/2026

Só coordenadas de lugares; as rotas (`docs/bench/favela-curta.json`, `favela-completa.json`), as câmeras e o código são nossos.

- `AvixWinner/open-all-interiors` @f7cbb49 (GPL-3.0): `loja_posto`, `parada_caminhoes`, `fazenda`.
- `kylepelham/El1xr`, `docs/trainer-script.md` (GPL-3.0): `lanchonete`, `bairro`.
- gtadb.org and contributors e Open GTA 6 Map (fbritoferreira), CC BY 4.0: `centro`, `centro_noite`, `via_expressa`, `rua_densa`, `praia`, `sobrevoo`, `pantano`.

Rotas da terceira versão (`docs/bench/favela-curta-v3.json`, `favela-completa-v3.json`), 22/12/2026:

- Open GTA 6 Map (`fbritoferreira/gta6` @e3fea66), CC BY 4.0: os lugares das 30 cenas, convertidos para metros do mundo por nós.
- `AvixWinner/open-all-interiors` @f7cbb49 (GPL-3.0): interiores usados para conferir a conversão e as cotas.

Rota de velocidade (`docs/bench/favela-velocidade-v1.json`), 22/12/2026:

- VIrage (`VIrage-bench/VIrage`, GPL-3.0), `tracks/zones/fast-drive.toml`: o caminho da câmera, dividido em quatro lugares e reduzido por `docs/bench/gera-velocidade.py`.

## Iluminação global em Ultra, 20/12/2026

- Cache de reflexos do GI em Ultra (`LARP_GI_ULTRA_CACHE`): o defeito e o desenho do conserto são de zeldapkmn, larpcity/larp PR #5225, como também em skuza-oss/vodka #902 (GPL-3.0); a regra no tradutor é nossa (`crates/larp-shader/src/emit/by_hash/gi_ultra_cache.rs`).
- Valores da tabela do GI em Ultra (`LARP_GI_ULTRA_FIX`) e a água em GI Ultra (`LARP_WATER_RESOLVE`): skuza-oss/vodka PR #533 (aqu1nex), porte de Nerr/larp-nerr f73e22b (GPL-3.0-or-later) (`apps/larp/src/gi_ultra.rs`, `crates/larp-shader/src/emit/by_hash/water_resolve.rs`).

## Trava de leitura da memória, 20/12/2026

- Fechar uma trava de leitura não tira mais a de escrita aberta no mesmo endereço: o defeito foi visto em larpcity/larp #5466 (GPL-3.0-or-later) (`crates/larp-gpu/src/wcheap.rs`).

## Saves de outros motores, 20/12/2026

- Conversão segura dos saves no formato antigo (um arquivo por blob): skuza-oss/vodka (GPL-3.0-or-later), `crates/larp-hle/src/modules/xgamesave.rs` e `xgamesave/layout.rs` (`crates/larp-hle/src/modules/xgamesave.rs`).

## larp-more-better v0.8.1 (GPL-3.0), Beer: escala do depth bias do D16_S8, 22/12/2026

Copyright (C) os autores do larp-more-better e Beer. Portado sob a GPL-3.0 do commit 82a3657 (`crates/larp-gpu/src/pipeline/host.rs`: `D16_S8`, `d16_bias`, `scale_bias`), adaptado ao nosso motor e desligado por padrão.

- `LARP_D16_BIAS`: o depth bias constante de um pipeline do jogo com a profundidade de 16 bits do console (formato 118, que hospedamos em 24 bits) é multiplicado por 256. Origem: larp-more-better v0.8.1, "Beer's `D16_S8` depth-bias scaling" (correção do tremor da sombra dos faróis).

## Menu F10 em seções, 22/12/2026

- `LARP_F10_SECOES`: os títulos dentro de cada aba e a linha apagada quando depende de outra são ideias vistas no menu da skuza-oss/vodka v0.9.0 (GPL-3.0-or-later, `crates/larp-hle/src/settings/menu/catalog.rs`). Nenhum código nem texto de lá: a regra e as frases são nossas (`crates/larp-hle/src/settings/menu/secoes.rs`).

## skuza-oss/vodka v0.9.0 (GPL-3.0-or-later): consertos de imagem, 22/12/2026

Copyright (C) os autores do VODKA e dos projetos que ele credita. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor; tudo desligado por padrão. Nenhum shader de substituição do VODKA (`shaders/replace`) foi lido para o porte nem copiado.

- `LARP_SECONDARY_MIP_BIAS`: a nitidez que o jogo define para o upscaler (palavra 12 dos samplers). Origem: 951d032, PR #1099 de ilovetoscam; o modo `soft` vem do relato de PowerGame2002 (#3853) (`crates/larp-gpu/src/sampler.rs`).
- `LARP_ANISO_16`: filtro anisotrópico em 16x. Origem: larp-more-better, como está no VODKA v0.9.0; pedidos de xdNevermore (#1415) e hodenbaer (#1578) (`crates/larp-gpu/src/sampler.rs`).
- `LARP_HAIR_TABLES`: as tabelas de cor do cabelo lidas na gravação da cópia. Origem: 31c12b6 e 2d2073b (#1881, #4932; larpcity/larp #3450), de sanleesam, pedrovl97-netizen, fromthemoonx e 1tsethan, como o VODKA os credita (`crates/larp-gpu/src/hairtables.rs`).
- `LARP_MAKEUP`: o rosto escuro e brilhante com a maquiagem do espelho. Origem: larpcity/larp #3260 e #3261, de iPixzl (problema #3259), como está no VODKA `cde79c7` (`crates/larp-shader/src/emit/by_hash.rs`, `by_hash/bounded_scalar_reads.rs`, `lower.rs`, `native.rs`).
- `LARP_CUBE_ARRAYS`: o perfil das lâmpadas distantes lido como arranjo de cubos. Origem: larp #1221, de PandaChanMan, como está no VODKA v0.9.0 (`crates/larp-shader/src/emit/by_hash/cube_arrays.rs`, `lower.rs`).
- `LARP_ROAD_GRADIENTS`: os gradientes das normais do asfalto feitos acima dos desvios. Origem: 338c552 e 643a8c3, a partir do #1566 de rison1337 (`crates/larp-shader/src/emit/bitcode/opt.rs`).
- `LARP_FULL_REFLECTIONS` (opção): reflexos traçados no tamanho em que a cena é desenhada em todos os níveis. Origem: `full_reflections` do VODKA v0.9.0, com o trabalho de Beer, larp-more-better e freyandere (#5090) (`apps/larp/src/gi_ultra.rs`).
- `LARP_WATER_FALLBACK`: o resolve temporal dos reflexos da água confere o número do raio antes de usar a cor de reserva. Origem: 0585b40 (v0.7.1), a partir do iceboerg00/larp-amd #720 de TibixDev (`crates/larp-shader/src/emit/{by_hash,lower}.rs`).
- `LARP_GI_ULTRA_RETURN`: as listas de ladrilhos dos reflexos e as sondas voltam ao tamanho do nível atual depois do Ultra. Origem: f00685b (#5188, #5189) (`apps/larp/src/hooks.rs`, `crates/larp-game/src/hooks.rs`).
- `LARP_WINDOW_FENCE`: a espera entre o recorte das janelas distantes e o desenho delas. Origem: ae22008, PR #4360 de BUZZARDGTA, desenho da barreira de Obuk0 (`crates/larp-gpu/src/{barriers,draw}.rs`).
- `LARP_RECT_HALF_EVEN`: os cantos dos retângulos feitos na CPU arredondam como a placa. Origem: 339b188, PR #4879 de notgoodatstocks, a partir do JAXE 735b23a27d (`crates/larp-gpu/src/primitive.rs`).
- `LARP_PIECES_ZERO_UNREAD`: uma peça cuja cópia do sistema não pôde ser lida sobe em zeros. Origem: a9ddea7 (`crates/larp-gpu/src/pieces.rs`).
- `LARP_FEED_RETAKE`: o que não subiu do heap gráfico por falta de memória de envio sobe no envio seguinte. Origem: 259f05c (`crates/larp-gpu/src/heapfeed.rs`).
- `LARP_FED_CBV_CARD` (teste, nunca padrão): as constantes desalinhadas do heap gráfico copiadas na placa. Origem: ideia de c29e142; a forma em lote de 85f9322 não foi portada (`crates/larp-gpu/src/{draw,heapfeed}.rs`).
- `LARP_RR_CUT_KEEP`: os guias do Ray Reconstruction ficam no corte de câmera. Origem: 5f2120c, PR #4251 de Rohan03x (`crates/larp-gpu/src/rr.rs`, `rr/{gbuffer,hit}.rs`).
- `LARP_RR_HOLD_FRAMES`: a última imagem do Ray Reconstruction fica numa falha curta. Origem: 8ba2f2c, PR #4202 de ryacos (`crates/larp-gpu/src/dlss.rs`).
- `LARP_DLSS_MASK_COMBINE`: a máscara de transparência do jogo junta-se à que o Ray Reconstruction recebe. Origem: 2d46a581 e 72a165b4, PR #4265 de Finesse9x (larpcity/larp), e recompdev/tequila 531b151 (`crates/larp-gpu/src/dlss.rs`, `rr/convert.rs`).
- `LARP_RR_WATER`: a superfície da água entra nas guias do Ray Reconstruction. Origem: a7faaf5 (`crates/larp-gpu/src/rr/water.rs`, `rr/convert.rs`); a ideia é do larp-more-better.

## Chuva do passeio livre (`LARP_RAIN_FIX`), 22/12/2026

- Portado do VODKA 0.9.0, skuza-oss/vodka `e71f45a` (GPL-3.0-or-later): `apps/larp/src/rain.rs` e a escolha em `crates/larp-hle/src/settings.rs`, commits `e8e1a6c`, `17b0a51` (a parte de `rain.rs`), `2ee84de`, `bc03b22`, `3f8b7d7`, `3bfdc0f`, `50a5827` e `6cbc42c`. Aqui: `apps/larp/src/rain.rs` e `crates/larp-hle/src/rainfix.rs`, desligado por padrão.
- Autoria que o VODKA declara: Enlil e @kGierek (PRs #1652 e #2326, GPL-3.0-or-later), o céu e a força da chuva por CUWF (PR #4407), sobre o Larp Universal Rain Fix de KetcappDev (MIT, https://github.com/KetcappDev/Larp-Universal-Rain-Fix), cuja licença segue:

```
MIT License

Copyright (c) 2026 Larp-Universal-Rain-Fix contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
## larp-more-better v0.8.1 (GPL-3.0), Vodka #4020: reparo de textura incompleta, 22/12/2026

Copyright (C) os autores do larp-more-better e da vodka. Portado sob a GPL-3.0 do commit 82a3657 (`crates/larp-gpu/src/mips.rs`: `read_levels`, `record_pieces`, com os testes), adaptado e desligado por padrão.

- `LARP_MIPS_REPAIR`: uma leitura que traz a textura 2D inteira conserta a textura mostrada com pedaços faltando ou grossa demais. A outra metade (`LARP_MIPS_KEEP_WHOLE`) já tinha vindo da vodka v0.7.1.

## larp-more-better v0.8.1 (GPL-3.0): histórico da geração de quadros só depois do Present, 22/12/2026

Copyright (C) os autores do larp-more-better. A regra é do commit 82a3657 (`crates/larp-gpu/src/dlssfg.rs`: `StreamlineHistory`; `host.rs`: `commit` depois do Present); o código é nosso, desligado por padrão.

- `LARP_SL_HISTORY_COMMIT`: o quadro anterior do DLSS-G é o último que um Present mostrou com a geração ligada, e não o último marcado.

## larp-more-better v0.8.1 (GPL-3.0): câmera da placa para a geração de quadros, 22/12/2026

Copyright (C) os autores do larp-more-better. A ideia, o lugar da câmera nas constantes do resolve dos reflexos e as conferências (jitter, campo de visão, formato) são do commit 82a3657 (`crates/larp-gpu/src/dlssfg.rs`: `View::synced`; `rrhit.rs`: `read_cbv_camera`); o código é nosso, com um modo que só mede.

- `LARP_FG_CAMERA`: `synced` usa a câmera do quadro que a placa desenha; `watch` só conta quantas vezes a do jogo é outra.

## larp-more-better v0.8.1 (GPL-3.0): limite da memória dividida entre texturas, 22/12/2026

Copyright (C) os autores do larp-more-better. Portado sob a GPL-3.0 do commit 82a3657 (`crates/larp-gpu/src/poolheap.rs`: `common_bytes`, `allowed_overlap`), adaptado ao nosso empacotador. Liga sozinho só em placa de pouca memória, quando há espaço livre para ele.

- `LARP_ALIAS_OVERLAP_LIMIT`: duas texturas do pool do jogo só se sobrepõem na placa até o tanto de bytes que dividem no jogo.

## larp-more-better v0.8.1 (GPL-3.0): partes de um despacho pelo tamanho de render, 23/12/2026

Copyright (C) os autores do larp-more-better. A ideia (menos partes quando o tamanho de render deixa, e quantos grupos cada programa pede por quadrado da tela) é do commit 82a3657 (`crates/larp-gpu/src/indirect.rs`: `split_parts_for`, `LARP_SMART_SPLIT`); a leitura dos programas foi refeita e o código é nosso, desligado por padrão.

- `LARP_SPLIT_BY_SIZE`: nove programas saem nas partes que o tamanho da imagem pede, lido da textura do próprio despacho, com uma conferência na placa que devolve as quatro partes se um registro passar do limite.

## larp-more-better v0.8.1 (GPL-3.0): atlas e espaçamento das sondas do GI Ultra, 22/12/2026

Copyright (C) os autores do larp-more-better. Os campos e os valores vêm do commit 82a3657 (`crates/larp-hle/src/rtultra.rs`); a conferência dos bytes e o código são nossos, desligados por padrão.

- `LARP_GI_ULTRA_ATLAS`, `LARP_GI_ULTRA_PROBES`: só para achar a causa do azul do motel no GI Ultra.

## PengVIn (GPL-3.0-or-later): a fila de cenas do jogo, 22/12/2026

O defeito foi achado por alien, no patch 973e0a6 do PengVIn. Conferimos os endereços no nosso executável do jogo; o código é nosso e só lê.

- `LARP_SCENE_QUEUE_WATCH`: diz quantos objetos a fila chega a ter, de 47.500 lugares.

## PengVIn (GPL-3.0-or-later): o som seco junto com a convolução, 22/12/2026

A ideia é da issue b666414 do PengVIn, com o teste de quem a relatou; o código é nosso, desligado por padrão.

- `LARP_DSP_DRY`: a saída da convolução leva também o som de entrada.

## PengVIn 0.3.3 (GPL-3.0-or-later): proteções contra paradas e travamentos do jogo, 30/12/2026

Copyright (C) os autores do PengVIn. Do commit 868b0c82. Os endereços e as instruções foram conferidos no nosso executável do jogo.

- `LARP_ENTITY_LOOKUP_END`: os dois trechos de código vêm de `entity_lookup.rs`; a contagem de grupos é nossa (`apps/larp/src/guards/entity_lookup.rs`).
- `LARP_EVENT_SLOTS_FIX`: o defeito foi achado por eles; o código é nosso, escrito a partir das instruções do jogo.
- `LARP_ASYNC_JOB_SPARE`: a ideia dos lugares de reserva é de `async_job_pool.rs`; o código é nosso.
- `LARP_POOL_WATCH`: os lugares dos contadores vêm de `constant_heap.rs`; o código é nosso e só lê.
- `LARP_MAP_TYPES_LIMIT`: portado de `title/map_types.rs`. `LARP_INTERIOR_POOL`: a ideia é deles.
- `LARP_SPIN_FIXES`: portado de `spin_fixes.rs`, que veio do larp-more-better (GPL-3.0). Desligado por padrão.

`LARP_REFLEX_MIN_QUEUE` usa um campo público da NVAPI; que ele ajuda em cena cheia é achado do larp-more-better (GPL-3.0). O código é nosso.

## Proteções portadas de outros projetos do jogo (GPL-3.0-or-later), 30/12/2026

Copyright (C) os autores de cada projeto. Os endereços e as instruções foram conferidos no nosso executável do jogo; onde não diz "portado", o código é nosso, escrito a partir do achado deles.

- Tequila (68c3becd) e Darner (bc59b57d): os lugares das coisas guardadas por nome e dos objetos do mundo (`LARP_NAMED_ROOM`, `LARP_OBJECT_ROOM`). Darner (7e3f2378): `LARP_UPLOAD_LIST_END` e `LARP_EMPTY_REQUEST_GUARD`. Chegaram a nós pelo LarpSandwich e pela Leonida (Mandy).
- Leonida, de Mandy: `LARP_RETURN_LISTS`, `LARP_MANY_DOORS`, `LARP_LIGHT_CACHE_CLEAR`, `LARP_SCRIPT_END` e a soltura tardia da memória do gerador de quadros (`LARP_SL_FG_LET_GO_LATER`).
- QFV, pelo LarpCity: `LARP_ELEMENT_POOL_GUARD`.
- larp-more-better 0.9.0, Tequila 0.7.2 e NEAT (`ray_pool.rs`): `LARP_RT_ROOM`.
- champagne, do LarpSandwich: `LARP_SHARED_PAGES`, portado de `engine/shared_pages.rs`.
- LarpCity: `LARP_STALE_JOB_GUARD` (`stale_job.rs`) e `LARP_SAVE_ON_CARD_LOSS` (fdcc2f0; achado por iTwiixZ e Sinkleberg).
- LarpSandwich (`engine/visible.rs`), Darner (`instance_list.rs`) e VODKA PR 96, de grosterr e sanleesam: `LARP_VISIBLE_GUARD`, portado.
- PengVIn (`job_workers.rs`), pelo LarpCity: `LARP_JOB_WAKE`. Desligado por padrão.
- Clancy (`pipelines.rs`): o programa que `LARP_RTX50_SKIP_GLASS` deixa de fora. Desligado por padrão.

## Processador por marca, 22/12/2026

Escrito para o FAVELA; as ideias e os limites vieram dos projetos abaixo, todos sob a GPL-3.0. Nada foi copiado linha a linha.

- Reconhecer o processador (`crates/larp-core/src/processor.rs`): skuza-oss/vodka 6c64949 e 0.9.0 (contar por tipo de núcleo), larp-more-better (núcleo sem cache L3 é o de baixo consumo; o bloco precisa dos 14 fios do console) e Victory Bogdy (cache de cada bloco lido com os núcleos embaixo dele).
- `LARP_CORES=auto` (`crates/larp-hle/src/modules/placement.rs`): larp-more-better (o bloco de cache maior do X3D duplo; os de baixo consumo fora, por preferência).
- `LARP_BG_ECORES` (`crates/larp-gpu/src/pipeline/bgcores.rs`): skuza-oss/vodka 360e65a (trabalho de fundo nos núcleos econômicos); aqui por preferência, e o que o quadro espera volta a todos os núcleos.
- `LARP_TITLE_PRIORITY_MAX` sozinho em 1 até 12 fios (`crates/larp-hle/src/modules/kernel.rs`): o limite é do skuza-oss/vodka 0.9.0.
- `LARP_PRIORITY_BOOST` (`crates/larp-hle/src/modules/kernel.rs`): skuza-oss/vodka e larp-more-better (manter o impulso do Windows).
- `LARP_NO_ECOQOS` (`crates/larp-hle/src/runtime.rs`): skuza-oss/vodka (`configure_throttling`).
- Remendos de instrução ligados em todo Intel (`crates/larp-loader/src/console_insn.rs`): o padrão é o do skuza-oss/vodka; os remendos já tinham crédito.
- Leitores de disco: 4 até 12 fios, e `LARP_DSTORAGE_STAGING_MB=auto` pela memória (`crates/larp-hle/src/modules/dstorage.rs`): skuza-oss/vodka 0.9.0 (`worker_pool`, `staging_floor`).
## Reconhecer e escolher a placa de vídeo, 22/12/2026

O código é nosso; as ideias são dos projetos abaixo.

- Placa dedicada na frente da integrada: skuza-oss/vodka 0.9.0 (GPL-3.0-or-later), `crates/larp-gpu/src/host.rs` (`crates/larp-gpu/src/cardpick.rs`). O código `0x73f0` da RX 7600M XT: o mesmo projeto, `crates/larp-gpu/src/vendor.rs` (`crates/larp-gpu/src/amdgen.rs`).
- Placa escolhida por uma chave, fabricante pelo núcleo do Windows, geração das placas Intel pelo código e a linha com o que a placa oferece: VIctory Bogdy 2.7.0 (GPL-3.0-only), `crates/bogdy-gpu/src/adapter.rs`, `vendor.rs`, `intel.rs` e `caps.rs` (`crates/larp-gpu/src/cardpick.rs`, `intelgen.rs`, `cardcaps.rs`).
- Chave de teste da memória dividida (`LARP_UMA`): larp-more-better (GPL-3.0-or-later), `crates/larp-gpu/src/host.rs`.
- Códigos das placas: listas públicas dos drivers de Linux da AMD e da Intel (MIT).

## Memória das placas menores, 22/12/2026

- Fingir uma placa menor nos testes (`LARP_CARD_MB_AS`), memória das integradas e teto em porcentagem (`--card-budget 75%`): ideias de larp-more-better (GPL-3.0-or-later), `crates/larp-gpu/src/cardmem.rs`; o código é nosso.
- Partilhar o bloco conforme a necessidade (`LARP_ALIAS_SHARE=need`) e segurar as texturas soltas há pouco (`LARP_TEX_KEEP_RECENT`): adaptados de VIctory Bogdy 2.7.0 (GPL-3.0-only), `crates/bogdy-gpu/src/cardmem.rs` e `mips.rs`.
- Prioridade do bloco partilhado (`LARP_RESIDENCY_ALIAS_POOL`): ideia de skuza-oss/vodka 0.9.0 (GPL-3.0-or-later), `crates/larp-gpu/src/poolheap.rs`; escrito por nós a partir da documentação do D3D12.

## Raios nas placas AMD e Intel, 22/12/2026

- Pular o que percorre estrutura nunca montada (`LARP_DROP_UNBUILT_RT`) e o caminho da RX 6000 (`LARP_RDNA2_RT`): adaptados de skuza-oss/vodka 0.9.0 (GPL-3.0-or-later), commits `8c73a03` e `d3f3e83`.
- Espera depois da estrutura vazia na Intel (`LARP_RT_EMPTY_WAIT`): a partir de uma nota de VIctory Bogdy 2.7.0 (GPL-3.0-only); o código é nosso.
- `LARP_RT_FULL_TLAS` e `LARP_RT_UPDATE_FLAGS`: escritos por nós a partir da especificação pública do DXR.

## Ampliação e geração de quadros por placa, 22/12/2026

- Aceitar o aviso de memória cheia do DLSS-G (`LARP_SL_VRAM_WARNING`) e zerar o contador do XeSS-FG: adaptados de skuza-oss/vodka 0.9.0 (GPL-3.0-or-later), `streamline.rs` e commit `0494fe7` (#4687, justlacia).
- Máscara reativa no XeSS (`LARP_XESS_REACTIVE`): adaptada de VIctory Bogdy 2.7.0 (GPL-3.0-only), `crates/bogdy-gpu/src/xess.rs`.

## Queda da placa, 22/12/2026

- Memória dos últimos dois minutos no relatório (`LARP_MEMORY_TRAIL`) e partida cuidadosa depois de duas quedas (`LARP_SAFE_START`): ideias de VIctory Bogdy 2.7.0 (GPL-3.0-only); o código é nosso.

## Guarda dos pedidos indiretos dos raios, 22/12/2026

- `LARP_GUARD_RT_DISPATCH`: portado de skuza-oss/vodka 0.9.0 (GPL-3.0-or-later), `crates/larp-gpu/src/indirect.rs`, que o adaptou do trabalho de shadow9owo na larp-amd (#873).

## Compilação de shaders por placa, 22/12/2026

- Vidro quebrável só na RX 7000 (`LARP_AMD_GLASS_PREPASS`): regra de skuza-oss/vodka 0.9.0 (GPL-3.0-or-later), `crates/larp-gpu/src/vendor.rs`.
- Proteção do compilador também na Intel (`LARP_COMPILER_GUARD`): ideia de larp-more-better (GPL-3.0-or-later).
- Quantos compiladores ao mesmo tempo na Intel: números de VIctory Bogdy 2.7.0 (GPL-3.0-only); o código é nosso.
## Saves gravados sob o ID zero, 22/12/2026

- Trazer para o ID do título, por cópia, o que ficou em `00000000` quando o `MicrosoftGame.config` não foi lido: a ideia é de skuza-oss/vodka 14ba971 (GPL-3.0); a cópia em pasta própria, conferida arquivo por arquivo e só então renomeada, e as regras (nunca mesclar, nunca escrever por cima, original intocado) são nossas (`crates/larp-hle/src/modules/xgamesave_zero.rs`; só desenho e testes, ainda sem chamada).

## Tradução de shaders por placa, 22/12/2026

- Um vidro a mais na lista da RX 7000 e RX 9000 (`LARP_NO_LIVE_QUADS`): skuza-oss/vodka 0.9.0 (GPL-3.0-or-later), `crates/larp-gpu/src/vendor.rs`, `kill_exclusions` (#1928 e VGLALALA, vodka-rdna #87) (`crates/larp-shader/src/emit/mod.rs`).
- `LARP_RQ_BRANCH=auto` e os programas de malha sem dobra nas placas Intel (`LARP_MESH_FOLD_ANY_WAVE`): código nosso.

## skuza-oss/vodka v0.9.0 (GPL-3.0-or-later): threads de gravação do jogo, 22/12/2026

Copyright (C) skuzadev e os colaboradores do VODKA. Portado sob a GPL-3.0 de `apps/larp/src/subrender.rs` e `crates/larp-hle/src/modules/waits.rs`, reescrito para o nosso motor e desligado por padrão.

- `LARP_SUBRENDER_DEFER_WAKE`: as threads de gravação só são acordadas quando a onda inteira está na fila. Origem: 0f7180a (`apps/larp/src/subrender/waves.rs`).
- `LARP_SUBRENDER_SKIP_YIELD`: a cessão no meio de uma fase volta na hora. Origem: d16acab (`crates/larp-hle/src/modules/waits.rs`, `apps/larp/src/subrender/waves.rs`).
- O medidor `LARP_SUBRENDER_TIMES` é nosso.

## Poucos núcleos, 22/12/2026

- `LARP_FEW_CORES`: a ideia de abrir menos threads de gravação em processador pequeno é de skuza-oss/vodka 8ae22b0 (skuzadev, GPL-3.0-or-later, `apps/larp/src/subrender.rs`, `default_workers`). A regra (núcleos físicos rápidos, e não metade das threads), o reforço de prioridade e o código são nossos (`apps/larp/src/few_cores.rs`, `crates/larp-hle/src/modules/placement.rs`).

## skuza-oss/vodka v0.9.0 (GPL-3.0), linhas de constantes que o driver não pode conhecer, 22/12/2026

Copyright (C) os autores do VODKA. Portado sob a GPL-3.0, adaptado ao nosso motor e desligado por padrão.

- `LARP_USER_ZERO` nas vistas de constantes promovidas: b66448f, PR #3894 de subbon, a partir do #3213 de shiroaki193.
- `LARP_USER_ZERO` no estágio de pixel da máscara de quad: 1b022a5, a partir do #3920 de Cheetostain.

## skuza-oss/vodka (GPL-3.0): pasta própria para os mods, 22/12/2026

- `LARP_MODS_DIR` (`apps/larp/src/mods.rs`): a ideia de uma variável com a pasta dos mods é da vodka. O código, a ordem de carga (`ordem-mods.txt`), `LARP_MODS_DIR_ONLY` e a marca do arquivo sendo carregado (`LARP_MODS_MARK`) são nossos. Desligado de fábrica.

## VODKA 0.9.0 (GPL-3.0-or-later): constância do quadro e estabilidade, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a (22/12/2026), adaptado ao nosso motor e desligado por padrão.

- `LARP_FRAME_PACING`: o controlador que segura a espera do flip num intervalo parejo. Origem: @MiB119, skuza-oss/vodka PR #2566 (a310a04f), como está em `crates/larp-gpu/src/frame/framepace.rs` do VODKA 0.9.0, com os testes; ceder à geração de quadros vem de `aaca4bf` (#4946, #4954), e marcar o fim do envio antes da espera, do `reflex.rs` deles. O modo `2`, a conta do que a espera acrescenta e a régua sobre quadros medidos são nossos.
- `LARP_SL_RESET_ON_HITCH`: largar o histórico da DLSS-G depois de um engasgo. Origem: larp-more-better v0.8.0 (b72e757d06), adaptado no VODKA em `a73b329` (`history_gap`, `crates/larp-gpu/src/dlssfg.rs`), com o teste.
- `LARP_HEAP_RETRY`: pedir de novo um heap de descritores que falhou, com as escritas guardadas. Origem: @harkis123, skuza-oss/vodka PR #4842 (7728ad86), no VODKA em `3bf6b12` (`crates/larp-gpu/src/descriptor.rs`), com os testes. Não trouxemos a parte dele que pula binds incompletos nem a que recusa um heap cujos slots não foram zerados.

## VODKA 0.9.0 (GPL-3.0-or-later), o laço de clwb do jogo, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor. Liga sozinho só em processador AMD que tem `clwb`.

- `LARP_SKIP_TITLE_CLWB`: não rodar o laço de `clwb` do jogo sobre a faixa que a alimentação do heap acabou de ouvir. Origem: skuza-oss/vodka `34f5be7` (`apps/larp/src/heap_events.rs`), com o teste do retorno. Lá vem ligado.

## VODKA 0.9.0 (GPL-3.0-or-later), o modelo do DLSS por placa e modo, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor e desligado por padrão.

- `LARP_DLSS_PRESET=card`: o modelo que a NVIDIA indica para cada modo, e o K em todos os modos nas RTX 20 e 30. Origem: o "Auto" do VODKA 0.9.0 (`crates/larp-gpu/src/dlss.rs`, `sr_preset`). A escolha do K nas RTX 20/30 já tinha vindo do larpcity/larp #6611.

## VODKA 0.9.0 (GPL-3.0-or-later), reserva de vídeo para a geração de quadros, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor e ligado por padrão.

- `LARP_FG_VRAM_RESERVE`: folga de memória de vídeo para as rajadas do gerador, só onde a nossa margem é menor. Origem: skuza-oss/vodka `2d9c4a5`, `635b010` e `efeaa2a` (`crates/larp-gpu/src/cardmem.rs`), adaptado de @lixonik (#3351). Lá vem ligado.

## VODKA 0.9.0 (GPL-3.0-or-later), orçamento da placa num quadro longo, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor e desligado por padrão.

- `LARP_KEPT_MIPS_RESAMPLE`: o cache de texturas segue o orçamento também dentro de um quadro longo, e orçamento zero vale como nenhum. Origem: skuza-oss/vodka `7b6aca2`, de @justlacia (#4378 e #4381). Lá é sempre assim.

## VODKA 0.9.0 (GPL-3.0-or-later), pool de contextos dos lotes do quadro, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor. Liga sozinho só em processador de até 16 threads.

- `LARP_FRAME_BATCH_POOL`: mais contextos para os lotes de tarefas do quadro. Origem: skuza-oss/vodka `d0f2baa` e `7ed0c86` (`apps/larp/src/batch_contexts.rs`), de @notgoodatstocks (#4882), original da Vilocity `85e8db98`. Lá vem ligado.

## VODKA 0.9.0 (GPL-3.0-or-later), ritmo do gerador próprio (FSR), 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor. Liga sozinho só com placa AMD ou Intel.

- `LARP_FG_PACER_TIMER` e `LARP_FG_PACER_SPIN_US`: a linha que mostra os quadros gerados espera num temporizador de alta resolução, sem segurar trava. Origem: skuza-oss/vodka `eb7f416` (`crates/larp-gpu/src/dlssfg.rs`). Lá vem ligado.

## VODKA 0.9.0 (GPL-3.0-or-later), cache de shaders da NVIDIA aberto na carga, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor e desligado por padrão.

- `LARP_DXCACHE_WARM`: um pipeline próprio, novo a cada partida, faz o driver abrir o DXCache durante a carga. Origem: skuza-oss/vodka `b968b0a` e `0a38d9b` (`crates/larp-gpu/src/drivercache.rs`), de @fromthemoonx (#4984); só a sonda e a conta de memória, sem o aparador. Lá vem no automático.

## VODKA 0.9.0 (GPL-3.0-or-later), VSync em divisor exato da tela, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka e dos projetos citados. Portado sob a GPL-3.0 do commit e71f45a, adaptado ao nosso motor e desligado por padrão.

- `LARP_VSYNC_DIVISOR`: com VSync e limite que divide a taxa da tela, cada quadro fica o mesmo número de varreduras. Origem: skuza-oss/vodka `6d9a5d5` (`crates/larp-gpu/src/outputrate.rs` e `host/vblanks.rs`, com os testes), que o tomou do larp-more-better v0.8.0 (`b72e757d06`, GPL-3.0). Lá vem ligado.

## VODKA 0.9.0 (GPL-3.0-or-later), listas de tabela montadas com uma leitura, 22/12/2026

Copyright (C) os autores do skuza-oss/vodka. Três ideias lidas no commit e71f45a e escritas de novo no nosso motor, sob a GPL-3.0, desligadas por padrão.

- `LARP_LIST_ONE_READ`: ler os registros de uma tabela uma vez só antes de montar a lista (`TableSnapshot`), segurar a cópia do heap alimentado uma vez por montagem (`FedBytes`) e pedir adiante a linha por onde cada vista é achada (`prefetch_entry`), de `crates/larp-gpu/src/draw.rs` e `crates/larp-gpu/src/descriptor/stage.rs` de lá. A memória das vistas achadas só pelo endereço, o plano da tabela num lugar só e a conferência (`LARP_LIST_CHECK`) são nossos.
- `LARP_LIST_STEADY` é nossa: lá as vistas das texturas que o jogo transmite seguem perguntadas a cada uso.

## VGLALALA/vodka-rdna (GPL-3.0) e skuza-oss/vodka (GPL-3.0-or-later): duas ideias para placas AMD e de pouca memória, 22/12/2026

Lidas pela internet, código nosso.

- `LARP_ALIAS_HEAP_MAX_MB`: o conjunto partilhado em blocos de até 512 MB. Ideia e nome da chave: VGLALALA/vodka-rdna `c020da70` (`crates/larp-gpu/src/poolheap.rs`).
- `LARP_RT_EMPTY_TRIANGLE`: a estrutura vazia do topo com um triângulo que raio nenhum acerta. Achado e ideia: skuza-oss/vodka, PR #3699, `585c9b7c` (só a parte de `rt.rs`; nada dos programas de troca).

## VISE (letilav0, MIT): onde o jogo mostra as legendas, 22/12/2026

Só o conhecimento de onde estão o desenhista das legendas, o objetivo e as caixas de ajuda (nomes, assinaturas e campos); cada lugar foi conferido por nós nas instruções do jogo e o código é nosso.

- `subtitle_reader` (`LARP_LEITOR`), `LARP_LEGENDA_SONDA`: `crates/larp-hle/src/voz/legenda.rs`.

## VI-Ultrawide (outcome, MIT) e skuza-oss/vodka (GPL-3.0): qualquer formato de tela, 22/12/2026

- `LARP_ULTRAWIDE_PATCHES` e os tamanhos 21:9, 32:9, 16:10, 3:2 e 4:3 novos: os endereços e o código de máquina são do VI-Ultrawide de outcome (<https://github.com/outcome/VI-Ultrawide>, commit 9f5c60f), com a licença dele abaixo (`apps/larp/src/ultrawide_vi.rs`). O jeito de rodá-lo dentro do motor (a memória fica com o motor, o plano da interface ligado) e a lista de 24 tamanhos por formato vêm da skuza-oss/vodka 0.9.0 (GPL-3.0-or-later, `crates/larp-ultrawide`, `crates/larp-game/src/settings.rs`).
- `hud_placement` (`LARP_HUD_PLACEMENT`): os dois lugares do código do jogo são do `safezone_min_x` do VI-Ultrawide; o jeito de centralizar é nosso (`crates/larp-hle/src/mechanics/hud_centro.rs`).

```text
MIT License

Copyright (c) 2026 PicaroDL

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## skuza-oss/vodka 0.9.0 (GPL-3.0): listas gravadas em forma fina, 22/12/2026

- `LARP_THIN_TASKS` (`crates/larp-gpu/src/list/thin.rs` e a pasta `thin`): do VODKA (<https://github.com/skuza-oss/vodka>, `crates/larp-gpu/src/list/thin.rs`) veio só a ideia geral, a lista do jogo anotada primeiro e traduzida por threads nossas. O desenho (a tarefa como unidade, a fila por lista, o que é copiado, a prova `LARP_THIN_CHECK`) e o código são nossos; nenhum trecho foi copiado.

## VIctory-NVIDIA (GPL-3.0-or-later): como o jogo escolhe o intervalo dos quadros, 23/12/2026

- `LARP_DISPLAY_120HZ` (`crates/larp-gpu/src/dxgi.rs`): das notas de `crates/victory-loader/src/frame_rate.rs` (v2026.11.29.02) veio só o fato de que o jogo procura um modo de 120 Hz na lista da tela e tira dela o intervalo que pede. O código é nosso; nenhum trecho foi copiado.

## Darner e vodka-continued (GPL-3.0-or-later): paradas do jogo, leitura de disco e envio, 30/12/2026

Copyright (C) os autores do Darner, do VODKA, do vodka-continued e dos projetos que eles creditam. Código copiado sob a GPL-3.0-or-later e adaptado ao nosso motor. Do repositório deles não veio nenhum binário, chave nem material do jogo.

- `LARP_FRAME_POOL_WAIT` (`crates/larp-loader/src/frame_pools.rs`): Darner 94172d25, de trustno1-coder, `native/crates/darner-loader/src/frame_pools.rs`. São nossos: devolver a trava que o jogo pega antes de parar, esperar também o endereço do reservatório, refazer a leitura inteira e atender a segunda parada (`+0x3202C`).
- `LARP_DSTORAGE_OWN_HANDLES` (`crates/larp-hle/src/modules/dstorage.rs`): Darner 447b9cb1, de Dr.Jumbled (#3951).
- `LARP_KIND_LOOKUP_GUARD` (`crates/larp-loader/src/kind_lookup_guard.rs`): skuza-oss/vodka, como está no vodka-continued.
- `LARP_SCRIPT_LIST_GUARD` (`crates/larp-loader/src/script_list_guard.rs`): Darner e9f9f3601c, de trustno1-coder, pelo porte do vodka-continued 2bfc261, de Sanjxz (`parachute_guard.rs`, só a parte da lista).
- `LARP_PSO_FIRST_BIND_LOCK` (`crates/larp-gpu/src/pipeline/firstbind.rs`), desligada por padrão: vodka-continued 1f1b23a e 06f72da, de ClemEsBot1, sobre a trava de HombaGay420 (skuza-oss/vodka #2656).
- Fila dos objetos que esperam a placa, em ordem de envio (`crates/larp-gpu/src/host/retirement.rs`): Darner 497e8ac6, de Jesper-Andersson, porte do PR #274 de MystifiedSky. Só na fila que apenas solta memória; a outra continua com a nossa espera em duas etapas.

## Darner (TrustNo1/Darner, GPL-3.0-or-later): compute em paralelo e espera própria, 30/12/2026

Copyright (C) os autores do Darner. Código copiado sob a GPL-3.0-or-later e adaptado ao nosso motor. Não veio nenhum binário, chave nem material do jogo.

- `LARP_PARALLEL_COMPUTE`, a parte do jogo (`apps/larp/src/subrender/parallel.rs`): pedido 1351 (autor publicado como "Me"), `native/crates/darner-pc/src/engine/parallel.rs`. São nossos: conferir todos os lugares antes de escrever o primeiro, desfazer o que foi escrito se um falhar e ligar e desligar entre dois quadros.
- `LARP_PARALLEL_COMPUTE`, a espera antes de cada passo do jogo (`crates/larp-gpu/src/reflexlead.rs` e o modo "a placa não segura ninguém" em `crates/larp-gpu/src/reflex.rs`): `native/crates/darner-pc/src/render/lead.rs` e `reflex.rs`, com os pedidos 1351 e 1388 (autor dude-VIctory-lmao).
- O vigia que desliga os dois e registra uma parada (`crates/larp-gpu/src/parallelpair.rs`) é nosso.
- Do PengVIn 0.3.3 (GPL-3.0-or-later, commit 868b0c82, `crates/pengvin-game/src/recording_threads/passes.rs`), no mesmo `parallel.rs`: os cinco lugares que perguntam uma vez só se um passe corre em paralelo, e juntar o que o jogo pede enquanto a chave está desligada.

## skuza-oss/vodka 1.0 (GPL-3.0-or-later): o depósito de registros de desenho, 30/12/2026

Copyright (C) os autores do VODKA. Do `apps/larp/src/record_room.rs`, de sanleesam (PR #3802); o Darner traz a mesma ideia em `apps/darner/src/record_room.rs`. Cada endereço foi lido de novo no nosso executável do jogo.

- `LARP_RECORD_GUARD`: o trecho de código que atende o depósito vazio e a memória própria de cada thread são portados. É nosso o conjunto pedir de novo na visita seguinte (`apps/larp/src/guards/draw_records.rs`).
- `LARP_RECORD_POOL`: portado (o aumento logo depois da divisão da região, o limite de 40.000 e o cálculo do espaço).
- A contagem de quanto o depósito enche, em `LARP_POOL_WATCH`, é nossa.

## PengVIn (GPL-3.0-or-later): som, geração de quadros e janelas distantes, 30/12/2026

Copyright (C) os autores do PengVIn.

- `LARP_MIXER_EFFECT_GUARD`: portado do patch b7e737a, de bloodbanner (`apps/larp/src/guards/audio_effects.rs`).
- `LARP_FG_ROOM_RETRY`: a pausa de 30 quadros quando falta memória de vídeo vem do patch 6ec0689, de kot; o limite de tentativas e o código são nossos (`crates/larp-gpu/src/dlssfg.rs`).
- `LARP_FG_HDR_FLAG`: que o campo da NVIDIA fala do estado da saída foi lido no `dlssg.rs` deles, 868b0c82; o código é nosso.
- `LARP_WINDOW_FENCE`: o código continua sendo o do VODKA (ae22008, PR #4360 de BUZZARDGTA, desenho da barreira de Obuk0). O mesmo defeito está descrito, por outro caminho, na issue 03c2029 de davidj, com a estimativa de custo que a documentação cita.

`LARP_SAVE_ON_SHUTDOWN` é código nosso; a ideia de tratar o desligamento do Windows está nas notas do VIctory Bogdy 3.3.

## Tequila-FPS (GPL-3.0-or-later): a trava do save e a foto em HDR, 30/12/2026

Copyright (C) os autores do Tequila e do Tequila-FPS. Copiado sob a GPL-3.0-or-later do commit 0328ce9e e adaptado ao nosso motor.

- A trava do save, um jogo por vez com os mesmos saves (`apps/larp/src/playing.rs`): `apps/larp/src/native/saves.rs`, que segue `native/crates/tequila-pc/src/system/alone.rs`. O protocolo é o mesmo nos dois motores; os testes com dois processos são nossos.
- A foto com o HDR ligado (`crates/larp-gpu/src/photo/hdr10.rs`): `pq_to_nits`, `roll_off` e a troca de cores do `crates/larp-gpu/src/capture.rs`. Os testes com cores conhecidas são nossos.
