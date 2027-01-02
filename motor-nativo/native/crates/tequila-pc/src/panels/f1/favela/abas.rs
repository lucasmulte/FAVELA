//! The groups, the tabs and their order: the ones the FAVELA menu always had, over the rows this engine answers.
use super::super::*;
use crate::panels::f1::{self, extra, trainer as mods};
use super::{Nosso, fora};

/// The groups across the top and the tabs of each, in order. (The search's results are a tab after all of them.)
pub(in crate::panels::f1) const GRUPOS: &[(&str, &[&str])] = &[
    ("menu.group.home", &["menu.tab.home"]),
    ("menu.group.game", &["menu.tab.mods", "menu.tab.extreme", "menu.tab.mechanics"]),
    ("menu.group.controls", &["menu.tab.my_pad", "menu.tab.controle", "menu.tab.keyboard_mouse", "menu.tab.shortcuts"]),
    ("menu.group.image", &["menu.tab.nvidia", "menu.tab.image", "menu.tab.light", "menu.tab.geometry", "menu.tab.textures", "menu.tab.water", "menu.tab.ray_tracing"]),
    ("menu.group.speed", &["menu.tab.speed", "menu.tab.screen", "menu.tab.experiments"]),
    // (Only in a session.)
    ("menu.group.online", &["menu.tab.online", "menu.tab.rede"]),
];

pub(in crate::panels::f1) const INICIO: &str = "menu.tab.home";
pub(in crate::panels::f1) const MODS: &str = "menu.tab.mods";
pub(in crate::panels::f1) const EXTREMOS: &str = "menu.tab.extreme";
pub(in crate::panels::f1) const EXPERIMENTOS: &str = "menu.tab.experiments";

/// The group a tab is in (the search's results: none).
pub(in crate::panels::f1) fn grupo_de(aba: &str) -> Option<usize> {
    GRUPOS.iter().position(|(_, abas)| abas.contains(&aba))
}

/// The picture that stands beside a tab's name.
pub(super) fn icone(aba: &str) -> &'static str {
    match aba {
        "menu.tab.home" => "ic-config",
        "menu.tab.mods" => "ic-mods",
        "menu.tab.extreme" => "ic-extremo",
        "menu.tab.mechanics" => "ic-mecanicas",
        "menu.tab.my_pad" => "ctl-generico",
        "menu.tab.controle" => "ic-controle",
        "menu.tab.keyboard_mouse" => "ic-teclado-mouse",
        "menu.tab.shortcuts" => "ic-teclas",
        "menu.tab.nvidia" => "ic-upscaling",
        "menu.tab.image" => "ic-imagem",
        "menu.tab.light" => "ic-motores",
        "menu.tab.geometry" => "ic-preparar",
        "menu.tab.textures" => "ic-mundo",
        "menu.tab.water" => "ic-agua",
        "menu.tab.ray_tracing" => "ic-ray-tracing",
        "menu.tab.speed" => "ic-desempenho",
        "menu.tab.screen" => "ic-medidores",
        "menu.tab.experiments" => "ic-aviso",
        "menu.tab.online" => "ic-online",
        "menu.tab.rede" => "ic-rede",
        _ => "ic-busca",
    }
}

/// The trainer's sections by tab, as `trainer::Section`'s locale keys end. A section neither names is among the mods.
const DOS_EXTREMOS: &[&str] = &["trainer.section.money", "trainer.section.character", "trainer.section.story"];
const ORDEM_DOS_MODS: &[&str] = &[
    "trainer.section.player",
    "trainer.section.weapons",
    "trainer.section.vehicle",
    "trainer.section.spawn",
    "trainer.section.police",
    "trainer.section.world",
    "trainer.section.teleport",
    "trainer.section.camera",
];

/// Where every row is: the tab, its sections, their rows. A key alone is an option, `+` a row of the menu's own file, `*` one of the others; a
/// key that is not there is passed over.
const MAPA: &[(&str, &[(&str, &[&str])])] = &[
    (
        "menu.tab.mechanics",
        &[("menu.section.camera", &["first_person", "first_person_prompt", "camera_notice", "+vehicle_auto_center", "+cutscene_bars", "+pause_bars"]), ("menu.section.fov", &["first_person_fov", "fov_first_on_foot", "fov_first_vehicle", "fov_third_on_foot", "fov_third_vehicle"])],
    ),
    ("menu.tab.my_pad", &[("menu.tab.my_pad", &[]), ("favela.section.pad_change", &["*troca_botoes"]), ("favela.section.chord", &["*combinacao", "*gravar", "*tempo"]), ("look.section.share_controls", &["*exportar_controles", "*importar_controles"]), ("favela.section.pad_keys", &["*botoes"])]),
    (
        "menu.tab.controle",
        &[
            ("look.section.input", &["+controls", "+prompts", "+pad_background", "+generic_pads", "*pad_map", "+hid_pads", "pad_first_person"]),
            (
                "look.section.pad",
                &[
                    "+dualsense",
                    "+ds_triggers",
                    "+ds_trigger_strength",
                    "+ds_trigger_strength_left",
                    "+ds_trigger_strength_right",
                    "+ds_trigger_boost",
                    "+ds_haptics",
                    "+haptics_gain",
                    "+haptics_boost",
                    "+ds_touchpad",
                    "+ds_touch_speed",
                ],
            ),
            (
                "look.section.vibration",
                &[
                    "+vibration_strength",
                    "+trigger_vibration_strength",
                    "+vibration_game",
                    "+vibration_braking",
                    "+vibration_traction",
                    "+vibration_shifts",
                    "+vibration_damage",
                    "+vibration_crashes",
                    "+vibration_landings",
                ],
            ),
        ],
    ),
    (
        "menu.tab.keyboard_mouse",
        &[
            ("look.section.input", &["*mnk", "first_person_key", "+game_keyboard", "+mouse_capture", "+english_keyboard"]),
            (
                "look.section.mouse",
                &[
                    "+sensitivity",
                    "+native_mouse",
                    "+invert_y",
                    "+mouse_linear_look",
                    "+lmb_melee",
                    "+menu_mouse",
                    "+wheel_invert",
                    "+wheel_sensitivity",
                    "+map_drag_invert",
                    "+map_drag_sensitivity",
                    "+map_key_speed",
                ],
            ),
            ("look.section.vehicle", &["*keyboard_driving", "+wheel_hold"]),
            ("look.section.key_strength", &["+lt_strength", "+rt_strength", "+strength_step"]),
        ],
    ),
    ("menu.tab.shortcuts", &[("look.section.binding_options", &["+bindings_only", "*predefinicoes", "*voltar_teclas", "*desfazer_teclas"]), ("favela.section.keys", &["*teclas"])]),
    (
        "menu.tab.nvidia",
        &[
            ("menu.section.upscaling", &["upscaler", "upscaler_mode", "upscaler_sharpening", "exp_sharpener_cas", "ray_reconstruction", "+sharpener", "+dlss_preset", "+ray_reconstruction", "+rr_preset", "+fsr4_int8", "fsr_version"]),
            ("favela.section.neural", &["*dlss5", "neural_rendering_scale"]),
            ("menu.section.frame_generation", &["frame_generation", "frame_generation_target", "frame_generator", "frame_generation_backend", "+fg_backend", "+cutscene_gate", "+movie_gate"]),
            ("menu.section.latency", &["reflex", "reflex_sleep_limit", "frame_warp", "frame_warp_reach", "anti_lag", "anti_lag_max_fps", "xell"]),
        ],
    ),
    (
        "menu.tab.image",
        &[
            ("look.section.presets", &["+picture_preset", "+graphics_preset"]),
            ("menu.section.brightness", &["exposure", "gamma", "color_temperature", "+darkening_strength"]),
            (
                "menu.section.camera_effects",
                &[
                    "motion_blur",
                    "motion_blur_scale",
                    "motion_blur_limit",
                    "+depth_of_field",
                    "+vignette",
                    "+aim_vignette",
                    "+screen_gradient",
                    "+screen_overlay",
                    "+lens_flare",
                    "lens_flares_screen_res_div_exponent",
                    "+heat_haze",
                    "yellow_filter",
                ],
            ),
            ("menu.section.title_picture", &["scaling_mode", "+supersampling", "taa", "map_msaa", "timecycle_quality", "sharpen_intensity", "graphics_quality_preset"]),
        ],
    ),
    (
        "menu.tab.light",
        &[
            (
                "menu.section.light",
                &[
                    "global_illumination_quality",
                    "lighting_quality",
                    "subsurface_scatter_quality",
                    "alpha_transmission",
                    "+light_estimate",
                    "steady_indirect_light",
                    "+shadow_lift",
                    "+neutral_probe",
                    "+mirror_light",
                    "+repainted_textures",
                    "+chroma_scrub",
                ],
            ),
            ("menu.section.reflections", &["reflection_quality", "full_reflections", "mirror_quality", "ssro_sample_count", "+reflection_estimate"]),
            (
                "menu.section.shadows",
                &[
                    "directional_shadow_quality",
                    "local_shadow_quality",
                    "shadow_soft_shadows",
                    "directional_screen_space_shadow_quality",
                    "shadow_long_shadows",
                    "world_height_shadow_quality",
                    "shadow_grass_shadows",
                    "shadow_particle_shadows",
                    "shadow_alpha_shadow_quality",
                    "shadow_alpha_tinted_shadows",
                ],
            ),
        ],
    ),
    (
        "menu.tab.geometry",
        &[
            ("menu.section.streets", &["crowd_density", "traffic_density"]),
            ("menu.section.distance", &["draw_scale", "lod_scale", "grass_lod", "small_cull_threshold", "imposter_quality"]),
            ("menu.section.surfaces", &["tessellation", "pom_quality", "decal_quality", "tree_quality", "tree_tessellation_enabled"]),
            (
                "menu.section.people_vehicles",
                &["hair_simulation_quality", "hair_gpu_memory_budget", "fur_display_quality", "damage_models_enabled", "vehicle_lod_bias", "vehicle_hd_count"],
            ),
        ],
    ),
    (
        "menu.tab.textures",
        &[
            (
                "menu.section.video_memory",
                &[
                    "texture_detail",
                    "sharper_textures",
                    "+card_budget",
                    "+stream_budget",
                    "+texture_pass_budget",
                    "*heap",
                    "+rebar",
                    "+rrb",
                    "nvapi_cvv",
                    "texture_quality",
                    "texture_streaming_quality",
                    "max_tex_upgrades_per_frame",
                    "+mip_bias",
                    "manual_mip_bias",
                    "+aniso",
                    "decoration_resolution_shift",
                ],
            ),
            ("menu.section.texture_limit", &["ped_max_texture_quality", "ped_prop_max_texture_quality", "vehicle_max_texture_quality", "weapon_max_texture_quality"]),
            (
                "menu.section.texture_distance",
                &[
                    "tex_lod_scale_global",
                    "tex_lod_scale_buildings",
                    "tex_lod_scale_objects",
                    "tex_lod_scale_mat_high",
                    "tex_lod_scale_mat_med",
                    "tex_lod_scale_mat_low",
                    "tex_lod_scale_hd",
                    "tex_lod_scale_orphan_hd",
                    "tex_lod_scale_lod",
                    "tex_lod_scale_slod1",
                    "tex_lod_scale_slod2",
                    "tex_lod_scale_slod3",
                    "tex_lod_scale_slod4",
                ],
            ),
            ("look.section.copies", &["+wc_no_back", "+inplace_view", "+soft_views", "+texture_no_wait"]),
            ("favela.section.memory", &["+ram_trim", "+pipeline_release", "+audio_heap_lock"]),
        ],
    ),
    (
        "menu.tab.water",
        &[
            ("menu.section.water", &["water_quality", "water_lighting_quality", "water_simulation_quality", "water_surface_wave_sim_quality", "water_tessellation_quality", "+water_light"]),
            ("menu.section.water_reflections", &["water_reflection_ssr", "water_reflection_res_x", "water_reflection_res_y"]),
            (
                "menu.section.fog_particles",
                &[
                    "volumetrics_quality",
                    "volumetrics_lighting_quality",
                    "volumetrics_raymarch_resolution_unclamped",
                    "particle_quality",
                    "deepsurface_quality",
                    "+weather",
                    "+fog_filter",
                    "+fog_cap",
                    "rain_fix",
                    "+rain_range",
                    "+leave_out",
                ],
            ),
        ],
    ),
    (
        "menu.tab.ray_tracing",
        &[
            ("menu.section.rays", &["+ray_tracing", "+vipt", "+vipt_profile", "+vipt_split", "+path_tracing", "+standalone_rtao", "beer_rr", "water_steady", "water_brightness", "water_sharpness", "bvh_quality", "+hw_rt_host", "+hw_rt_positions", "+hw_rt_compact"]),
            ("menu.section.ray_shadows", &["+distant_rt_shadows", "rt_directional_shadows", "rt_dynamic_shadows", "rt_local_shadows", "rt_lod_light_shadows"]),
        ],
    ),
    (
        "menu.tab.speed",
        &[
            ("menu.section.console_frames", &["*console", "frame_rate", "+pace", "sync_interval", "+tearing", "desired_fps"]),
            ("menu.section.processor_card", &["+preload_workers", "+record_side", "async_compute_enabled", "transfer_queues_enabled", "vrs_enabled"]),
            ("favela.section.shaders", &["*preparar_shaders", "*limpar_shaders"]),
            ("favela.section.power", &["+keep_awake", "+pause_idle"]),
        ],
    ),
    (
        "menu.tab.screen",
        &[
            ("menu.section.screen", &["+aspect_ratio", "resolution", "hud_placement", "hud_scale", "+display_mode", "+stretch", "+adapter", "language"]),
            ("menu.section.hdr", &["+hdr", "+dolby_vision", "+hdr_max_nits", "+hdr_paper_white", "hdr_peak_brightness", "hdr_peak_nits", "hdr_brightness", "hdr_black_level", "hdr_brightness_multiplier"]),
            (
                "favela.section.renodx",
                &[
                    "hdr_tonemap",
                    "reno4_peak_nits",
                    "hdr_game_nits",
                    "hdr_ui_nits",
                    "hdr_gamut_target",
                    "hdr_exposure",
                    "hdr_highlights",
                    "hdr_shadows",
                    "hdr_contrast",
                    "hdr_saturation",
                    "hdr_blowout",
                    "hdr_black_floor",
                    "hdr_grade_strength",
                    "hdr_scotopic_shift",
                    "hdr_local_exposure_shadow",
                    "hdr_local_exposure_highlight",
                    "hdr_local_exposure_detail",
                    "hdr_bloom",
                    "hdr_lens_flares",
                    "hdr_dynamic_gradient",
                    "hdr_vignette",
                ],
            ),
            (
                "menu.section.counter",
                &[
                    "*contador",
                    "*contador_lado",
                    "*contador_tamanho",
                    "*contador_fundo",
                    "overlay_graph",
                    "overlay_key",
                    "perf_alerts",
                ],
            ),
            // (How large it is and how much it covers: `aparencia`.)
            ("favela.section.menu", &["menu_key", "*text"]),
            (
                "favela.section.sound",
                &["+audio_device", "+audio_volume", "+audio_mute_background", "+audio_speakers", "+audio_latency", "+audio_cores", "+audio_realtime", "+dsp_gain"],
            ),
            ("favela.section.start", &["+skip_intro", "+skip_start", "+dark_title"]),
            ("favela.section.photos", &["photo_mode", "+screenshot_folder", "+achievements"]),
        ],
    ),
    (
        "menu.tab.experiments",
        &[
            ("favela.section.settings", &["*exportar", "*importar", "*tudo_padrao", "*detectar"]),
            // (No other players and no other folders here: the launcher keeps, copies and brings back the saves of the first one alone, and where the
            // saves and the shaders are is chosen there.)
            ("favela.section.profile", &["*exportar_save", "*importar_save"]),
            ("favela.section.files", &["*juntar_registros"]),
            ("look.section.ownership", &["+dlc_owned"]),
        ],
    ),
];

/// The rows of the home tab that players change most.
const DO_INICIO: &[&str] = &["resolution", "frame_rate", "upscaler", "upscaler_mode", "frame_generation", "+ray_tracing", "reflex", "language"];

/// Rows this menu does not have: its box has one layout and no graphs, and nothing here unlocks what a card's maker keeps for another. `f10_style` is
/// how the other menu looks. The light bar has rows of its own (`entradas`), and the view from behind has one on foot and one in a vehicle.
pub(super) const FORA: &[&str] = &["menu_layout", "menu_graphs", "mfg_unlocker", "force_mfg_rtx40", "f10_style", "ds_lightbar", "third_person_fov"];

/// The rows of the other panel of figures, which is only there with the other menu: the panel of F9 has its own ([`Nosso::Ajuste`]).
fn do_outro_painel(chave: &str) -> bool {
    chave.starts_with("panel_") || chave.starts_with("stats_") || matches!(chave, "perf_overlay" | "what_limits_fps" | "fps_line" | "advisor")
}

/// Settings that a row of DLSS 5 is already.
const DA_NEURAL: &[&str] = &["nr_preset", "nr_style", "nr_intensity", "nr_structure", "nr_tone", "nr_skin"];

/// Whether this engine answers a row of the menu's own file at all.
pub(super) fn vale(i: usize) -> bool {
    let chave = extra::STARTS[i].key;
    // (VIPT has taken its place: the row would change nothing.)
    if chave == "path_tracing" && !crate::settings::old_path_tracing() {
        return false;
    }
    !FORA.contains(&chave) && !do_outro_painel(chave) && f1::base::ready::start(chave)
}

/// Whether this engine answers an option at all (one that is only dim as the picture stands stays, and says why).
pub(super) fn serve(s: &State, o: usize) -> bool {
    not_ready(s, Item::Opt(o)) != Some(f1::base::ready::LATER) && !DA_NEURAL.contains(&s.opts[o].def.key) && !FORA.contains(&s.opts[o].def.key)
}

/// The section whose rows start with these keys, for one that names itself with a `*`.
fn especiais(chave: &str) -> Option<Vec<Item>> {
    let um = |item| Some(vec![item]);
    match chave {
        "*text" => um(Item::Text),
        "*heap" => um(Item::Heap),
        "*mnk" => um(Item::Mnk),
        "*console" => um(Item::Console),
        "*keyboard_driving" => um(Item::KeyboardDriving),
        "*pad_map" => um(Item::PadMap),
        "*combinacao" => um(Item::Favela(Nosso::Combinacao)),
        "*tempo" => um(Item::Favela(Nosso::Tempo)),
        "*gravar" => um(Item::Favela(Nosso::Gravar)),
        "*troca_botoes" => Some(super::troca::DO_CONTROLE.map(|l| Item::Favela(Nosso::Troca(l))).to_vec()),
        "*desfazer_teclas" => um(Item::Favela(Nosso::Troca(super::troca::Linha::DesfazTeclas))),
        "*contador" => um(Item::Favela(Nosso::Ajuste("overlay_mode"))),
        "*contador_lado" => um(Item::Favela(Nosso::Ajuste("panel_corner"))),
        "*contador_tamanho" => um(Item::Favela(Nosso::Ajuste("panel_scale"))),
        "*contador_fundo" => um(Item::Favela(Nosso::Ajuste("panel_opacity"))),
        "*exportar" => um(Item::Export),
        "*importar" => um(Item::Import),
        "*exportar_controles" => um(Item::ExportControls),
        "*importar_controles" => um(Item::ImportControls),
        "*predefinicoes" => um(Item::KeybindPresets),
        "*voltar_teclas" => um(Item::ResetControls),
        "*tudo_padrao" => um(Item::ResetAll),
        "*detectar" => um(Item::AutoDetect),
        "*exportar_save" => um(Item::ExportSave),
        "*importar_save" => um(Item::ImportSave),
        "*juntar_registros" => um(Item::ZipLogs),
        "*preparar_shaders" => um(Item::Restart("look.preload")),
        "*limpar_shaders" => um(Item::Restart("look.clear_shaders")),
        "*teclas" => {
            let modelo = mouse::profile();
            Some(std::iter::once(Item::Profile).chain((0..mouse::CONTROLS.len()).filter(|&i| mouse::supports_binding(modelo, mouse::CONTROLS[i].key)).map(Item::Bind)).collect())
        }
        "*botoes" => Some(std::iter::once(Item::PadFind).chain((0..bindings::BUTTONS.len()).map(Item::PadBind)).collect()),
        _ => None,
    }
}

/// The mods of the story, each section open in the tab (no cards to go through).
fn dos_mods() -> [Vec<Section>; 2] {
    let secao = |k: usize| {
        let mut items: Vec<Item> = Vec::new();
        for i in mods::fold_items(k) {
            items.push(Item::Trainer(i));
        }
        let classes = mods::vehicle_classes();
        if mods::is_spawn(k) {
            items.extend((0..classes).map(Item::TrainerVehicle));
        } else if mods::is_weapons(k) {
            items.push(Item::TrainerVehicle(mods::loadout_row()));
            items.extend(mods::weapon_classes().map(Item::TrainerVehicle));
        }
        Section { title: mods::section_key(k), items }
    };
    // (The one after the sections: the mods that have a shortcut.)
    let todas = crate::panels::f1::base::trainer::Section::ALL.len();
    let mut comuns: Vec<Section> = Vec::new();
    let mut extremos: Vec<Section> = Vec::new();
    for k in 0..todas {
        let secao = secao(k);
        if DOS_EXTREMOS.contains(&secao.title) { extremos.push(secao) } else { comuns.push(secao) }
    }
    let lugar = |s: &Section, de: &[&str]| de.iter().position(|t| *t == s.title).unwrap_or(de.len());
    comuns.sort_by_key(|s| lugar(s, ORDEM_DOS_MODS));
    extremos.sort_by_key(|s| lugar(s, DOS_EXTREMOS));
    let mut com_atalho = secao(todas);
    com_atalho.items.extend(fora::mods().into_iter().map(|(n, _)| Item::Favela(Nosso::Fora(n))).filter(|item| super::acoes::atalho_de(*item).is_some_and(mods::has_hotkey)));
    if !com_atalho.items.is_empty() {
        comuns.push(com_atalho);
    }
    [comuns, extremos]
}

/// The tabs whose sections open and close by their names.
const COM_GRUPOS: [&str; 2] = [MODS, EXTREMOS];
const FAVORITOS: &str = "favela.section.favorites";
/// The menu's file: the groups that are not as they come, by their sections' names.
const GRUPOS_MUDADOS: &str = "favela_grupos";

/// Whether a group of mods is open. (As they come: the favourites and the extreme ones are.)
fn aberto(s: &State, grupo: &str) -> bool {
    let mudado = menu::value(s, GRUPOS_MUDADOS).is_some_and(|l| l.split(',').any(|g| g == grupo));
    (grupo == FAVORITOS || DOS_EXTREMOS.contains(&grupo)) != mudado
}

/// Opens or closes one.
pub(super) fn abre_ou_fecha(s: &mut State, grupo: &str) {
    let texto = menu::value(s, GRUPOS_MUDADOS).unwrap_or_default();
    let mut mudados: Vec<&str> = texto.split(',').filter(|g| !g.is_empty()).collect();
    match mudados.iter().position(|g| *g == grupo) {
        Some(n) => _ = mudados.remove(n),
        None => mudados.push(grupo),
    }
    let texto = mudados.join(",");
    menu::set_value(s, GRUPOS_MUDADOS, (!texto.is_empty()).then_some(&texto));
}

/// Every group is open, for the tests of what is in them.
#[cfg(test)]
pub(super) fn abre_tudo(s: &mut State) {
    for grupo in inteiras(s).iter().filter(|t| COM_GRUPOS.contains(&t.name)).flat_map(|t| t.sections.iter().map(|s| s.title)).collect::<Vec<_>>() {
        if !aberto(s, grupo) {
            abre_ou_fecha(s, grupo);
        }
    }
}

/// The tabs as they are shown: each group of mods is its name, and what is in it while it is open. (The search has the rows of all.)
pub(in crate::panels::f1) fn abas(s: &State) -> Vec<Tab> {
    let mut tabs = inteiras(s);
    if s.menu.look.search.is_none() {
        for secao in tabs.iter_mut().filter(|t| COM_GRUPOS.contains(&t.name)).flat_map(|t| &mut t.sections) {
            if !aberto(s, secao.title) {
                secao.items.retain(|i| matches!(i, Item::Favela(Nosso::Padrao)));
            }
            secao.items.insert(0, Item::Favela(Nosso::Grupo(secao.title)));
        }
    }
    tabs
}

/// Every tab, in the order of the groups, with every row there is in one of them; the search's results last while the box is open.
pub(super) fn inteiras(s: &State) -> Vec<Tab> {
    let opcao = |chave: &str| s.opts.iter().position(|o| o.def.key == chave && matches!(o.def.page, Page::Picture | Page::Untested));
    let inicio = |chave: &str| extra::start(chave);
    let mut postas = vec![false; s.opts.len()];
    let mut postos = vec![false; extra::STARTS.len()];
    let mut linhas = |chaves: &[&str]| -> Vec<Item> {
        let mut items = Vec::new();
        for &chave in chaves {
            if chave == "*dlss5" {
                for linha in neural::rows() {
                    items.push(Item::Neural(linha));
                    let junto = match linha {
                        "enabled" => "nr_passes",
                        "tone" => "nr_color_tone",
                        _ => continue,
                    };
                    if let Some(o) = opcao(junto) {
                        postas[o] = true;
                        items.push(Item::Opt(o));
                    }
                }
            } else if let Some(mais) = especiais(chave) {
                items.extend(mais);
            } else if let Some(chave) = chave.strip_prefix('+') {
                if let Some(i) = inicio(chave) {
                    postos[i] = true;
                    if vale(i) {
                        items.push(Item::Start(i));
                    }
                }
            } else if let Some(o) = opcao(chave) {
                postas[o] = true;
                if serve(s, o) {
                    items.push(Item::Opt(o));
                }
            }
        }
        items
    };
    let mut tabs: Vec<Tab> = Vec::new();
    let [comuns, extremos] = dos_mods();
    let (mut comuns, mut extremos) = (Some(comuns), Some(extremos));
    for &aba in GRUPOS.iter().flat_map(|(_, abas)| *abas) {
        let sections = match aba {
            INICIO => Vec::new(),
            MODS => comuns.take().unwrap_or_default(),
            EXTREMOS => extremos.take().unwrap_or_default(),
            _ => {
                let secoes = MAPA.iter().find(|(nome, _)| *nome == aba).map_or(&[][..], |(_, secoes)| *secoes);
                secoes.iter().map(|(title, chaves)| Section { title, items: linhas(chaves) }).collect()
            }
        };
        tabs.push(Tab { name: aba, sections });
    }
    // What other parts of the program have here, after the tab's own.
    for (n, _, linha) in fora::linhas().iter() {
        let Some(t) = tabs.iter_mut().find(|t| t.name == linha.aba) else { continue };
        let item = Item::Favela(Nosso::Fora(*n));
        match t.sections.iter_mut().find(|s| s.title == linha.secao) {
            Some(secao) => secao.items.push(item),
            None => t.sections.push(Section { title: linha.secao, items: vec![item] }),
        }
    }
    // The mods kept among the favourites come first, under that name and no other (but with those that have a shortcut).
    if let Some(t) = tabs.iter_mut().find(|t| t.name == MODS) {
        let favoritos: Vec<Item> = super::acoes::favoritos(s).into_iter().filter(|i| super::acoes::e_mod(*i)).collect();
        t.sections.iter_mut().filter(|s| s.title != "trainer.section.bound").for_each(|s| s.items.retain(|i| !favoritos.contains(i)));
        t.sections.insert(0, Section { title: FAVORITOS, items: favoritos });
    }
    // What no section names: the engine's own rows, then the game's settings nobody knows the effect of.
    if let Some(ultima) = tabs.iter_mut().find(|t| t.name == EXPERIMENTOS) {
        let do_motor = (0..postos.len()).filter(|&i| !postos[i] && vale(i)).map(Item::Start);
        let das_opcoes = |pagina: Page| (0..s.opts.len()).filter(|&o| !postas[o] && serve(s, o) && s.opts[o].def.page == pagina).map(Item::Opt).collect::<Vec<_>>();
        let motor = do_motor.chain(das_opcoes(Page::Picture)).collect();
        ultima.sections.push(Section { title: "favela.section.engine", items: motor });
        ultima.sections.push(Section { title: "favela.section.untested", items: das_opcoes(Page::Untested) });
    }
    // Each tab ends with its way back to the defaults.
    for t in &mut tabs {
        t.sections.retain(|s| !s.items.is_empty());
        let volta = t.sections.iter().flat_map(|s| &s.items).any(|i| super::acoes::tem_padrao(s, *i));
        if volta && t.name != INICIO && let Some(ultima) = t.sections.last_mut() {
            ultima.items.push(Item::Favela(Nosso::Padrao));
        }
    }
    let casa = inicio_da_aba(s, &tabs);
    if let Some(t) = tabs.iter_mut().find(|t| t.name == INICIO) {
        t.sections = casa;
    }
    tabs.retain(|t| !t.sections.is_empty());
    if let Some(words) = &s.menu.look.search {
        let items = achados(s, words, &tabs);
        tabs.push(Tab { name: SEARCH, sections: vec![Section { title: RESULTS, items }] });
    }
    tabs
}

/// The home tab, as the FAVELA menu always had it: the picture's preset, the ways in, the small window of mods, the mark, the search and the way
/// out; then the favourites, what the player changed, what players change most, and what is done with all of it.
fn inicio_da_aba(s: &State, tabs: &[Tab]) -> Vec<Section> {
    let todos: Vec<Item> = tabs.iter().filter(|t| t.name != INICIO).flat_map(rows).collect();
    let das_mais = DO_INICIO.iter().filter_map(|chave| match chave.strip_prefix('+') {
        Some(chave) => extra::start(chave).map(Item::Start),
        None => s.opts.iter().position(|o| o.def.key == *chave).map(Item::Opt),
    });
    let mais: Vec<Item> = das_mais.filter(|i| todos.contains(i)).collect();
    let favoritos: Vec<Item> = super::acoes::favoritos(s).into_iter().filter(|i| !mais.contains(i) && !super::acoes::e_mod(*i)).collect();
    // (In the order of the tabs. One changed since the menu is there stays, also back at its default: a row does not go from under the cursor.)
    let recentes = RECENT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let de_fora = fora::linhas();
    let fora_do_padrao = |i: &Item| match *i {
        Item::Opt(o) => s.opts[o].env.is_none() && s.opts[o].wanted.is_some(),
        Item::Favela(Nosso::Fora(n)) => de_fora.iter().any(|(m, _, l)| *m == n && l.valores.len() > 1 && l.padrao.is_some_and(|p| p != l.agora)),
        Item::Favela(q @ Nosso::Ajuste(_)) => super::acoes::valores(q).is_some_and(|(_, em)| em != 0),
        // (A whole preset is no option of its own.)
        Item::Start(i) if !crate::panels::f1::picture::is_preset(i) && extra::STARTS[i].key != "graphics_preset" => extra::changed(s, i),
        _ => false,
    };
    let entrada = |chave: &str| de_fora.iter().find(|(.., l)| l.chave == chave).map(|l| Item::Favela(Nosso::Fora(l.0)));
    let (janelinha, marcar) = (entrada(super::pintura::JANELINHA), entrada(super::pintura::MARCAR));
    let mut mudados: Vec<Item> = Vec::new();
    for item in todos.iter().filter(|i| recentes.contains(i) || fora_do_padrao(i)) {
        if !mudados.contains(item) && !mais.contains(item) && !favoritos.contains(item) && Some(*item) != janelinha && Some(*item) != marcar {
            mudados.push(*item);
        }
    }
    let predefinicao = extra::start("picture_preset").map(Item::Start).filter(|i| todos.contains(i));
    let entradas = predefinicao
        .into_iter()
        .chain([Item::Favela(Nosso::Aba("menu.tab.my_pad")), Item::Favela(Nosso::Aba(MODS))])
        .chain(janelinha)
        .chain(marcar)
        .chain([Item::Favela(Nosso::Busca), Item::SaveQuit])
        .collect();
    let secao = |title: &'static str, items: Vec<Item>| Section { title, items };
    let mut casa = vec![
        // (These have no heading: `look::view`.)
        secao(INICIO, entradas),
        secao(FAVORITOS, favoritos),
        secao("favela.section.changed", mudados),
        secao("look.section.quick", mais),
        secao("look.section.actions", vec![Item::Restart("look.save_restart"), Item::Close]),
    ];
    casa.retain(|s| !s.items.is_empty());
    casa
}

/// Every row whose name, or whose section's, has all the words typed, once; the mods that are in a row of several too.
fn achados(s: &State, words: &str, tabs: &[Tab]) -> Vec<Item> {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let mut found: Vec<Item> = Vec::new();
    for t_ in tabs.iter().filter(|t| t.name != INICIO) {
        for section in &t_.sections {
            for &item in &section.items {
                if !matches!(item, Item::Favela(Nosso::Padrao))
                    && !found.contains(&item)
                    && named(&words, || format!("{} {} {}", label_of(s, item), t_section(section.title), t(t_.name)))
                {
                    found.push(item);
                }
            }
        }
    }
    for i in (0..crate::panels::f1::base::trainer::ACTIONS.len()).filter(|&i| !crate::panels::f1::base::trainer::in_group(i)) {
        let item = Item::Trainer(i);
        if !found.contains(&item) && named(&words, || format!("{} {}", mods::label(i), hotkey_shown(i, false))) {
            found.push(item);
        }
    }
    // (The mods of people and vehicles by the keys of their shortcut.)
    for item in fora::mods().into_iter().map(|(n, _)| Item::Favela(Nosso::Fora(n))) {
        if !found.contains(&item) && let Some(i) = super::acoes::atalho_de(item) && named(&words, || format!("{} {}", mods::label(i), hotkey_shown(i, false))) {
            found.push(item);
        }
    }
    found
}
