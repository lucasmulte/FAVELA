# Inventário das linhas do F10 (13/12/2026)

Como cada opção do menu F10 (e da aba Gráficos do menu do próprio jogo) pega, ao mudar com ← →:

- **ao vivo**: muda na hora, na própria tecla.
- **recarrega (refaz a imagem)**: muda sem reiniciar o jogo, pelo "frame reset" do próprio jogo (refaz alvos e passes; a imagem pode segurar por um instante). No F10 aplica sozinha 0,4 s depois de soltar a seta (uma recarga só ao passar por vários valores); Enter aplica já, Esc antes disso desfaz.
- **reinício**: vai para o settings.ini na hora; a linha diz "Precisa reiniciar" e o que esta abertura tem, e o aviso do F10 conta quantas esperam. F12 ou △ (duas vezes) reinicia o jogo com todas elas: o jogo fecha do jeito seguro (espera o salvamento) e reabre sozinho pelo que o abriu, no último salvamento.

**Seções** (22/12/2026, ligadas de fábrica por decisão do dono; `LARP_F10_SECOES=0` volta às listas de antes): as abas de opções ganham títulos, ordem por assunto, linha apagada com o motivo, "ao reabrir" na própria linha e volta ao padrão por seção (X duas vezes) e por aba (última linha). As quatro opções que o jogo não lê (`desired_fps`, `graphics_quality_preset`, `sharpen_intensity`, `texture_quality`) e o passo "Emulado" do Ray Tracing só aparecem se o settings.ini já tiver valor deles, com a chave ligada ou desligada; a linha do arquivo nunca é apagada. Nenhuma chave, valor ou padrão muda. A lista está em `crates/larp-hle/src/settings/menu/secoes.rs` (`SECTIONS`); opção nova sem lugar lá cai em "Outras".

**Coluna da direita com a imagem de comparação** (23/12/2026, pedido do dono; `LARP_F10_FOTOS=0` tira): ao lado da lista, a imagem da opção escolhida na versão em que ela está agora (as mesmas do lançador, em `menu-arte\ajudas`), as outras versões embaixo, e o nome e a explicação da opção. Muda junto com o valor, com uma passagem suave, e segue também a lista de valores aberta. Se o valor do jogo não é conhecido, a imagem é um exemplo e a linha embaixo dela diz isso. Quem mostra o quê: `crates/larp-hle/src/settings/menu/fotos.rs`. Sem lugar na tela (letras grandes em tela pequena), o menu fica como antes. Na primeira vez o F10 abre na aba Início; depois, onde foi fechado.

**Meu controle** e **mods instalados no lançador** (fim da aba Mods do jogo) vêm ligados desde 23/12/2026 (`LARP_F10_DESENHO=0` e `LARP_F10_INSTALADOS=0` tiram). Sem os desenhos no pacote, a aba Meu controle avisa no rodapé e as linhas funcionam do mesmo jeito.

**Início** (23/12/2026): a predefinição; "Meu controle, teclado e mouse", que abre a aba desenhada; "Mods do jogo"; a "Janelinha de mods", com a tecla dela escolhida ali mesmo com ← e → (de fábrica continua sem tecla; Enter leva ao botão do controle); marcar o momento, buscar e sair; embaixo, o que você mudou. Na aba Meu controle a pré-definição fica logo acima do botão, à vista. O FPS real do mostrador (F9) voltou a ser verde, o do kit, só nesse número.

**Sair do jogo** (22/12/2026, pedido do dono em 17/12; aba Início, não é uma opção de `SETTINGS` e por isso não está na tabela): o primeiro A (Enter, ✕ ou clique na linha já escolhida) só pergunta e avisa que o que não foi salvo se perde; o segundo, em até 3 s, fecha o jogo pelo mesmo caminho seguro do fechar da janela (`lifecycle::end_title`, código 0). Qualquer outra tecla, trocar de aba ou passar o tempo cancela.

**Experimentos** (16/12/2026, build de teste do dono; seção `[experimentos]` do settings.ini, linhas `exp_*` na aba Experimentos desde 20/12; antes, Desempenho; o `exp_sharpener_cas` fica em DLSS, FSR e XeSS, junto da nitidez, cada uma desligada por padrão): chaves em medição, sem veredito. Uma linha ligada pega como **reinício**: no início da próxima abertura, antes do jogo e de qualquer tradução de shader, `larp run` (`larp_hle::settings::apply_experiments`) põe a variável `LARP_*` dela com o valor dela, a menos que a variável já esteja no ambiente (a do ambiente vence). `exp_list_word_root` não é aplicada junto com `LARP_INLINE_SHIFTS` (as duas ainda não se juntam). Linhas que invertem um padrão (17/12, pilha, ordem do dono: ligados por padrão sem chave no ambiente): `exp_fp16_off` (FP16 por programa), `exp_blas_tlas_barrier_off` (barreira BLAS→TLAS), `exp_list_word_root_off` (T2), `exp_tlas_fast_trace_off` e `exp_blas_static_fast_trace_off` (fast trace do RT). `LARP_MESH_COUNTS=exact` segue fora na NVIDIA (padrão por fornecedor: só na AMD).

- `exp_list_word_root_off` → `LARP_LIST_WORD_ROOT=0`: a T2 vem LIGADA na pilha; a linha a desliga. Com INLINE_SHIFTS ligado ela já se desliga sozinha.
- `exp_inline_shifts` → `LARP_INLINE_SHIFTS=1`: Em medição. LARP_INLINE_SHIFTS (lote dos forks): o deslocamento da tabela vai na própria palavra, uma leitura a menos por recurso.
- `exp_legacy_denom_floor` → `LARP_LEGACY_DENOM_FLOOR=1`: Em medição. LARP_LEGACY_DENOM_FLOOR (lote dos forks): divisão legada com piso no denominador, menos instruções.
- `exp_discard_zero` → `LARP_DISCARD_ZERO=1`: Correção de imagem, sem prova ainda. LARP_DISCARD_ZERO (lote dos forks): a textura que o jogo descarta inteira e depois só escreve em parte é zerada, como no console (quadradinhos brancos no vidro dos carros). Custa uma cópia por descarte.
- `exp_fast_commit` → `LARP_FAST_COMMIT=1`: Em medição. LARP_FAST_COMMIT (lote dos forks): o carregamento do mundo para de consultar pipelines quando a resposta já não muda (menos CPU).
- `exp_rq_branch` → `LARP_RQ_BRANCH=1`: DESLIGADO na build final (na pilha custou +2,2 ms, decomposição de 17/12; sozinho −1,23 ms). A linha o liga, só para comparar.
- `exp_mesh_counts` → `LARP_MESH_COUNTS=exact`: Em medição. LARP_MESH_COUNTS=exact: o mesh shader declara as contagens exatas de vértices e primitivas.
- `exp_tlas_fast_trace_off` → `LARP_TLAS_FAST_TRACE=0`: a TLAS para traçado rápido vem LIGADA na pilha; a linha a desliga.
- `exp_clzero_shared_off` → `LARP_CLZERO_SHARED_REGIONS=0`: as regiões compartilhadas do clzero vêm LIGADAS na build final (fc4 −1,08 ms); a linha as desliga.
- `exp_blas_static_fast_trace_off` → `LARP_BLAS_STATIC_FAST_TRACE=0`: a BLAS estática para traçado rápido vem LIGADA na pilha; a linha a desliga.
- `exp_blas_tlas_barrier_off` → `LARP_RT_BLAS_TLAS_BARRIER=0`: Correção de exatidão LIGADA nesta build. Ligar esta linha a DESLIGA (LARP_RT_BLAS_TLAS_BARRIER=0), só para comparar.
- `exp_fp16_safe` → `LARP_NATIVE_FP16_SAFE=1`: Em medição. LARP_NATIVE_FP16_SAFE: o FP16 nativo só onde o resultado é o exato (FMA, rcp, sqrt e NaN pelo caminho exato).
- `exp_fp16_off` → `LARP_NATIVE_FP16_PROGRAMS=0`: O FP16 por programa (−1,27 ms, quadro igual) vem LIGADO nesta build. Ligar esta linha o DESLIGA (LARP_NATIVE_FP16_PROGRAMS=0), para comparar.
- `exp_wait_merge` → `LARP_WAIT_MERGE=1`: Em medição. LARP_WAIT_MERGE: esperas globais do jogo seguradas até o próximo trabalho (menos barreiras).
- `exp_ps_helper_exit` → `LARP_PS_HELPER_EXIT=familia`: Em medição. LARP_PS_HELPER_EXIT=familia: nos 6 shaders da luz por tiles, as lanes auxiliares saem na entrada (laço de luzes uniforme).
- `exp_fold_cache` → `LARP_FOLD_CACHE_PROGRAMS=vegetacao`: Em medição. LARP_FOLD_CACHE_PROGRAMS=vegetacao: os mesh da vegetação calculam uma vez o que cada passada repete (−8 a −17 % de executado nesses shaders).
- `exp_legacy_kpos` → `LARP_LEGACY_KPOS=familia`: Em medição. LARP_LEGACY_KPOS=familia: produto legado por constante positiva sem a guarda (bit a bit igual; ganho pequeno).
- `exp_dlss_recovery` → `LARP_DLSS_RECOVERY=1`: Correção de fidelidade, sem prova ainda. LARP_DLSS_RECOVERY (Kelvaroq M3): quadro que o DLSS não avalia vira a cor nativa ampliada por bilinear, em vez de imagem velha.
- `exp_dlss_mask_check` → `LARP_DLSS_MASK_CHECK=1`: Correção de fidelidade, sem prova ainda. LARP_DLSS_MASK_CHECK (Kelvaroq M4): a máscara reativa só vai ao Ray Reconstruction quando o NGX consegue lê-la.
- `exp_hdr_linear_ui` → `LARP_HDR_LINEAR_UI=1`: Correção de fidelidade, sem prova ainda. LARP_HDR_LINEAR_UI (Kelvaroq M1): no HDR10 com plano de interface, a interface é composta sobre a cena em luz linear.
- `exp_hdr_metadata` → `LARP_HDR_METADATA=1`: Correção de fidelidade, sem prova ainda. LARP_HDR_METADATA (Kelvaroq M2): SetHDRMetaData(HDR10) e a saída do monitor depois de SetColorSpace1.
- `exp_d16_bias` → `LARP_D16_BIAS=1`: Correção de fidelidade, sem prova ainda. LARP_D16_BIAS (Beer, larp-more-better 0.8.1): o desvio de profundidade das sombras de 16 bits do jogo multiplicado por 256, para valer o mesmo na nossa profundidade de 24 bits.
- `exp_frame_pacing` → `LARP_FRAME_PACING=1`: Option, not measured. LARP_FRAME_PACING=1 (VODKA 0.9.0, @MiB119): the title's blocking wait for the flip held to an even interval; stands aside with frame generation.
- `exp_secondary_mip_bias` → `LARP_SECONDARY_MIP_BIAS=1`: Option, not measured. LARP_SECONDARY_MIP_BIAS=1 (VODKA 0.9.0, ilovetoscam): the texture level bias the title gives its upscaler.
- `exp_aniso_16` → `LARP_ANISO_16=1`: Option, not measured. LARP_ANISO_16=1 (VODKA 0.9.0, larp-more-better).
- `exp_full_reflections` → `LARP_FULL_REFLECTIONS=1`: Option, not measured. LARP_FULL_REFLECTIONS=1 (VODKA 0.9.0, larp-more-better): four times the rays.
- `exp_pc_rules_off` → `LARP_PC_RULES=0`: desliga de uma vez o que o motor escolhe sozinho pelo processador, pela marca e pela memória da placa (22/12). As proteções contra queda da placa ficam.
- `exp_sharpener_cas` → `LARP_SHARPENER=cas`: Sem prova ainda (A/B visual pendente). LARP_SHARPENER=cas: AMD FidelityFX CAS (MIT) no lugar do NIS quando a nitidez for maior que 0. Sem esta linha, o NIS como na 0.6.17.

**Chaves de ao vivo** (13/12/2026, cada uma desligada por padrão; com a chave desligada a opção fica **reinício**, como na tabela): `LARP_FG_BACKEND_LIVE=1` faz `frame_generation_backend` pegar **ao vivo**: o Streamline é carregado no início e recebe o dispositivo seja qual for o caminho escolhido (placa NVIDIA e os arquivos do Streamline presentes), e uma troca refaz a cadeia de troca entre dois quadros (sem apresentação nossa em andamento, DLSS-G desligado e apresentado uma vez, a nossa geração de quadros solta), pelo proxy de fábrica do Streamline ou sem ele; sem o Streamline carregado (outra placa, arquivos ausentes, falha ao entregar o dispositivo ou ao fazer a cadeia pelo proxy) a opção volta a **reinício**. `LARP_REFLECTION_LIVE=1` faz `reflection_quality` pegar como **recarrega (refaz a imagem)**, pelo "frame reset" do próprio jogo, como as outras qualidades que o jogo separa (a larpcity faz assim); desligada, só na próxima abertura (vodka #931: um travamento relatado ao ir de baixo para ultra durante o jogo). As duas aparecem em `LARP_*_LIVE` na lista `LIVE_SWITCHES` (`crates/larp-hle/src/settings.rs`), e o teste da tabela confere que cada uma está neste parágrafo.

**Resolução continua reinício** (13/12/2026): o jogo faz a janela, os buffers de trás e o plano da interface uma vez, em `rdev_init`, num bloco de buffers de trás do tamanho da saída da abertura (64 MiB no Series X), e nenhum código dele os refaz; o "frame reset" refaz os alvos pela resolução como ela está, então trocar a resolução durante o jogo deixaria os alvos de um tamanho e os buffers de trás de outro (e a interface, o aspecto da câmera e a lista de modos são do tamanho da abertura). A nossa cadeia de troca já segue sozinha o tamanho que o jogo apresenta (`ResizeBuffers` no `present`), então o lado do motor não é o bloqueio. Para mudar o custo de imagem na hora já existem a ampliação e o modo de ampliação (**recarrega**).

Exceções em tempo de execução (o motor rebaixa para **reinício**): sem o gancho do gerenciador de configurações do jogo (outra versão do jogo), as opções do bloco do jogo; sem DLSS nem FSR, ampliação e modo de ampliação. Uma opção fixada por variável de ambiente (atalho) não muda no menu.

**Predefinição gráfica** (primeira linha da aba Imagem, 13/12/2026, não é uma opção de `SETTINGS` e por isso não está na tabela): as mesmas predefinições do lançador e do menu do jogo, com os mesmos nomes (Xbox 360, Xbox One, Xbox Series S, Xbox Series X Médio, Xbox Series X Alto, PS5 Pro, PC; Personalizado quando alguma opção não bate), aplicadas por `apply_profile` no mesmo settings.ini. Pega como **recarrega**: aplica sozinha 0,4 s depois de soltar a seta (uma aplicação ao passar por várias). Cada opção que ela muda pega como a própria opção pega: a resolução de 720p do Xbox 360 é **reinício**, e o aviso "Reiniciar agora" passa a contá-la.

As abas Mods (ações, não opções) e Controle (o atalho do controle e os "Atalhos rápidos" da janelinha de mods: `mods_window_key`, `mods_window_pad` e `mods_window_hold` na seção do menu, os mesmos de Mods extremos > Janelinha, todos gravados na hora) não estão na tabela, nem as abas **Online** e **Rede** (só numa sessão de Multiplayer ou Co-op aberta pelo lançador, `FAVELA_ONLINE`): elas mostram as funções da sessão e os números da conexão, e as suas duas chaves são do próprio menu, na hora: "Mostrar o ping junto do contador de fps" (gravada como `online_ping` na seção do menu) e "Seu endereço público" (só mostra ou esconde, não grava nada). A tabela é conferida por um teste (`every_line_of_the_f10_menu_is_in_the_inventory_as_it_takes_hold`, `crates/larp-hle/src/settings/menu.rs`): uma linha por opção de `SETTINGS`, na ordem de lá.

| chave | aba do F10 | rótulo (código) | como pega |
|---|---|---|---|
| `language` | Tela e FPS | Language | ao vivo |
| `console` | Desempenho | Console | reinício |
| `host_rt` | Ray tracing | Ray Tracing | reinício |
| `fps_counter` | Tela e FPS | FPS counter | ao vivo |
| `overlay_position` | Tela e FPS | Counter position | ao vivo |
| `overlay_opacity` | Tela e FPS | Panel opacity | ao vivo |
| `overlay_size` | Tela e FPS | Panel size | ao vivo |
| `overlay_graph` | Tela e FPS | F9 graph | ao vivo |
| `prep_cpu_limit` | Desempenho | CPU use while preparing | ao vivo |
| `first_person` | Mecânicas | First-person view | ao vivo |
| `fov_third_on_foot` | Mecânicas | FOV: third person, on foot | ao vivo |
| `fov_third_vehicle` | Mecânicas | FOV: third person, vehicle | ao vivo |
| `fov_first_on_foot` | Mecânicas | FOV: first person, on foot | ao vivo |
| `fov_first_vehicle` | Mecânicas | FOV: first person, vehicle | ao vivo |
| `vehicle_auto_center` | Mecânicas | Vehicle camera auto-center | ao vivo |
| `no_letterbox` | Mecânicas | No cinema bars | reinício |
| `crowd_density` | Geometria | Crowd density | ao vivo |
| `traffic_density` | Geometria | Traffic density | ao vivo |
| `draw_scale` | Geometria | Draw distance scale | ao vivo |
| `screen_shape` | Tela e FPS | Screen shape | reinício |
| `resolution` | Tela e FPS | Resolution | reinício |
| `hud_placement` | Tela e FPS | HUD position | reinício |
| `frame_rate` | Desempenho | Frame-rate cap | ao vivo |
| `upscaler` | DLSS, FSR e XeSS | Upscaler | recarrega (refaz a imagem) |
| `upscaler_mode` | DLSS, FSR e XeSS | Upscaler mode | recarrega (refaz a imagem) |
| `upscaler_sharpening` | DLSS, FSR e XeSS | Upscaler sharpening | ao vivo |
| `ray_reconstruction` | DLSS, FSR e XeSS | Ray Reconstruction (experimental) | ao vivo |
| `exposure` | Imagem | Exposure (EV) | ao vivo |
| `ambient_light` | Luz e sombras | FAVELA ambient light | ao vivo |
| `display_mode` | Tela e FPS | Display mode | ao vivo |
| `hdr` | Tela e FPS | HDR | reinício |
| `hdr_max_nits` | Tela e FPS | HDR peak brightness (nits) | reinício |
| `hdr_paper_white` | Tela e FPS | HDR interface brightness (nits) | reinício |
| `frame_generation` | DLSS, FSR e XeSS | Frame generation | ao vivo |
| `frame_generation_target` | DLSS, FSR e XeSS | Dynamic target | ao vivo |
| `frame_generator` | DLSS, FSR e XeSS | Frame generator | ao vivo |
| `frame_generation_backend` | DLSS, FSR e XeSS | Frame generation backend | reinício |
| `dlss5` | DLSS, FSR e XeSS | DLSS 5 | reinício |
| `reflex` | DLSS, FSR e XeSS | NVIDIA Reflex | ao vivo |
| `reflex_sleep_limit` | DLSS, FSR e XeSS | Reflex wait limit | ao vivo |
| `frame_warp` | DLSS, FSR e XeSS | Reflex 2 (Frame Warp, experimental) | ao vivo |
| `xell` | DLSS, FSR e XeSS | Intel XeLL (low latency) | ao vivo |
| `anti_lag` | DLSS, FSR e XeSS | AMD Anti-Lag 2 | ao vivo |
| `anti_lag_max_fps` | DLSS, FSR e XeSS | Anti-Lag 2 frame limit | ao vivo |
| `texture_detail` | Texturas | Texture detail | ao vivo |
| `vram_trim` | Texturas | Trim the card's memory | ao vivo |
| `rain_fix` | Água e efeitos | Rain in the season's wet weathers | reinício |
| `scaling_mode` | Imagem | Render scale (title's) | recarrega (refaz a imagem) |
| `taa` | Imagem | Temporal anti-aliasing | recarrega (refaz a imagem) |
| `motion_blur` | Imagem | Motion blur | recarrega (refaz a imagem) |
| `motion_blur_limit` | Imagem | Motion blur limit | ao vivo |
| `motion_blur_scale` | Imagem | Motion blur scale | ao vivo |
| `vignette` | Imagem | Vignette | reinício |
| `aim_vignette` | Imagem | Aiming and speed vignette | reinício |
| `dark_edges` | Imagem | Dark screen edges | reinício |
| `heat_haze` | Imagem | Heat haze | reinício |
| `depth_of_field` | Imagem | Depth of field | reinício |
| `gamma` | Imagem | Gamma | ao vivo |
| `sync_interval` | Desempenho | Sync interval | recarrega (refaz a imagem) |
| `desired_fps` | Desempenho | Desired frame rate | ao vivo |
| `directional_shadow_quality` | Luz e sombras | Sun shadow quality | recarrega (refaz a imagem) |
| `global_illumination_quality` | Luz e sombras | Global illumination quality | recarrega (refaz a imagem) |
| `graphics_quality_preset` | Desempenho | Graphics quality preset | ao vivo |
| `lighting_quality` | Luz e sombras | Lighting quality | ao vivo |
| `local_shadow_quality` | Luz e sombras | Local shadow quality | recarrega (refaz a imagem) |
| `mirror_quality` | Luz e sombras | Mirror quality | recarrega (refaz a imagem) |
| `particle_quality` | Água e efeitos | Particle quality | ao vivo |
| `reflection_quality` | Luz e sombras | Reflection quality | reinício |
| `subsurface_scatter_quality` | Luz e sombras | Subsurface scattering | recarrega (refaz a imagem) |
| `tessellation` | Geometria | Tessellation | ao vivo |
| `texture_quality` | Texturas | Texture quality | ao vivo |
| `volumetrics_quality` | Água e efeitos | Volumetrics quality | ao vivo |
| `water_quality` | Água e efeitos | Water quality | ao vivo |
| `async_compute_enabled` | Desempenho | Asynchronous compute | ao vivo |
| `alpha_transmission` | Luz e sombras | Light through thin surfaces | ao vivo |
| `bvh_quality` | Ray tracing | Ray-tracing structure quality | ao vivo |
| `damage_models_enabled` | Geometria | Damage models | ao vivo |
| `decal_quality` | Geometria | Decal quality | ao vivo |
| `decoration_resolution_shift` | Texturas | Decoration texture shift | recarrega (refaz a imagem) |
| `deepsurface_quality` | Água e efeitos | Deep surface quality | recarrega (refaz a imagem) |
| `directional_screen_space_shadow_quality` | Luz e sombras | Sun screen-space shadows | ao vivo |
| `fur_display_quality` | Geometria | Fur display quality | ao vivo |
| `grass_lod` | Geometria | Grass detail distance | ao vivo |
| `hair_gpu_memory_budget` | Geometria | Hair memory budget | ao vivo |
| `hair_simulation_quality` | Geometria | Hair simulation quality | ao vivo |
| `lod_scale` | Geometria | Object detail distance | ao vivo |
| `tex_lod_scale_global` | Texturas | Texture distance, all | ao vivo |
| `tex_lod_scale_mat_high` | Texturas | Texture distance, high mat. | ao vivo |
| `tex_lod_scale_mat_med` | Texturas | Texture distance, medium mat. | ao vivo |
| `tex_lod_scale_mat_low` | Texturas | Texture distance, low mat. | ao vivo |
| `tex_lod_scale_buildings` | Texturas | Texture distance, buildings | ao vivo |
| `tex_lod_scale_objects` | Texturas | Texture distance, objects | ao vivo |
| `tex_lod_scale_hd` | Texturas | Texture distance, HD models | ao vivo |
| `tex_lod_scale_orphan_hd` | Texturas | Texture distance, lone HD | ao vivo |
| `tex_lod_scale_lod` | Texturas | Texture distance, distant | ao vivo |
| `tex_lod_scale_slod1` | Texturas | Texture distance, far 1 | ao vivo |
| `tex_lod_scale_slod2` | Texturas | Texture distance, far 2 | ao vivo |
| `tex_lod_scale_slod3` | Texturas | Texture distance, far 3 | ao vivo |
| `tex_lod_scale_slod4` | Texturas | Texture distance, far 4 | ao vivo |
| `small_cull_threshold` | Geometria | Small object cull size | ao vivo |
| `max_tex_upgrades_per_frame` | Texturas | Texture upgrades a frame | ao vivo |
| `texture_streaming_quality` | Texturas | Texture streaming quality | ao vivo |
| `lens_flares_screen_res_div_exponent` | Imagem | Lens flare resolution shift | ao vivo |
| `ped_max_texture_quality` | Texturas | People texture limit | ao vivo |
| `ped_prop_max_texture_quality` | Texturas | People props texture limit | ao vivo |
| `pom_quality` | Geometria | Parallax occlusion quality | ao vivo |
| `rt_directional_shadows` | Ray tracing | Ray-traced sun shadows | ao vivo |
| `rt_local_shadows` | Ray tracing | Ray-traced local shadows | ao vivo |
| `rt_lod_light_shadows` | Ray tracing | Ray-traced distant lights | ao vivo |
| `rt_dynamic_shadows` | Ray tracing | Ray-traced moving shadows | ao vivo |
| `shadow_alpha_shadow_quality` | Luz e sombras | See-through shadow quality | ao vivo |
| `shadow_alpha_tinted_shadows` | Luz e sombras | Tinted see-through shadows | ao vivo |
| `shadow_grass_shadows` | Luz e sombras | Grass shadows | ao vivo |
| `shadow_long_shadows` | Luz e sombras | Long shadows | ao vivo |
| `shadow_particle_shadows` | Luz e sombras | Particle shadows | ao vivo |
| `shadow_soft_shadows` | Luz e sombras | Soft shadows | recarrega (refaz a imagem) |
| `sharpen_intensity` | Imagem | Sharpening strength (adv.) | ao vivo |
| `ssro_sample_count` | Luz e sombras | Screen-space samples | ao vivo |
| `transfer_queues_enabled` | Desempenho | Transfer queues | ao vivo |
| `tree_quality` | Geometria | Tree quality | ao vivo |
| `tree_tessellation_enabled` | Geometria | Tree tessellation | ao vivo |
| `imposter_quality` | Geometria | Imposter quality | ao vivo |
| `vehicle_lod_bias` | Geometria | Vehicle detail bias | ao vivo |
| `vehicle_max_texture_quality` | Texturas | Vehicle texture limit | ao vivo |
| `vehicle_hd_count` | Geometria | High-detail vehicles | ao vivo |
| `volumetrics_lighting_quality` | Água e efeitos | Volumetric lighting quality | recarrega (refaz a imagem) |
| `volumetrics_raymarch_resolution_unclamped` | Água e efeitos | Volumetric full resolution | recarrega (refaz a imagem) |
| `water_lighting_quality` | Água e efeitos | Water lighting quality | recarrega (refaz a imagem) |
| `water_reflection_res_x` | Água e efeitos | Water reflection width | ao vivo |
| `water_reflection_res_y` | Água e efeitos | Water reflection height | ao vivo |
| `water_reflection_ssr` | Água e efeitos | Water screen-space reflection | ao vivo |
| `water_simulation_quality` | Água e efeitos | Water simulation quality | recarrega (refaz a imagem) |
| `water_surface_wave_sim_quality` | Água e efeitos | Water wave simulation | ao vivo |
| `water_tessellation_quality` | Água e efeitos | Water tessellation | ao vivo |
| `weapon_max_texture_quality` | Texturas | Weapon texture limit | ao vivo |
| `world_height_shadow_quality` | Luz e sombras | Height-map shadow quality | ao vivo |
| `map_msaa` | Imagem | Map multisampling | ao vivo |
| `vrs_enabled` | Desempenho | Variable-rate shading | ao vivo |
| `timecycle_quality` | Imagem | Time-of-day quality | ao vivo |
| `manual_mip_bias` | Texturas | Texture level bias | ao vivo |
| `exp_list_word_root_off` | Experimentos | Experimento: desligar a T2 list word na raiz | reinício |
| `exp_inline_shifts` | Experimentos | Experimento: shifts embutidos | reinício |
| `exp_legacy_denom_floor` | Experimentos | Experimento: piso do denominador legado | reinício |
| `exp_discard_zero` | Experimentos | Experimento: zerar o que o jogo descarta | reinício |
| `exp_fast_commit` | Experimentos | Experimento: commit rápido de pipelines | reinício |
| `exp_rq_branch` | Experimentos | Experimento: RayQuery com desvio | reinício |
| `exp_mesh_counts` | Experimentos | Experimento: contagens exatas dos mesh | reinício |
| `exp_tlas_fast_trace_off` | Experimentos | Experimento: desligar a TLAS para traçado rápido | reinício |
| `exp_clzero_shared_off` | Experimentos | Experimento: desligar as regiões compartilhadas do clzero | reinício |
| `exp_blas_static_fast_trace_off` | Experimentos | Experimento: desligar a BLAS estática para traçado rápido | reinício |
| `exp_blas_tlas_barrier_off` | Experimentos | Experimento: tirar a barreira BLAS→TLAS | reinício |
| `exp_fp16_safe` | Experimentos | Experimento: FP16 modo seguro | reinício |
| `exp_fp16_off` | Experimentos | Experimento: desligar o FP16 por programa | reinício |
| `exp_wait_merge` | Experimentos | Experimento: juntar esperas | reinício |
| `exp_ps_helper_exit` | Experimentos | Experimento: tela cheia sem lanes auxiliares | reinício |
| `exp_fold_cache` | Experimentos | Experimento: cache da vegetação dobrada | reinício |
| `exp_legacy_kpos` | Experimentos | Experimento: produto legado por constante | reinício |
| `exp_dlss_recovery` | Experimentos | Experimento: M3 saída bilinear se o DLSS falhar | reinício |
| `exp_dlss_mask_check` | Experimentos | Experimento: M4 máscara reativa do DLSS | reinício |
| `exp_hdr_linear_ui` | Experimentos | Experimento: M1 interface em luz linear no HDR | reinício |
| `exp_hdr_metadata` | Experimentos | Experimento: M2 metadados HDR do monitor | reinício |
| `exp_d16_bias` | Experimentos | Experimento: sombra dos faróis na escala certa | reinício |
| `exp_frame_pacing` | Desempenho | Even frame intervals | reinício |
| `exp_secondary_mip_bias` | Texturas | Sharper textures with an upscaler | reinício |
| `exp_aniso_16` | Texturas | Anisotropic filtering at 16x | reinício |
| `exp_full_reflections` | Luz e sombras | Ray-traced reflections at full resolution | reinício |
| `exp_pc_rules_off` | Experimentos | This PC's automatic rules off | reinício |
| `exp_sharpener_cas` | DLSS, FSR e XeSS | Experimento: afiador CAS no lugar do NIS | reinício |

## Arte do F10 e da janelinha (pasta `menu-arte`, 17/12/2026)

O F10 e a janelinha de mods leem a arte da pasta `menu-arte` ao lado do `favela-motor.exe` (ou da pasta em `LARP_MENU_ART`). Cada arquivo ausente cai no desenho anterior, sem erro. A segunda entrega do Codex acrescentou:

- **Aba Água:** `ic-agua-64.png`. Sem ele, a aba usa `ic-mods-64.png`, como antes.
- **Grupos de Mods extremos:** `grupo-personagem`, `grupo-tamanho`, `grupo-carros`, `grupo-diversao` e `grupo-janela` (`-32` e `-64`). Desde o contrato C13 eles saíram das abas e viraram figuras de linha (`Pic`): o cabeçalho de cada grupo (no F10 e na janelinha) leva a sua, sem substituto.
- **Rodapé do teclado (subpasta `teclas`):** `tecla-del.png`, `tecla-pgup.png` e `tecla-pgdn.png` (128 × 64, desenho e moldura juntos) e `tecla-tampa.png` (64 × 64, só a moldura, para uma letra no centro). Uma dica com Del, PgUp ou PgDn mostra a tecla desenhada. As dicas vão sempre em pedaços e quebram em mais de uma linha quando não cabem; o texto simples antigo só aparece se os pedaços vierem vazios.
- **Ctrl, Alt e Esc:** `teclas/tecla-ctrl-evenodd.png`, `teclas/tecla-alt-evenodd.png` e `teclas/tecla-esc-evenodd.png`. São os desenhos com um caminho só em preenchimento par-ímpar, que preserva os vazios das letras. Os nomes sem o sufixo não são lidos. A palavra "Esc" sozinha numa dica vira tecla, mas "Escada" não. Nenhuma dica usa Ctrl ou Alt hoje.
- **Janelinha:** não usa a textura do painel grande. Ela tem retângulo próprio: vidro `#17181B` a 76%, contorno interno `#66505D` de 1,5 pt, raio de 16 pt e recuo de 16 pt. A escala escolhida é aplicada uma vez só. Com 85% o raio fica em 13,6 pt e com 150% em 24 pt.
- **Painel do F10:** o recorte do `painel-9slice.png` mede 96 px por lado na origem de 1920 × 1080. O canto de destino mede 32 pt e a expansão 12 pt a 100%. Com 85% ficam 27,2 e 10,2 pt, e com 150% ficam 48 e 18 pt. O arredondamento só acontece ao rasterizar.

## Figuras nas linhas, rodapé e aba Controle (contrato C13, item B, 17/12/2026)

O lado do jogo (`larp-hle`) diz ao desenho que figura vai em cada linha; o desenho (item A) carrega e pinta. Sem a figura no `menu-arte`, a linha fica como antes, só com texto.

- **Cabeçalhos de grupo de mods** (F10 e janelinha): a figura do grupo antes do nome (`grupo-jogador`, `grupo-policia`, `grupo-veiculo`, `grupo-gerar`, `grupo-armas`, `grupo-mundo`, `grupo-tempo`, `grupo-lugares`, `grupo-favoritos` e as cinco dos extremos).
- **Selos de cada mod**, entre o nome e o valor, que continua escrito: o estado (`selo-ainda-nao` fora desta versão, `selo-ligado` ligado, `selo-esperando` esperando o jogo, `selo-indisponivel` sem uso aqui; um mod que pode ser usado e está desligado não tem selo) e depois o risco (`risco-cuidado` em missão, `risco-extremo` com o texto "Não salve com este mod ligado"; um mod seguro não desenha nada). Hoje todo mod é seguro (`risk_of`, contrato C7), então nenhum selo de risco aparece ainda.
- **Setas:** o `‹ ›` saiu do texto do valor; o desenho põe as setas, só na linha escolhida e só quando o valor se escolhe com elas (opções, preset, mods de escolher valor, ajustes da janelinha, combinação e tempo do Controle, Movimento reduzido). Ações, liga/desliga, mods de uso único, abas Online e Rede, controles e alto-falante não têm setas. Pelo contrato C4, o mouse informa só o aperto, não o soltar: o clique age na leitura seguinte, se o ponteiro ainda estiver sobre o que apertou. Numa linha ainda não escolhida, o clique só a escolhe; passar o ponteiro não move a escolha. Nesta build ainda não há ponteiro (C4 da P1 responde sempre vazio).
- **Rodapé:** as dicas também vão em pedaços, com os botões do último aparelho usado: Xbox (e Switch Pro ou genérico), PlayStation ou teclado (as teclas Del, PgUp, PgDn e Esc pelos desenhos do kit). O texto antigo de `menu.hints.*` fica de reserva. A janelinha faz o mesmo no seu rodapé.
- **Aba Controle**, depois dos Atalhos rápidos:
  - **Interface > Movimento reduzido** (`menu_reduce_motion = on|off` na seção do menu, gravado na hora): o destaque troca sem a animação de 90 ms, no F10 e na janelinha, e os avisos (conquista, momento marcado, bateria) aparecem e somem sem deslizar. Desligado por padrão. Não é uma opção de `SETTINGS`, por isso não está na tabela.
  - **Controles conectados** (só com um controle aberto pelo SDL): cada controle com a figura do tipo (`ctl-xbox`, `ctl-dualsense`, `ctl-dualsense-edge`, `ctl-dualshock4`, `ctl-switch-pro`, `ctl-generico`), a ligação (`ctl-usb` ou `ctl-bluetooth`) e a bateria (`bat-0` até 10 %, `bat-25` até 37 %, `bat-50` até 62 %, `bat-75` até 87 %, `bat-100`, `bat-carregando`, `bat-com-fio`, `bat-desconhecida`), com o valor em texto ("72 %", "carregando", "com fio", "bateria desconhecida"). Com um DualSense, a linha do **alto-falante do controle** (`som-controle-tocando` quando tocou nos últimos 300 ms, `som-controle-mudo` desligado ou no volume 0).
  - O SDL é consultado a cada 2 s. Quando a bateria cai até 25 % ou até 5 %, o aviso de bateria é pedido uma vez por limite (de novo só depois de subir 10 pontos acima dele ou de pôr para carregar). O aviso ainda não aparece: `battery_notice` não desenha nada até a tela ganhar um segundo espaço (A7).
