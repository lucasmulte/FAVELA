//! The menu over the game (FAVELA's, drawn by `larp_gpu::menu`): the mods of
//! the story mode first ([`crate::mods`]), then the pad's chord that opens it
//! (the "Controle" tab, [`chord`]), then the gameplay mechanics (the "Mecânicas"
//! tab: the first-person view and `crate::mechanics`), then the settings.
//!
//! toggled with F10 or the pad's chord, driven by a pad's d-pad or left stick, A and B, X and Y
//! and the shoulders, or by the keyboard's arrows, Enter, Escape, Delete,
//! F12, Tab and the page keys (`crate::modules::gameinput` gives the buttons
//! held at each of its polls). While it is open, and until everything is let
//! go after it closes, the title is given no pad or keyboard input.
//!
//! Left and right change the chosen option, and the change is set without
//! A or Enter (FAVELA, 13/12/2026: one behaviour for every line). One that
//! takes effect at once is set as it changes. One that has the title make
//! its picture again (a frame reset, which can hold the game for a moment)
//! is set by itself [`RESET_SETTLE`] after the last press of left or right,
//! once they are let go, so that going past its values makes one reset, not
//! one for each value (A or Enter sets it at once; Escape or B, before
//! then, leaves it as it was). One that waits for a restart is written to
//! the file as it changes: its line says it needs a restart and what this
//! run has, and the menu's note says how many wait and that F12 or Y
//! restarts the game with all of them (the game is closed the safe way and
//! started again by what started it, from the last save).
//!
//! F12 or Y, twice, starts the game again with what the file now says: the
//! menu closes, the title is suspended and its saves waited for
//! ([`super::restart_now`]), the process ends with [`RESTART_CODE`], and
//! what started it starts it anew.

use std::time::{Duration, Instant};

use larp_game::settings::{Page, Setting, Target, When};
use larp_gpu::menu::{self, HintPart, Hit, Icon, Line, Mark, Pic, Screen, Tab};
use larp_gpu::overlay::Tone;

use super::{Pick, QUEUED, State, file, state};
use crate::modules::gameinput::chord;

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// The chosen option back to its default.
pub const DEFAULT: u32 = 0x200;
/// The game again, with what the file says.
pub const RESTART: u32 = 0x400;
/// The chosen mod pinned to the favourites on top of its tab, or taken out.
pub const PIN: u32 = 0x800;
/// Contract C6 (F10 input plan, 16/12; M-K7): the first and the last line
/// of the tab (Home, End), a second key for [`PIN`] (F), and a jump to the
/// tab `n` (keys 1 to 9): `TAB_JUMP_BASE << n`, `n` below [`TAB_JUMPS`].
/// [`BACK`] (Backspace too) and [`PREV_PAGE`] (Shift+Tab too) are the ones
/// above. Defined, not given by the hub nor read here yet.
pub const FIRST: u32 = 0x1000;
pub const LAST: u32 = 0x2000;
pub const PIN_ALT: u32 = 0x4000;
pub const TAB_JUMP_BASE: u32 = 0x1_0000;
pub const TAB_JUMPS: usize = 9;

/// The process's exit code that asks for the game to be started again
/// (`Jogar-BaseNova-SeriesX.cmd` does): the settings API's.
use super::RESTART_CODE;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// Bound the wait for neutral input after closing: a drifting stick or another held input
/// gives the title its input back after this (VODKA #1078 by chooranBaba, #1118 by oVolkra,
/// released in skuza-oss/vodka v0.7.1 0585b408, GPL-3.0). Only the closing press itself
/// (F10, Escape/B), held on, keeps the title without input past it.
const SWALLOW_MAX: Duration = Duration::from_secs(2);

/// After the menu closes: what keeps the title's input from it ([`SWALLOW_MAX`]).
#[derive(Debug)]
struct CloseHold {
    /// The closing buttons held continuously since the close: these alone can outlast the
    /// deadline.
    sources: u32,
    deadline: Instant,
}
/// FAVELA (13/12): how long after the last press of left or right, both let
/// go, a value chosen for an option that remakes the picture is set.
const RESET_SETTLE: Duration = Duration::from_millis(400);

/// The tab of the mods ([`crate::mods`]): the first, and the one the menu
/// opens on. Its lines are no options of the file's.
const MODS_TAB: usize = 0;
/// FAVELA: the tab of the extreme mods (becoming someone else, the size,
/// vehicles swapped): the same lines as the mods', of their own groups
/// ([`crate::mods::Group::extreme`]).
const EXTREME_TAB: usize = 1;
/// The tab of the pad's chord that opens the menu ([`chord`]): its lines are
/// the menu's own keys of the file ([`CHORD_KEY`], [`HOLD_KEY`]).
const CONTROL_TAB: usize = 2;
/// FAVELA: the tab of the gameplay mechanics (Mecânicas): the first-person view and every
/// mechanic of `crate::mechanics` (`larp_game::settings::is_mechanic`), options of the file's.
const MECHANICS_TAB: usize = 3;
/// The first tab of the graphics settings ([`settings_tab_of`] counts from it).
const FIRST_SETTINGS_TAB: usize = 4;
/// FAVELA: the "Online" tab ([`crate::online`]), after the others, only in a multiplayer or co-op
/// session the launcher started (`FAVELA_ONLINE`): every function of the session, its key, and
/// where it can, the function itself. Its lines are no options of the file's.
const ONLINE_TAB: usize = TABS.len();
/// FAVELA: the "Rede" tab ([`crate::online::linhas_rede`]), after the Online one, in an online session: the server, the ping and
/// the line's figures, this PC's address, and the switch of the ping beside the fps counter.
const REDE_TAB: usize = TABS.len() + 1;
/// The menu's own key for the ping beside the fps counter (`on`/`off`).
pub(super) const PING_KEY: &str = "online_ping";

/// How many tabs the menu has now: [`TABS`], and the Online and Rede ones in an online session.
fn tab_count() -> usize {
    TABS.len() + 2 * usize::from(crate::online::ativo())
}

/// The menu's own keys in the settings file (`file::MENU_SECTION`): the
/// pad's chord ([`chord::parse`]) and how long it is held, in ms.
pub(super) const CHORD_KEY: &str = "menu_chord";
pub(super) const HOLD_KEY: &str = "menu_chord_hold";
/// The mods kept on top of the mods' tab ([`crate::mods::parse_favorites`]).
pub(super) const FAVORITES_KEY: &str = "mods_favorites";
/// The small window of mods ([`crate::mods_janela`]): its key, side and the pad's buttons.
pub(super) const WINDOW_KEY: &str = "mods_window_key";
pub(super) const WINDOW_SIDE: &str = "mods_window_side";
pub(super) const WINDOW_PAD: &str = "mods_window_pad";
pub(super) const WINDOW_HOLD: &str = "mods_window_hold";
/// C13 (F10 art, B7): reduced motion, `on` or `off` (the Controle tab's
/// line under "Interface").
pub(super) const CALM_KEY: &str = "menu_reduce_motion";

/// C13 (B7): [`Menu::calm`] as the small window of mods reads it (without
/// the settings' lock).
static CALM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// C13 (B7): whether the menus change their highlight without animation.
pub fn reduce_motion() -> bool {
    CALM.load(std::sync::atomic::Ordering::Relaxed)
}

/// C13 (B7): reduced motion as the settings file has it.
fn calm_of(file: &file::File) -> bool {
    file.entries().filter(|e| e.key == CALM_KEY).last().is_some_and(|e| e.value.trim().eq_ignore_ascii_case("on"))
}

/// The small window's settings as the file writes them, in the order of
/// the choices of `window_side` (the others' are in `crate::mods`).
const WINDOW_SIDE_TEXTS: [&str; 2] = ["right", "left"];

/// The small window's settings, by their mods' keys.
const WINDOW_SETTINGS: [&str; 4] = ["window_key", "window_side", "window_pad", "window_hold"];

/// Which of a small window's setting's `texts` the file's `text` is: case,
/// spaces, `_`, `-` and `+` aside, and `PgUp`, `PgDn`, `Ins`, `Numpad` as
/// `PageUp`, `PageDown`, `Insert`, `Num` (as a hand, or the launcher, may
/// write them).
fn window_choice(texts: &[&str], text: &str) -> Option<usize> {
    fn plain(t: &str) -> String {
        let s: String = t.chars().filter(|c| !matches!(c, ' ' | '_' | '-' | '+')).flat_map(char::to_lowercase).collect();
        let s = s.replacen("numpad", "num", 1);
        match s.as_str() {
            "pgup" => "pageup".to_owned(),
            "pgdn" | "pgdown" => "pagedown".to_owned(),
            "ins" => "insert".to_owned(),
            _ => s,
        }
    }
    let want = plain(text);
    texts.iter().position(|t| plain(t) == want)
}

/// The file's key and texts of a small window's setting (by its mod's key).
fn window_setting(key: &str) -> Option<(&'static str, &'static [&'static str])> {
    match key {
        "window_key" => Some((WINDOW_KEY, &crate::mods::WINDOW_KEY_FILE)),
        "window_side" => Some((WINDOW_SIDE, &WINDOW_SIDE_TEXTS)),
        "window_pad" => Some((WINDOW_PAD, &crate::mods::WINDOW_PAD_FILE)),
        "window_hold" => Some((WINDOW_HOLD, &crate::mods::WINDOW_HOLD_FILE)),
        _ => None,
    }
}

/// A small window's setting (by its mod's key) one step on (`right`), or
/// back to its first (`first`): chosen, written and told at once. Says in
/// the menu's note what else the key chosen does, if anything.
fn step_window_setting(s: &mut State, key: &str, right: bool, first: bool) {
    let (Some(i), Some((file_key, texts))) = (crate::mods::index_of(key), window_setting(key)) else { return };
    if first {
        // (The hold's first is its default, 1 s.)
        crate::mods::choose(i, usize::from(key == "window_hold"));
    } else {
        crate::mods::step(i, right);
    }
    let at = crate::mods::picked(i).min(texts.len() - 1);
    write_own(s, file_key, texts[at]);
    tell_window();
    s.menu.note = window_warning(key).map(|w| larp_core::i18n::text(w).to_owned());
}

/// What else the small window's key does now (a text of the locales), if anything.
fn window_warning(key: &str) -> Option<&'static str> {
    if key != "window_key" {
        return None;
    }
    let at = crate::mods::index_of(key).map_or(0, crate::mods::picked);
    crate::mods::window_key_warning(crate::mods::WINDOW_VKS.get(at).copied().unwrap_or(0))
}

/// The small window told how its settings stand now.
fn tell_window() {
    let at = |key: &str| crate::mods::index_of(key).map_or(0, crate::mods::picked);
    crate::mods_janela::configure(at("window_key"), at("window_side"), at("window_pad"), at("window_hold"));
}

/// The lines of the Controle tab: the chord, its recording, its hold, the
/// key; then "Atalhos rápidos" (its heading, the small window's key, pad
/// buttons and hold: the same settings as Mods extremos > Janelinha).
const CONTROL_ROWS: usize = 8;
const ROW_CHORD: usize = 0;
const ROW_RECORD: usize = 1;
const ROW_HOLD: usize = 2;
const ROW_SHORTCUTS: usize = 4;
/// The small window's settings on the Controle tab, from this row on.
const ROW_WINDOW: usize = 5;
const CONTROL_WINDOW: [&str; 3] = ["window_key", "window_pad", "window_hold"];

/// The tabs: each's name (a key of the locales) and picture.
const TABS: [(&str, Icon); 13] = [
    ("menu.tab.mods", Icon::Mods),
    ("menu.tab.extreme", Icon::Extreme),
    ("menu.tab.controle", Icon::Controle),
    ("menu.tab.mechanics", Icon::Mechanics),
    ("menu.tab.nvidia", Icon::Upscaling),
    ("menu.tab.image", Icon::Image),
    ("menu.tab.light", Icon::Light),
    ("menu.tab.geometry", Icon::Geometry),
    ("menu.tab.textures", Icon::Textures),
    ("menu.tab.water", Icon::Water),
    ("menu.tab.ray_tracing", Icon::RayTracing),
    ("menu.tab.speed", Icon::Speed),
    ("menu.tab.screen", Icon::Screen),
];

/// C13 (F10 art, B1): the Online and Rede tabs (an online session's), after [`TABS`].
const ONLINE_TABS: [(&str, Icon); 2] = [("menu.tab.online", Icon::Online), ("menu.tab.rede", Icon::Rede)];

/// The tab an option is in, by its key: a gameplay mechanic's in Mecânicas, else by
/// [`settings_tab_of`] (an option not named there is in the picture's).
fn tab_of(key: &str) -> usize {
    if larp_game::settings::is_mechanic(key) {
        return MECHANICS_TAB;
    }
    FIRST_SETTINGS_TAB + settings_tab_of(key)
}

/// FAVELA (13/12): the keys of every option of the F10 menu's graphics tabs
/// (Upscaling to Tela, not the mods', the pad's or the mechanics'), in the
/// menu's order: by tab, and in each those whose effect is known first. The
/// title's own options menu shows them on our tab Gráficos
/// (`menu_jogo::lists`, `LARP_MENU_JOGO_LISTS=all` with the tab).
pub fn graphics_keys() -> Vec<&'static str> {
    let mut keys: Vec<(usize, bool, usize, &'static str)> = larp_game::settings::SETTINGS
        .iter()
        .enumerate()
        .filter(|(_, s)| tab_of(s.key) >= FIRST_SETTINGS_TAB && s.page != Page::Experiments)
        .map(|(i, s)| (tab_of(s.key), s.page == Page::Untested, i, s.key))
        .collect();
    keys.sort_unstable();
    keys.into_iter().map(|(_, _, _, key)| key).collect()
}

/// [`tab_of`] among the tabs of the settings alone (the first of them 0).
fn settings_tab_of(key: &str) -> usize {
    match key {
        "upscaler"
        | "upscaler_mode"
        | "upscaler_sharpening"
        | "ray_reconstruction"
        | "frame_generation"
        | "frame_generation_target"
        | "frame_generator"
        | "frame_generation_backend"
        | "dlss5"
        | "reflex"
        | "frame_warp"
        | "xell"
        | "anti_lag"
        | "anti_lag_max_fps" => 0,
        "ambient_light"
        | "directional_shadow_quality"
        | "global_illumination_quality"
        | "lighting_quality"
        | "local_shadow_quality"
        | "mirror_quality"
        | "reflection_quality"
        | "directional_screen_space_shadow_quality"
        | "alpha_transmission"
        | "subsurface_scatter_quality"
        | "ssro_sample_count"
        | "world_height_shadow_quality" => 2,
        k if k.starts_with("shadow_") => 2,
        "tessellation"
        | "damage_models_enabled"
        | "decal_quality"
        | "fur_display_quality"
        | "grass_lod"
        | "hair_gpu_memory_budget"
        | "hair_simulation_quality"
        | "lod_scale"
        | "small_cull_threshold"
        | "pom_quality"
        | "tree_quality"
        | "tree_tessellation_enabled"
        | "imposter_quality"
        | "vehicle_lod_bias"
        | "vehicle_hd_count"
        | larp_game::settings::CROWD_DENSITY_KEY
        | larp_game::settings::TRAFFIC_DENSITY_KEY
        | larp_game::settings::DRAW_SCALE_KEY => 3,
        "texture_detail" | "texture_quality" | "decoration_resolution_shift" | "max_tex_upgrades_per_frame"
        | "texture_streaming_quality" | "manual_mip_bias" => 4,
        k if k.starts_with("tex_lod_scale_") || k.ends_with("_max_texture_quality") => 4,
        "particle_quality" | "deepsurface_quality" => 5,
        k if k.starts_with("water_") || k.starts_with("volumetrics_") => 5,
        "bvh_quality" | larp_game::settings::HOST_RT_KEY => 6,
        k if k.starts_with("rt_") => 6,
        "console" | "frame_rate" | "desired_fps" | "sync_interval" | "graphics_quality_preset" | "async_compute_enabled"
        | "transfer_queues_enabled" | "vrs_enabled" => 7,
        larp_game::settings::PREP_CPU_LIMIT_KEY => 7,
        "fps_counter" | "resolution" | "display_mode" | "language" => 8,
        larp_game::settings::HDR_KEY | larp_game::settings::HDR_MAX_NITS_KEY | larp_game::settings::HDR_PAPER_WHITE_KEY => 8,
        // FAVELA (16/12): the experiments in measurement, on Desempenho.
        k if k.starts_with("exp_") => 7,
        _ => 1,
    }
}

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    tab: usize,
    /// Per tab: the option the cursor is on.
    cursor: [usize; TABS.len() + 2],
    /// While a value is being chosen and not set: its index in the option's
    /// picks (0 the default). FAVELA (13/12): only for an option that
    /// remakes the picture, until [`Menu::settle`].
    edit: Option<usize>,
    /// FAVELA (13/12): when [`Menu::edit`] is set by itself (left and right
    /// let go by then; [`RESET_SETTLE`] after the last press).
    settle: Option<Instant>,
    /// The restart was asked for once: a second time makes it.
    restart: bool,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing until the closing press is let go, and the rest
    /// for at most [`SWALLOW_MAX`].
    swallow: Option<CloseHold>,
    /// A line for the next screen (a refused change).
    note: Option<String>,
    /// A chord of the player's own is being recorded (the Controle tab).
    capture: Option<chord::Capture>,
    /// The seconds the recording last showed as left.
    capture_left: u64,
    /// The mods kept on top of their tab, by their place in
    /// [`crate::mods::MODS`]; `None`: the default ones.
    favorites: Option<Vec<usize>>,
    /// The mods' groups (by their name's key) opened or folded otherwise
    /// than at first ([`Menu::folded`]).
    toggled: Vec<&'static str>,
    /// C13 (F10 art, B3): what the pointer is over and holds pressed.
    pointer: PointerHold<Hit>,
    /// C13 (B7): reduced motion ([`CALM_KEY`]): the highlight changes
    /// without its 90 ms transition.
    calm: bool,
}

impl Menu {
    /// The menu as the settings file has its own keys: the pad's chord is
    /// set from them ([`chord::set`]). A value that is none is said in the
    /// log, and the default taken.
    pub(super) fn from_file(file: &file::File) -> Menu {
        let value = |key: &str| file.entries().filter(|e| e.key == key).last().map(|e| e.value.to_owned());
        // A chord the menu would refuse (one button alone, A or an arrow
        // among them: the title's or the menu's own) is none from the file
        // either.
        let chord_bits = match value(CHORD_KEY) {
            Some(text) => chord::parse(&text).filter(|&c| c == 0 || chord::usable(c)).unwrap_or_else(|| {
                tracing::warn!("settings: {CHORD_KEY} = {text} is no chord (two or three buttons' names joined with +, or off); the default is used");
                chord::DEFAULT
            }),
            None => chord::DEFAULT,
        };
        let hold = match value(HOLD_KEY) {
            Some(text) => parse_hold(&text).unwrap_or_else(|| {
                tracing::warn!("settings: {HOLD_KEY} = {text} is no time (0 to 5000 ms); the default is used");
                chord::DEFAULT_HOLD_MS
            }),
            None => chord::DEFAULT_HOLD_MS,
        };
        chord::set(chord_bits, hold);
        println!(
            "settings       menu: the pad's chord {} (held {hold} ms) and F10 open it",
            chord::text(chord_bits)
        );
        let favorites = value(FAVORITES_KEY).map(|text| crate::mods::parse_favorites(&text));
        // FAVELA: the ping beside the fps counter in an online session (the Rede tab's switch), and its source for the counter.
        crate::online::PING_NA_TELA.store(value(PING_KEY).is_some_and(|v| v.trim().eq_ignore_ascii_case("on")), std::sync::atomic::Ordering::Relaxed);
        larp_gpu::overlay::perf::set_ping_source(crate::online::ping_na_tela);
        crate::mods_janela::set_favorites(favorites.clone().unwrap_or_else(crate::mods::default_favorites));
        // The small window's settings (none at first: no key, at the right, no pad's buttons).
        for key in WINDOW_SETTINGS {
            let Some((file_key, texts)) = window_setting(key) else { continue };
            let Some(text) = value(file_key).filter(|t| !t.trim().eq_ignore_ascii_case("default")) else { continue };
            match window_choice(texts, &text) {
                Some(at) => crate::mods::index_of(key).into_iter().for_each(|i| crate::mods::choose(i, at)),
                None => tracing::warn!("settings: {file_key} = {text} is none of {}; the default is used", texts.join(", ")),
            }
        }
        tell_window();
        let calm = calm_of(file);
        CALM.store(calm, std::sync::atomic::Ordering::Relaxed);
        Menu { favorites, calm, ..Menu::default() }
    }

    /// The mods kept on top of their tab.
    fn favorites(&self) -> Vec<usize> {
        self.favorites.clone().unwrap_or_else(crate::mods::default_favorites)
    }

    /// The mods' groups folded (their names shown, not their mods): at
    /// first every group but the favourites; A on a group's name opens or
    /// folds it.
    fn folded(&self) -> Vec<&'static str> {
        std::iter::once("mods.group.favorites")
            .chain(crate::mods::GROUPS.iter().map(|g| g.key()))
            // (The extreme tab's groups start open: it has few.)
            .filter(|key| {
                let open_at_first = *key == "mods.group.favorites" || crate::mods::GROUPS.iter().any(|g| g.extreme() && g.key() == *key);
                open_at_first == self.toggled.contains(key)
            })
            .collect()
    }

    /// The rows of the mods' tab, or of the extreme one, as they stand.
    fn mod_rows(&self, extreme: bool) -> Vec<crate::mods::Row> {
        crate::mods::tab_rows(&self.favorites(), &self.folded(), extreme)
    }
}

/// How long the chord is held, as the file has it: `default`, or ms.
fn parse_hold(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("default") {
        return Some(chord::DEFAULT_HOLD_MS);
    }
    text.parse::<u32>().ok().filter(|&ms| ms <= 5000)
}

/// The chords left and right go through, from `now`: the menu's own, the
/// player's (if it is none of them), none.
fn chord_choices(now: u32) -> Vec<u32> {
    let mut list = chord::PRESETS.to_vec();
    if now != 0 && !list.contains(&now) {
        list.push(now);
    }
    list.push(0);
    list
}

/// The holds left and right go through, from `now`: the menu's, and the
/// file's own (if it is none of them) in its place.
fn hold_choices(now: u32) -> Vec<u32> {
    let mut list = chord::HOLDS.to_vec();
    if !list.contains(&now) {
        list.push(now);
        list.sort_unstable();
    }
    list
}

/// The one after `now` in `list` (`right`), or the one before: round.
fn next_in(list: &[u32], now: u32, right: bool) -> u32 {
    let n = list.len();
    let at = list.iter().position(|&v| v == now).unwrap_or(0);
    list[(at + if right { 1 } else { n - 1 }) % n]
}

/// The options of tab `tab`, by index into the state's: those whose effect
/// is known first.
fn on_tab(s: &State, tab: usize) -> Vec<usize> {
    let mut list: Vec<usize> = (0..s.opts.len()).filter(|&i| tab_of(s.opts[i].def.key) == tab).collect();
    list.sort_by_key(|&i| s.opts[i].def.page == Page::Untested);
    list
}

/// Where `pick` stands in an option's picks: the default first.
fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the menu is shown (mouse and keyboard lets the mouse go while it is).
pub fn is_open() -> bool {
    state().as_ref().is_some_and(|s| s.menu.open)
}

/// The menu's share of a poll of the input: `held`, the actions held now,
/// whether anything at all is pressed, and `raw`, the host pads' buttons as
/// a chord has them (what a recording hears, [`chord::Capture`]). True if
/// the title is to get no input from this poll.
pub fn input(held: u32, anything: bool, raw: u32) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let pressed = held & !s.menu.held;
    let was = s.menu.held;
    s.menu.held = held;
    if s.menu.capture.is_some() {
        capture_input(s, pressed, raw);
        return true;
    }
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close_with(s, TOGGLE);
        } else {
            s.menu.open = true;
            s.menu.swallow = None;
            if s.menu.tab >= tab_count() {
                s.menu.tab = MODS_TAB;
            }
            crate::online::anunciar();
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        if let Some(hold) = &mut s.menu.swallow {
            hold.sources &= held;
            if hold.sources != 0 || (anything && Instant::now() < hold.deadline) {
                return true;
            }
            if anything {
                tracing::warn!(
                    actions = held,
                    "settings menu: input still held after closing, given back to the title"
                );
            }
            s.menu.swallow = None;
        }
        return false;
    }
    // C13 (F10 art, B3): the pointer over the menu: what it is over, what it
    // holds pressed, and a press let go on what it pressed.
    if pointer_input(s) && s.menu.open {
        show(s);
    }
    let (tab, pick) = (s.menu.tab, on_pick_row(s));
    let now = Instant::now();
    let act = acts(held, was, &mut s.menu.repeat, now, |d| repeats(tab, d, pick));
    if act != 0 {
        if act_on(s, act) == Next::Restart {
            close(s);
            // `restart_now` takes the state's lock itself: let it go first.
            drop(guard);
            restart();
            return true;
        }
        if s.menu.open {
            show(s);
        }
    }
    // FAVELA (13/12): a value chosen for an option that remakes the picture
    // is set by itself once left and right have been let go a moment.
    if s.menu.open && held & (LEFT | RIGHT) == 0 && s.menu.settle.is_some_and(|at| now >= at) {
        settle_now(s);
        show(s);
    }
    true
}

/// C13 (F10 art, B3): one poll of the pointer over the open menu
/// (`mnk::overlay_pointer`, C4; what is under it, `menu::hit`, C5): true
/// if the screen changed. C4 tells the left button's press, not its hold:
/// a press is let go at the next poll, so a click acts on what it pressed.
fn pointer_input(s: &mut State) -> bool {
    let Some(p) = crate::modules::gameinput::mnk::overlay_pointer() else {
        // (Final review, 17/12: no pointer, or the game without the focus:
        // nothing is under it or held, so the light does not stay on a line
        // and a press begun before acts on nothing once it is back.)
        return s.menu.pointer.clear();
    };
    let before = (s.menu.pointer.hover, s.menu.pointer.shown_pressed());
    let target = s.menu.pointer.step(menu::hit(p.x, p.y), p.left);
    let acted = target.is_some_and(|t| pointer_act(s, t));
    acted || before != (s.menu.pointer.hover, s.menu.pointer.shown_pressed())
}

/// C13 (B3): a click let go on `target`: a tab is opened; a line chosen
/// (a second click on the chosen one is A); the chosen line's ‹ or › is
/// left or right where its value is chosen with them ([`Line::steps`]),
/// unless the value stands at that end. True if anything changed.
fn pointer_act(s: &mut State, target: Hit) -> bool {
    let tab = s.menu.tab;
    match target {
        Hit::Tab(t) if t < tab_count() && t != tab => {
            settle_now(s);
            s.menu.tab = t;
            true
        }
        Hit::Row(r) | Hit::StepLeft(r) | Hit::StepRight(r) => {
            let (lines, at) = lines_of(s);
            let Some(line) = lines.get(r) else { return false };
            // (A group's name of the mods opens and folds; the other headings are never chosen.)
            if line.header && !is_mods_tab(tab) {
                return false;
            }
            // (Final review, 17/12: one click on a ‹ › never does an action, a
            // switch or a mod done once, the Online tab's "Sair" among them: on
            // a line not chosen yet it only chooses it, and only the lines
            // whose value is chosen with them have them.)
            let act = match target {
                Hit::StepLeft(_) | Hit::StepRight(_) if r != at => 0,
                Hit::StepLeft(_) | Hit::StepRight(_) if !line.steps => return false,
                Hit::StepLeft(_) if !line.at_first => LEFT,
                Hit::StepRight(_) if !line.at_last => RIGHT,
                Hit::Row(_) if r == at => CONFIRM,
                Hit::Row(_) => 0,
                _ => return false,
            };
            if r != at {
                settle_now(s);
                s.menu.cursor[tab] = r;
            }
            if act != 0 {
                let _ = act_on(s, act);
            }
            true
        }
        _ => false,
    }
}

/// FAVELA (13/12): the value being chosen ([`Menu::edit`]) is set now, on
/// the option the cursor is on: by itself after [`RESET_SETTLE`], and before
/// the cursor, the tab or the menu moves away from it.
fn settle_now(s: &mut State) {
    s.menu.settle = None;
    let Some(e) = s.menu.edit.take() else { return };
    let tab = s.menu.tab;
    if is_mods_tab(tab) || tab == CONTROL_TAB {
        return;
    }
    let list = on_tab(s, tab);
    let top = preset_rows(tab);
    let at = s.menu.cursor[tab].min((list.len() + top).saturating_sub(1));
    if top == 1 && at == 0 {
        apply_preset(s, e);
    } else if let Some(&o) = list.get(at - top) {
        change(s, o, pick(e));
    }
}

/// FAVELA (13/12): the tab whose first row is the graphics preset (Imagem):
/// the same presets as the launcher and the title's own menu, by the same
/// names (Xbox 360, Xbox One, Xbox Series S, Xbox Series X Médio, Xbox
/// Series X Alto, PS5 Pro, PC; Personalizado when the options are none of
/// them), applied by `api::apply_profile_in` like theirs, in the same file.
fn preset_tab() -> usize {
    TABS.iter().position(|t| t.0 == "menu.tab.image").unwrap_or(usize::MAX)
}

/// The rows before tab `tab`'s options: the preset's on [`preset_tab`].
fn preset_rows(tab: usize) -> usize {
    usize::from(tab == preset_tab())
}

/// Where the preset of the file stands among those shown
/// (`profiles::shown`), and how many there are: the custom one (none of
/// them) is past the last.
fn preset_place(s: &State) -> (usize, usize) {
    let shown = larp_game::profiles::shown();
    let at = super::api::profile_of(s).and_then(|p| shown.iter().position(|q| *q == p)).unwrap_or(shown.len());
    (at, shown.len())
}

/// Preset `i` of those shown, applied (a change of console, the host's rays
/// or the output's size among them waits for the restart, as each option
/// says, and the note counts it).
fn apply_preset(s: &mut State, i: usize) {
    let Some(&p) = larp_game::profiles::shown().get(i) else { return };
    let (changed, left) = super::api::apply_profile_with_note(s, p);
    println!("settings       menu: graphics preset {} ({changed} options changed, {left} left as they are)", p.name());
}

/// The preset's name as the menus show it (`game_menu.profile.*`), `None` for custom.
fn preset_name(p: Option<larp_game::profiles::Profile>) -> String {
    let key = p.map_or("custom", larp_game::profiles::Profile::name);
    larp_core::i18n::text(&format!("game_menu.profile.{key}")).to_owned()
}

/// The preset's mark: the Xbox's on the consoles', the PlayStation's on the
/// PS5 Pro's (ultra), the PC's on the PC's (extreme), none on custom.
fn preset_mark(p: Option<larp_game::profiles::Profile>) -> Option<Mark> {
    use larp_game::profiles::Profile;
    match p? {
        Profile::Ultra => Some(Mark::PlayStation),
        Profile::Extreme => Some(Mark::Pc),
        _ => Some(Mark::Xbox),
    }
}

/// The preset's row: the file's preset, or the one being chosen (`edit`, an
/// index of those shown).
fn preset_line(s: &State, edit: Option<usize>) -> Line {
    use larp_core::i18n::text;
    let shown = larp_game::profiles::shown();
    let now = super::api::profile_of(s);
    let showing = match edit {
        Some(i) => shown.get(i).copied(),
        None => now,
    };
    let extreme = shown.contains(&larp_game::profiles::Profile::Extreme);
    Line {
        label: text("game_menu.profile.label").to_owned(),
        value: preset_name(showing),
        choosing: edit.is_some(),
        steps: true,
        about: text(if extreme { "game_menu.profile.about_extreme" } else { "game_menu.profile.about" }).to_owned(),
        status: String::new(),
        seal: text("menu.when.reset").to_owned(),
        tone: Tone::Later,
        header: false,
        mark: preset_mark(showing),
        ..Default::default()
    }
}

/// Whether direction `d`, held, repeats on tab `tab`: on the mods' tab
/// left and right do a mod (a vehicle, a weather, a teleport), and on the
/// Controle tab they change the chord that opens the menu, so on both they
/// act on a new press only (as on the Online and Rede tabs, whose lines do
/// things); up and down repeat everywhere, and left and
/// right on a mod's row that chooses a value (`pick`: they only choose).
/// What one poll of the menu does, from what is `held` now and what `was`:
/// what was pressed anew (A, B and the rest once a press, however long held),
/// and a direction held, again after [`REPEAT_AFTER`] then every
/// [`REPEAT_EVERY`] where `again` lets it.
fn acts(held: u32, was: u32, repeat: &mut Option<(u32, Instant)>, now: Instant, again: impl Fn(u32) -> bool) -> u32 {
    let pressed = held & !was;
    let mut act = pressed;
    match *repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            *repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => *repeat = None,
        Some((d, at)) if now >= at => {
            if again(d) {
                act |= d;
            }
            *repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    act
}

fn repeats(tab: usize, d: u32, pick: bool) -> bool {
    (!is_mods_tab(tab) && tab != CONTROL_TAB && tab != ONLINE_TAB && tab != REDE_TAB) || d & (UP | DOWN) != 0 || (is_mods_tab(tab) && pick)
}

/// Whether `tab` shows mods (the mods' tab or the extreme one).
fn is_mods_tab(tab: usize) -> bool {
    tab == MODS_TAB || tab == EXTREME_TAB
}

/// Whether the cursor is on a mod that chooses a value, on the mods' tab.
fn on_pick_row(s: &State) -> bool {
    use crate::mods::{Kind, MODS, Row, row_at};
    if !is_mods_tab(s.menu.tab) {
        return false;
    }
    let rows = s.menu.mod_rows(s.menu.tab == EXTREME_TAB);
    matches!(rows.get(row_at(&rows, s.menu.cursor[s.menu.tab])), Some(Row::Mod(i)) if MODS[*i].kind == Kind::Pick)
}

fn close(s: &mut State) {
    close_with(s, BACK);
}

/// [`close`], by the press of `sources` (F10, or Escape/B): the title gets nothing while those
/// stay held, and nothing else held for at most [`SWALLOW_MAX`] (VODKA #1118).
fn close_with(s: &mut State, sources: u32) {
    stop_capture(s);
    // (A value still being chosen is set: closing is not cancelling; Escape
    // or B on a value being chosen took it back before this.)
    settle_now(s);
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.restart = false;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.pointer = PointerHold::default();
    s.menu.swallow = Some(CloseHold { sources: s.menu.held & sources, deadline: Instant::now() + SWALLOW_MAX });
    menu::hide();
}

/// What [`input`] does after an action: the menu goes on, or the game is to
/// be started again (made there, with the state's lock let go).
#[derive(PartialEq, Eq)]
enum Next {
    Stay,
    Restart,
}

fn act_on(s: &mut State, act: u32) -> Next {
    s.menu.note = None;
    let asked = std::mem::take(&mut s.menu.restart);
    if act & RESTART != 0 {
        settle_now(s);
        if asked {
            return Next::Restart;
        }
        s.menu.restart = true;
        return Next::Stay;
    }
    act_on_rest(s, act, asked);
    Next::Stay
}

/// The actions other than the restart; `asked`: a restart was asked for
/// once before this.
fn act_on_rest(s: &mut State, act: u32, asked: bool) {
    if asked && act & BACK != 0 {
        return;
    }
    let tabs = tab_count();
    if act & (PREV_PAGE | NEXT_PAGE) != 0 {
        settle_now(s);
        s.menu.tab = (s.menu.tab + if act & NEXT_PAGE != 0 { 1 } else { tabs - 1 }) % tabs;
        return;
    }
    let tab = s.menu.tab;
    if is_mods_tab(tab) {
        return act_on_mods(s, act);
    }
    if tab == CONTROL_TAB {
        return act_on_control(s, act);
    }
    if tab == ONLINE_TAB || tab == REDE_TAB {
        return act_on_online(s, act);
    }
    let list = on_tab(s, tab);
    let top = preset_rows(tab);
    let rows = list.len() + top;
    let at = s.menu.cursor[tab].min(rows.saturating_sub(1));
    if act & BACK != 0 {
        s.menu.settle = None;
        if s.menu.edit.take().is_none() {
            close(s);
        }
        return;
    }
    if rows == 0 {
        return;
    }
    if act & (UP | DOWN) != 0 {
        settle_now(s);
        s.menu.cursor[tab] = (at + if act & DOWN != 0 { 1 } else { rows - 1 }) % rows;
        return;
    }
    // FAVELA (13/12): the preset's row (Imagem): left and right go through the
    // presets shown, set by themselves as an option that remakes the picture
    // is (one apply for going past several); A or Enter sets it now.
    if top == 1 && at == 0 {
        let (stands, n) = preset_place(s);
        if act & (LEFT | RIGHT) != 0 && n > 0 {
            let from = s.menu.edit.unwrap_or(stands.min(n));
            let to = if act & RIGHT != 0 { (from + 1) % n } else { (from + n - 1) % n };
            s.menu.edit = (to != stands).then_some(to);
            s.menu.settle = s.menu.edit.map(|_| Instant::now() + RESET_SETTLE);
        } else if act & CONFIRM != 0 && s.menu.edit.is_some() {
            settle_now(s);
        }
        return;
    }
    let Some(&o) = list.get(at - top) else { return };
    if let Some(var) = s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
        s.menu.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[&var]));
        return;
    }
    let stands = index(s.opts[o].wanted);
    if act & DEFAULT != 0 {
        s.menu.edit = None;
        s.menu.settle = None;
        change(s, o, None);
    } else if act & (LEFT | RIGHT) != 0 {
        let n = s.opts[o].def.choices.len() + 1;
        let to = (s.menu.edit.unwrap_or(stands) + if act & RIGHT != 0 { 1 } else { n - 1 }) % n;
        // FAVELA (13/12): no A or Enter for any line (the module's head).
        match applies(s.opts[o].when(s.live)) {
            super::Applies::Reset => {
                s.menu.edit = (to != stands).then_some(to);
                s.menu.settle = s.menu.edit.map(|_| Instant::now() + RESET_SETTLE);
            }
            super::Applies::Now | super::Applies::Start => {
                s.menu.edit = None;
                s.menu.settle = None;
                change(s, o, pick(to));
            }
        }
    } else if act & CONFIRM != 0
        && let Some(e) = s.menu.edit.take()
    {
        s.menu.settle = None;
        change(s, o, pick(e));
    }
}

/// FAVELA (13/12): how a change of a line of the F10 menu takes hold, by
/// when the option takes effect: at once (`Now`), at once by a frame reset
/// that remakes the picture (`Reset`, set by itself after left and right),
/// or at the next start (`Start`, the line says so and F12 or Y restarts).
/// Every option of the settings is one of the three
/// (`docs/f10-inventario.md`; a test keeps the two together).
pub(super) fn applies(when: When) -> super::Applies {
    match when {
        When::Now => super::Applies::Now,
        When::Reset => super::Applies::Reset,
        When::Start(_) => super::Applies::Start,
    }
}

/// The actions on the tab of the mods: up and down move from row to row
/// (a group's name too: A, left or right on it opens or folds the group);
/// on a mod, A (or left and right, pressed anew: held, they do not repeat
/// here, [`repeats`]) switches it or does it once, and on a mod that
/// chooses a value left and right choose (held, they repeat) and A does it;
/// X switches all off, R3 (Insert) pins the mod to the favourites on top or
/// takes it out (written to the file at once).
fn act_on_mods(s: &mut State, act: u32) {
    use crate::mods::{Kind, Pressed, Row, favorites_text, next_row, row_at, tab_rows, toggle_favorite};
    use larp_core::i18n::{format, text};
    if act & BACK != 0 {
        close(s);
        return;
    }
    let tab = s.menu.tab;
    let extreme = tab == EXTREME_TAB;
    let mut favorites = s.menu.favorites();
    let list = s.menu.mod_rows(extreme);
    let at = row_at(&list, s.menu.cursor[tab]);
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[tab] = next_row(&list, at, act & DOWN != 0);
        return;
    }
    if act & DEFAULT != 0 {
        let off = crate::mods::all_off();
        s.menu.note = Some(format("mods.note.all_off", &[&off]));
        return;
    }
    let i = match list.get(at) {
        Some(&Row::Mod(i)) => i,
        Some(&Row::Header(key)) => {
            if act & (CONFIRM | LEFT | RIGHT) != 0 {
                if let Some(k) = s.menu.toggled.iter().position(|t| *t == key) {
                    s.menu.toggled.remove(k);
                } else {
                    s.menu.toggled.push(key);
                }
            }
            return;
        }
        None => return,
    };
    let kind = crate::mods::MODS[i].kind;
    if act & PIN != 0 {
        let pinned = toggle_favorite(&mut favorites, i);
        write_own(s, FAVORITES_KEY, &favorites_text(&favorites));
        // The cursor stays on the mod, wherever it went.
        let list = tab_rows(&favorites, &s.menu.folded(), extreme);
        s.menu.cursor[tab] = list.iter().position(|r| *r == Row::Mod(i)).unwrap_or(0);
        crate::mods_janela::set_favorites(favorites.clone());
        s.menu.favorites = Some(favorites);
        let label = text(&format!("mods.{}.label", crate::mods::MODS[i].key)).to_owned();
        s.menu.note = Some(format(if pinned { "mods.note.pinned" } else { "mods.note.unpinned" }, &[&label]));
    } else if crate::mods::not_yet(i) && act & (CONFIRM | LEFT | RIGHT) != 0 {
        // Not in this build yet: nothing chosen, nothing asked for; the line says why.
        s.menu.note = Some(text("mods.status.not_yet").to_owned());
    } else if window_setting(crate::mods::MODS[i].key).is_some() && act & (CONFIRM | LEFT | RIGHT) != 0 {
        // The small window's own settings: chosen, written and told at once.
        step_window_setting(s, crate::mods::MODS[i].key, act & LEFT == 0, false);
    } else if kind == Kind::Pick && act & (LEFT | RIGHT) != 0 {
        crate::mods::step(i, act & RIGHT != 0);
    } else if act & (CONFIRM | LEFT | RIGHT) != 0 {
        match crate::mods::press(i) {
            Err(why) => s.menu.note = Some(text(mod_state_text(why)).to_owned()),
            Ok(Pressed::Order(crate::mods::Order::Pick(..))) => {
                s.menu.note = Some(text(if crate::mods::MODS[i].key == "become" { "mods.note.become" } else { "mods.note.done" }).to_owned());
            }
            Ok(_) => {}
        }
    }
}

/// FAVELA: the Online tab's lines ([`crate::online::linhas`]) for the session now.
/// The lines of the Online tab or of the Rede tab.
fn online_rows_of(tab: usize) -> Vec<crate::online::Linha> {
    let Some(modo) = crate::online::modo() else { return Vec::new() };
    let e = crate::online::estado();
    if tab == REDE_TAB { crate::online::linhas_rede(&e, &t_owned, &f_owned) } else { crate::online::linhas(modo, &e, &t_owned, &f_owned) }
}

fn t_owned(k: &str) -> String {
    larp_core::i18n::text(k).to_owned()
}

fn f_owned(k: &str, a: &[&str]) -> String {
    let args: Vec<&dyn std::fmt::Display> = a.iter().map(|s| s as &dyn std::fmt::Display).collect();
    larp_core::i18n::format(k, &args)
}

/// The next line of the Online tab from `at` that is no header (`down`), or the one before.
fn next_online_row(rows: &[crate::online::Linha], at: usize, down: bool) -> usize {
    let n = rows.len();
    if n == 0 {
        return 0;
    }
    let mut i = at.min(n - 1);
    for _ in 0..n {
        i = (i + if down { 1 } else { n - 1 }) % n;
        if !rows[i].cabecalho {
            return i;
        }
    }
    at.min(n - 1)
}

/// The actions on the Online tab: up and down move past the headers; A (or left and right, pressed
/// anew) does the line's function when it has one, else says its key.
fn act_on_online(s: &mut State, act: u32) {
    use larp_core::i18n::{format, text};
    if act & BACK != 0 {
        close(s);
        return;
    }
    let tab = s.menu.tab;
    let rows = online_rows_of(tab);
    let at = s.menu.cursor[tab].min(rows.len().saturating_sub(1));
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[tab] = next_online_row(&rows, at, act & DOWN != 0);
        return;
    }
    let Some(row) = rows.get(at) else { return };
    if act & (CONFIRM | LEFT | RIGHT) == 0 || row.cabecalho {
        return;
    }
    // The Rede tab's switches: the menu's own, not commands to sixm.
    use std::sync::atomic::Ordering::Relaxed;
    match row.acao.as_deref() {
        Some(crate::online::ACAO_PING_NA_TELA) => {
            let agora = !crate::online::PING_NA_TELA.load(Relaxed);
            crate::online::PING_NA_TELA.store(agora, Relaxed);
            write_own(s, PING_KEY, if agora { "on" } else { "off" });
            return;
        }
        Some(crate::online::ACAO_MOSTRAR_IP) => {
            crate::online::MOSTRAR_IP.store(!crate::online::MOSTRAR_IP.load(Relaxed), Relaxed);
            return;
        }
        _ => {}
    }
    s.menu.note = Some(match &row.acao {
        Some(cmd) => match crate::online::enviar(cmd) {
            Ok(()) => format("online.note.sent", &[&row.titulo]),
            Err(why) => format("online.note.not_sent", &[&why]),
        },
        None => text("online.note.info").to_owned(),
    });
}

/// The Online tab as lines of the screen, and the chosen line.
fn online_lines(s: &State) -> (Vec<Line>, usize) {
    let tab = s.menu.tab;
    let rows = online_rows_of(tab);
    let mut at = s.menu.cursor[tab].min(rows.len().saturating_sub(1));
    if rows.get(at).is_some_and(|r| r.cabecalho) {
        at = next_online_row(&rows, at, true);
    }
    let lines = rows
        .into_iter()
        .map(|r| Line {
            label: r.titulo,
            value: r.valor,
            choosing: false,
            about: r.sobre,
            status: String::new(),
            seal: String::new(),
            tone: if r.cabecalho { Tone::Heading } else if r.acao.is_some() { Tone::Now } else { Tone::Fixed },
            header: r.cabecalho,
            mark: None,
            ..Default::default()
        })
        .collect();
    (lines, at)
}

/// The locales' key for why a mod is as it is.
fn mod_state_text(state: crate::mods::State) -> &'static str {
    use crate::mods::State::{NoTitle, Off, OtherBuild, Ready, Waiting};
    match state {
        Off => "mods.status.off",
        NoTitle => "mods.status.no_title",
        OtherBuild => "mods.status.other_build",
        Waiting => "mods.status.waiting",
        Ready => "mods.status.ready",
    }
}

/// The actions on the Controle tab: up and down move; left and right go
/// through the chords and the holds (each set at once, and written to the
/// file); A on the recording's line starts it; X (Delete) puts the line's
/// value back to its default.
fn act_on_control(s: &mut State, act: u32) {
    if act & BACK != 0 {
        close(s);
        return;
    }
    let extra = control_extra();
    let rows = CONTROL_ROWS + extra.len();
    let at = s.menu.cursor[CONTROL_TAB].min(rows - 1);
    if act & (UP | DOWN) != 0 {
        let step = if act & DOWN != 0 { 1 } else { rows - 1 };
        // (The headings are passed over: the shortcuts', C13's "Interface" and the pads'.)
        let heading = |r: usize| r == ROW_SHORTCUTS || matches!(r.checked_sub(CONTROL_ROWS).and_then(|k| extra.get(k)), Some(ControlExtra::Heading(_)));
        let mut to = (at + step) % rows;
        for _ in 0..rows {
            if !heading(to) {
                break;
            }
            to = (to + step) % rows;
        }
        s.menu.cursor[CONTROL_TAB] = to;
        return;
    }
    // C13 (F10 art, B7): reduced motion, set at once and written to the file.
    if let Some(ControlExtra::ReduceMotion) = at.checked_sub(CONTROL_ROWS).and_then(|k| extra.get(k)) {
        if act & (DEFAULT | CONFIRM | LEFT | RIGHT) != 0 {
            let on = act & DEFAULT == 0 && !s.menu.calm;
            set_calm(s, on);
        }
        return;
    }
    if let Some(&key) = at.checked_sub(ROW_WINDOW).and_then(|k| CONTROL_WINDOW.get(k)) {
        if act & DEFAULT != 0 {
            step_window_setting(s, key, true, true);
        } else if act & (CONFIRM | LEFT | RIGHT) != 0 {
            step_window_setting(s, key, act & LEFT == 0, false);
        }
        return;
    }
    let right = act & RIGHT != 0;
    let sideways = act & (LEFT | RIGHT) != 0;
    match at {
        ROW_CHORD if act & DEFAULT != 0 => set_chord(s, chord::DEFAULT),
        ROW_CHORD if sideways => {
            let now = chord::chord();
            set_chord(s, next_in(&chord_choices(now), now, right));
        }
        ROW_RECORD if act & CONFIRM != 0 => start_capture(s),
        ROW_HOLD if act & DEFAULT != 0 => set_hold(s, chord::DEFAULT_HOLD_MS),
        ROW_HOLD if sideways => {
            let now = chord::hold_ms();
            set_hold(s, next_in(&hold_choices(now), now, right));
        }
        _ => {}
    }
}

/// C13 (B7): reduced motion on or off, from now on and in the file.
fn set_calm(s: &mut State, on: bool) {
    s.menu.calm = on;
    CALM.store(on, std::sync::atomic::Ordering::Relaxed);
    write_own(s, CALM_KEY, if on { "on" } else { "off" });
}

/// The chord that opens the menu is `to` (0: none), from now on and in the file.
fn set_chord(s: &mut State, to: u32) {
    chord::set(to, chord::hold_ms());
    write_own(s, CHORD_KEY, &chord::text(to));
}

/// The chord is held `ms` before the menu opens, from now on and in the file.
fn set_hold(s: &mut State, ms: u32) {
    chord::set(chord::chord(), ms);
    write_own(s, HOLD_KEY, &ms.to_string());
}

/// One of the menu's own keys written to the file at once.
fn write_own(s: &mut State, key: &str, value: &str) {
    s.file.set_in(key, value, file::MENU_SECTION);
    let saved = match super::write_file(s) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    println!("settings       menu: {key} = {value}, at once; {saved}");
}

/// A chord of the player's own is recorded from now ([`capture_input`]).
fn start_capture(s: &mut State) {
    s.menu.capture = Some(chord::Capture::new(chord::now_ms()));
    s.menu.capture_left = 0;
    s.menu.note = None;
    chord::set_capturing(true);
}

fn stop_capture(s: &mut State) {
    s.menu.capture = None;
    chord::set_capturing(false);
}

/// A poll while a chord is recorded: what the pads hold is heard, and the
/// menu's own actions are not taken. The keyboard's Escape (or F10, which
/// also closes the menu) cancels it; a pad's B tapped alone does too.
fn capture_input(s: &mut State, pressed: u32, raw: u32) {
    use chord::Heard;
    use larp_core::i18n::{format, text};
    let now = chord::now_ms();
    let cancel = pressed & TOGGLE != 0 || (pressed & BACK != 0 && raw & chord::PAD_B == 0);
    let Some(capture) = s.menu.capture.as_mut() else {
        return;
    };
    let heard = if cancel { Heard::Cancelled } else { capture.step(raw, now) };
    let left = capture.left_s(now);
    let sony = chord::playstation();
    let note = match heard {
        Heard::Waiting => {
            if left == s.menu.capture_left {
                return;
            }
            s.menu.capture_left = left;
            None
        }
        Heard::Got(bits) => {
            stop_capture(s);
            set_chord(s, bits);
            Some(format("controle.note.recorded", &[&chord::label(bits, sony)]))
        }
        Heard::Refused(bits) => Some(format("controle.note.refused", &[&chord::label(bits, sony)])),
        Heard::Cancelled => {
            stop_capture(s);
            Some(text("controle.note.cancelled").to_owned())
        }
        Heard::Late => {
            stop_capture(s);
            Some(text("controle.note.late").to_owned())
        }
    };
    if note.is_some() {
        s.menu.note = note;
    }
    if pressed & TOGGLE != 0 {
        close(s);
    } else {
        show(s);
    }
}

/// The chord that opens the menu as the player's pad has it written: a
/// chord of the menu's by its buttons, the player's own marked so, none as
/// "off".
fn chord_value(now: u32, sony: bool) -> String {
    use larp_core::i18n::{format, text};
    if now == 0 {
        text("menu.choice.off").to_owned()
    } else if chord::PRESETS.contains(&now) {
        chord::label(now, sony)
    } else {
        format("controle.value.custom", &[&chord::label(now, sony)])
    }
}

/// What opens and closes the menu, for its hints: F10, and the chord.
fn open_hint() -> String {
    use larp_core::i18n::{format, text};
    match chord::chord() {
        0 => text("controle.hint.key_only").to_owned(),
        now => format("controle.hint.open", &[&chord::label(now, chord::playstation())]),
    }
}

/// The Controle tab as lines of the screen.
fn control_lines(s: &State) -> Vec<Line> {
    use larp_core::i18n::{format, text};
    let sony = chord::playstation();
    let pad = text(if sony { "controle.status.playstation" } else { "controle.status.xbox" }).to_owned();
    let line = |key: &str, value: String, status: String| Line {
        label: text(&format!("controle.{key}.label")).to_owned(),
        value,
        choosing: false,
        about: text(&format!("controle.{key}.about")).to_owned(),
        status,
        seal: text("menu.effect.now").to_owned(),
        tone: Tone::Now,
        header: false,
        mark: None,
        ..Default::default()
    };
    let record = match &s.menu.capture {
        Some(c) => format("controle.record.listening", &[&c.left_s(chord::now_ms())]),
        None => text("controle.record.value").to_owned(),
    };
    let hold = match chord::hold_ms() {
        0 => text("controle.hold.now").to_owned(),
        ms => format("controle.hold.ms", &[&ms]),
    };
    let mut lines = vec![
        line("open", chord_value(chord::chord(), sony), pad.clone()),
        line("record", record, pad),
        line("hold", hold, String::new()),
        line("key", "F10".to_owned(), String::new()),
    ];
    // (The chord and the hold are chosen with ‹ ›; the recording is started, F10 is fixed.)
    lines[ROW_CHORD].steps = true;
    lines[ROW_HOLD].steps = true;
    // Quick shortcuts: the small window of mods, as on Mods extremos > Janelinha.
    lines.push(Line {
        label: text("controle.shortcuts.label").to_owned(),
        value: String::new(),
        choosing: false,
        about: text("controle.shortcuts.about").to_owned(),
        status: String::new(),
        seal: String::new(),
        tone: Tone::Heading,
        header: true,
        mark: None,
        ..Default::default()
    });
    let shown = crate::mods::shown();
    for key in CONTROL_WINDOW {
        let Some(i) = crate::mods::index_of(key) else { continue };
        let value = shown.get(i).map(|m| m.value.clone()).unwrap_or_default();
        lines.push(Line {
            label: text(&format!("mods.{key}.label")).to_owned(),
            // (C13: the ‹ › are drawn by the menu, never in the value's text.)
            value,
            choosing: true,
            steps: true,
            about: text(&format!("mods.{key}.about")).to_owned(),
            status: window_warning(key).map(|w| text(w).to_owned()).unwrap_or_default(),
            seal: text("menu.effect.now").to_owned(),
            tone: Tone::Now,
            header: false,
            mark: None,
            ..Default::default()
        });
    }
    // C13 (F10 art, B5, B7): "Interface" (reduced motion), the pads and the speaker.
    for row in control_extra() {
        lines.push(match row {
            ControlExtra::Heading(key) => Line {
                label: text(&format!("{key}.label")).to_owned(),
                about: text(&format!("{key}.about")).to_owned(),
                tone: Tone::Heading,
                header: true,
                ..Default::default()
            },
            ControlExtra::ReduceMotion => Line {
                label: text("setting.reduce_motion.label").to_owned(),
                value: text(if s.menu.calm { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
                about: text("setting.reduce_motion.about").to_owned(),
                seal: text("menu.effect.now").to_owned(),
                tone: Tone::Now,
                steps: true,
                ..Default::default()
            },
            ControlExtra::Pad(pad) => pad_line(&pad),
            ControlExtra::Speaker => speaker_line(),
        });
    }
    lines
}

/// FAVELA (13/12, the test run's `menu-em:`): the menu open on mod `i`'s
/// line, in its tab (its group opened if folded), as the player would leave
/// it after moving there. False without a menu or a line for it.
pub fn point_at_mod(i: usize) -> bool {
    use crate::mods::Row;
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return false };
    let Some(def) = crate::mods::MODS.get(i) else { return false };
    let extreme = def.group.extreme();
    let tab = if extreme { EXTREME_TAB } else { MODS_TAB };
    let mut rows = s.menu.mod_rows(extreme);
    if !rows.contains(&Row::Mod(i)) {
        let key = def.group.key();
        if let Some(k) = s.menu.toggled.iter().position(|t| *t == key) {
            s.menu.toggled.remove(k);
        } else {
            s.menu.toggled.push(key);
        }
        rows = s.menu.mod_rows(extreme);
    }
    let Some(at) = rows.iter().position(|r| *r == Row::Mod(i)) else { return false };
    s.menu.open = true;
    s.menu.swallow = None;
    s.menu.tab = tab;
    s.menu.cursor[tab] = at;
    show(s);
    true
}

/// FAVELA (13/12, the test run): the line the open menu shows as chosen,
/// its label and value as drawn, and its mod; none with the menu closed or
/// off the mods.
pub fn chosen_line() -> Option<(String, String, Option<usize>)> {
    let guard = state();
    let s = guard.as_ref()?;
    if !s.menu.open || !is_mods_tab(s.menu.tab) {
        return None;
    }
    let (lines, at) = mod_lines(s);
    let rows = s.menu.mod_rows(s.menu.tab == EXTREME_TAB);
    let i = match rows.get(at) {
        Some(&crate::mods::Row::Mod(i)) => Some(i),
        _ => None,
    };
    lines.get(at).map(|l| (l.label.clone(), l.value.clone(), i))
}

/// The mods as lines of the screen, in the tab's rows (the favourites on
/// top, then the groups, [`crate::mods::rows`]), and the chosen line.
fn mod_lines(s: &State) -> (Vec<Line>, usize) {
    use crate::mods::{Kind, Row, State as Mod};
    use larp_core::i18n::text;
    let favorites = s.menu.favorites();
    let folded = s.menu.folded();
    let list = crate::mods::tab_rows(&favorites, &folded, s.menu.tab == EXTREME_TAB);
    let shown = crate::mods::shown();
    let lines = list
        .iter()
        .filter_map(|row| match *row {
            Row::Header(key) => Some(Line {
                label: text(key).to_owned(),
                value: format!("{} {}", crate::mods::group_size(&favorites, key), if folded.contains(&key) { "▸" } else { "▾" }),
                choosing: false,
                about: text("mods.group.about").to_owned(),
                status: String::new(),
                seal: String::new(),
                tone: Tone::Heading,
                header: true,
                mark: None,
                // C13 (F10 art, B2): the group's picture.
                lead: crate::mods_janela::group_pic(key),
                ..Default::default()
            }),
            // (A mod that does not work in this build yet: shown, greyed, with why, never pressed.)
            Row::Mod(i) if crate::mods::not_yet(i) => shown.get(i).map(|m| Line {
                label: text(&format!("mods.{}.label", m.key)).to_owned(),
                value: text("mods.value.not_yet").to_owned(),
                choosing: false,
                about: text(&format!("mods.{}.about", m.key)).to_owned(),
                status: text("mods.status.not_yet").to_owned(),
                seal: text(if favorites.contains(&i) { "mods.seal.pinned" } else { "mods.seal.unpinned" }).to_owned(),
                tone: Tone::Fixed,
                header: false,
                mark: None,
                badges: crate::mods_janela::mod_badges(i, m),
                ..Default::default()
            }),
            Row::Mod(i) => shown.get(i).map(|m| Line {
                label: text(&format!("mods.{}.label", m.key)).to_owned(),
                value: match (m.kind, m.on) {
                    // (C13: the ‹ › are drawn by the menu, never in the value's text.)
                    (Kind::Pick, _) => m.value.clone(),
                    (Kind::Once, _) => text("mods.value.once").to_owned(),
                    (Kind::Switch, true) => text("menu.choice.on").to_owned(),
                    (Kind::Switch, false) => text("menu.choice.off").to_owned(),
                },
                choosing: m.kind == Kind::Pick,
                // (A mod that picks a value and the small window's settings; a
                // switch or a mod done once takes A, a click or a press of a side.)
                steps: m.kind == Kind::Pick || window_setting(m.key).is_some(),
                about: text(&format!("mods.{}.about", m.key)).to_owned(),
                // C13 (F10 art, B2): a risky mod says so first ("do not save with it on").
                status: match crate::mods_janela::risk_text(crate::mods::risk_of(i)) {
                    Some(risk) => format!("{}  {}", text(risk), text(mod_state_text(m.state))),
                    None => text(mod_state_text(m.state)).to_owned(),
                },
                seal: text(if favorites.contains(&i) { "mods.seal.pinned" } else { "mods.seal.unpinned" }).to_owned(),
                tone: match m.state {
                    Mod::Ready => Tone::Now,
                    Mod::Waiting | Mod::NoTitle => Tone::Later,
                    Mod::Off | Mod::OtherBuild => Tone::Fixed,
                },
                header: false,
                mark: None,
                badges: crate::mods_janela::mod_badges(i, m),
                ..Default::default()
            }),
        })
        .collect();
    (lines, crate::mods::row_at(&list, s.menu.cursor[s.menu.tab]))
}

/// Ends the process so that it is started again, the safe way
/// ([`super::restart_now`]: the title is suspended and a save being written
/// is waited for, then the process ends with [`RESTART_CODE`]). Every change
/// is in the file already ([`change`]). Returns at once; the end follows
/// within seconds. Called with the state's lock let go.
fn restart() {
    println!("settings       menu: the game is started again (exit code {RESTART_CODE}), after the title's saves");
    super::restart_now();
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start. Another
/// console takes the graphics preset along (`api::follow_console_in`), in
/// the same writing.
fn change(s: &mut State, o: usize, to: Pick) {
    if s.opts[o].wanted == to {
        // FAVELA: the file's display mode is not always the window's (the launcher's wins at the
        // start): picked again, it is applied.
        let opt = &s.opts[o];
        if opt.def.target == Target::DisplayMode && opt.env.is_none() {
            super::ours(opt.def.target, to.map(|i| opt.def.choices[i].value));
        }
        return;
    }
    let was_series_s = super::api::series_s(s);
    let opt = &mut s.opts[o];
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let followed = if def.target == Target::Console { super::api::follow_console_in(s, was_series_s).0 } else { larp_game::profiles::Follow::Same };
    // FAVELA (14/12): XeSS Frame Generation's other line (generator or backend), in the same writing.
    let xess = super::api::follow_xess_in(s, o);
    let saved = match super::write_file(s) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    // Another console, or the host's rays, are nothing until the restart: it is asked for at once.
    let value = |pick: Pick| pick.map_or(0.0, |i| def.choices[i].value);
    let note = match def.target {
        Target::Console => Some("menu.note.restart_console"),
        Target::HostRt => Some("menu.note.restart_host_rt"),
        _ => None,
    };
    // (What the preset did, first: the restart's question ends the note.)
    let said = super::api::follow_note(followed);
    if let Some(note) = note.filter(|_| value(to) != value(opt.running)) {
        s.menu.restart = true;
        let ask = larp_core::i18n::format(note, &[&opt.display_text(to)]);
        s.menu.note = Some(if said.is_empty() { ask } else { format!("{said} {ask}") });
    } else if !said.is_empty() {
        s.menu.note = Some(said);
    } else if let Some((key, _, _)) = xess {
        // (The generator XeSS, or back from it: Intel's swap chain is made once, at the start.)
        s.menu.note = Some(larp_core::i18n::text(if key == larp_game::settings::FRAME_GENERATION_BACKEND_KEY {
            "menu.note.xess_fg_backend"
        } else {
            "menu.note.xess_fg_generator"
        })
        .to_owned());
    }
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}{}{}",
        def.key,
        was,
        opt.text(to),
        super::api::follow_said(followed),
        super::api::xess_said(xess)
    );
    if def.target == Target::Upscaler
        && s.live
        && let Some(taa) = s.opts.iter_mut().find(|opt| opt.def.key == "taa")
        && taa.wanted.is_none()
        && taa.running.is_none()
        && taa.env.is_none()
    {
        taa.queued = Some(None);
        QUEUED.store(true, std::sync::atomic::Ordering::Release);
    }
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => (larp_core::i18n::text("menu.when.now"), Tone::Now),
        When::Reset => (larp_core::i18n::text("menu.when.reset"), Tone::Later),
        When::Start(_) => (larp_core::i18n::text("menu.when.start"), Tone::Later),
    }
}

fn setting_label(def: &Setting) -> &str {
    let key = format!("setting.{}.label", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.label)
}

fn setting_about(def: &Setting) -> &str {
    let key = format!("setting.{}.about", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.about)
}

/// The options whose value in the file waits for a restart.
fn waiting(s: &State) -> usize {
    s.opts
        .iter()
        .filter(|o| o.env.is_none() && o.wanted != o.running && matches!(o.when(s.live), When::Start(_)))
        .count()
}

/// FAVELA (13/12): the file's word an option of the state has (`None`: its default).
fn word_of(s: &State, key: &str) -> Option<&'static str> {
    let opt = s.opts.iter().find(|o| o.def.key == key)?;
    opt.wanted.map(|i| opt.def.choices[i].text)
}

/// FAVELA (13/12): whose option `key` is, with the file's word `word` it
/// shows (`None`: its default) and `word_of` the word of another (the
/// upscaler's mode and sharpening are the upscaler's, frame generation the
/// frame generator's): NVIDIA's (DLSS, DLSS 5, Reflex, Reflex 2, NVIDIA's
/// frame generation and its backends), AMD's (FSR, Anti-Lag 2), the Xbox's
/// (the console the title runs as), the PC's (the window, the output's size,
/// the sync). An option of the title's own has none.
fn mark_of(key: &str, word: Option<&str>, word_of: &dyn Fn(&str) -> Option<&'static str>) -> Option<Mark> {
    let by_upscaler = |w: Option<&str>| match w {
        Some("dlss") => Some(Mark::Nvidia),
        Some("fsr") => Some(Mark::Amd),
        // FAVELA (14/12): Intel XeSS.
        Some("xess") => Some(Mark::Intel),
        _ => None,
    };
    let xefg = word_of("frame_generation_backend") == Some("xess");
    match key {
        "upscaler" => by_upscaler(word),
        "upscaler_mode" | "upscaler_sharpening" => by_upscaler(word_of("upscaler")),
        "frame_generator" => by_upscaler(word.or_else(|| word_of("upscaler"))),
        "frame_generation" | "frame_generation_target" => {
            let fg = if key == "frame_generation" { word } else { word_of("frame_generation") };
            match fg {
                Some("off") => None,
                // FAVELA (14/12): XeSS-FG generates whatever the generator is.
                _ if xefg => Some(Mark::Intel),
                Some(w) if w.contains("nvidia") => Some(Mark::Nvidia),
                _ => by_upscaler(word_of("frame_generator").or_else(|| word_of("upscaler"))),
            }
        }
        "frame_generation_backend" if word == Some("xess") => Some(Mark::Intel),
        // FAVELA (14/12): Intel's Xe Low Latency.
        "xell" => Some(Mark::Intel),
        "frame_generation_backend" | "dlss5" | "reflex" | "frame_warp" | "ray_reconstruction" => Some(Mark::Nvidia),
        "anti_lag" | "anti_lag_max_fps" => Some(Mark::Amd),
        "console" => Some(Mark::Xbox),
        "display_mode" | "resolution" | "sync_interval" => Some(Mark::Pc),
        _ => None,
    }
}

/// FAVELA (13/12): the marks of whose the options of tab `at` are: NVIDIA,
/// AMD and (14/12) Intel on NVIDIA e DLSS; the DualSense and the Xbox pad on Controle; the
/// Xbox on Desempenho (the console); the PC on Tela e FPS.
fn tab_marks(at: usize) -> &'static [Mark] {
    match TABS.get(at).map(|t| t.0) {
        Some("menu.tab.nvidia") => &[Mark::Nvidia, Mark::Amd, Mark::Intel],
        Some("menu.tab.controle") => &[Mark::PlayStation, Mark::Xbox],
        Some("menu.tab.speed") => &[Mark::Xbox],
        Some("menu.tab.screen") => &[Mark::Pc],
        _ => &[],
    }
}

/// Option `o` as a line of the screen; `edit`, the value being chosen.
fn line(s: &State, o: usize, edit: Option<usize>) -> Line {
    let opt = &s.opts[o];
    let shown = edit.map_or(opt.wanted, pick);
    let mut line = Line {
        label: setting_label(opt.def).to_owned(),
        value: opt.display_text(shown),
        choosing: edit.is_some(),
        steps: true,
        about: setting_about(opt.def).to_owned(),
        status: String::new(),
        seal: String::new(),
        tone: Tone::Now,
        header: false,
        mark: mark_of(opt.def.key, shown.map(|i| opt.def.choices[i].text), &|key| word_of(s, key)),
        ..Default::default()
    };
    if let (Some((text, _)), Some(var)) = (&opt.env, opt.def.env) {
        line.value = text.clone();
        line.seal = larp_core::i18n::format("menu.effect.env", &[&var, text]);
        line.tone = Tone::Fixed;
        return line;
    }
    let when = opt.when(s.live);
    line.status = if s.manager.is_none() && opt.def.target.in_block() {
        larp_core::i18n::text("menu.status.no_hooks").to_owned()
    } else if opt.wanted != opt.running && matches!(when, When::Start(_)) {
        larp_core::i18n::format("menu.status.this_run", &[&opt.display_text(opt.running)])
    } else {
        super::status(opt.def)
    };
    line.tone = when_text(when).1;
    line.seal = file::when_localized(when);
    if opt.def.page == Page::Untested {
        line.seal = format!("{}  ({})", line.seal, larp_core::i18n::text("menu.seal.untested"));
    }
    line
}

/// The lines of the tab shown, and the chosen one.
fn lines_of(s: &State) -> (Vec<Line>, usize) {
    let tab = s.menu.tab;
    let mods = is_mods_tab(tab);
    let control = tab == CONTROL_TAB;
    let online = tab == ONLINE_TAB || tab == REDE_TAB;
    let list = if mods || control || online { Vec::new() } else { on_tab(s, tab) };
    if mods {
        mod_lines(s)
    } else if online {
        online_lines(s)
    } else {
        let lines: Vec<Line> = if control {
            control_lines(s)
        } else {
            let top = preset_rows(tab);
            let at = s.menu.cursor[tab].min((list.len() + top).saturating_sub(1));
            let mut lines: Vec<Line> = Vec::with_capacity(list.len() + top);
            if top == 1 {
                lines.push(preset_line(s, s.menu.edit.filter(|_| at == 0)));
            }
            lines.extend(list.iter().enumerate().map(|(i, &o)| line(s, o, s.menu.edit.filter(|_| i + top == at))));
            lines
        };
        let at = s.menu.cursor[tab].min(lines.len().saturating_sub(1));
        (lines, at)
    }
}

/// The screen for the menu as it stands, shown from the next present.
fn show(s: &State) {
    use larp_core::i18n::{format, text};
    let tab = s.menu.tab;
    let mods = is_mods_tab(tab);
    let control = tab == CONTROL_TAB;
    let online = tab == ONLINE_TAB || tab == REDE_TAB;
    let (lines, at) = lines_of(s);
    // C13 (F10 art, B4): the hints in pieces, with the buttons of the device used last.
    let hints: &[(Press, &str)] = if mods {
        &HINTS_MODS
    } else if online {
        &HINTS_ONLINE
    } else if control {
        &HINTS_CONTROLE
    } else if s.menu.edit.is_some() {
        &HINTS_EDIT
    } else {
        &HINTS_BROWSE
    };
    // FAVELA: in an online session the footer says the ping to the server (coloured) and where it is, when nothing else is to be said.
    let note = if s.menu.note.is_none() && !s.menu.restart && s.menu.capture.is_none() && s.menu.edit.is_none() && waiting(s) == 0 && crate::online::ativo() {
        Some(crate::online::rodape(&crate::online::estado(), &t_owned, &f_owned))
    } else if let Some(note) = &s.menu.note {
        Some((note.clone(), if s.menu.restart { Tone::Later } else { Tone::Fixed }))
    } else if s.menu.restart {
        Some((text("menu.note.restart_ask").to_owned(), Tone::Later))
    } else if s.menu.capture.is_some() {
        Some((text("controle.note.listening").to_owned(), Tone::Value))
    } else if s.menu.edit.is_some() {
        Some((text("menu.note.unchosen").to_owned(), Tone::Value))
    } else {
        match waiting(s) {
            0 => None,
            n => Some((format("menu.note.restart_pending", &[&n]), Tone::Later)),
        }
    };
    menu::show(Screen {
        title: text("menu.title").to_owned(),
        tabs: TABS.iter().enumerate().map(|(at, &(name, icon))| Tab { name: text(name).to_owned(), icon, marks: tab_marks(at).to_vec() })
            .chain(ONLINE_TABS.iter().filter(|_| crate::online::ativo()).map(|&(name, icon)| Tab { name: text(name).to_owned(), icon, marks: Vec::new() }))
            .collect(),
        tab,
        lines,
        at,
        note,
        hints: format!(
            "{}    {}",
            text(if mods {
                "menu.hints.mods"
            } else if online {
                "menu.hints.online"
            } else if control {
                "menu.hints.controle"
            } else if s.menu.edit.is_some() {
                "menu.hints.edit"
            } else {
                "menu.hints.browse"
            }),
            open_hint()
        ),
        dropdown: None,
        ui_scale: 1.0,
        ui_opacity: 1.0,
        hover: s.menu.pointer.hover,
        pressed: s.menu.pointer.shown_pressed(),
        hint_parts: hint_parts(hints, hint_device(), chord::chord()),
        calm: s.menu.calm,
        ..Default::default()
    });
}

/// C13 (F10 art, B3): the pointer over one of our menus: what it is over
/// (`hover`, which never moves the cursor) and what the left button holds
/// pressed. An action is taken only when the button is let go over the
/// same thing it went down on ([`PointerHold::step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PointerHold<T> {
    pub hover: Option<T>,
    pressed: Option<T>,
    down: bool,
    /// The press under way acts on nothing when let go (it closed a list).
    swallow: bool,
}

impl<T> Default for PointerHold<T> {
    fn default() -> Self {
        PointerHold { hover: None, pressed: None, down: false, swallow: false }
    }
}

impl<T: Copy + PartialEq> PointerHold<T> {
    /// One poll: `under`, what the pointer is over now, and `down`, whether
    /// the left button is held. What to act on: the thing the press began
    /// on, when it is let go over it.
    pub fn step(&mut self, under: Option<T>, down: bool) -> Option<T> {
        self.hover = under;
        let acted = match (self.down, down) {
            (false, true) => {
                self.pressed = if self.swallow { None } else { under };
                None
            }
            (true, false) => {
                let at = self.pressed.take().filter(|p| under == Some(*p));
                self.swallow = false;
                at
            }
            _ => None,
        };
        self.down = down;
        acted
    }

    /// What to draw pressed: the thing pressed, while the pointer is on it.
    pub fn shown_pressed(&self) -> Option<T> {
        self.pressed.filter(|p| self.hover == Some(*p))
    }

    /// The pointer gone (none, the game without the focus, the window
    /// closed or left): nothing is under it, pressed or held, so a press
    /// begun before acts on nothing once it is back (final review, 17/12).
    /// True if what is drawn changes.
    pub fn clear(&mut self) -> bool {
        let drawn = self.hover.is_some() || self.shown_pressed().is_some();
        *self = PointerHold { hover: None, pressed: None, down: false, swallow: false };
        drawn
    }

    /// The press under way (or the next one, if the button is up) acts on
    /// nothing: a click outside a list closes the list and does not reach
    /// the line under it. (For the list of every value, C8, once it opens.)
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn swallow(&mut self) {
        self.pressed = None;
        self.swallow = true;
    }
}

/// C13 (F10 art, B6): how long the letters typed to jump in a list are kept
/// after the last one.
const PREFIX_KEPT: Duration = Duration::from_millis(900);

/// C13 (B6): the letters typed over an open list to jump to the first item
/// they begin (without case or accents), cleared [`PREFIX_KEPT`] after the
/// last one. For the list of every value (`Dropdown`, C8) once it opens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct TypedPrefix {
    text: String,
    last: Option<Instant>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl TypedPrefix {
    /// What is typed, as `Dropdown::prefix` shows it at `now`.
    pub fn text(&mut self, now: Instant) -> &str {
        if self.last.is_some_and(|at| now.duration_since(at) >= PREFIX_KEPT) {
            self.text.clear();
            self.last = None;
        }
        &self.text
    }

    /// `c` typed at `now`; the item of `items` the letters typed so far
    /// begin, if any.
    pub fn push(&mut self, c: char, now: Instant, items: &[String]) -> Option<usize> {
        let _ = self.text(now);
        self.text.push(c);
        self.last = Some(now);
        let want = crate::mods_janela::fold(&self.text);
        items.iter().position(|item| crate::mods_janela::fold(item).starts_with(&want))
    }

    /// The list closed: nothing typed.
    pub fn clear(&mut self) {
        *self = TypedPrefix::default();
    }
}

/// C13 (F10 art, B3): whether a line's value stands at its first or its
/// last (`at` of `n`) where its list does not go round (`wraps` false):
/// its ‹ or › is drawn inactive. Every list of the menu goes round today
/// (13/12: left past the first is the last), so no line sets them yet.
#[allow(dead_code)]
fn ends(at: usize, n: usize, wraps: bool) -> (bool, bool) {
    if wraps || n == 0 {
        return (false, false);
    }
    (at == 0, at + 1 >= n)
}

/// C13 (F10 art, B4): whose buttons the hints show: the last device used
/// (a Switch Pro or another pad has the Xbox's names, as the title's own
/// prompts do).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HintDevice {
    Xbox,
    PlayStation,
    Keyboard,
}

/// The device the player used last ([`crate::modules::gameinput::last_used`]);
/// before any, the keyboard (F10 opened the menu).
pub(crate) fn hint_device() -> HintDevice {
    use crate::modules::gameinput::{Used, last_used};
    match last_used() {
        Used::PlayStation => HintDevice::PlayStation,
        Used::Pad => HintDevice::Xbox,
        Used::Keys | Used::Nothing => HintDevice::Keyboard,
    }
}

/// C13 (B4): what a hint asks to press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Press {
    /// Up and down.
    Move,
    /// Left and right.
    Change,
    Confirm,
    Back,
    /// The tab before and after.
    Tabs,
    /// The line back to its default (X, Delete).
    Default,
    /// F12, Y.
    Restart,
    /// R3, Insert.
    Pin,
}

/// C13 (B4): the buttons or keys of `press` on `device`, as the kit draws
/// them (the keyboard's by their words: the kit has Del, PgUp, PgDn and Esc
/// of its own).
pub(crate) fn press_parts(press: Press, device: HintDevice) -> Vec<HintPart> {
    use HintDevice::{Keyboard, PlayStation, Xbox};
    fn key(k: &str) -> HintPart {
        HintPart::Key(k.to_owned())
    }
    fn pics(p: &[Pic]) -> Vec<HintPart> {
        p.iter().map(|&p| HintPart::Button(p)).collect()
    }
    match (press, device) {
        (Press::Move, Keyboard) => vec![key("↑"), key("↓")],
        (Press::Move, _) => pics(&[Pic::PadDpadCima, Pic::PadDpadBaixo]),
        (Press::Change, Keyboard) => vec![key("←"), key("→")],
        (Press::Change, _) => pics(&[Pic::PadDpadEsq, Pic::PadDpadDir]),
        (Press::Confirm, Keyboard) => vec![key("Enter")],
        (Press::Confirm, Xbox) => pics(&[Pic::PadA]),
        (Press::Confirm, PlayStation) => pics(&[Pic::PsCruz]),
        (Press::Back, Keyboard) => vec![key("Esc")],
        (Press::Back, Xbox) => pics(&[Pic::PadB]),
        (Press::Back, PlayStation) => pics(&[Pic::PsCirculo]),
        (Press::Tabs, Keyboard) => vec![key("PgUp"), key("PgDn")],
        (Press::Tabs, Xbox) => pics(&[Pic::PadLb, Pic::PadRb]),
        (Press::Tabs, PlayStation) => pics(&[Pic::PsL1, Pic::PsR1]),
        (Press::Default, Keyboard) => vec![key("Del")],
        (Press::Default, Xbox) => pics(&[Pic::PadX]),
        (Press::Default, PlayStation) => pics(&[Pic::PsQuadrado]),
        (Press::Restart, Keyboard) => vec![key("F12")],
        (Press::Restart, Xbox) => pics(&[Pic::PadY]),
        (Press::Restart, PlayStation) => pics(&[Pic::PsTriangulo]),
        (Press::Pin, Keyboard) => vec![key("Ins")],
        (Press::Pin, _) => pics(&[Pic::PadAnalogicoR3]),
    }
}

/// C13 (B4): a chord's buttons (`chord::text`'s names) as pictures on `device`.
fn chord_parts(chord_bits: u32, device: HintDevice) -> Vec<HintPart> {
    let ps = device == HintDevice::PlayStation;
    chord::text(chord_bits)
        .split('+')
        .filter_map(|name| {
            Some(HintPart::Button(match name {
                "menu" if ps => Pic::PsOptions,
                "menu" => Pic::PadMenu,
                "view" if ps => Pic::PsCreate,
                "view" => Pic::PadView,
                "a" if ps => Pic::PsCruz,
                "a" => Pic::PadA,
                "b" if ps => Pic::PsCirculo,
                "b" => Pic::PadB,
                "x" if ps => Pic::PsQuadrado,
                "x" => Pic::PadX,
                "y" if ps => Pic::PsTriangulo,
                "y" => Pic::PadY,
                "up" => Pic::PadDpadCima,
                "down" => Pic::PadDpadBaixo,
                "left" => Pic::PadDpadEsq,
                "right" => Pic::PadDpadDir,
                "lb" if ps => Pic::PsL1,
                "lb" => Pic::PadLb,
                "rb" if ps => Pic::PsR1,
                "rb" => Pic::PadRb,
                "ls" => Pic::PadAnalogicoL3,
                "rs" => Pic::PadAnalogicoR3,
                "lt" if ps => Pic::PsL2,
                "lt" => Pic::PadLt,
                "rt" if ps => Pic::PsR2,
                "rt" => Pic::PadRt,
                _ => return None,
            }))
        })
        .collect()
}

/// C13 (B4): the hints of a screen (each what to press and its words, a
/// key of the locales) in pieces for `device`, then what opens the menu
/// (F10, and the chord on a pad): groups apart by a space.
fn hint_parts(hints: &[(Press, &str)], device: HintDevice, chord_bits: u32) -> Vec<HintPart> {
    use larp_core::i18n::text;
    let gap = || HintPart::Text("   ".to_owned());
    let mut parts = Vec::new();
    for &(press, words) in hints {
        if !parts.is_empty() {
            parts.push(gap());
        }
        parts.extend(press_parts(press, device));
        parts.push(HintPart::Text(text(words).to_owned()));
    }
    parts.push(gap());
    parts.push(HintPart::Key("F10".to_owned()));
    if chord_bits != 0 && device != HintDevice::Keyboard {
        parts.push(HintPart::Text(text("menu.hint.or").to_owned()));
        parts.extend(chord_parts(chord_bits, device));
    }
    parts.push(HintPart::Text(text("menu.hint.open").to_owned()));
    parts
}

/// C13 (B4): the hints of each screen of the menu, as `menu.hints.*` says them.
const HINTS_BROWSE: [(Press, &str); 6] = [
    (Press::Move, "menu.hint.move"),
    (Press::Change, "menu.hint.change"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Default, "menu.hint.default"),
    (Press::Restart, "menu.hint.restart"),
    (Press::Back, "menu.hint.close"),
];
const HINTS_EDIT: [(Press, &str); 3] = [(Press::Change, "menu.hint.choose"), (Press::Confirm, "menu.hint.apply"), (Press::Back, "menu.hint.undo")];
const HINTS_MODS: [(Press, &str); 6] = [
    (Press::Move, "menu.hint.move"),
    (Press::Confirm, "menu.hint.switch"),
    (Press::Pin, "menu.hint.pin"),
    (Press::Default, "menu.hint.all_off"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Back, "menu.hint.close"),
];
const HINTS_CONTROLE: [(Press, &str); 6] = [
    (Press::Move, "menu.hint.move"),
    (Press::Change, "menu.hint.change_now"),
    (Press::Confirm, "menu.hint.record"),
    (Press::Default, "menu.hint.reset"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Back, "menu.hint.close"),
];
const HINTS_ONLINE: [(Press, &str); 4] =
    [(Press::Move, "menu.hint.move"), (Press::Confirm, "menu.hint.do"), (Press::Tabs, "menu.hint.tab"), (Press::Back, "menu.hint.close")];

/// C13 (F10 art, B5, B7): the Controle tab's rows after its fixed ones
/// ([`CONTROL_ROWS`]): "Interface" (reduced motion), then the pads SDL has
/// open, each with its kind, how it is joined and its battery, and the
/// DualSense's speaker.
#[derive(Debug, Clone, PartialEq)]
enum ControlExtra {
    Heading(&'static str),
    ReduceMotion,
    Pad(crate::modules::gameinput::sdl::PadInfo),
    Speaker,
}

fn control_extra() -> Vec<ControlExtra> {
    use crate::modules::gameinput::sdl::{PadFamily, pads_info};
    let mut rows = vec![ControlExtra::Heading("controle.interface"), ControlExtra::ReduceMotion];
    let pads = pads_info();
    if !pads.is_empty() {
        rows.push(ControlExtra::Heading("controle.pads"));
        let speaker = pads.iter().any(|p| matches!(p.family, PadFamily::DualSense | PadFamily::DualSenseEdge));
        rows.extend(pads.into_iter().map(ControlExtra::Pad));
        if speaker {
            rows.push(ControlExtra::Speaker);
        }
    }
    rows
}

/// C13 (B5): a pad's kind as the kit draws it.
fn pad_pic(family: crate::modules::gameinput::sdl::PadFamily) -> Pic {
    use crate::modules::gameinput::sdl::PadFamily;
    match family {
        PadFamily::Xbox => Pic::CtlXbox,
        PadFamily::DualSense => Pic::CtlDualsense,
        PadFamily::DualSenseEdge => Pic::CtlDualsenseEdge,
        PadFamily::DualShock4 => Pic::CtlDualshock4,
        PadFamily::SwitchPro => Pic::CtlSwitchPro,
        PadFamily::Generic => Pic::CtlGenerico,
    }
}

/// C13 (B5): a pad's battery as the kit draws it, and as its words say it.
fn power_parts(power: crate::modules::gameinput::sdl::Power) -> (Pic, String) {
    use crate::modules::gameinput::sdl::Power;
    use larp_core::i18n::text;
    match power {
        Power::Battery(p) => (
            match p {
                0..=10 => Pic::Bat0,
                11..=37 => Pic::Bat25,
                38..=62 => Pic::Bat50,
                63..=87 => Pic::Bat75,
                _ => Pic::Bat100,
            },
            format!("{p} %"),
        ),
        Power::Charging(_) => (Pic::BatCarregando, text("controller.power.charging").to_owned()),
        Power::Wired => (Pic::BatComFio, text("controller.power.wired").to_owned()),
        Power::Unknown => (Pic::BatDesconhecida, text("controller.power.unknown").to_owned()),
    }
}

/// C13 (B5): a pad SDL has open as a line of the Controle tab.
fn pad_line(pad: &crate::modules::gameinput::sdl::PadInfo) -> Line {
    use larp_core::i18n::{format, text};
    let (battery, power) = power_parts(pad.power);
    let link = if pad.wireless { "controller.link.bluetooth" } else { "controller.link.usb" };
    Line {
        label: if pad.name.is_empty() { pad.family.kind().to_owned() } else { pad.name.clone() },
        value: power,
        about: format("controle.pad.about", &[&(pad.slot + 1), &text(link)]),
        tone: Tone::Value,
        lead: Some(pad_pic(pad.family)),
        badges: vec![if pad.wireless { Pic::CtlBluetooth } else { Pic::CtlUsb }, battery],
        ..Default::default()
    }
}

/// C13 (B5): the DualSense's speaker as a line of the Controle tab.
fn speaker_line() -> Line {
    use crate::modules::gameinput::haptics::{SpeakerNow, speaker_now};
    use larp_core::i18n::text;
    let (value, badge) = match speaker_now() {
        SpeakerNow::Playing => ("controller.speaker.playing", Some(Pic::SomTocando)),
        SpeakerNow::Muted => ("controller.speaker.muted", Some(Pic::SomMudo)),
        SpeakerNow::Headset => ("controller.speaker.headset", Some(Pic::SomFone)),
        SpeakerNow::Off => ("controller.speaker.idle", None),
    };
    Line {
        label: text("controle.speaker.label").to_owned(),
        value: text(value).to_owned(),
        about: text("controle.speaker.about").to_owned(),
        tone: Tone::Value,
        badges: badge.into_iter().collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONTROL_ROWS, CONTROL_TAB, DOWN, EXTREME_TAB, LEFT, MECHANICS_TAB, MODS_TAB, RIGHT, TABS, UP, chord, chord_choices, chord_value, hold_choices,
        mod_state_text, next_in, parse_hold, repeats, tab_of,
    };
    use larp_game::settings::SETTINGS;

    #[test]
    fn the_small_window_s_settings_are_written_by_name_and_read_back() {
        use super::{CONTROL_WINDOW, ROW_SHORTCUTS, ROW_WINDOW, WINDOW_SETTINGS, window_setting};
        for key in WINDOW_SETTINGS {
            let (file_key, texts) = window_setting(key).expect(key);
            assert!(file_key.starts_with("mods_window_"), "{key}");
            let i = crate::mods::index_of(key).expect(key);
            assert_eq!(texts.len(), crate::mods::choice_count(i, &[0; 64]), "{key}: one text per choice");
            // What is written reads back as the same choice (case aside).
            for (at, t) in texts.iter().enumerate() {
                assert_eq!(texts.iter().position(|u| u.eq_ignore_ascii_case(&t.to_lowercase())), Some(at), "{key} {t}");
            }
        }
        assert_eq!(ROW_WINDOW + CONTROL_WINDOW.len(), super::CONTROL_ROWS);
        assert!(ROW_SHORTCUTS < ROW_WINDOW);
    }

    /// 0.6.12 wrote the small window's keys and read them back as unknown
    /// keys: each is the menu's own now (no warning, in any section), and
    /// its values are read however they are spelled.
    #[test]
    fn the_small_window_s_keys_are_the_menu_s_own_and_read_however_spelled() {
        use super::{PING_KEY, WINDOW_HOLD, WINDOW_KEY, WINDOW_PAD, WINDOW_SIDE, window_choice};
        for key in [WINDOW_KEY, WINDOW_SIDE, WINDOW_PAD, WINDOW_HOLD, PING_KEY] {
            assert!(crate::settings::MENU_KEYS.contains(&key), "{key}");
        }
        let keys = &crate::mods::WINDOW_KEY_FILE;
        let at = |t: &str| keys.iter().position(|k| *k == t);
        for (text, want) in [("F1", "F1"), ("f1", "F1"), (" F11 ", "F11"), ("Page Up", "PageUp"), ("PgDn", "PageDown"), ("numpad_5", "Num5"), ("Num 0", "Num0"), ("ins", "Insert")] {
            assert_eq!(window_choice(keys, text), at(want), "{text}");
        }
        assert_eq!(window_choice(keys, "F10"), None, "F10 is the menu's");
        let pads = &crate::mods::WINDOW_PAD_FILE;
        for (text, want) in [("rb+down", 1), ("RB + Down", 1), ("lb_down", 2), ("hold-view", 3), ("hold_menu", 4), ("Hold Menu", 4), ("off", 0)] {
            assert_eq!(window_choice(pads, text), Some(want), "{text}");
        }
    }

    #[test]
    fn every_line_of_the_f10_menu_is_in_the_inventory_as_it_takes_hold() {
        use larp_game::settings::SETTINGS;
        // The tabs' names as the Portuguese locale has them.
        const TAB_NAMES: [&str; 13] = ["Mods", "Mods extremos", "Controle", "Mecânicas", "NVIDIA e DLSS", "Imagem", "Luz e sombras", "Geometria", "Texturas", "Água e efeitos", "Ray tracing", "Desempenho", "Tela e FPS"];
        assert_eq!(TAB_NAMES.len(), TABS.len());
        let doc = include_str!("../../../../docs/f10-inventario.md").replace("\r\n", "\n");
        let class = |when: larp_game::settings::When| match super::applies(when) {
            crate::settings::Applies::Now => "ao vivo",
            crate::settings::Applies::Reset => "recarrega (refaz a imagem)",
            crate::settings::Applies::Start => "reinício",
        };
        let mut expected = String::new();
        let mut missing = Vec::new();
        for def in SETTINGS {
            let tab = tab_of(def.key);
            let row = format!("| `{}` | {} | {} | {} |", def.key, TAB_NAMES[tab], def.label, class(def.when));
            if !doc.lines().any(|l| l.trim() == row) {
                missing.push(def.key);
            }
            expected.push_str(&row);
            expected.push('\n');
        }
        assert!(missing.is_empty(), "docs/f10-inventario.md is not the menu as it is: {missing:?}; the rows (in SETTINGS' order):\n{expected}");
        // Each option once, and no row of an option there is not.
        let rows = doc.lines().filter(|l| l.starts_with("| `")).count();
        assert_eq!(rows, SETTINGS.len(), "one row for each option, no more");
        // FAVELA (13/12): each switch that makes an option take hold while the
        // game runs is in the paragraph of them, with its option, whose row
        // stays as the option takes hold with the switch off ("reinício").
        let switches = doc.lines().find(|l| l.starts_with("**Chaves de ao vivo**")).expect("the paragraph of the live switches");
        for &(key, switch) in crate::settings::LIVE_SWITCHES {
            assert!(switches.contains(&format!("`{switch}=1`")) && switches.contains(&format!("`{key}`")), "{key} and {switch} in the paragraph");
            let def = SETTINGS.iter().find(|d| d.key == key).expect("the option is there");
            assert_eq!(class(def.when), "reinício", "{key}: its row is as with {switch} off");
        }
    }

    #[test]
    fn left_and_right_set_every_line_without_enter() {
        use larp_game::settings::SETTINGS;
        let queued = super::super::QUEUED.load(std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("larp-f10-test-{}.ini", std::process::id()));
        let opts: Vec<super::super::Opt> =
            SETTINGS.iter().map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None }).collect();
        let mut s = super::super::State {
            path: path.clone(),
            file: super::file::File::parse(""),
            opts,
            menu: Default::default(),
            manager: None,
            live: true,
            applied: true,
            unread: false,
        };
        let find = |s: &super::super::State, want: crate::settings::Applies| {
            s.opts
                .iter()
                .position(|o| o.def.target.in_block() && o.env.is_none() && super::applies(o.when(true)) == want && tab_of(o.def.key) >= super::FIRST_SETTINGS_TAB)
                .expect("an option of that kind in the title's block")
        };
        let aim = |s: &mut super::super::State, o: usize| {
            let tab = tab_of(s.opts[o].def.key);
            s.menu.tab = tab;
            s.menu.open = true;
            s.menu.cursor[tab] = super::on_tab(s, tab).iter().position(|&i| i == o).expect("on its tab") + super::preset_rows(tab);
        };
        // At once.
        let now = find(&s, crate::settings::Applies::Now);
        aim(&mut s, now);
        super::act_on_rest(&mut s, RIGHT, false);
        assert_eq!(s.opts[now].wanted, Some(0), "set by the press");
        assert!(s.menu.edit.is_none());
        // Remakes the picture: chosen, then set by itself (here: as the settle does).
        let reset = find(&s, crate::settings::Applies::Reset);
        aim(&mut s, reset);
        super::act_on_rest(&mut s, RIGHT, false);
        super::act_on_rest(&mut s, RIGHT, false);
        assert_eq!(s.opts[reset].wanted, None, "not yet: one reset for the two presses");
        assert_eq!(s.menu.edit, Some(2));
        assert!(s.menu.settle.is_some());
        super::settle_now(&mut s);
        assert_eq!(s.opts[reset].wanted, Some(1), "set without Enter");
        assert!(s.menu.edit.is_none() && s.menu.settle.is_none());
        // Moving away sets it too; Escape on a value being chosen takes it back.
        let n = s.opts[reset].def.choices.len() + 1;
        let next = super::pick((super::index(Some(1)) + 1) % n);
        super::act_on_rest(&mut s, RIGHT, false);
        super::act_on_rest(&mut s, DOWN, false);
        assert_eq!(s.opts[reset].wanted, next, "set before the cursor moves");
        aim(&mut s, reset);
        super::act_on_rest(&mut s, RIGHT, false);
        super::act_on_rest(&mut s, super::BACK, false);
        assert_eq!(s.opts[reset].wanted, next, "Escape took the choice back");
        assert!(s.menu.open, "and left the menu open");
        // At the next start: written at once, this run keeps its own, and the note counts it.
        let start = s
            .opts
            .iter()
            .position(|o| o.env.is_none() && super::applies(o.when(true)) == crate::settings::Applies::Start && tab_of(o.def.key) >= super::FIRST_SETTINGS_TAB && o.def.target != larp_game::settings::Target::Console)
            .expect("an option that waits for a restart");
        aim(&mut s, start);
        let waiting_before = super::waiting(&s);
        super::act_on_rest(&mut s, RIGHT, false);
        assert_eq!(s.opts[start].wanted, Some(0));
        assert_eq!(s.opts[start].running, None);
        assert_eq!(super::waiting(&s), waiting_before + 1);
        let _ = std::fs::remove_file(&path);
        super::super::QUEUED.store(queued, std::sync::atomic::Ordering::Relaxed);
    }

    #[test]
    #[ignore = "prints the launcher's catalog of the F10 options (opcoes-f10.tsv): run with --ignored --nocapture"]
    fn print_the_launchers_catalog() {
        let clean = |t: &str| t.replace(['\t', '\n', '\r'], " ");
        for def in larp_game::settings::SETTINGS {
            let page = match def.page {
                larp_game::settings::Page::Picture => "Picture",
                larp_game::settings::Page::Untested => "Untested",
                larp_game::settings::Page::Experiments => "Experiments",
            };
            let choices: Vec<String> = def.choices.iter().map(|c| format!("{}:{}", c.text, c.value)).collect();
            println!("CAT\t{}\t{page}\t{}\t{}\t{:?}\t{}", def.key, clean(def.label), clean(def.about), def.when, choices.join("|"));
        }
    }

    fn dlss_only() -> impl Fn(&str) -> Option<&'static str> {
        |key: &str| if key == "upscaler" { Some("dlss") } else { None }
    }

    #[test]
    fn each_line_has_the_mark_of_whose_it_is() {
        use larp_gpu::menu::Mark;
        let words = |up: Option<&'static str>, maker: Option<&'static str>, fg: Option<&'static str>| {
            move |key: &str| match key {
                "upscaler" => up,
                "frame_generator" => maker,
                "frame_generation" => fg,
                _ => None,
            }
        };
        // FAVELA (14/12): Intel XeSS and XeSS-FG.
        assert_eq!(super::mark_of("upscaler", Some("xess"), &words(None, None, None)), Some(Mark::Intel));
        assert_eq!(super::mark_of("upscaler_mode", Some("quality"), &words(Some("xess"), None, None)), Some(Mark::Intel));
        assert_eq!(super::mark_of("frame_generation_backend", Some("xess"), &words(None, None, None)), Some(Mark::Intel));
        assert_eq!(super::mark_of("frame_generation_backend", Some("streamline"), &words(None, None, None)), Some(Mark::Nvidia));
        let xefg = |key: &str| match key {
            "upscaler" => Some("dlss"),
            "frame_generation_backend" => Some("xess"),
            _ => None,
        };
        assert_eq!(super::mark_of("frame_generation", Some("2x"), &xefg), Some(Mark::Intel), "XeSS-FG generates");
        assert_eq!(super::mark_of("frame_generation", Some("off"), &xefg), None);
        // FAVELA (14/12): the generator XeSS, its frames, and XeLL: Intel's.
        let xess = words(Some("dlss"), Some("xess"), Some("2x"));
        assert_eq!(super::mark_of("frame_generator", Some("xess"), &xess), Some(Mark::Intel));
        assert_eq!(super::mark_of("frame_generation", Some("2x"), &xess), Some(Mark::Intel), "XeSS generates");
        assert_eq!(super::mark_of("frame_generation_target", None, &xess), Some(Mark::Intel));
        assert_eq!(super::mark_of("xell", Some("off"), &dlss_only()), Some(Mark::Intel));
        assert_eq!(super::mark_of("xell", None, &xess), Some(Mark::Intel));
        let dlss = words(Some("dlss"), None, Some("2x"));
        assert_eq!(super::mark_of("upscaler", Some("dlss"), &dlss), Some(Mark::Nvidia));
        assert_eq!(super::mark_of("upscaler", Some("fsr"), &dlss), Some(Mark::Amd));
        assert_eq!(super::mark_of("upscaler", Some("off"), &dlss), None, "native: none");
        assert_eq!(super::mark_of("upscaler", None, &dlss), None, "the default, the title's: none");
        // The mode and the sharpening are the upscaler's (DLAA: DLSS's mode native).
        assert_eq!(super::mark_of("upscaler_mode", Some("native"), &dlss), Some(Mark::Nvidia));
        assert_eq!(super::mark_of("upscaler_mode", Some("quality"), &words(Some("fsr"), None, None)), Some(Mark::Amd));
        assert_eq!(super::mark_of("upscaler_sharpening", None, &words(None, None, None)), None);
        // Frame generation: the generator's; off none; dynamic NVIDIA always NVIDIA.
        assert_eq!(super::mark_of("frame_generation", Some("2x"), &words(Some("dlss"), Some("fsr"), None)), Some(Mark::Amd));
        assert_eq!(super::mark_of("frame_generation", Some("2x"), &dlss), Some(Mark::Nvidia), "the generator follows the upscaler");
        assert_eq!(super::mark_of("frame_generation", Some("off"), &dlss), None);
        assert_eq!(super::mark_of("frame_generation", Some("dynamic_nvidia"), &words(Some("fsr"), Some("fsr"), None)), Some(Mark::Nvidia));
        assert_eq!(super::mark_of("frame_generation_target", Some("60"), &words(Some("fsr"), None, Some("dynamic"))), Some(Mark::Amd));
        assert_eq!(super::mark_of("frame_generator", Some("dlss"), &dlss), Some(Mark::Nvidia));
        // Fixed by the option.
        for key in ["reflex", "frame_warp", "dlss5", "frame_generation_backend"] {
            assert_eq!(super::mark_of(key, None, &dlss), Some(Mark::Nvidia), "{key}");
        }
        for key in ["anti_lag", "anti_lag_max_fps"] {
            assert_eq!(super::mark_of(key, Some("on"), &dlss), Some(Mark::Amd), "{key}");
        }
        assert_eq!(super::mark_of("console", Some("series-s"), &dlss), Some(Mark::Xbox));
        assert_eq!(super::mark_of("display_mode", None, &dlss), Some(Mark::Pc));
        assert_eq!(super::mark_of("lod_scale", Some("1.0"), &dlss), None, "the title's own: none");
        // The tabs.
        let at = |name: &str| TABS.iter().position(|t| t.0 == name).expect("the tab");
        assert_eq!(super::tab_marks(at("menu.tab.nvidia")), &[Mark::Nvidia, Mark::Amd, Mark::Intel]);
        assert_eq!(super::tab_marks(at("menu.tab.screen")), &[Mark::Pc]);
        assert!(super::tab_marks(at("menu.tab.light")).is_empty());
    }

    #[test]
    fn the_preset_row_is_first_on_the_image_tab_and_sets_itself() {
        use larp_game::settings::SETTINGS;
        let path = std::env::temp_dir().join(format!("larp-f10-preset-{}.ini", std::process::id()));
        let opts: Vec<super::super::Opt> =
            SETTINGS.iter().map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None }).collect();
        let mut s = super::super::State { path: path.clone(), file: super::file::File::parse(""), opts, menu: Default::default(), manager: None, live: false, applied: false, unread: false };
        let tab = super::preset_tab();
        assert_eq!(TABS[tab].0, "menu.tab.image");
        assert_eq!(super::preset_rows(tab), 1);
        assert_eq!(super::preset_rows(tab + 1), 0);
        s.menu.tab = tab;
        s.menu.open = true;
        s.menu.cursor[tab] = 0;
        let shown = larp_game::profiles::shown();
        // Nothing set yet: custom (past the last), or whichever preset the defaults are.
        let (before, n) = super::preset_place(&s);
        assert_eq!(n, shown.len());
        // Right twice from where it stands: chosen, not set, then set by itself (here: as the settle does).
        super::act_on_rest(&mut s, RIGHT, false);
        super::act_on_rest(&mut s, RIGHT, false);
        let want = (before.min(n) + 2) % n;
        assert_eq!(s.menu.edit, Some(want));
        assert!(s.menu.settle.is_some());
        super::settle_now(&mut s);
        assert_eq!(super::preset_place(&s).0, want, "the file is that preset now: {:?}", shown.get(want));
        assert!(s.menu.edit.is_none());
        // Its row says so, with its mark; Down goes to the first option of the tab.
        let row = super::preset_line(&s, None);
        assert_eq!(row.mark, super::preset_mark(shown.get(want).copied()));
        super::act_on_rest(&mut s, DOWN, false);
        assert_eq!(s.menu.cursor[tab], 1);
        // An option changed by hand makes it custom.
        let o = super::on_tab(&s, tab)[0];
        let n_choices = s.opts[o].def.choices.len();
        let pick = (0..n_choices).map(Some).chain([None]).find(|p| *p != s.opts[o].wanted).expect("another value");
        super::change(&mut s, o, pick);
        let _ = std::fs::remove_file(&path);
        // (It may still be a preset if that option is not a quality option: the place is a preset's or custom.)
        assert!(super::preset_place(&s).0 <= n);
        use larp_game::profiles::Profile;
        assert_eq!(super::preset_mark(Some(Profile::Xbox360)), Some(larp_gpu::menu::Mark::Xbox));
        assert_eq!(super::preset_mark(Some(Profile::Ultra)), Some(larp_gpu::menu::Mark::PlayStation));
        assert_eq!(super::preset_mark(Some(Profile::Extreme)), Some(larp_gpu::menu::Mark::Pc));
        assert_eq!(super::preset_mark(None), None);
    }

    /// The user's 0.6.12 report: one press of A (X on a DualSense, Enter)
    /// is one confirm, however long it is held; left and right held go
    /// through a list's values.
    #[test]
    fn a_press_is_one_confirm_and_a_direction_held_goes_on() {
        use super::CONFIRM;
        let t0 = std::time::Instant::now();
        let ms = |n: u64| t0 + std::time::Duration::from_millis(n);
        let mut repeat = None;
        let mut was = 0;
        let mut confirms = 0;
        // A held for two seconds, polled every 10 ms.
        for n in 0..200 {
            let act = super::acts(CONFIRM, was, &mut repeat, ms(n * 10), |_| true);
            was = CONFIRM;
            confirms += usize::from(act & CONFIRM != 0);
        }
        assert_eq!(confirms, 1, "the first poll, and only it");
        assert_eq!(super::acts(0, was, &mut repeat, ms(2000), |_| true), 0);
        assert_eq!(super::acts(CONFIRM, 0, &mut repeat, ms(2010), |_| true), CONFIRM, "pressed again: again");
        // Right held on a list: once, then again after the wait, then often.
        let (mut repeat, mut was, mut rights) = (None, 0, Vec::new());
        for n in 0..100 {
            let act = super::acts(RIGHT, was, &mut repeat, ms(n * 10), |d| d == RIGHT);
            was = RIGHT;
            if act & RIGHT != 0 {
                rights.push(n * 10);
            }
        }
        assert_eq!(rights[0], 0);
        assert!(rights[1] >= 350 && rights.len() > 4, "{rights:?}");
        // A direction the tab does not repeat is once a press.
        let (mut repeat, mut was, mut n_right) = (None, 0, 0);
        for n in 0..100 {
            n_right += usize::from(super::acts(RIGHT, was, &mut repeat, ms(n * 10), |_| false) & RIGHT != 0);
            was = RIGHT;
        }
        assert_eq!(n_right, 1);
    }

    #[test]
    fn the_graphics_keys_are_the_settings_tabs_in_the_menus_order() {
        let keys = super::graphics_keys();
        assert!(keys.len() > 50, "{}", keys.len());
        assert!(keys.iter().all(|k| tab_of(k) >= super::FIRST_SETTINGS_TAB));
        assert!(!keys.contains(&"first_person") && !keys.contains(&"fov_third_on_foot"));
        assert!(keys.windows(2).all(|w| tab_of(w[0]) <= tab_of(w[1])));
        assert!(keys.contains(&"rt_local_shadows") && keys.contains(&"resolution") && keys.contains(&"upscaler_mode"));
        let mut once = keys.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), keys.len());
    }

    #[test]
    fn every_tab_has_options_and_every_name_a_text() {
        for (tab, (name, _)) in TABS.iter().enumerate() {
            // (the mods' tab has the mods and the Controle tab the pad's chord, not options of the file's)
            assert!(
                tab == MODS_TAB || tab == EXTREME_TAB || tab == CONTROL_TAB || SETTINGS.iter().any(|s| tab_of(s.key) == tab),
                "{name} has no option"
            );
            assert!(larp_core::i18n::lookup(name).is_some(), "{name} has no text");
        }
        assert!(SETTINGS.iter().all(|s| tab_of(s.key) != MODS_TAB && tab_of(s.key) != EXTREME_TAB && tab_of(s.key) != CONTROL_TAB));
        assert_eq!(tab_of("rt_local_shadows"), 10);
        assert_eq!(tab_of("shadow_soft_shadows"), 6);
        assert_eq!(tab_of("vehicle_max_texture_quality"), 8);
        assert_eq!(tab_of("gamma"), 5);
        assert_eq!(tab_of("resolution"), 12);
        // FAVELA: the first-person view and the gameplay mechanics, in Mecânicas only.
        for key in ["first_person", "fov_third_on_foot", "fov_first_vehicle", "vehicle_auto_center", "no_letterbox"] {
            assert_eq!(tab_of(key), MECHANICS_TAB, "{key}");
        }
        assert_eq!(TABS[MECHANICS_TAB].0, "menu.tab.mechanics");
    }

    #[test]
    fn on_the_mods_and_controle_tabs_only_up_and_down_repeat() {
        // Held left or right does a mod once, on its press: not a vehicle every 90 ms;
        // nor a chord after another.
        for tab in [MODS_TAB, EXTREME_TAB, CONTROL_TAB] {
            assert!(!repeats(tab, LEFT, false) && !repeats(tab, RIGHT, false));
            assert!(repeats(tab, UP, false) && repeats(tab, DOWN, false));
        }
        // On a mod that chooses a value, left and right only choose: they repeat.
        assert!(repeats(MODS_TAB, LEFT, true) && repeats(MODS_TAB, RIGHT, true));
        assert!(repeats(EXTREME_TAB, LEFT, true));
        assert!(!repeats(CONTROL_TAB, LEFT, true));
        // Elsewhere every direction repeats, as before.
        for tab in (0..TABS.len()).filter(|&t| t != MODS_TAB && t != EXTREME_TAB && t != CONTROL_TAB) {
            assert!([UP, DOWN, LEFT, RIGHT].iter().all(|&d| repeats(tab, d, false)), "{tab}");
        }
    }

    #[test]
    fn every_state_of_a_mod_and_every_text_of_its_tab_is_said() {
        use crate::mods::State::{NoTitle, Off, OtherBuild, Ready, Waiting};
        let mut said = std::collections::HashSet::new();
        for state in [Off, NoTitle, OtherBuild, Waiting, Ready] {
            let key = mod_state_text(state);
            assert!(said.insert(key), "{key} twice");
            assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
        }
        for key in [
            "menu.hints.mods",
            "mods.value.once",
            "mods.note.all_off",
            "mods.note.pinned",
            "mods.note.unpinned",
            "mods.seal.pinned",
            "mods.seal.unpinned",
            "mods.group.favorites",
            "mods.group.about",
            "mods.note.done",
            "mods.note.become",
            "mods.status.not_yet",
            "mods.value.not_yet",
            "menu.tab.extreme",
        ] {
            assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
        }
    }

    #[test]
    fn the_controle_tab_goes_round_its_chords_and_holds_and_says_each() {
        // The menu's chords, then the player's own where it is none of them, then none; round.
        let own = chord::parse("rs+up").unwrap();
        let mut menus = chord::PRESETS.to_vec();
        menus.push(0);
        assert_eq!(chord_choices(chord::DEFAULT), menus);
        assert_eq!(chord_choices(own).len(), chord::PRESETS.len() + 2);
        let list = chord_choices(own);
        assert_eq!(next_in(&list, 0, true), chord::PRESETS[0]);
        assert_eq!(next_in(&list, chord::PRESETS[0], false), 0);
        assert_eq!(next_in(&list, own, true), 0);
        // (from a chord the list does not have: from its first)
        assert_eq!(next_in(&chord_choices(chord::DEFAULT), own, true), chord::PRESETS[1]);
        assert_eq!(hold_choices(chord::DEFAULT_HOLD_MS), chord::HOLDS);
        assert_eq!(hold_choices(450), [0, 300, 450, 600, 1000]);
        assert_eq!((parse_hold("default"), parse_hold(" 600 "), parse_hold("9000"), parse_hold("x")), (Some(300), Some(600), None, None));
        // What a line shows.
        assert_eq!(chord_value(chord::parse("y+up").unwrap(), true), "△ + ↑");
        assert!(chord_value(own, false).contains("RS + ↑") || chord_value(own, false).contains("↑ + RS"));
        assert_eq!(chord_value(0, false), larp_core::i18n::text("menu.choice.off"));
        assert_eq!(CONTROL_ROWS, 8);
        for key in [
            "controle.shortcuts.label",
            "controle.shortcuts.about",
            "mods.window_hold.label",
            "mods.window_hold.about",
            "mods.pad.off",
            "mods.pad.rb_down",
            "mods.pad.lb_down",
            "mods.pad.hold_view",
            "mods.pad.hold_menu",
            "mods.window.warn.f6",
            "mods.window.warn.f8",
            "mods.window.warn.f9",
            "mods.window.warn.f12",
            "menu.hints.controle",
            "controle.open.label",
            "controle.open.about",
            "controle.record.label",
            "controle.record.about",
            "controle.record.value",
            "controle.record.listening",
            "controle.hold.label",
            "controle.hold.about",
            "controle.hold.now",
            "controle.hold.ms",
            "controle.key.label",
            "controle.key.about",
            "controle.value.custom",
            "controle.note.recorded",
            "controle.note.refused",
            "controle.note.cancelled",
            "controle.note.late",
            "controle.note.listening",
            "controle.hint.open",
            "controle.hint.key_only",
            "controle.status.playstation",
            "controle.status.xbox",
        ] {
            assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
        }
    }

    /// C13 (F10 art): a menu's state for a test, its file at a path of its own.
    fn art_state(name: &str) -> (super::super::State, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("larp-f10-arte-{name}-{}.ini", std::process::id()));
        let opts: Vec<super::super::Opt> =
            SETTINGS.iter().map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None }).collect();
        let s = super::super::State { path: path.clone(), file: super::file::File::parse(""), opts, menu: Default::default(), manager: None, live: true, applied: true, unread: false };
        (s, path)
    }

    /// C13 (F10 art, B1): the tabs of C13 have their own pictures, and no
    /// two tabs share one.
    #[test]
    fn abas_novas_com_icone_proprio() {
        use larp_gpu::menu::Icon;
        assert_eq!(TABS[EXTREME_TAB].1, Icon::Extreme);
        assert_eq!(TABS[MODS_TAB].1, Icon::Mods);
        assert_eq!(super::ONLINE_TABS, [("menu.tab.online", Icon::Online), ("menu.tab.rede", Icon::Rede)]);
        let all: Vec<Icon> = TABS.iter().chain(super::ONLINE_TABS.iter()).map(|t| t.1).collect();
        for (n, icon) in all.iter().enumerate() {
            assert!(!all[..n].contains(icon), "{icon:?} twice");
        }
        for (name, _) in super::ONLINE_TABS {
            assert!(larp_core::i18n::lookup(name).is_some(), "{name} has no text");
        }
    }

    /// C13 (B4): the hints in pieces: a pad's buttons as pictures of its
    /// own family (no ✕○□△ in words on the Xbox's), the keyboard's as keys.
    #[test]
    fn rodape_xbox_ps_teclado_em_partes() {
        use super::{HINTS_BROWSE, HINTS_CONTROLE, HINTS_EDIT, HINTS_MODS, HINTS_ONLINE, HintDevice, Press, hint_parts, press_parts};
        use larp_gpu::menu::{HintPart, Pic};
        let xbox_only = [Pic::PadA, Pic::PadB, Pic::PadX, Pic::PadY, Pic::PadLb, Pic::PadRb, Pic::PadLt, Pic::PadRt, Pic::PadMenu, Pic::PadView];
        for hints in [&HINTS_BROWSE[..], &HINTS_EDIT, &HINTS_MODS, &HINTS_CONTROLE, &HINTS_ONLINE] {
            for device in [HintDevice::Xbox, HintDevice::PlayStation, HintDevice::Keyboard] {
                let parts = hint_parts(hints, device, chord::DEFAULT);
                let words: String = parts.iter().filter_map(|p| if let HintPart::Text(t) = p { Some(t.as_str()) } else { None }).collect();
                let buttons: Vec<Pic> = parts.iter().filter_map(|p| if let HintPart::Button(b) = p { Some(*b) } else { None }).collect();
                assert!(!words.chars().any(|c| "✕○□△".contains(c)), "{device:?}: {words}");
                match device {
                    HintDevice::Xbox => assert!(buttons.iter().all(|b| !format!("{b:?}").starts_with("Ps")), "{buttons:?}"),
                    HintDevice::PlayStation => assert!(buttons.iter().all(|b| !xbox_only.contains(b)), "{buttons:?}"),
                    HintDevice::Keyboard => assert!(buttons.is_empty(), "{buttons:?}"),
                }
                assert!(parts.contains(&HintPart::Key("F10".to_owned())));
                for (_, key) in hints {
                    assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
                }
            }
        }
        let key = |k: &str| vec![HintPart::Key(k.to_owned())];
        assert_eq!(press_parts(Press::Confirm, HintDevice::Xbox), [HintPart::Button(Pic::PadA)]);
        assert_eq!(press_parts(Press::Confirm, HintDevice::PlayStation), [HintPart::Button(Pic::PsCruz)]);
        assert_eq!(press_parts(Press::Confirm, HintDevice::Keyboard), key("Enter"));
        assert_eq!(press_parts(Press::Back, HintDevice::PlayStation), [HintPart::Button(Pic::PsCirculo)]);
        assert_eq!(press_parts(Press::Back, HintDevice::Keyboard), key("Esc"));
        assert_eq!(press_parts(Press::Default, HintDevice::Keyboard), key("Del"));
        assert_eq!(press_parts(Press::Tabs, HintDevice::Keyboard), [HintPart::Key("PgUp".to_owned()), HintPart::Key("PgDn".to_owned())]);
        assert_eq!(press_parts(Press::Tabs, HintDevice::PlayStation), [HintPart::Button(Pic::PsL1), HintPart::Button(Pic::PsR1)]);
        assert_eq!(press_parts(Press::Restart, HintDevice::Xbox), [HintPart::Button(Pic::PadY)]);
        // The chord that opens the menu, on a pad only, by its buttons.
        let edit = hint_parts(&HINTS_EDIT, HintDevice::Xbox, chord::DEFAULT);
        assert!(edit.contains(&HintPart::Button(Pic::PadView)) && edit.contains(&HintPart::Button(Pic::PadMenu)));
        let edit = hint_parts(&HINTS_EDIT, HintDevice::PlayStation, chord::DEFAULT);
        assert!(edit.contains(&HintPart::Button(Pic::PsCreate)) && edit.contains(&HintPart::Button(Pic::PsOptions)));
        assert!(!hint_parts(&HINTS_EDIT, HintDevice::Xbox, 0).iter().any(|p| matches!(p, HintPart::Button(Pic::PadView))));
    }

    /// C13 (B3): the pointer over a line never moves the cursor; a click
    /// on it does.
    #[test]
    fn sobre_nao_move_o_foco() {
        use larp_gpu::menu::Hit;
        let (mut s, path) = art_state("sobre");
        let tab = super::preset_tab() + 1;
        s.menu.tab = tab;
        s.menu.open = true;
        s.menu.cursor[tab] = 0;
        for r in [2, 3, 1, 2] {
            assert_eq!(s.menu.pointer.step(Some(Hit::Row(r)), false), None);
            assert_eq!(s.menu.pointer.hover, Some(Hit::Row(r)));
            assert_eq!(s.menu.cursor[tab], 0, "hovering is no move");
        }
        assert_eq!(s.menu.pointer.shown_pressed(), None);
        // Pressed, it is drawn pressed while the pointer stays on it.
        assert_eq!(s.menu.pointer.step(Some(Hit::Row(2)), true), None);
        assert_eq!(s.menu.pointer.shown_pressed(), Some(Hit::Row(2)));
        assert_eq!(s.menu.cursor[tab], 0, "not until let go");
        let target = s.menu.pointer.step(Some(Hit::Row(2)), false);
        assert_eq!(target, Some(Hit::Row(2)));
        assert!(super::pointer_act(&mut s, Hit::Row(2)));
        assert_eq!(s.menu.cursor[tab], 2, "the click chose it");
        // A tab clicked opens.
        assert!(super::pointer_act(&mut s, Hit::Tab(MODS_TAB)));
        assert_eq!(s.menu.tab, MODS_TAB);
        let _ = std::fs::remove_file(&path);
    }

    /// C13 (B3): an arrow acts when let go on it, not when let go elsewhere.
    #[test]
    fn seta_aplica_ao_soltar_dentro() {
        use larp_gpu::menu::Hit;
        let _globals = crate::settings::test_globals();
        let queued = super::super::QUEUED.load(std::sync::atomic::Ordering::Relaxed);
        let mut hold = super::PointerHold::default();
        // Pressed on the ›, let go off it (on its line, then outside): nothing.
        assert_eq!(hold.step(Some(Hit::StepRight(3)), true), None);
        assert_eq!(hold.step(Some(Hit::Row(3)), true), None);
        assert_eq!(hold.shown_pressed(), None, "not drawn pressed off it");
        assert_eq!(hold.step(Some(Hit::Row(3)), false), None);
        assert_eq!(hold.step(Some(Hit::StepRight(3)), true), None);
        assert_eq!(hold.step(None, false), None);
        // Pressed and let go on it (even after going off and back): it acts.
        assert_eq!(hold.step(Some(Hit::StepRight(3)), true), None);
        assert_eq!(hold.step(None, true), None);
        assert_eq!(hold.step(Some(Hit::StepRight(3)), false), Some(Hit::StepRight(3)));
        // Let go, the line's › is a right press: an option set at once changes.
        let (mut s, path) = art_state("seta");
        let o = s
            .opts
            .iter()
            .position(|o| o.def.target.in_block() && super::applies(o.when(true)) == crate::settings::Applies::Now && tab_of(o.def.key) >= super::FIRST_SETTINGS_TAB)
            .expect("an option set at once");
        let tab = tab_of(s.opts[o].def.key);
        let row = super::on_tab(&s, tab).iter().position(|&i| i == o).unwrap() + super::preset_rows(tab);
        s.menu.tab = tab;
        s.menu.open = true;
        // (Final review, 17/12: on a line not chosen yet, a click on › only chooses it.)
        assert!(super::pointer_act(&mut s, Hit::StepRight(row)));
        assert_eq!(s.menu.cursor[tab], row);
        assert_eq!(s.opts[o].wanted, None, "only chosen by the first click");
        assert!(super::pointer_act(&mut s, Hit::StepRight(row)));
        assert_eq!(s.opts[o].wanted, Some(0), "set by the click on › of the chosen line");
        let _ = std::fs::remove_file(&path);
        super::super::QUEUED.store(queued, std::sync::atomic::Ordering::Relaxed);
    }

    /// Final review (17/12): a click on the ‹ › of a mod's switch or of a
    /// mod done once never presses it (chosen or not), nor on any line of
    /// the Online tabs, the pads' or the speaker's; the picks, the options,
    /// the small window's settings and reduced motion have them.
    #[test]
    fn seta_so_em_linha_de_escolha() {
        use crate::mods::{Kind, MODS, Row};
        use larp_gpu::menu::Hit;
        let (mut s, path) = art_state("seta-escolha");
        s.menu.open = true;
        s.menu.tab = MODS_TAB;
        let rows = s.menu.mod_rows(false);
        let (lines, _) = super::lines_of(&s);
        for (r, row) in rows.iter().enumerate() {
            let Row::Mod(i) = *row else {
                assert!(!lines[r].steps, "a group's name");
                continue;
            };
            let window = super::window_setting(MODS[i].key).is_some();
            assert_eq!(lines[r].steps, MODS[i].kind == Kind::Pick || window, "{}", MODS[i].key);
        }
        let r = rows.iter().position(|row| matches!(*row, Row::Mod(i) if MODS[i].kind == Kind::Switch && super::window_setting(MODS[i].key).is_none()));
        if let Some(r) = r {
            let Row::Mod(i) = rows[r] else { unreachable!() };
            let on = crate::mods::shown()[i].on;
            s.menu.cursor[MODS_TAB] = r;
            assert!(!super::pointer_act(&mut s, Hit::StepRight(r)), "a switch's › does nothing");
            assert_eq!(crate::mods::shown()[i].on, on);
        }
        s.menu.tab = CONTROL_TAB;
        let lines = super::control_lines(&s);
        assert!(lines[super::ROW_CHORD].steps && lines[super::ROW_HOLD].steps);
        assert!(!lines[super::ROW_RECORD].steps && !lines[3].steps, "the recording and F10");
        for (k, row) in super::control_extra().iter().enumerate() {
            let want = *row == super::ControlExtra::ReduceMotion;
            assert_eq!(lines[CONTROL_ROWS + k].steps, want, "{row:?}");
        }
        let _ = std::fs::remove_file(&path);
    }

    /// Final review (17/12): the pointer gone clears what it held: the light
    /// goes and a press begun before acts on nothing once it is back.
    #[test]
    fn ponteiro_some_e_zera() {
        use larp_gpu::menu::Hit;
        let mut hold = super::PointerHold::default();
        assert!(!hold.clear(), "nothing drawn");
        assert_eq!(hold.step(Some(Hit::Row(2)), true), None);
        assert!(hold.clear(), "the light and the press go");
        assert_eq!(hold.hover, None);
        assert_eq!(hold.step(Some(Hit::Row(2)), false), None, "let go after it came back: no click");
        assert_eq!(hold.step(Some(Hit::Row(2)), true), None);
        assert_eq!(hold.step(Some(Hit::Row(2)), false), Some(Hit::Row(2)), "a new click acts");
    }

    /// C13 (B3): a value at an end of a list that does not go round marks
    /// it; every list of the menu goes round, so no line marks either.
    #[test]
    fn sem_volta_marca_extremos() {
        assert_eq!(super::ends(0, 4, false), (true, false));
        assert_eq!(super::ends(3, 4, false), (false, true));
        assert_eq!(super::ends(1, 4, false), (false, false));
        assert_eq!(super::ends(0, 1, false), (true, true));
        assert_eq!(super::ends(0, 4, true), (false, false));
        assert_eq!(super::ends(0, 0, false), (false, false));
        let (mut s, path) = art_state("extremos");
        s.menu.open = true;
        for tab in 0..TABS.len() {
            s.menu.tab = tab;
            let (lines, _) = super::lines_of(&s);
            assert!(lines.iter().all(|l| !l.at_first && !l.at_last), "tab {tab}: every list goes round");
            assert!(lines.iter().all(|l| !l.value.contains(['‹', '›'])), "tab {tab}: no arrow in a value's text");
        }
        let _ = std::fs::remove_file(&path);
    }

    /// C13 (B6): the letters typed over a list jump to the item they begin
    /// (no case, no accents) and are cleared 900 ms after the last one.
    #[test]
    fn prefixo_limpa_em_900ms() {
        let t0 = std::time::Instant::now();
        let ms = |n: u64| t0 + std::time::Duration::from_millis(n);
        let items: Vec<String> = ["Desligado", "Médio", "Máximo", "Ultra"].iter().map(|s| (*s).to_owned()).collect();
        let mut p = super::TypedPrefix::default();
        assert_eq!(p.text(ms(0)), "");
        assert_eq!(p.push('m', ms(0), &items), Some(1));
        assert_eq!(p.push('A', ms(500), &items), Some(2), "\"ma\" is Máximo's, without case or accent");
        assert_eq!(p.text(ms(1399)), "mA");
        assert_eq!(p.text(ms(1400)), "", "900 ms after the last letter");
        assert_eq!(p.push('u', ms(1500), &items), Some(3), "a new word");
        assert_eq!(p.push('x', ms(1600), &items), None);
        p.clear();
        assert_eq!(p.text(ms(1700)), "");
    }

    /// C13 (B6): a click outside an open list closes it and its release
    /// does not reach the line under it.
    #[test]
    fn cancelar_lista_nao_aciona_a_linha_de_baixo() {
        use larp_gpu::menu::Hit;
        let mut hold = super::PointerHold::default();
        let mut list_open = true;
        // Pressed on line 4, outside the open list: the list closes, the press is swallowed.
        assert_eq!(hold.step(Some(Hit::Row(4)), true), None);
        if list_open && !matches!(hold.hover, Some(Hit::List(_) | Hit::ListScroll(_))) {
            list_open = false;
            hold.swallow();
        }
        assert!(!list_open);
        assert_eq!(hold.shown_pressed(), None);
        assert_eq!(hold.step(Some(Hit::Row(4)), false), None, "let go on line 4: nothing");
        // The next click is the line's.
        assert_eq!(hold.step(Some(Hit::Row(4)), true), None);
        assert_eq!(hold.step(Some(Hit::Row(4)), false), Some(Hit::Row(4)));
        // Swallowed with the button up (Esc closed the list): the next press is swallowed too.
        hold.swallow();
        assert_eq!(hold.step(Some(Hit::Row(1)), true), None);
        assert_eq!(hold.step(Some(Hit::Row(1)), false), None);
        assert_eq!(hold.step(Some(Hit::Row(1)), true), None);
        assert_eq!(hold.step(Some(Hit::Row(1)), false), Some(Hit::Row(1)));
    }

    /// C13 (B7): reduced motion, on the Controle tab, set and written to
    /// the file at once, and read back from it.
    #[test]
    fn movimento_reduzido_gravado() {
        let (mut s, path) = art_state("calmo");
        s.menu.tab = CONTROL_TAB;
        s.menu.open = true;
        let at = CONTROL_ROWS + super::control_extra().iter().position(|r| *r == super::ControlExtra::ReduceMotion).expect("the line");
        // Down from the window's last row passes the heading and lands on it.
        s.menu.cursor[CONTROL_TAB] = CONTROL_ROWS - 1;
        super::act_on_control(&mut s, DOWN);
        assert_eq!(s.menu.cursor[CONTROL_TAB], at);
        assert!(!s.menu.calm);
        super::act_on_control(&mut s, super::CONFIRM);
        assert!(s.menu.calm && super::reduce_motion());
        assert!(super::calm_of(&s.file));
        let written = std::fs::read_to_string(&path).expect("written at once");
        assert!(super::calm_of(&super::file::File::parse(&written)), "{written}");
        let line = super::control_lines(&s).into_iter().nth(at).expect("its line");
        assert_eq!(line.value, larp_core::i18n::text("menu.choice.on"));
        super::act_on_control(&mut s, super::DEFAULT);
        assert!(!s.menu.calm && !super::reduce_motion());
        assert!(!super::calm_of(&super::file::File::parse(&std::fs::read_to_string(&path).unwrap())));
        assert!(crate::settings::MENU_KEYS.contains(&super::CALM_KEY));
        let _ = std::fs::remove_file(&path);
    }

    /// C13 (B5): a pad's line: its kind, how it is joined, its battery in
    /// a picture and in words.
    #[test]
    fn linha_do_controle_tem_tipo_ligacao_e_bateria() {
        use crate::modules::gameinput::sdl::{PadFamily, PadInfo, Power};
        use larp_gpu::menu::Pic;
        let mut pad = PadInfo::new(1, "DualSense Wireless Controller".to_owned(), "DualSense".to_owned(), true, Some(72));
        let line = super::pad_line(&pad);
        assert_eq!(line.lead, Some(Pic::CtlDualsense));
        assert_eq!(line.badges, [Pic::CtlBluetooth, Pic::Bat75]);
        assert_eq!(line.value, "72 %");
        assert!(line.about.contains('2'), "{}", line.about);
        for (p, pic) in [(0, Pic::Bat0), (10, Pic::Bat0), (11, Pic::Bat25), (37, Pic::Bat25), (38, Pic::Bat50), (62, Pic::Bat50), (63, Pic::Bat75), (87, Pic::Bat75), (88, Pic::Bat100), (100, Pic::Bat100)] {
            assert_eq!(super::power_parts(Power::Battery(p)).0, pic, "{p} %");
        }
        for (power, pic, key) in [
            (Power::Charging(Some(40)), Pic::BatCarregando, "controller.power.charging"),
            (Power::Wired, Pic::BatComFio, "controller.power.wired"),
            (Power::Unknown, Pic::BatDesconhecida, "controller.power.unknown"),
        ] {
            assert_eq!(super::power_parts(power), (pic, larp_core::i18n::text(key).to_owned()));
        }
        pad.wireless = false;
        pad.family = PadFamily::Xbox;
        pad.power = Power::Wired;
        let line = super::pad_line(&pad);
        assert_eq!((line.lead, line.badges), (Some(Pic::CtlXbox), vec![Pic::CtlUsb, Pic::BatComFio]));
        for (family, pic) in [(PadFamily::DualSenseEdge, Pic::CtlDualsenseEdge), (PadFamily::DualShock4, Pic::CtlDualshock4), (PadFamily::SwitchPro, Pic::CtlSwitchPro), (PadFamily::Generic, Pic::CtlGenerico)] {
            assert_eq!(super::pad_pic(family), pic);
        }
    }

    /// C13 (B8): every key C13 adds is in Portuguese and in English (the
    /// others take the English).
    #[test]
    fn chaves_novas_existem_em_pt_br_e_en() {
        let pt = include_str!("../../../../locales/pt-BR.json");
        let en = include_str!("../../../../locales/en.json");
        for key in C13_KEYS {
            let quoted = format!("\"{key}\":");
            assert!(pt.contains(&quoted), "pt-BR has no {key}");
            assert!(en.contains(&quoted), "en has no {key}");
            assert!(larp_core::i18n::lookup(key).is_some(), "{key}");
        }
        assert!(pt.contains("\"mods.risk.extreme\": \"Não salve com este mod ligado\""));
        assert!(pt.contains("\"battery.notice\": \"Controle {0}: bateria {1} %\""));
    }

    /// C13's keys of the locales (B8).
    const C13_KEYS: &[&str] = &[
        "mods.risk.extreme",
        "mods.risk.mission",
        "controller.power.charging",
        "controller.power.wired",
        "controller.power.unknown",
        "controller.speaker.playing",
        "controller.speaker.muted",
        "controller.speaker.idle",
        "controller.speaker.headset",
        "controller.link.usb",
        "controller.link.bluetooth",
        "controle.interface.label",
        "controle.interface.about",
        "controle.pads.label",
        "controle.pads.about",
        "controle.pad.about",
        "controle.speaker.label",
        "controle.speaker.about",
        "setting.reduce_motion.label",
        "setting.reduce_motion.about",
        "battery.notice",
        "menu.hint.move",
        "menu.hint.change",
        "menu.hint.change_now",
        "menu.hint.tab",
        "menu.hint.default",
        "menu.hint.reset",
        "menu.hint.restart",
        "menu.hint.close",
        "menu.hint.choose",
        "menu.hint.apply",
        "menu.hint.undo",
        "menu.hint.switch",
        "menu.hint.pin",
        "menu.hint.all_off",
        "menu.hint.record",
        "menu.hint.do",
        "menu.hint.or",
        "menu.hint.open",
        "mods.window.hint.closes",
        "mods.window.hint.back",
        "mods.window.hint.clear",
        "mods.window.hint.use",
    ];
}
