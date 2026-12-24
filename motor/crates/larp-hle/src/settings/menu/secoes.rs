//! FAVELA (22/12/2026): the options' tabs in sections, on from the factory
//! (the owner's word, 22/12); `LARP_F10_SECOES=0` has the plain lists of
//! before.
//!
//! With them, a tab of options has its lines under short headings, in the
//! order of [`SECTIONS`]; an option that does nothing with the others as
//! they are is drawn quiet and says why ([`idle`]); a change that waits for
//! the game to be opened again says so on the line itself ([`finish`]); an
//! option nothing in the title reads is left out unless the player's file
//! has it ([`NO_READER`]); and a section, or the whole tab, goes back to the
//! default at once, asked twice and with a way back ([`press`]).
//!
//! Only the menu: no option's key, value or default is another one here, and
//! the file is written as before.
//!
//! The headings inside a tab and the quiet dependent lines are an idea seen
//! in vodka 0.9.0's menu (GPL-3.0, `CREDITOS.md`); none of its code or texts
//! is here.

use super::*;
use larp_core::i18n::{format, text};

/// The sections, unless `LARP_F10_SECOES=0`.
pub(super) fn asked() -> bool {
    asked_of(std::env::var("LARP_F10_SECOES").ok().as_deref())
}

/// Off only by a word that says so: not set, or anything else, on.
fn asked_of(said: Option<&str>) -> bool {
    !said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Lines of one tab under one heading.
pub(super) struct Section {
    /// The tab's name in [`TABS`] (read by the tests: every option is on it).
    #[cfg_attr(not(test), allow(dead_code))]
    pub tab: &'static str,
    /// The heading, a key of the locales.
    pub title: &'static str,
    /// The heading says what the labels begin with ("Field of view: ..."):
    /// under it only what comes after the colon is written.
    pub short: bool,
    pub keys: &'static [&'static str],
}

const fn section(tab: &'static str, title: &'static str, keys: &'static [&'static str]) -> Section {
    Section { tab, title, short: false, keys }
}

/// Every option, once, in the menu's order (a test keeps it with `SETTINGS`
/// and [`tab_of`]). An option not here yet goes under "Outras", last.
pub(super) const SECTIONS: &[Section] = &[
    // Mecânicas
    section("menu.tab.mechanics", "menu.section.camera", &["first_person", "vehicle_auto_center", "no_letterbox"]),
    Section {
        short: true,
        ..section("menu.tab.mechanics", "menu.section.fov", &["fov_third_on_foot", "fov_third_vehicle", "fov_first_on_foot", "fov_first_vehicle"])
    },
    // DLSS, FSR e XeSS
    section(
        "menu.tab.nvidia",
        "menu.section.upscaling",
        &["upscaler", "upscaler_mode", "upscaler_sharpening", "exp_sharpener_cas", "ray_reconstruction", "dlss5"],
    ),
    section(
        "menu.tab.nvidia",
        "menu.section.frame_generation",
        &["frame_generation", "frame_generation_target", "frame_generator", "frame_generation_backend"],
    ),
    section("menu.tab.nvidia", "menu.section.latency", &["reflex", "reflex_sleep_limit", "frame_warp", "anti_lag", "anti_lag_max_fps", "xell"]),
    // Imagem (after the preset's rows)
    section("menu.tab.image", "menu.section.brightness", &["exposure", "gamma"]),
    section(
        "menu.tab.image",
        "menu.section.camera_effects",
        &[
            "motion_blur",
            "motion_blur_scale",
            "motion_blur_limit",
            "depth_of_field",
            "vignette",
            "aim_vignette",
            "dark_edges",
            "heat_haze",
            "lens_flares_screen_res_div_exponent",
        ],
    ),
    section("menu.tab.image", "menu.section.title_picture", &["scaling_mode", "taa", "map_msaa", "timecycle_quality"]),
    // Luz e sombras
    section(
        "menu.tab.light",
        "menu.section.light",
        &["ambient_light", "global_illumination_quality", "lighting_quality", "subsurface_scatter_quality", "alpha_transmission"],
    ),
    section("menu.tab.light", "menu.section.reflections", &["reflection_quality", "exp_full_reflections", "mirror_quality", "ssro_sample_count"]),
    section(
        "menu.tab.light",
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
    // Geometria
    section("menu.tab.geometry", "menu.section.streets", &["crowd_density", "traffic_density"]),
    section("menu.tab.geometry", "menu.section.distance", &["draw_scale", "lod_scale", "grass_lod", "small_cull_threshold", "imposter_quality"]),
    section(
        "menu.tab.geometry",
        "menu.section.surfaces",
        &["tessellation", "pom_quality", "decal_quality", "tree_quality", "tree_tessellation_enabled"],
    ),
    section(
        "menu.tab.geometry",
        "menu.section.people_vehicles",
        &["hair_simulation_quality", "hair_gpu_memory_budget", "fur_display_quality", "damage_models_enabled", "vehicle_lod_bias", "vehicle_hd_count"],
    ),
    // Texturas
    section(
        "menu.tab.textures",
        "menu.section.video_memory",
        &[
            "texture_detail",
            "vram_trim",
            "texture_streaming_quality",
            "max_tex_upgrades_per_frame",
            "manual_mip_bias",
            "exp_secondary_mip_bias",
            "exp_aniso_16",
            "decoration_resolution_shift",
        ],
    ),
    section(
        "menu.tab.textures",
        "menu.section.texture_limit",
        &["ped_max_texture_quality", "ped_prop_max_texture_quality", "vehicle_max_texture_quality", "weapon_max_texture_quality"],
    ),
    Section {
        short: true,
        ..section(
            "menu.tab.textures",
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
        )
    },
    // Água e efeitos
    section(
        "menu.tab.water",
        "menu.section.water",
        &["water_quality", "water_lighting_quality", "water_simulation_quality", "water_surface_wave_sim_quality", "water_tessellation_quality"],
    ),
    section("menu.tab.water", "menu.section.water_reflections", &["water_reflection_ssr", "water_reflection_res_x", "water_reflection_res_y"]),
    section(
        "menu.tab.water",
        "menu.section.fog_particles",
        &["volumetrics_quality", "volumetrics_lighting_quality", "volumetrics_raymarch_resolution_unclamped", "particle_quality", "deepsurface_quality", "rain_fix"],
    ),
    // Ray tracing
    section("menu.tab.ray_tracing", "menu.section.rays", &["host_rt", "bvh_quality"]),
    section(
        "menu.tab.ray_tracing",
        "menu.section.ray_shadows",
        &["rt_directional_shadows", "rt_dynamic_shadows", "rt_local_shadows", "rt_lod_light_shadows"],
    ),
    // Desempenho
    section("menu.tab.speed", "menu.section.console_frames", &["console", "frame_rate", "exp_frame_pacing", "sync_interval"]),
    section(
        "menu.tab.speed",
        "menu.section.processor_card",
        &["prep_cpu_limit", "async_compute_enabled", "transfer_queues_enabled", "vrs_enabled"],
    ),
    // Tela e FPS
    section("menu.tab.screen", "menu.section.screen", &["screen_shape", "resolution", "hud_placement", "display_mode", "language"]),
    section("menu.tab.screen", "menu.section.hdr", &["hdr", "hdr_max_nits", "hdr_paper_white"]),
    section("menu.tab.screen", "menu.section.counter", &["fps_counter", "overlay_position", "overlay_size", "overlay_opacity", "overlay_graph"]),
    // Experimentos (the same two kinds as the launcher's page)
    section("menu.tab.experiments", "menu.section.fixes", &["exp_d16_bias", "exp_dlss_recovery", "exp_dlss_mask_check", "exp_hdr_linear_ui", "exp_hdr_metadata"]),
    section(
        "menu.tab.experiments",
        "menu.section.measuring",
        &[
            "exp_inline_shifts",
            "exp_legacy_denom_floor",
            "exp_discard_zero",
            "exp_fast_commit",
            "exp_mesh_counts",
            "exp_fp16_safe",
            "exp_wait_merge",
            "exp_ps_helper_exit",
            "exp_fold_cache",
            "exp_legacy_kpos",
        ],
    ),
    section(
        "menu.tab.experiments",
        "menu.section.compare",
        &[
            "exp_pc_rules_off",
            "exp_list_word_root_off",
            "exp_rq_branch",
            "exp_tlas_fast_trace_off",
            "exp_clzero_shared_off",
            "exp_blas_static_fast_trace_off",
            "exp_blas_tlas_barrier_off",
            "exp_fp16_off",
        ],
    ),
];

/// The options of the title's no reader was found of (`SETTINGS` says so on
/// each): shown only where the player's file has a value of theirs, so that
/// it can be seen and put back. The file keeps them as before. (With the
/// sections off too: a line that does nothing helps nobody.)
pub(super) const NO_READER: [&str; 4] = ["desired_fps", "graphics_quality_preset", "sharpen_intensity", "texture_quality"];

/// "Outras" (an option in no section yet) and the ones with no reader, after every section.
const OTHER: usize = SECTIONS.len();
const UNREAD: usize = OTHER + 1;

/// The section of option `key` and its place there.
fn place_of(key: &str) -> (usize, usize) {
    if NO_READER.contains(&key) {
        return (UNREAD, 0);
    }
    SECTIONS
        .iter()
        .enumerate()
        .find_map(|(n, s)| s.keys.iter().position(|k| *k == key).map(|at| (n, at)))
        .unwrap_or((OTHER, 0))
}

fn title(section: usize) -> &'static str {
    match SECTIONS.get(section) {
        Some(s) => s.title,
        None if section == UNREAD => "menu.section.no_reader",
        None => "menu.section.other",
    }
}

/// Whether option `o` is left out of the tabs and of the search.
pub(super) fn left_out(s: &State, o: usize) -> bool {
    let opt = &s.opts[o];
    NO_READER.contains(&opt.def.key) && opt.wanted.is_none() && opt.env.is_none() && !s.menu.unread_shown.contains(&opt.def.key)
}

/// Before the press `act` acts: the lines of options nothing reads that are on the screen stay until
/// the menu closes (one put back to its default would vanish under the cursor, and the next press
/// would change another option), and going anywhere else takes back what a first X or A asked.
pub(super) fn before(s: &mut State, act: u32) {
    for key in NO_READER {
        if !s.menu.unread_shown.contains(&key) && s.opts.iter().any(|o| o.def.key == key && (o.wanted.is_some() || o.env.is_some())) {
            s.menu.unread_shown.push(key);
        }
    }
    if act & !(DEFAULT | CONFIRM) != 0 && matches!(s.menu.back, Back::Armed { .. }) {
        s.menu.back = Back::Idle;
    }
}

/// `list`, a tab's options, in the sections' order.
pub(super) fn sorted(s: &State, mut list: Vec<usize>) -> Vec<usize> {
    list.sort_by_key(|&o| place_of(s.opts[o].def.key));
    list
}

/// A line of a tab of options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TabRow {
    /// One of the graphics preset's (Imagem), by its place.
    Preset(usize),
    /// A section's name; never chosen.
    Heading(usize),
    /// An option, by its place in the state's.
    Setting(usize),
    /// "Voltar esta aba ao padrão".
    Reset,
}

/// The lines of tab `tab`, in order.
pub(super) fn rows(s: &State, tab: usize) -> Vec<TabRow> {
    let mut rows: Vec<TabRow> = (0..preset_rows(tab)).map(TabRow::Preset).collect();
    let mut last = None;
    for o in on_tab(s, tab) {
        let of = place_of(s.opts[o].def.key).0;
        if s.menu.sections && last != Some(of) {
            rows.push(TabRow::Heading(of));
            last = Some(of);
        }
        rows.push(TabRow::Setting(o));
    }
    if s.menu.sections && !rows.is_empty() {
        rows.push(TabRow::Reset);
    }
    rows
}

/// The line the cursor `at` is on: never a heading (the one below it).
pub(super) fn chosen(rows: &[TabRow], at: usize) -> usize {
    let at = at.min(rows.len().saturating_sub(1));
    (at..rows.len()).chain(0..at).find(|&n| !matches!(rows[n], TabRow::Heading(_))).unwrap_or(0)
}

/// The line after `at` (`down`) or before it, round, over the headings.
pub(super) fn beside(rows: &[TabRow], at: usize, down: bool) -> usize {
    let n = rows.len();
    let step = if down { 1 } else { n - 1 };
    let mut to = (at + step) % n;
    while to != at && matches!(rows[to], TabRow::Heading(_)) {
        to = (to + step) % n;
    }
    to
}

/// What the cursor is on, on a tab of options.
pub(super) fn row_at(s: &State) -> Option<TabRow> {
    let tab = s.menu.tab;
    let rows = rows(s, tab);
    rows.get(chosen(&rows, s.menu.cursor[tab])).copied()
}

/// The label under a heading that already says its beginning.
fn after_colon(label: &str) -> Option<String> {
    let rest = label.split_once(": ")?.1;
    let mut letters = rest.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

/// The lines of tab `tab` as the screen has them, and the chosen one.
pub(super) fn lines(s: &State, tab: usize) -> (Vec<Line>, usize) {
    let rows = rows(s, tab);
    let at = chosen(&rows, s.menu.cursor[tab]);
    let lines = rows
        .iter()
        .enumerate()
        .map(|(n, row)| {
            let edit = s.menu.edit.filter(|_| n == at);
            match *row {
                TabRow::Preset(0) => preset_line(s, edit),
                // (The rays' switch is the option's own line.)
                TabRow::Preset(1) => match s.opts.iter().position(|o| o.def.key == larp_game::settings::HOST_RT_KEY) {
                    Some(o) => line(s, o, edit),
                    None => Line { header: true, ..Default::default() },
                },
                TabRow::Preset(_) => mine_line(s),
                TabRow::Heading(of) => heading(s, tab, of),
                TabRow::Setting(o) => {
                    let mut l = line(s, o, edit);
                    let short = s.menu.sections && SECTIONS.get(place_of(s.opts[o].def.key).0).is_some_and(|x| x.short);
                    if let Some(rest) = short.then(|| after_colon(&l.label)).flatten() {
                        l.label = rest;
                    }
                    l
                }
                TabRow::Reset => reset_line(s, tab),
            }
        })
        .collect();
    (lines, at)
}

fn heading(s: &State, tab: usize, of: usize) -> Line {
    let name = text(title(of));
    let n = changed(s, What::Section { tab, of }).len();
    Line {
        label: if n == 0 { name.to_owned() } else { format("menu.section.changed", &[&name, &n]) },
        header: true,
        ..Default::default()
    }
}

fn reset_line(s: &State, tab: usize) -> Line {
    let n = changed(s, What::Tab(tab)).len();
    Line {
        label: text("menu.reset.label").to_owned(),
        value: if n == 0 { text("menu.reset.none").to_owned() } else { format("menu.reset.count", &[&n]) },
        about: text("menu.reset.about").to_owned(),
        dim: n == 0,
        ..Default::default()
    }
}

// ---- an option that does nothing as things are, and what waits ----

/// The file's word of option `key` now: the environment's, the player's, or
/// its default's (the title's own value, where it is known).
fn word(s: &State, key: &str) -> Option<String> {
    let opt = s.opts.iter().find(|o| o.def.key == key)?;
    if let Some((text, value)) = &opt.env {
        // (A variable's number or other name for a choice (`0`, `dyn`, `rt-cores`) by the choice's word.)
        let choice = opt.def.choices.iter().find(|c| c.value == *value);
        return Some(choice.map_or_else(|| text.trim().to_ascii_lowercase(), |c| c.text.to_owned()));
    }
    if let Some(i) = opt.wanted {
        return Some(opt.def.choices[i].text.to_owned());
    }
    if let Some(ours) = opt.def.target.layer_default() {
        return Some(ours.to_ascii_lowercase());
    }
    let title = opt.title?;
    opt.def.choices.iter().find(|c| c.value == title).map(|c| c.text.to_owned())
}

/// What the engine says of this run where the menu's words are not enough;
/// `None`: by the words.
#[derive(Debug, Clone, Copy, Default)]
struct Run {
    /// The upscaler that answers (`dlss::asked_kind`): the default is FSR, or
    /// none, on a card with no DLSS, and one asked for that is not there gives
    /// way to another.
    upscaler: Option<u32>,
    /// Intel's swap chain presents (`xefg::live`): asked for, it waits for a
    /// start, and without Intel's libraries another generates.
    xess: Option<bool>,
    /// HDR by the variable, which the launcher sets (`hdr::variable`).
    hdr: Option<bool>,
    /// A session with other players (`rainfix::online`).
    online: bool,
}

/// Why option `o` does nothing with the others as they are, or stays where
/// it is whatever is chosen (a key of the locales); `None`: it acts. Told
/// from what is chosen in the menu and what the engine says of the run.
pub(super) fn idle(s: &State, o: usize) -> Option<&'static str> {
    let run = Run {
        upscaler: s.live.then(larp_gpu::dlss::asked_kind),
        xess: s.live.then(larp_gpu::xefg::live),
        hdr: larp_gpu::hdr::variable(),
        online: crate::rainfix::online(),
    };
    idle_with(s, o, run)
}

fn idle_with(s: &State, o: usize, run: Run) -> Option<&'static str> {
    use larp_gpu::dlss::{DLSS, FSR, OWN, XESS};
    let is = |key: &str, words: &[&str]| word(s, key).is_some_and(|w| words.contains(&w.as_str()));
    let off = |key: &str| is(key, &["off"]);
    let upscaler = run.upscaler.unwrap_or_else(|| match word(s, "upscaler").as_deref() {
        Some("off") => OWN,
        Some("fsr") => FSR,
        Some("xess") => XESS,
        _ => DLSS,
    });
    let upscaled = upscaler != OWN;
    let dlss = upscaler == DLSS;
    let no_sharpness = is("upscaler_sharpening", &["off", "0", "0.0"]);
    // (The generator XeSS asks for the backend too: `xefg::backend_asked`.)
    let xess_asked = run.xess == Some(true) || is("frame_generation_backend", &["xess"]) || is("frame_generator", &["xess"]);
    let xess_runs = run.xess.unwrap_or(xess_asked);
    let hdr = run.hdr.unwrap_or_else(|| is("hdr", &["on"]));
    let why = |idle: bool, key: &'static str| idle.then_some(key);
    match s.opts[o].def.key {
        key if NO_READER.contains(&key) => Some("menu.idle.no_reader"),
        "upscaler_sharpening" => why(!upscaled, "menu.idle.upscaler"),
        "ray_reconstruction" | "dlss5" | "exp_dlss_recovery" => why(!dlss, "menu.idle.dlss"),
        "exp_dlss_mask_check" => why(!dlss || off("ray_reconstruction"), "menu.idle.ray_reconstruction"),
        "exp_sharpener_cas" if upscaler == FSR => Some("menu.idle.fsr_sharpens"),
        "exp_sharpener_cas" => why(!upscaled || no_sharpness, "menu.idle.sharpness"),
        "frame_generation" => why(!upscaled, "menu.idle.upscaler"),
        "exp_frame_pacing" if !off("frame_generation") => Some("menu.idle.no_frame_generation"),
        "exp_secondary_mip_bias" => why(!upscaled, "menu.idle.upscaler"),
        "exp_full_reflections" => why(off("host_rt"), "menu.idle.rays"),
        "frame_generation_target" => why(!is("frame_generation", &["dynamic", "dynamic_nvidia"]), "menu.idle.dynamic"),
        // (Intel's swap chain presents with nothing generated too.)
        "frame_generator" | "frame_generation_backend" => why(off("frame_generation") && !xess_asked, "menu.idle.frame_generation"),
        "reflex" | "anti_lag" | "reflex_sleep_limit" | "anti_lag_max_fps" if xess_runs => Some("menu.idle.xess_latency"),
        // (Streamline's frame generation turns Reflex on by itself.)
        "reflex_sleep_limit" => why(off("reflex") && off("frame_generation"), "menu.idle.reflex"),
        "frame_warp" if !off("frame_generation") => Some("menu.idle.no_frame_generation"),
        "frame_warp" => why(off("reflex"), "menu.idle.reflex"),
        "xell" => why(!xess_asked, "menu.idle.xess_frames"),
        "anti_lag_max_fps" => why(off("anti_lag"), "menu.idle.anti_lag"),
        "motion_blur_scale" | "motion_blur_limit" => why(off("motion_blur"), "menu.idle.motion_blur"),
        // (Not `taa`: a value the player chose is sent with an upscaler too, `effective_block_value`.)
        "scaling_mode" => why(upscaled, "menu.idle.not_upscaled"),
        "rain_fix" => why(run.online, "status.rain_online"),
        "sync_interval" => Some("menu.idle.sync_interval"),
        // (Only a shape known not to be wider than 16:9: the HUD is in its middle already.)
        "hud_placement" => {
            use larp_game::settings::Shape::{Ultra21x9, Ultra32x9};
            why(formato::shown(s).is_some_and(|shape| !matches!(shape, Ultra21x9 | Ultra32x9)), "menu.idle.wide_only")
        }
        key if key == larp_game::settings::GI_QUALITY_KEY => {
            let opt = &s.opts[o];
            let asked = opt.env.as_ref().map(|e| e.1).or_else(|| opt.wanted.map(|i| opt.def.choices[i].value));
            why(super::super::gi_held_elsewhere(opt.def, asked), "status.gi_ultra_held")
        }
        // (FAVELA 23/12: only while its hold with the rays stands, `rays_too_held`)
        "rt_local_shadows" if !off("host_rt") && super::super::rays_too_held() => Some("menu.idle.held_low"),
        key if key.starts_with("rt_") || key == "bvh_quality" => why(off("host_rt"), "menu.idle.rays"),
        "hdr_max_nits" | "hdr_paper_white" | "exp_hdr_linear_ui" | "exp_hdr_metadata" => why(!hdr, "menu.idle.hdr"),
        "overlay_position" | "overlay_size" => why(off("fps_counter"), "menu.idle.counter"),
        "overlay_opacity" => why(is("fps_counter", &["off", "simple"]), "menu.idle.counter_detailed"),
        "overlay_graph" => why(!is("fps_counter", &["full"]), "menu.idle.counter_full"),
        _ => None,
    }
}

/// What the sections add to an option's line: quiet and why, and the word
/// beside its name when the change needs the game opened again.
pub(super) fn finish(s: &State, o: usize, l: &mut Line) {
    if !s.menu.sections {
        return;
    }
    let opt = &s.opts[o];
    if opt.env.is_some() {
        // (Its seal says which variable has it.)
        l.dim = true;
        return;
    }
    if let Some(why) = idle(s, o) {
        l.dim = true;
        l.ladder = None;
        // (Nobody reads it, with the title's hooks or without: that is said before anything else.)
        if l.status.is_empty() || NO_READER.contains(&opt.def.key) {
            l.status = text(why).to_owned();
        }
    }
    if matches!(opt.when(s.live), When::Start(_)) {
        if opt.wanted != opt.running {
            l.place = text("menu.tag.waits").to_owned();
        } else if tab_of(opt.def.key) != EXPERIMENTS_TAB {
            // (All of the experiments do: their tab's lines need no such word each.)
            l.place = text("menu.tag.restart").to_owned();
        }
    }
}

/// Whether left and right stop on pick `to` of option `o`: the rays traced
/// inside the shaders ("emulado") are over (06/12: they find nothing to
/// trace) and are only shown where the file still has them. With the sections
/// off too.
pub(super) fn offered(s: &State, o: usize, to: usize) -> bool {
    let opt = &s.opts[o];
    let emulated = |p: Pick| p.is_some_and(|i| opt.def.choices[i].text == "emulated");
    opt.def.target != Target::HostRt || !emulated(pick(to)) || emulated(opt.wanted)
}

// ---- a section, or a tab, back to its default ----

/// Never put back with the others: the menu's language, and the console
/// (it takes the whole graphics preset along).
const KEPT: [&str; 2] = ["language", "console"];

/// What goes back to its default together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Section { tab: usize, of: usize },
    Tab(usize),
}

/// A line of the file, and what it said.
type Said = (&'static str, &'static str);

/// Where the way back stands: asked once, or done and still undoable. `line`:
/// the option X was pressed on (another line asks anew); `own`: what that line
/// said before its own X; `lines`: what each said, and its pick since.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) enum Back {
    #[default]
    Idle,
    Armed { what: What, line: Option<usize>, until: Instant, own: Option<Said> },
    Done { what: What, line: Option<usize>, until: Instant, lines: Vec<(Said, Pick)> },
}

/// What option `key` is at now.
fn wanted(s: &State, key: &str) -> Pick {
    s.opts.iter().find(|o| o.def.key == key).and_then(|o| o.wanted)
}

/// The options of `what` the player changed and the menu can put back.
fn changed(s: &State, what: What) -> Vec<usize> {
    let (tab, of) = match what {
        What::Section { tab, of } => (tab, Some(of)),
        What::Tab(tab) => (tab, None),
    };
    on_tab(s, tab)
        .into_iter()
        .filter(|&o| {
            let opt = &s.opts[o];
            opt.wanted.is_some() && opt.env.is_none() && !KEPT.contains(&opt.def.key) && of.is_none_or(|of| place_of(opt.def.key).0 == of)
        })
        .collect()
}

/// X on an option already put back to its default by it (`was`: what it had
/// until just now): once more puts its section back too, if anything there is
/// changed.
pub(super) fn after_default(s: &mut State, o: usize, was: Pick, now: Instant) {
    let was_changed = was.is_some();
    if !s.menu.sections || (row_at(s) != Some(TabRow::Setting(o)) && !was_changed) {
        return;
    }
    let tab = s.menu.tab;
    if tab != tab_of(s.opts[o].def.key) {
        return;
    }
    let what = What::Section { tab, of: place_of(s.opts[o].def.key).0 };
    if was_changed {
        // (Its own change said something, or it was the only one: nothing to ask.)
        s.menu.back = Back::Idle;
        if s.menu.note.is_some() || changed(s, what).is_empty() {
            return;
        }
    }
    press(s, what, Some(o), now);
    if let Back::Armed { own, .. } = &mut s.menu.back {
        let def = s.opts[o].def;
        *own = was.map(|i| (def.key, def.choices[i].text));
    }
}

/// One press to put `what` back at `now`: the first asks (within
/// [`ALL_OFF_ARMED`]), the second does it in one writing of the file, a
/// third within [`ALL_OFF_UNDO`] brings the values back.
pub(super) fn press(s: &mut State, what: What, line: Option<usize>, now: Instant) {
    let name = match what {
        What::Section { of, .. } => text(title(of)),
        What::Tab(tab) => TABS.get(tab).map_or("", |t| text(t.0)),
    };
    match std::mem::take(&mut s.menu.back) {
        Back::Done { what: w, line: l, until, lines } if w == what && l == line && now < until => {
            // (One changed since, here, by F9 or by the launcher, keeps what it has now.)
            let lines: Vec<Said> = lines.into_iter().filter(|((key, _), since)| wanted(s, key) == *since).map(|(said, _)| said).collect();
            let n = lines.len();
            super::super::api::set_lines(s, lines, "menu: the lines put back to default have their values again");
            s.menu.note = Some(format("menu.reset.undone", &[&n]));
        }
        Back::Armed { what: w, line: l, until, own } if w == what && l == line && now < until => {
            let lines: Vec<Said> =
                changed(s, what).into_iter().filter_map(|o| s.opts[o].wanted.map(|i| (s.opts[o].def.key, s.opts[o].def.choices[i].text))).collect();
            super::super::api::set_lines(s, lines.iter().map(|(key, _)| (*key, "default")), "menu: a section or tab back to its default");
            s.menu.note = Some(format("menu.reset.done", &[&name, &lines.len()]));
            let lines = own.into_iter().chain(lines).map(|said| (said, wanted(s, said.0))).collect();
            s.menu.back = Back::Done { what, line, until: now + ALL_OFF_UNDO, lines };
        }
        _ => match changed(s, what).len() {
            0 => s.menu.note = Some(format("menu.reset.nothing", &[&name])),
            n => {
                s.menu.note = Some(format(if line.is_some() { "menu.reset.ask" } else { "menu.reset.ask_tab" }, &[&name, &n]));
                s.menu.back = Back::Armed { what, line, until: now + ALL_OFF_ARMED, own: None };
            }
        },
    }
}

#[cfg(test)]
mod tests;
