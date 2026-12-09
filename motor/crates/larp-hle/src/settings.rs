//! The layer's settings for the title (`larp_game::settings`): the
//! settings file beside the saves, the values it gives put into the
//! title's settings blocks at the title's own points, and the menu over
//! the game that changes them (F10, [`input`]).
//!
//! How a value reaches the title: at the entry of every
//! `frame_settings_mgr_apply` ([`applying`]), the block the title is about
//! to make current gets every value of ours, so the boot apply has them
//! before anything reads them. What this run puts in is fixed at the start
//! for an option that takes effect at the next start. An option that takes
//! effect while the title runs is changed the way the title's menu pages
//! change a setting: at the entry of the condition of the settings
//! manager's update ([`asking`]), which the title asks every frame, a copy
//! of the current block with the new value goes to the manager's set. The set keeps it as
//! pending, which the update then commits through the apply, or, for a
//! field of the title's restart list, as restart-pending with a frame
//! reset asked for, which the render thread commits at its next frame
//! boundary before it makes the renderer's resources again
//! (`larp_game::settings::When::Reset`).

mod adopt;
mod file;
mod menu;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use larp_game::hooks::SettingsManager;
use larp_game::settings::{BLOCK_SIZE, Kind, SETTINGS, Setting, Target, When, size, size_of};

pub use menu::{BACK, CONFIRM, DEFAULT, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESTART, RIGHT, TOGGLE, UP, input, is_open};

/// An option's value: one of its choices, or `None`, the title's own (the
/// layer's, for one of the layer's options).
type Pick = Option<usize>;

struct Opt {
    def: &'static Setting,
    /// The file's value.
    wanted: Pick,
    /// What this run puts into the title: the file's value at the start for
    /// an option that takes effect at the next start, the last one given to
    /// the title for one that takes effect at once.
    running: Pick,
    /// A change of an option that takes effect at once, waiting for the
    /// manager's next update.
    queued: Option<Pick>,
    /// The title's own value as its blocks carry it where ours is not in
    /// them (read at its first apply for every option).
    title: Option<f64>,
    /// The environment's value, when a variable fixes the option: its text
    /// and the number.
    env: Option<(String, f64)>,
}

impl Opt {
    /// The number this run writes, if any.
    fn written(&self) -> Option<f64> {
        self.env
            .as_ref()
            .map(|e| e.1)
            .or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    /// When a change takes effect in this run. One of the layer's own
    /// options does not go through the title's settings manager.
    fn when(&self, live: bool) -> When {
        match self.def.when {
            When::Now | When::Reset if !live && self.def.target.in_block() => {
                When::Start("no hook of the condition of the settings manager's update")
            }
            When::Reset if matches!(self.def.target, Target::Upscaler | Target::UpscalerScale) && !larp_gpu::dlss::live() => {
                When::Start("neither DLSS nor FSR is there, or no hook of the title's frame reset")
            }
            w => w,
        }
    }

    fn text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => self.def.choices[i].text.to_owned(),
            None if let Some(ours) = self.def.target.layer_default() => format!("default ({ours})"),
            None if self.def.key == "taa" && larp_gpu::dlss::external_active() && !keep_game_taa() => {
                "default (0)".to_owned()
            }
            None => match self.title {
                Some(v) => format!("title ({})", self.number(v)),
                None => "title".to_owned(),
            },
        }
    }

    /// Display text for the F10 overlay menu (localised, unlike [`Self::text`]).
    fn display_text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => display_choice(self.def.target, self.def.choices[i].text),
            None if let Some(ours) = self.def.target.layer_default() => {
                let default_word = larp_core::i18n::text("menu.value.default");
                let ours_label = match self.def.target {
                    Target::Upscaler | Target::FrameGenerator => {
                        larp_core::i18n::text("menu.default.dlss_or_fsr").to_owned()
                    }
                    _ => display_choice(self.def.target, ours),
                };
                format!("{default_word} ({ours_label})")
            }
            None if self.def.key == "taa" && larp_gpu::dlss::external_active() && !keep_game_taa() => {
                format!("{} (0)", larp_core::i18n::text("menu.value.default"))
            }
            None => {
                let title_word = larp_core::i18n::text("menu.value.title");
                match self.title {
                    Some(v) => format!("{title_word} ({})", self.number(v)),
                    None => title_word.to_owned(),
                }
            }
        }
    }

    /// A number as its choice's text if one has it.
    fn number(&self, v: f64) -> String {
        if let Some(c) = self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
            return c.text.to_owned();
        }
        if let Target::OutputSize { .. } = self.def.target {
            let (w, h) = size_of(v);
            return format!("{w}x{h}");
        }
        let t = format!("{v:.3}");
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

struct State {
    path: PathBuf,
    file: file::File,
    opts: Vec<Opt>,
    menu: menu::Menu,
    /// The title's settings manager as the hooks found it, and whether its
    /// update is hooked (changes at once).
    manager: Option<&'static SettingsManager>,
    live: bool,
    /// The title's first apply was seen.
    applied: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// A change waits for the manager's update: the one thing the update's
/// hook reads while none does.
static QUEUED: AtomicBool = AtomicBool::new(false);
/// Opt-in (`LARP_KEEP_GAME_TAA=1`) to keep the title's own TAA pass enabled
/// when DLSS, FSR, or DittoSR is active instead of bypassing it.
fn keep_game_taa() -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    *KEEP.get_or_init(|| {
        std::env::var("LARP_KEEP_GAME_TAA").is_ok_and(|v| {
            let trimmed = v.trim();
            trimmed == "1"
                || trimmed.eq_ignore_ascii_case("true")
                || trimmed.eq_ignore_ascii_case("on")
                || trimmed.eq_ignore_ascii_case("yes")
        })
    })
}

fn effective_block_value(
    key: &str,
    explicit: Option<f64>,
    external_upscaler_active: bool,
    keep_taa: bool,
) -> Option<f64> {
    if explicit.is_some() {
        return explicit;
    }
    if key == "taa" && external_upscaler_active && !keep_taa {
        return Some(0.0);
    }
    None
}

/// What the title's ray option `s` is held at, whatever the settings file says of it: while
/// the host traces no rays (`rays` false, [`larp_game::settings::HELD_WITHOUT_RAYS`]) and,
/// where its programs do not translate, with them too
/// ([`larp_game::settings::HELD_WITH_RAYS_TOO`], FAVELA).
fn held_ray_option(s: &Setting, rays: bool) -> Option<f64> {
    use larp_game::settings::{HELD_WITH_RAYS_TOO, HELD_WITHOUT_RAYS};
    if rays && !HELD_WITH_RAYS_TOO.contains(&s.key) {
        return None;
    }
    let held = HELD_WITHOUT_RAYS.iter().find(|h| h.0 == s.key)?;
    s.choices.iter().find(|c| c.text == held.1).map(|c| c.value)
}

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The choice of `s` whose text is `value` (any case) or whose number it
/// is; `Some(None)` for `default`, `None` if it is neither.
fn parse(s: &Setting, value: &str) -> Option<Pick> {
    if value.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    // (the ray-tracing cores' choice is written `on`; `rt-cores` names it too)
    let value = if s.target == Target::HostRt && value.trim().eq_ignore_ascii_case("rt-cores") { "on" } else { value };
    if let Some(i) = s
        .choices
        .iter()
        .position(|c| c.text.eq_ignore_ascii_case(value))
    {
        return Some(Some(i));
    }
    let n = value.parse::<f64>().ok()?;
    s.choices
        .iter()
        .position(|c| (c.value - n).abs() < 1e-4)
        .map(Some)
}

/// The environment's value for `s`, if a variable fixes it.
fn env(s: &Setting) -> Option<(String, f64)> {
    let var = s.env?;
    let text = std::env::var(var).ok()?;
    let value = match s.target {
        Target::UpscalerScale => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (0.33..=1.0).contains(v)),
        Target::Field { .. } => text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|r| (1..=1000).contains(r))
            .map(f64::from),
        // One of the option's own values, by its text, or its number; off
        // also leaves the title's upscaler unhooked
        // (`larp_gpu::dlss::wanted`).
        Target::Upscaler | Target::FrameGenerator => match text.trim() {
            "0" if s.target == Target::Upscaler => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // A strength from 0 to 1, or off.
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        Target::Borderless => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::Exposure => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (-2.0..=2.0).contains(v)),
        },
        // A strength, or off.
        Target::Ambient => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=larp_gpu::ambient::STRENGTH_MOST).contains(v)),
        },
        // (`on`, the ray-tracing cores' choice, also by the word `rt-cores`)
        Target::HostRt => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            t if t.eq_ignore_ascii_case("rt-cores") => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // One of the option's own values, by its text.
        Target::Reflex | Target::FpsCounter | Target::Console | Target::NeuralRendering => {
            s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value)
        }
        // The same, or the variable's numbers: 0 none, 1 or 2 one picture
        // to each frame, 3 two, 4 three.
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // One of the title's sizes, by its text (`2560x1440`).
        Target::OutputSize { .. } => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        // The levels down, 0 to 2, or one of the option's own values.
        Target::TextureDetail => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::Language => {
            let trimmed = text.trim();
            if trimmed.eq_ignore_ascii_case("auto") || trimmed.eq_ignore_ascii_case("system") {
                Some(-1.0)
            } else {
                larp_core::i18n::language_tag(trimmed)
                    .and_then(|tag| s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(tag)))
                    .map(|c| c.value)
            }
        }
    };
    match value {
        Some(v) => Some((text.trim().to_owned(), v)),
        None => {
            tracing::warn!("settings: {var}={text} is not a value this option takes, not used");
            None
        }
    }
}

/// Gives the layer the value of one of its own options that takes effect
/// while the title runs (`None`: its default); nothing for the others.
fn ours(target: Target, value: Option<f64>) {
    use larp_gpu::reflex::{self, Mode};
    match target {
        Target::Reflex => reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::FrameGeneration => {
            larp_gpu::dlssfg::ask(value.unwrap_or(0.0) as u32);
        }
        Target::Upscaler => larp_gpu::dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => larp_gpu::dlss::ask_scale(value.unwrap_or(0.5)),
        Target::Sharpening => larp_gpu::sharpen::ask(value.unwrap_or(0.0)),
        Target::Exposure => larp_gpu::planes::ask_exposure(value.unwrap_or(0.0)),
        Target::Ambient => larp_gpu::ambient::ask(value),
        Target::Borderless => larp_gpu::ask_borderless(value.map(|v| v >= 0.5)),
        Target::FrameGenerator => larp_gpu::dlssfg::ask_generator(value.map(|v| v as u32)),
        Target::NeuralRendering => {}
        Target::TextureDetail => larp_gpu::cardmem::ask_texture_drop(value.unwrap_or(0.0) as u32),
        Target::Language => {
            const LANG_TAGS: [&str; 8] = ["en", "de", "fr", "pl", "tr", "zh-CN", "zh-TW", "pt-BR"];
            let tag = match value {
                Some(v) if v >= 0.0 => LANG_TAGS.get(v as usize).copied(),
                _ => None,
            };
            larp_core::i18n::set_language(tag);
        }
        Target::FpsCounter => larp_gpu::overlay::perf::set(value.map(|v| v as u32)),
        // The console and the host's ray tracing are read once, before the title starts
        // ([`console`], [`host_rt`]).
        Target::Console | Target::HostRt | Target::Field { .. } | Target::OutputSize { .. } => {}
    }
}

/// The console this run is to be (FAVELA): `asked`, the command line's, else
/// `LARP_CONSOLE`, else the settings file's, else a Series X.
pub fn console(asked: Option<larp_gpu::console::Console>, settings: &Path) -> larp_gpu::console::Console {
    let env = std::env::var("LARP_CONSOLE").ok();
    let file = layer_value(settings, larp_game::settings::CONSOLE_KEY);
    let (console, from) = match asked {
        Some(console) => (console, "--console"),
        None => console_from(env.as_deref(), file.as_deref()),
    };
    if let Ok(mut said) = CONSOLE_FROM.lock() {
        *said = Some(from);
    }
    console
}

/// FAVELA: where [`console`] took this run's console from, for [`load`]'s line.
static CONSOLE_FROM: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// How the settings file has the title's rays traced (FAVELA): off, emulated, or on the host's
/// ray-tracing cores (`on`, as the switch it was before, is the last); `LARP_HOST_RT` comes
/// before it (`larp_gpu::host_ray_tracing_mode`). Off where it does not say.
pub fn host_rt(settings: &Path) -> larp_gpu::RtMode {
    host_rt_of(layer_value(settings, larp_game::settings::HOST_RT_KEY).as_deref())
}

fn host_rt_of(file: Option<&str>) -> larp_gpu::RtMode {
    file.and_then(larp_gpu::RtMode::of).unwrap_or_default()
}

#[cfg(test)]
fn console_of(env: Option<&str>, file: Option<&str>) -> larp_gpu::console::Console {
    console_from(env, file).0
}

/// The console `LARP_CONSOLE` (`env`) or the settings file's line (`file`) names, else a
/// Series X; and where it came from (`LARP_CONSOLE`, `settings.ini`, `default`).
fn console_from(env: Option<&str>, file: Option<&str>) -> (larp_gpu::console::Console, &'static str) {
    use larp_gpu::console::Console;
    let named = |name: &str| match name.trim().to_ascii_lowercase().as_str() {
        "series-x" | "0" => Some(Console::SeriesX),
        "series-s" | "1" => Some(Console::SeriesS),
        _ => None,
    };
    if let Some(console) = env.and_then(named) {
        (console, "LARP_CONSOLE")
    } else if let Some(console) = file.and_then(named) {
        (console, "settings.ini")
    } else {
        (Console::default(), "default")
    }
}

/// Where the host's ray tracing was taken from: `LARP_HOST_RT` (`env`, the values
/// `larp_gpu::host_ray_tracing` takes), the settings file's line (`file`), else its default.
fn host_rt_from(env: Option<&str>, file: Option<&str>) -> &'static str {
    let env = env.map(|v| v.trim().to_ascii_lowercase());
    if matches!(env.as_deref(), Some("0" | "off" | "1" | "on")) {
        "LARP_HOST_RT"
    } else if file.is_some_and(|v| !v.trim().eq_ignore_ascii_case("default")) {
        "settings.ini"
    } else {
        "default"
    }
}

/// FAVELA: the line of the profile this run took: console, the host's ray tracing and the
/// upscaler, each with where it came from.
fn profile_line(console: (&str, &str), rt: (bool, &str), upscaler: (&str, &str)) -> String {
    format!(
        "settings: profile in effect: console {} (from {}), host RT {} (from {}), upscaler {} (from {})",
        console.0,
        console.1,
        if rt.0 { "on" } else { "off" },
        rt.1,
        upscaler.0,
        upscaler.1
    )
}

fn display_choice(target: Target, text: &str) -> String {
    if target == Target::Language {
        return larp_core::i18n::language_name(text).unwrap_or(text).to_owned();
    }
    let key = match text {
        // Names, the same in every language.
        "series-x" => return "Xbox Series X".to_owned(),
        "series-s" => return "Xbox Series S".to_owned(),
        "off" => Some("menu.choice.off"),
        // (the ray tracing's `on` is the ray-tracing cores)
        "on" if target == Target::HostRt => Some("menu.choice.rt_cores"),
        "on" => Some("menu.choice.on"),
        "emulated" => Some("menu.choice.emulated"),
        "low" => Some("menu.choice.low"),
        "medium" => Some("menu.choice.medium"),
        "high" => Some("menu.choice.high"),
        "ultra" => Some("menu.choice.ultra"),
        "quality" => Some("menu.choice.quality"),
        "balanced" => Some("menu.choice.balanced"),
        "performance" => Some("menu.choice.performance"),
        "ultra performance" => Some("menu.choice.ultra_performance"),
        "boost" => Some("menu.choice.boost"),
        "full" => Some("menu.choice.full"),
        "small" => Some("menu.choice.small"),
        "1 level down" => Some("menu.choice.1_level_down"),
        "2 levels down" => Some("menu.choice.2_levels_down"),
        "auto" => Some("menu.choice.auto"),
        _ => None,
    };
    key.map_or_else(|| text.to_owned(), |k| larp_core::i18n::text(k).to_owned())
}

/// How an option stands, where the layer can say: a line for the menu, empty
/// with nothing to say.
fn status(def: &Setting) -> String {
    ray_status(def, larp_gpu::host_ray_tracing())
        .map_or_else(|| ours_status(def.target), |key| larp_core::i18n::text(key).to_owned())
}

/// The text's key for a ray-tracing option of the title's that waits (FAVELA): for the host's
/// rays (`rays` false: with no ray that meets anything it only takes time from the card), or
/// for its programs to translate.
fn ray_status(def: &Setting, rays: bool) -> Option<&'static str> {
    if !rays {
        return (def.key.starts_with("rt_") || def.key == "bvh_quality").then_some("status.rt_absent");
    }
    larp_game::settings::HELD_WITH_RAYS_TOO.contains(&def.key).then_some("status.rt_not_yet")
}

/// How one of the layer's own options stands, where it can say: a line
/// for the menu, empty with nothing to say.
fn ours_status(target: Target) -> String {
    match target {
        Target::Reflex => larp_gpu::reflex::status(),
        Target::FrameGeneration => larp_gpu::dlssfg::status(),
        Target::Upscaler | Target::UpscalerScale => larp_gpu::dlss::status(),
        Target::Sharpening => larp_gpu::sharpen::status(),
        Target::Exposure => larp_gpu::planes::exposure_status(),
        Target::Ambient => larp_gpu::ambient::status(),
        Target::Borderless => larp_gpu::borderless_status(),
        Target::FrameGenerator => larp_gpu::dlssfg::status(),
        Target::NeuralRendering => larp_core::i18n::text(if larp_gpu::dlss::neural_rendering() {
            "status.dlss5_found"
        } else {
            "status.dlss5_absent"
        })
        .to_owned(),
        Target::TextureDetail => larp_gpu::cardmem::texture_drop_status(),
        Target::Language
        | Target::FpsCounter
        | Target::Console
        | Target::HostRt
        | Target::Field { .. }
        | Target::OutputSize { .. } => String::new(),
    }
}

/// The settings file's keys that are the layer's own and no option of the
/// menu: `larp run` reads them before the title starts ([`layer_value`]).
pub const LAYER_KEYS: &[&str] = &["pipeline_cache_dir", "keep_graphics_pipelines"];

/// The value of one of the layer's own keys ([`LAYER_KEYS`]) in the
/// settings file at `settings`, as written (its last line); none without
/// the file or the key.
pub fn layer_value(settings: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(settings).ok()?;
    layer_value_in(&text, key)
}

fn layer_value_in(text: &str, key: &str) -> Option<String> {
    let file = file::File::parse(text);
    let mut value = None;
    for e in file.entries() {
        if e.key == key {
            value = Some(e.value.to_owned());
        }
    }
    value
}

#[cfg(test)]
mod layer_tests {
    use super::{LAYER_KEYS, SETTINGS, console_of, file, held_ray_option, host_rt_of, layer_value_in, ray_status};

    #[test]
    fn the_hosts_rays_are_the_files_and_off_without_it() {
        use larp_gpu::RtMode;
        assert_eq!(host_rt_of(None), RtMode::Off);
        assert_eq!(host_rt_of(Some("default")), RtMode::Off);
        assert_eq!(host_rt_of(Some("off")), RtMode::Off);
        // (`on`, the switch it was before: the ray-tracing cores)
        assert_eq!(host_rt_of(Some("On")), RtMode::RtCores);
        assert_eq!(host_rt_of(Some("rt-cores")), RtMode::RtCores);
        assert_eq!(host_rt_of(Some("emulated")), RtMode::Emulated);
        let def = SETTINGS.iter().find(|s| s.key == larp_game::settings::HOST_RT_KEY).unwrap();
        let mut file = file::File::parse("[picture]\nlanguage = pt-BR\n");
        for (text, mode) in [("on", RtMode::RtCores), ("rt-cores", RtMode::RtCores), ("emulated", RtMode::Emulated), ("off", RtMode::Off)] {
            file.set(def.key, text, def.page);
            assert_eq!(host_rt_of(layer_value_in(&file.text(), def.key).as_deref()), mode, "{text}");
        }
        // (each of the menu's three choices by its text, and the switch's `on` the cores)
        for (i, c) in def.choices.iter().enumerate() {
            assert_eq!(super::parse(def, c.text), Some(Some(i)), "{}", c.text);
            assert_eq!(RtMode::of(c.text).map(|m| m as u8), Some([0, 2, 1][c.value as usize]), "{}", c.text);
        }
        // (the cores' choice is written `on`: the launcher and an engine before the three ways
        // read `host_rt` as on/off, and keep the cores where the menu chose them; the menu
        // shows it as RT Cores, and `on` of another option stays on)
        let cores = def.choices.iter().position(|c| c.value == 1.0);
        assert_eq!(cores.map(|i| def.choices[i].text), Some("on"));
        assert_eq!(super::parse(def, "on").flatten(), cores);
        assert_eq!(super::parse(def, "RT-Cores").flatten(), cores);
        assert_eq!(super::parse(def, "1").flatten(), cores);
        assert_eq!(
            super::display_choice(def.target, "on"),
            larp_core::i18n::text("menu.choice.rt_cores")
        );
        assert_eq!(
            super::display_choice(larp_game::settings::Target::Reflex, "on"),
            larp_core::i18n::text("menu.choice.on")
        );
    }

    #[test]
    fn the_titles_ray_options_are_held_only_without_rays() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        for (key, _) in larp_game::settings::HELD_WITHOUT_RAYS {
            // (each held at one of its own values: the first, the least the title takes)
            let least = Some(of(key).choices[0].value);
            assert_eq!(held_ray_option(of(key), false), least, "{key}");
            let too = larp_game::settings::HELD_WITH_RAYS_TOO.contains(key);
            assert_eq!(held_ray_option(of(key), true), least.filter(|_| too), "{key}");
        }
        for rays in [false, true] {
            assert_eq!(held_ray_option(of("taa"), rays), None);
            assert_eq!(held_ray_option(of(larp_game::settings::HOST_RT_KEY), rays), None);
        }
    }

    /// The local lights' traced shadow mask has programs that do not translate: the title is
    /// never asked for it, with the host's rays either. The other three are released by them.
    #[test]
    fn the_local_lights_ray_shadows_stay_at_their_least_with_rays() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        assert_eq!(held_ray_option(of("rt_local_shadows"), true), Some(0.0));
        for key in ["rt_lod_light_shadows", "rt_dynamic_shadows", "rt_directional_shadows"] {
            assert_eq!(held_ray_option(of(key), true), None, "{key}");
        }
        // (each is one the layer knows how to hold)
        for key in larp_game::settings::HELD_WITH_RAYS_TOO {
            assert!(larp_game::settings::HELD_WITHOUT_RAYS.iter().any(|h| h.0 == *key), "{key}");
        }
        // The menu says so of that option, and nothing of those that act.
        assert!(!ray_status(of("rt_local_shadows"), true).unwrap().is_empty());
        assert_ne!(ray_status(of("rt_local_shadows"), true), ray_status(of("rt_local_shadows"), false));
        assert_eq!(ray_status(of("rt_directional_shadows"), true), None);
        assert!(ray_status(of("rt_directional_shadows"), false).is_some());
        assert!(ray_status(of("bvh_quality"), false).is_some());
        assert_eq!(ray_status(of("bvh_quality"), true), None);
        assert_eq!(ray_status(of("taa"), false), None);
    }

    #[test]
    fn the_console_is_the_environments_then_the_files_then_a_series_x() {
        use larp_gpu::console::Console::{SeriesS, SeriesX};
        assert_eq!(console_of(None, None), SeriesX);
        // FAVELA: where each came from, for the profile's line.
        assert_eq!(super::console_from(None, None).1, "default");
        assert_eq!(super::console_from(Some("series-s"), Some("series-x")), (SeriesS, "LARP_CONSOLE"));
        assert_eq!(super::console_from(Some("?"), Some("1")), (SeriesS, "settings.ini"));
        assert_eq!(super::host_rt_from(Some(" ON "), Some("off")), "LARP_HOST_RT");
        assert_eq!(super::host_rt_from(Some("maybe"), Some("off")), "settings.ini");
        assert_eq!(super::host_rt_from(None, None), "default");
        assert_eq!(super::host_rt_from(None, Some("default")), "default");
        assert_eq!(
            super::profile_line(("Xbox Series S", "settings.ini"), (false, "default"), ("dlss", "LARP_UPSCALER")),
            "settings: profile in effect: console Xbox Series S (from settings.ini), host RT off (from default), upscaler dlss (from LARP_UPSCALER)"
        );
        assert_eq!(console_of(None, Some("default")), SeriesX);
        assert_eq!(console_of(None, Some("series-s")), SeriesS);
        assert_eq!(console_of(Some("series-x"), Some("series-s")), SeriesX);
        assert_eq!(console_of(Some("?"), Some("Series-S")), SeriesS);
        // What the menu writes is what is read back, with or without the line there before.
        let def = SETTINGS.iter().find(|s| s.key == larp_game::settings::CONSOLE_KEY).unwrap();
        for text in ["[picture]\nlanguage = pt-BR\n", "[picture]\nconsole = default\n"] {
            let mut file = file::File::parse(text);
            file.set(def.key, def.choices[1].text, def.page);
            assert_eq!(console_of(None, layer_value_in(&file.text(), def.key).as_deref()), SeriesS);
        }
    }

    #[test]
    fn a_layer_key_is_read_as_written_whatever_its_section() {
        let text = "[picture]\nresolution = default\n\n[layer]\npipeline_cache_dir = D:\\larp cache\\pipelines ; mine\n";
        assert_eq!(layer_value_in(text, "pipeline_cache_dir").as_deref(), Some(r"D:\larp cache\pipelines"));
    }

    #[test]
    fn the_last_line_of_a_layer_key_counts_and_a_missing_key_is_none() {
        let text = "pipeline_cache_dir = D:\\a\npipeline_cache_dir = default\n";
        assert_eq!(layer_value_in(text, "pipeline_cache_dir").as_deref(), Some("default"));
        assert_eq!(layer_value_in("[picture]\n", "pipeline_cache_dir"), None);
    }

    #[test]
    fn layer_keys_are_no_menu_options_and_the_default_file_has_each() {
        let text = file::default_text();
        for key in LAYER_KEYS {
            assert!(SETTINGS.iter().all(|s| s.key != *key), "{key} is also an option");
            assert_eq!(layer_value_in(&text, key).as_deref(), Some("default"), "{key}");
        }
    }
}
/// Writes the file's text, through a new file put in its place.
fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("ini.new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

/// Reads the settings file at `path`, writing it with its defaults first
/// if there is none, and says in the log what it changes. Call before the
/// title runs.
/// Returns the explicitly requested output resolution `(width, height)` from
/// `LARP_RESOLUTION` or `settings.ini`, or `None` when left at default.
pub fn requested_resolution() -> Option<(u32, u32)> {
    let guard = state();
    let s = guard.as_ref()?;
    for o in &s.opts {
        if matches!(o.def.target, Target::OutputSize { .. }) {
            let val = o
                .env
                .as_ref()
                .map(|(_, v)| *v)
                .or_else(|| o.running.map(|i| o.def.choices[i].value));
            if let Some(v) = val {
                return Some(size_of(v));
            }
        }
    }
    None
}

pub fn load(path: PathBuf) {
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = file::default_text();
            match save(&path, &text) {
                Ok(()) => println!(
                    "settings       {} written with its defaults",
                    path.display()
                ),
                Err(e) => tracing::warn!(
                    "settings: {} not written ({e}), the defaults are used",
                    path.display()
                ),
            }
            text
        }
        Err(e) => {
            tracing::warn!(
                "settings: {} not read ({e}), the defaults are used",
                path.display()
            );
            String::new()
        }
    };
    let file = file::File::parse(&text);
    let mut opts: Vec<Opt> = SETTINGS
        .iter()
        .map(|def| Opt {
            def,
            wanted: None,
            running: None,
            queued: None,
            title: None,
            env: env(def),
        })
        .collect();
    for line in file.strays() {
        tracing::warn!(
            "settings: {} line {line}: not a `key = value` line, ignored",
            path.display()
        );
    }
    for e in file.entries() {
        // Read by `larp run` before the title starts.
        if LAYER_KEYS.contains(&e.key) {
            continue;
        }
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            tracing::warn!(
                "settings: {} line {}: unknown key `{}`, ignored",
                path.display(),
                e.line,
                e.key
            );
            continue;
        };
        match parse(o.def, e.value) {
            Some(pick) => o.wanted = pick,
            None => tracing::warn!(
                "settings: {} line {}: `{}` is not a value of {} ({}), ignored",
                path.display(),
                e.line,
                e.value,
                e.key,
                file::values(o.def)
            ),
        }
    }
    for o in &mut opts {
        o.running = o.wanted;
        if o.def.target != Target::Language || o.written().is_some() {
            ours(o.def.target, o.written());
        }
    }
    let set: Vec<String> = opts
        .iter()
        .filter(|o| o.wanted.is_some())
        .map(|o| format!("{}={}", o.def.key, o.text(o.wanted)))
        .collect();
    let fixed: Vec<String> = opts
        .iter()
        .filter_map(|o| {
            o.env
                .as_ref()
                .map(|(t, _)| format!("{}={t} ({})", o.def.key, o.def.env.unwrap_or_default()))
        })
        .collect();
    println!(
        "settings       {}: {}{}",
        path.display(),
        if set.is_empty() {
            "every option at default (the title's own values)".to_owned()
        } else {
            format!(
                "{} of {} options set: {}",
                set.len(),
                opts.len(),
                set.join(", ")
            )
        },
        if fixed.is_empty() {
            String::new()
        } else {
            format!("; fixed by the environment: {}", fixed.join(", "))
        }
    );
    for o in opts.iter().filter(|o| matches!(o.def.target, Target::OutputSize { .. })) {
        let given = match (&o.env, o.running) {
            (Some((_, v)), _) => format!("{} from {}", o.number(*v), o.def.env.unwrap_or_default()),
            (None, Some(i)) => format!("{} from {}", o.def.choices[i].text, path.display()),
            (None, None) => "the title's own, its saved setting".to_owned(),
        };
        println!("resolution     the title's output size this run: {given}");
    }
    // FAVELA: what this run is, and why, in one line.
    {
        let console_from = CONSOLE_FROM.lock().ok().and_then(|f| *f).unwrap_or("default");
        let rt_file = file.entries().filter(|e| e.key == larp_game::settings::HOST_RT_KEY).last().map(|e| e.value);
        let rt_from = host_rt_from(std::env::var("LARP_HOST_RT").ok().as_deref(), rt_file);
        let upscaler = opts.iter().find(|o| o.def.target == Target::Upscaler);
        let (upscaler, upscaler_from) = match upscaler {
            Some(o) => match (&o.env, o.wanted) {
                (Some((text, _)), _) => (text.clone(), "LARP_UPSCALER"),
                (None, Some(_)) => (o.text(o.wanted), "settings.ini"),
                (None, None) => (o.text(None), "default"),
            },
            None => ("?".to_owned(), "default"),
        };
        tracing::info!(
            "{}",
            profile_line(
                (larp_gpu::console::current().name(), console_from),
                (larp_gpu::host_ray_tracing(), rt_from),
                (&upscaler, upscaler_from),
            )
        );
    }
    *state() = Some(State {
        path,
        file,
        opts,
        menu: menu::Menu::default(),
        manager: None,
        live: false,
        applied: false,
    });
}

/// The title's settings manager is hooked: its apply always, its update's
/// condition if `live` (else every change waits for the next start).
pub fn hooked(manager: &'static SettingsManager, live: bool) {
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
    #[cfg(feature = "diagnostics")]
    if live {
        let _ = count::TABLE.set(manager);
        larp_gpu::on_report(count::report);
    }
}

/// Diagnostics: what the hooks of the manager's update and of its condition
/// saw since the last report, so a run's log says whether a change made in
/// the menu was given, held by a flag of the manager ([`asking`] gives
/// nothing while either is set), and committed by an update.
#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use larp_game::hooks::SettingsManager;

    /// The manager's offsets, read at every entry without the state's lock.
    pub(super) static TABLE: OnceLock<&'static SettingsManager> = OnceLock::new();
    /// Updates entered, and times the update's condition was asked.
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    /// Of them, with the pending flag set and with the restart flag set at
    /// entry, whether or not a change of ours waited.
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static RESTART: AtomicU64 = AtomicU64::new(0);
    /// Of them, with a change of ours waiting, and of those held by a flag.
    static WAITING: AtomicU64 = AtomicU64::new(0);
    static HELD: AtomicU64 = AtomicU64::new(0);
    /// Sets of ours given, and of those the title took as no change.
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    static UNCHANGED: AtomicU64 = AtomicU64::new(0);

    /// At the update's entry.
    ///
    /// # Safety
    /// As [`super::updating`].
    pub(super) unsafe fn entered(manager: usize) {
        CALLS.fetch_add(1, Relaxed);
        let Some(m) = TABLE.get() else { return };
        // SAFETY: the manager's flag bytes (the caller; offsets of the table).
        let (pending, restart) = unsafe {
            (
                ((manager + m.pending_flag_at) as *const u8).read() != 0,
                ((manager + m.restart_flag_at) as *const u8).read() != 0,
            )
        };
        PENDING.fetch_add(u64::from(pending), Relaxed);
        RESTART.fetch_add(u64::from(restart), Relaxed);
    }

    pub(super) fn asked() {
        ASKED.fetch_add(1, Relaxed);
    }

    pub(super) fn waiting() {
        WAITING.fetch_add(1, Relaxed);
    }

    pub(super) fn held() {
        HELD.fetch_add(1, Relaxed);
    }

    pub(super) fn given(changed: bool) {
        GIVEN.fetch_add(1, Relaxed);
        UNCHANGED.fetch_add(u64::from(!changed), Relaxed);
    }

    /// The report's line: when the update ran or a change of ours waits.
    pub(super) fn report() {
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let (calls, asked) = (take(&CALLS), take(&ASKED));
        let (pending, restart) = (take(&PENDING), take(&RESTART));
        let (waiting, held) = (take(&WAITING), take(&HELD));
        let (given, unchanged) = (take(&GIVEN), take(&UNCHANGED));
        let queued = super::QUEUED.load(Relaxed);
        if calls == 0 && given == 0 && !queued {
            return;
        }
        tracing::debug!(
            "settings manager's update since the last report: {calls} calls, at entry the pending flag set in \
             {pending} and the restart flag in {restart}; its condition asked {asked} times, {waiting} with a \
             change of ours waiting, {held} of them held by a flag; {given} sets given ({unchanged} taken as no \
             change); a change of ours waiting now: {}",
            if queued { "yes" } else { "no" }
        );
    }
}

/// Reads a field of a settings block.
///
/// # Safety
/// `block` must be a settings block of [`BLOCK_SIZE`] bytes.
unsafe fn read(block: *const u8, at: usize, kind: Kind) -> f64 {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => f64::from(p.read()),
            Kind::U32 => f64::from(p.cast::<u32>().read_unaligned()),
            Kind::I32 => f64::from(p.cast::<i32>().read_unaligned()),
            Kind::F32 => f64::from(p.cast::<f32>().read_unaligned()),
        }
    }
}

/// Writes a field of a settings block.
///
/// # Safety
/// As [`read`], and the block writable.
unsafe fn write(block: *mut u8, at: usize, kind: Kind, v: f64) {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => p.write(u8::from(v != 0.0)),
            Kind::U32 => p.cast::<u32>().write_unaligned(v as u32),
            Kind::I32 => p.cast::<i32>().write_unaligned(v as i32),
            Kind::F32 => p.cast::<f32>().write_unaligned(v as f32),
        }
    }
}

/// The value an option has in a settings block; `None` for one of the
/// layer's own options.
///
/// # Safety
/// As [`read`].
unsafe fn get(block: *const u8, target: Target) -> Option<f64> {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => Some(read(block, at, kind)),
            Target::OutputSize { width_at, height_at } => Some(size(
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            )),
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::Exposure
            | Target::Ambient
            | Target::Borderless
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::NeuralRendering
            | Target::TextureDetail
            | Target::FpsCounter
            | Target::Console
            | Target::HostRt
            | Target::Language => None,
        }
    }
}

/// Puts an option's value into a settings block; nothing for one of the
/// layer's own options.
///
/// # Safety
/// As [`write`].
unsafe fn put(block: *mut u8, target: Target, v: f64) {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => write(block, at, kind, v),
            Target::OutputSize { width_at, height_at } => {
                let (w, h) = size_of(v);
                write(block, width_at, Kind::U32, f64::from(w));
                write(block, height_at, Kind::U32, f64::from(h));
                // When rendering 16:9 below 4K (e.g. 2560x1440 or 1920x1080 on Series X), enable
                // the title's legacy 4K UI layout flag (+0x638) and size (+0x63C/+0x640) so
                // HUD/menus scale properly and match the patched UI memory pool (Issues #7, #14).
                // For non-16:9 ultrawide outputs (e.g. 3440x1440), keep the single-plane UI so
                // the ultrawide UI-root scaling patches preserve native 21:9 HUD proportions.
                let is_non_16_9 = h > 0 && ((f64::from(w) / f64::from(h)) - (16.0 / 9.0)).abs() > 0.02;
                if (w, h) != (3840, 2160) && !is_non_16_9 {
                    write(block, 0x638, Kind::Bool, 1.0);
                    write(block, 0x63C, Kind::U32, 3840.0);
                    write(block, 0x640, Kind::U32, 2160.0);
                }
            }
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::Exposure
            | Target::Ambient
            | Target::Borderless
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::NeuralRendering
            | Target::TextureDetail
            | Target::FpsCounter
            | Target::Console
            | Target::HostRt
            | Target::Language => {}
        }
    }
}

/// At the entry of `frame_settings_mgr_apply(manager, block, flag)`: our
/// values into `block`, which the title is about to make current; the
/// title's own values read from it first where ours are not in it.
///
/// # Safety
/// `block` must be the title's settings block, [`BLOCK_SIZE`] bytes,
/// writable, and not read by another thread meanwhile.
pub unsafe fn applying(block: *mut u8) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let first = !s.applied;
    s.applied = true;
    let external_upscaler = larp_gpu::dlss::external_active();
    let keep_taa = keep_game_taa();
    let rays = larp_gpu::host_ray_tracing();
    let mut ours = Vec::new();
    // `LARP_SETTINGS_ADOPT=1` (`adopt`): what the player changed in the
    // title's own menu is taken, not undone. Without the switch every
    // verdict is as before: ours imposed, the title's own left.
    let (adopting, ours_given, last) = adopt::begin();
    let live = s.live;
    // What the block has of each option and what we have for it, then the
    // verdicts of the whole apply (a block that differs in many options at
    // once is the title's own, not a row of its menu).
    let mut looked = Vec::new();
    let mut verdicts = Vec::new();
    for (index, o) in s.opts.iter().enumerate() {
        // SAFETY: the caller's block.
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        let held = held_ray_option(o.def, rays);
        let want = held.or_else(|| effective_block_value(o.def.key, o.written(), external_upscaler, keep_taa));
        let fixed = o.env.is_some() || held.is_some() || matches!(o.when(live), When::Start(_));
        let ours_apply = adopt::is_ours(&ours_given, index, was);
        let mut verdict = adopt::decide(adopting && !first, ours_apply, fixed, was, last.get(index).copied().flatten(), want);
        let pick = adopt::choice_of(o.def, was);
        // (A value that is no choice of an option at `default` is not one
        // to adopt: as without the switch.)
        if verdict == adopt::Verdict::Adopt && pick.is_none() && o.wanted.is_none() {
            verdict = adopt::unadopted(want);
        }
        // (`LARP_SETTINGS_ADOPT=watch`: said, not done.)
        if verdict == adopt::Verdict::Adopt && adopt::watching() {
            println!(
                "settings       watch: the title's apply has {} at {} (ours {}, the last apply left {}): would be adopted",
                o.def.key,
                o.number(was),
                want.map_or_else(|| "none".to_owned(), |v| o.number(v)),
                last.get(index).copied().flatten().map_or_else(|| "none".to_owned(), |v| o.number(v))
            );
            verdict = adopt::unadopted(want);
        }
        looked.push((index, was, pick));
        verdicts.push((verdict, want));
    }
    if adopt::narrowed(&mut verdicts) {
        println!(
            "settings       an apply of the title's differs from the last in more than {} options: taken for its own, nothing adopted",
            adopt::MOST
        );
    }
    let (mut held_now, mut adopted) = (Vec::new(), Vec::new());
    for ((index, was, pick), (verdict, _)) in looked.into_iter().zip(verdicts) {
        let o = &mut s.opts[index];
        // (Read again but for what is adopted: what an option before this
        // one put may lie in this one's field too, and each has always read
        // its own after those.)
        // SAFETY: the caller's block.
        let was = if verdict == adopt::Verdict::Adopt { was } else { unsafe { get(block, o.def.target) }.unwrap_or(was) };
        match verdict {
            adopt::Verdict::Leave => {
                o.title = Some(was);
                held_now.push((index, was));
            }
            adopt::Verdict::Adopt => {
                println!(
                    "settings       the title's menu changed {}: {} -> {} (adopted)",
                    o.def.key,
                    o.text(o.wanted),
                    o.number(was)
                );
                o.wanted = pick;
                o.running = pick;
                o.queued = None;
                if pick.is_none() {
                    o.title = Some(was);
                }
                adopted.push((o.def.key, pick.map_or("default", |i| o.def.choices[i].text), o.def.page));
                held_now.push((index, was));
            }
            adopt::Verdict::Impose(v) => {
                held_now.push((index, v));
                if first {
                    o.title = Some(was);
                }
                // SAFETY: as above, and writable (the caller).
                unsafe { put(block, o.def.target, v) };
                if first {
                    ours.push(format!(
                        "{} {} (the title's {})",
                        o.def.key,
                        o.number(v),
                        o.number(was)
                    ));
                }
                if o.def.env == Some("LARP_FRAME_RATE") && o.env.is_some() && was != v {
                    println!(
                        "frame rate     the title's settings held a cap of {was} frames a second: made {v} (LARP_FRAME_RATE)"
                    );
                }
            }
        }
    }
    adopt::end(&held_now, adopted);
    if first {
        println!(
            "settings       the title's first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
    }
}

/// At the entry of `frame_settings_mgr_update(manager)`, in a diagnostics
/// build: counted.
///
/// # Safety
/// `manager` must be the title's settings manager.
#[cfg(feature = "diagnostics")]
pub unsafe fn updating(manager: usize) {
    // SAFETY: the caller's.
    unsafe { count::entered(manager) };
}

/// At the entry of `frame_settings_mgr_needs_update(manager)`: a change
/// waiting to take effect in this run goes to the manager's set in a copy
/// of its current block, unless the manager holds a pending or a
/// restart-pending block of its own (then at a later frame).
///
/// The place is the title's: the manager's update is a node of a job
/// graph the title begins every frame, and this function is the node's
/// condition. With the settings file idle and nothing pending it answers
/// no and the update is not entered, which is every frame of the world;
/// the update itself is no place to hand a change over. The condition is
/// asked every frame, after the frame before's run of the graph was waited
/// for and before this one's update can be queued, so the set races with
/// no update, and its answer then has the pending flag the set raised:
/// the update commits the change in the same frame. A change of the
/// restart list needs no update (`larp_game::settings::When::Reset`).
///
/// # Safety
/// `manager` must be the title's settings manager, at the entry of its
/// update's condition.
pub unsafe fn asking(manager: usize) {
    // (`LARP_MENU_JOGO_PROBE=1`, once, log only: nothing but a flag otherwise.)
    // SAFETY: the caller's manager.
    unsafe { crate::menu_jogo::probe::manager_asked(manager) };
    #[cfg(feature = "diagnostics")]
    count::asked();
    if !QUEUED.load(Ordering::Acquire) {
        return;
    }
    #[cfg(feature = "diagnostics")]
    count::waiting();
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(m) = s.manager else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        #[cfg(feature = "diagnostics")]
        count::held();
        return;
    }
    // Aligned as the title's own blocks; a copy the title only reads.
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes; written only
    // on this thread (by the apply).
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE)
    };
    let mut given = Vec::new();
    // (`LARP_SETTINGS_ADOPT`: each option's place and the value put for it.)
    let mut given_ours = Vec::new();
    let external_upscaler = larp_gpu::dlss::external_active();
    let keep_taa = keep_game_taa();
    let rays = larp_gpu::host_ray_tracing();
    for (index, o) in s.opts.iter_mut().enumerate() {
        let Some(pick) = o.queued.take() else {
            continue;
        };
        o.running = pick;
        if o.def.target.in_block()
            && let Some(v) = held_ray_option(o.def, rays)
                .or_else(|| {
                    effective_block_value(
                        o.def.key,
                        pick.map(|i| o.def.choices[i].value),
                        external_upscaler,
                        keep_taa,
                    )
                })
                .or(o.title)
        {
            // SAFETY: our copy, BLOCK_SIZE bytes.
            unsafe { put(block, o.def.target, v) };
            given.push(format!("{}={}", o.def.key, o.number(v)));
            given_ours.push((index, v));
        }
    }
    QUEUED.store(false, Ordering::Release);
    drop(guard);
    if given.is_empty() {
        return;
    }
    // (`LARP_SETTINGS_ADOPT`: the apply that shows these values is ours.)
    adopt::ours_coming(&given_ours);
    // SAFETY: the manager's vtable and its set slot (the table); the set
    // reads the copy (frame_settings_copy into its pending block) and does
    // not keep it.
    let changed = unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize)
    };
    if changed & 1 == 0 {
        adopt::ours_cancelled(&given_ours);
    }
    #[cfg(feature = "diagnostics")]
    count::given(changed & 1 != 0);
    println!(
        "settings       given at once to the title's settings manager ({}): {}{}",
        thread(),
        given.join(", "),
        if changed & 1 != 0 {
            ""
        } else {
            "; it took no change"
        }
    );
    drop(copy);
}

/// The calling thread, for the log.
fn thread() -> String {
    // SAFETY: a plain query.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}

#[cfg(test)]
mod tests {
    use super::effective_block_value;

    #[test]
    fn taa_bypass_follows_external_upscaler_and_explicit_overrides() {
        // Default TAA is bypassed to 0 when an external upscaler (DLSS/FSR/DittoSR) is active.
        assert_eq!(effective_block_value("taa", None, true, false), Some(0.0));
        // Title's own upscaler leaves TAA untouched so the title's default (1) applies.
        assert_eq!(effective_block_value("taa", None, false, false), None);
        // Explicit user choice (menu or options.ini) always wins over automatic bypass.
        assert_eq!(effective_block_value("taa", Some(1.0), true, false), Some(1.0));
        assert_eq!(effective_block_value("taa", Some(2.0), true, false), Some(2.0));
        // LARP_KEEP_GAME_TAA=1 opt-out preserves the title's TAA pass even with external upscaling.
        assert_eq!(effective_block_value("taa", None, true, true), None);
        // Other settings are unaffected.
        assert_eq!(effective_block_value("sharpen", None, true, false), None);
    }
}
