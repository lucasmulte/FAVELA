# InventÃ¡rio das linhas do F10 (13/12/2026)

Como cada opÃ§Ã£o do menu F10 (e da aba GrÃ¡ficos do menu do prÃ³prio jogo) pega, ao mudar com â† â†’:

- **ao vivo**: muda na hora, na prÃ³pria tecla.
- **recarrega (refaz a imagem)**: muda sem reiniciar o jogo, pelo "frame reset" do prÃ³prio jogo (refaz alvos e passes; a imagem pode segurar por um instante). No F10 aplica sozinha 0,4 s depois de soltar a seta (uma recarga sÃ³ ao passar por vÃ¡rios valores); Enter aplica jÃ¡, Esc antes disso desfaz.
- **reinÃ­cio**: vai para o settings.ini na hora; a linha diz "Precisa reiniciar" e o que esta abertura tem, e o aviso do F10 conta quantas esperam. F12 ou â–³ (duas vezes) reinicia o jogo com todas elas: o jogo fecha do jeito seguro (espera o salvamento) e reabre sozinho pelo que o abriu, no Ãºltimo salvamento.

**Experimentos** (16/12/2026, build de teste do dono; seÃ§Ã£o `[experimentos]` do settings.ini, linhas `exp_*` na aba Desempenho, cada uma desligada por padrÃ£o): chaves em mediÃ§Ã£o, sem veredito. Uma linha ligada pega como **reinÃ­cio**: no inÃ­cio da prÃ³xima abertura, antes do jogo e de qualquer traduÃ§Ã£o de shader, `larp run` (`larp_hle::settings::apply_experiments`) pÃµe a variÃ¡vel `LARP_*` dela com o valor dela, a menos que a variÃ¡vel jÃ¡ esteja no ambiente (a do ambiente vence). `exp_list_word_root` nÃ£o Ã© aplicada junto com `LARP_INLINE_SHIFTS` (as duas ainda nÃ£o se juntam). Linhas que invertem um padrÃ£o (17/12, pilha, ordem do dono: ligados por padrÃ£o sem chave no ambiente): `exp_fp16_off` (FP16 por programa), `exp_blas_tlas_barrier_off` (barreira BLASâ†’TLAS), `exp_list_word_root_off` (T2), `exp_tlas_fast_trace_off` e `exp_blas_static_fast_trace_off` (fast trace do RT). `LARP_MESH_COUNTS=exact` segue fora na NVIDIA (padrÃ£o por fornecedor: sÃ³ na AMD).

- `exp_list_word_root_off` â†’ `LARP_LIST_WORD_ROOT=0`: a T2 vem LIGADA na pilha; a linha a desliga. Com INLINE_SHIFTS ligado ela jÃ¡ se desliga sozinha.
- `exp_inline_shifts` â†’ `LARP_INLINE_SHIFTS=1`: Em mediÃ§Ã£o. LARP_INLINE_SHIFTS (lote dos forks): o deslocamento da tabela vai na prÃ³pria palavra, uma leitura a menos por recurso.
- `exp_legacy_denom_floor` â†’ `LARP_LEGACY_DENOM_FLOOR=1`: Em mediÃ§Ã£o. LARP_LEGACY_DENOM_FLOOR (lote dos forks): divisÃ£o legada com piso no denominador, menos instruÃ§Ãµes.
- `exp_discard_zero` â†’ `LARP_DISCARD_ZERO=1`: Em mediÃ§Ã£o. LARP_DISCARD_ZERO (lote dos forks): barreiras de textura que sÃ³ descartam conteÃºdo deixam de zerar.
- `exp_fast_commit` â†’ `LARP_FAST_COMMIT=1`: Em mediÃ§Ã£o. LARP_FAST_COMMIT (lote dos forks): o carregamento do mundo para de consultar pipelines quando a resposta jÃ¡ nÃ£o muda (menos CPU).
- `exp_rq_branch` â†’ `LARP_RQ_BRANCH=1`: DESLIGADO na build final (na pilha custou +2,2 ms, decomposiÃ§Ã£o de 17/12; sozinho âˆ’1,23 ms). A linha o liga, sÃ³ para comparar.
- `exp_mesh_counts` â†’ `LARP_MESH_COUNTS=exact`: Em mediÃ§Ã£o. LARP_MESH_COUNTS=exact: o mesh shader declara as contagens exatas de vÃ©rtices e primitivas.
- `exp_tlas_fast_trace_off` â†’ `LARP_TLAS_FAST_TRACE=0`: a TLAS para traÃ§ado rÃ¡pido vem LIGADA na pilha; a linha a desliga.
- `exp_clzero_shared_off` â†’ `LARP_CLZERO_SHARED_REGIONS=0`: as regiÃµes compartilhadas do clzero vÃªm LIGADAS na build final (fc4 âˆ’1,08 ms); a linha as desliga.
- `exp_blas_static_fast_trace_off` â†’ `LARP_BLAS_STATIC_FAST_TRACE=0`: a BLAS estÃ¡tica para traÃ§ado rÃ¡pido vem LIGADA na pilha; a linha a desliga.
- `exp_blas_tlas_barrier_off` â†’ `LARP_RT_BLAS_TLAS_BARRIER=0`: CorreÃ§Ã£o de exatidÃ£o LIGADA nesta build. Ligar esta linha a DESLIGA (LARP_RT_BLAS_TLAS_BARRIER=0), sÃ³ para comparar.
- `exp_fp16_safe` â†’ `LARP_NATIVE_FP16_SAFE=1`: Em mediÃ§Ã£o. LARP_NATIVE_FP16_SAFE: o FP16 nativo sÃ³ onde o resultado Ã© o exato (FMA, rcp, sqrt e NaN pelo caminho exato).
- `exp_fp16_off` â†’ `LARP_NATIVE_FP16_PROGRAMS=0`: O FP16 por programa (âˆ’1,27 ms, quadro igual) vem LIGADO nesta build. Ligar esta linha o DESLIGA (LARP_NATIVE_FP16_PROGRAMS=0), para comparar.
- `exp_wait_merge` â†’ `LARP_WAIT_MERGE=1`: Em mediÃ§Ã£o. LARP_WAIT_MERGE: esperas globais do jogo seguradas atÃ© o prÃ³ximo trabalho (menos barreiras).
- `exp_ps_helper_exit` â†’ `LARP_PS_HELPER_EXIT=familia`: Em mediÃ§Ã£o. LARP_PS_HELPER_EXIT=familia: nos 6 shaders da luz por tiles, as lanes auxiliares saem na entrada (laÃ§o de luzes uniforme).
- `exp_fold_cache` â†’ `LARP_FOLD_CACHE_PROGRAMS=vegetacao`: Em mediÃ§Ã£o. LARP_FOLD_CACHE_PROGRAMS=vegetacao: os mesh da vegetaÃ§Ã£o calculam uma vez o que cada passada repete (âˆ’8 a âˆ’17 % de executado nesses shaders).
- `exp_legacy_kpos` â†’ `LARP_LEGACY_KPOS=familia`: Em mediÃ§Ã£o. LARP_LEGACY_KPOS=familia: produto legado por constante positiva sem a guarda (bit a bit igual; ganho pequeno).
- `exp_dlss_recovery` â†’ `LARP_DLSS_RECOVERY=1`: CorreÃ§Ã£o de fidelidade, sem prova ainda. LARP_DLSS_RECOVERY (Kelvaroq M3): quadro que o DLSS nÃ£o avalia vira a cor nativa ampliada por bilinear, em vez de imagem velha.
- `exp_dlss_mask_check` â†’ `LARP_DLSS_MASK_CHECK=1`: CorreÃ§Ã£o de fidelidade, sem prova ainda. LARP_DLSS_MASK_CHECK (Kelvaroq M4): a mÃ¡scara reativa sÃ³ vai ao Ray Reconstruction quando o NGX consegue lÃª-la.
- `exp_hdr_linear_ui` â†’ `LARP_HDR_LINEAR_UI=1`: CorreÃ§Ã£o de fidelidade, sem prova ainda. LARP_HDR_LINEAR_UI (Kelvaroq M1): no HDR10 com plano de interface, a interface Ã© composta sobre a cena em luz linear.
- `exp_hdr_metadata` â†’ `LARP_HDR_METADATA=1`: CorreÃ§Ã£o de fidelidade, sem prova ainda. LARP_HDR_METADATA (Kelvaroq M2): SetHDRMetaData(HDR10) e a saÃ­da do monitor depois de SetColorSpace1.
- `exp_sharpener_cas` â†’ `LARP_SHARPENER=cas`: Sem prova ainda (A/B visual pendente). LARP_SHARPENER=cas: AMD FidelityFX CAS (MIT) no lugar do NIS quando a nitidez for maior que 0. Sem esta linha, o NIS como na 0.6.17.

**Chaves de ao vivo** (13/12/2026, cada uma desligada por padrÃ£o; com a chave desligada a opÃ§Ã£o fica **reinÃ­cio**, como na tabela): `LARP_FG_BACKEND_LIVE=1` faz `frame_generation_backend` pegar **ao vivo**: o Streamline Ã© carregado no inÃ­cio e recebe o dispositivo seja qual for o caminho escolhido (placa NVIDIA e os arquivos do Streamline presentes), e uma troca refaz a cadeia de troca entre dois quadros (sem apresentaÃ§Ã£o nossa em andamento, DLSS-G desligado e apresentado uma vez, a nossa geraÃ§Ã£o de quadros solta), pelo proxy de fÃ¡brica do Streamline ou sem ele; sem o Streamline carregado (outra placa, arquivos ausentes, falha ao entregar o dispositivo ou ao fazer a cadeia pelo proxy) a opÃ§Ã£o volta a **reinÃ­cio**. `LARP_REFLECTION_LIVE=1` faz `reflection_quality` pegar como **recarrega (refaz a imagem)**, pelo "frame reset" do prÃ³prio jogo, como as outras qualidades que o jogo separa (a larpcity faz assim); desligada, sÃ³ na prÃ³xima abertura (vodka #931: um travamento relatado ao ir de baixo para ultra durante o jogo). As duas aparecem em `LARP_*_LIVE` na lista `LIVE_SWITCHES` (`crates/larp-hle/src/settings.rs`), e o teste da tabela confere que cada uma estÃ¡ neste parÃ¡grafo.

**ResoluÃ§Ã£o continua reinÃ­cio** (13/12/2026): o jogo faz a janela, os buffers de trÃ¡s e o plano da interface uma vez, em `rdev_init`, num bloco de buffers de trÃ¡s do tamanho da saÃ­da da abertura (64 MiB no Series X), e nenhum cÃ³digo dele os refaz; o "frame reset" refaz os alvos pela resoluÃ§Ã£o como ela estÃ¡, entÃ£o trocar a resoluÃ§Ã£o durante o jogo deixaria os alvos de um tamanho e os buffers de trÃ¡s de outro (e a interface, o aspecto da cÃ¢mera e a lista de modos sÃ£o do tamanho da abertura). A nossa cadeia de troca jÃ¡ segue sozinha o tamanho que o jogo apresenta (`ResizeBuffers` no `present`), entÃ£o o lado do motor nÃ£o Ã© o bloqueio. Para mudar o custo de imagem na hora jÃ¡ existem a ampliaÃ§Ã£o e o modo de ampliaÃ§Ã£o (**recarrega**).

ExceÃ§Ãµes em tempo de execuÃ§Ã£o (o motor rebaixa para **reinÃ­cio**): sem o gancho do gerenciador de configuraÃ§Ãµes do jogo (outra versÃ£o do jogo), as opÃ§Ãµes do bloco do jogo; sem DLSS nem FSR, ampliaÃ§Ã£o e modo de ampliaÃ§Ã£o. Uma opÃ§Ã£o fixada por variÃ¡vel de ambiente (atalho) nÃ£o muda no menu.

**PredefiniÃ§Ã£o grÃ¡fica** (primeira linha da aba Imagem, 13/12/2026, nÃ£o Ã© uma opÃ§Ã£o de `SETTINGS` e por isso nÃ£o estÃ¡ na tabela): as mesmas predefiniÃ§Ãµes do lanÃ§ador e do menu do jogo, com os mesmos nomes (Xbox 360, Xbox One, Xbox Series S, Xbox Series X MÃ©dio, Xbox Series X Alto, PS5 Pro, PC; Personalizado quando alguma opÃ§Ã£o nÃ£o bate), aplicadas por `apply_profile` no mesmo settings.ini. Pega como **recarrega**: aplica sozinha 0,4 s depois de soltar a seta (uma aplicaÃ§Ã£o ao passar por vÃ¡rias). Cada opÃ§Ã£o que ela muda pega como a prÃ³pria opÃ§Ã£o pega: a resoluÃ§Ã£o de 720p do Xbox 360 Ã© **reinÃ­cio**, e o aviso "Reiniciar agora" passa a contÃ¡-la.

As abas Mods (aÃ§Ãµes, nÃ£o opÃ§Ãµes) e Controle (o atalho do controle e os "Atalhos rÃ¡pidos" da janelinha de mods: `mods_window_key`, `mods_window_pad` e `mods_window_hold` na seÃ§Ã£o do menu, os mesmos de Mods extremos > Janelinha, todos gravados na hora) nÃ£o estÃ£o na tabela, nem as abas **Online** e **Rede** (sÃ³ numa sessÃ£o de Multiplayer ou Co-op aberta pelo lanÃ§ador, `FAVELA_ONLINE`): elas mostram as funÃ§Ãµes da sessÃ£o e os nÃºmeros da conexÃ£o, e as suas duas chaves sÃ£o do prÃ³prio menu, na hora: "Mostrar o ping junto do contador de fps" (gravada como `online_ping` na seÃ§Ã£o do menu) e "Seu endereÃ§o pÃºblico" (sÃ³ mostra ou esconde, nÃ£o grava nada). A tabela Ã© conferida por um teste (`every_line_of_the_f10_menu_is_in_the_inventory_as_it_takes_hold`, `crates/larp-hle/src/settings/menu.rs`): uma linha por opÃ§Ã£o de `SETTINGS`, na ordem de lÃ¡.

| chave | aba do F10 | rÃ³tulo (cÃ³digo) | como pega |
|---|---|---|---|
| `language` | Tela e FPS | Language | ao vivo |
| `console` | Desempenho | Console | reinÃ­cio |
| `host_rt` | Ray tracing | Ray Tracing | reinÃ­cio |
| `fps_counter` | Tela e FPS | FPS counter | ao vivo |
| `prep_cpu_limit` | Desempenho | CPU use while preparing | ao vivo |
| `first_person` | MecÃ¢nicas | First-person view | ao vivo |
| `fov_third_on_foot` | MecÃ¢nicas | FOV: third person, on foot | ao vivo |
| `fov_third_vehicle` | MecÃ¢nicas | FOV: third person, vehicle | ao vivo |
| `fov_first_on_foot` | MecÃ¢nicas | FOV: first person, on foot | ao vivo |
| `fov_first_vehicle` | MecÃ¢nicas | FOV: first person, vehicle | ao vivo |
| `vehicle_auto_center` | MecÃ¢nicas | Vehicle camera auto-center | ao vivo |
| `no_letterbox` | MecÃ¢nicas | No cinema bars | reinÃ­cio |
| `crowd_density` | Geometria | Crowd density | ao vivo |
| `traffic_density` | Geometria | Traffic density | ao vivo |
| `draw_scale` | Geometria | Draw distance scale | ao vivo |
| `resolution` | Tela e FPS | Resolution | reinÃ­cio |
| `frame_rate` | Desempenho | Frame-rate cap | ao vivo |
| `upscaler` | NVIDIA e DLSS | Upscaler | recarrega (refaz a imagem) |
| `upscaler_mode` | NVIDIA e DLSS | Upscaler mode | recarrega (refaz a imagem) |
| `upscaler_sharpening` | NVIDIA e DLSS | Upscaler sharpening | ao vivo |
| `ray_reconstruction` | NVIDIA e DLSS | Ray Reconstruction (experimental) | ao vivo |
| `exposure` | Imagem | Exposure (EV) | ao vivo |
| `ambient_light` | Luz e sombras | FAVELA ambient light | ao vivo |
| `display_mode` | Tela e FPS | Display mode | ao vivo |
| `hdr` | Tela e FPS | HDR | reinÃ­cio |
| `hdr_max_nits` | Tela e FPS | HDR peak brightness (nits) | reinÃ­cio |
| `hdr_paper_white` | Tela e FPS | HDR interface brightness (nits) | reinÃ­cio |
| `frame_generation` | NVIDIA e DLSS | Frame generation | ao vivo |
| `frame_generation_target` | NVIDIA e DLSS | Dynamic target | ao vivo |
| `frame_generator` | NVIDIA e DLSS | Frame generator | ao vivo |
| `frame_generation_backend` | NVIDIA e DLSS | Frame generation backend | reinÃ­cio |
| `dlss5` | NVIDIA e DLSS | DLSS 5 | reinÃ­cio |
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
| `particle_quality` | Ãgua e efeitos | Particle quality | ao vivo |
| `reflection_quality` | Luz e sombras | Reflection quality | reinÃ­cio |
| `subsurface_scatter_quality` | Luz e sombras | Subsurface scattering | recarrega (refaz a imagem) |
| `tessellation` | Geometria | Tessellation | ao vivo |
| `texture_quality` | Texturas | Texture quality | ao vivo |
| `volumetrics_quality` | Ãgua e efeitos | Volumetrics quality | ao vivo |
| `water_quality` | Ãgua e efeitos | Water quality | ao vivo |
| `async_compute_enabled` | Desempenho | Asynchronous compute | ao vivo |
| `alpha_transmission` | Luz e sombras | Light through thin surfaces | ao vivo |
| `bvh_quality` | Ray tracing | Ray-tracing structure quality | ao vivo |
| `damage_models_enabled` | Geometria | Damage models | ao vivo |
| `decal_quality` | Geometria | Decal quality | ao vivo |
| `decoration_resolution_shift` | Texturas | Decoration texture shift | recarrega (refaz a imagem) |
| `deepsurface_quality` | Ãgua e efeitos | Deep surface quality | recarrega (refaz a imagem) |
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
| `volumetrics_lighting_quality` | Ãgua e efeitos | Volumetric lighting quality | recarrega (refaz a imagem) |
| `volumetrics_raymarch_resolution_unclamped` | Ãgua e efeitos | Volumetric full resolution | recarrega (refaz a imagem) |
| `water_lighting_quality` | Ãgua e efeitos | Water lighting quality | recarrega (refaz a imagem) |
| `water_reflection_res_x` | Ãgua e efeitos | Water reflection width | ao vivo |
| `water_reflection_res_y` | Ãgua e efeitos | Water reflection height | ao vivo |
| `water_reflection_ssr` | Ãgua e efeitos | Water screen-space reflection | ao vivo |
| `water_simulation_quality` | Ãgua e efeitos | Water simulation quality | recarrega (refaz a imagem) |
| `water_surface_wave_sim_quality` | Ãgua e efeitos | Water wave simulation | ao vivo |
| `water_tessellation_quality` | Ãgua e efeitos | Water tessellation | ao vivo |
| `weapon_max_texture_quality` | Texturas | Weapon texture limit | ao vivo |
| `world_height_shadow_quality` | Luz e sombras | Height-map shadow quality | ao vivo |
| `map_msaa` | Imagem | Map multisampling | ao vivo |
| `vrs_enabled` | Desempenho | Variable-rate shading | ao vivo |
| `timecycle_quality` | Imagem | Time-of-day quality | ao vivo |
| `manual_mip_bias` | Texturas | Texture level bias | ao vivo |
| `exp_list_word_root_off` | Desempenho | Experimento: desligar a T2 list word na raiz | reinÃ­cio |
| `exp_inline_shifts` | Desempenho | Experimento: shifts embutidos | reinÃ­cio |
| `exp_legacy_denom_floor` | Desempenho | Experimento: piso do denominador legado | reinÃ­cio |
| `exp_discard_zero` | Desempenho | Experimento: descarte sem zerar | reinÃ­cio |
| `exp_fast_commit` | Desempenho | Experimento: commit rÃ¡pido de pipelines | reinÃ­cio |
| `exp_rq_branch` | Desempenho | Experimento: RayQuery com desvio | reinÃ­cio |
| `exp_mesh_counts` | Desempenho | Experimento: contagens exatas dos mesh | reinÃ­cio |
| `exp_tlas_fast_trace_off` | Desempenho | Experimento: desligar a TLAS para traÃ§ado rÃ¡pido | reinÃ­cio |
| `exp_clzero_shared_off` | Desempenho | Experimento: desligar as regiÃµes compartilhadas do clzero | reinÃ­cio |
| `exp_blas_static_fast_trace_off` | Desempenho | Experimento: desligar a BLAS estÃ¡tica para traÃ§ado rÃ¡pido | reinÃ­cio |
| `exp_blas_tlas_barrier_off` | Desempenho | Experimento: tirar a barreira BLASâ†’TLAS | reinÃ­cio |
| `exp_fp16_safe` | Desempenho | Experimento: FP16 modo seguro | reinÃ­cio |
| `exp_fp16_off` | Desempenho | Experimento: desligar o FP16 por programa | reinÃ­cio |
| `exp_wait_merge` | Desempenho | Experimento: juntar esperas | reinÃ­cio |
| `exp_ps_helper_exit` | Desempenho | Experimento: tela cheia sem lanes auxiliares | reinÃ­cio |
| `exp_fold_cache` | Desempenho | Experimento: cache da vegetaÃ§Ã£o dobrada | reinÃ­cio |
| `exp_legacy_kpos` | Desempenho | Experimento: produto legado por constante | reinÃ­cio |
| `exp_dlss_recovery` | Desempenho | Experimento: M3 saÃ­da bilinear se o DLSS falhar | reinÃ­cio |
| `exp_dlss_mask_check` | Desempenho | Experimento: M4 mÃ¡scara reativa do DLSS | reinÃ­cio |
| `exp_hdr_linear_ui` | Desempenho | Experimento: M1 interface em luz linear no HDR | reinÃ­cio |
| `exp_hdr_metadata` | Desempenho | Experimento: M2 metadados HDR do monitor | reinÃ­cio |
| `exp_sharpener_cas` | Desempenho | Experimento: afiador CAS no lugar do NIS | reinÃ­cio |

## Arte do F10 e da janelinha (pasta `menu-arte`, 17/12/2026)

O F10 e a janelinha de mods leem a arte da pasta `menu-arte` ao lado do `favela-motor.exe` (ou da pasta em `LARP_MENU_ART`). Cada arquivo ausente cai no desenho anterior, sem erro. A segunda entrega do Codex (`X:\favela\codex\respostas\F10-entrada-2\DEVOLUTIVA-CODEX.md`) acrescentou:

- **Aba Ãgua:** `ic-agua-64.png`. Sem ele, a aba usa `ic-mods-64.png`, como antes.
- **Grupos de Mods extremos:** `grupo-personagem`, `grupo-tamanho`, `grupo-carros`, `grupo-diversao` e `grupo-janela` (`-32` e `-64`). Desde o contrato C13 eles saÃ­ram das abas e viraram figuras de linha (`Pic`): o cabeÃ§alho de cada grupo (no F10 e na janelinha) leva a sua, sem substituto.
- **RodapÃ© do teclado (subpasta `teclas`):** `tecla-del.png`, `tecla-pgup.png` e `tecla-pgdn.png` (128 Ã— 64, desenho e moldura juntos) e `tecla-tampa.png` (64 Ã— 64, sÃ³ a moldura, para uma letra no centro). Uma dica com Del, PgUp ou PgDn mostra a tecla desenhada. As dicas vÃ£o sempre em pedaÃ§os e quebram em mais de uma linha quando nÃ£o cabem; o texto simples antigo sÃ³ aparece se os pedaÃ§os vierem vazios.
- **Ctrl, Alt e Esc:** `teclas/tecla-ctrl-evenodd.png`, `teclas/tecla-alt-evenodd.png` e `teclas/tecla-esc-evenodd.png`. SÃ£o os desenhos com um caminho sÃ³ em preenchimento par-Ã­mpar, que preserva os vazios das letras. Os nomes sem o sufixo nÃ£o sÃ£o lidos. A palavra "Esc" sozinha numa dica vira tecla, mas "Escada" nÃ£o. Nenhuma dica usa Ctrl ou Alt hoje.
- **Janelinha:** nÃ£o usa a textura do painel grande. Ela tem retÃ¢ngulo prÃ³prio: vidro `#17181B` a 76%, contorno interno `#66505D` de 1,5 pt, raio de 16 pt e recuo de 16 pt. A escala escolhida Ã© aplicada uma vez sÃ³. Com 85% o raio fica em 13,6 pt e com 150% em 24 pt.
- **Painel do F10:** o recorte do `painel-9slice.png` mede 96 px por lado na origem de 1920 Ã— 1080. O canto de destino mede 32 pt e a expansÃ£o 12 pt a 100%. Com 85% ficam 27,2 e 10,2 pt, e com 150% ficam 48 e 18 pt. O arredondamento sÃ³ acontece ao rasterizar.

## Figuras nas linhas, rodapÃ© e aba Controle (contrato C13, item B, 17/12/2026)

O lado do jogo (`larp-hle`) diz ao desenho que figura vai em cada linha; o desenho (item A) carrega e pinta. Sem a figura no `menu-arte`, a linha fica como antes, sÃ³ com texto.

- **CabeÃ§alhos de grupo de mods** (F10 e janelinha): a figura do grupo antes do nome (`grupo-jogador`, `grupo-policia`, `grupo-veiculo`, `grupo-gerar`, `grupo-armas`, `grupo-mundo`, `grupo-tempo`, `grupo-lugares`, `grupo-favoritos` e as cinco dos extremos).
- **Selos de cada mod**, entre o nome e o valor, que continua escrito: o estado (`selo-ainda-nao` fora desta versÃ£o, `selo-ligado` ligado, `selo-esperando` esperando o jogo, `selo-indisponivel` sem uso aqui; um mod que pode ser usado e estÃ¡ desligado nÃ£o tem selo) e depois o risco (`risco-cuidado` em missÃ£o, `risco-extremo` com o texto "NÃ£o salve com este mod ligado"; um mod seguro nÃ£o desenha nada). Hoje todo mod Ã© seguro (`risk_of`, contrato C7), entÃ£o nenhum selo de risco aparece ainda.
- **Setas:** o `â€¹ â€º` saiu do texto do valor; o desenho pÃµe as setas, sÃ³ na linha escolhida e sÃ³ quando o valor se escolhe com elas (opÃ§Ãµes, preset, mods de escolher valor, ajustes da janelinha, combinaÃ§Ã£o e tempo do Controle, Movimento reduzido). AÃ§Ãµes, liga/desliga, mods de uso Ãºnico, abas Online e Rede, controles e alto-falante nÃ£o tÃªm setas. Pelo contrato C4, o mouse informa sÃ³ o aperto, nÃ£o o soltar: o clique age na leitura seguinte, se o ponteiro ainda estiver sobre o que apertou. Numa linha ainda nÃ£o escolhida, o clique sÃ³ a escolhe; passar o ponteiro nÃ£o move a escolha. Nesta build ainda nÃ£o hÃ¡ ponteiro (C4 da P1 responde sempre vazio).
- **RodapÃ©:** as dicas tambÃ©m vÃ£o em pedaÃ§os, com os botÃµes do Ãºltimo aparelho usado: Xbox (e Switch Pro ou genÃ©rico), PlayStation ou teclado (as teclas Del, PgUp, PgDn e Esc pelos desenhos do kit). O texto antigo de `menu.hints.*` fica de reserva. A janelinha faz o mesmo no seu rodapÃ©.
- **Aba Controle**, depois dos Atalhos rÃ¡pidos:
  - **Interface > Movimento reduzido** (`menu_reduce_motion = on|off` na seÃ§Ã£o do menu, gravado na hora): o destaque troca sem a animaÃ§Ã£o de 90 ms, no F10 e na janelinha. Desligado por padrÃ£o. NÃ£o Ã© uma opÃ§Ã£o de `SETTINGS`, por isso nÃ£o estÃ¡ na tabela.
  - **Controles conectados** (sÃ³ com um controle aberto pelo SDL): cada controle com a figura do tipo (`ctl-xbox`, `ctl-dualsense`, `ctl-dualsense-edge`, `ctl-dualshock4`, `ctl-switch-pro`, `ctl-generico`), a ligaÃ§Ã£o (`ctl-usb` ou `ctl-bluetooth`) e a bateria (`bat-0` atÃ© 10 %, `bat-25` atÃ© 37 %, `bat-50` atÃ© 62 %, `bat-75` atÃ© 87 %, `bat-100`, `bat-carregando`, `bat-com-fio`, `bat-desconhecida`), com o valor em texto ("72 %", "carregando", "com fio", "bateria desconhecida"). Com um DualSense, a linha do **alto-falante do controle** (`som-controle-tocando` quando tocou nos Ãºltimos 300 ms, `som-controle-mudo` desligado ou no volume 0).
  - O SDL Ã© consultado a cada 2 s. Quando a bateria cai atÃ© 25 % ou atÃ© 5 %, o aviso de bateria Ã© pedido uma vez por limite (de novo sÃ³ depois de subir 10 pontos acima dele ou de pÃ´r para carregar). O aviso ainda nÃ£o aparece: `battery_notice` nÃ£o desenha nada atÃ© a tela ganhar um segundo espaÃ§o (A7).
