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

mod desenho;
mod formato;
mod fotos;
mod grau;
mod inicio;
mod instalados;
mod secoes;

pub(crate) use desenho::{my_pad_down, my_pad_shown};
pub use inicio::{mark_key_down, mark_moment, searching};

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
/// above. Read here (P3); the hub (P1) gives them.
pub const FIRST: u32 = 0x1000;
pub const LAST: u32 = 0x2000;
pub const PIN_ALT: u32 = 0x4000;
pub const TAB_JUMP_BASE: u32 = 0x1_0000;
pub const TAB_JUMPS: usize = 9;
/// FAVELA (20/12): the group of tabs before and after (LT, RT); the search
/// (Ctrl+F, the left stick's click); the last letter written there erased.
/// The numbers ([`TAB_JUMP_BASE`]) open a group since then, not a tab.
pub const PREV_GROUP: u32 = 0x200_0000;
pub const NEXT_GROUP: u32 = 0x400_0000;
pub const SEARCH: u32 = 0x800_0000;
pub const ERASE: u32 = 0x1000_0000;

/// The process's exit code that asks for the game to be started again
/// (`Jogar-BaseNova-SeriesX.cmd` does): the settings API's.
use super::RESTART_CODE;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// What repeats held: the directions, and erasing.
const REPEATING: u32 = DIRECTIONS | ERASE;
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
const MECHANICS_TAB: usize = 5;
/// FAVELA (F10 input plan, M-F3): the keyboard and mouse's options
/// ([`OWN`] of [`OwnPlace::Keys`]), set at once and kept in the file.
const KEYS_TAB: usize = 3;
/// FAVELA (M-F5): every shortcut of FAVELA's, to read (nothing to set).
const SHORTCUTS_TAB: usize = 4;
/// The first tab of the graphics settings ([`settings_tab_of`] counts from it).
const FIRST_SETTINGS_TAB: usize = 6;
/// FAVELA (20/12): the experiments' tab (`exp_*`: options still being
/// measured), apart from Desempenho's; and the two pages made of the others'
/// options: the first one and the search ([`inicio`]).
const EXPERIMENTS_TAB: usize = 15;
const HOME_TAB: usize = 16;
/// 23/12: the tab the menu opens on the first time: the first page, with the
/// preset, the search and the way out of the game (the mods' before).
const FIRST_TAB: usize = HOME_TAB;
const SEARCH_TAB: usize = 17;
/// 22/12: the player's own pad, or keyboard and mouse, drawn ([`desenho`]):
/// the first of the controls' group, there as [`desenho::on`] says.
const MY_PAD_TAB: usize = 18;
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
/// Its size, opacity and place (M-J3).
pub(super) const WINDOW_SCALE: &str = "mods_window_scale";
pub(super) const WINDOW_OPACITY: &str = "mods_window_opacity";
pub(super) const WINDOW_PLACE: &str = "mods_window_place";
/// C13 (F10 art, B7): reduced motion, `on` or `off` (the Controle tab's
/// line under "Interface").
pub(super) const CALM_KEY: &str = "menu_reduce_motion";
/// FAVELA (20/12): the tab the menu was left on, and the mods' groups opened
/// or folded otherwise than at first: the menu opens as it was left, in the
/// next run too.
pub(super) const TAB_KEY: &str = "menu_tab";
pub(super) const GROUPS_KEY: &str = "mods_groups";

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
const WINDOW_SETTINGS: [&str; 7] = ["window_key", "window_side", "window_pad", "window_hold", "window_scale", "window_opacity", "window_place"];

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
        "window_scale" => Some((WINDOW_SCALE, &crate::mods::WINDOW_SCALE_FILE)),
        "window_opacity" => Some((WINDOW_OPACITY, &crate::mods::WINDOW_OPACITY_FILE)),
        "window_place" => Some((WINDOW_PLACE, &crate::mods::WINDOW_PLACE_FILE)),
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
    #[cfg(test)]
    let _alone = crate::mods_janela::test_alone();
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
const TABS: [(&str, Icon); 19] = [
    ("menu.tab.mods", Icon::Mods),
    ("menu.tab.extreme", Icon::Extreme),
    ("menu.tab.controle", Icon::Controle),
    ("menu.tab.keyboard_mouse", Icon::KeyboardMouse),
    ("menu.tab.shortcuts", Icon::Teclas),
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
    ("menu.tab.experiments", Icon::Experiments),
    ("menu.tab.home", Icon::Home),
    ("menu.tab.search", Icon::Search),
    ("menu.tab.my_pad", Icon::MyPad),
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
        | "reflex_sleep_limit"
        | "frame_warp"
        | "xell"
        | "anti_lag"
        | "anti_lag_max_fps"
        // (20/12: AMD's sharpener, beside the sharpening it is for.)
        | "exp_sharpener_cas" => 0,
        "ambient_light"
        | "directional_shadow_quality"
        | "global_illumination_quality"
        | "lighting_quality"
        | "local_shadow_quality"
        | "mirror_quality"
        | "reflection_quality"
        | "exp_full_reflections"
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
        "texture_detail" | "vram_trim" | "texture_quality" | "decoration_resolution_shift" | "max_tex_upgrades_per_frame"
        | "texture_streaming_quality" | "manual_mip_bias" | "exp_secondary_mip_bias" | "exp_aniso_16" => 4,
        k if k.starts_with("tex_lod_scale_") || k.ends_with("_max_texture_quality") => 4,
        "particle_quality" | "deepsurface_quality" | "rain_fix" => 5,
        k if k.starts_with("water_") || k.starts_with("volumetrics_") => 5,
        "bvh_quality" | larp_game::settings::HOST_RT_KEY => 6,
        k if k.starts_with("rt_") => 6,
        "console" | "frame_rate" | "desired_fps" | "sync_interval" | "graphics_quality_preset" | "async_compute_enabled"
        | "transfer_queues_enabled" | "vrs_enabled" | "exp_frame_pacing" => 7,
        larp_game::settings::PREP_CPU_LIMIT_KEY => 7,
        "fps_counter" | "resolution" | "display_mode" | "language" | larp_game::settings::HUD_PLACEMENT_KEY | larp_game::settings::SHAPE_KEY => 8,
        k if k.starts_with("overlay_") => 8,
        larp_game::settings::HDR_KEY | larp_game::settings::HDR_MAX_NITS_KEY | larp_game::settings::HDR_PAPER_WHITE_KEY => 8,
        // FAVELA (16/12): the experiments in measurement, on a tab of their own (20/12).
        k if k.starts_with("exp_") => 9,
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
    /// B17 (F10 input plan): when the restart asked for once is forgotten
    /// ([`RESTART_KEPT`] after it was asked); `None` with [`Menu::restart`]
    /// set by a change's note (no deadline, as before).
    restart_until: Option<Instant>,
    /// B17: nothing waits for a restart: the second press must be A or
    /// Enter, not F12 or Y again (F12 is also Steam's screenshot key).
    restart_confirm: bool,
    /// FAVELA (22/12): the resolution each shape was left with in this run (`formato`), so that
    /// going to another shape and back brings the same one.
    shape_left: Vec<(larp_game::settings::Shape, Pick)>,
    /// B06: "Desligar tudo" asked for once, or done and still undoable.
    all_off: AllOff,
    /// FAVELA (22/12): the options' tabs in sections ([`secoes`]; off by `LARP_F10_SECOES=0`),
    /// and where a section's way back to its default stands.
    sections: bool,
    back: secoes::Back,
    /// The options nothing reads whose lines were shown since the menu opened
    /// ([`secoes::before`]): they stay until it closes.
    unread_shown: Vec<&'static str>,
    /// B07: the Online tab's "Sair" asked for once (on this row), until then.
    quit_until: Option<(usize, Instant)>,
    /// 22/12: the first page's "Sair do jogo" asked for once, until then: a
    /// second A on it ends the game, any other action takes it back.
    exit_until: Option<Instant>,
    /// That second press was a click ([`pointer_act`]): [`input`] ends the
    /// game, with the state's lock let go.
    exit_clicked: bool,
    /// M-F4: the list of every value of the chosen line, open over it.
    list: Option<ValueList>,
    /// M-F3, M-F7: the menu's own options ([`OWN`]) as chosen, by place;
    /// `None`: at its default.
    own: Vec<Option<String>>,
    /// The mods installed in the launcher, as the menu opened ([`instalados`]).
    installed: Vec<instalados::Installed>,
    /// How many times `[` and `]` had changed the mouse's sensitivity when it
    /// was last written (B16).
    sens_keys: u32,
    /// 19/12: the file's text as we last read or wrote it: what the disk has
    /// besides came from outside (the launcher) and is kept (`super::merge_outside`).
    pub(super) synced: Option<String>,
    /// B38: the language the game started with (its own texts and
    /// subtitles change only at the next start); `None` before the file.
    language_start: Option<Pick>,
    /// M-F6: when the file is written (the changes of the last 400 ms
    /// together); `None` with nothing waiting.
    save_at: Option<Instant>,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating, when it repeats next, and since when it is held.
    repeat: Option<(u32, Instant, Instant)>,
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
    /// FAVELA (20/12): the tab each group was left on, and the one in the file.
    last_in_group: [Option<usize>; 6],
    saved_tab: Option<usize>,
    /// The first page's options changed by the player, as the page was entered.
    changed: Vec<usize>,
    /// The search: what is written, what it finds, and the keyboard under it.
    query: String,
    results: Vec<inicio::Found>,
    keyboard: Option<inicio::Board>,
    /// 22/12: the drawn pad's tab.
    my_pad: desenho::Page,
    /// The head's frame rate, and when it was made.
    live: String,
    live_at: Option<Instant>,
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
        // FAVELA (20/12): and the graphics preset, for the full view's row.
        larp_gpu::overlay::perf::set_preset_source(preset_now);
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
        larp_gpu::menu::set_calm(calm);
        larp_gpu::splash::set_calm(calm);
        // M-F3 (F10 input plan): the keyboard and mouse's, the pad's and the menu's own options, set from the file at once.
        let own = own_from_file(&value);
        let saved_tab = value(TAB_KEY).and_then(|t| inicio::tab_named(&t));
        let toggled = value(GROUPS_KEY).map(|t| groups_of(&t)).unwrap_or_default();
        Menu { sections: secoes::asked(), favorites, calm, own, saved_tab, tab: saved_tab.unwrap_or(FIRST_TAB), toggled, ..Menu::default() }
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

/// The mods' groups the file's `mods_groups` names, by their keys without `mods.group.`.
fn groups_of(text: &str) -> Vec<&'static str> {
    let all = std::iter::once("mods.group.favorites").chain(crate::mods::GROUPS.iter().map(|g| g.key()));
    let named: Vec<&str> = text.split(',').map(str::trim).collect();
    all.filter(|key| key.strip_prefix("mods.group.").is_some_and(|k| named.contains(&k))).collect()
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
    let mut list: Vec<usize> = (0..s.opts.len()).filter(|&i| tab_of(s.opts[i].def.key) == tab && !secoes::left_out(s, i)).collect();
    list.sort_by_key(|&i| s.opts[i].def.page == Page::Untested);
    if s.menu.sections { secoes::sorted(s, list) } else { list }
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
    let now = Instant::now();
    // FAVELA (20/12): the frame rate before a moment marked (and the head's).
    larp_gpu::overlay::marca::tick();
    // M-F6: the changes of the last moments written together.
    save_due(s, Some(now));
    keep_sensitivity(s, crate::modules::gameinput::mnk::live::key_changes());
    if s.menu.capture.is_some() {
        capture_input(s, pressed, raw);
        return true;
    }
    // 22/12: what is held lit on the drawn pad; a press it waits for is that
    // part chosen, and nothing of the menu's (F10 or the chord gives it up).
    if s.menu.open && s.menu.tab == MY_PAD_TAB {
        let waited = desenho::listening(s);
        if waited && pressed & TOGGLE != 0 {
            desenho::stop_listening(s);
            show(s);
            return true;
        }
        // (Asked for only while it waits: the pointer's presses are told once,
        // and are the lines' otherwise.)
        let wheel = if waited { crate::modules::gameinput::mnk::overlay_pointer().map_or(0, |p| p.wheel) } else { 0 };
        if desenho::poll(s, now, wheel) {
            show(s);
        }
        if waited {
            return true;
        }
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
            inicio::opened(s, true);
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
    if std::mem::take(&mut s.menu.exit_clicked) {
        close(s);
        drop(guard);
        leave();
        return true;
    }
    // B17: a restart asked for once and not confirmed is forgotten.
    if restart_expired(s, now) && s.menu.open {
        show(s);
    }
    // 22/12: and so is "Sair do jogo".
    if exit_expired(s, now) && s.menu.open {
        show(s);
    }
    // FAVELA (20/12): the head's frame rate, twice a second.
    if inicio::live_rate(s, now) {
        show(s);
    }
    // Letters typed into the search.
    if s.menu.list.is_none() && searching() {
        let typed = crate::modules::lifecycle::typed_take();
        if !typed.is_empty() {
            // (Written on a real keyboard: the one for a pad goes, or Enter
            // would press the key it is on.)
            s.menu.keyboard = None;
            inicio::typed(s, typed);
            show(s);
        }
    }
    // M-F4: letters typed over an open list jump in it (C3).
    if s.menu.list.is_some() {
        let typed = crate::modules::lifecycle::typed_take();
        if !typed.is_empty() {
            if let Some(list) = s.menu.list.as_mut() {
                typed.into_iter().filter(|c| !c.is_control()).for_each(|c| list.typed(c, now));
            }
            show(s);
        }
    }
    let (tab, pick) = (s.menu.tab, on_pick_row(s));
    let list_open = s.menu.list.is_some();
    let act = acts(held, was, &mut s.menu.repeat, now, |d| list_open || repeats(tab, d, pick));
    if act != 0 {
        let next = act_on(s, act);
        if next != Next::Stay {
            close(s);
            // `restart_now` takes the state's lock itself: let it go first.
            drop(guard);
            if next == Next::Exit {
                leave()
            } else {
                restart()
            }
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
    let under = menu::hit(p.x, p.y);
    // FAVELA (20/12): a press on the list's bar goes to that part of it.
    if p.left
        && s.menu.list.is_none()
        && matches!(under, Some(Hit::Scroll(_)))
        && let Some(part) = menu::scroll_part(p.y)
    {
        inicio::go_part(s, part);
        return true;
    }
    pointer_poll(s, p.left, p.right, p.wheel, under)
}

/// M-F2: one poll of the pointer (`left`, `right`, the buttons gone down;
/// `wheel`, its notches) over `under`: a click on what it pressed, the
/// right button closes an open list or is B, the wheel moves up and down
/// (in an open list, its items). True if the screen changed.
fn pointer_poll(s: &mut State, left: bool, right: bool, wheel: i32, under: Option<Hit>) -> bool {
    let before = (s.menu.pointer.hover, s.menu.pointer.shown_pressed());
    // A press outside an open list closes it, and its release reaches nothing.
    if left && s.menu.list.is_some() && !matches!(under, Some(Hit::List(_) | Hit::ListScroll(_))) {
        set_list(s, None);
        s.menu.pointer.swallow();
    }
    let target = s.menu.pointer.step(under, left);
    let mut acted = target.is_some_and(|t| pointer_act(s, t));
    if right {
        acted = true;
        if s.menu.list.is_some() {
            set_list(s, None);
        } else {
            let _ = act_on(s, BACK);
        }
    }
    if wheel != 0 && s.menu.open {
        let (d, n) = wheel_acts(wheel);
        for _ in 0..n {
            let _ = act_on(s, d);
        }
        acted = true;
    }
    acted || before != (s.menu.pointer.hover, s.menu.pointer.shown_pressed())
}

/// C13 (B3): a click let go on `target`: a tab is opened; a line chosen
/// (a second click on the chosen one is A); the chosen line's ‹ or › is
/// left or right where its value is chosen with them ([`Line::steps`]),
/// unless the value stands at that end. True if anything changed.
fn pointer_act(s: &mut State, target: Hit) -> bool {
    let tab = s.menu.tab;
    if let Some(list) = s.menu.list.as_ref() {
        // M-F4: an item of the open list clicked is set.
        if let Hit::List(i) = target {
            let (of, at) = (list.of, i.min(list.items.len().saturating_sub(1)));
            set_list(s, None);
            list_set(s, of, at);
            return true;
        }
        return false;
    }
    match target {
        Hit::Tab(t) if t < tab_count() && t != tab => {
            inicio::enter(s, t);
            true
        }
        Hit::Group(g) if g < inicio::group_count() => {
            inicio::enter_group(s, g);
            true
        }
        Hit::Key(n) => {
            inicio::press_key(s, n);
            true
        }
        Hit::Part(n) if tab == MY_PAD_TAB => desenho::press_part(s, n),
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
            // (A line clicked over the keyboard: the keyboard goes.)
            s.menu.keyboard = None;
            if r != at {
                settle_now(s);
                s.menu.cursor[tab] = r;
            }
            if act != 0 && act_on(s, act) == Next::Exit {
                s.menu.exit_clicked = true;
            }
            true
        }
        _ => false,
    }
}

/// FAVELA (13/12): the value being chosen ([`Menu::edit`]) is set now, on
/// the option the cursor is on: by itself after [`RESET_SETTLE`], and before
/// the cursor, the tab or the menu moves away from it. (Moving away takes
/// back a "Sair do jogo" asked for once too.)
fn settle_now(s: &mut State) {
    s.menu.exit_until = None;
    s.menu.settle = None;
    let Some(e) = s.menu.edit.take() else { return };
    let tab = s.menu.tab;
    if is_mods_tab(tab) || tab == CONTROL_TAB || tab == KEYS_TAB || tab == SHORTCUTS_TAB || tab == MY_PAD_TAB {
        return;
    }
    if on_preset(s) {
        apply_preset(s, e);
        // (The first page lists what it changed at once.)
        inicio::arrive(s);
    } else if preset_row_at(s).is_some() {
        // (The rays' row sets itself; the kept Personalizado's has nothing to choose.)
    } else if let Some(o) = option_at(s) {
        change(s, o, pick(e));
    }
}

/// Whether the cursor is on the graphics preset's step line (Imagem's first, and
/// the first page's).
fn on_preset(s: &State) -> bool {
    preset_row_at(s) == Some(0)
}

/// FAVELA (20/12): which of the preset's rows the cursor is on: 0 the steps (Imagem's first and the
/// first page's), 1 the host's rays (Imagem only), 2 "my Personalizado" (Imagem only).
fn preset_row_at(s: &State) -> Option<usize> {
    let tab = s.menu.tab;
    let at = s.menu.cursor[tab];
    match tab {
        HOME_TAB => (at == 0).then_some(0),
        _ if tab == preset_tab() => (at < PRESET_ROWS).then_some(at),
        _ => None,
    }
}

/// The option of the file's the cursor is on, by its place in the state's:
/// on its own tab, or on the first page or in the search ([`inicio`]).
fn option_at(s: &State) -> Option<usize> {
    let tab = s.menu.tab;
    if tab == HOME_TAB || tab == SEARCH_TAB {
        return match inicio::found_at(s)? {
            inicio::Found::Setting(o) => Some(o),
            _ => None,
        };
    }
    match secoes::row_at(s)? {
        // (The preset's second row is the host's rays: an option like any, the switch of the preset.)
        secoes::TabRow::Preset(1) => s.opts.iter().position(|o| o.def.key == larp_game::settings::HOST_RT_KEY),
        secoes::TabRow::Setting(o) => Some(o),
        _ => None,
    }
}

/// FAVELA (20/12): the tab whose first rows are the graphics preset (Imagem): the five steps of
/// quality (Low, Médio, High, Ultra, Máximo; Personalizado when the options are none of them) with
/// the host's rays as the switch beside, and "my Personalizado" kept. The same as the launcher's, by
/// the same file (`api::apply_step_with_note`, `profiles::Step`).
fn preset_tab() -> usize {
    TABS.iter().position(|t| t.0 == "menu.tab.image").unwrap_or(usize::MAX)
}

/// How many rows the preset has before the options of [`preset_tab`].
const PRESET_ROWS: usize = 3;

/// The rows before tab `tab`'s options: the preset's on [`preset_tab`].
fn preset_rows(tab: usize) -> usize {
    if tab == preset_tab() { PRESET_ROWS } else { 0 }
}

/// Where the preset of the file stands among the steps, and how many there are: Custom and the
/// profiles below Low (none of them) are past the last.
fn preset_place(s: &State) -> (usize, usize) {
    let at = match super::api::preset_in(s) {
        larp_game::profiles::Preset::Step(step, _) => larp_game::profiles::Step::ALL.iter().position(|q| *q == step),
        _ => None,
    };
    (at.unwrap_or(larp_game::profiles::Step::ALL.len()), larp_game::profiles::Step::ALL.len())
}

/// B35: the preset after (`right`) or before `from` of `n` shown; from
/// "Personalizado" (past the last), right is the first and left the last.
fn preset_step(from: usize, n: usize, right: bool) -> usize {
    if from >= n {
        if right { 0 } else { n - 1 }
    } else if right {
        (from + 1) % n
    } else {
        (from + n - 1) % n
    }
}

/// Step `i` applied, the rays as the file has them: all of it in one writing (the options that
/// remake the picture are queued together, one restart of the frame); what only starts with the
/// game is said on the row.
fn apply_preset(s: &mut State, i: usize) {
    let Some(&step) = larp_game::profiles::Step::ALL.get(i) else { return };
    let rt = super::api::rt_on(s);
    let (changed, left) = super::api::apply_step_with_note(s, step, rt);
    println!("settings       menu: graphics preset {} ({changed} options changed, {left} left as they are)", step.name());
}

/// "my Personalizado" written back, in one writing; the note says when there is none.
fn restore_mine(s: &mut State) {
    match super::api::restore_mine_with_note(s) {
        Some((changed, left)) => println!("settings       menu: my Personalizado back ({changed} options changed, {left} left as they are)"),
        None => s.menu.note = Some(larp_core::i18n::text("menu.preset.mine.none_note").to_owned()),
    }
}

/// The level the engine runs an option at in this run when it is not the one asked
/// (`larp_game::profiles::held_level`), as the menu says it of an option and of the preset that
/// asks for it: of the local lights' ray shadows only while their hold with the host's rays
/// stands (FAVELA 23/12, `super::rays_too_held`).
fn held_level(key: &str, value: &str) -> Option<&'static str> {
    held_level_in(key, value, super::rays_too_held())
}

/// [`held_level`], with the hold of the local lights' ray shadows standing (`too`) or released.
fn held_level_in(key: &str, value: &str, too: bool) -> Option<&'static str> {
    larp_game::profiles::held_level(key, value).filter(|_| too || key != larp_game::settings::RT_LOCAL_SHADOWS_KEY)
}

/// The word of a step or of a level the engine runs an option at (`menu.preset.<name>`).
fn step_word(name: &str) -> String {
    larp_core::i18n::text(&format!("menu.preset.{name}")).to_owned()
}

/// The graphics preset the settings keep, as the F10 row says it (for the fps counter's full view).
fn preset_now() -> Option<String> {
    let guard = super::state();
    let s = guard.as_ref()?;
    Some(preset_text(super::api::preset_in(s)))
}

/// The preset as the row says it: "High com ray tracing", Personalizado, or "Abaixo de Low".
fn preset_text(p: larp_game::profiles::Preset) -> String {
    use larp_game::profiles::Preset;
    match p {
        Preset::Step(step, rt) => larp_core::i18n::format(if rt { "menu.preset.with_rt" } else { "menu.preset.without_rt" }, &[&step_word(step.name())]),
        Preset::Below => step_word("below"),
        Preset::Custom => step_word("custom"),
    }
}

/// The preset's row: the file's preset, or the step being chosen (`edit`, an index of the steps).
/// Its status says what waits for the next opening of the game and what the engine holds.
fn preset_line(s: &State, edit: Option<usize>) -> Line {
    use larp_core::i18n::{format, text};
    use larp_game::profiles::{Preset, Step};
    let now = super::api::preset_in(s);
    let showing = match edit.and_then(|i| Step::ALL.get(i)) {
        Some(&step) => Preset::Step(step, super::api::rt_on(s)),
        None => now,
    };
    let mut status = Vec::new();
    let waits = super::api::waits_for_next_open(s);
    if edit.is_none() && !waits.is_empty() {
        let names: Vec<&str> = waits.iter().take(3).map(|&o| setting_label(s.opts[o].def)).collect();
        let more = waits.len().saturating_sub(3);
        let mut list = names.join(", ");
        if more > 0 {
            list.push_str(&format!(" (+{more})"));
        }
        status.push(format("menu.preset.waits", &[&list]));
    }
    if let Preset::Step(step, rt) = showing {
        for (key, value) in larp_game::profiles::step_set(step, rt) {
            if let (Some(level), Some(def)) = (held_level(key, &value), larp_game::settings::SETTINGS.iter().find(|d| d.key == key)) {
                status.push(format("menu.preset.held", &[&setting_label(def), &step_word(level)]));
            }
        }
    }
    let at = match showing {
        Preset::Step(step, _) => Step::ALL.iter().position(|q| *q == step).unwrap_or(Step::ALL.len()),
        _ => Step::ALL.len(),
    };
    Line {
        label: text("menu.preset.label").to_owned(),
        value: preset_text(showing),
        choosing: edit.is_some(),
        steps: true,
        about: text("menu.preset.about").to_owned(),
        status: status.join("  "),
        seal: text("menu.when.reset").to_owned(),
        tone: Tone::Later,
        header: false,
        ladder: Some(grau::plain(Step::ALL.len(), at)),
        ..Default::default()
    }
}

/// The row of "my Personalizado": in use when the options are Custom; "back" when one is kept.
fn mine_line(s: &State) -> Line {
    use larp_core::i18n::text;
    let kept = super::api::mine_path(s).is_file();
    let custom = super::api::preset_in(s) == larp_game::profiles::Preset::Custom;
    let value = if custom { "in_use" } else if kept { "back" } else { "none" };
    Line {
        label: text("menu.preset.mine.label").to_owned(),
        value: text(&format!("menu.preset.mine.{value}")).to_owned(),
        about: text("menu.preset.mine.about").to_owned(),
        status: String::new(),
        seal: text("menu.effect.now").to_owned(),
        tone: Tone::Now,
        steps: false,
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
/// M-F4: held past [`REPEAT_FASTER_AFTER`], every [`REPEAT_FASTER`].
fn acts(held: u32, was: u32, repeat: &mut Option<(u32, Instant, Instant)>, now: Instant, again: impl Fn(u32) -> bool) -> u32 {
    let pressed = held & !was;
    let mut act = pressed;
    match *repeat {
        _ if pressed & REPEATING != 0 => {
            let d = pressed & REPEATING;
            *repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER, now));
        }
        Some((d, _, _)) if held & d == 0 => *repeat = None,
        Some((d, at, since)) if now >= at => {
            if again(d) {
                act |= d;
            }
            let every = if now.duration_since(since) >= REPEAT_FASTER_AFTER { REPEAT_FASTER } else { REPEAT_EVERY };
            *repeat = Some((d, now + every, since));
        }
        _ => {}
    }
    act
}

fn repeats(tab: usize, d: u32, pick: bool) -> bool {
    (!is_mods_tab(tab) && tab != CONTROL_TAB && tab != ONLINE_TAB && tab != REDE_TAB && tab != SHORTCUTS_TAB) || d & (UP | DOWN) != 0 || (is_mods_tab(tab) && pick)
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
    let at = s.menu.cursor[s.menu.tab];
    at < rows.len() && matches!(rows.get(row_at(&rows, at)), Some(Row::Mod(i)) if MODS[*i].kind == Kind::Pick)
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
    inicio::opened(s, false);
    keep_tab(s);
    s.menu.edit = None;
    s.menu.restart = false;
    s.menu.restart_until = None;
    s.menu.restart_confirm = false;
    s.menu.quit_until = None;
    s.menu.back = secoes::Back::Idle;
    s.menu.unread_shown.clear();
    s.menu.repeat = None;
    s.menu.note = None;
    set_list(s, None);
    s.menu.pointer = PointerHold::default();
    s.menu.swallow = Some(CloseHold { sources: s.menu.held & sources, deadline: Instant::now() + SWALLOW_MAX });
    // M-F6: what waits is written as the menu closes.
    save_now(s);
    menu::hide();
    // B41: the small window shown again if it was open behind the menu.
    {
        #[cfg(test)]
        let _alone = crate::mods_janela::test_alone();
        crate::mods_janela::menu_closed();
    }
}

/// The tab the menu closes on, written if it is another than the file's.
fn keep_tab(s: &mut State) {
    let Some(name) = inicio::tab_name(s.menu.tab).filter(|_| s.menu.saved_tab != Some(s.menu.tab)) else { return };
    // (Never written, and the tab it opens on without it: nothing to write.)
    if s.menu.saved_tab.is_none() && s.menu.tab == FIRST_TAB {
        return;
    }
    s.menu.saved_tab = Some(s.menu.tab);
    write_own(s, TAB_KEY, name);
}

/// What [`input`] does after an action: the menu goes on, or the game is to
/// be started again or ended (made there, with the state's lock let go).
#[derive(PartialEq, Eq)]
enum Next {
    Stay,
    Restart,
    Exit,
}

fn act_on(s: &mut State, act: u32) -> Next {
    let now = Instant::now();
    let mut act = act;
    // C6: F is a second key for the favourite.
    if act & PIN_ALT != 0 {
        act = (act & !PIN_ALT) | PIN;
    }
    // FAVELA (20/12): the keyboard under the search takes them all while it is up.
    if s.menu.keyboard.is_some() && s.menu.tab == SEARCH_TAB {
        s.menu.note = None;
        inicio::act_on_keyboard(s, act);
        return Next::Stay;
    }
    // M-F4: an open list takes the actions first.
    if s.menu.list.is_some() && act & RESTART == 0 && act_on_list(s, act) {
        return Next::Stay;
    }
    s.menu.note = None;
    // 22/12: whatever is pressed, "Sair do jogo" is no longer asked for.
    let leaving = s.menu.exit_until.take().is_some_and(|until| now < until);
    restart_expired(s, now);
    let asked = std::mem::take(&mut s.menu.restart);
    let confirm = std::mem::take(&mut s.menu.restart_confirm);
    let until = s.menu.restart_until.take();
    if act & RESTART != 0 {
        settle_now(s);
        // (Asked once with nothing waiting: F12 again only says it again.)
        s.menu.restart_confirm = confirm;
        s.menu.restart_until = until;
        if restart_press(s, now, asked) {
            save_now(s);
            return Next::Restart;
        }
        return Next::Stay;
    }
    // B17: with nothing waiting for a restart, A or Enter confirms it.
    if asked && confirm && act & CONFIRM != 0 {
        save_now(s);
        return Next::Restart;
    }
    if leaving && act & BACK != 0 {
        return Next::Stay;
    }
    if act == CONFIRM && inicio::on_exit(s) {
        if leaving {
            return Next::Exit;
        }
        s.menu.exit_until = Some(now + QUIT_ARMED);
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
    secoes::before(s, act);
    if act & (PREV_PAGE | NEXT_PAGE) != 0 {
        let to = inicio::tab_beside(s.menu.tab, act & NEXT_PAGE != 0);
        inicio::enter(s, to);
        return;
    }
    // FAVELA (20/12): LT and RT, the groups; the search from anywhere.
    if act & (PREV_GROUP | NEXT_GROUP) != 0 {
        inicio::group_beside(s, act & NEXT_GROUP != 0);
        return;
    }
    if act & SEARCH != 0 {
        inicio::open_search(s);
        return;
    }
    // C6: keys 1 to 9 open the group of their number.
    if let Some(n) = (0..TAB_JUMPS).find(|&n| act & (TAB_JUMP_BASE << n) != 0) {
        inicio::enter_group(s, n);
        return;
    }
    // C6: Home and End.
    if act & (FIRST | LAST) != 0 {
        jump_end(s, act & LAST != 0);
        return;
    }
    let tab = s.menu.tab;
    if is_mods_tab(tab) {
        return act_on_mods(s, act);
    }
    if tab == CONTROL_TAB {
        return act_on_control(s, act);
    }
    if tab == KEYS_TAB {
        return act_on_keys(s, act);
    }
    if tab == SHORTCUTS_TAB {
        return act_on_shortcuts(s, act);
    }
    if tab == MY_PAD_TAB {
        return desenho::act(s, act);
    }
    if tab == ONLINE_TAB || tab == REDE_TAB {
        return act_on_online(s, act);
    }
    if (tab == HOME_TAB && inicio::act_on_home(s, act)) || (tab == SEARCH_TAB && inicio::act_on_search(s, act)) {
        return;
    }
    if act & BACK != 0 {
        s.menu.settle = None;
        if s.menu.edit.take().is_none() {
            close(s);
        }
        return;
    }
    // (The first page and the search go through their lines themselves.)
    if tab != HOME_TAB && tab != SEARCH_TAB {
        let rows = secoes::rows(s, tab);
        if rows.is_empty() {
            return;
        }
        let at = secoes::chosen(&rows, s.menu.cursor[tab]);
        if act & (UP | DOWN) != 0 {
            settle_now(s);
            s.menu.cursor[tab] = secoes::beside(&rows, at, act & DOWN != 0);
            return;
        }
        if rows[at] == secoes::TabRow::Reset {
            if act & (CONFIRM | DEFAULT) != 0 {
                secoes::press(s, secoes::What::Tab(tab), None, Instant::now());
            }
            return;
        }
    }
    // FAVELA (13/12): the preset's row (Imagem): left and right go through the
    // presets shown, set by themselves as an option that remakes the picture
    // is (one apply for going past several); A or Enter sets it now.
    // FAVELA (20/12): the preset's rays (Imagem's second row) are a switch, off and on: left, right and A
    // turn it (the option's own "emulated" is no step of the preset: the engine has no such rays to
    // show any more); default and the rest are the option's, below.
    if preset_row_at(s) == Some(1) && act & (LEFT | RIGHT | CONFIRM) != 0 {
        let Some(o) = option_at(s) else { return };
        if let Some(var) = s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
            s.menu.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[&var]));
            return;
        }
        let word = if super::api::rt_on(s) { "off" } else { "on" };
        let to = s.opts[o].def.choices.iter().position(|c| c.text == word);
        s.menu.edit = None;
        s.menu.settle = None;
        change(s, o, to);
        return;
    }
    // FAVELA (20/12): "my Personalizado" (Imagem's third row): A, left or right put it back.
    if preset_row_at(s) == Some(2) {
        if act & (CONFIRM | LEFT | RIGHT) != 0 {
            restore_mine(s);
        }
        return;
    }
    if on_preset(s) {
        let (stands, n) = preset_place(s);
        if act & (LEFT | RIGHT) != 0 && n > 0 {
            let from = s.menu.edit.unwrap_or(stands.min(n));
            let to = preset_step(from, n, act & RIGHT != 0);
            s.menu.edit = (to != stands).then_some(to);
            s.menu.settle = s.menu.edit.map(|_| Instant::now() + RESET_SETTLE);
        } else if act & CONFIRM != 0 && s.menu.edit.is_some() {
            settle_now(s);
        }
        return;
    }
    let Some(o) = option_at(s) else { return };
    if let Some(var) = s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
        s.menu.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[&var]));
        return;
    }
    if formato::act(s, o, act) {
        return;
    }
    let stands = index(s.opts[o].wanted);
    if act & DEFAULT != 0 {
        s.menu.edit = None;
        s.menu.settle = None;
        let was = s.opts[o].wanted;
        change(s, o, None);
        secoes::after_default(s, o, was, Instant::now());
    } else if act & (LEFT | RIGHT) != 0 {
        let n = s.opts[o].def.choices.len() + 1;
        let step = if act & RIGHT != 0 { 1 } else { n - 1 };
        let mut to = (s.menu.edit.unwrap_or(stands) + step) % n;
        while !secoes::offered(s, o, to) {
            to = (to + step) % n;
        }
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
    } else if act & CONFIRM != 0
        && let Some(list) = list_for(s)
    {
        // M-F4: A on a line of many values opens the list of them all.
        set_list(s, Some(list));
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
    // M-F8: the line after the Mods tab's mods opens the small window; after it, the
    // launcher's mods, only to read ([`instalados`]).
    let extra = if tab == MODS_TAB { 1 + instalados::count(s) } else { 0 };
    let on_extra = extra > 0 && s.menu.cursor[tab] >= list.len();
    let at = if on_extra { s.menu.cursor[tab].min(list.len() + extra - 1) } else { row_at(&list, s.menu.cursor[tab]) };
    if act & (UP | DOWN) != 0 {
        let n = list.len() + extra;
        s.menu.cursor[tab] = if extra == 0 { next_row(&list, at, act & DOWN != 0) } else if act & DOWN != 0 { (at + 1) % n } else { (at + n - 1) % n };
        return;
    }
    if act & DEFAULT != 0 {
        // B06: twice within 3 s, the tab's mods alone; once more within 5 s, undone.
        all_off_press(s, Instant::now());
        return;
    }
    if on_extra {
        if act & CONFIRM != 0 && at == list.len() {
            s.menu.note = Some(window_now_note());
        }
        return;
    }
    if act & CONFIRM != 0 && let Some(values) = list_for(s) {
        // M-F4: A on a mod of many values (a vehicle, a person) opens the list of them.
        set_list(s, Some(values));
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
                let names: Vec<&str> = s.menu.toggled.iter().filter_map(|k| k.strip_prefix("mods.group.")).collect();
                let names = if names.is_empty() { "default".to_owned() } else { names.join(",") };
                write_own(s, GROUPS_KEY, &names);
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
    match online_press(row.acao.as_deref(), act, at, &mut s.menu.quit_until, Instant::now()) {
        OnlineDo::Nothing => return,
        OnlineDo::Ask => {
            s.menu.note = Some(text("online.note.quit_ask").to_owned());
            return;
        }
        OnlineDo::Do => {}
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
    // M-F3, M-F7: the pad's and the menu's own options.
    if let Some(&ControlExtra::Own(k)) = at.checked_sub(CONTROL_ROWS).and_then(|k| extra.get(k)) {
        if act & CONFIRM != 0 && let Some(list) = list_for(s) {
            set_list(s, Some(list));
        } else {
            act_on_own(s, k, act);
        }
        return;
    }
    // 22/12: an invented sentence in the voice chosen.
    if let Some(ControlExtra::ReaderSample) = at.checked_sub(CONTROL_ROWS).and_then(|k| extra.get(k)) {
        if act & CONFIRM != 0 {
            crate::voz::leitor::exemplo();
        }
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
    larp_gpu::menu::set_calm(on);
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
/// M-F6: written [`SAVE_AFTER`] after the last change of a burst, or as
/// the menu closes.
fn write_own(s: &mut State, key: &str, value: &str) {
    s.file.set_in(key, value, file::MENU_SECTION);
    save_later(s, Instant::now());
    println!("settings       menu: {key} = {value}, at once; written to {} in a moment", s.path.display());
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
    let (hold, holds) = (chord::hold_ms(), hold_choices(chord::hold_ms()));
    lines[ROW_HOLD].ladder = Some(grau::plain(holds.len(), holds.iter().position(|&h| h == hold).unwrap_or(holds.len())));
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
            ladder: grau::of_mod(i, crate::mods::picked(i)),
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
            ControlExtra::Own(k) => own_line(s, k),
            ControlExtra::ReaderSample => Line {
                label: text("controle.reader.sample.label").to_owned(),
                value: text("controle.reader.sample.value").to_owned(),
                about: text("controle.reader.sample.about").to_owned(),
                tone: Tone::Now,
                ..Default::default()
            },
            ControlExtra::SteamInput => Line {
                label: text("controle.steam_input.label").to_owned(),
                value: text("controle.steam_input.value").to_owned(),
                about: text("controle.steam_input.about").to_owned(),
                tone: Tone::Later,
                ..Default::default()
            },
        });
    }
    lines
}

/// FAVELA (13/12, the test run's `menu-em:`): the menu open on mod `i`'s
/// line, in its tab (its group opened if folded), as the player would leave
/// it after moving there. False without a menu or a line for it.
pub fn point_at_mod(i: usize) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return false };
    if !aim_at_mod(s, i) {
        return false;
    }
    s.menu.open = true;
    s.menu.swallow = None;
    inicio::opened(s, true);
    show(s);
    true
}

/// The cursor put on mod `i`'s line, in its tab (its group opened if folded).
fn aim_at_mod(s: &mut State, i: usize) -> bool {
    use crate::mods::Row;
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
    s.menu.tab = tab;
    s.menu.cursor[tab] = at;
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
    let i = match rows.get(at).filter(|_| s.menu.cursor[s.menu.tab] < rows.len()) {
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
                ladder: grau::of_mod(i, crate::mods::picked(i)),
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
        .collect::<Vec<Line>>();
    let mut lines = lines;
    // M-F8: the Mods tab's last line opens the small window.
    let cursor = s.menu.cursor[s.menu.tab];
    if s.menu.tab == MODS_TAB {
        lines.push(window_now_line());
        lines.extend(instalados::lines(s));
        let last = lines.len() - 1;
        return (lines, cursor.min(last));
    }
    (lines, crate::mods::row_at(&list, cursor))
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

/// 22/12: "Sair do jogo" confirmed: the same safe end as the window's close
/// (`lifecycle::end_title`: a save being written is waited for; none is
/// asked for). Returns at once. Called with the state's lock let go.
fn leave() {
    println!("settings       menu: the player leaves the game, after the title's saves");
    crate::modules::lifecycle::end_title("exit chosen in the F10 menu", Box::new(|| {}));
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start. Another
/// console takes the graphics preset along (`api::follow_console_in`), in
/// the same writing.
fn change(s: &mut State, o: usize, to: Pick) {
    if s.opts[o].def.target == Target::ScreenShape {
        return formato::choose(s, to);
    }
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
    // M-F6: an option that waits for a restart (or a console, which takes the
    // preset along) is written at once; the others with the burst they are in.
    let saved = if matches!(s.opts[o].when(s.live), When::Start(_)) || def.target == Target::Console || def.target == Target::Language {
        s.menu.save_at = None;
        match super::write_file(s) {
            Ok(()) => format!("written to {}", s.path.display()),
            Err(e) => format!("not written to {} ({e})", s.path.display()),
        }
    } else {
        save_later(s, Instant::now());
        format!("written to {} in a moment", s.path.display())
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
        s.menu.restart_until = None;
        s.menu.restart_confirm = false;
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
/// B38: and the language, when it is not the one the game started with
/// (the menu speaks it at once; the game's own texts at the next start).
fn waiting(s: &State) -> usize {
    s.opts
        .iter()
        .filter(|o| o.env.is_none() && o.wanted != o.running && matches!(o.when(s.live), When::Start(_)))
        .count()
        + usize::from(language_waits(s))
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
        "frame_generation_backend" | "dlss5" | "reflex" | "reflex_sleep_limit" | "frame_warp" | "ray_reconstruction" => Some(Mark::Nvidia),
        "anti_lag" | "anti_lag_max_fps" | "exp_sharpener_cas" => Some(Mark::Amd),
        "console" => Some(Mark::Xbox),
        "display_mode" | "resolution" | "screen_shape" | "hud_placement" | "sync_interval" => Some(Mark::Pc),
        _ => None,
    }
}

/// FAVELA (13/12): the marks of whose the options of tab `at` are: NVIDIA,
/// AMD and (14/12) Intel on DLSS, FSR e XeSS; the DualSense and the Xbox pad on Controle; the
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
        ladder: grau::setting(opt, shown),
        ..Default::default()
    };
    if let (Some((text, _)), Some(var)) = (&opt.env, opt.def.env) {
        line.value = super::display_choice(opt.def.target, text);
        line.seal = larp_core::i18n::format("menu.effect.env", &[&var, text]);
        line.tone = Tone::Fixed;
        secoes::finish(s, o, &mut line);
        return line;
    }
    let when = opt.when(s.live);
    line.status = if opt.def.target == Target::Language && language_waits(s) {
        // B38: the menu changed at once; the game's own texts at the next start.
        larp_core::i18n::text("menu.status.language_restart").to_owned()
    } else if s.manager.is_none() && opt.def.target.in_block() {
        larp_core::i18n::text("menu.status.no_hooks").to_owned()
    } else if opt.wanted != opt.running && matches!(when, When::Start(_)) {
        larp_core::i18n::format("menu.status.this_run", &[&opt.display_text(opt.running)])
    } else {
        super::status_of(opt)
    };
    // FAVELA (20/12): what the engine holds below what is asked, said on the option itself.
    if let Some(level) = shown.and_then(|i| held_level(opt.def.key, opt.def.choices[i].text)) {
        let held = larp_core::i18n::format("menu.preset.held_here", &[&step_word(level)]);
        line.status = if line.status.is_empty() { held } else { format!("{}  {held}", line.status) };
    }
    formato::dress(s, o, &mut line);
    line.tone = when_text(when).1;
    line.seal = file::when_localized(when);
    if opt.def.page == Page::Untested {
        line.seal = format!("{}  ({})", line.seal, larp_core::i18n::text("menu.seal.untested"));
    }
    secoes::finish(s, o, &mut line);
    line
}

/// The lines of the tab shown, and the chosen one.
fn lines_of(s: &State) -> (Vec<Line>, usize) {
    let tab = s.menu.tab;
    let mods = is_mods_tab(tab);
    let control = tab == CONTROL_TAB;
    let online = tab == ONLINE_TAB || tab == REDE_TAB;
    if mods {
        mod_lines(s)
    } else if online {
        online_lines(s)
    } else if tab == HOME_TAB || tab == SEARCH_TAB {
        let lines = if tab == HOME_TAB { inicio::home_lines(s) } else { inicio::search_lines(s) };
        let at = s.menu.cursor[tab].min(lines.len().saturating_sub(1));
        (lines, at)
    } else {
        let lines: Vec<Line> = if control {
            control_lines(s)
        } else if tab == KEYS_TAB {
            keys_lines(s)
        } else if tab == SHORTCUTS_TAB {
            shortcut_lines(&own_index("mark_key").map(|k| s.menu.own_text(k)).unwrap_or_default())
        } else if tab == MY_PAD_TAB {
            desenho::lines(s)
        } else {
            return secoes::lines(s, tab);
        };
        let at = s.menu.cursor[tab].min(lines.len().saturating_sub(1));
        (lines, at)
    }
}

/// The screen for the menu as it stands, shown from the next present.
fn show(s: &State) {
    menu::show(screen_of(s));
}

/// What the footer says over the hints, if anything (`online`: in a session
/// with other players).
fn note_of(s: &State, online: bool) -> Option<(String, Tone)> {
    use larp_core::i18n::{format, text};
    if s.menu.exit_until.is_some() {
        return Some((text("home.exit.ask").to_owned(), Tone::Later));
    }
    // FAVELA: in an online session the footer says the ping to the server (coloured) and where it is, when nothing else is to be said.
    if s.menu.note.is_none() && !s.menu.restart && s.menu.capture.is_none() && s.menu.edit.is_none() && waiting(s) == 0 && online {
        Some(crate::online::rodape(&crate::online::estado(), &t_owned, &f_owned))
    } else if let Some(note) = &s.menu.note {
        Some((note.clone(), if s.menu.restart { Tone::Later } else { Tone::Fixed }))
    } else if s.menu.restart && s.menu.restart_confirm {
        // B17: nothing waits for a restart: A or Enter confirms it.
        Some((text("menu.note.restart_nothing").to_owned(), Tone::Later))
    } else if s.menu.restart {
        Some((text("menu.note.restart_ask").to_owned(), Tone::Later))
    } else if s.menu.capture.is_some() {
        Some((text("controle.note.listening").to_owned(), Tone::Value))
    } else if s.menu.edit.is_some() {
        Some((text("menu.note.unchosen").to_owned(), Tone::Value))
    } else {
        match waiting(s) {
            _ if s.menu.tab == MY_PAD_TAB => desenho::note(s),
            0 => None,
            n => Some((format("menu.note.restart_pending", &[&n]), Tone::Later)),
        }
    }
}

/// The screen for the menu as it stands.
fn screen_of(s: &State) -> Screen {
    use larp_core::i18n::text;
    let tab = s.menu.tab;
    let mods = is_mods_tab(tab);
    let control = tab == CONTROL_TAB;
    let online = tab == ONLINE_TAB || tab == REDE_TAB;
    let (mut lines, at) = lines_of(s);
    let device = hint_device();
    // C13 (F10 art, B4): the hints in pieces, with the buttons of the device used last.
    let hints: &[(Press, &str)] = if s.menu.list.is_some() {
        &HINTS_LIST
    } else if tab == SEARCH_TAB && s.menu.keyboard.is_some() {
        &HINTS_KEYBOARD
    } else if tab == SEARCH_TAB && s.menu.edit.is_none() {
        &HINTS_SEARCH
    } else if tab == HOME_TAB && s.menu.edit.is_none() {
        &HINTS_HOME
    } else if mods {
        &HINTS_MODS
    } else if online {
        &HINTS_ONLINE
    } else if control || tab == KEYS_TAB {
        &HINTS_CONTROLE
    } else if tab == SHORTCUTS_TAB {
        &HINTS_SHORTCUTS
    } else if tab == MY_PAD_TAB {
        &HINTS_MY_PAD
    } else if s.menu.edit.is_some() {
        &HINTS_EDIT
    } else {
        &HINTS_BROWSE
    };
    let note = note_of(s, crate::online::ativo());
    // B05, M-F1: the buttons a text names, as the device used last has them.
    let note = note.map(|(t, tone)| (with_buttons(&t, device), tone));
    for line in &mut lines {
        for t in [&mut line.label, &mut line.value, &mut line.about, &mut line.status] {
            if t.contains('{') {
                *t = with_buttons(t, device);
            }
        }
    }
    let (ui_scale, ui_opacity) = s.menu.scale_opacity();
    let dropdown = s.menu.list.clone().map(|mut l| l.screen(Instant::now()));
    Screen {
        // (M-F5: FAVELA's version is drawn after the logo, `larp_gpu::menu::look`.)
        title: text("menu.title").to_owned(),
        tabs: TABS.iter().enumerate().map(|(at, &(name, icon))| Tab { name: text(name).to_owned(), icon, marks: tab_marks(at).to_vec() })
            .chain(ONLINE_TABS.iter().filter(|_| crate::online::ativo()).map(|&(name, icon)| Tab { name: text(name).to_owned(), icon, marks: Vec::new() }))
            .collect(),
        tab,
        lines,
        at,
        note,
        hints: with_buttons(
            &format!(
                "{}    {}",
                text(if mods {
                    "menu.hints.mods"
                } else if online {
                    "menu.hints.online"
                } else if control || tab == KEYS_TAB || tab == SHORTCUTS_TAB || tab == MY_PAD_TAB {
                    "menu.hints.controle"
                } else if s.menu.edit.is_some() {
                    "menu.hints.edit"
                } else {
                    "menu.hints.browse"
                }),
                open_hint()
            ),
            device,
        ),
        dropdown,
        ui_scale,
        ui_opacity,
        hover: s.menu.pointer.hover,
        pressed: s.menu.pointer.shown_pressed(),
        hint_parts: hint_parts(hints, device, chord::chord()),
        calm: s.menu.calm,
        groups: inicio::screen_groups(),
        group_keys: inicio::group_keys(device),
        live: s.menu.live.clone(),
        keyboard: inicio::screen_keyboard(s),
        drawing: desenho::drawing(s),
        side: fotos::side(s),
        ..Default::default()
    }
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
    /// LT and RT, the numbers.
    Groups,
    /// The left stick's click, Ctrl+F.
    Search,
    /// X on the keyboard of the search, Backspace.
    Erase,
    /// Y there.
    Space,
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
        (Press::Groups, Keyboard) => vec![key("1"), key("6")],
        (Press::Groups, Xbox) => pics(&[Pic::PadLt, Pic::PadRt]),
        (Press::Groups, PlayStation) => pics(&[Pic::PsL2, Pic::PsR2]),
        (Press::Search, Keyboard) => vec![key("Ctrl"), key("F")],
        (Press::Search, _) => pics(&[Pic::PadAnalogicoL3]),
        (Press::Erase, Keyboard) => vec![key("Backspace")],
        (Press::Erase, Xbox) => pics(&[Pic::PadX]),
        (Press::Erase, PlayStation) => pics(&[Pic::PsQuadrado]),
        (Press::Space, Keyboard) => vec![key("Space")],
        (Press::Space, Xbox) => pics(&[Pic::PadY]),
        (Press::Space, PlayStation) => pics(&[Pic::PsTriangulo]),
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
const HINTS_BROWSE: [(Press, &str); 7] = [
    (Press::Move, "menu.hint.move"),
    (Press::Change, "menu.hint.change"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Default, "menu.hint.default"),
    (Press::Search, "menu.hint.search"),
    (Press::Restart, "menu.hint.restart"),
    (Press::Back, "menu.hint.close"),
];
/// FAVELA (20/12): the first page, the search and its keyboard.
const HINTS_HOME: [(Press, &str); 7] = [
    (Press::Move, "menu.hint.move"),
    (Press::Change, "menu.hint.change"),
    (Press::Confirm, "menu.hint.go"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Default, "menu.hint.default"),
    (Press::Search, "menu.hint.search"),
    (Press::Back, "menu.hint.close"),
];
const HINTS_SEARCH: [(Press, &str); 6] = [
    (Press::Move, "menu.hint.move"),
    (Press::Change, "menu.hint.change"),
    (Press::Confirm, "menu.hint.go"),
    (Press::Default, "menu.hint.default"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Back, "menu.hint.back"),
];
const HINTS_KEYBOARD: [(Press, &str); 5] = [
    (Press::Move, "menu.hint.move"),
    (Press::Confirm, "menu.hint.write"),
    (Press::Erase, "keyboard.erase"),
    (Press::Space, "keyboard.space"),
    (Press::Back, "menu.hint.close_keyboard"),
];
const HINTS_EDIT: [(Press, &str); 3] = [(Press::Change, "menu.hint.choose"), (Press::Confirm, "menu.hint.apply"), (Press::Back, "menu.hint.undo")];
/// B17: the mods' hints say the restart too (F12 or Y work on every tab).
const HINTS_MODS: [(Press, &str); 7] = [
    (Press::Move, "menu.hint.move"),
    (Press::Confirm, "menu.hint.switch"),
    (Press::Pin, "menu.hint.pin"),
    (Press::Default, "menu.hint.all_off"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Restart, "menu.hint.restart"),
    (Press::Back, "menu.hint.close"),
];
/// M-F4: an open list.
const HINTS_LIST: [(Press, &str); 4] =
    [(Press::Move, "menu.hint.move"), (Press::Tabs, "menu.hint.page"), (Press::Confirm, "menu.hint.apply"), (Press::Back, "menu.hint.close_list")];
/// M-F5: the shortcuts page.
const HINTS_SHORTCUTS: [(Press, &str); 3] = [(Press::Move, "menu.hint.move"), (Press::Tabs, "menu.hint.tab"), (Press::Back, "menu.hint.close")];
const HINTS_CONTROLE: [(Press, &str); 6] = [
    (Press::Move, "menu.hint.move"),
    (Press::Change, "menu.hint.change_now"),
    (Press::Confirm, "menu.hint.record"),
    (Press::Default, "menu.hint.reset"),
    (Press::Tabs, "menu.hint.tab"),
    (Press::Back, "menu.hint.close"),
];
/// 22/12: the drawn pad's tab.
const HINTS_MY_PAD: [(Press, &str); 6] = [
    (Press::Move, "menu.hint.move"),
    (Press::Change, "my_pad.hint.change"),
    (Press::Confirm, "my_pad.hint.choose"),
    (Press::Default, "menu.hint.default"),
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
    /// M-F3, M-F7: one of the menu's own options ([`OWN`]).
    Own(usize),
    /// 22/12: "Ouvir exemplo" of the subtitles read aloud.
    ReaderSample,
    /// M-C6: Steam Input stands between the pad and the game.
    SteamInput,
}

/// M-F3: then the pad's own options (the DualSense's, its speaker's, the
/// PS button's and the labels'), set before a pad is there too.
fn control_extra() -> Vec<ControlExtra> {
    use crate::modules::gameinput::sdl::{PadFamily, pads_info, steam_virtual};
    let mut rows = vec![ControlExtra::Heading("controle.interface"), ControlExtra::ReduceMotion];
    rows.extend(own_rows(OwnPlace::Interface).into_iter().map(ControlExtra::Own));
    // (22/12: where the game's sound goes, and its speakers.)
    rows.push(ControlExtra::Heading("controle.sound"));
    rows.extend(own_rows(OwnPlace::Sound).into_iter().map(ControlExtra::Own));
    // (22/12: the subtitles read aloud, for who cannot read them while playing.)
    let reader = own_rows(OwnPlace::Reader);
    if !reader.is_empty() {
        rows.push(ControlExtra::Heading("controle.reader"));
        rows.extend(reader.into_iter().map(ControlExtra::Own));
        rows.push(ControlExtra::ReaderSample);
    }
    let pads = pads_info();
    if !pads.is_empty() {
        rows.push(ControlExtra::Heading("controle.pads"));
        let speaker = pads.iter().any(|p| matches!(p.family, PadFamily::DualSense | PadFamily::DualSenseEdge));
        rows.extend(pads.into_iter().map(ControlExtra::Pad));
        if speaker {
            rows.push(ControlExtra::Speaker);
        }
    }
    if steam_virtual() {
        rows.push(ControlExtra::SteamInput);
    }
    rows.push(ControlExtra::Heading("controle.pad_options"));
    rows.extend(own_rows(OwnPlace::Pad).into_iter().map(ControlExtra::Own));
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

/// B17 (F10 input plan): how long a restart asked for once is kept.
const RESTART_KEPT: Duration = Duration::from_secs(4);
/// B06: how long "Desligar tudo" asked for once waits for its second press,
/// and how long, once done, Delete again undoes it.
const ALL_OFF_ARMED: Duration = Duration::from_secs(3);
const ALL_OFF_UNDO: Duration = Duration::from_secs(5);
/// B07: how long the Online tab's "Sair" (and the first page's "Sair do
/// jogo") asked for once waits for the second press.
const QUIT_ARMED: Duration = Duration::from_secs(3);
/// M-F6: the file is written this long after the last change of a burst.
const SAVE_AFTER: Duration = Duration::from_millis(400);
/// M-F4: how many items of an open list are shown, how far PgUp and PgDn
/// go, and from how many values A opens the list (fewer: A as before).
const LIST_SHOWN: usize = 8;
const LIST_PAGE: usize = 10;
const LIST_FROM: usize = 9;
/// M-F4: a direction held repeats this often after [`REPEAT_FASTER_AFTER`].
const REPEAT_FASTER: Duration = Duration::from_millis(30);
const REPEAT_FASTER_AFTER: Duration = Duration::from_secs(1);

/// B06: where "Desligar tudo" stands on a tab of mods.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum AllOff {
    #[default]
    Idle,
    /// Asked once on tab `tab`; a second Delete before `until` does it.
    Armed { tab: usize, until: Instant },
    /// Done on tab `tab`: these mods were on; Delete before `until` turns them on again.
    Done { tab: usize, until: Instant, places: Vec<usize> },
}

/// M-F4: what an open list sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListOf {
    /// An option of the file's, by its place in the state's.
    Setting(usize),
    /// A mod that picks a value, by its place in `crate::mods::MODS`.
    Mod(usize),
    /// One of the menu's own options ([`OWN`]).
    Own(usize),
    /// 22/12: what the drawn pad's tab asks ([`desenho`]).
    MyPad,
}

/// M-F4: the list of every value of the chosen line, open over it.
#[derive(Debug, Clone, PartialEq)]
struct ValueList {
    of: ListOf,
    items: Vec<String>,
    chosen: usize,
    first: usize,
    prefix: TypedPrefix,
}

impl ValueList {
    fn new(of: ListOf, items: Vec<String>, chosen: usize) -> ValueList {
        let mut list = ValueList { of, items, chosen: 0, first: 0, prefix: TypedPrefix::default() };
        list.go(chosen);
        list
    }

    /// The item `to` chosen (kept in the list), shown with the items around it.
    fn go(&mut self, to: usize) {
        let n = self.items.len();
        self.chosen = to.min(n.saturating_sub(1));
        if self.chosen < self.first {
            self.first = self.chosen;
        } else if self.chosen >= self.first + LIST_SHOWN {
            self.first = self.chosen + 1 - LIST_SHOWN;
        }
        self.first = self.first.min(n.saturating_sub(LIST_SHOWN));
    }

    /// One action on the open list: up and down one item, PgUp and PgDn
    /// ten, Home and End to the ends. True if it was one of those.
    fn act(&mut self, act: u32) -> bool {
        let at = self.chosen;
        let to = if act & FIRST != 0 {
            0
        } else if act & LAST != 0 {
            usize::MAX
        } else if act & PREV_PAGE != 0 {
            at.saturating_sub(LIST_PAGE)
        } else if act & NEXT_PAGE != 0 {
            at + LIST_PAGE
        } else if act & UP != 0 {
            at.saturating_sub(1)
        } else if act & DOWN != 0 {
            at + 1
        } else {
            return false;
        };
        self.go(to);
        true
    }

    /// A letter typed over the list at `now`: the first item the letters
    /// typed so far begin is chosen.
    fn typed(&mut self, c: char, now: Instant) {
        if let Some(at) = self.prefix.push(c, now, &self.items) {
            self.go(at);
        }
    }

    fn screen(&mut self, now: Instant) -> menu::Dropdown {
        menu::Dropdown { items: self.items.clone(), chosen: self.chosen, first: self.first, prefix: self.prefix.text(now).to_owned() }
    }
}

/// M-F4: the list is open (the hub queues the letters typed meanwhile,
/// contract C3: [`text_capture`]).
static LIST_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// C3 (F10 input plan): whether the F10 menu takes the letters typed now
/// (`lifecycle::typed_take`): while a list of values is open.
pub fn text_capture() -> bool {
    LIST_OPEN.load(std::sync::atomic::Ordering::Relaxed) || searching()
}

fn set_list(s: &mut State, list: Option<ValueList>) {
    LIST_OPEN.store(list.is_some(), std::sync::atomic::Ordering::Relaxed);
    if list.is_none() && s.menu.list.is_some() {
        s.menu.pointer.swallow();
    }
    s.menu.list = list;
}

/// M-F4: the list of the chosen line's values, if A opens one there (a
/// line of at least [`LIST_FROM`] values that is not locked).
fn list_for(s: &State) -> Option<ValueList> {
    let tab = s.menu.tab;
    if is_mods_tab(tab) {
        use crate::mods::{Kind, MODS, Row, row_at};
        let rows = s.menu.mod_rows(tab == EXTREME_TAB);
        if s.menu.cursor[tab] >= rows.len() {
            return None;
        }
        let Some(&Row::Mod(i)) = rows.get(row_at(&rows, s.menu.cursor[tab])) else { return None };
        if MODS[i].kind != Kind::Pick || crate::mods::not_yet(i) || window_setting(MODS[i].key).is_some() {
            return None;
        }
        let picked: Vec<usize> = (0..MODS.len()).map(crate::mods::picked).collect();
        let n = crate::mods::choice_count(i, &picked);
        if n < LIST_FROM {
            return None;
        }
        let items = (0..n).map(|c| crate::mods::choice_text(i, c, &picked)).collect();
        return Some(ValueList::new(ListOf::Mod(i), items, crate::mods::choice_at(i, &picked)));
    }
    if tab == KEYS_TAB {
        let k = *own_rows(OwnPlace::Keys).get(s.menu.cursor[tab])?;
        return own_list(s, k);
    }
    if tab == CONTROL_TAB {
        let at = s.menu.cursor[tab];
        let Some(ControlExtra::Own(k)) = at.checked_sub(CONTROL_ROWS).and_then(|k| control_extra().get(k).cloned()) else { return None };
        return own_list(s, k);
    }
    if tab < FIRST_SETTINGS_TAB && tab != MECHANICS_TAB {
        return None;
    }
    let o = option_at(s)?;
    let opt = &s.opts[o];
    if opt.env.is_some() || opt.def.choices.len() + 1 < LIST_FROM {
        return None;
    }
    let items = (0..=opt.def.choices.len()).map(|i| opt.display_text(pick(i))).collect();
    Some(ValueList::new(ListOf::Setting(o), items, index(s.menu.edit.map_or(opt.wanted, pick))))
}

fn own_list(s: &State, k: usize) -> Option<ValueList> {
    let o = &OWN[k];
    if own_len(o) < LIST_FROM {
        return None;
    }
    let items = o.words.iter().take(own_len(o)).map(|w| own_word_text(o, w)).collect();
    Some(ValueList::new(ListOf::Own(k), items, s.menu.own_at(k)))
}

/// M-F4: the actions while a list is open: it moves; A sets the item
/// chosen (and, on a mod that does something with it, does it); B, or a
/// tab, closes it. True if the list took the action.
fn act_on_list(s: &mut State, act: u32) -> bool {
    let Some(list) = s.menu.list.as_mut() else { return false };
    if list.act(act) {
        return true;
    }
    if act & CONFIRM != 0 {
        let (of, at) = (list.of, list.chosen);
        set_list(s, None);
        list_set(s, of, at);
        return true;
    }
    if act & (BACK | TOGGLE) != 0 || act & !(LEFT | RIGHT) != 0 {
        set_list(s, None);
        return act & BACK != 0;
    }
    // (Left and right do nothing in a list.)
    true
}

/// M-F4: item `at` of a list of `of` set.
fn list_set(s: &mut State, of: ListOf, at: usize) {
    match of {
        ListOf::Setting(o) => {
            s.menu.edit = None;
            s.menu.settle = None;
            change(s, o, pick(at));
        }
        ListOf::Own(k) => own_set_at(s, k, at),
        ListOf::MyPad => desenho::list_set(s, at),
        ListOf::Mod(i) => {
            crate::mods::choose(i, at);
            if !crate::mods::MODS[i].choices.only_chooses() {
                match crate::mods::press(i) {
                    Err(why) => s.menu.note = Some(larp_core::i18n::text(mod_state_text(why)).to_owned()),
                    Ok(crate::mods::Pressed::Order(crate::mods::Order::Pick(..))) => {
                        s.menu.note = Some(larp_core::i18n::text(if crate::mods::MODS[i].key == "become" { "mods.note.become" } else { "mods.note.done" }).to_owned());
                    }
                    Ok(_) => {}
                }
            }
        }
    }
}

/// M-F3, M-F7: where one of the menu's own options is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnPlace {
    /// The "Teclado e mouse" tab.
    Keys,
    /// The Controle tab, under the DualSense's heading.
    Pad,
    /// The Controle tab, under "Interface".
    Interface,
    /// 22/12: the Controle tab, under "Som do jogo".
    Sound,
    /// 22/12: the Controle tab, under "Ler as legendas em voz alta".
    Reader,
}

/// How an own option's words are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    /// `on` and `off` as the menu's words, the others as `own.<key>.<word>`.
    Words,
    /// "50 %".
    Percent,
    /// "1.5x".
    Times,
    /// A colour: its name for one of the words, else `RRGGBB`.
    Colour,
}

/// M-F3, M-F7: one of the menu's own options, kept in the settings file's
/// menu section under `key` (the file's word for each choice in `words`),
/// set live through its module (contract C9) at once, at the start and when
/// the launcher changes the file. Chosen, it wins over its variable; `env`
/// says the word that variable makes the default.
struct OwnOpt {
    key: &'static str,
    words: &'static [&'static str],
    default: usize,
    env: Option<fn() -> Option<String>>,
    /// What the file may say besides `words`.
    free: Free,
    place: OwnPlace,
    unit: Unit,
    /// `None`: none chosen.
    apply: fn(Option<&str>),
}

/// The values of an own option that are none of its words.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Free {
    No,
    /// A number from the first to the second.
    Range(f32, f32),
    /// `RRGGBB`.
    Colour,
    /// 22/12: a playback device's id, or a part of its name.
    Device,
}

/// The variable `name`, if set to something.
fn env_text(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The word of a switch from its variable: `on` unless `off` says so.
fn env_switch(name: &str, on: fn(&str) -> bool) -> Option<String> {
    env_text(name).map(|v| if on(&v) { "on" } else { "off" }.to_owned())
}

const OFF_ON: &[&str] = &["off", "on"];
const PERCENTS: &[&str] = &["0", "25", "50", "75", "100"];
const TENTHS: &[&str] = &["0", "10", "20", "30", "40", "50", "60", "70", "80", "90", "100"];

/// A stick's dead zone: the title's own, or percents of the way.
const DEAD_ZONES: &[&str] = &["game", "0", "5", "10", "15", "20", "25", "30", "40"];

/// A dead zone's percent; `None` for the title's own.
fn word_dead(word: &str) -> Option<u8> {
    word.parse::<f32>().ok().map(|n| n.round().clamp(0.0, 50.0) as u8)
}

fn word_on(word: &str) -> bool {
    word == "on"
}

fn word_number(word: &str) -> f32 {
    word.parse().unwrap_or(1.0)
}

fn word_pct(word: &str) -> u8 {
    word_number(word).round().clamp(0.0, 100.0) as u8
}

/// A colour as the file has it, `RRGGBB`.
fn word_colour(word: &str) -> Option<[u8; 3]> {
    let n = u32::from_str_radix(word, 16).ok().filter(|_| word.len() == 6)?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// M-F3, M-F7 (and M-K1, M-K8, M-C1, M-C2, M-C7, M-S1, M-S3 through C9):
/// the menu's own options, in the order of their lines.
const OWN: [OwnOpt; 40] = {
    use crate::voz::leitor;
    use crate::modules::gameinput::{chord, haptics::live as speaker, mnk::live as mnk, pad_feel, playstation::live as ds, sdl};
    use larp_game::prompts::{StyleChoice, set_style};
    use {Free::{Colour, No, Range}, OwnPlace::{Interface, Keys, Pad, Reader, Sound}, Unit::{Percent, Times, Words}};
    const fn opt(key: &'static str, words: &'static [&'static str], default: usize, place: OwnPlace, apply: fn(Option<&str>)) -> OwnOpt {
        OwnOpt { key, words, default, env: None, free: No, place, unit: Words, apply }
    }
    [
        OwnOpt {
            unit: Times,
            free: Range(0.05, 10.0),
            env: Some(|| {
                let raw: f32 = env_text("LARP_MOUSE_SENS")?.parse().ok()?;
                Some(number_text(crate::modules::gameinput::mnk::sens_from_env(raw) / crate::modules::gameinput::mnk::sens_from_env(1.0)))
            }),
            ..opt("mnk_sensitivity", &["0.25", "0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "2.5", "3.0"], 3, Keys, |w| mnk::set_sensitivity(w.map(word_number)))
        },
        OwnOpt { unit: Times, free: Range(0.1, 5.0), ..opt("mnk_aim_mult", &["0.5", "0.75", "1.0", "1.25", "1.5"], 2, Keys, |w| mnk::set_aim_mult(w.map_or(1.0, word_number))) },
        OwnOpt { env: Some(|| env_switch("LARP_MOUSE_INVERT_Y", |v| v == "1")), ..opt("mnk_invert_y", OFF_ON, 0, Keys, |w| mnk::set_invert_y(w.map(word_on))) },
        OwnOpt { env: Some(|| env_switch("LARP_WHEEL_SCROLL_INVERT", |v| v == "1")), ..opt("mnk_invert_wheel", OFF_ON, 0, Keys, |w| mnk::set_invert_wheel(w.map(word_on))) },
        OwnOpt { env: Some(|| env_switch("LARP_LMB_MELEE", |v| v != "0")), ..opt("mnk_lmb_melee", OFF_ON, 1, Keys, |w| mnk::set_lmb_melee(w.map(word_on))) },
        opt("mnk_ignore_with_pad", OFF_ON, 0, Keys, |w| mnk::set_ignore_with_pad(w.is_some_and(word_on))),
        opt("mnk_walk", &["hold", "toggle"], 0, Keys, |w| mnk::set_walk_toggle(w == Some("toggle"))),
        opt("mnk_steer_ramp", OFF_ON, 0, Keys, |w| mnk::set_steer_ramp(w.is_some_and(word_on))),
        // (20/12: running by itself, the sticks' feel and where the pads are read from.)
        opt("mnk_auto_sprint", OFF_ON, 0, Keys, |w| mnk::set_auto_sprint(w.is_some_and(word_on))),
        // (`auto`: as `LARP_PROMPTS` says, else by the device in use.)
        opt("prompts_style", &["auto", "xbox", "playstation", "keyboard"], 0, Keys, |w| {
            set_style(match w {
                Some("xbox") => StyleChoice::Xbox,
                Some("playstation") => StyleChoice::PlayStation,
                Some("keyboard") => StyleChoice::Keyboard,
                _ => StyleChoice::Auto,
            })
        }),
        // (Where the calls are heard: the owner's order of 19/12.)
        OwnOpt {
            env: Some(|| {
                let on = |name: &str| env_text(name).is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
                (on("LARP_DS_SPEAKER") || on("LARP_DS_BT_SPEAKER")).then(|| "both".to_owned())
            }),
            ..opt("ds_audio_route", &["pad", "pc", "both", "off"], 1, Pad, |w| {
                speaker::set_route(match w {
                    Some("pad") => Some(speaker::Route::Pad),
                    Some("pc") => Some(speaker::Route::Pc),
                    Some("both") => Some(speaker::Route::Both),
                    Some("off") => Some(speaker::Route::Off),
                    _ => None,
                })
            })
        },
        opt("ds_audio_content", &["calls", "calls_radio"], 1, Pad, |w| speaker::set_radio(w != Some("calls"))),
        OwnOpt {
            unit: Percent,
            free: Range(0.0, 100.0),
            env: Some(|| env_text("LARP_DS_SPEAKER_VOLUME")),
            ..opt("ds_speaker_volume", TENTHS, 10, Pad, |w| speaker::set_volume(w.map(word_pct)))
        },
        OwnOpt {
            env: Some(|| env_text("LARP_DS_LIGHTBAR").map(|_| "fixed".to_owned())),
            ..opt("ds_lightbar", &["game", "fixed", "off"], 0, Pad, |w| {
                ds::set_light_mode(match w {
                    Some("game") => Some(ds::LightMode::Game),
                    Some("fixed") => Some(ds::LightMode::Fixed),
                    Some("off") => Some(ds::LightMode::Off),
                    _ => None,
                })
            })
        },
        OwnOpt {
            unit: Unit::Colour,
            free: Colour,
            env: Some(|| {
                let [r, g, b] = crate::modules::gameinput::playstation::parse_lightbar_color(&env_text("LARP_DS_LIGHTBAR")?)?;
                Some(format!("{r:02X}{g:02X}{b:02X}"))
            }),
            ..opt("ds_lightbar_color", &["0040FF", "00C8FF", "00C828", "FFD000", "FF6000", "FF0000", "FF30D9", "9600FF", "FFFFFF"], 0, Pad, |w| {
                ds::set_light_colour(w.and_then(word_colour))
            })
        },
        OwnOpt { unit: Percent, free: Range(0.0, 100.0), ..opt("ds_lightbar_brightness", TENTHS, 10, Pad, |w| ds::set_light_brightness(w.map_or(100, word_pct))) },
        OwnOpt { env: Some(|| env_switch("LARP_DS_POLICE", |v| !matches!(v, "0" | "off"))), ..opt("ds_police", OFF_ON, 1, Pad, |w| ds::set_police(w.map(word_on))) },
        OwnOpt { env: Some(|| env_switch("LARP_DS_TRIGGERS", |v| matches!(v, "1" | "2" | "3"))), ..opt("ds_triggers", OFF_ON, 0, Pad, |w| ds::set_triggers(w.map(word_on))) },
        OwnOpt { unit: Percent, free: Range(25.0, 100.0), ..opt("ds_trigger_strength", &["25", "50", "75", "100"], 3, Pad, |w| ds::set_trigger_strength(w.map_or(100, word_pct).max(25))) },
        OwnOpt { unit: Percent, free: Range(0.0, 100.0), ..opt("ds_rumble", PERCENTS, 4, Pad, |w| ds::set_rumble_pct(w.map_or(100, word_pct))) },
        OwnOpt { unit: Percent, free: Range(0.0, 50.0), ..opt("pad_dead_left", DEAD_ZONES, 0, Pad, |w| pad_feel::set_dead_left(w.and_then(word_dead))) },
        OwnOpt { unit: Percent, free: Range(0.0, 50.0), ..opt("pad_dead_right", DEAD_ZONES, 0, Pad, |w| pad_feel::set_dead_right(w.and_then(word_dead))) },
        OwnOpt {
            unit: Times,
            free: Range(0.25, 3.0),
            ..opt("pad_look_sens", &["0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "3.0"], 2, Pad, |w| pad_feel::set_look(w.map_or(1.0, word_number)))
        },
        opt("pad_look_curve", &["linear", "smooth", "precise"], 0, Pad, |w| {
            pad_feel::set_curve(match w {
                Some("smooth") => pad_feel::Curve::Smooth,
                Some("precise") => pad_feel::Curve::Precise,
                _ => pad_feel::Curve::Linear,
            })
        }),
        opt("pad_invert_y", OFF_ON, 0, Pad, |w| pad_feel::set_invert_y(w.is_some_and(word_on))),
        opt("pad_source", &["auto", "native"], 0, Pad, |w| pad_feel::set_native_source(w == Some("native"))),
        opt("pad_guide_hold", OFF_ON, 0, Pad, |w| chord::guide_hold_enabled(w.is_some_and(word_on))),
        opt("pad_label_swap", OFF_ON, 0, Pad, |w| sdl::set_label_swap(w.is_some_and(word_on))),
        OwnOpt { unit: Percent, ..opt(MENU_SCALE_KEY, &["80", "90", "100", "110", "125", "150"], 2, Interface, |_| {}) },
        OwnOpt { unit: Percent, ..opt(MENU_OPACITY_KEY, &["40", "60", "80", "100"], 3, Interface, |_| {}) },
        // (20/12: the key that marks a moment in the log.)
        opt("mark_key", inicio::MARK_KEYS, 0, Interface, inicio::set_mark_key),
        // (22/12, the owner's order: the device the game's sound goes to and the speakers
        // it mixes for, `audio_watch::route`. Left and right also go through the devices
        // active now, [`act_on_own`].)
        OwnOpt {
            free: Free::Device,
            env: Some(|| env_text("LARP_AUDIO_DEVICE")),
            ..opt("audio_device", &["windows", "windows_any"], 0, Sound, crate::audio_watch::route::set_device)
        },
        OwnOpt {
            env: Some(|| env_text("LARP_AUDIO_LAYOUT")),
            ..opt("audio_layout", &["auto", "stereo", "2.1", "5.1", "7.1"], 0, Sound, crate::audio_watch::route::set_layout)
        },
        // (22/12, the owner's order: the subtitles read aloud, `voz::leitor`. Shown only when
        // the launcher gave the program that speaks, [`own_rows`].)
        OwnOpt { env: Some(|| env_text("LARP_LEITOR")), ..opt(leitor::CHAVE, leitor::VOZES, 0, Reader, leitor::poe_voz) },
        OwnOpt { unit: Percent, free: Range(50.0, 250.0), ..opt("subtitle_reader_speed", leitor::VELOCIDADES, 3, Reader, leitor::poe_velocidade) },
        OwnOpt { unit: Percent, free: Range(0.0, 100.0), ..opt("subtitle_reader_volume", leitor::VOLUMES, 3, Reader, leitor::poe_volume) },
        OwnOpt { unit: Percent, free: Range(0.0, 100.0), ..opt("subtitle_reader_duck", leitor::SOBRAS, 3, Reader, leitor::poe_sobra) },
        opt("subtitle_reader_voices", leitor::QUEM, 0, Reader, leitor::poe_quem),
        opt("subtitle_reader_what", leitor::O_QUE, 0, Reader, leitor::poe_o_que),
        opt("subtitle_reader_key", leitor::TECLAS, 0, Reader, leitor::poe_tecla),
    ]
};

/// M-F7: the menu's size and opacity (the Controle tab, under "Interface").
pub(super) const MENU_SCALE_KEY: &str = "menu_scale";
pub(super) const MENU_OPACITY_KEY: &str = "menu_opacity";

/// The file's keys of the menu's own options ([`OWN`]), for `MENU_KEYS`.
pub(super) const OWN_KEYS: [&str; OWN.len()] = {
    let mut keys = [""; OWN.len()];
    let mut i = 0;
    while i < OWN.len() {
        keys[i] = OWN[i].key;
        i += 1;
    }
    keys
};

/// The places in [`OWN`] of the options shown at `place`.
fn own_rows(place: OwnPlace) -> Vec<usize> {
    (0..OWN.len()).filter(|&k| OWN[k].place == place && own_offered(k)).collect()
}

/// 22/12: whether own option `k` is anywhere in the menu: the reader's only
/// with the launcher's program that speaks (no option that does nothing).
fn own_offered(k: usize) -> bool {
    OWN[k].place != OwnPlace::Reader || crate::voz::leitor::oferecido()
}

/// How many of the words of `o` the menu offers: the reader's local voice
/// (its last word) only with one on this PC.
fn own_len(o: &OwnOpt) -> usize {
    o.words.len() - usize::from(o.key == crate::voz::leitor::CHAVE && !crate::voz::leitor::tem_local())
}

fn own_index(key: &str) -> Option<usize> {
    OWN.iter().position(|o| o.key == key)
}

/// A number as the file has it: two decimals at most, none idle but the first.
fn number_text(n: f32) -> String {
    let text = format!("{n:.2}");
    let short = text.trim_end_matches('0');
    if short.ends_with('.') { format!("{short}0") } else { short.to_owned() }
}

/// What the file's `text` says of `o`: `Some(None)` its default, `Some` a
/// value (one of its words where it is one: case and spaces aside, `1` for
/// `1.0`), `None` none it takes.
fn own_value(o: &OwnOpt, text: &str) -> Option<Option<String>> {
    let t = text.trim().to_ascii_lowercase();
    if t == "default" {
        return Some(None);
    }
    if let Some(w) = o.words.iter().find(|w| w.eq_ignore_ascii_case(&t)) {
        return Some(Some((*w).to_owned()));
    }
    if o.free == Free::Device {
        // (An id or a name, as written.)
        return (!t.is_empty()).then(|| Some(text.trim().to_owned()));
    }
    // ("80%" and "1.5x" as their numbers.)
    let t = t.trim_end_matches(['%', 'x']).trim();
    if o.free == Free::Colour {
        return word_colour(t).map(|_| Some(t.to_ascii_uppercase()));
    }
    let n: f32 = t.parse().ok()?;
    if let Some(w) = o.words.iter().find(|w| w.parse::<f32>().is_ok_and(|v| (v - n).abs() < 1e-4)) {
        return Some(Some((*w).to_owned()));
    }
    match o.free {
        Free::Range(low, high) if (low..=high).contains(&n) => Some(Some(if o.unit == Unit::Percent { format!("{n:.0}") } else { number_text(n) })),
        _ => None,
    }
}

/// The value `o` has with none chosen: its variable's, else its own default.
fn own_default(o: &OwnOpt) -> String {
    let of_env = o.env.and_then(|f| f()).and_then(|text| own_value(o, &text)).flatten();
    of_env.unwrap_or_else(|| o.words[o.default].to_owned())
}

/// The word of `o` at `text`, or the nearest one to it (a number of the
/// player's own between two, a colour of its own: the default's place).
fn own_place(o: &OwnOpt, text: &str) -> usize {
    if let Some(at) = o.words.iter().position(|w| *w == text) {
        return at;
    }
    let Ok(n) = text.parse::<f32>() else { return o.default };
    if o.free == Free::Colour {
        return o.default;
    }
    let far = |w: &str| w.parse::<f32>().map_or(f32::MAX, |v| (v - n).abs());
    (0..o.words.len()).min_by(|&a, &b| far(o.words[a]).total_cmp(&far(o.words[b]))).unwrap_or(o.default)
}

/// How a word of `o` is shown.
fn own_word_text(o: &OwnOpt, word: &str) -> String {
    use larp_core::i18n::text;
    match o.unit {
        // (A word that is no number, "game" of the dead zones, is said as the words are.)
        Unit::Percent if word.parse::<f32>().is_err() => text(&format!("own.{}.{word}", o.key)).to_owned(),
        Unit::Percent => format!("{word} %"),
        Unit::Times => format!("{word}x"),
        Unit::Words if word == "on" => text("menu.choice.on").to_owned(),
        Unit::Words if word == "off" => text("menu.choice.off").to_owned(),
        // (A device: its name while it is active, else what the file says.)
        Unit::Words if o.free == Free::Device && !o.words.contains(&word) => crate::audio_watch::route::device_label(word),
        Unit::Words => text(&format!("own.{}.{word}", o.key)).to_owned(),
        Unit::Colour if o.words.contains(&word) => text(&format!("own.{}.{}", o.key, word.to_ascii_lowercase())).to_owned(),
        Unit::Colour => word.to_owned(),
    }
}

impl Menu {
    /// B38: the language the game started with.
    pub(super) fn set_language_start(&mut self, language: Option<Pick>) {
        self.language_start = language;
    }

    /// The value of own option `k` as it stands.
    fn own_text(&self, k: usize) -> String {
        self.own.get(k).cloned().flatten().unwrap_or_else(|| own_default(&OWN[k]))
    }

    /// Its place among the option's words.
    fn own_at(&self, k: usize) -> usize {
        own_place(&OWN[k], &self.own_text(k))
    }

    /// M-F7: the menu's size and opacity as `Screen` takes them.
    fn scale_opacity(&self) -> (f32, f32) {
        let of = |key: &str| own_index(key).map_or(1.0, |k| word_number(&self.own_text(k)) / 100.0);
        (of(MENU_SCALE_KEY), of(MENU_OPACITY_KEY))
    }

    fn set_own(&mut self, k: usize, to: Option<String>) {
        self.own.resize(OWN.len(), None);
        self.own[k] = to;
    }
}

/// M-F3: the own options as the file has them, each set live at once:
/// `value`, the file's last value of a key.
fn own_from_file(value: &dyn Fn(&str) -> Option<String>) -> Vec<Option<String>> {
    OWN.iter()
        .map(|o| {
            let to = own_in_file(o, value);
            (o.apply)(to.as_deref());
            to
        })
        .collect()
}

/// What the file says of `o`; a value it does not take is said in the log,
/// and the default is used.
fn own_in_file(o: &OwnOpt, value: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let text = value(o.key)?;
    own_value(o, &text).unwrap_or_else(|| {
        tracing::warn!("settings: {} = {text} is none of {}; the default is used", o.key, o.words.join(", "));
        None
    })
}

/// 19/12: the own options the file now has otherwise (the launcher changed
/// it while the game runs), each set at once; returns what changed, to be said.
pub(super) fn own_from_outside(s: &mut State, disk: &file::File) -> Vec<String> {
    let value = |key: &str| disk.entries().filter(|e| e.key == key).last().map(|e| e.value.to_owned());
    let mut changed = Vec::new();
    for (k, o) in OWN.iter().enumerate() {
        let to = own_in_file(o, &value);
        if s.menu.own.get(k).cloned().flatten() == to {
            continue;
        }
        let was = s.menu.own_text(k);
        (o.apply)(to.as_deref());
        s.menu.set_own(k, to);
        changed.push(format!("{} {was} -> {}", o.key, s.menu.own_text(k)));
    }
    if !changed.is_empty() && s.menu.open {
        show(s);
    }
    changed
}

/// 20/12: what the open menu shows drawn again, after a change from outside.
pub(super) fn show_if_open(s: &State) {
    if s.menu.open {
        show(s);
    }
}

/// B16: the sensitivity `[` and `]` made is the player's choice, written as
/// such (`changes`: how many times they changed it).
fn keep_sensitivity(s: &mut State, changes: u32) {
    if s.menu.sens_keys == changes {
        return;
    }
    s.menu.sens_keys = changes;
    let Some(k) = own_index("mnk_sensitivity") else { return };
    let text = number_text(crate::modules::gameinput::mnk::live::sensitivity());
    s.menu.set_own(k, Some(text.clone()));
    write_own(s, OWN[k].key, &text);
}

/// Own option `k` set to choice `at`: applied at once, written (M-F6) and said.
fn own_set_at(s: &mut State, k: usize, at: usize) {
    let o = &OWN[k];
    own_set(s, k, Some(o.words[at.min(o.words.len() - 1)]));
}

/// Own option `k` set to `to`, `None` its default.
fn own_set(s: &mut State, k: usize, to: Option<&str>) {
    (OWN[k].apply)(to);
    s.menu.set_own(k, to.map(str::to_owned));
    write_own(s, OWN[k].key, to.unwrap_or("default"));
}

/// The actions on a line of own option `k`: left and right step (round),
/// Delete puts its default back, A steps on (or opens its list, [`list_for`]).
fn act_on_own(s: &mut State, k: usize, act: u32) {
    if OWN[k].free == Free::Device && act & (LEFT | RIGHT | CONFIRM) != 0 {
        // (22/12: its words, then the playback devices active now, by their ids.)
        let mut all: Vec<String> = OWN[k].words.iter().map(|w| (*w).to_owned()).collect();
        all.extend(crate::audio_watch::route::devices().into_iter().map(|e| e.id));
        let now = s.menu.own_text(k);
        let at = all.iter().position(|w| w.eq_ignore_ascii_case(&now)).unwrap_or(0);
        let to = all[if act & LEFT != 0 { (at + all.len() - 1) % all.len() } else { (at + 1) % all.len() }].clone();
        own_set(s, k, Some(&to));
        return;
    }
    let n = own_len(&OWN[k]);
    let at = s.menu.own_at(k);
    if act & DEFAULT != 0 {
        own_set(s, k, None);
    } else if act & (LEFT | RIGHT | CONFIRM) != 0 {
        own_set_at(s, k, if act & LEFT != 0 { (at + n - 1) % n } else { (at + 1) % n });
    }
}

/// M-F3: own option `k` as a line.
fn own_line(s: &State, k: usize) -> Line {
    use larp_core::i18n::text;
    let o = &OWN[k];
    // FAVELA (22/12): read once, when the title first asks for its pads (`gameinput::host`).
    let when = if o.key == "pad_source" { When::Start("the pads are opened once, at start") } else { When::Now };
    Line {
        label: text(&format!("own.{}.label", o.key)).to_owned(),
        value: own_word_text(o, &s.menu.own_text(k)),
        about: text(&format!("own.{}.about", o.key)).to_owned(),
        seal: file::when_localized(when),
        tone: when_text(when).1,
        steps: true,
        ladder: grau::own(o, s.menu.own_at(k)),
        status: match o.place {
            OwnPlace::Sound => sound_status(o.key),
            OwnPlace::Reader if o.key == crate::voz::leitor::CHAVE => reader_status(),
            _ => String::new(),
        },
        ..Default::default()
    }
}

/// 22/12: under the reader's voice, how it is: ready, quiet by its key, from the next start on, or
/// why Windows' voice reads in place of the one chosen.
fn reader_status() -> String {
    crate::voz::leitor::situacao().map(|w| larp_core::i18n::text(&format!("own.subtitle_reader.status.{w}")).to_owned()).unwrap_or_default()
}

/// 22/12: under a sound option, what the title's output was opened with last: the device and
/// why it, or the layout the title mixes for and the device's format in Windows (and a
/// layout asked for that the device has not the speakers of: not used, said here).
fn sound_status(key: &str) -> String {
    use crate::audio_watch::route::{self, Why};
    use larp_core::i18n::{format, text};
    let Some(now) = route::status() else { return text("own.audio.status.none").to_owned() };
    if key == "audio_device" {
        let why = match now.why {
            Why::Default => "own.audio.why.default",
            Why::Chosen => "own.audio.why.chosen",
            Why::PadSkipped | Why::ChosenAwayPadSkipped => "own.audio.why.pad",
            Why::ChosenAway => "own.audio.why.away",
        };
        return format("own.audio_device.status", &[&now.device.name, &text(why)]);
    }
    let mixing = route::title_layout().map_or("?", route::title_layout_name);
    let said = format("own.audio_layout.status", &[&mixing, &now.device.channels, &now.device.rate, &now.device.bits]);
    match (now.asked, now.used) {
        (Some(asked), None) => std::format!("{said}  {}", format("own.audio_layout.unfit", &[&asked.word()])),
        _ => said,
    }
}

/// The "Teclado e mouse" tab as lines.
fn keys_lines(s: &State) -> Vec<Line> {
    own_rows(OwnPlace::Keys).into_iter().map(|k| own_line(s, k)).collect()
}

/// The actions on the "Teclado e mouse" tab.
fn act_on_keys(s: &mut State, act: u32) {
    if act & BACK != 0 {
        close(s);
        return;
    }
    let rows = own_rows(OwnPlace::Keys);
    let n = rows.len();
    let at = s.menu.cursor[KEYS_TAB].min(n - 1);
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[KEYS_TAB] = (at + if act & DOWN != 0 { 1 } else { n - 1 }) % n;
        return;
    }
    if act & CONFIRM != 0 && let Some(list) = list_for(s) {
        set_list(s, Some(list));
        return;
    }
    act_on_own(s, rows[at], act);
}

/// M-F5: the shortcuts page: each key (or its words' key, `None`: the one
/// set now) and what it does (a key of the locales).
fn shortcut_rows(mark_word: &str) -> Vec<(String, &'static str)> {
    use larp_core::i18n::text;
    let window = crate::mods::index_of("window_key").and_then(|i| crate::mods::shown().get(i).map(|m| m.value.clone())).unwrap_or_default();
    let chord_now = match chord::chord() {
        0 => text("menu.choice.off").to_owned(),
        c => chord::label(c, chord::playstation()),
    };
    let mark = own_index("mark_key").map(|k| own_word_text(&OWN[k], mark_word)).unwrap_or_default();
    vec![
        ("F10".to_owned(), "shortcut.menu"),
        (chord_now, "shortcut.chord"),
        ("F6".to_owned(), "shortcut.mouse"),
        // (By the character, whichever keys print them: `mnk::is_sensitivity_key`.)
        ("[  ]".to_owned(), "shortcut.mouse_speed"),
        ("F9".to_owned(), "shortcut.perf"),
        (mark, "shortcut.mark"),
        ("F12".to_owned(), "shortcut.restart"),
        ("Alt+Enter".to_owned(), "shortcut.fullscreen"),
        ("F8".to_owned(), "shortcut.f8"),
        (window, "shortcut.window"),
        ("R3 / Ins / F".to_owned(), "shortcut.pin"),
        ("Home / End".to_owned(), "shortcut.ends"),
        ("Ctrl+F / L3".to_owned(), "shortcut.search"),
        ("LT RT / 1–6".to_owned(), "shortcut.tab_jump"),
        ("Backspace".to_owned(), "shortcut.back"),
    ]
}

/// The shortcuts page as lines (to read: nothing is chosen with ‹ ›).
fn shortcut_lines(mark_word: &str) -> Vec<Line> {
    use larp_core::i18n::text;
    shortcut_rows(mark_word)
        .into_iter()
        .map(|(key, what)| Line {
            label: text(what).to_owned(),
            value: key,
            about: text(&format!("{what}.about")).to_owned(),
            tone: Tone::Value,
            ..Default::default()
        })
        .collect()
}

/// B05, M-F1: the buttons' placeholders of a text (`{confirm}`, `{back}`,
/// `{default}`, `{restart}`, `{tabs}`, `{pin}`) as the device used last has
/// them: an Xbox pad's letters, a DualSense's symbols, the keyboard's keys.
fn with_buttons(text: &str, device: HintDevice) -> String {
    if !text.contains('{') {
        return text.to_owned();
    }
    let names: [(&str, &str); 6] = match device {
        HintDevice::Xbox => [("confirm", "A"), ("back", "B"), ("default", "X"), ("restart", "Y"), ("tabs", "LB/RB"), ("pin", "R3")],
        HintDevice::PlayStation => [("confirm", "✕"), ("back", "○"), ("default", "□"), ("restart", "△"), ("tabs", "L1/R1"), ("pin", "R3")],
        HintDevice::Keyboard => [("confirm", "Enter"), ("back", "Esc"), ("default", "Del"), ("restart", "F12"), ("tabs", "PgUp/PgDn"), ("pin", "Ins")],
    };
    let mut out = text.to_owned();
    for (name, button) in names {
        out = out.replace(&format!("{{{name}}}"), button);
    }
    out
}

/// One of the menu's own keys set outside it (`settings::own_set`): the
/// favourites pinned in the small window are the menu's from then on, or its
/// next pin would write its old list over them.
pub(super) fn own_set_outside(s: &mut State, key: &str, value: &str) {
    if key == FAVORITES_KEY {
        s.menu.favorites = Some(crate::mods::parse_favorites(value));
    }
}

/// M-F6: the file is to be written [`SAVE_AFTER`] from `now` (a burst of
/// changes makes one writing). Until then a failure to write would lose
/// nothing either: the title's end writes what waits.
pub(super) fn save_later(s: &mut State, now: Instant) {
    s.menu.save_at = Some(now + SAVE_AFTER);
    UNWRITTEN_LATER.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// M-F6: what waits written now if its time came (`now`), or at once
/// (`now` None: the menu closes, the game restarts or ends).
pub(super) fn save_due(s: &mut State, now: Option<Instant>) {
    let Some(at) = s.menu.save_at else { return };
    if now.is_some_and(|now| now < at) {
        return;
    }
    s.menu.save_at = None;
    UNWRITTEN_LATER.store(false, std::sync::atomic::Ordering::Relaxed);
    match super::write_file(s) {
        Ok(()) => println!("settings       menu: written to {}", s.path.display()),
        Err(e) => println!("settings       menu: not written to {} ({e})", s.path.display()),
    }
}

/// M-F6: a change waits to be written.
pub(super) fn save_pending(s: &State) -> bool {
    s.menu.save_at.is_some()
}

/// M-F6: a change waits for its writing ([`save_later`]): the title's end
/// writes it (`settings::write_unwritten`).
pub(super) static UNWRITTEN_LATER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// M-F6 and C10: what waits written now (the title's end, a restart).
pub(super) fn save_now(s: &mut State) {
    save_due(s, None);
}

/// B06: Delete on a tab of mods at `now`: the first press asks ("de novo
/// desliga N mods"), a second within [`ALL_OFF_ARMED`] turns off the tab's
/// mods alone, and a third within [`ALL_OFF_UNDO`] after that turns them on again.
fn all_off_press(s: &mut State, now: Instant) {
    let on = mods_on_in_tab(s.menu.tab == EXTREME_TAB);
    all_off_step(s, now, on, &mut crate::mods::all_off_in_tab, &mut crate::mods::restore_on);
}

/// [`all_off_press`] with `on` mods on in the tab, `off` turning a tab's
/// off (contract C7, `mods::all_off_in_tab`) and `restore` turning them on
/// again (`mods::restore_on`).
fn all_off_step(s: &mut State, now: Instant, on: usize, off: &mut dyn FnMut(bool) -> Vec<usize>, restore: &mut dyn FnMut(&[usize])) {
    use larp_core::i18n::{format, text};
    let tab = s.menu.tab;
    let extreme = tab == EXTREME_TAB;
    match std::mem::take(&mut s.menu.all_off) {
        AllOff::Done { tab: t, until, places } if t == tab && now < until => {
            restore(&places);
            s.menu.note = Some(format("mods.note.all_off_undone", &[&places.len()]));
        }
        AllOff::Armed { tab: t, until } if t == tab && now < until => {
            let places = off(extreme);
            s.menu.note = Some(format("mods.note.all_off_tab", &[&places.len()]));
            if !places.is_empty() {
                s.menu.all_off = AllOff::Done { tab, until: now + ALL_OFF_UNDO, places };
            }
        }
        _ => {
            if on == 0 {
                s.menu.note = Some(text("mods.note.none_on").to_owned());
            } else {
                s.menu.note = Some(format("mods.note.all_off_ask", &[&on]));
                s.menu.all_off = AllOff::Armed { tab, until: now + ALL_OFF_ARMED };
            }
        }
    }
}

/// How many switches are on among the mods of a tab (the extreme one or the other).
fn mods_on_in_tab(extreme: bool) -> usize {
    crate::mods::shown().iter().enumerate().filter(|(i, m)| m.on && crate::mods::MODS[*i].group.extreme() == extreme).count()
}

/// B17: F12 or Y at `now`. With nothing waiting for a restart it says so,
/// and only A or Enter then confirms; else a second F12 or Y within
/// [`RESTART_KEPT`] restarts. True: restart now.
fn restart_press(s: &mut State, now: Instant, asked: bool) -> bool {
    if asked && !s.menu.restart_confirm && s.menu.restart_until.is_none_or(|until| now < until) {
        return true;
    }
    s.menu.restart = true;
    s.menu.restart_until = Some(now + RESTART_KEPT);
    s.menu.restart_confirm = waiting(s) == 0;
    false
}

/// B17: a restart asked for once is forgotten after [`RESTART_KEPT`]. True
/// if it was now.
fn restart_expired(s: &mut State, now: Instant) -> bool {
    if s.menu.restart && s.menu.restart_until.is_some_and(|until| now >= until) {
        s.menu.restart = false;
        s.menu.restart_until = None;
        s.menu.restart_confirm = false;
        return true;
    }
    false
}

/// 22/12: "Sair do jogo" asked for once is forgotten after [`QUIT_ARMED`].
/// True if it was now.
fn exit_expired(s: &mut State, now: Instant) -> bool {
    let late = s.menu.exit_until.is_some_and(|until| now >= until);
    if late {
        s.menu.exit_until = None;
    }
    late
}

/// B38: the language differs from the one the game started with: its own
/// texts and subtitles change at the next start.
fn language_waits(s: &State) -> bool {
    let Some(start) = s.menu.language_start else { return false };
    s.opts.iter().any(|o| o.def.target == Target::Language && o.env.is_none() && o.wanted != start)
}

/// C6: Home or End on the tab shown: its first or its last line one can
/// choose (not a heading).
fn jump_end(s: &mut State, last: bool) {
    let tab = s.menu.tab;
    settle_now(s);
    if is_mods_tab(tab) {
        let n = s.menu.mod_rows(tab == EXTREME_TAB).len() + if tab == MODS_TAB { 1 + instalados::count(s) } else { 0 };
        s.menu.cursor[tab] = if last { n.saturating_sub(1) } else { 0 };
    } else if tab == ONLINE_TAB || tab == REDE_TAB {
        let rows = online_rows_of(tab);
        let n = rows.len();
        if n > 0 {
            s.menu.cursor[tab] = if last { next_online_row(&rows, 0, false) } else { next_online_row(&rows, n - 1, true) };
        }
    } else {
        let (lines, _) = lines_of(s);
        let pickable = |l: &&Line| !l.header;
        let at = if last { lines.iter().rposition(|l| pickable(&l)) } else { lines.iter().position(|l| pickable(&l)) };
        s.menu.cursor[tab] = at.unwrap_or(0);
    }
}

/// M-F2: the wheel's notches as presses of up (positive) or down, at most
/// five a poll.
fn wheel_acts(wheel: i32) -> (u32, usize) {
    let n = wheel.unsigned_abs().min(5) as usize;
    (if wheel > 0 { UP } else { DOWN }, n)
}

/// B07: the Online tab's "Sair" (the session's disconnect).
const ONLINE_QUIT: &str = "disconnect";

/// B07: what a press on an Online or Rede line does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnlineDo {
    Nothing,
    /// "Sair" asked once: the note asks for a second A.
    Ask,
    Do,
}

/// B07: `act` on the line `at` whose function is `acao`, at `now`: left and
/// right flip only the Rede tab's switches (every other line, "Sair", "Ir
/// até" and the commands, takes A or Enter); "Sair" asks once, and a second
/// A on it within [`QUIT_ARMED`] does it (`quit_until` keeps the first).
fn online_press(acao: Option<&str>, act: u32, at: usize, quit_until: &mut Option<(usize, Instant)>, now: Instant) -> OnlineDo {
    let switch = matches!(acao, Some(crate::online::ACAO_PING_NA_TELA | crate::online::ACAO_MOSTRAR_IP));
    if act & CONFIRM == 0 && !switch {
        return OnlineDo::Nothing;
    }
    if acao == Some(ONLINE_QUIT) {
        if quit_until.take().is_some_and(|(r, until)| r == at && now < until) {
            return OnlineDo::Do;
        }
        *quit_until = Some((at, now + QUIT_ARMED));
        return OnlineDo::Ask;
    }
    OnlineDo::Do
}

/// The actions on the shortcuts page: up and down; B closes.
fn act_on_shortcuts(s: &mut State, act: u32) {
    if act & BACK != 0 {
        close(s);
        return;
    }
    let n = shortcut_rows("off").len();
    let at = s.menu.cursor[SHORTCUTS_TAB].min(n - 1);
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[SHORTCUTS_TAB] = (at + if act & DOWN != 0 { 1 } else { n - 1 }) % n;
    }
}

/// M-F8: the small window's key set now, as its line shows it, or none.
fn window_key_text() -> Option<String> {
    let i = crate::mods::index_of("window_key")?;
    (crate::mods::picked(i) != 0).then(|| crate::mods::shown().get(i).map(|m| m.value.clone())).flatten()
}

/// M-F8: the Mods tab's last line: the small window, by its key.
fn window_now_line() -> Line {
    use larp_core::i18n::text;
    Line {
        label: text("mods.window_now.label").to_owned(),
        value: window_key_text().unwrap_or_else(|| text("mods.window_now.none").to_owned()),
        about: text("mods.window_now.about").to_owned(),
        tone: Tone::Now,
        lead: crate::mods_janela::group_pic("mods.group.window"),
        ..Default::default()
    }
}

/// M-F8: what A on that line says: how to open the small window now (its
/// key, after F10 closes), or where to choose one.
fn window_now_note() -> String {
    use larp_core::i18n::{format, text};
    match window_key_text() {
        Some(key) => format("mods.window_now.press", &[&key]),
        None => text("mods.window_now.choose").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONTROL_ROWS, CONTROL_TAB, DOWN, EXTREME_TAB, LEFT, MECHANICS_TAB, MODS_TAB, RIGHT, TABS, UP, chord, chord_choices, chord_value, hold_choices,
        mod_state_text, next_in, parse_hold, repeats, tab_of,
    };
    use larp_game::settings::SETTINGS;

    /// FAVELA (23/12): the menu says the local lights' ray shadows run as low only while their
    /// hold with the host's rays stands; of every other option, what the profiles say either way.
    #[test]
    fn the_local_shadows_are_said_held_only_while_their_hold_stands() {
        use super::held_level_in;
        let local = larp_game::settings::RT_LOCAL_SHADOWS_KEY;
        assert_eq!(held_level_in(local, "ultra", true), Some("low"));
        assert_eq!(held_level_in(local, "ultra", false), None);
        assert_eq!(held_level_in(local, "low", true), None);
        // (the global illumination's own hold comes and goes with the branch: as the profiles have it)
        let gi = larp_game::settings::GI_QUALITY_KEY;
        for too in [true, false] {
            assert_eq!(held_level_in(gi, "ultra", too), larp_game::profiles::held_level(gi, "ultra"));
            assert_eq!(held_level_in("lighting_quality", "ultra", too), None);
        }
        // (in the tests nothing releases it)
        assert_eq!(super::held_level(local, "ultra"), Some("low"));
    }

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
        use super::{PING_KEY, WINDOW_HOLD, WINDOW_KEY, WINDOW_PAD, WINDOW_SIDE, window_choice, window_setting};
        for key in super::WINDOW_SETTINGS {
            let file_key = window_setting(key).expect(key).0;
            assert!(crate::settings::MENU_KEYS.contains(&file_key), "{file_key}");
        }
        // (What the small window and "save place" write is known too: no warning at each start.)
        for key in [crate::mods_janela::RECENT_KEY, crate::mods_engine::PLACES_KEY] {
            assert!(crate::settings::MENU_KEYS.contains(&key), "{key}");
        }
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
        const TAB_NAMES: [&str; 19] = ["Mods", "Mods extremos", "Controle", "Teclado e mouse", "Atalhos", "Mecânicas", "DLSS, FSR e XeSS", "Imagem", "Luz e sombras", "Geometria", "Texturas", "Água e efeitos", "Ray tracing", "Desempenho", "Tela e FPS", "Experimentos", "Início", "Buscar", "Meu controle"];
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
            let def = larp_game::settings::SETTINGS.iter().find(|d| d.key == key).expect("the option is there");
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
        for def in larp_game::settings::SETTINGS.iter().filter(|s| s.key != larp_game::settings::SHAPE_KEY) {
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
        for key in ["reflex", "reflex_sleep_limit", "frame_warp", "dlss5", "frame_generation_backend"] {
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

    /// A state with nothing in the file, whose settings file is in a folder of its own (a preset
    /// writes the file and the kept Personalizado beside it).
    fn preset_state(tag: &str, text: &str) -> (super::super::State, std::path::PathBuf) {
        use larp_game::settings::SETTINGS;
        let dir = std::env::temp_dir().join(format!("larp-f10-preset-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.ini");
        let file = super::file::File::parse(text);
        let mut opts: Vec<super::super::Opt> =
            SETTINGS.iter().map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None }).collect();
        for e in file.entries() {
            if let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key)
                && let Some(pick) = super::super::parse(o.def, e.value)
            {
                o.wanted = pick;
                o.running = pick;
            }
        }
        let mut s = super::super::State { path: path.clone(), file, opts, menu: Default::default(), manager: None, live: false, applied: false, unread: false };
        s.menu.tab = super::preset_tab();
        s.menu.open = true;
        (s, dir)
    }

    fn preset_writes() -> usize {
        super::super::api::PRESET_WRITES.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[test]
    fn the_preset_rows_are_first_on_the_image_tab_the_steps_then_the_rays_then_my_personalizado() {
        use super::CONFIRM;
        use larp_game::profiles::{Preset, Step};
        let _held = super::super::test_globals();
        // (An empty file is the console's own: High without the rays. Two lines of the player's own make it Custom.)
        let mine_lines = "[picture]\nlighting_quality = medium\ndirectional_shadow_quality = low\n";
        let (mut s, dir) = preset_state("rows", mine_lines);
        let tab = super::preset_tab();
        assert_eq!(TABS[tab].0, "menu.tab.image");
        assert_eq!(super::preset_rows(tab), super::PRESET_ROWS);
        assert_eq!(super::preset_rows(tab + 1), 0);
        // Nothing is written by drawing, reading or opening: no settings file, no kept Personalizado.
        s.menu.cursor[tab] = 0;
        let (lines, _) = super::lines_of(&s);
        assert!(lines.len() > 3);
        assert_eq!(lines[0].label, larp_core::i18n::text("menu.preset.label"));
        assert_eq!(lines[0].value, super::step_word("custom"), "nothing chosen: Personalizado");
        assert_eq!(lines[1].label, super::setting_label(s.opts[s.opts.iter().position(|o| o.def.key == "host_rt").unwrap()].def), "the rays' own line");
        assert!(!s.path.exists() && !super::super::api::mine_path(&s).exists(), "nothing written before the user chooses");
        // Right from Custom is the first step (B35); chosen, then set by itself after the settle.
        let before = preset_writes();
        super::act_on_rest(&mut s, RIGHT, false);
        assert_eq!(s.menu.edit, Some(0));
        assert!(!s.path.exists(), "chosen, not set yet");
        super::settle_now(&mut s);
        assert_eq!(super::super::api::preset_in(&s), Preset::Step(Step::Low, false));
        assert_eq!(preset_writes(), before + 1, "the whole step in ONE writing");
        // ... and it is exactly the step's lines, the quality ones: nothing else is in the file.
        let keys = larp_game::profiles::quality_keys();
        assert!(s.file.entries().filter(|e| !e.key.is_empty()).all(|e| keys.contains(&e.key)), "only quality lines: {:?}", s.file.text());
        // The Personalizado it replaced is kept beside, whole and in the table's order.
        let mine = super::super::api::read_mine(&s);
        assert_eq!(mine.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), keys);
        let kept = |key: &str| mine.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!((kept("lighting_quality"), kept("directional_shadow_quality"), kept("tessellation")), (Some("medium"), Some("low"), Some("default")));
        let kept_bytes = std::fs::read(super::super::api::mine_path(&s)).unwrap();
        // Step to step keeps the older one; the row says the step and the rays.
        super::act_on_rest(&mut s, RIGHT, false);
        super::settle_now(&mut s);
        assert_eq!(super::super::api::preset_in(&s), Preset::Step(Step::Medium, false));
        assert_eq!(std::fs::read(super::super::api::mine_path(&s)).unwrap(), kept_bytes, "a step to a step keeps the first Personalizado");
        assert_eq!(super::preset_line(&s, None).value, larp_core::i18n::format("menu.preset.without_rt", &[&super::step_word("medium")]));
        // The launcher, open, sees the change by the file: read from the disk it is the same preset.
        let disk = std::fs::read_to_string(&s.path).unwrap();
        let (again, again_dir) = preset_state("reread", &disk);
        assert_eq!(super::super::api::preset_in(&again), Preset::Step(Step::Medium, false));
        let _ = std::fs::remove_dir_all(again_dir);
        // The rays' row: its switch is the option's own, and the step stays the step.
        s.menu.cursor[tab] = 1;
        super::act_on_rest(&mut s, RIGHT, false);
        assert!(super::super::api::rt_on(&s));
        assert_eq!(super::super::api::preset_in(&s), Preset::Step(Step::Medium, true));
        assert_eq!(super::preset_line(&s, None).value, larp_core::i18n::format("menu.preset.with_rt", &[&super::step_word("medium")]));
        // An option changed by hand makes it Custom ...
        let o = super::on_tab(&s, tab)[0];
        let n = s.opts[o].def.choices.len();
        let other = (0..n).map(Some).chain([None]).find(|p| *p != s.opts[o].wanted).expect("another value");
        let was = super::super::api::preset_in(&s);
        super::change(&mut s, o, other);
        // (A line off the quality's is no change of the preset.)
        let quality = larp_game::profiles::quality_keys().contains(&s.opts[o].def.key);
        assert_eq!(super::super::api::preset_in(&s) == Preset::Custom, quality, "{was:?}");
        // ... and my Personalizado comes back with A on its row, in one writing.
        let custom = super::super::api::preset_in(&s) == Preset::Custom;
        s.menu.cursor[tab] = 2;
        let before = preset_writes();
        super::act_on_rest(&mut s, CONFIRM, false);
        assert_eq!(preset_writes(), before + 1, "back in ONE writing");
        let back: Vec<(String, String)> = keys.iter().map(|k| (k.to_string(), super::super::api::file_text(&s, k).unwrap())).collect();
        assert_eq!(back, super::super::api::read_mine(&s), "the kept lines are the file's again{}", if custom { "" } else { " (the option was no quality one)" });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_step_is_applied_whole_with_one_restart_of_the_frame_and_says_what_waits_and_what_the_engine_holds() {
        use larp_game::profiles::{Preset, Step};
        let _held = super::super::test_globals();
        // (Live: the options that remake the picture are queued, all of them for one update of the manager.)
        let (mut s, dir) = preset_state("one", "");
        s.live = true;
        super::super::QUEUED.store(false, std::sync::atomic::Ordering::Release);
        let before = preset_writes();
        let (changed, left) = super::super::api::apply_step_with_note(&mut s, Step::Maximum, true);
        assert!(changed > 20 && left == 0, "{changed} {left}");
        assert_eq!(preset_writes(), before + 1, "one writing");
        assert!(super::super::QUEUED.load(std::sync::atomic::Ordering::Acquire), "one batch for the manager's update");
        let queued = s.opts.iter().filter(|o| o.queued.is_some()).count();
        assert!(queued > 10, "the picture's options wait in the one batch: {queued}");
        assert_eq!(super::super::api::preset_in(&s), Preset::Step(Step::Maximum, true));
        super::super::QUEUED.store(false, std::sync::atomic::Ordering::Release);
        // The engine holds the rays' local shadows in Máximo (ultra) at Low: said on the option and on the preset.
        // (Global illumination runs as asked since 23/12: nothing is said of it.)
        let at = |key: &str| s.opts.iter().position(|o| o.def.key == key).unwrap();
        let (local, gi) = (at("rt_local_shadows"), at("global_illumination_quality"));
        let held_here = larp_core::i18n::format("menu.preset.held_here", &[&super::step_word("low")]);
        assert!(super::line(&s, local, None).status.contains(&held_here), "{:?}", super::line(&s, local, None).status);
        let held = larp_core::i18n::format("menu.preset.held", &[&super::setting_label(s.opts[local].def), &super::step_word("low")]);
        assert!(super::preset_line(&s, None).status.contains(&held), "{:?}", super::preset_line(&s, None).status);
        let runs = super::line(&s, gi, None).status;
        for level in ["high", "medium", "low"] {
            assert!(!runs.contains(&larp_core::i18n::format("menu.preset.held_here", &[&super::step_word(level)])), "{runs:?}");
        }
        // Without the title running, the changes only start with the game: the row says which.
        let (mut s, dir2) = preset_state("later", "");
        super::super::api::apply_step_with_note(&mut s, Step::High, true);
        let waits = super::super::api::waits_for_next_open(&s);
        assert!(waits.iter().any(|&o| s.opts[o].def.key == "host_rt"), "the rays wait for the next opening");
        let status = super::preset_line(&s, None).status;
        let host = super::setting_label(s.opts[s.opts.iter().position(|o| o.def.key == "host_rt").unwrap()].def);
        assert!(status.contains(host), "the row says what waits for the next opening: {status:?}");
        let _ = (std::fs::remove_dir_all(dir), std::fs::remove_dir_all(dir2));
    }

    #[test]
    fn the_steps_leave_everything_that_is_not_quality_alone() {
        use larp_game::profiles::Step;
        let _held = super::super::test_globals();
        let mine = "[layer]\nconsole = series-s\nresolution = 1920x1080\nupscaler_mode = quality\nframe_generation = 2x\nreflex = on\nframe_rate = 60\nhdr = on\n";
        let (mut s, dir) = preset_state("alone", mine);
        for step in Step::ALL {
            for rt in [false, true] {
                super::super::api::apply_step_with_note(&mut s, step, rt);
            }
        }
        for line in mine.lines().filter(|l| l.contains('=')) {
            let (key, value) = line.split_once('=').unwrap();
            let now = s.file.entries().filter(|e| e.key == key.trim()).last().map(|e| e.value.to_owned());
            assert_eq!(now.as_deref(), Some(value.trim()), "{key} is not the preset's to change");
        }
        let _ = std::fs::remove_dir_all(dir);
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
        use super::{KEYS_TAB, SHORTCUTS_TAB};
        let own = |tab: usize| tab == MODS_TAB || tab == EXTREME_TAB || tab == CONTROL_TAB || tab == KEYS_TAB || tab == SHORTCUTS_TAB || tab == super::HOME_TAB || tab == super::SEARCH_TAB || tab == super::MY_PAD_TAB;
        for (tab, (name, _)) in TABS.iter().enumerate() {
            // (the mods' tab has the mods, the Controle tab the pad's chord, and the keyboard's and
            // the shortcuts' tabs the menu's own lines, not options of the file's)
            assert!(own(tab) || SETTINGS.iter().any(|s| tab_of(s.key) == tab), "{name} has no option");
            // (The names of the tabs P3 adds come with P6's texts.)
            assert!(larp_core::i18n::lookup(name).is_some() || P6_TAB_NAMES.contains(name), "{name} has no text");
        }
        assert!(SETTINGS.iter().all(|s| !own(tab_of(s.key))));
        assert_eq!(tab_of("rt_local_shadows"), 12);
        assert_eq!(tab_of("shadow_soft_shadows"), 8);
        assert_eq!(tab_of("vehicle_max_texture_quality"), 10);
        assert_eq!(tab_of("gamma"), 7);
        assert_eq!(tab_of("resolution"), 14);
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
        for tab in (0..TABS.len()).filter(|&t| t != MODS_TAB && t != EXTREME_TAB && t != CONTROL_TAB && t != super::SHORTCUTS_TAB) {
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
    pub(super) fn art_state(name: &str) -> (super::super::State, std::path::PathBuf) {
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
            let want = match *row {
                super::ControlExtra::ReduceMotion => true,
                super::ControlExtra::Own(_) => true,
                _ => false,
            };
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
        // (M-F6: written a moment after, or as the menu closes.)
        super::save_now(&mut s);
        let written = std::fs::read_to_string(&path).expect("written at once");
        assert!(super::calm_of(&super::file::File::parse(&written)), "{written}");
        let line = super::control_lines(&s).into_iter().nth(at).expect("its line");
        assert_eq!(line.value, larp_core::i18n::text("menu.choice.on"));
        super::act_on_control(&mut s, super::DEFAULT);
        assert!(!s.menu.calm && !super::reduce_motion());
        super::save_now(&mut s);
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

    /// The names of the tabs P3 adds (their texts come with P6).
    const P6_TAB_NAMES: &[&str] = &["menu.tab.keyboard_mouse", "menu.tab.shortcuts"];

    fn at(t0: std::time::Instant, ms: u64) -> std::time::Instant {
        t0 + std::time::Duration::from_millis(ms)
    }

    /// B05, M-F1: the buttons a text names follow the device used last.
    #[test]
    fn dicas_seguem_o_aparelho_xbox_ps_teclado() {
        use super::{HINTS_MODS, HintDevice, hint_parts, with_buttons};
        use larp_gpu::menu::{HintPart, Pic};
        let t = "{confirm} liga  {back} volta  {default} desliga  {restart} reinicia  {tabs} aba  {pin} fixa";
        let xbox = with_buttons(t, HintDevice::Xbox);
        assert_eq!(xbox, "A liga  B volta  X desliga  Y reinicia  LB/RB aba  R3 fixa");
        assert!(!xbox.contains(['✕', '○', '□', '△']), "an Xbox pad's text has no PlayStation symbol");
        assert_eq!(with_buttons(t, HintDevice::PlayStation), "✕ liga  ○ volta  □ desliga  △ reinicia  L1/R1 aba  R3 fixa");
        assert_eq!(with_buttons(t, HintDevice::Keyboard), "Enter liga  Esc volta  Del desliga  F12 reinicia  PgUp/PgDn aba  Ins fixa");
        // A text without them stays; another placeholder (a number) is left to `format`.
        assert_eq!(with_buttons("sem botão {0}", HintDevice::Xbox), "sem botão {0}");
        // The hints in pieces too.
        let parts = hint_parts(&HINTS_MODS, HintDevice::Xbox, 0);
        assert!(parts.contains(&HintPart::Button(Pic::PadA)) && !parts.contains(&HintPart::Button(Pic::PsCruz)));
        let parts = hint_parts(&HINTS_MODS, HintDevice::PlayStation, 0);
        assert!(parts.contains(&HintPart::Button(Pic::PsCruz)) && !parts.contains(&HintPart::Button(Pic::PadA)));
        let parts = hint_parts(&HINTS_MODS, HintDevice::Keyboard, 0);
        assert!(parts.contains(&HintPart::Key("Enter".to_owned())) && parts.contains(&HintPart::Key("Del".to_owned())));
        // B17: the mods' hints say the restart.
        assert!(HINTS_MODS.iter().any(|h| h.0 == super::Press::Restart));
    }

    /// B06: Delete asks first, a second within 3 s turns off, and the ask
    /// is forgotten after 3 s.
    #[test]
    fn desligar_tudo_pede_dois_toques_e_expira() {
        use super::AllOff;
        let (mut s, path) = art_state("desligar");
        s.menu.open = true;
        s.menu.tab = MODS_TAB;
        let t0 = std::time::Instant::now();
        let mut offs = Vec::new();
        let mut off = |extreme: bool| {
            offs.push(extreme);
            vec![2, 5]
        };
        let mut restore = |_: &[usize]| panic!("nothing to undo");
        super::all_off_step(&mut s, t0, 3, &mut off, &mut restore);
        assert!(matches!(s.menu.all_off, AllOff::Armed { .. }), "asked, not done");
        assert_eq!(s.menu.note.as_deref(), Some(larp_core::i18n::format("mods.note.all_off_ask", &[&3]).as_str()));
        // 3 s later: asked again, nothing turned off.
        super::all_off_step(&mut s, at(t0, 3000), 3, &mut off, &mut restore);
        assert!(matches!(s.menu.all_off, AllOff::Armed { .. }));
        // A second press in time: done.
        super::all_off_step(&mut s, at(t0, 4000), 3, &mut off, &mut restore);
        assert!(matches!(&s.menu.all_off, AllOff::Done { places, .. } if *places == [2, 5]));
        drop(off);
        assert_eq!(offs, [false], "once, and the Mods tab's alone");
        // With nothing on, nothing is asked.
        s.menu.all_off = AllOff::Idle;
        super::all_off_step(&mut s, at(t0, 9000), 0, &mut |_| panic!("nothing on"), &mut restore);
        assert_eq!(s.menu.all_off, AllOff::Idle);
        let _ = std::fs::remove_file(&path);
    }

    /// B06: only the tab's mods: the extreme tab's on its own, and an ask
    /// on one tab is no ask on the other.
    #[test]
    fn desligar_tudo_so_da_aba() {
        use super::AllOff;
        let (mut s, path) = art_state("desligar-aba");
        s.menu.open = true;
        let t0 = std::time::Instant::now();
        let mut offs = Vec::new();
        let mut off = |extreme: bool| {
            offs.push(extreme);
            vec![7]
        };
        let mut restore = |_: &[usize]| {};
        s.menu.tab = MODS_TAB;
        super::all_off_step(&mut s, t0, 1, &mut off, &mut restore);
        s.menu.tab = EXTREME_TAB;
        super::all_off_step(&mut s, at(t0, 500), 1, &mut off, &mut restore);
        assert!(matches!(s.menu.all_off, AllOff::Armed { tab, .. } if tab == EXTREME_TAB), "asked anew on the other tab");
        super::all_off_step(&mut s, at(t0, 1000), 1, &mut off, &mut restore);
        drop(off);
        assert_eq!(offs, [true], "the extreme tab's alone");
        let _ = std::fs::remove_file(&path);
    }

    /// B06: Delete within 5 s of "Desligar tudo" turns the same mods on
    /// again; later, it asks anew.
    #[test]
    fn desfazer_desligar_tudo() {
        use super::AllOff;
        let (mut s, path) = art_state("desfazer");
        s.menu.open = true;
        s.menu.tab = MODS_TAB;
        let t0 = std::time::Instant::now();
        let mut restored = Vec::new();
        let mut off = |_: bool| vec![1, 4, 9];
        {
            let mut restore = |p: &[usize]| restored.extend_from_slice(p);
            super::all_off_step(&mut s, t0, 3, &mut off, &mut restore);
            super::all_off_step(&mut s, at(t0, 100), 3, &mut off, &mut restore);
            super::all_off_step(&mut s, at(t0, 4000), 0, &mut off, &mut restore);
        }
        assert_eq!(restored, [1, 4, 9]);
        assert_eq!(s.menu.all_off, AllOff::Idle);
        // Too late: no undo.
        let mut restore = |_: &[usize]| panic!("too late to undo");
        super::all_off_step(&mut s, at(t0, 5000), 2, &mut off, &mut restore);
        super::all_off_step(&mut s, at(t0, 5100), 2, &mut off, &mut restore);
        super::all_off_step(&mut s, at(t0, 10200), 2, &mut off, &mut restore);
        assert!(matches!(s.menu.all_off, AllOff::Armed { .. }), "asked anew");
        let _ = std::fs::remove_file(&path);
    }

    /// A state with one option that waits for a restart changed.
    fn waiting_state(name: &str) -> (super::super::State, std::path::PathBuf) {
        let (mut s, path) = art_state(name);
        let o = s
            .opts
            .iter()
            .position(|o| matches!(o.when(true), larp_game::settings::When::Start(_)) && o.def.target != larp_game::settings::Target::Console)
            .expect("an option that waits for a restart");
        s.opts[o].wanted = Some(0);
        assert_eq!(super::waiting(&s), 1);
        (s, path)
    }

    /// B17: F12 or Y asked once is forgotten after 4 s.
    #[test]
    fn reinicio_desarma_em_4s() {
        let (mut s, path) = waiting_state("reinicio");
        let t0 = std::time::Instant::now();
        assert!(!super::restart_press(&mut s, t0, false), "asked once");
        assert!(s.menu.restart && !s.menu.restart_confirm);
        assert!(!super::restart_expired(&mut s, at(t0, 3999)));
        assert!(super::restart_press(&mut s, at(t0, 3000), true), "a second press in time restarts");
        // Asked, then 4 s go by: forgotten; F12 again only asks again.
        assert!(!super::restart_press(&mut s, at(t0, 10_000), false));
        assert!(super::restart_expired(&mut s, at(t0, 14_000)));
        assert!(!s.menu.restart);
        assert!(!super::restart_press(&mut s, at(t0, 15_000), false), "asked anew, not restarted");
        let _ = std::fs::remove_file(&path);
    }

    /// B17: with nothing waiting for a restart the menu says so, F12 again
    /// does not restart, A or Enter does.
    #[test]
    fn reinicio_sem_pendencia_pede_confirmar() {
        let (mut s, path) = art_state("reinicio-nada");
        s.menu.open = true;
        s.menu.tab = super::preset_tab() + 1;
        assert_eq!(super::waiting(&s), 0);
        assert!(super::act_on(&mut s, super::RESTART) == super::Next::Stay);
        assert!(s.menu.restart && s.menu.restart_confirm, "asked, with A or Enter to confirm");
        assert!(super::act_on(&mut s, super::RESTART) == super::Next::Stay, "F12 again is no confirmation");
        assert!(super::act_on(&mut s, super::CONFIRM) == super::Next::Restart);
        // Escape cancels.
        let _ = super::act_on(&mut s, super::RESTART);
        let _ = super::act_on(&mut s, super::BACK);
        assert!(!s.menu.restart);
        assert!(super::act_on(&mut s, super::CONFIRM) == super::Next::Stay);
        let _ = std::fs::remove_file(&path);
    }

    /// B07: left and right never do a line of the Online tab but the Rede
    /// tab's switches.
    #[test]
    fn online_setas_nao_executam() {
        use super::{OnlineDo, online_press};
        let t0 = std::time::Instant::now();
        let mut quit = None;
        for acao in [Some("disconnect"), Some("tp #3"), Some("execute /tp"), Some("menu"), None] {
            for d in [LEFT, RIGHT] {
                assert_eq!(online_press(acao, d, 4, &mut quit, t0), OnlineDo::Nothing, "{acao:?}");
            }
        }
        assert_eq!(quit, None);
        for acao in [crate::online::ACAO_PING_NA_TELA, crate::online::ACAO_MOSTRAR_IP] {
            assert_eq!(online_press(Some(acao), RIGHT, 1, &mut quit, t0), OnlineDo::Do, "{acao}");
        }
        assert_eq!(online_press(Some("tp #3"), super::CONFIRM, 2, &mut quit, t0), OnlineDo::Do);
    }

    /// B07: "Sair" asks once; a second A on it within 3 s disconnects.
    #[test]
    fn sair_pede_dois_toques() {
        use super::{CONFIRM, OnlineDo, online_press};
        let t0 = std::time::Instant::now();
        let mut quit = None;
        assert_eq!(online_press(Some("disconnect"), CONFIRM, 7, &mut quit, t0), OnlineDo::Ask);
        assert_eq!(online_press(Some("disconnect"), CONFIRM, 7, &mut quit, at(t0, 2000)), OnlineDo::Do);
        // Too late, or on another line: asked anew.
        assert_eq!(online_press(Some("disconnect"), CONFIRM, 7, &mut quit, at(t0, 3000)), OnlineDo::Ask);
        assert_eq!(online_press(Some("disconnect"), CONFIRM, 7, &mut quit, at(t0, 6100)), OnlineDo::Ask);
        assert_eq!(online_press(Some("disconnect"), CONFIRM, 6, &mut quit, at(t0, 6200)), OnlineDo::Ask);
    }

    /// B35: right from "Personalizado" is the first preset, left the last.
    #[test]
    fn predefinicao_de_personalizado_vai_a_primeira() {
        use super::preset_step;
        let n = 7;
        assert_eq!(preset_step(n, n, true), 0, "the first, not the second");
        assert_eq!(preset_step(n, n, false), n - 1);
        assert_eq!(preset_step(0, n, true), 1);
        assert_eq!(preset_step(0, n, false), n - 1);
        assert_eq!(preset_step(n - 1, n, true), 0);
    }

    /// B38: another language than the game started with counts among what
    /// waits for a restart, and its line says the game changes then.
    #[test]
    fn idioma_conta_no_reinicio() {
        let (mut s, path) = art_state("idioma");
        let o = s.opts.iter().position(|o| o.def.target == larp_game::settings::Target::Language).expect("the language");
        assert_eq!(super::waiting(&s), 0, "no start known: nothing");
        s.menu.set_language_start(Some(None));
        assert_eq!(super::waiting(&s), 0);
        s.opts[o].wanted = Some(7);
        assert_eq!(super::waiting(&s), 1);
        assert_eq!(super::line(&s, o, None).status, larp_core::i18n::text("menu.status.language_restart"));
        s.opts[o].wanted = None;
        assert_eq!(super::waiting(&s), 0, "back to the start's");
        let _ = std::fs::remove_file(&path);
    }

    /// M-F6: the menu's changes are written 400 ms after the last, or as it
    /// closes; an option that waits for a restart at once.
    #[test]
    fn ini_gravado_com_atraso_e_ao_fechar() {
        let _globals = crate::settings::test_globals();
        let queued = super::super::QUEUED.load(std::sync::atomic::Ordering::Relaxed);
        let (mut s, path) = art_state("atraso");
        let _ = std::fs::remove_file(&path);
        s.menu.open = true;
        super::write_own(&mut s, super::CALM_KEY, "on");
        assert!(!path.exists(), "not yet");
        super::save_due(&mut s, Some(std::time::Instant::now()));
        assert!(!path.exists(), "not before 400 ms");
        super::save_due(&mut s, Some(std::time::Instant::now() + std::time::Duration::from_secs(1)));
        assert!(super::calm_of(&super::file::File::parse(&std::fs::read_to_string(&path).expect("written after"))));
        // Another change, and the menu closed: written then.
        super::write_own(&mut s, super::CALM_KEY, "off");
        super::close(&mut s);
        assert!(!super::calm_of(&super::file::File::parse(&std::fs::read_to_string(&path).unwrap())), "written as it closed");
        assert!(s.menu.save_at.is_none());
        // An option that waits for a restart: at once.
        let _ = std::fs::remove_file(&path);
        let o = s
            .opts
            .iter()
            .position(|o| o.env.is_none() && super::applies(o.when(true)) == crate::settings::Applies::Start && o.def.target != larp_game::settings::Target::Console)
            .expect("an option that waits for a restart");
        super::change(&mut s, o, Some(0));
        assert!(path.exists(), "written at once");
        let _ = std::fs::remove_file(&path);
        super::super::QUEUED.store(queued, std::sync::atomic::Ordering::Relaxed);
    }

    /// C6: Home and End, a tab by its number, Backspace's B.
    #[test]
    fn acoes_first_last_back_tabjump() {
        use super::{FIRST, KEYS_TAB, LAST, TAB_JUMP_BASE};
        let (mut s, path) = art_state("acoes");
        s.menu.open = true;
        let tab = super::preset_tab() + 1;
        s.menu.tab = tab;
        let n = super::lines_of(&s).0.len();
        super::act_on_rest(&mut s, LAST, false);
        assert_eq!(s.menu.cursor[tab], n - 1);
        super::act_on_rest(&mut s, FIRST, false);
        assert_eq!(s.menu.cursor[tab], 0);
        s.menu.tab = KEYS_TAB;
        super::act_on_rest(&mut s, LAST, false);
        assert_eq!(s.menu.cursor[KEYS_TAB], super::own_rows(super::OwnPlace::Keys).len() - 1);
        // The Controle tab: End is its last line, not a heading.
        s.menu.tab = CONTROL_TAB;
        super::act_on_rest(&mut s, LAST, false);
        assert!(!super::lines_of(&s).0[s.menu.cursor[CONTROL_TAB]].header);
        // (20/12: a number opens a group, on the tab it was left on; past the last, nothing.)
        for (n, want) in [(1, MODS_TAB), (2, CONTROL_TAB), (3, super::FIRST_SETTINGS_TAB), (0, super::HOME_TAB), (8, super::HOME_TAB)] {
            super::act_on_rest(&mut s, TAB_JUMP_BASE << n, false);
            assert_eq!(s.menu.tab, want, "{n}");
        }
        s.menu.tab = tab;
        assert!(super::act_on(&mut s, super::BACK) == super::Next::Stay);
        assert!(!s.menu.open, "Backspace's B closes");
        let _ = std::fs::remove_file(&path);
    }

    /// M-F2: the pointer (a hit given) chooses a line with a click, its ›
    /// steps the value, the wheel moves, the right button is B.
    #[test]
    fn ponteiro_escolhe_linha_e_clica_seta() {
        use super::{KEYS_TAB, OWN, own_index, pointer_poll};
        use larp_gpu::menu::Hit;
        let (mut s, path) = art_state("ponteiro");
        s.menu.open = true;
        s.menu.tab = KEYS_TAB;
        let k = own_index("mnk_invert_y").unwrap();
        let row = super::own_rows(super::OwnPlace::Keys).iter().position(|&r| r == k).unwrap();
        assert!(pointer_poll(&mut s, true, false, 0, Some(Hit::Row(row))));
        assert!(pointer_poll(&mut s, false, false, 0, Some(Hit::Row(row))));
        assert_eq!(s.menu.cursor[KEYS_TAB], row, "the click chose it");
        let before = s.menu.own_at(k);
        let _ = pointer_poll(&mut s, true, false, 0, Some(Hit::StepRight(row)));
        let _ = pointer_poll(&mut s, false, false, 0, Some(Hit::StepRight(row)));
        assert_eq!(s.menu.own_at(k), (before + 1) % OWN[k].words.len(), "the › stepped it");
        super::own_set(&mut s, k, None);
        // The wheel: down one line, up two.
        assert!(pointer_poll(&mut s, false, false, -1, None));
        assert_eq!(s.menu.cursor[KEYS_TAB], row + 1);
        assert!(pointer_poll(&mut s, false, false, 2, None));
        assert_eq!(s.menu.cursor[KEYS_TAB], row - 1);
        // The right button: B.
        assert!(pointer_poll(&mut s, false, true, 0, None));
        assert!(!s.menu.open);
        let _ = std::fs::remove_file(&path);
    }

    /// 22/12: how the pads are read is asked once, at start: its line says so and no other own
    /// option's does, in a text of the menu's language.
    #[test]
    fn a_fonte_dos_controles_avisa_que_espera_reabrir() {
        use super::{OWN, When, file, own_line};
        let (s, path) = art_state("fonte-controles");
        let now = file::when_localized(When::Now);
        for (k, o) in OWN.iter().enumerate() {
            let seal = own_line(&s, k).seal;
            assert_eq!(seal != now, o.key == "pad_source", "{}: {seal}", o.key);
        }
        for file in [include_str!("../../../../locales/pt-BR.json"), include_str!("../../../../locales/en.json")] {
            assert!(file.contains("\"setting.start_reason.pad_source\":"));
        }
        let _ = std::fs::remove_file(path);
    }

    /// 19/12: the launcher changes the file while the game runs: each own
    /// option is set at once, a value of none of the words too; and what the
    /// launcher wrote stays when the menu writes next.
    #[test]
    fn arquivo_mudado_por_fora_vale_na_hora() {
        use super::{OWN, own_from_outside, own_index, own_line};
        let (mut s, path) = art_state("por-fora");
        let k = |key: &str| own_index(key).unwrap();
        let ours = "[menu]\nmnk_steer_ramp = off\nds_rumble = default\n";
        s.file = super::file::File::parse(ours);
        s.menu.synced = Some(s.file.text());
        let disk = "[picture]\nsharpness = 0.5\n[menu]\nmnk_steer_ramp = on\nds_rumble = 37\n";
        std::fs::write(&path, disk).unwrap();
        let changed = own_from_outside(&mut s, &super::file::File::parse(disk));
        assert_eq!(changed, ["mnk_steer_ramp off -> on", "ds_rumble 100 -> 37"]);
        assert_eq!(own_line(&s, k("ds_rumble")).value, "37 %");
        assert!(crate::modules::gameinput::mnk::live::steer_ramp());
        assert_eq!(crate::modules::gameinput::playstation::live::rumble_pct(), 37);
        assert!(own_from_outside(&mut s, &super::file::File::parse(disk)).is_empty(), "once");
        // The menu's next change: only its line; the launcher's stay.
        super::act_on_own(&mut s, k("mnk_walk"), RIGHT);
        super::save_now(&mut s);
        let text = std::fs::read_to_string(&path).unwrap();
        for line in ["sharpness = 0.5", "mnk_steer_ramp = on", "ds_rumble = 37", "mnk_walk = toggle"] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
        // From a value between two words, a step goes to the next word; Delete gives the default.
        super::act_on_own(&mut s, k("ds_rumble"), RIGHT);
        assert_eq!(s.menu.own_text(k("ds_rumble")), "50");
        for key in ["ds_rumble", "mnk_steer_ramp", "mnk_walk"] {
            super::act_on_own(&mut s, k(key), super::DEFAULT);
            assert_eq!(s.menu.own_text(k(key)), OWN[k(key)].words[OWN[k(key)].default]);
        }
        let _ = std::fs::remove_file(&path);
    }

    /// 19/12: what each own option takes from the file, as the contract with the launcher says.
    #[test]
    fn valores_do_contrato_do_lancador() {
        use super::{OWN, own_index, own_value};
        let v = |key: &str, text: &str| own_value(&OWN[own_index(key).unwrap()], text);
        let is = |key: &str, text: &str, want: &str| assert_eq!(v(key, text), Some(Some(want.to_owned())), "{key} = {text}");
        for w in ["pad", "pc", "both", "off"] {
            is("ds_audio_route", w, w);
        }
        is("ds_audio_route", " PAD ", "pad");
        is("ds_audio_content", "calls_radio", "calls_radio");
        is("ds_speaker_volume", "37", "37");
        is("ds_speaker_volume", "80%", "80");
        is("ds_lightbar_color", "ff0080", "FF0080");
        is("ds_lightbar_color", "0040ff", "0040FF");
        is("ds_lightbar_brightness", "5", "5");
        is("ds_trigger_strength", "60", "60");
        is("mnk_sensitivity", "1", "1.0");
        is("mnk_sensitivity", "1.35", "1.35");
        is("prompts_style", "xbox", "xbox");
        is("mnk_auto_sprint", "on", "on");
        for key in ["pad_dead_left", "pad_dead_right"] {
            is(key, "game", "game");
            is(key, "10", "10");
            is(key, "33", "33");
            assert_eq!((v(key, "51"), v(key, "nan")), (None, None), "{key}");
        }
        assert_eq!((super::word_dead("game"), super::word_dead("0"), super::word_dead("33")), (None, Some(0), Some(33)));
        is("pad_look_sens", "1.35", "1.35");
        assert_eq!(v("pad_look_sens", "0.1"), None);
        is("pad_look_curve", "precise", "precise");
        is("pad_invert_y", "on", "on");
        is("pad_source", "native", "native");
        assert_eq!(v("ds_audio_route", "default"), Some(None));
        for (key, bad) in [("ds_audio_route", "tv"), ("ds_speaker_volume", "101"), ("ds_speaker_volume", "-1"), ("ds_lightbar_color", "FF00"), ("ds_lightbar_color", "nothex"), ("ds_trigger_strength", "10"), ("mnk_sensitivity", "nan"), ("ds_police", "2")] {
            assert_eq!(v(key, bad), None, "{key} = {bad}");
        }
    }

    /// M-F4: the list of every value: 8 shown, PgUp and PgDn by 10, Home,
    /// End, a letter jumps; A sets the value, B closes the list alone.
    #[test]
    fn lista_suspensa_pgup_pgdn_letra() {
        use super::{CONFIRM, FIRST, LAST, ListOf, NEXT_PAGE, PREV_PAGE, ValueList};
        let names: Vec<String> = (0..30).map(|i| format!("{}{i:02}", ["Adder", "Banshee", "Comet", "Dukes", "Elegy"][i / 6])).collect();
        let mut l = ValueList::new(ListOf::Own(0), names, 0);
        assert!(l.act(NEXT_PAGE));
        assert_eq!((l.chosen, l.first), (10, 3), "10 down, 8 shown");
        assert!(l.act(LAST));
        assert_eq!((l.chosen, l.first), (29, 22));
        assert!(l.act(PREV_PAGE));
        assert_eq!(l.chosen, 19);
        assert!(l.act(FIRST));
        assert_eq!((l.chosen, l.first), (0, 0));
        assert!(l.act(UP), "at the top it stays");
        assert_eq!(l.chosen, 0);
        let t0 = std::time::Instant::now();
        l.typed('c', t0);
        assert_eq!(l.chosen, 12, "the first Comet");
        l.typed('O', at(t0, 100));
        assert_eq!(l.chosen, 12);
        l.typed('e', at(t0, 2000));
        assert_eq!(l.chosen, 24, "a new word after 900 ms");
        // A on an option of many values opens its list; A sets; B closes the list alone.
        let _globals = crate::settings::test_globals();
        let queued = super::super::QUEUED.load(std::sync::atomic::Ordering::Relaxed);
        let (mut s, path) = art_state("lista");
        let o = s
            .opts
            .iter()
            .position(|o| o.def.target.in_block() && o.def.choices.len() + 1 >= super::LIST_FROM && tab_of(o.def.key) >= super::FIRST_SETTINGS_TAB)
            .expect("an option of many values");
        let tab = tab_of(s.opts[o].def.key);
        s.menu.tab = tab;
        s.menu.open = true;
        s.menu.cursor[tab] = super::on_tab(&s, tab).iter().position(|&i| i == o).unwrap() + super::preset_rows(tab);
        let _ = super::act_on(&mut s, CONFIRM);
        assert!(s.menu.list.is_some() && super::text_capture(), "opened, taking letters");
        let _ = super::act_on(&mut s, DOWN);
        let _ = super::act_on(&mut s, super::BACK);
        assert!(s.menu.list.is_none() && s.menu.open, "B closed the list, not the menu");
        assert_eq!(s.opts[o].wanted, None);
        let _ = super::act_on(&mut s, CONFIRM);
        let _ = super::act_on(&mut s, DOWN);
        let _ = super::act_on(&mut s, DOWN);
        let _ = super::act_on(&mut s, CONFIRM);
        assert!(s.menu.list.is_none() && !super::text_capture());
        assert_eq!(s.opts[o].wanted, Some(1), "the second value after the default");
        // Held, a direction repeats faster after a second.
        let (mut repeat, mut was, mut times) = (None, 0, Vec::new());
        for n in 0..150 {
            if super::acts(DOWN, was, &mut repeat, at(t0, n * 10), |_| true) & DOWN != 0 {
                times.push(n * 10);
            }
            was = DOWN;
        }
        let late: Vec<u64> = times.windows(2).filter(|w| w[0] >= 1100).map(|w| w[1] - w[0]).collect();
        assert!(!late.is_empty() && late.iter().all(|&d| d <= 30), "{times:?}");
        let _ = std::fs::remove_file(&path);
        super::super::QUEUED.store(queued, std::sync::atomic::Ordering::Relaxed);
    }

    /// M-F3: the menu's own options are read from the file and set at once
    /// at the start, written when changed, and each is a key of the menu's.
    #[test]
    fn controles_gravados_e_aplicados_na_abertura() {
        use super::{OWN, OWN_KEYS, own_index};
        use crate::modules::gameinput::haptics::live as speaker;
        let _alone = speaker::test_alone();
        let file = super::file::File::parse("[menu]\nds_speaker_volume = 25\nds_audio_route = both\nmnk_aim_mult = 1.5\nmenu_scale = 125%\nds_rumble = nonsense\n");
        let m = super::Menu::from_file(&file);
        let k = |key: &str| own_index(key).unwrap();
        assert_eq!(m.own_text(k("ds_speaker_volume")), "25");
        assert_eq!(m.own_text(k("mnk_aim_mult")), "1.5");
        assert_eq!(m.own_at(k("ds_rumble")), OWN[k("ds_rumble")].default, "not a value: the default");
        assert_eq!(m.scale_opacity(), (1.25, 1.0));
        assert_eq!(speaker::volume_set(), Some(25), "set at the start");
        assert_eq!(speaker::route(), Some(speaker::Route::Both));
        // Changed on its line: set and written.
        let (mut s, path) = art_state("controles");
        s.menu.tab = CONTROL_TAB;
        let v = k("ds_audio_route");
        super::own_set(&mut s, v, Some("pad"));
        super::act_on_own(&mut s, v, RIGHT);
        assert_eq!(speaker::route(), Some(speaker::Route::Pc), "stepped on");
        assert!(s.file.entries().any(|e| e.key == "ds_audio_route" && e.value == "pc"));
        super::act_on_own(&mut s, v, super::DEFAULT);
        assert_eq!((speaker::route(), s.menu.own[v].clone()), (None, None));
        speaker::set_volume(None);
        // Every own key is the menu's, in the default file at default, and has one choice a word.
        let default = super::file::File::parse(&super::file::default_text());
        for (o, key) in OWN.iter().zip(OWN_KEYS) {
            assert_eq!(o.key, key);
            assert!(crate::settings::MENU_KEYS.contains(&key), "{key}");
            assert!(default.entries().any(|e| e.key == key && e.value == "default"), "{key} in the default file");
            assert!(o.default < o.words.len());
            for (at, w) in o.words.iter().enumerate() {
                assert_eq!(super::own_value(o, w), Some(Some((*w).to_owned())), "{key} {w}");
                assert_eq!(super::own_place(o, w), at, "{key} {w}");
            }
        }
        let _ = std::fs::remove_file(&path);
    }

    /// M-F5: the shortcuts page.
    #[test]
    fn pagina_de_atalhos() {
        // The shortcuts page: a line for each, none to step.
        let lines = super::shortcut_lines("f11");
        assert!(lines.len() >= 9 && lines.iter().all(|l| !l.steps && !l.header));
        assert!(lines.iter().any(|l| l.value == "F10") && lines.iter().any(|l| l.value == "Alt+Enter"));
    }

    /// M-F8: the Mods tab's last line is the small window's, chosen past the
    /// last mod and before the first.
    #[test]
    fn linha_da_janelinha_no_fim_dos_mods() {
        let (mut s, path) = art_state("janelinha-agora");
        s.menu.open = true;
        s.menu.tab = MODS_TAB;
        let rows = s.menu.mod_rows(false).len();
        let (lines, _) = super::mod_lines(&s);
        assert_eq!(lines.len(), rows + 1);
        assert_eq!(lines[rows].label, larp_core::i18n::text("mods.window_now.label"));
        s.menu.cursor[MODS_TAB] = 0;
        super::act_on_mods(&mut s, UP);
        assert_eq!(s.menu.cursor[MODS_TAB], rows, "up from the first");
        assert_eq!(super::mod_lines(&s).1, rows);
        super::act_on_mods(&mut s, super::CONFIRM);
        assert!(s.menu.note.is_some());
        super::act_on_mods(&mut s, DOWN);
        assert_eq!(s.menu.cursor[MODS_TAB], 0, "down from it: the first");
        // (The extreme tab has none.)
        s.menu.tab = EXTREME_TAB;
        assert_eq!(super::mod_lines(&s).0.len(), s.menu.mod_rows(true).len());
        let _ = std::fs::remove_file(&path);
    }
}
