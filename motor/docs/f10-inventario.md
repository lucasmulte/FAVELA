# Inventário das linhas do F10 (13/12/2026)

Como cada opção do menu F10 (e da aba Gráficos do menu do próprio jogo) pega, ao mudar com ← →:

- **ao vivo**: muda na hora, na própria tecla.
- **recarrega (refaz a imagem)**: muda sem reiniciar o jogo, pelo "frame reset" do próprio jogo (refaz alvos e passes; a imagem pode segurar por um instante). No F10 aplica sozinha 0,4 s depois de soltar a seta (uma recarga só ao passar por vários valores); Enter aplica já, Esc antes disso desfaz.
- **reinício**: vai para o settings.ini na hora; a linha diz "Precisa reiniciar" e o que esta abertura tem, e o aviso do F10 conta quantas esperam. F12 ou △ (duas vezes) reinicia o jogo com todas elas: o jogo fecha do jeito seguro (espera o salvamento) e reabre sozinho pelo que o abriu, no último salvamento.

**Experimentos** (16/12/2026, build de teste do dono; seção `[experimentos]` do settings.ini, linhas `exp_*` na aba Desempenho, cada uma desligada por padrão): chaves em medição, sem veredito. Uma linha ligada pega como **reinício**: no início da próxima abertura, antes do jogo e de qualquer tradução de shader, `larp run` (`larp_hle::settings::apply_experiments`) põe a variável `LARP_*` dela com o valor dela, a menos que a variável já esteja no ambiente (a do ambiente vence). `exp_list_word_root` não é aplicada junto com `LARP_INLINE_SHIFTS` (as duas ainda não se juntam). Linhas que invertem um padrão (17/12, pilha, ordem do dono: ligados por padrão sem chave no ambiente): `exp_fp16_off` (FP16 por programa), `exp_blas_tlas_barrier_off` (barreira BLAS→TLAS), `exp_list_word_root_off` (T2), `exp_tlas_fast_trace_off` e `exp_blas_static_fast_trace_off` (fast trace do RT). `LARP_MESH_COUNTS=exact` segue fora na NVIDIA (padrão por fornecedor: só na AMD).

- `exp_list_word_root_off` → `LARP_LIST_WORD_ROOT=0`: a T2 vem LIGADA na pilha; a linha a desliga. Com INLINE_SHIFTS ligado ela já se desliga sozinha.
- `exp_inline_shifts` → `LARP_INLINE_SHIFTS=1`: Em medição. LARP_INLINE_SHIFTS (lote dos forks): o deslocamento da tabela vai na própria palavra, uma leitura a menos por recurso.
- `exp_legacy_denom_floor` → `LARP_LEGACY_DENOM_FLOOR=1`: Em medição. LARP_LEGACY_DENOM_FLOOR (lote dos forks): divisão legada com piso no denominador, menos instruções.
- `exp_discard_zero` → `LARP_DISCARD_ZERO=1`: Em medição. LARP_DISCARD_ZERO (lote dos forks): barreiras de textura que só descartam conteúdo deixam de zerar.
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
| `resolution` | Tela e FPS | Resolution | reinício |
| `frame_rate` | Desempenho | Frame-rate cap | ao vivo |
| `upscaler` | NVIDIA e DLSS | Upscaler | recarrega (refaz a imagem) |
| `upscaler_mode` | NVIDIA e DLSS | Upscaler mode | recarrega (refaz a imagem) |
| `upscaler_sharpening` | NVIDIA e DLSS | Upscaler sharpening | ao vivo |
| `ray_reconstruction` | NVIDIA e DLSS | Ray Reconstruction (experimental) | ao vivo |
| `exposure` | Imagem | Exposure (EV) | ao vivo |
| `ambient_light` | Luz e sombras | FAVELA ambient light | ao vivo |
| `display_mode` | Tela e FPS | Display mode | ao vivo |
| `hdr` | Tela e FPS | HDR | reinício |
| `hdr_max_nits` | Tela e FPS | HDR peak brightness (nits) | reinício |
| `hdr_paper_white` | Tela e FPS | HDR interface brightness (nits) | reinício |
| `frame_generation` | NVIDIA e DLSS | Frame generation | ao vivo |
| `frame_generation_target` | NVIDIA e DLSS | Dynamic target | ao vivo |
| `frame_generator` | NVIDIA e DLSS | Frame generator | ao vivo |
| `frame_generation_backend` | NVIDIA e DLSS | Frame generation backend | reinício |
| `dlss5` | NVIDIA e DLSS | DLSS 5 | reinício |
| `reflex` | NVIDIA e DLSS | NVIDIA Reflex | ao vivo |
| `frame_warp` | NVIDIA e DLSS | Reflex 2 (Frame Warp, experimental) | ao vivo |
| `xell` | NVIDIA e DLSS | Intel XeLL (low latency) | ao vivo |
| `anti_lag` | NVIDIA e DLSS | AMD Anti-Lag 2 | ao vivo |
| `anti_lag_max_fps` | NVIDIA e DLSS | Anti-Lag 2 frame limit | ao vivo |
| `texture_detail` | Texturas | Texture detail | ao vivo |
| `scaling_mode` | Imagem | Render scale (title's) | recarrega (refaz a imagem) |
| `taa` | Imagem | Temporal anti-aliasing | recarrega (refaz a imagem) |
| `motion_blur` | Imagem | Motion blur | recarrega (refaz a imagem) |
| `motion_blur_limit` | Imagem | Motion blur limit | ao vivo |
| `motion_blur_scale` | Imagem | Motion blur scale | ao vivo |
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
| `exp_list_word_root_off` | Desempenho | Experimento: desligar a T2 list word na raiz | reinício |
| `exp_inline_shifts` | Desempenho | Experimento: shifts embutidos | reinício |
| `exp_legacy_denom_floor` | Desempenho | Experimento: piso do denominador legado | reinício |
| `exp_discard_zero` | Desempenho | Experimento: descarte sem zerar | reinício |
| `exp_fast_commit` | Desempenho | Experimento: commit rápido de pipelines | reinício |
| `exp_rq_branch` | Desempenho | Experimento: RayQuery com desvio | reinício |
| `exp_mesh_counts` | Desempenho | Experimento: contagens exatas dos mesh | reinício |
| `exp_tlas_fast_trace_off` | Desempenho | Experimento: desligar a TLAS para traçado rápido | reinício |
| `exp_clzero_shared_off` | Desempenho | Experimento: desligar as regiões compartilhadas do clzero | reinício |
| `exp_blas_static_fast_trace_off` | Desempenho | Experimento: desligar a BLAS estática para traçado rápido | reinício |
| `exp_blas_tlas_barrier_off` | Desempenho | Experimento: tirar a barreira BLAS→TLAS | reinício |
| `exp_fp16_safe` | Desempenho | Experimento: FP16 modo seguro | reinício |
| `exp_fp16_off` | Desempenho | Experimento: desligar o FP16 por programa | reinício |
| `exp_wait_merge` | Desempenho | Experimento: juntar esperas | reinício |
| `exp_ps_helper_exit` | Desempenho | Experimento: tela cheia sem lanes auxiliares | reinício |
| `exp_fold_cache` | Desempenho | Experimento: cache da vegetação dobrada | reinício |
| `exp_legacy_kpos` | Desempenho | Experimento: produto legado por constante | reinício |
| `exp_dlss_recovery` | Desempenho | Experimento: M3 saída bilinear se o DLSS falhar | reinício |
| `exp_dlss_mask_check` | Desempenho | Experimento: M4 máscara reativa do DLSS | reinício |
| `exp_hdr_linear_ui` | Desempenho | Experimento: M1 interface em luz linear no HDR | reinício |
| `exp_hdr_metadata` | Desempenho | Experimento: M2 metadados HDR do monitor | reinício |
| `exp_sharpener_cas` | Desempenho | Experimento: afiador CAS no lugar do NIS | reinício |
