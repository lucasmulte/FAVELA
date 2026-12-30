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
mod api;
mod file;
mod menu;
mod watch;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use larp_game::hooks::SettingsManager;
use larp_game::settings::{BLOCK_SIZE, CameraEffect, HdrPart, Kind, Mechanic, OverlayPart, SETTINGS, Setting, Target, When, size, size_of};

#[cfg(test)]
pub(crate) use api::put_in_place;
pub use api::{Applies, BenchValue, Changed, RESTART_CODE, Refused, Row, apply_profile, bench_values, chosen, profile, restart_now, restart_pending, row_of, rows, set, set_text};
pub use menu::{
    BACK, CONFIRM, DEFAULT, DOWN, ERASE, FIRST, LAST, LEFT, NEXT_GROUP, NEXT_PAGE, PIN, PIN_ALT, PREV_GROUP, PREV_PAGE, RESTART, RIGHT, SEARCH, TAB_JUMP_BASE, TAB_JUMPS, TOGGLE, UP,
    chosen_line, graphics_keys, input, is_open, mark_key_down, mark_moment, point_at_mod, reduce_motion, searching, text_capture,
};
pub(crate) use menu::{my_pad_down, my_pad_shown};
pub(crate) use menu::{HintDevice, PointerHold, Press, hint_device, press_parts};
pub use api::next_fps_view;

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
    /// FAVELA (13/12): an option that waits for a start takes hold while the
    /// title runs where its switch is on ([`promoted`]).
    fn when(&self, live: bool) -> When {
        match promoted(self.def) {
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
                    Target::DisplayMode => larp_core::i18n::text("menu.default.display_mode").to_owned(),
                    _ => display_choice(self.def.target, ours),
                };
                format!("{default_word} ({ours_label})")
            }
            None if self.def.key == "taa" && larp_gpu::dlss::external_active() && !keep_game_taa() => {
                format!("{} ({})", larp_core::i18n::text("menu.value.default"), display_choice(self.def.target, &self.number(0.0)))
            }
            None => {
                let title_word = larp_core::i18n::text("menu.value.title");
                match self.title {
                    // FAVELA (22/12): the title's value in the menu's language too ("do jogo (on)" before).
                    Some(v) => format!("{title_word} ({})", display_choice(self.def.target, &self.number(v))),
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

/// FAVELA (13/12): the options that wait for the next start but take hold
/// while the title runs where a switch of their own is on (off by default),
/// and the switch (`docs/f10-inventario.md`, its test).
pub const LIVE_SWITCHES: &[(&str, &str)] = &[
    (larp_game::settings::FRAME_GENERATION_BACKEND_KEY, "LARP_FG_BACKEND_LIVE"),
    (REFLECTION_KEY, "LARP_REFLECTION_LIVE"),
];

/// The key of the title's reflection quality ([`reflection_live`]).
const REFLECTION_KEY: &str = "reflection_quality";

/// FAVELA (13/12): `LARP_REFLECTION_LIVE=1` (off by default): the reflection
/// quality takes hold while the game runs, by the title's frame reset, as the
/// other qualities the title keeps apart (larpcity/larp's `When::Reset`), not
/// at the next start (vodka ad61e457, issue #931: one crash reported after
/// low to ultra during play, on a Series S with little commit memory left;
/// ultra to high and back worked in the next session). Read once.
fn reflection_live() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_REFLECTION_LIVE");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "settings: reflection_quality takes hold while the game runs, by the title's frame reset (LARP_REFLECTION_LIVE=1; \
                 off, at the next start: vodka #931)"
            );
        }
        on
    })
}

/// FAVELA (13/12): when a change of `def` takes hold by its kind, with the
/// switches of [`LIVE_SWITCHES`]: the frame generation backend at once where
/// it changes while the game runs in this run (`larp_gpu::slfg::backend_live`),
/// the reflection quality by the title's frame reset ([`reflection_live`]);
/// every other option, and these with their switch off, as its row says.
pub(crate) fn promoted(def: &Setting) -> When {
    // (The hook in the game: the choice is read at its next update of the weather.)
    if def.target == Target::RainFix && crate::rainfix::available() {
        return When::Now;
    }
    // (FAVELA 23/12: the local lights' ray shadows, where their hold is released and the host
    // traces rays: a change reaches the picture at the next start, as upstream has the row;
    // held, or with no rays (where every opening gives the title the least), as its row says)
    if def.key == larp_game::settings::RT_LOCAL_SHADOWS_KEY && !rays_too_held() && larp_gpu::host_ray_tracing() {
        return larp_game::settings::RT_LOCAL_SHADOWS_WHEN;
    }
    let backend = def.target == Target::FrameGenerationBackend && larp_gpu::slfg::backend_live();
    let reflection = def.key == REFLECTION_KEY && reflection_live();
    promoted_by(def, backend, reflection)
}

/// [`promoted`] of whether the backend changes while the game runs and the
/// reflection quality's switch is on.
fn promoted_by(def: &Setting, backend_live: bool, reflection_live: bool) -> When {
    match def.when {
        When::Start(_) if def.target == Target::FrameGenerationBackend && backend_live => When::Now,
        When::Start(_) if def.key == REFLECTION_KEY && reflection_live => When::Reset,
        w => w,
    }
}

/// FAVELA (13/12): whether a change of the option of `key` waits for the next
/// start in this run ([`promoted`]): for the title's own menu's labels.
pub fn at_start(key: &str) -> bool {
    SETTINGS.iter().any(|d| d.key == key && matches!(promoted(d), When::Start(_)))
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
    /// FAVELA (13/12): the file was there at the start and could not be read
    /// (held by another program, not reachable): `file` has only the lines
    /// changed since, and is never written in the disk's place
    /// ([`write_file`]).
    unread: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// A change waits for the manager's update: the one thing the update's
/// hook reads while none does.
static QUEUED: AtomicBool = AtomicBool::new(false);
/// The title's settings manager update's condition was hooked: a change
/// made while the title runs takes effect at once, and [`asking`] runs
/// every frame (the LOD scale's hold rides on it).
static LIVE: AtomicBool = AtomicBool::new(false);
/// The key of the option whose value the world LOD scale is held at
/// ([`lod_scale_once`]). (larpcity/larp renamed theirs
/// `object_detail_distance` in its #2309; ours is still `lod_scale`, and
/// their 68ea643b was the hold following the renamed key.)
const LOD_KEY: &str = "lod_scale";
/// The world LOD scale the [`LOD_KEY`] option asked for, as f32 bits (`0` =
/// nothing asked): the title's LOD start-up stores 1.0 over it and a
/// subsystem init 0.0, and its per-frame consumer divides by it, so
/// [`lod_scale_once`] puts the asked value back. Set at each of the title's
/// applies ([`applying`]) and when a live change is handed over
/// ([`asking`]), which the title's set may take as no change (no apply
/// follows then).
static LOD_WANT: AtomicU32 = AtomicU32::new(0);
/// Where the title keeps that scale in the image (the table's global; `0`
/// until `apps/larp` `hooks.rs` `lod_scale` installed it).
static LOD_SCALE_AT: AtomicUsize = AtomicUsize::new(0);
/// Corrections said so far, to the log's sixteen lines a run.
static LOD_SAID: AtomicU8 = AtomicU8::new(0);
/// Corrections made so far (for the proof line).
static LOD_PUT_BACK: AtomicU64 = AtomicU64::new(0);
/// The most the hold puts above 1.0 on this card, as f32 bits (`0`: no
/// cap; [`LOD_CAP_UNDECIDED`] until the host's adapter could be asked).
static LOD_CAP: AtomicU32 = AtomicU32::new(LOD_CAP_UNDECIDED);
const LOD_CAP_UNDECIDED: u32 = u32::MAX;
/// When the next proof line is due ([`lod_proof`]), in `GetTickCount64`
/// milliseconds (`0`: at the next look).
static LOD_NEXT_PROOF: AtomicU64 = AtomicU64::new(0);
/// How often the hold says what it holds.
const LOD_PROOF_EVERY_MS: u64 = 180_000;
/// Whether the title's own TAA pass stays enabled while DLSS, FSR, or DittoSR is
/// active: asked for (`LARP_KEEP_GAME_TAA=1`), or by the lines rendered
/// ([`taa_kept_by_lines`]).
fn keep_game_taa() -> bool {
    keep_game_taa_asked() || taa_kept_by_lines()
}

/// FAVELA (20/12): `LARP_KEEP_GAME_TAA_BELOW=<lines>` ([`TAA_BELOW`] unless set; `0` or `off`:
/// off). At 240 lines the reconstructors leave the title's dithered transparency dotted on wires
/// and leaves, and the title's TAA dissolves it.
const TAA_BELOW: u32 = 400;

fn taa_below() -> u32 {
    static BELOW: OnceLock<u32> = OnceLock::new();
    *BELOW.get_or_init(|| taa_below_of(std::env::var("LARP_KEEP_GAME_TAA_BELOW").ok().as_deref()))
}

fn taa_below_of(text: Option<&str>) -> u32 {
    match text.map(str::trim) {
        Some("off") => 0,
        text => text.and_then(|t| t.parse().ok()).unwrap_or(TAA_BELOW),
    }
}

/// Whether the title's TAA stays by [`taa_below`]: its upscaler context renders at most fewer
/// lines (the context's, so that a moving resolution does not turn it on and off; no context
/// yet: no).
fn taa_kept_by_lines() -> bool {
    few_lines(larp_gpu::dlss::context_lines(), taa_below())
}

fn few_lines(lines: u32, below: u32) -> bool {
    lines != 0 && lines < below
}

/// What [`taa_kept_by_lines`] said when the option was last given to the title.
static TAA_KEPT: AtomicBool = AtomicBool::new(false);

/// At the frame's ask: the title makes its upscaler context after the settings are applied, so
/// where its lines change what [`taa_kept_by_lines`] says the option is queued as it stands, for
/// [`hand_over`] to give again. Nothing with the rule off, or where the option has a value of its
/// own, the title's upscaler runs or the TAA is kept at any size.
fn taa_by_lines_once() {
    if taa_below() == 0 {
        return;
    }
    let kept = taa_kept_by_lines();
    if TAA_KEPT.load(Ordering::Relaxed) == kept {
        return;
    }
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    TAA_KEPT.store(kept, Ordering::Relaxed);
    if !larp_gpu::dlss::external_active() || keep_game_taa_asked() {
        return;
    }
    if requeue_taa(s) {
        tracing::info!(
            target: "larp_gpu::host",
            lines = larp_gpu::dlss::context_lines(),
            below = taa_below(),
            "the title's TAA: {} (LARP_KEEP_GAME_TAA_BELOW)",
            if kept { "kept, few lines are rendered" } else { "off again, the upscaler stands alone" }
        );
    }
}

/// Queues the TAA's option as it stands, where nothing else chose its value; whether it did.
fn requeue_taa(s: &mut State) -> bool {
    if let Some(o) = s.opts.iter_mut().find(|o| o.def.key == "taa")
        && o.written().is_none()
        && o.queued.is_none()
    {
        o.queued = Some(o.running);
        QUEUED.store(true, Ordering::Release);
        return true;
    }
    false
}

fn keep_game_taa_asked() -> bool {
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
/// for those nothing has yet run in the game with them, with them too
/// ([`larp_game::settings::HELD_WITH_RAYS_TOO`], FAVELA; unless released, [`rays_too_held`]).
fn held_ray_option(s: &Setting, rays: bool) -> Option<f64> {
    held_ray_in(s, rays, bvh_quality_held(), rays_too_held())
}

/// [`held_ray_option`], with the structures' quality one of those held (`structures`) or not,
/// and the hold with the host's rays standing (`too`) or released.
fn held_ray_in(s: &Setting, rays: bool, structures: bool, too: bool) -> Option<f64> {
    use larp_game::settings::{HELD_WITH_RAYS_TOO, HELD_WITHOUT_RAYS};
    if rays && !(too && HELD_WITH_RAYS_TOO.contains(&s.key)) {
        return None;
    }
    if s.key == larp_game::settings::BVH_QUALITY_KEY && !structures {
        return None;
    }
    let held = HELD_WITHOUT_RAYS.iter().find(|h| h.0 == s.key)?;
    s.choices.iter().find(|c| c.text == held.1).map(|c| c.value)
}

/// What the global illumination's hold covers (`LARP_GI_ULTRA_HELD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GiHold {
    /// `0`, `off`: nothing.
    Off,
    /// Unset (since 0.6.28): only no level asked for. A level asked for runs as asked, ultra too.
    Unasked,
    /// `1`, `on`: a level above [`larp_game::settings::GI_HELD_VALUE`], and no level asked for
    /// (what unset was from 22/12 to 23/12).
    Above,
    /// `all`: every level, the lower ones raised to it too (as from 18/12 to 22/12, for A/B).
    All,
}

impl GiHold {
    fn of(v: Option<&str>) -> GiHold {
        match v.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("0" | "off" | "false" | "no") => GiHold::Off,
            Some("1" | "on" | "true" | "yes") => GiHold::Above,
            Some("all") => GiHold::All,
            _ => GiHold::Unasked,
        }
    }
}

/// The global illumination's hold (FAVELA, 18/12). From 18/12 to 23/12 its ultra
/// was given as "high" (blue artifacts on the owner's PC in a motel room); since
/// 0.6.28 a level asked for, by the variable or the file, runs as asked (the
/// owner's choice, 23/12: ultra for real, though it costs more), and only no
/// level asked for (`default`) is given "high", as the High and Medium profiles
/// have looked since 18/12. `LARP_GI_ULTRA_HELD=1` holds ultra at "high" as
/// before; what the file says stays written (the same shape as
/// [`held_ray_option`]). `0`: nothing is held, the title's own level where none
/// is asked for.
///
/// FAVELA (22/12): "low" and "medium" asked for are given as asked. The hold
/// raised them to "high" too, so the profiles below High paid for its rays and
/// probes, and choosing less gave nothing back.
fn held_gi_option(s: &Setting, asked: Option<f64>) -> Option<f64> {
    let hold = gi_hold();
    let held = held_gi_in(s, asked, hold)?;
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        if hold == GiHold::Unasked {
            tracing::info!(
                target: "larp_gpu::host",
                "gi: no level of global_illumination_quality asked for: {} given",
                larp_game::settings::GI_HELD_VALUE
            );
            return;
        }
        tracing::info!(
            target: "larp_gpu::host",
            "gi ultra: global_illumination_quality held at {} ({} says so; unset, a level asked for runs as asked)",
            larp_game::settings::GI_HELD_VALUE,
            larp_game::settings::GI_ULTRA_HELD_ENV
        );
    });
    Some(held)
}

fn held_gi_in(s: &Setting, asked: Option<f64>, hold: GiHold) -> Option<f64> {
    if s.key != larp_game::settings::GI_QUALITY_KEY || hold == GiHold::Off {
        return None;
    }
    let held = s.choices.iter().find(|c| c.text == larp_game::settings::GI_HELD_VALUE)?.value;
    let as_asked = match hold {
        GiHold::Unasked => asked.is_some(),
        GiHold::Above => asked.is_some_and(|v| v < held),
        GiHold::Off | GiHold::All => false,
    };
    (!as_asked).then_some(held)
}

/// Whether the global illumination runs at another level than the one asked for: what the menu
/// says (nothing of no level asked for, where only that is given one).
fn gi_held_elsewhere(s: &Setting, asked: Option<f64>) -> bool {
    gi_elsewhere_in(s, asked, gi_hold())
}

fn gi_elsewhere_in(s: &Setting, asked: Option<f64>, hold: GiHold) -> bool {
    hold != GiHold::Unasked && held_gi_in(s, asked, hold).is_some_and(|held| asked != Some(held))
}

/// The global illumination's hold, read once.
fn gi_hold() -> GiHold {
    static HELD: std::sync::OnceLock<GiHold> = std::sync::OnceLock::new();
    *HELD.get_or_init(|| GiHold::of(std::env::var(larp_game::settings::GI_ULTRA_HELD_ENV).ok().as_deref()))
}

/// Whether the options of [`larp_game::settings::HELD_WITH_RAYS_TOO`] (the local lights' ray
/// shadows) are held at their least with the host's rays too, read once: unless
/// `LARP_RT_LOCAL_SHADOWS_HELD` is `0` or `off` (FAVELA 23/12). Their programs translate with
/// ray queries since 10/12 and nothing has run them in the game: released, the title is given
/// what the settings say of the option, the menu stops saying it is held, and a change of it
/// waits for the next start ([`promoted`]). The log says so once, where it is released.
pub(crate) fn rays_too_held() -> bool {
    static HELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HELD.get_or_init(|| {
        let held = rays_too_held_of(std::env::var(larp_game::settings::RT_LOCAL_SHADOWS_HELD_ENV).ok().as_deref());
        if !held {
            tracing::info!(
                target: "larp_gpu::host",
                "ray tracing: {} released ({}=0): with the host's rays the title is given what the settings say of it \
                 (unset: held at low, as since 07/12); its programs are the shadow mask's CS_TraceShadowRays_*",
                larp_game::settings::RT_LOCAL_SHADOWS_KEY,
                larp_game::settings::RT_LOCAL_SHADOWS_HELD_ENV
            );
        }
        held
    })
}

/// [`rays_too_held`] of the variable's value: released by `0` and `off` alone.
fn rays_too_held_of(value: Option<&str>) -> bool {
    !matches!(value.map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off"))
}

/// Whether the title's structures' quality is held at its least without rays (FAVELA 22/12),
/// read once: as `LARP_BVH_QUALITY_HELD` says, else by itself ([`bvh_held_on`]).
fn bvh_quality_held() -> bool {
    static HELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HELD.get_or_init(|| {
        let asked = larp_core::switch::asked_by_pc(larp_game::settings::BVH_QUALITY_HELD_ENV);
        bvh_held_on(asked, larp_core::processor::usable())
    })
}

/// By itself only on a processor of few threads, the one the title's calls for those
/// structures weigh on. That the picture does not follow them is deduced: elsewhere the
/// quality stays as chosen until a photo shows it.
fn bvh_held_on(asked: Option<bool>, threads: usize) -> bool {
    asked.unwrap_or_else(|| larp_core::processor::few(threads))
}

/// The settings of this run, locked.
///
/// For test authors: a test that installs or changes [`STATE`] (through this,
/// or through [`applying`], [`asking`] or the menu's input), or reads or writes
/// [`LOD_WANT`], [`LOD_SCALE_AT`] or [`QUEUED`], must hold `test_globals()`
/// for its whole run. The harness runs tests on parallel threads, and this
/// lock alone does not keep another test's state from replacing its own.
fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Contract C10 (F10 input plan, 16/12): the last value of `key` the
/// settings file has (the menu's own keys: `mods_places`, the small
/// window's, ...); `None` before the file is loaded or without the key.
/// It takes the state's lock: for callers outside the menu only (the
/// menu, which holds that lock, reads `State::file` itself).
pub fn own_get(key: &str) -> Option<String> {
    state().as_ref()?.file.entries().filter(|e| e.key == key).last().map(|e| e.value.to_owned())
}

/// Contract C10: `key` set to `value` in the menu's own section of the
/// settings file, written with the menu's delayed writing (M-F6: 400 ms
/// after the last change of a burst, as the menu closes, before a restart
/// and at the title's end). It takes the state's lock: for callers outside
/// the menu only (the menu, which holds that lock, uses its own `write_own`).
pub fn own_set(key: &str, value: &str) {
    if let Some(s) = state().as_mut() {
        s.file.set_in(key, value, file::MENU_SECTION);
        menu::own_set_outside(s, key, value);
        menu::save_later(s, std::time::Instant::now());
    }
}

/// M-F6 and C10: what the menu or [`own_set`] left to write is written if
/// its time came. The hub's polls reach the menu's [`input`] (which does
/// this) even with the menu closed; this is for a caller without them.
pub fn save_due() {
    if let Some(s) = state().as_mut() {
        menu::save_due(s, Some(std::time::Instant::now()));
    }
}

/// Held by every test that installs [`STATE`] or reads or writes the LOD
/// hold's globals ([`LOD_WANT`], [`LOD_SCALE_AT`], [`QUEUED`]): the test
/// harness runs tests on parallel threads, and these are the process's.
/// (larpcity/larp 68ea643b.)
#[cfg(test)]
pub(crate) fn test_globals() -> std::sync::MutexGuard<'static, ()> {
    static HELD: Mutex<()> = Mutex::new(());
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The choice of `s` whose text is `value` (any case) or whose number it
/// is; `Some(None)` for `default`, `None` if it is neither.
fn parse(s: &Setting, value: &str) -> Option<Pick> {
    if value.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    // (the ray-tracing cores' choice is written `on`; `rt-cores` names it too)
    let value = if s.target == Target::HostRt && value.trim().eq_ignore_ascii_case("rt-cores") { "on" } else { value };
    // FAVELA (20/12): the FPS counter's words of before: `small` is the simple
    // view, and 2, the whole panel's number, the full one.
    let value = match value.trim().to_ascii_lowercase().as_str() {
        "small" if s.target == Target::FpsCounter => "simple",
        "2" if s.target == Target::FpsCounter => "full",
        _ if s.target == Target::FpsCounter => value.trim(),
        _ => value,
    };
    // FAVELA (13/12): the limit on the processor as `60` or `60%` too, taken up to the next
    // one offered (`larp_gpu::prep::cpu_limit_of`).
    let limit;
    let value = match value.trim().trim_end_matches('%').trim().parse::<u32>() {
        Ok(n) if s.target == Target::PrepCpuLimit => {
            limit = format!("{}%", larp_gpu::prep::cpu_limit_of(n));
            limit.as_str()
        }
        _ => value,
    };
    if let Some(i) = s
        .choices
        .iter()
        .position(|c| c.text.eq_ignore_ascii_case(value))
    {
        return Some(Some(i));
    }
    let n = value.parse::<f64>().ok()?;
    let n = if s.target == Target::FrameGeneration { legacy_frame_generation(n) } else { n };
    s.choices
        .iter()
        .position(|c| (c.value - n).abs() < 1e-4)
        .map(Some)
}

/// FAVELA: frame generation's number in the settings file as it was meant
/// when written: until 5x and 6x (whose counts are now 4 and 5) the numbers
/// 4 and 5 were dynamic and NVIDIA's dynamic, now
/// `larp_gpu::dlssfg::DYNAMIC` and `DYNAMIC_NVIDIA`. 5x and 6x are written
/// by their words.
fn legacy_frame_generation(n: f64) -> f64 {
    if (n - 4.0).abs() < 1e-4 {
        f64::from(larp_gpu::dlssfg::DYNAMIC)
    } else if (n - 5.0).abs() < 1e-4 {
        f64::from(larp_gpu::dlssfg::DYNAMIC_NVIDIA)
    } else {
        n
    }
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
            // (FAVELA 14/12: XeSS's number, the upscaler's and the generator's)
            "3" => Some(3.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // A strength from 0 to 1, or off.
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        // FAVELA (22/12): no variable of its own, the resolution's fixes it.
        Target::ScreenShape => None,
        // (no variable fixes it: `LARP_DISPLAY_MODE` is read by `larp_gpu::display_mode`)
        Target::DisplayMode => larp_gpu::DisplayMode::of(&text).map(larp_gpu::DisplayMode::value),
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
        // FAVELA: `ngx` or `streamline` (also `sl`, as larpcity/larp reads
        // `LARP_FG_BACKEND`), or 0 and 1.
        Target::FrameGenerationBackend => backend_value(&text),
        // One of the option's own values, by its text.
        Target::Reflex | Target::ReflexSleepLimit | Target::FpsCounter | Target::Console | Target::NeuralRendering => {
            s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value)
        }
        // FAVELA: `50%` or `50`, taken to the nearest offered at or above it.
        Target::PrepCpuLimit => text
            .trim()
            .trim_end_matches('%')
            .trim()
            .parse::<u32>()
            .ok()
            .map(|n| f64::from(larp_gpu::prep::cpu_limit_of(n))),
        // FAVELA: off (also `default`, 0) or on (1).
        Target::FrameWarp => larp_gpu::framewarp::word(&text).map(f64::from),
        // FAVELA (13/12): (no variable: `larp_gpu::hdr` reads `LARP_HDR*` itself, at the start)
        Target::Hdr(_) => None,
        // FAVELA (16/12): no variable fixes an experiment's line (its own variable is what it sets).
        Target::Experiment(..) => None,
        // FAVELA (19/12): one of the panel's choices, or its percentage without the sign.
        Target::Overlay(OverlayPart::Opacity | OverlayPart::Size) => {
            let t = text.trim().trim_end_matches('%').trim();
            t.parse::<f64>().ok().and_then(|n| s.choices.iter().find(|c| c.value == n)).map(|c| c.value)
        }
        Target::Overlay(OverlayPart::Position | OverlayPart::Graph) => {
            s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value)
        }
        Target::RainFix => match crate::rainfix::asked(Some(&text)) {
            crate::rainfix::Asked::On => Some(1.0),
            // (Ready in the game and the menu's to choose: nothing is fixed.)
            crate::rainfix::Asked::Live => return None,
            crate::rainfix::Asked::Off => matches!(text.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no").then_some(0.0),
        },
        // Off or on, by the text or as 0 and 1.
        Target::Camera(_) | Target::VramTrim | Target::AntiLag | Target::Xell | Target::FirstPerson | Target::RayReconstruction => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // FAVELA: one of the option's percentages (`50%`), or the same
        // number without its sign (`50`).
        Target::CrowdDensity | Target::TrafficDensity => density_value(s, &text),
        // (no variable sets the draw scale; its percentages as the densities')
        Target::DrawScale => density_value(s, &text),
        // FAVELA: the gameplay mechanics (`crate::mechanics`).
        Target::Mechanic(m) => mechanic_env_value(s, m, &text),
        // Off, or one of the option's rates (0 is off).
        Target::AntiLagMaxFps => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().and_then(|n| s.choices.iter().find(|c| c.value == n)).map(|c| c.value),
        },
        // The same, or the variable's numbers: 0 none, 1 or 2 one picture
        // to each frame, 3 two, 4 three, 5 four, 6 five (the rate: 2x to
        // 6x); `dynamic` (or `dyn`) as many as reach the target (FAVELA).
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            "5" => Some(4.0),
            "6" => Some(5.0),
            t if t.eq_ignore_ascii_case("dyn") => Some(f64::from(larp_gpu::dlssfg::DYNAMIC)),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // `monitor` (or 0), the monitor's refresh, or a rate from 30 to 1000
        // (FAVELA).
        Target::FrameGenerationTarget => match text.trim() {
            t if t.eq_ignore_ascii_case("monitor") || t == "0" => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (30.0..=1000.0).contains(v)).map(f64::round),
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

/// FAVELA: a density's value of a variable's text: one of the option's
/// choices by its text (`50%`), or by its percentage without the sign
/// (`50`); anything else is none.
fn density_value(s: &Setting, text: &str) -> Option<f64> {
    let t = text.trim();
    let percent = t.strip_suffix('%').unwrap_or(t).trim();
    s.choices
        .iter()
        .find(|c| c.text.eq_ignore_ascii_case(t))
        .or_else(|| {
            let n: f64 = percent.parse().ok()?;
            s.choices.iter().find(|c| (c.value * 100.0 - n).abs() < 1e-6)
        })
        .map(|c| c.value)
}

/// FAVELA: the value of a gameplay mechanic's variable (`crate::mechanics`): a field of view by
/// its degrees (one of the row's), the vehicle camera's auto-center by its word (`on`, `auto`,
/// `off`; also 1 and 0, as `LARP_VEHICLE_AUTO_CENTER` of mouse and keyboard read them, and `true`
/// and `false`), the cinema bars by `off` or `on` (0 and 1).
fn mechanic_env_value(s: &Setting, m: Mechanic, text: &str) -> Option<f64> {
    let t = text.trim();
    let by_text = || s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value);
    match m {
        Mechanic::Fov(_) => t.parse::<f64>().ok().and_then(|n| s.choices.iter().find(|c| (c.value - n).abs() < 1e-4)).map(|c| c.value),
        Mechanic::VehicleAutoCenter => match t.to_ascii_lowercase().as_str() {
            "1" | "true" => Some(0.0),
            "0" | "false" => Some(2.0),
            _ => by_text(),
        },
        Mechanic::NoLetterbox => match t {
            "0" => Some(0.0),
            "1" => Some(1.0),
            _ => by_text(),
        },
        Mechanic::HudPlacement => by_text(),
    }
}

/// FAVELA: the frame generation backend's value of a word (`LARP_FG_BACKEND`):
/// 0 ours (`ngx`, `0`), 1 Streamline (`streamline`, `sl`, `1`), 2 XeSS-FG
/// (`xess`, `xefg`, `2`; 14/12). Read by `larp_gpu::slfg::backend_word` and
/// `larp_gpu::xefg::backend_word`, the readers of the variable there, so the
/// two never differ.
fn backend_value(text: &str) -> Option<f64> {
    let word = Some(std::ffi::OsStr::new(text));
    if larp_gpu::xefg::backend_word(word) == Some(true) {
        return Some(2.0);
    }
    larp_gpu::slfg::backend_word(word).map(|streamline| if streamline { 1.0 } else { 0.0 })
}

/// Gives the layer the value of one of its own options that takes effect
/// while the title runs (`None`: its default); nothing for the others. A
/// change of this run (the menu, the settings' API).
fn ours(target: Target, value: Option<f64>) {
    ours_from(target, value, larp_gpu::DisplayFrom::Menu);
}

/// [`ours`], from `from`: the display mode takes the settings file's value at
/// the start, or read again, otherwise than the menu's
/// (`larp_gpu::display_mode`).
fn ours_from(target: Target, value: Option<f64>, from: larp_gpu::DisplayFrom) {
    use larp_gpu::reflex::{self, Mode};
    match target {
        Target::Reflex => reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::ReflexSleepLimit => reflex::set_sleep_limit(value.unwrap_or(0.0)),
        Target::AntiLag => larp_gpu::antilag::set(value == Some(1.0)),
        Target::FrameWarp => larp_gpu::framewarp::set(value == Some(1.0)),
        // FAVELA (14/12): on unless asked off (its default, as before the option).
        Target::Xell => larp_gpu::xefg::ask_xell(value != Some(0.0)),
        Target::FirstPerson => crate::firstperson::set(value == Some(1.0)),
        Target::CrowdDensity => crate::population::set(crate::population::Group::Crowd, value),
        Target::TrafficDensity => crate::population::set(crate::population::Group::Traffic, value),
        Target::Mechanic(m) => crate::mechanics::set(m, value),
        Target::AntiLagMaxFps => larp_gpu::antilag::set_max_fps(value.unwrap_or(0.0) as u32),
        Target::FrameGeneration => {
            larp_gpu::dlssfg::ask(value.unwrap_or(0.0) as u32);
        }
        Target::FrameGenerationTarget => larp_gpu::dlssfg::ask_target(value.unwrap_or(0.0) as u32),
        Target::Upscaler => larp_gpu::dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => larp_gpu::dlss::ask_scale(value.unwrap_or(0.5)),
        Target::Sharpening => larp_gpu::sharpen::ask(value.unwrap_or(0.0)),
        // FAVELA: on only where asked (`larp_gpu::rr`); no line and no
        // `LARP_DLSS_RR` leaves it to vodka's `LARP_RR`, else off.
        Target::RayReconstruction => larp_gpu::rr::ask(value.map(|v| v == 1.0)),
        Target::Exposure => larp_gpu::planes::ask_exposure(value.unwrap_or(0.0)),
        Target::Ambient => larp_gpu::ambient::ask(value),
        Target::DisplayMode => larp_gpu::ask_display_mode(value.and_then(larp_gpu::DisplayMode::of_value), from),
        Target::FrameGenerator => larp_gpu::dlssfg::ask_generator(value.map(|v| v as u32)),
        // Taken when the host device is made (later: at the next start).
        Target::FrameGenerationBackend => {
            larp_gpu::slfg::ask_backend(value == Some(1.0));
            // FAVELA (14/12): XeSS-FG, taken when the swap chain is first made.
            larp_gpu::xefg::ask_backend(value == Some(2.0));
        }
        // FAVELA: DLSS 5's word, taken at the start (`larp_gpu::nr`).
        Target::NeuralRendering => larp_gpu::nr::ask(value.map(|v| v == 1.0)),
        Target::TextureDetail => larp_gpu::cardmem::ask_texture_drop(value.unwrap_or(0.0) as u32),
        Target::Language => {
            const LANG_TAGS: [&str; 8] = ["en", "de", "fr", "pl", "tr", "zh-CN", "zh-TW", "pt-BR"];
            let tag = match value {
                Some(v) if v >= 0.0 => LANG_TAGS.get(v as usize).copied(),
                _ => None,
            };
            larp_core::i18n::set_language(tag);
        }
        // FAVELA (20/12): at the start a run being measured shows none (`LARP_PERF_OVERLAY=0`).
        Target::FpsCounter if matches!(from, larp_gpu::DisplayFrom::Startup) => larp_gpu::overlay::perf::start(value.map(|v| v as u32)),
        Target::FpsCounter => larp_gpu::overlay::perf::set(value.map(|v| v as u32)),
        // FAVELA (19/12): taken at the title's first program, the aiming one before the title runs
        // (later: at the next start); kept unless asked out.
        Target::Camera(effect) => {
            use larp_gpu::camera::{Effect, ask};
            let kept = value != Some(0.0);
            match effect {
                CameraEffect::Vignette => ask(Effect::Vignette, kept),
                CameraEffect::DarkEdges => ask(Effect::DarkEdges, kept),
                CameraEffect::HeatHaze => ask(Effect::HeatHaze, kept),
                CameraEffect::DepthOfField => ask(Effect::DepthOfField, kept),
                CameraEffect::AimVignette => crate::mechanics::aimvignette::keep(kept),
            }
        }
        Target::Overlay(part) => {
            let v = value.map(|v| v as u32);
            match part {
                OverlayPart::Position => larp_gpu::overlay::ask_position(v.unwrap_or(0)),
                OverlayPart::Opacity => larp_gpu::overlay::ask_opacity(v.unwrap_or(100)),
                OverlayPart::Size => larp_gpu::overlay::ask_size(v.unwrap_or(100)),
                OverlayPart::Graph => larp_gpu::overlay::perf::ask_graph(v.unwrap_or(1)),
            }
        }
        Target::VramTrim => larp_gpu::cardmem::ask_trim(value == Some(1.0)),
        // (Not set: what `LARP_RAIN_FIX` starts with.)
        Target::RainFix => crate::rainfix::choose(value.map(|v| v == 1.0)),
        Target::PrepCpuLimit => larp_gpu::prep::set_cpu_limit(value.map_or(100, |v| v as u32)),
        // FAVELA (13/12): taken once, when the swap chain is made (later: at the next start);
        // a variable that is set wins there (`larp_gpu::hdr`).
        Target::Hdr(HdrPart::Output) => larp_gpu::hdr::ask_output(value.map(|v| v == 1.0)),
        Target::Hdr(HdrPart::MaxNits) => larp_gpu::hdr::ask_max_nits(value.map(|v| v as u32)),
        Target::Hdr(HdrPart::PaperWhite) => larp_gpu::hdr::ask_paper_white(value.map(|v| v as u32)),
        // The console and the host's ray tracing are read once, before the title starts
        // ([`console`], [`host_rt`]).
        // FAVELA (16/12): the experiments too, before the title starts ([`apply_experiments`]).
        Target::Console
        | Target::HostRt
        | Target::Experiment(..)
        | Target::Field { .. }
        | Target::OutputSize { .. }
        | Target::ScreenShape
        | Target::DrawScale => {}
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
/// FAVELA (16/12, build de teste do dono): the experiments' lines of the settings file
/// (`[experimentos]`, [`Target::Experiment`]) that are on, as the variables they name: each set
/// to its value unless the environment already has it (a variable that is set wins). Call once,
/// before the title starts and before any translation reads a switch (`larp run`). Returns the
/// variables set, for the log.
pub fn apply_experiments(settings: &Path) -> Vec<(&'static str, &'static str)> {
    let text = std::fs::read_to_string(settings).unwrap_or_default();
    let on: Vec<(&'static str, &'static str)> = SETTINGS
        .iter()
        .filter_map(|s| match s.target {
            Target::Experiment(var, value) => Some((s.key, var, value)),
            _ => None,
        })
        .filter(|(key, _, _)| experiment_on(layer_value_in(&text, key).as_deref()))
        .map(|(_, var, value)| (var, value))
        .collect();
    let picked = experiments_to_set(&on, |var| std::env::var_os(var).is_some());
    for &(var, value) in &picked {
        // SAFETY (edition 2024 wording): called once at the start of `larp run`, before the
        // title's threads and the host's workers exist.
        #[allow(unused_unsafe)]
        unsafe {
            std::env::set_var(var, value);
        }
    }
    picked
}

/// An experiment's line is on: `on` (or 1, true, yes).
fn experiment_on(value: Option<&str>) -> bool {
    value.map(str::trim).is_some_and(|v| v == "1" || ["on", "true", "yes"].iter().any(|w| v.eq_ignore_ascii_case(w)))
}

/// The experiments that are on (`on`: variable and value) that are to be set: not one the
/// environment already has (`set`), and not `LARP_LIST_WORD_ROOT` with `LARP_INLINE_SHIFTS`
/// (the two do not join yet: the root constant would miss the shift bits; with the shifts on and
/// the root constant's variable unset, the translator turns it off itself).
fn experiments_to_set(on: &[(&'static str, &'static str)], set: impl Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    let shifts = on.iter().any(|&(v, _)| v == "LARP_INLINE_SHIFTS") || set("LARP_INLINE_SHIFTS");
    on.iter()
        .copied()
        .filter(|&(var, _)| !set(var))
        .filter(|&(var, _)| !(shifts && var == "LARP_LIST_WORD_ROOT"))
        .collect()
}

#[cfg(test)]
mod experiment_tests {
    use super::{Path, experiment_on, experiments_to_set, layer_value_in, SETTINGS, Target};

    #[test]
    fn experiments_are_off_by_default_and_a_set_variable_wins() {
        assert!(!experiment_on(None));
        assert!(!experiment_on(Some("default")));
        assert!(!experiment_on(Some("off")));
        assert!(experiment_on(Some("on")));
        assert!(experiment_on(Some(" 1 ")));
        let text = "[experimentos]\nexp_wait_merge = on\nexp_rq_branch = default\n";
        assert_eq!(layer_value_in(text, "exp_wait_merge").as_deref(), Some("on"));
        let on = [("LARP_WAIT_MERGE", "1"), ("LARP_RQ_BRANCH", "1")];
        assert_eq!(experiments_to_set(&on, |_| false), on.to_vec());
        assert_eq!(experiments_to_set(&on, |v| v == "LARP_WAIT_MERGE"), vec![("LARP_RQ_BRANCH", "1")]);
        let both = [("LARP_INLINE_SHIFTS", "1"), ("LARP_LIST_WORD_ROOT", "1")];
        assert_eq!(experiments_to_set(&both, |_| false), vec![("LARP_INLINE_SHIFTS", "1")]);
    }

    #[test]
    fn every_experiment_is_a_switch_at_start_off_by_default() {
        let exps: Vec<_> = SETTINGS.iter().filter(|s| matches!(s.target, Target::Experiment(..))).collect();
        assert!(exps.len() >= 10);
        for s in exps {
            assert!(s.key.starts_with("exp_"), "{}", s.key);
            assert_eq!(s.page, larp_game::settings::Page::Experiments, "{}", s.key);
            assert!(matches!(s.when, larp_game::settings::When::Start(_)), "{}", s.key);
            assert_eq!(s.target.layer_default(), Some("off"));
            let Target::Experiment(var, _) = s.target else { unreachable!() };
            assert!(var.starts_with("LARP_"), "{var}");
        }
    }

    /// FAVELA (22/12): an experiment whose variable no code of the engine names would be a line
    /// that does nothing: every one of them is in a source other than the options' own table.
    #[test]
    fn every_experiment_s_variable_is_read_by_the_engine() {
        fn sources(dir: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    if path.file_name().is_none_or(|n| n != "target") {
                        sources(&path, out);
                    }
                } else if path.extension().is_some_and(|x| x == "rs") && !path.ends_with("settings.rs") && !path.ends_with("tests.rs") {
                    out.push(std::fs::read_to_string(&path).unwrap_or_default());
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut all = Vec::new();
        for dir in ["crates", "apps"] {
            sources(&root.join(dir), &mut all);
        }
        for s in SETTINGS {
            let Target::Experiment(var, _) = s.target else { continue };
            let named = format!("\"{var}\"");
            assert!(all.iter().any(|t| t.contains(&named)), "{}: no code reads {var}", s.key);
        }
    }
}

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

/// The name of the native mode (a render of the output's size) under
/// `upscaler` (`larp_gpu::dlss` `OWN`, `DLSS`, `FSR`): the title's own
/// temporal anti-aliasing at 100%, DLAA, or FSR Native AA.
fn native_key(upscaler: u32) -> &'static str {
    match upscaler {
        larp_gpu::dlss::DLSS => "menu.choice.native_dlaa",
        larp_gpu::dlss::FSR => "menu.choice.native_fsr",
        larp_gpu::dlss::XESS => "menu.choice.native_xess",
        _ => "menu.choice.native_own",
    }
}

fn display_choice(target: Target, text: &str) -> String {
    if target == Target::Language {
        return larp_core::i18n::language_name(text).unwrap_or(text).to_owned();
    }
    // FAVELA: a field of view's degrees.
    if matches!(target, Target::Mechanic(Mechanic::Fov(_))) && text.parse::<u32>().is_ok() {
        return format!("{text}°");
    }
    let key = match text {
        // Names, the same in every language.
        "series-x" => return "Xbox Series X".to_owned(),
        "series-s" => return "Xbox Series S".to_owned(),
        // Native is three things, by the upscaler asked now (FAVELA 12/12).
        "native" if target == Target::UpscalerScale => Some(native_key(larp_gpu::dlss::asked_kind())),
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
        "fine quality" => Some("menu.choice.fine_quality"),
        "high quality" => Some("menu.choice.high_quality"),
        "ultra quality" => Some("menu.choice.ultra_quality"),
        "boost" => Some("menu.choice.boost"),
        "simple" => Some("menu.choice.simple"),
        "detailed" => Some("menu.choice.detailed"),
        "full" if target == Target::FpsCounter => Some("menu.choice.super_detailed"),
        "full" => Some("menu.choice.full"),
        "small" => Some("menu.choice.small"),
        "1 level down" => Some("menu.choice.1_level_down"),
        "2 levels down" => Some("menu.choice.2_levels_down"),
        "auto" => Some("menu.choice.auto"),
        "dynamic" => Some("menu.choice.dynamic"),
        "dynamic_nvidia" => Some("menu.choice.dynamic_nvidia"),
        // (names, the same in every language)
        "ngx" => return "NGX".to_owned(),
        "streamline" => return "Streamline".to_owned(),
        // (FAVELA 14/12: Intel's name for it)
        "xess" => return "XeSS".to_owned(),
        "monitor" => Some("menu.choice.monitor"),
        // (FAVELA 14/12: the frame-rate cap's, the title's most: 144)
        larp_game::settings::FRAME_RATE_UNLIMITED => Some("menu.choice.unlimited"),
        "fullscreen" => Some("menu.choice.fullscreen"),
        "borderless" => Some("menu.choice.borderless"),
        "windowed" => Some("menu.choice.windowed"),
        // FAVELA (19/12): the panel's corner and graph.
        "top_left" => Some("menu.choice.top_left"),
        "top_right" => Some("menu.choice.top_right"),
        "bottom_left" => Some("menu.choice.bottom_left"),
        "bottom_right" => Some("menu.choice.bottom_right"),
        "edges" => Some("menu.choice.edges"),
        "center" => Some("menu.choice.center"),
        "12s" => Some("menu.choice.12s"),
        "frames" => Some("menu.choice.frames"),
        // FAVELA: the game's own (a gameplay mechanic's default).
        "game" => Some("menu.choice.game"),
        _ => None,
    };
    key.map_or_else(|| text.to_owned(), |k| larp_core::i18n::text(k).to_owned())
}

/// [`status`] of an option of this run: the title's TAA kept by the lines rendered says so, where
/// that is what decides it.
fn status_of(o: &Opt) -> String {
    if o.def.key == "taa" && o.written().is_none() && larp_gpu::dlss::external_active() && taa_kept_by_lines() {
        return larp_core::i18n::text("status.taa_kept")
            .replace("{lines}", &larp_gpu::dlss::context_lines().to_string())
            .replace("{below}", &taa_below().to_string());
    }
    if gi_held_elsewhere(o.def, o.written()) {
        return larp_core::i18n::text("status.gi_ultra_held").to_owned();
    }
    status(o.def)
}

/// How an option stands, where the layer can say: a line for the menu, empty
/// with nothing to say.
fn status(def: &Setting) -> String {
    ray_status(def, larp_gpu::host_ray_tracing(), rays_too_held())
        .map_or_else(|| ours_status(def.target), |key| larp_core::i18n::text(key).to_owned())
}

/// The text's key for a ray-tracing option of the title's that waits (FAVELA): for the host's
/// rays (`rays` false: with no ray that meets anything it only takes time from the card), or,
/// while it is held with them too (`too`, [`rays_too_held`]), for its release.
fn ray_status(def: &Setting, rays: bool, too: bool) -> Option<&'static str> {
    if !rays {
        return (def.key.starts_with("rt_") || def.key == "bvh_quality").then_some("status.rt_absent");
    }
    (too && larp_game::settings::HELD_WITH_RAYS_TOO.contains(&def.key)).then_some("status.rt_not_yet")
}

/// How one of the layer's own options stands, where it can say: a line
/// for the menu, empty with nothing to say.
fn ours_status(target: Target) -> String {
    match target {
        Target::Reflex => larp_gpu::reflex::status(),
        Target::ReflexSleepLimit => larp_gpu::reflex::sleep_limit_status(),
        Target::AntiLag => larp_gpu::antilag::status(),
        Target::FrameWarp => larp_gpu::framewarp::status(),
        Target::Xell => larp_gpu::xefg::xell_status(),
        Target::FirstPerson => crate::firstperson::status(),
        Target::CrowdDensity => crate::population::status(crate::population::Group::Crowd),
        Target::TrafficDensity => crate::population::status(crate::population::Group::Traffic),
        Target::Mechanic(m) => crate::mechanics::status(m),
        Target::AntiLagMaxFps => String::new(),
        Target::FrameGeneration => larp_gpu::dlssfg::status(),
        Target::FrameGenerationTarget => larp_gpu::dlssfg::target_status(),
        Target::Upscaler | Target::UpscalerScale => larp_gpu::dlss::status(),
        Target::Sharpening => larp_gpu::sharpen::status(),
        Target::RayReconstruction => larp_gpu::rr::status(),
        Target::Exposure => larp_gpu::planes::exposure_status(),
        Target::Ambient => larp_gpu::ambient::status(),
        Target::DisplayMode => larp_gpu::display_mode_status(),
        Target::FrameGenerator => larp_gpu::dlssfg::status(),
        Target::FrameGenerationBackend => larp_gpu::xefg::backend_status().unwrap_or_else(larp_gpu::slfg::backend_status),
        Target::NeuralRendering => larp_gpu::nr::status(),
        Target::TextureDetail => larp_gpu::cardmem::texture_drop_status(),
        Target::Camera(CameraEffect::AimVignette) => crate::mechanics::aimvignette::status(),
        Target::RainFix if crate::rainfix::online() => larp_core::i18n::text("status.rain_online").to_owned(),
        Target::Camera(_)
        | Target::Overlay(_)
        | Target::VramTrim
        | Target::RainFix
        | Target::Language
        | Target::FpsCounter
        | Target::PrepCpuLimit
        | Target::Console
        | Target::HostRt
        | Target::Hdr(_)
        | Target::Experiment(..)
        | Target::Field { .. }
        | Target::OutputSize { .. }
        | Target::ScreenShape
        | Target::DrawScale => String::new(),
    }
}

/// The settings file's keys that are the layer's own and no option of the
/// menu: `larp run` reads them before the title starts ([`layer_value`]).
pub const LAYER_KEYS: &[&str] = &["pipeline_cache_dir", "keep_graphics_pipelines"];

/// The settings file's keys that are the F10 menu's own and no option of the
/// title's: the pad's chord that opens it, and how long it is held (its
/// Controle tab writes them, in their own section, `file::MENU_SECTION`), and
/// the mods kept on top of the mods' tab, the small window of mods' keys
/// and the ping beside the fps counter (0.6.12 wrote these four and the
/// ping but read them back as unknown keys, with a warning each).
/// FAVELA (F10 input plan, M-F3, M-F7): and the menu's own options of its
/// "Teclado e mouse" and Controle tabs (`menu::OWN_KEYS`).
pub const MENU_KEYS: &[&str] = &MENU_KEYS_ALL;

const MENU_KEYS_BASE: [&str; 16] = [
    menu::CHORD_KEY,
    menu::HOLD_KEY,
    menu::FAVORITES_KEY,
    menu::WINDOW_KEY,
    menu::WINDOW_SIDE,
    menu::WINDOW_PAD,
    menu::WINDOW_HOLD,
    menu::PING_KEY,
    menu::CALM_KEY,
    menu::TAB_KEY,
    menu::GROUPS_KEY,
    menu::WINDOW_SCALE,
    menu::WINDOW_OPACITY,
    menu::WINDOW_PLACE,
    crate::mods_janela::RECENT_KEY,
    crate::mods_engine::PLACES_KEY,
];

const MENU_KEYS_ALL: [&str; MENU_KEYS_BASE.len() + menu::OWN_KEYS.len()] = {
    let mut all = [""; MENU_KEYS_BASE.len() + menu::OWN_KEYS.len()];
    let mut i = 0;
    while i < MENU_KEYS_BASE.len() {
        all[i] = MENU_KEYS_BASE[i];
        i += 1;
    }
    let mut j = 0;
    while j < menu::OWN_KEYS.len() {
        all[MENU_KEYS_BASE.len() + j] = menu::OWN_KEYS[j];
        j += 1;
    }
    all
};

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
    use super::{GiHold, LAYER_KEYS, SETTINGS, console_of, file, gi_elsewhere_in, gi_held_elsewhere, gi_hold, held_gi_in, held_gi_option, held_ray_in, held_ray_option, host_rt_of, layer_value_in, ray_status, rays_too_held, rays_too_held_of};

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

    /// FAVELA 12/12: native is named by the upscaler it runs under, and
    /// every other mode keeps its name.
    #[test]
    fn native_is_named_by_its_upscaler() {
        use larp_core::i18n::text;
        use larp_gpu::dlss::{DLSS, FSR, OWN};
        assert_eq!(super::native_key(OWN), "menu.choice.native_own");
        assert_eq!(super::native_key(DLSS), "menu.choice.native_dlaa");
        assert_eq!(super::native_key(FSR), "menu.choice.native_fsr");
        let def = SETTINGS.iter().find(|s| s.key == "upscaler_mode").unwrap();
        assert!(def.choices.iter().any(|c| c.text == "native" && c.value == 1.0));
        // (in the tests neither DLSS nor FSR is ready: the title's own answers)
        assert_eq!(super::display_choice(def.target, "native"), text("menu.choice.native_own"));
        assert_eq!(super::display_choice(def.target, "quality"), text("menu.choice.quality"));
        for key in ["menu.choice.native_own", "menu.choice.native_dlaa", "menu.choice.native_fsr"] {
            assert!(larp_core::i18n::lookup(key).is_some_and(|t| t.contains("100%")), "{key}");
        }
        // (another option's `native`, if one had it, is not the upscaler's)
        assert_eq!(super::display_choice(larp_game::settings::Target::Sharpening, "native"), "native");
    }

    #[test]
    fn the_titles_ray_options_are_held_only_without_rays() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        for (key, _) in larp_game::settings::HELD_WITHOUT_RAYS {
            // (each held at one of its own values: the first, the least the title takes)
            let least = Some(of(key).choices[0].value);
            assert_eq!(held_ray_in(of(key), false, true, true), least, "{key}");
            let too = larp_game::settings::HELD_WITH_RAYS_TOO.contains(key);
            assert_eq!(held_ray_in(of(key), true, true, true), least.filter(|_| too), "{key}");
            // (the hold with the rays released: none is held with them, each still without)
            assert_eq!(held_ray_in(of(key), true, true, false), None, "{key}");
            assert_eq!(held_ray_in(of(key), false, true, false), least, "{key}");
        }
        for rays in [false, true] {
            assert_eq!(held_ray_option(of("taa"), rays), None);
            assert_eq!(held_ray_option(of(larp_game::settings::HOST_RT_KEY), rays), None);
        }
    }

    /// The local lights' traced shadow mask has run in no game yet (its programs translate
    /// since 10/12): unless its hold is released, the title is never asked for it, with the
    /// host's rays either. The other three are released by them. The tests run without
    /// `LARP_RT_LOCAL_SHADOWS_HELD` in the environment, so the hold stands.
    #[test]
    fn the_local_lights_ray_shadows_stay_at_their_least_with_rays() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        assert!(rays_too_held());
        assert_eq!(held_ray_option(of("rt_local_shadows"), true), Some(0.0));
        for key in ["rt_lod_light_shadows", "rt_dynamic_shadows", "rt_directional_shadows"] {
            assert_eq!(held_ray_option(of(key), true), None, "{key}");
        }
        // (each is one the layer knows how to hold)
        for key in larp_game::settings::HELD_WITH_RAYS_TOO {
            assert!(larp_game::settings::HELD_WITHOUT_RAYS.iter().any(|h| h.0 == *key), "{key}");
        }
        // The menu says so of that option, and nothing of those that act.
        assert!(!ray_status(of("rt_local_shadows"), true, true).unwrap().is_empty());
        assert_ne!(ray_status(of("rt_local_shadows"), true, true), ray_status(of("rt_local_shadows"), false, true));
        assert_eq!(ray_status(of("rt_directional_shadows"), true, true), None);
        assert!(ray_status(of("rt_directional_shadows"), false, true).is_some());
        assert!(ray_status(of("bvh_quality"), false, true).is_some());
        assert_eq!(ray_status(of("bvh_quality"), true, true), None);
        assert_eq!(ray_status(of("taa"), false, true), None);
    }

    /// FAVELA (23/12): `LARP_RT_LOCAL_SHADOWS_HELD=0` (or `off`) releases that hold, and
    /// nothing else does: with the host's rays the title is then given what the settings say
    /// of the local lights' ray shadows, the menu says nothing of a hold, and a change of the
    /// option waits for the next start. Without the host's rays it is held as every ray option.
    #[test]
    fn the_local_lights_ray_shadows_are_released_by_their_switch_alone() {
        for held in [None, Some(""), Some("1"), Some("on"), Some("low"), Some("no"), Some("false")] {
            assert!(rays_too_held_of(held), "{held:?}");
        }
        for released in ["0", "off", " OFF ", "Off"] {
            assert!(!rays_too_held_of(Some(released)), "{released:?}");
        }
        let local = SETTINGS.iter().find(|s| s.key == larp_game::settings::RT_LOCAL_SHADOWS_KEY).unwrap();
        assert_eq!(held_ray_in(local, true, true, false), None, "released: as the settings say");
        assert_eq!(held_ray_in(local, true, false, false), None);
        assert_eq!(held_ray_in(local, false, true, false), Some(0.0), "no rays: at its least all the same");
        assert_eq!(ray_status(local, true, false), None, "released: the menu says nothing of a hold");
        assert_eq!(ray_status(local, false, false), Some("status.rt_absent"));
        // (held, the row's own `when`; the one a released option takes waits for a start)
        assert_eq!(super::promoted(local), local.when);
        assert!(matches!(larp_game::settings::RT_LOCAL_SHADOWS_WHEN, larp_game::settings::When::Start(_)));
    }

    /// FAVELA (23/12): ultra asked for is given as asked, and only no level asked
    /// for is given "high"; the menu says nothing of either. `1` is the hold as it
    /// was from 18/12: ultra at "high" too, and the menu says so. The tests run
    /// without `LARP_GI_ULTRA_HELD` in the environment.
    #[test]
    fn a_global_illumination_of_ultra_runs_as_asked() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        let gi = of(larp_game::settings::GI_QUALITY_KEY);
        assert_eq!(gi_hold(), GiHold::Unasked);
        assert_eq!(held_gi_option(gi, Some(3.0)), None);
        assert_eq!(held_gi_option(gi, None), Some(2.0));
        assert_eq!(held_gi_option(of("taa"), Some(3.0)), None);
        assert!(!gi_held_elsewhere(gi, Some(3.0)) && !gi_held_elsewhere(gi, None));
        assert_eq!(held_gi_in(gi, Some(3.0), GiHold::Above), Some(2.0));
        assert_eq!(held_gi_in(gi, None, GiHold::Above), Some(2.0));
        assert_eq!(held_gi_in(of("taa"), Some(3.0), GiHold::Above), None);
        assert!(gi_elsewhere_in(gi, Some(3.0), GiHold::Above) && gi_elsewhere_in(gi, None, GiHold::Above));
        assert!(larp_core::i18n::lookup("status.gi_ultra_held").is_some_and(|t| !t.is_empty()));
    }

    /// FAVELA (22/12): the hold is a ceiling. "low" and "medium" reach the title as asked
    /// (raised to "high", the profiles below High gave no time back), and the menu says
    /// nothing of them; `all` is the hold as it was, `0` none.
    #[test]
    fn a_lower_global_illumination_is_given_as_asked() {
        let gi = SETTINGS.iter().find(|s| s.key == larp_game::settings::GI_QUALITY_KEY).unwrap();
        let value = |text: &str| gi.choices.iter().find(|c| c.text == text).map(|c| c.value);
        assert!(value("low").is_some() && value("medium").is_some());
        for text in ["low", "medium"] {
            assert_eq!(held_gi_option(gi, value(text)), None, "{text}");
            assert!(!gi_held_elsewhere(gi, value(text)), "{text}");
            assert_eq!(held_gi_in(gi, value(text), GiHold::All), value("high"), "{text}");
        }
        assert!(!gi_held_elsewhere(gi, value("high")), "high runs as asked");
        for text in ["low", "medium", "high", "ultra"] {
            assert_eq!(held_gi_in(gi, value(text), GiHold::Off), None, "{text}");
        }
        // (23/12: unset holds no level asked for; the hold as it was until 0.6.26 is `1`.)
        assert_eq!(GiHold::of(None), GiHold::Unasked);
        assert_eq!(GiHold::of(Some("1")), GiHold::Above);
        assert_eq!(GiHold::of(Some(" OFF ")), GiHold::Off);
        assert_eq!(GiHold::of(Some("0")), GiHold::Off);
        assert_eq!(GiHold::of(Some("all")), GiHold::All);
    }

    /// FAVELA (22/12): without the host's rays no structure is made, so where it is held the
    /// title is asked for the least work on them; with them, what is chosen.
    #[test]
    fn the_structures_quality_is_held_at_its_least_without_rays() {
        let bvh = SETTINGS.iter().find(|s| s.key == larp_game::settings::BVH_QUALITY_KEY).unwrap();
        assert_eq!(held_ray_in(bvh, false, true, true), Some(0.0));
        for rays in [false, true] {
            assert_eq!(held_ray_in(bvh, rays, false, true), None);
        }
        assert_eq!(held_ray_in(bvh, true, true, true), None);
        // (the others are held without rays whatever is said of this one)
        let shadows = SETTINGS.iter().find(|s| s.key == "rt_directional_shadows").unwrap();
        assert_eq!(held_ray_in(shadows, false, false, true), Some(0.0));
    }

    /// FAVELA (22/12): by itself on a processor of few threads alone; the one this project is
    /// measured on (24) is given what is chosen, and a word said wins on any.
    #[test]
    fn the_structures_quality_is_held_by_itself_on_a_processor_of_few_threads() {
        for (threads, held) in [(4, true), (12, true), (13, false), (16, false), (24, false)] {
            assert_eq!(super::bvh_held_on(None, threads), held, "{threads}");
            assert!(super::bvh_held_on(Some(true), threads), "{threads}");
            assert!(!super::bvh_held_on(Some(false), threads), "{threads}");
        }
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

    /// The keys the file has that are no option and are not said unknown.
    #[test]
    fn the_keys_of_others_are_passed_over_and_no_option_is_one() {
        for key in [super::api::LAUNCHER_PROFILE_KEY, "profile", larp_game::profiles::KEPT_KEY, crate::voz::CHAVE] {
            assert!(super::of_others(key), "{key}");
        }
        assert!(LAYER_KEYS.iter().chain(super::MENU_KEYS).all(|key| super::of_others(key)));
        assert!(!super::of_others("profil"));
        assert!(SETTINGS.iter().all(|s| !super::of_others(s.key)));
    }

    #[test]
    fn layer_keys_are_no_menu_options_and_the_default_file_has_each() {
        let text = file::default_text();
        for key in LAYER_KEYS {
            assert!(SETTINGS.iter().all(|s| s.key != *key), "{key} is also an option");
            assert_eq!(layer_value_in(&text, key).as_deref(), Some("default"), "{key}");
        }
        // The menu's own keys too, and none is a layer's.
        for key in super::MENU_KEYS {
            assert!(SETTINGS.iter().all(|s| s.key != *key) && !LAYER_KEYS.contains(key), "{key}");
            assert_eq!(layer_value_in(&text, key).as_deref(), Some("default"), "{key}");
        }
    }

    /// AMD's Anti-Lag 2 (FAVELA): off unless asked for; what the launcher
    /// writes (`anti_lag = on`, `anti_lag_max_fps = 60`) is read, by its
    /// text or its number; a rate not offered is not.
    #[test]
    fn the_anti_lag_keys_are_read_as_the_launcher_writes_them() {
        use larp_game::settings::{ANTI_LAG_KEY, ANTI_LAG_MAX_FPS_KEY, Setting, Target};
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        let value = |def: &Setting, text: &str| super::parse(def, text).map(|pick| pick.map(|i| def.choices[i].value));
        let on = of(ANTI_LAG_KEY);
        assert_eq!((on.target, on.target.layer_default()), (Target::AntiLag, Some("off")));
        for (text, want) in [("on", 1.0), ("On", 1.0), ("1", 1.0), ("off", 0.0), ("0", 0.0)] {
            assert_eq!(value(on, text), Some(Some(want)), "{text}");
        }
        assert_eq!(value(on, "default"), Some(None));
        assert_eq!(value(on, "boost"), None);
        let fps = of(ANTI_LAG_MAX_FPS_KEY);
        assert_eq!((fps.target, fps.target.layer_default()), (Target::AntiLagMaxFps, Some("off")));
        for (text, want) in [("off", 0.0), ("0", 0.0), ("60", 60.0), ("144", 144.0)] {
            assert_eq!(value(fps, text), Some(Some(want)), "{text}");
        }
        assert_eq!(value(fps, "61"), None);
        // (in the file beside Reflex, in the same section)
        let mut file = file::File::parse("[picture]
reflex = on
");
        file.set(on.key, "on", on.page);
        file.set(fps.key, "60", fps.page);
        let text = file.text();
        assert_eq!(layer_value_in(&text, "reflex").as_deref(), Some("on"));
        assert_eq!(layer_value_in(&text, ANTI_LAG_KEY).as_deref(), Some("on"));
        assert_eq!(layer_value_in(&text, ANTI_LAG_MAX_FPS_KEY).as_deref(), Some("60"));
        assert_eq!(on.page, of("reflex").page);
    }
}

/// FAVELA: a line of the settings file as [`load`] reads it: the old borderless switch
/// (`borderless = on|off|default`, before the three display modes) as `display_mode` (on
/// borderless, off windowed), unless the file has a `display_mode` line, which then is the only
/// one read (`None`: the line is skipped). Every other line as it is.
pub(super) fn legacy_entry<'a>(key: &'a str, value: &'a str, has_display_mode: bool) -> Option<(&'a str, &'a str)> {
    use larp_game::settings::{DISPLAY_MODE_KEY, LEGACY_BORDERLESS_KEY};
    if key != LEGACY_BORDERLESS_KEY {
        return Some((key, value));
    }
    if has_display_mode {
        return None;
    }
    let mode = match value.trim().to_ascii_lowercase().as_str() {
        "on" | "1" => "borderless",
        "off" | "0" => "windowed",
        "default" => "default",
        // (not a value of either: said in the log as the line's)
        _ => return Some((DISPLAY_MODE_KEY, value)),
    };
    Some((DISPLAY_MODE_KEY, mode))
}

#[cfg(test)]
mod display_mode_tests {
    use super::{SETTINGS, legacy_entry, parse};
    use larp_game::settings::{DISPLAY_MODE_KEY, LEGACY_BORDERLESS_KEY, Target};
    use larp_gpu::DisplayMode;

    /// The option's three words are `larp_gpu::DisplayMode`'s, each with its number.
    #[test]
    fn the_display_modes_words_and_numbers_are_the_engines() {
        let def = SETTINGS.iter().find(|s| s.key == DISPLAY_MODE_KEY).expect("the display mode's option");
        assert_eq!(def.target, Target::DisplayMode);
        assert!(def.env.is_none(), "the menu changes it whatever the launcher sent");
        assert_eq!(def.choices.len(), 3);
        for c in def.choices {
            let mode = DisplayMode::of(c.text).expect(c.text);
            assert_eq!(mode.word(), c.text);
            assert_eq!(DisplayMode::of_value(c.value), Some(mode), "{}", c.text);
        }
        assert_eq!(parse(def, "Windowed").flatten().map(|i| def.choices[i].text), Some("windowed"));
        assert_eq!(parse(def, "default"), Some(None));
        assert!(SETTINGS.iter().all(|s| s.key != LEGACY_BORDERLESS_KEY), "the old switch is no option of its own");
    }

    /// `borderless = on|off` of before is the display mode where the file has no `display_mode`.
    #[test]
    fn the_old_borderless_line_is_read_as_the_display_mode() {
        let mode = |value: &'static str| legacy_entry(LEGACY_BORDERLESS_KEY, value, false);
        assert_eq!(mode("on"), Some((DISPLAY_MODE_KEY, "borderless")));
        assert_eq!(mode("ON"), Some((DISPLAY_MODE_KEY, "borderless")));
        assert_eq!(mode("1"), Some((DISPLAY_MODE_KEY, "borderless")));
        assert_eq!(mode("off"), Some((DISPLAY_MODE_KEY, "windowed")));
        assert_eq!(mode(" 0 "), Some((DISPLAY_MODE_KEY, "windowed")));
        assert_eq!(mode("default"), Some((DISPLAY_MODE_KEY, "default")));
        assert_eq!(mode("maybe"), Some((DISPLAY_MODE_KEY, "maybe")));
        // With a `display_mode` line the old one is not read; other lines are as they are.
        assert_eq!(legacy_entry(LEGACY_BORDERLESS_KEY, "off", true), None);
        assert_eq!(legacy_entry(DISPLAY_MODE_KEY, "fullscreen", true), Some((DISPLAY_MODE_KEY, "fullscreen")));
        assert_eq!(legacy_entry("reflex", "on", false), Some(("reflex", "on")));
        // Each is a value of the option.
        let def = SETTINGS.iter().find(|s| s.key == DISPLAY_MODE_KEY).unwrap();
        for value in ["on", "off", "default"] {
            let (_, read) = mode(value).unwrap();
            assert!(parse(def, read).is_some(), "{value}");
        }
    }
}

/// FAVELA (13/12): the settings file's text, read as UTF-8 (with or without
/// a byte order mark) or, when it is not (an editor that saved it as ANSI,
/// with a `ç` in a comment), as Windows-1252, every line kept: before, such a
/// file was "not read", the defaults were used and the first change in the
/// F10 menu wrote a file of that one line in its place. A file another
/// program holds is tried again a few times.
fn read_text(path: &Path) -> std::io::Result<String> {
    let mut tries = 0;
    let bytes = loop {
        match std::fs::read(path) {
            Err(e) if tries < READ_TRIES && held(&e) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            r => break r?,
        }
    };
    Ok(decode(bytes))
}

/// Tries of [`read_text`] while another program holds the file.
const READ_TRIES: u32 = 4;

/// The error is another program holding the file (access denied, a sharing
/// or a lock violation): gone in a moment, as a rule.
fn held(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

/// `bytes` as text: UTF-8, else Windows-1252 (every byte a character).
fn decode(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => {
            // Windows-1252's 0x80..=0x9F (the five it leaves undefined as their
            // C1 controls, as Windows itself maps them); the rest is Latin-1.
            const HIGH: [char; 32] = [
                '\u{20AC}', '\u{81}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
                '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{8D}', '\u{017D}', '\u{8F}',
                '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
                '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{9D}', '\u{017E}', '\u{0178}',
            ];
            e.into_bytes()
                .into_iter()
                .map(|b| match b {
                    0x80..=0x9F => HIGH[usize::from(b - 0x80)],
                    _ => char::from(b),
                })
                .collect()
        }
    }
}

/// FAVELA (13/12): writes the file as the state has it. When it was not read
/// at the start ([`State::unread`]), the disk's text is read now and the
/// lines changed since are put into it ([`file::File::put_into`]); while it
/// still cannot be read nothing is written (an error), so that a file of a
/// few lines never takes the place of the player's.
fn write_file(s: &mut State) -> std::io::Result<()> {
    if s.unread {
        match read_text(&s.path) {
            Ok(disk) => {
                let mut file = file::File::parse(&disk);
                s.file.put_into(&mut file);
                s.file = file;
                s.unread = false;
                tracing::info!(target: "larp_gpu::host", "settings: {} read now; the changes made since go into it", s.path.display());
            }
            // (Gone: nothing of the player's is lost by writing ours.)
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => s.unread = false,
            Err(e) => {
                UNWRITTEN.store(true, Ordering::Relaxed);
                return Err(std::io::Error::new(
                    e.kind(),
                    format!("not read at the start and still not ({e}): left as it is"),
                ));
            }
        }
    }
    merge_outside(s);
    let text = s.file.text();
    let written = save(&s.path, &text);
    if written.is_ok() {
        s.menu.synced = Some(text);
    }
    // FAVELA (13/12): every writer of the state's file notes a failure (before,
    // only the API's did, and the F10 menu's said it on stdout alone): tried
    // again at the title's end ([`write_unwritten`]) and before a restart.
    UNWRITTEN.store(written.is_err(), Ordering::Relaxed);
    if let Err(e) = &written {
        tracing::warn!("settings: {} not written ({e}): tried again when the game ends", s.path.display());
    }
    written
}

/// 19/12: what the disk has that we did not write (the launcher changed the
/// file while the game runs) is kept: only the lines we changed since the
/// file was last the same go over it. A file that lost most of its lines is
/// not trusted (one being written): ours goes whole, as before.
fn merge_outside(s: &mut State) {
    let Some(synced) = &s.menu.synced else { return };
    let Ok(disk) = read_text(&s.path) else { return };
    let mut disk = file::File::parse(&disk);
    if disk.text() == *synced {
        return;
    }
    let base = file::File::parse(synced);
    if disk.entries().count() * 2 < base.entries().count() {
        return;
    }
    s.file.put_changes_into(&base, &mut disk);
    s.file = disk;
}

/// A change is in the state and not in the file on the disk (a writing
/// failed): tried again before a restart and at the title's end.
static UNWRITTEN: AtomicBool = AtomicBool::new(false);

/// FAVELA (13/12): a change whose writing failed is written again, if any:
/// called at the title's end (`modules::lifecycle::end_title`). Waits a
/// moment at most for the settings' state; never with it held.
pub fn write_unwritten() {
    if !UNWRITTEN.load(Ordering::Relaxed) && !menu::UNWRITTEN_LATER.load(Ordering::Relaxed) {
        return;
    }
    let mut tries = 0;
    let mut guard = loop {
        match STATE.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(std::sync::TryLockError::WouldBlock) => {
                tracing::warn!("settings: a change not written before is not written now (the settings are busy)");
                return;
            }
        }
    };
    let Some(s) = guard.as_mut() else { return };
    // (M-F6: the menu's changes of the last moments, written now.)
    menu::save_now(s);
    if UNWRITTEN.load(Ordering::Relaxed) && write_file(s).is_ok() {
        println!("settings       changes not written before; written to {}", s.path.display());
    }
}

/// Writes the file's text, through a new file put in its place. FAVELA
/// (13/12): tried again a few times while another program holds the file or
/// the new one (the launcher reading it, an antivirus scanning it), where a
/// change was kept in memory alone and lost at the game's end.
fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("ini.new");
    let mut tries = 0;
    loop {
        match std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, path)) {
            Err(e) if tries < SAVE_TRIES && held(&e) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            r => return r,
        }
    }
}

/// Tries of [`save`] while another program holds the file.
const SAVE_TRIES: u32 = 4;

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

/// FAVELA (13/12): the limit on the processor the user chose on the splash screen
/// (`larp_gpu::prep::choose_cpu_limit`), `pct` percent: the menu's option takes it and the
/// file keeps it for the next openings.
fn save_prep_cpu_limit(pct: u8) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(o) = s.opts.iter().position(|o| o.def.target == Target::PrepCpuLimit) else { return };
    let text = format!("{pct}%");
    let Some(i) = s.opts[o].def.choices.iter().position(|c| c.text == text) else { return };
    s.opts[o].wanted = Some(i);
    s.opts[o].running = Some(i);
    let (key, page) = (s.opts[o].def.key, s.opts[o].def.page);
    s.file.set(key, &text, page);
    match write_file(s) {
        Ok(()) => tracing::info!(target: "larp_gpu::host", "settings: {key} = {text} written to {} (the splash screen's button)", s.path.display()),
        Err(e) => tracing::warn!("settings: {key} = {text} not written to {} ({e})", s.path.display()),
    }
}

pub fn load(path: PathBuf) {
    let mut unread = false;
    let text = match read_text(&path) {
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
                "settings: {} not read ({e}), the defaults are used; it is not written over until it can be read",
                path.display()
            );
            unread = true;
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
    let has_display_mode = file.entries().any(|e| e.key == larp_game::settings::DISPLAY_MODE_KEY);
    for e in file.entries() {
        if of_others(e.key) {
            continue;
        }
        // FAVELA: the old borderless switch, read as the display mode.
        let Some((key, value)) = legacy_entry(e.key, e.value, has_display_mode) else {
            continue;
        };
        let Some(o) = opts.iter_mut().find(|o| o.def.key == key) else {
            tracing::warn!(
                "settings: {} line {}: unknown key `{}`, ignored",
                path.display(),
                e.line,
                e.key
            );
            continue;
        };
        match parse(o.def, value) {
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
            ours_from(o.def.target, o.written(), larp_gpu::DisplayFrom::Startup);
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
    // (The menu's own keys: the pad's chord is set from here on.)
    let mut menu_state = menu::Menu::from_file(&file);
    // B38: the language the game starts with (its own texts change only at a start).
    menu_state.synced = (!unread).then(|| file.text());
    menu_state.set_language_start(opts.iter().find(|o| o.def.target == Target::Language).map(|o| o.wanted));
    *state() = Some(State {
        path,
        file,
        opts,
        menu: menu_state,
        manager: None,
        live: false,
        applied: false,
        unread,
    });
    // FAVELA (13/12): a limit on the processor chosen on the splash screen is written here.
    larp_gpu::prep::on_cpu_limit_chosen(save_prep_cpu_limit);
    // FAVELA (13/12): the launcher's previews, taken in the game if asked (LARP_PREVIEW_CAPTURE).
    crate::preview_capture::start();
    // FAVELA (19/12): what the launcher changes while the game runs (not in the tests: their files are theirs).
    if !cfg!(test) {
        watch::start();
    }
    // FAVELA 13/12: the preset the file is when the game starts, said in one
    // line: what the launcher chose is what the game runs (the proof of the
    // launcher-to-game way).
    tracing::info!(target: "larp_gpu::host", "settings: quality preset in the file at start: {}", api::profile().map_or("custom", |p| p.name()));
}

/// FAVELA 13/12: the title's own language (its texts and subtitles), as a
/// Windows locale name, from the settings file's `language` (or
/// `LARP_LANGUAGE`): what the layer's menu speaks, and what the launcher
/// writes as its own (pt-BR or en). `None`: not set (or `auto`), Windows'
/// own answers. Read by the title once, at its start
/// (`modules::kernel::GetUserDefaultLocaleName`).
pub fn title_locale() -> Option<&'static str> {
    let guard = state();
    let o = guard.as_ref()?.opts.iter().find(|o| o.def.target == Target::Language)?;
    let v = o.written()?;
    if v < 0.0 {
        return None;
    }
    locale_of(o.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4)?.text)
}

/// A `language` choice's Windows locale name (the title's own list of
/// languages takes these).
fn locale_of(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "en" => "en-US",
        "pt-BR" => "pt-BR",
        "de" => "de-DE",
        "fr" => "fr-FR",
        "pl" => "pl-PL",
        "tr" => "tr-TR",
        "zh-CN" => "zh-CN",
        "zh-TW" => "zh-TW",
        _ => return None,
    })
}

#[cfg(test)]
mod title_locale_tests {
    #[test]
    fn every_language_choice_has_a_locale_name() {
        let language = larp_game::settings::SETTINGS.iter().find(|s| s.key == "language").expect("the option");
        for c in language.choices {
            assert!(super::locale_of(c.text).is_some(), "{}", c.text);
        }
        assert_eq!(super::locale_of("en"), Some("en-US"));
        assert_eq!(super::locale_of("pt-BR"), Some("pt-BR"));
        assert_eq!(super::locale_of("xx"), None);
    }
}

/// The variable of the preset probe (13/12, a test only, off by default):
/// a preset's name (`xbox360` .. `extreme`), applied once the title's
/// settings manager is hooked and 30 s have passed, through the same
/// [`apply_profile`] the title's menu calls when a preset is picked there:
/// the game-to-launcher way of the preset, proven without a keyboard.
pub const PROFILE_PROBE_ENV: &str = "LARP_PROFILE_PROBE";

/// Starts the preset probe if [`PROFILE_PROBE_ENV`] names a preset (once).
fn profile_probe() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Ok(name) = std::env::var(PROFILE_PROBE_ENV) else { return };
    let Some(profile) = larp_game::profiles::Profile::of(&name) else {
        tracing::warn!(target: "larp_gpu::host", "settings: {PROFILE_PROBE_ENV}={name} names no preset");
        return;
    };
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().name("profile-probe".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(30));
        match apply_profile(profile) {
            Ok((changed, left)) => tracing::info!(
                target: "larp_gpu::host",
                "settings: {PROFILE_PROBE_ENV}: preset {} applied as the menu does ({changed} options changed, {left} left); the file is now {}",
                profile.name(),
                api::profile().map_or("custom", |p| p.name())
            ),
            Err(why) => tracing::warn!(target: "larp_gpu::host", "settings: {PROFILE_PROBE_ENV}: preset {} refused: {why:?}", profile.name()),
        }
    });
}

/// The title's settings manager is hooked: its apply always, its update's
/// condition if `live` (else every change waits for the next start).
pub fn hooked(manager: &'static SettingsManager, live: bool) {
    LIVE.store(live, Ordering::Relaxed);
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
    profile_probe();
    #[cfg(feature = "diagnostics")]
    if live {
        let _ = count::TABLE.set(manager);
        larp_gpu::on_report(count::report);
    }
}

// The world LOD scale's hold: port of larpcity/larp #1937 (deebsy, merged
// as 58a733c) and its follow-up 68ea643b (Aiden: the hold follows the key
// and live F10 changes), GPL-3.0. The places and globals are
// ToLIManl/VIctory-Hydra's (ecbd78be7, "Stage 14"). FAVELA: the cap above
// 1.0 by the card's memory ([`lod_cap_for`]) and the proof line
// ([`lod_proof`]) are ours; upstream has no cap (larpcity/larp #6083: 4 on
// an 8 GB card went ~2 GB over its budget once the hold made it real).

/// Whether the title's update's condition is hooked: a change made while
/// the title runs takes effect at once, and [`asking`] (with the LOD
/// scale's hold in it) runs every frame.
pub fn live() -> bool {
    LIVE.load(Ordering::Relaxed)
}

/// Where the title keeps its world LOD scale, in the image
/// (`larp_game::hooks::LodScale`).
pub fn lod_scale_at(at: usize) {
    LOD_SCALE_AT.store(at, Ordering::Relaxed);
}

/// The value the [`LOD_KEY`] option asks this run for, `None` for the
/// title's own: as much of it as the hold needs (`0` = nothing asked).
fn lod_want(want: Option<f64>) {
    LOD_WANT.store(want.map_or(0, |v| (v as f32).to_bits()), Ordering::Relaxed);
}

// FAVELA (13/12): porte de larpcity/larp #6574 (vanya890, 52e4d429,
// GPL-3.0-or-later), "unified draw-distance scaling", adaptado ao nosso
// `applying` (o `adopt`) e a nossa `lod_scale` (la `object_detail_distance`).

/// Whether [`Target::DrawScale`] scales the option of `key`: the object
/// detail distance ([`LOD_KEY`]), the grass detail distance and the small
/// object cull size.
fn is_draw_scale_controlled(key: &str) -> bool {
    key == LOD_KEY || key == "grass_lod" || key == "small_cull_threshold"
}

/// The draw scale this run puts in, `None` at its default and at 100%,
/// which leave the title's own values as they are (nothing written for it).
fn draw_scale_value(opts: &[Opt]) -> Option<f64> {
    opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::written).filter(|&s| s != 1.0)
}

/// The value of the option of `key` at the draw scale `scale` over `base`,
/// the title's own: the two distances times the scale (held to 0.15 and
/// 0.10 at least, and 4 at most); below 1 the cull size larger by as much
/// (up to 4), and from the title's 0 (nothing culled) `(1 - scale) * 2.5`;
/// above 1 the cull size as it is. At 1, a base that is not a number or
/// not above 0, the base.
fn scaled_draw_value(key: &str, base: f64, scale: f64) -> f64 {
    if !base.is_finite() || !scale.is_finite() || scale <= 0.0 || scale == 1.0 {
        return base;
    }
    match key {
        LOD_KEY if base > 0.0 => (base * scale).clamp(0.15, 4.0),
        "grass_lod" if base > 0.0 => (base * scale).clamp(0.10, 4.0),
        "small_cull_threshold" if scale < 1.0 => {
            if base > 0.0 {
                (base / scale).min(4.0)
            } else {
                ((1.0 - scale) * 2.5).clamp(0.0, 4.0)
            }
        }
        _ => base,
    }
}

/// What the draw scale `scale` puts in the field of `o` over `base` (the
/// title's own): `None` for an option it does not scale, one with a value
/// of its own in this run (the file's or a variable's, which wins), and
/// with no scale or no base.
fn draw_scaled(o: &Opt, scale: Option<f64>, base: Option<f64>) -> Option<f64> {
    if !is_draw_scale_controlled(o.def.key) || o.written().is_some() {
        return None;
    }
    Some(scaled_draw_value(o.def.key, base?, scale?))
}

/// The world LOD scale the hold keeps ([`lod_want`]): the [`LOD_KEY`]
/// option's own value, else the draw scale over the title's own, else none.
fn lod_want_value(opts: &[Opt]) -> Option<f64> {
    let lod = opts.iter().find(|o| o.def.key == LOD_KEY)?;
    lod.written().or_else(|| draw_scaled(lod, draw_scale_value(opts), lod.title))
}

/// The most the hold puts on a card with `mb` MB of its own memory, `None`
/// for no cap. Only values above 1.0 (the title's own) are ever capped, and
/// never below 1.0: under 10 GB (8 GB cards, and a card that cannot be
/// asked) 1.0, as those ran before the hold existed; under 15 GB (10 to
/// 12 GB cards) 2.0; 16 GB and more, none.
fn lod_cap_for(mb: Option<u64>) -> Option<f32> {
    match mb {
        None | Some(0) => Some(1.0),
        Some(mb) if mb < 10 * 1024 => Some(1.0),
        Some(mb) if mb < 15 * 1024 => Some(2.0),
        Some(_) => None,
    }
}

/// [`LOD_CAP`], decided the first time a value above 1.0 is held, once the
/// host's adapter can be asked (`LARP_LOD_SCALE_UNCAPPED=1`: none).
fn lod_cap() -> u32 {
    let cap = LOD_CAP.load(Ordering::Relaxed);
    if cap != LOD_CAP_UNDECIDED {
        return cap;
    }
    let uncapped = std::env::var("LARP_LOD_SCALE_UNCAPPED")
        .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"));
    let mb = larp_gpu::adapter_memory_mb();
    let cap = if uncapped { None } else { lod_cap_for(mb) };
    let bits = cap.map_or(0, f32::to_bits);
    // (A card not asked yet: capped for now, decided at a later look.)
    if mb.is_none() && !uncapped {
        return bits;
    }
    LOD_CAP.store(bits, Ordering::Relaxed);
    let mb = mb.unwrap_or(0);
    match cap {
        Some(cap) => tracing::info!(
            target: "larp_gpu::host",
            "settings: object detail distance above {cap} is held at {cap} on this card ({mb} MB of its own memory; \
             LARP_LOD_SCALE_UNCAPPED=1 lifts the cap)"
        ),
        None => tracing::info!(
            target: "larp_gpu::host",
            "settings: object detail distance held as asked, not capped ({mb} MB of its own memory{})",
            if uncapped { ", LARP_LOD_SCALE_UNCAPPED" } else { "" }
        ),
    }
    bits
}

/// What the hold puts for `want` (f32 bits, `0` = nothing asked): `want`,
/// or the card's cap when `want` is above 1.0 and above the cap.
fn lod_target(want: u32) -> u32 {
    if want == 0 || f32::from_bits(want) <= 1.0 {
        return want;
    }
    lod_capped(want, lod_cap())
}

/// `want` held to `cap` (f32 bits, `0` = no cap).
fn lod_capped(want: u32, cap: u32) -> u32 {
    if cap != 0 && f32::from_bits(want) > f32::from_bits(cap) { cap } else { want }
}

/// One look at the title's world LOD scale and its correction: the value
/// found before the write, when it wrote. Nothing is touched while nothing
/// is asked for, and an equal value is not written again.
fn lod_hold(want: u32, at: usize) -> Option<u32> {
    if want == 0 || at == 0 {
        return None;
    }
    // SAFETY: the global the table names, in the image at `at` (the caller
    // stored the table's RVA plus the base, before the title ran): a f32,
    // read and written here as the u32 the title's own store makes it.
    let was = unsafe { (at as *const u32).read_volatile() };
    if was == want {
        return None;
    }
    // SAFETY: as above; the same width and alignment the title stores it
    // with.
    unsafe { (at as *mut u32).write_volatile(want) };
    Some(was)
}

/// Whether a correction may be said: sixteen lines a run, then silence.
fn lod_say(said: &AtomicU8) -> bool {
    let n = said.load(Ordering::Relaxed);
    if n >= 16 {
        return false;
    }
    said.store(n + 1, Ordering::Relaxed);
    true
}

/// One hold of the title's world LOD scale: what the [`LOD_KEY`] option
/// asked for (capped by [`lod_target`]) is put back whenever the title has
/// replaced it (its LOD start-up stores 1.0 at +0x1df504d, a subsystem init
/// 0.0 at +0x5c7c855, and the per-frame consumer divides by it, so 0.0 is
/// worse than 1.0).
///
/// Called at the end of the settings manager update's condition, which the
/// title asks every frame in the world, so the correction lands before the
/// next frame; from a thread's loop when that condition is not watched (no
/// hook of it in this build).
pub fn lod_scale_once() {
    let at = LOD_SCALE_AT.load(Ordering::Relaxed);
    if at == 0 {
        return;
    }
    let want = LOD_WANT.load(Ordering::Relaxed);
    let target = lod_target(want);
    if let Some(was) = lod_hold(target, at) {
        LOD_PUT_BACK.fetch_add(1, Ordering::Relaxed);
        if lod_say(&LOD_SAID) {
            tracing::info!(
                target: "larp_gpu::host",
                "settings: object detail distance put back to {} (the title's LOD start-up stored {})",
                f32::from_bits(target),
                f32::from_bits(was)
            );
        }
    }
    lod_proof(want, target, at);
}

/// Every [`LOD_PROOF_EVERY_MS`], under `larp_gpu::host`: what the hold
/// holds, and the title's value at that moment.
fn lod_proof(want: u32, target: u32, at: usize) {
    // SAFETY: a plain query.
    let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    if now < LOD_NEXT_PROOF.load(Ordering::Relaxed) {
        return;
    }
    LOD_NEXT_PROOF.store(now + LOD_PROOF_EVERY_MS, Ordering::Relaxed);
    // SAFETY: as in [`lod_hold`].
    let now_there = f32::from_bits(unsafe { (at as *const u32).read_volatile() });
    let put_back = LOD_PUT_BACK.load(Ordering::Relaxed);
    if want == 0 {
        tracing::info!(
            target: "larp_gpu::host",
            "settings: lod hold idle ({LOD_KEY} at default): the title's world LOD scale is {now_there}"
        );
    } else {
        tracing::info!(
            target: "larp_gpu::host",
            "settings: lod hold: {LOD_KEY} {} asked, held at {} (the title's world LOD scale is {now_there}; put back {put_back} times)",
            f32::from_bits(want),
            f32::from_bits(target)
        );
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
            | Target::ReflexSleepLimit
            | Target::FrameWarp
            | Target::Xell
            | Target::AntiLag
            | Target::AntiLagMaxFps
            | Target::Upscaler
            | Target::Sharpening
            | Target::RayReconstruction
            | Target::Exposure
            | Target::Ambient
            | Target::DisplayMode
            | Target::FrameGeneration
            | Target::FrameGenerationTarget
            | Target::FrameGenerator
            | Target::FrameGenerationBackend
            | Target::NeuralRendering
            | Target::TextureDetail
            | Target::FirstPerson
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::Mechanic(_)
            | Target::FpsCounter
            | Target::PrepCpuLimit
            | Target::Console
            | Target::HostRt
            | Target::Hdr(_)
            | Target::Experiment(..)
            | Target::Camera(_)
            | Target::Overlay(_)
            | Target::VramTrim
            | Target::RainFix
            | Target::Language
            | Target::ScreenShape
            | Target::DrawScale => None,
        }
    }
}

/// FAVELA: the title's interface pool was grown for its 4K interface plane
/// at 3840x2160 (`LARP_UI_PLANE_4K=1` with frame generation asked at
/// startup: `apps/larp` hooks' `ui_plane_4k`), so the plane may be on at
/// that size too. Port of skuza-oss/vodka#1402 part 1 (vht24531, bdd815f),
/// GPL-3.0.
static UI_PLANE_4K: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// FAVELA: `LARP_UI_PLANE_4K=1` was asked, and whether the title's 4K
/// interface pool now holds the plane's two buffers too (`on`); call before
/// the title's first settings apply. Told to `larp_gpu` for its proof line.
pub fn ui_plane_4k(on: bool) {
    UI_PLANE_4K.store(on, std::sync::atomic::Ordering::Relaxed);
    larp_gpu::ui_plane_4k(on);
}

static UI_PLANE_ANY_SHAPE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// FAVELA (22/12): the output of this run is not 16:9 and is made by VI-Ultrawide's patches
/// (`apps/larp` `ultrawide_vi`), which draw the interface on the title's separate plane; call once
/// they are in, before the title's first settings apply.
pub fn ui_plane_any_shape() {
    UI_PLANE_ANY_SHAPE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the title's separate interface plane (+0x638, at 3840x2160 in
/// +0x63C/+0x640) is turned on for output `(w, h)`: below 4K at 16:9, and
/// at 4K only where its pool was grown for it (`reserved_4k`; vodka#1402's
/// `separate_ui`). Not for other shapes, which the ultrawide patches scale.
fn ui_plane_on((w, h): (u32, u32), reserved_4k: bool) -> bool {
    let non_16_9 = h > 0 && ((f64::from(w) / f64::from(h)) - (16.0 / 9.0)).abs() > 0.02;
    if (w, h) == (3840, 2160) { reserved_4k } else { !non_16_9 }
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
                // FAVELA: at 4K too where `LARP_UI_PLANE_4K` grew its pool (vodka#1402), so
                // frame generation gets the colour without the interface (`larp_gpu` hudless).
                // FAVELA (22/12): and for the shapes made by VI-Ultrawide's patches.
                if ui_plane_on((w, h), UI_PLANE_4K.load(std::sync::atomic::Ordering::Relaxed))
                    || ((w, h) != (3840, 2160) && UI_PLANE_ANY_SHAPE.load(std::sync::atomic::Ordering::Relaxed))
                {
                    write(block, 0x638, Kind::Bool, 1.0);
                    write(block, 0x63C, Kind::U32, 3840.0);
                    write(block, 0x640, Kind::U32, 2160.0);
                }
            }
            Target::UpscalerScale
            | Target::Reflex
            | Target::ReflexSleepLimit
            | Target::FrameWarp
            | Target::Xell
            | Target::AntiLag
            | Target::AntiLagMaxFps
            | Target::Upscaler
            | Target::Sharpening
            | Target::RayReconstruction
            | Target::Exposure
            | Target::Ambient
            | Target::DisplayMode
            | Target::FrameGeneration
            | Target::FrameGenerationTarget
            | Target::FrameGenerator
            | Target::FrameGenerationBackend
            | Target::NeuralRendering
            | Target::TextureDetail
            | Target::FirstPerson
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::Mechanic(_)
            | Target::FpsCounter
            | Target::PrepCpuLimit
            | Target::Console
            | Target::HostRt
            | Target::Hdr(_)
            | Target::Experiment(..)
            | Target::Camera(_)
            | Target::Overlay(_)
            | Target::VramTrim
            | Target::RainFix
            | Target::Language
            | Target::ScreenShape
            | Target::DrawScale => {}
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
    let draw_scale = draw_scale_value(&s.opts);
    let mut ours = Vec::new();
    // The title's own value of every option at its first apply, read before
    // anything of ours goes in (`title_values_line`).
    let mut own = Vec::new();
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
        if first {
            own.push((o.def.key, o.number(was)));
        }
        let held = held_ray_option(o.def, rays).or_else(|| held_gi_option(o.def, o.written()));
        let want = held.or_else(|| effective_block_value(o.def.key, o.written(), external_upscaler, keep_taa));
        // (The draw scale over the title's own value, the one known, else
        // the block's: never over a value it put itself. At the first apply
        // a value known from a hand-over before it is kept only if the
        // block shows what that hand-over gave from it; else the block's
        // is the title's own, e.g. its stored settings.)
        let base = match (o.title, draw_scale) {
            (Some(t), _) if !first => t,
            (Some(t), Some(scale)) if (scaled_draw_value(o.def.key, t, scale) - was).abs() < 1e-4 => t,
            _ => was,
        };
        let scaled = if want.is_none() { draw_scaled(o, draw_scale, Some(base)) } else { None };
        let want = want.or(scaled);
        // (The global illumination is never adopted while its hold stands, whatever is asked:
        // the title's own menu could bring its ultra in.)
        let gi_held = o.def.key == larp_game::settings::GI_QUALITY_KEY && gi_hold() != GiHold::Off;
        let fixed = o.env.is_some() || held.is_some() || gi_held || matches!(o.when(live), When::Start(_));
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
        looked.push((index, was, pick, scaled.map(|_| base)));
        verdicts.push((verdict, want));
    }
    if adopt::narrowed(&mut verdicts) {
        println!(
            "settings       an apply of the title's differs from the last in more than {} options: taken for its own, nothing adopted",
            adopt::MOST
        );
    }
    let (mut held_now, mut adopted) = (Vec::new(), Vec::new());
    for ((index, was, pick, scaled), (verdict, _)) in looked.into_iter().zip(verdicts) {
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
                // (A value of the draw scale keeps the title's own it was
                // made from.)
                if first {
                    o.title = Some(scaled.unwrap_or(was));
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
    // The LOD scale's hold follows what this apply leaves the option at
    // (adopted from the title's menu included), or the draw scale.
    lod_want(lod_want_value(&s.opts));
    adopt::end(&held_now, adopted);
    if first {
        if let Some(scale) = draw_scale {
            ours.push(format!("draw_scale {}%", (scale * 100.0).round() as u32));
        }
        println!(
            "settings       the title's first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
        println!("{}", title_values_line(&own));
    }
}

/// The line of the title's own value of every option at its first apply,
/// `key=value` in the options' order, for a launcher to show as "the
/// game's value". The separator is `", "`; a choice word may hold spaces
/// ("ultra performance") but none holds the separator, so a reader splits
/// on it. (Porte de larpcity/larp f69f15d, #4406.)
fn title_values_line(pairs: &[(&str, String)]) -> String {
    let list: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("settings       the title's own values: {}", list.join(", "))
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
/// The frame's ask is also where the world LOD scale is held
/// ([`lod_scale_once`]): every frame, whichever way the hand-over ends, so
/// a frame that hands nothing over still corrects the scale the title's
/// LOD start-up or its subsystem init has replaced; and after it, so the
/// frame that hands over a change of [`LOD_KEY`] holds the new value, not
/// the one it replaces.
///
/// # Safety
/// `manager` must be the title's settings manager, at the entry of its
/// update's condition.
pub unsafe fn asking(manager: usize) {
    // (`LARP_MENU_JOGO_PROBE=1`, once, log only: nothing but a flag otherwise.)
    // SAFETY: the caller's manager.
    unsafe { crate::menu_jogo::probe::manager_asked(manager) };
    taa_by_lines_once();
    // SAFETY: the caller's.
    unsafe { hand_over(manager) };
    lod_scale_once();
}

/// [`asking`]'s hand-over of a waiting change to the manager's set.
///
/// # Safety
/// As [`asking`].
unsafe fn hand_over(manager: usize) {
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
    // (Before the title's first apply the draw scale's options have no
    // value of the title's yet: the current block's, before ours goes in.)
    if !s.applied {
        for o in s.opts.iter_mut().filter(|o| is_draw_scale_controlled(o.def.key) && o.title.is_none()) {
            // SAFETY: our copy, BLOCK_SIZE bytes.
            o.title = unsafe { get(block, o.def.target) };
        }
    }
    let mut now = Vec::new();
    for (index, o) in s.opts.iter_mut().enumerate() {
        if let Some(pick) = o.queued.take() {
            o.running = pick;
            now.push(index);
        }
    }
    // A change of the draw scale gives again each option it scales that has
    // no value of its own.
    let draw_scale = draw_scale_value(&s.opts);
    let rescale = now.iter().any(|&i| s.opts[i].def.target == Target::DrawScale);
    // The hold follows the change now: the set may take it as no change
    // (the title's block already held that value), and then no apply
    // ([`applying`]) follows to update it, e.g. `1` to `default` with the
    // title's own `1`.
    lod_want(lod_want_value(&s.opts));
    for (index, o) in s.opts.iter().enumerate() {
        let changed = now.contains(&index);
        if o.def.target == Target::DrawScale {
            if changed {
                given.push(format!("{}={}", o.def.key, o.running.map_or("default", |i| o.def.choices[i].text)));
            }
            continue;
        }
        if !changed && !(rescale && is_draw_scale_controlled(o.def.key) && o.written().is_none()) {
            continue;
        }
        if o.def.target.in_block()
            && let Some(v) = held_ray_option(o.def, rays)
                .or_else(|| held_gi_option(o.def, o.written()))
                .or_else(|| {
                    effective_block_value(
                        o.def.key,
                        o.running.map(|i| o.def.choices[i].value),
                        external_upscaler,
                        keep_taa,
                    )
                })
                .or_else(|| draw_scaled(o, draw_scale, o.title))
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

/// Whether a key of the file is no option and another part's to read.
fn of_others(key: &str) -> bool {
    // Read by `larp run` before the title starts; the menu's own, by the menu.
    // (And custom graphics kept through a change of console: `api`.)
    LAYER_KEYS.contains(&key)
        || MENU_KEYS.contains(&key)
        || key == larp_game::profiles::KEPT_KEY
        // (The console's profile: the launcher's, followed by `api`.)
        || key == api::LAUNCHER_PROFILE_KEY
        // (The voice's language: the launcher's, read by `crate::voz`.)
        || key == crate::voz::CHAVE
}

/// The calling thread, for the log.
fn thread() -> String {
    // SAFETY: a plain query.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}

#[cfg(test)]
mod ui_plane_tests {
    use super::ui_plane_on;

    /// After skuza-oss/vodka#1402 (`separate_ui_requires_a_confirmed_extra_budget_at_4k`).
    #[test]
    fn the_4k_interface_plane_needs_its_grown_pool() {
        assert!(ui_plane_on((3840, 2160), true));
        assert!(!ui_plane_on((3840, 2160), false));
        assert!(ui_plane_on((2560, 1440), false));
        assert!(ui_plane_on((1920, 1080), false));
        assert!(!ui_plane_on((3440, 1440), false));
        assert!(!ui_plane_on((3440, 1440), true));
        // FAVELA 13/12: 1600x900 as any 16:9 size below 4K; 16:10 as the
        // ultrawide sizes (one plane, its UI root scaled by `apps/larp`).
        assert!(ui_plane_on((1600, 900), false));
        for size in [(2560, 1600), (1920, 1200), (1680, 1050), (1280, 800)] {
            assert!(!ui_plane_on(size, false), "{size:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{effective_block_value, few_lines, taa_below_of};

    /// FAVELA (22/12): the title's own value is shown in the menu's language, as a chosen one
    /// is, for every option of the title's and each of its values.
    #[test]
    fn the_title_s_value_is_shown_as_the_same_choice_is() {
        let _held = super::test_globals();
        let title_word = larp_core::i18n::text("menu.value.title");
        let mut seen = 0;
        for def in larp_game::settings::SETTINGS.iter().filter(|d| d.target.layer_default().is_none() && d.key != "taa") {
            for (i, c) in def.choices.iter().enumerate() {
                let o = super::Opt { def, wanted: None, running: None, queued: None, title: Some(c.value), env: None };
                // (Two choices of one number: the first is the one shown.)
                if o.number(c.value) == c.text {
                    assert_eq!(o.display_text(None), format!("{title_word} ({})", o.display_text(Some(i))), "{} {}", def.key, c.text);
                    seen += 1;
                }
            }
        }
        assert!(seen > 100, "{seen}");
        // No choice made of words is left in English in the Portuguese menu.
        let before = larp_core::i18n::language();
        larp_core::i18n::set_language(Some("pt-BR"));
        let english: Vec<String> = larp_game::settings::SETTINGS
            .iter()
            .filter(|d| d.target != super::Target::Language)
            .flat_map(|d| d.choices.iter().map(move |c| (d, c.text)))
            .filter(|(d, text)| text.contains(' ') && super::display_choice(d.target, text) == **text)
            .map(|(d, text)| format!("{}: {text}", d.key))
            .collect();
        larp_core::i18n::set_language(Some(before));
        assert!(english.is_empty(), "{english:?}");
    }

    /// `LARP_KEEP_GAME_TAA_BELOW`: 400 unless told otherwise, strictly below, and not before
    /// the title made its context.
    #[test]
    fn the_title_s_taa_stays_below_the_lines_asked_for() {
        assert_eq!([None, Some(""), Some("x"), Some("-1"), Some(" 400 ")].map(taa_below_of), [400; 5]);
        assert_eq!([Some("0"), Some(" off ")].map(taa_below_of), [0; 2]);
        assert_eq!(taa_below_of(Some("300")), 300);
        assert!(few_lines(240, 400) && few_lines(368, 400));
        assert!(!few_lines(400, 400) && !few_lines(1248, 400));
        assert!(!few_lines(0, 400), "no context yet");
        assert!(!few_lines(240, 0), "off");
        let text = larp_core::i18n::text("status.taa_kept");
        assert!(text.contains("{lines}") && text.contains("{below}"), "{text}");
    }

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

    /// The line of the title's own values: `key=value`, in order, split on
    /// `", "`.
    #[test]
    fn title_values_line_lists_every_pair_in_order() {
        let pairs = [
            ("taa", "high".to_owned()),
            ("resolution", "2560x1440".to_owned()),
            ("upscaler", "ultra performance".to_owned()),
        ];
        assert_eq!(
            super::title_values_line(&pairs),
            "settings       the title's own values: taa=high, resolution=2560x1440, upscaler=ultra performance"
        );
        assert!(super::title_values_line(&[]).ends_with("values: "));
    }

    /// FAVELA (22/12): the rain of the wet weathers waits for a start until its
    /// hook is in the game, then takes hold at once; the file's word reaches
    /// the hook, and no word leaves the variable's.
    #[test]
    fn the_wet_weathers_rain_is_live_once_its_hook_is_in() {
        use super::{SETTINGS, promoted};
        use larp_game::settings::{Target, When};
        let _held = super::test_globals();
        let def = SETTINGS.iter().find(|s| s.key == "rain_fix").expect("the option");
        assert_eq!((def.target, def.target.layer_default()), (Target::RainFix, Some("off")));
        assert!(matches!(promoted(def), When::Start(_)));
        for (value, want) in [(Some(1.0), Some(true)), (Some(0.0), Some(false)), (None, None)] {
            super::ours_from(def.target, value, larp_gpu::DisplayFrom::Startup);
            assert_eq!(crate::rainfix::chosen(), want, "{value:?}");
        }
        crate::rainfix::set_available();
        assert_eq!(promoted(def), When::Now);
        crate::rainfix::unset_available();
    }

    /// FAVELA (13/12): the options of `LIVE_SWITCHES` wait for the next start
    /// by their rows and with their switch off; on, the backend takes hold at
    /// once and the reflections by the title's frame reset; nothing else moves.
    #[test]
    fn the_live_switches_promote_their_own_option_alone() {
        use super::{LIVE_SWITCHES, SETTINGS, promoted_by};
        use larp_game::settings::When;
        let def = |key: &str| SETTINGS.iter().find(|s| s.key == key).expect("the option is there");
        for &(key, switch) in LIVE_SWITCHES {
            assert!(matches!(def(key).when, When::Start(_)), "{key} waits for a start by its row");
            assert!(matches!(promoted_by(def(key), false, false), When::Start(_)), "{key} with {switch} off");
            assert!(switch.starts_with("LARP_") && switch.ends_with("_LIVE"), "{switch}");
        }
        assert_eq!(promoted_by(def("frame_generation_backend"), true, false), When::Now);
        assert!(matches!(promoted_by(def("frame_generation_backend"), false, true), When::Start(_)));
        assert_eq!(promoted_by(def("reflection_quality"), false, true), When::Reset);
        assert!(matches!(promoted_by(def("reflection_quality"), true, false), When::Start(_)));
        for other in SETTINGS.iter().filter(|s| !LIVE_SWITCHES.iter().any(|&(k, _)| k == s.key)) {
            assert_eq!(promoted_by(other, true, true), other.when, "{}", other.key);
        }
    }
}

#[cfg(test)]
mod frame_generation_tests {
    use super::{SETTINGS, parse};

    /// FAVELA: the file's words for dynamic frame generation and its target.
    #[test]
    fn dynamic_frame_generation_and_its_target_are_read() {
        let fg = SETTINGS.iter().find(|s| s.key == "frame_generation").expect("frame_generation");
        let value = |s: &larp_game::settings::Setting, text: &str| parse(s, text).and_then(|p| p).map(|i| s.choices[i].value);
        assert_eq!(value(fg, "Dynamic"), Some(f64::from(larp_gpu::dlssfg::DYNAMIC)));
        // (the fixed counts stay as they were; 5x and 6x are 4 and 5 generated)
        for (text, v) in [("off", 0.0), ("2x", 1.0), ("3x", 2.0), ("4x", 3.0), ("5x", 4.0), ("6x", 5.0)] {
            assert_eq!(value(fg, text), Some(v), "{text}");
        }
        let target = SETTINGS
            .iter()
            .find(|s| s.key == larp_game::settings::FRAME_GENERATION_TARGET_KEY)
            .expect("frame_generation_target");
        for (text, v) in [("monitor", 0.0), ("60", 60.0), ("90", 90.0), ("120", 120.0), ("144", 144.0), ("165", 165.0), ("240", 240.0)] {
            assert_eq!(value(target, text), Some(v), "{text}");
        }
        assert_eq!(parse(target, "default"), Some(None));
        assert_eq!(parse(target, "7"), None);
    }

    /// FAVELA (20/12): the FPS counter's four views and the words of before;
    /// off from the factory.
    #[test]
    fn the_fps_counter_has_four_views_takes_the_old_words_and_is_off_by_default() {
        let fps = SETTINGS.iter().find(|s| s.key == "fps_counter").expect("fps_counter");
        let text = |t: &str| parse(fps, t).map(|p| p.map(|i| fps.choices[i].text));
        assert_eq!(fps.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(), [("off", 0.0), ("simple", 1.0), ("detailed", 2.0), ("full", 3.0)]);
        for (said, is) in [
            ("off", "off"),
            ("simple", "simple"),
            ("detailed", "detailed"),
            ("full", "full"),
            (" FULL ", "full"),
            ("small", "simple"),
            (" Small ", "simple"),
            ("0", "off"),
            ("1", "simple"),
            ("2", "full"),
            ("3", "full"),
        ] {
            assert_eq!(text(said), Some(Some(is)), "{said}");
        }
        assert_eq!(text("default"), Some(None));
        assert_eq!(text("huge"), None);
        assert_eq!(fps.target.layer_default(), Some("off"));
        larp_core::i18n::set_language(Some("pt-BR"));
        let names: Vec<String> = fps.choices.iter().map(|c| crate::settings::display_choice(fps.target, c.text)).collect();
        larp_core::i18n::set_language(None);
        assert_eq!(names, ["desligado", "simples", "detalhado", "super detalhado"]);
        // The other options' `full` is theirs.
        let texture = SETTINGS.iter().find(|s| s.target == larp_game::settings::Target::TextureDetail).expect("texture detail");
        assert_eq!(parse(texture, "full").and_then(|p| p).map(|i| texture.choices[i].text), Some("full"));
    }

    /// FAVELA: 5x and 6x (RTX 50). The file's words keep their meaning (the
    /// launcher writes them), and the numbers a file may hold from before 5x
    /// and 6x keep theirs: 4 dynamic, 5 NVIDIA's dynamic.
    #[test]
    fn five_and_six_x_and_the_numbers_from_before_them() {
        let fg = SETTINGS.iter().find(|s| s.key == "frame_generation").expect("frame_generation");
        let word = |text: &str| parse(fg, text).and_then(|p| p).map(|i| fg.choices[i].text);
        let value = |text: &str| parse(fg, text).and_then(|p| p).map(|i| fg.choices[i].value);
        // Every word, any case, and what the layer is asked for with it.
        for (text, v) in [
            ("off", 0),
            ("2x", 1),
            ("3x", 2),
            ("4x", 3),
            ("5x", 4),
            ("6x", 5),
            ("dynamic", larp_gpu::dlssfg::DYNAMIC),
            ("dynamic_nvidia", larp_gpu::dlssfg::DYNAMIC_NVIDIA),
        ] {
            assert_eq!(value(text), Some(f64::from(v)), "{text}");
            assert_eq!(value(&text.to_ascii_uppercase()), Some(f64::from(v)), "{text}");
            assert_eq!(word(text), Some(text), "the word written back is the same");
        }
        assert_eq!(parse(fg, "default"), Some(None));
        assert_eq!(parse(fg, "7x"), None);
        // The numbers of a file written before 5x and 6x: as they were meant.
        for (number, meant) in [("0", "off"), ("1", "2x"), ("2", "3x"), ("3", "4x"), ("4", "dynamic"), ("5", "dynamic_nvidia")] {
            assert_eq!(word(number), Some(meant), "{number}");
        }
        // And the new numbers of the two dynamic ones.
        assert_eq!(word("100"), Some("dynamic"));
        assert_eq!(word("101"), Some("dynamic_nvidia"));
        assert_eq!(word("6"), None, "no count past 5x by number: 6x by its word");
        // No dynamic value is a count, and no two choices share a value.
        for c in fg.choices {
            assert!(c.value <= 5.0 || c.text.starts_with("dynamic"), "{}", c.text);
            assert_eq!(fg.choices.iter().filter(|d| d.value == c.value).count(), 1, "{}", c.text);
        }
    }

    /// FAVELA: NVIDIA's own dynamic, and the backend that alone reaches it.
    #[test]
    fn nvidia_dynamic_and_the_streamline_backend_are_read() {
        use larp_game::settings::{FRAME_GENERATION_BACKEND_KEY, Target, When};
        let value = |s: &larp_game::settings::Setting, text: &str| parse(s, text).and_then(|p| p).map(|i| s.choices[i].value);
        let fg = SETTINGS.iter().find(|s| s.key == "frame_generation").expect("frame_generation");
        assert_eq!(value(fg, "dynamic_nvidia"), Some(f64::from(larp_gpu::dlssfg::DYNAMIC_NVIDIA)));
        let backend = SETTINGS.iter().find(|s| s.key == FRAME_GENERATION_BACKEND_KEY).expect("frame_generation_backend");
        assert_eq!(backend.target, Target::FrameGenerationBackend);
        assert!(matches!(backend.when, When::Start(_)), "decided before the device is made");
        assert_eq!(backend.env, Some("LARP_FG_BACKEND"));
        assert_eq!(backend.target.layer_default(), Some("ngx"), "ours by default");
        assert_eq!(parse(backend, "default"), Some(None));
        assert_eq!(value(backend, "ngx"), Some(0.0));
        assert_eq!(value(backend, "streamline"), Some(1.0));
        assert_eq!(parse(backend, "sl"), None, "the file takes the option's words");
        // The variable's words, as larpcity/larp's `LARP_FG_BACKEND`.
        for (text, v) in [("sl", Some(1.0)), ("SL", Some(1.0)), (" streamline\r", Some(1.0)), ("1", Some(1.0)), ("ngx", Some(0.0)), ("0", Some(0.0)), ("dlss", None), ("", None)] {
            assert_eq!(super::backend_value(text), v, "{text:?}");
        }
    }
}

/// The world LOD scale's hold: larpcity/larp #1937 and 68ea643b's tests,
/// GPL-3.0, on our key; the card's cap is ours.
#[cfg(test)]
mod lod_hold_tests {
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;

    use larp_game::settings::{BLOCK_SIZE, DRAW_SCALE_KEY, SETTINGS, Setting, Target, When};

    use super::{
        LOD_KEY, LOD_SCALE_AT, LOD_WANT, Opt, Pick, QUEUED, State, applying, asking, draw_scale_value, file, lod_cap_for,
        lod_capped, lod_hold, lod_say, lod_want_value, menu, scaled_draw_value, state, test_globals, write_file,
    };

    /// The hold writes only when the title's value differs from what was
    /// asked for: a correction says its line once, an equal value and a run
    /// with nothing asked for are silent, and the log stops at sixteen.
    #[test]
    fn the_lod_hold_corrects_only_a_differing_value_and_says_it_sixteen_times() {
        let mut cell = 1.0f32.to_bits();
        let at = std::ptr::addr_of_mut!(cell) as usize;
        // SAFETY: `cell`, alive for the test.
        let read = || unsafe { (at as *const u32).read_volatile() };
        // The title's LOD start-up stored 1.0: the asked 2.0 goes back, once.
        assert_eq!(lod_hold(2.0f32.to_bits(), at), Some(1.0f32.to_bits()));
        assert_eq!(f32::from_bits(read()), 2.0);
        // Already the asked value: nothing written, nothing said.
        assert_eq!(lod_hold(2.0f32.to_bits(), at), None);
        // Nothing asked for: the title's own value stays as it is.
        assert_eq!(lod_hold(0, at), None);
        assert_eq!(f32::from_bits(read()), 2.0);
        // No global installed yet: nothing.
        assert_eq!(lod_hold(2.0f32.to_bits(), 0), None);
        let said = std::sync::atomic::AtomicU8::new(0);
        for i in 0..16 {
            assert!(lod_say(&said), "line {i}");
        }
        assert_eq!(said.load(Ordering::Relaxed), 16);
        assert!(!lod_say(&said), "sixteen lines a run");
        assert_eq!(said.load(Ordering::Relaxed), 16);
    }

    /// FAVELA: above 1.0 the hold is capped by the card's memory, never
    /// below the title's own 1.0, and nothing at or below 1.0 is touched.
    #[test]
    fn the_lod_cap_follows_the_cards_memory() {
        assert_eq!(lod_cap_for(None), Some(1.0), "a card not asked: the title's own");
        assert_eq!(lod_cap_for(Some(0)), Some(1.0));
        assert_eq!(lod_cap_for(Some(8192)), Some(1.0), "8 GB (larpcity/larp #6083)");
        assert_eq!(lod_cap_for(Some(10240)), Some(2.0), "10 GB");
        assert_eq!(lod_cap_for(Some(12282)), Some(2.0), "12 GB");
        assert_eq!(lod_cap_for(Some(16376)), None, "16 GB");
        assert_eq!(lod_cap_for(Some(24137)), None, "24 GB");
        let bits = f32::to_bits;
        assert_eq!(lod_capped(bits(4.0), bits(1.0)), bits(1.0));
        assert_eq!(lod_capped(bits(4.0), bits(2.0)), bits(2.0));
        assert_eq!(lod_capped(bits(1.5), bits(2.0)), bits(1.5));
        assert_eq!(lod_capped(bits(4.0), 0), bits(4.0), "no cap");
        // (`lod_target` caps only above 1.0: 0.25 and 1 go through as asked.)
        assert_eq!(super::lod_target(bits(0.25)), bits(0.25));
        assert_eq!(super::lod_target(bits(1.0)), bits(1.0));
        assert_eq!(super::lod_target(0), 0);
    }

    /// The option the LOD hold follows, and the index of its choice `text`.
    fn lod_setting() -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == LOD_KEY).expect("the LOD hold's option exists")
    }

    fn lod_choice(text: &str) -> usize {
        lod_setting().choices.iter().position(|c| c.text == text).expect("a choice of it")
    }

    fn lod_opt(pick: Pick) -> Opt {
        Opt { def: lod_setting(), wanted: pick, running: pick, queued: None, title: None, env: None }
    }

    fn install(opts: Vec<Opt>, manager: Option<&'static larp_game::hooks::SettingsManager>) {
        *state() = Some(State {
            path: PathBuf::new(),
            file: file::File::parse(""),
            opts,
            menu: menu::Menu::default(),
            manager,
            live: manager.is_some(),
            applied: false,
            unread: false,
        });
    }

    /// The LOD hold's globals as a test found them, put back however it
    /// ends (a panic included), so no other test sees its values.
    struct LodGlobals(u32, usize, bool);

    impl LodGlobals {
        fn save() -> Self {
            Self(LOD_WANT.load(Ordering::Relaxed), LOD_SCALE_AT.load(Ordering::Relaxed), QUEUED.load(Ordering::Relaxed))
        }
    }

    impl Drop for LodGlobals {
        fn drop(&mut self) {
            LOD_WANT.store(self.0, Ordering::Relaxed);
            LOD_SCALE_AT.store(self.1, Ordering::Relaxed);
            QUEUED.store(self.2, Ordering::Relaxed);
            state().take();
        }
    }

    /// `LARP_KEEP_GAME_TAA_BELOW`: the TAA's option is given again as it stands, and not where it
    /// has a value of its own or a change of it waits already.
    #[test]
    fn the_taa_is_queued_again_only_where_nothing_chose_it() {
        let _globals = super::test_globals();
        let _restore = LodGlobals::save();
        let def = SETTINGS.iter().find(|s| s.key == "taa").unwrap();
        let opt = |pick: Pick| Opt { def, wanted: pick, running: pick, queued: None, title: Some(2.0), env: None };
        for (pick, queued) in [(None, true), (Some(0), false)] {
            install(vec![opt(pick)], None);
            QUEUED.store(false, Ordering::Release);
            let mut guard = state();
            let s = guard.as_mut().unwrap();
            assert_eq!(super::requeue_taa(s), queued);
            assert_eq!(s.opts[0].queued, queued.then_some(pick));
            assert_eq!(QUEUED.load(Ordering::Acquire), queued);
            assert!(!super::requeue_taa(s), "waits already, or has its own");
        }
    }

    /// The hold follows the option by its key, so the key must name an
    /// option of the title's block that carries a scale (ours is still
    /// `lod_scale`; larpcity/larp's is `object_detail_distance`).
    #[test]
    fn the_lod_hold_follows_an_option_that_exists() {
        let s = lod_setting();
        assert_eq!(s.key, "lod_scale");
        assert!(s.target.in_block());
        for text in ["0.25", "0.5", "0.75", "1", "4"] {
            let _ = lod_choice(text);
        }
    }

    /// The title's apply sets what the hold wants: the option's value when
    /// one is configured, nothing (`0`) at default.
    #[test]
    fn applying_sets_the_lod_want_from_the_option() {
        let _globals = test_globals();
        let _saved = LodGlobals::save();
        let want_after_apply = |pick: Pick| {
            install(vec![lod_opt(pick)], None);
            let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
            // SAFETY: our copy, BLOCK_SIZE bytes, on this thread only.
            unsafe { applying(copy.as_mut_ptr().cast::<u8>()) };
            state().take();
            LOD_WANT.load(Ordering::Relaxed)
        };
        LOD_WANT.store(0, Ordering::Relaxed);
        assert_eq!(want_after_apply(Some(lod_choice("0.75"))), 0.75f32.to_bits());
        assert_eq!(want_after_apply(None), 0, "default asks for nothing");
        assert_eq!(want_after_apply(Some(lod_choice("1"))), 1.0f32.to_bits());
        assert_eq!(want_after_apply(Some(lod_choice("4"))), 4.0f32.to_bits(), "the cap is the hold's, not the want's");
    }

    /// FAVELA 13/12: `prep_cpu_limit` is read from the file (`80%`, or `80`; a number between
    /// them goes up to the next offered), set at the start, and what the splash screen's
    /// button chooses is written back for the next openings.
    #[test]
    fn prep_cpu_limit_is_read_set_and_written_back() {
        let _globals = test_globals();
        // (The load sets every option of the menu's own, the pad's speaker's too.)
        let _speaker = crate::modules::gameinput::haptics::live::test_alone();
        let def = larp_game::settings::SETTINGS.iter().find(|s| s.key == larp_game::settings::PREP_CPU_LIMIT_KEY).unwrap();
        assert_eq!(crate::settings::parse(def, "80%"), Some(Some(1)));
        assert_eq!(crate::settings::parse(def, "90"), Some(Some(2)));
        assert_eq!(crate::settings::parse(def, "60%"), Some(Some(1)));
        assert_eq!(crate::settings::parse(def, "100%"), Some(Some(3)));
        let dir = std::env::temp_dir().join(format!("favela-prep-cpu-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.ini");
        std::fs::write(&path, format!("[{}]\nprep_cpu_limit = 80%\n", crate::settings::file::section(def.page))).unwrap();
        crate::settings::load(path.clone());
        assert_eq!(larp_gpu::prep::cpu_limit(), 80, "set at the start");
        crate::settings::save_prep_cpu_limit(50);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.lines().any(|l| l.replace(' ', "") == "prep_cpu_limit=50%"), "{text}");
        crate::settings::state().take();
        larp_gpu::prep::set_cpu_limit(100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FAVELA 13/12: a file saved as ANSI (a `ç` in a comment) is read, every
    /// line kept, and a change writes it with only that line changed.
    #[test]
    fn a_file_saved_as_ansi_is_read_and_kept() {
        let text = crate::settings::decode(b"; resolu\xe7\xe3o \x93PC\x94\n[picture]\ngamma = 1.2\n".to_vec());
        assert_eq!(text, "; resolu\u{e7}\u{e3}o \u{201C}PC\u{201D}\n[picture]\ngamma = 1.2\n");
        assert_eq!(crate::settings::decode("ç\n".as_bytes().to_vec()), "ç\n", "UTF-8 stays as it is");
        let file = crate::settings::file::File::parse(&text);
        assert!(file.entries().any(|e| e.key == "gamma" && e.value == "1.2"));
    }

    /// FAVELA 13/12: with the file not read at the start, a change is put into
    /// the disk's text when it can be read, every other line kept; while it
    /// cannot, nothing is written in its place.
    #[test]
    fn a_file_not_read_at_the_start_is_never_written_over() {
        use larp_game::settings::Page;
        let dir = std::env::temp_dir().join(format!("favela-unread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.ini");
        let disk = "; mine\n[picture]\nconsole = series-s\ngamma = 1.0\n\n[menu]\nmenu_chord = lb+rb\n";
        std::fs::write(&path, disk).unwrap();
        let opts = Vec::new();
        let mut s = State {
            path: path.clone(),
            file: file::File::parse(""),
            opts,
            menu: menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
            unread: true,
        };
        s.file.set("gamma", "1.4", Page::Picture);
        s.file.set_in("menu_chord", "lb+rb+a", file::MENU_SECTION);
        write_file(&mut s).unwrap();
        assert!(!s.unread);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "; mine\n[picture]\nconsole = series-s\ngamma = 1.4\n\n[menu]\nmenu_chord = lb+rb+a\n");
        // A path that cannot be read (a folder): an error, and it stays unread.
        let folder = dir.join("a folder.ini");
        std::fs::create_dir_all(&folder).unwrap();
        s.path = folder.clone();
        s.unread = true;
        assert!(write_file(&mut s).is_err());
        assert!(s.unread);
        assert!(folder.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FAVELA 13/12: a file another program holds a moment (opened without
    /// sharing its deletion, as .NET's File.ReadAllText opens it) is written
    /// when it lets go, not given up at once.
    #[test]
    fn a_file_held_a_moment_is_written_when_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("favela-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.ini");
        std::fs::write(&path, "gamma = 1.0\n").unwrap();
        // FILE_SHARE_READ alone.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        let letting = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            drop(held);
        });
        crate::settings::save(&path, "gamma = 1.4\n").unwrap();
        letting.join().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "gamma = 1.4\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Sets made by the fake manager's set ([`fake_set`]).
    static SETS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// The title's set as it answers when the block equals its current one:
    /// no change, so no apply follows.
    extern "system" fn fake_set(_manager: usize, _block: usize) -> u8 {
        SETS.fetch_add(1, Ordering::Relaxed);
        0
    }

    /// A live change of the option in the F10 menu, handed over at the
    /// manager's condition ([`asking`]), moves the hold at once and in the
    /// same frame, even when the title's set takes it as no change (no
    /// apply follows): 0.75 to 0.5, then 1 to default with the title's own
    /// value 1. A frame whose hand-over waits (the manager busy) still holds
    /// the value it had.
    #[test]
    fn a_live_change_moves_the_lod_hold_in_its_own_frame() {
        use larp_game::hooks::{Function, SettingsManager};
        let _globals = test_globals();
        let _saved = LodGlobals::save();
        const NONE: Function = Function { rva: 0, entry: &[], rip_relative: &[] };
        let m: &'static SettingsManager = Box::leak(Box::new(SettingsManager {
            apply: NONE,
            update: NONE,
            needs_update: NONE,
            current_at: 16,
            pending_flag_at: 8,
            restart_flag_at: 9,
            set_slot: 0,
        }));
        // The manager: its vtable at +0, its flags at +8 and +9, its current
        // block from +16. Leaked, as the title's is never freed.
        type Set = extern "system" fn(usize, usize) -> u8;
        let vtable: &'static [usize; 1] = Box::leak(Box::new([fake_set as Set as usize]));
        let at = Box::leak(vec![0u128; 1 + BLOCK_SIZE.div_ceil(16)].into_boxed_slice()).as_mut_ptr() as usize;
        // SAFETY: the first word of our manager, aligned (u128s).
        unsafe { (at as *mut usize).write(vtable.as_ptr() as usize) };
        // SAFETY: the pending flag's byte of our manager.
        let busy = |on: bool| unsafe { ((at + 8) as *mut u8).write(u8::from(on)) };
        // The title's global, leaked: the hold may write it from any frame.
        let scale: &'static std::sync::atomic::AtomicU32 =
            Box::leak(Box::new(std::sync::atomic::AtomicU32::new(1.0f32.to_bits())));
        LOD_SCALE_AT.store(scale.as_ptr() as usize, Ordering::Relaxed);
        let held = || f32::from_bits(scale.load(Ordering::Relaxed));
        let want = || LOD_WANT.load(Ordering::Relaxed);
        let queue = |pick: Pick| {
            state().as_mut().unwrap().opts[0].queued = Some(pick);
            QUEUED.store(true, Ordering::Release);
        };
        let running = || state().as_ref().unwrap().opts[0].running;
        // SAFETY: our manager, laid out as `m` says.
        let frame = || unsafe { asking(at) };

        let mut opt = lod_opt(Some(lod_choice("0.75")));
        opt.title = Some(1.0);
        install(vec![opt], Some(m));
        QUEUED.store(false, Ordering::Release);
        super::lod_want(Some(0.75));
        // A frame with nothing to hand over still holds the scale.
        frame();
        assert_eq!(held(), 0.75);

        // 0.75 to 0.5 while the manager is busy: nothing handed over, the
        // old value held.
        queue(Some(lod_choice("0.5")));
        busy(true);
        scale.store(1.0f32.to_bits(), Ordering::Relaxed);
        frame();
        assert_eq!(held(), 0.75, "the hold runs on the frame that waits");
        assert_eq!(want(), 0.75f32.to_bits());
        assert!(QUEUED.load(Ordering::Acquire));
        // Then handed over: the new value held in that frame.
        busy(false);
        let sets = SETS.load(Ordering::Relaxed);
        frame();
        assert_eq!(SETS.load(Ordering::Relaxed), sets + 1, "handed to the set");
        assert!(!QUEUED.load(Ordering::Acquire));
        assert_eq!(running(), Some(lod_choice("0.5")));
        assert_eq!(want(), 0.5f32.to_bits());
        assert_eq!(held(), 0.5, "the transition frame holds the new value");

        // 0.5 to 1, then 1 to default, the title's own value 1: the set sees
        // no change, no apply follows, and the hold lets go.
        queue(Some(lod_choice("1")));
        frame();
        assert_eq!(want(), 1.0f32.to_bits());
        assert_eq!(held(), 1.0);
        queue(None);
        frame();
        assert_eq!(running(), None);
        assert_eq!(want(), 0, "default asks for nothing");
        // The title's own LOD start-up or init now has its way.
        scale.store(0.25f32.to_bits(), Ordering::Relaxed);
        frame();
        assert_eq!(held(), 0.25);
    }

    // FAVELA (13/12): the draw scale (porte de larpcity/larp #6574, vanya890,
    // 52e4d429), its tests adapted to our `applying` and `hand_over`.

    fn opt_of(key: &str, pick: Pick, title: Option<f64>) -> Opt {
        let def = SETTINGS.iter().find(|s| s.key == key).expect("the option exists");
        Opt { def, wanted: pick, running: pick, queued: None, title, env: None }
    }

    fn choice_of(key: &str, text: &str) -> usize {
        let def = SETTINGS.iter().find(|s| s.key == key).expect("the option exists");
        def.choices.iter().position(|c| c.text == text).expect("a choice of it")
    }

    fn draw(text: Option<&str>) -> Opt {
        opt_of(DRAW_SCALE_KEY, text.map(|t| choice_of(DRAW_SCALE_KEY, t)), None)
    }

    #[test]
    fn draw_scale_is_neutral_by_default_and_live() {
        let def = SETTINGS.iter().find(|s| s.key == DRAW_SCALE_KEY).expect("the row");
        assert_eq!(def.target, Target::DrawScale);
        assert_eq!(def.target.layer_default(), Some("100%"));
        assert!(def.target.in_block());
        assert_eq!(def.env, None);
        assert_eq!(def.when, When::Now);
        assert!(def.choices.iter().any(|c| c.text == "100%" && c.value == 1.0));
        assert_eq!(super::parse(def, "50%"), Some(Some(choice_of(DRAW_SCALE_KEY, "50%"))));
        assert_eq!(super::parse(def, "0.5"), Some(Some(choice_of(DRAW_SCALE_KEY, "50%"))));
        assert_eq!(super::parse(def, "default"), Some(None));
        // Default and 100% put nothing in.
        assert_eq!(draw_scale_value(&[draw(None)]), None);
        assert_eq!(draw_scale_value(&[draw(Some("100%"))]), None);
        assert_eq!(draw_scale_value(&[draw(Some("50%"))]), Some(0.5));
        assert_eq!(scaled_draw_value(LOD_KEY, 0.05, 1.0), 0.05);
    }

    #[test]
    fn draw_scale_relationship_preserves_baseline_and_scales_each_target() {
        assert_eq!(scaled_draw_value(LOD_KEY, 2.0, 0.5), 1.0);
        assert_eq!(scaled_draw_value("grass_lod", 2.0, 0.5), 1.0);
        assert_eq!(scaled_draw_value("small_cull_threshold", 2.0, 0.5), 4.0);
        assert_eq!(scaled_draw_value("small_cull_threshold", 0.0, 0.5), 1.25);
        assert_eq!(scaled_draw_value("small_cull_threshold", 2.0, 1.5), 2.0);
        assert_eq!(scaled_draw_value(LOD_KEY, 0.01, 0.5), 0.15);
        assert_eq!(scaled_draw_value("grass_lod", 0.01, 0.5), 0.10);
        assert_eq!(scaled_draw_value(LOD_KEY, 3.0, 1.5), 4.0);
        assert_eq!(scaled_draw_value("tex_lod_scale_global", 2.0, 0.5), 2.0, "not one of the three");
        assert!(scaled_draw_value(LOD_KEY, f64::NAN, 0.5).is_nan());
    }

    #[test]
    fn draw_scale_updates_the_world_lod_hold_but_raw_lod_wins() {
        let title_lod = || opt_of(LOD_KEY, None, Some(2.0));
        assert_eq!(lod_want_value(&[title_lod(), draw(Some("50%"))]), Some(1.0));
        assert_eq!(lod_want_value(&[title_lod(), draw(Some("100%"))]), None, "100% leaves the hold idle");
        let raw = opt_of(LOD_KEY, Some(lod_choice("0.75")), Some(2.0));
        assert_eq!(lod_want_value(&[raw, draw(Some("50%"))]), Some(0.75));
        assert_eq!(lod_want_value(&[lod_opt(None), draw(None)]), None);
        assert_eq!(lod_want_value(&[lod_opt(None), draw(Some("50%"))]), None, "no title's value yet");
    }

    /// The title's applies with the draw scale at 50%: the two distances
    /// halved and the cull size from the title's 0 to 1.25; the launcher's
    /// own grass value (4) wins; a second apply of the block as we left it
    /// scales the title's values again, not ours.
    #[test]
    fn applying_scales_the_title_values_and_raw_values_win() {
        let _globals = test_globals();
        let _saved = LodGlobals::save();
        let grass_4 = choice_of("grass_lod", "4");
        install(
            vec![
                opt_of(LOD_KEY, None, None),
                opt_of("grass_lod", Some(grass_4), None),
                opt_of("small_cull_threshold", None, None),
                draw(Some("50%")),
            ],
            None,
        );
        let target = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap().target;
        let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = copy.as_mut_ptr().cast::<u8>();
        // SAFETY: our copy, BLOCK_SIZE bytes, on this thread only.
        unsafe {
            super::put(block, target(LOD_KEY), 2.0);
            super::put(block, target("grass_lod"), 2.0);
            super::put(block, target("small_cull_threshold"), 0.0);
            for _ in 0..2 {
                applying(block);
                assert_eq!(super::get(block, target(LOD_KEY)), Some(1.0));
                assert_eq!(super::get(block, target("grass_lod")), Some(4.0));
                assert_eq!(super::get(block, target("small_cull_threshold")), Some(1.25));
            }
        }
        {
            let guard = state();
            let opts = &guard.as_ref().unwrap().opts;
            assert_eq!(opts[0].title, Some(2.0));
            assert_eq!(opts[2].title, Some(0.0));
        }
        assert_eq!(LOD_WANT.load(Ordering::Relaxed), 1.0f32.to_bits());
    }

    /// The title's first apply after a hand-over before it (the title's
    /// values 2 taken from the manager's block then, the draw scale at
    /// 50%): a block that shows what the hand-over gave (1) keeps the 2;
    /// one with other values (the title's stored 1.5) is the title's own,
    /// scaled from it, and kept as its own.
    #[test]
    fn first_apply_after_an_early_hand_over_takes_the_title_stored_values() {
        let _globals = test_globals();
        let _saved = LodGlobals::save();
        let target = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap().target;
        for (in_block, title_after, put_in) in [(1.0, 2.0, 1.0), (1.5, 1.5, 0.75)] {
            install(vec![opt_of(LOD_KEY, None, Some(2.0)), opt_of("grass_lod", None, Some(2.0)), draw(Some("50%"))], None);
            let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
            let block = copy.as_mut_ptr().cast::<u8>();
            // SAFETY: our copy, BLOCK_SIZE bytes, on this thread only.
            unsafe {
                super::put(block, target(LOD_KEY), in_block);
                super::put(block, target("grass_lod"), in_block);
                applying(block);
                assert_eq!(super::get(block, target(LOD_KEY)), Some(put_in), "block {in_block}");
                assert_eq!(super::get(block, target("grass_lod")), Some(put_in), "block {in_block}");
            }
            let guard = state();
            let opts = &guard.as_ref().unwrap().opts;
            assert_eq!(opts[0].title, Some(title_after), "block {in_block}");
            assert_eq!(opts[1].title, Some(title_after), "block {in_block}");
        }
    }

    /// The title's set that keeps what it is given as the manager's current
    /// block (+16), as an accepted change would.
    extern "system" fn fake_set_keeps(manager: usize, block: usize) -> u8 {
        // SAFETY: the test's manager, its current block at +16.
        unsafe { std::ptr::copy_nonoverlapping(block as *const u8, (manager + 16) as *mut u8, BLOCK_SIZE) };
        1
    }

    /// A live change of the draw scale before the title's first apply takes
    /// the title's values from the manager's current block, scales them,
    /// and back at default gives the title's own again.
    #[test]
    fn draw_scale_handed_over_before_first_apply_uses_title_baseline() {
        use larp_game::hooks::{Function, SettingsManager};
        let _globals = test_globals();
        let _saved = LodGlobals::save();
        const NONE: Function = Function { rva: 0, entry: &[], rip_relative: &[] };
        let m: &'static SettingsManager = Box::leak(Box::new(SettingsManager {
            apply: NONE,
            update: NONE,
            needs_update: NONE,
            current_at: 16,
            pending_flag_at: 8,
            restart_flag_at: 9,
            set_slot: 0,
        }));
        type Set = extern "system" fn(usize, usize) -> u8;
        let vtable: &'static [usize; 1] = Box::leak(Box::new([fake_set_keeps as Set as usize]));
        let at = Box::leak(vec![0u128; 1 + BLOCK_SIZE.div_ceil(16)].into_boxed_slice()).as_mut_ptr() as usize;
        // SAFETY: the first word of our manager, aligned (u128s).
        unsafe { (at as *mut usize).write(vtable.as_ptr() as usize) };
        let target = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap().target;
        let current = (at + 16) as *mut u8;
        // SAFETY: the manager's current block, BLOCK_SIZE bytes.
        unsafe {
            super::put(current, target(LOD_KEY), 2.0);
            super::put(current, target("grass_lod"), 2.0);
            super::put(current, target("small_cull_threshold"), 0.0);
        }
        install(
            vec![
                opt_of(LOD_KEY, None, None),
                opt_of("grass_lod", None, None),
                opt_of("small_cull_threshold", None, None),
                draw(None),
            ],
            Some(m),
        );
        let queue = |text: Option<&str>| {
            state().as_mut().unwrap().opts[3].queued = Some(text.map(|t| choice_of(DRAW_SCALE_KEY, t)));
            QUEUED.store(true, Ordering::Release);
        };
        // SAFETY: our manager, laid out as `m` says, not busy.
        let read = |key: &str| unsafe { super::get(current, target(key)) };

        queue(Some("50%"));
        // SAFETY: as above.
        unsafe { super::hand_over(at) };
        assert_eq!(read(LOD_KEY), Some(1.0));
        assert_eq!(read("grass_lod"), Some(1.0));
        assert_eq!(read("small_cull_threshold"), Some(1.25));
        assert_eq!(LOD_WANT.load(Ordering::Relaxed), 1.0f32.to_bits());
        {
            let guard = state();
            let s = guard.as_ref().unwrap();
            assert_eq!(s.opts.iter().map(|o| o.title).collect::<Vec<_>>()[..3], [Some(2.0), Some(2.0), Some(0.0)]);
            assert!(!s.applied);
        }

        // 50% to default: the title's own values back, the hold idle.
        queue(None);
        // SAFETY: as above.
        unsafe { super::hand_over(at) };
        assert_eq!(read(LOD_KEY), Some(2.0));
        assert_eq!(read("grass_lod"), Some(2.0));
        assert_eq!(read("small_cull_threshold"), Some(0.0));
        assert_eq!(LOD_WANT.load(Ordering::Relaxed), 0);
    }
}

#[cfg(test)]
mod hdr_tests {
    use super::{SETTINGS, parse};

    #[test]
    fn the_settings_file_takes_the_hdr_words_and_numbers() {
        let row = |key: &str| SETTINGS.iter().find(|s| s.key == key).expect("the row");
        let text = |key: &str, value: &str| parse(row(key), value).map(|p| p.map(|i| row(key).choices[i].text));
        assert_eq!(text("hdr", "on"), Some(Some("on")));
        assert_eq!(text("hdr", "1"), Some(Some("on")));
        assert_eq!(text("hdr", "default"), Some(None));
        assert_eq!(text("hdr_max_nits", "auto"), Some(Some("auto")));
        assert_eq!(text("hdr_max_nits", "1000"), Some(Some("1000")));
        assert_eq!(text("hdr_max_nits", "999"), None, "a luminance not offered is reported and ignored");
        assert_eq!(text("hdr_paper_white", "150"), Some(Some("150")));
        assert_eq!(text("hdr_paper_white", "80"), Some(Some("80")));
    }
}

/// FAVELA (14/12, the user's request "limite de quadros deveria ter
/// ilimitado"): the frame-rate cap takes 120 and unlimited (the title's
/// most, 144) beside 30, 40 and 60; the title's own 144 reads as unlimited.
#[cfg(test)]
mod frame_rate_tests {
    use super::{SETTINGS, display_choice, parse};
    use larp_game::settings::{FRAME_RATE_MOST, FRAME_RATE_UNLIMITED};

    #[test]
    fn the_cap_takes_120_and_unlimited_the_titles_most() {
        let row = SETTINGS.iter().find(|s| s.key == "frame_rate").expect("the row");
        let text = |value: &str| parse(row, value).map(|p| p.map(|i| row.choices[i].text));
        let value = |value: &str| parse(row, value).flatten().map(|i| row.choices[i].value);
        for (word, fps) in [("30", 30.0), ("40", 40.0), ("60", 60.0), ("120", 120.0), (FRAME_RATE_UNLIMITED, f64::from(FRAME_RATE_MOST))] {
            assert_eq!(text(word), Some(Some(word)), "{word}");
            assert_eq!(value(word), Some(fps), "{word}");
        }
        assert_eq!(FRAME_RATE_MOST, 144);
        assert_eq!(text("144"), Some(Some(FRAME_RATE_UNLIMITED)), "the title's own most reads as unlimited");
        assert_eq!(text("default"), Some(None));
        assert_eq!(text("90"), None, "a rate not offered is reported and ignored");
        // (one choice per rate, so a value read back from the title names one)
        let mut rates: Vec<u64> = row.choices.iter().map(|c| c.value as u64).collect();
        rates.dedup();
        assert_eq!(rates.len(), row.choices.len());
        assert_eq!(display_choice(row.target, FRAME_RATE_UNLIMITED), larp_core::i18n::text("menu.choice.unlimited"));
        assert!(larp_core::i18n::text("menu.choice.unlimited").contains("144"));
        assert_eq!(display_choice(row.target, "120"), "120");
    }
}
