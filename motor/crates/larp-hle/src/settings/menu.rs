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
//! Left and right change the chosen option. One that takes effect at once is
//! set as it changes. One that has the title make its picture again, which
//! can hold the game for seconds, or that waits for a restart, is set with
//! A or Enter: going past its values sets none of them.
//!
//! F12 or Y, twice, starts the game again with what the file now says: the
//! menu closes, the title is suspended and its saves waited for
//! ([`super::restart_now`]), the process ends with [`RESTART_CODE`], and
//! what started it starts it anew.

use std::time::{Duration, Instant};

use larp_game::settings::{Page, Setting, Target, When};
use larp_gpu::menu::{self, Icon, Line, Screen, Tab};
use larp_gpu::overlay::Tone;

use super::{Pick, QUEUED, State, file, save, state};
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

/// The process's exit code that asks for the game to be started again
/// (`Jogar-BaseNova-SeriesX.cmd` does): the settings API's.
use super::RESTART_CODE;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);

/// The tab of the mods ([`crate::mods`]): the first, and the one the menu
/// opens on. Its lines are no options of the file's.
const MODS_TAB: usize = 0;
/// The tab of the pad's chord that opens the menu ([`chord`]): its lines are
/// the menu's own keys of the file ([`CHORD_KEY`], [`HOLD_KEY`]).
const CONTROL_TAB: usize = 1;
/// FAVELA: the tab of the gameplay mechanics (Mecânicas): the first-person view and every
/// mechanic of `crate::mechanics` (`larp_game::settings::is_mechanic`), options of the file's.
const MECHANICS_TAB: usize = 2;
/// The first tab of the graphics settings ([`settings_tab_of`] counts from it).
const FIRST_SETTINGS_TAB: usize = 3;

/// The menu's own keys in the settings file (`file::MENU_SECTION`): the
/// pad's chord ([`chord::parse`]) and how long it is held, in ms.
pub(super) const CHORD_KEY: &str = "menu_chord";
pub(super) const HOLD_KEY: &str = "menu_chord_hold";
/// The mods kept on top of the mods' tab ([`crate::mods::parse_favorites`]).
pub(super) const FAVORITES_KEY: &str = "mods_favorites";

/// The lines of the Controle tab: the chord, its recording, its hold, the key.
const CONTROL_ROWS: usize = 4;
const ROW_CHORD: usize = 0;
const ROW_RECORD: usize = 1;
const ROW_HOLD: usize = 2;

/// The tabs: each's name (a key of the locales) and picture.
const TABS: [(&str, Icon); 12] = [
    ("menu.tab.mods", Icon::Mods),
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

/// The tab an option is in, by its key: a gameplay mechanic's in Mecânicas, else by
/// [`settings_tab_of`] (an option not named there is in the picture's).
fn tab_of(key: &str) -> usize {
    if larp_game::settings::is_mechanic(key) {
        return MECHANICS_TAB;
    }
    FIRST_SETTINGS_TAB + settings_tab_of(key)
}

/// [`tab_of`] among the tabs of the settings alone (the first of them 0).
fn settings_tab_of(key: &str) -> usize {
    match key {
        "upscaler"
        | "upscaler_mode"
        | "upscaler_sharpening"
        | "frame_generation"
        | "frame_generation_target"
        | "frame_generator"
        | "frame_generation_backend"
        | "dlss5"
        | "reflex"
        | "frame_warp"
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
        | larp_game::settings::TRAFFIC_DENSITY_KEY => 3,
        "texture_detail" | "texture_quality" | "decoration_resolution_shift" | "max_tex_upgrades_per_frame"
        | "texture_streaming_quality" | "manual_mip_bias" => 4,
        k if k.starts_with("tex_lod_scale_") || k.ends_with("_max_texture_quality") => 4,
        "particle_quality" | "deepsurface_quality" => 5,
        k if k.starts_with("water_") || k.starts_with("volumetrics_") => 5,
        "bvh_quality" | larp_game::settings::HOST_RT_KEY => 6,
        k if k.starts_with("rt_") => 6,
        "console" | "frame_rate" | "desired_fps" | "sync_interval" | "graphics_quality_preset" | "async_compute_enabled"
        | "transfer_queues_enabled" | "vrs_enabled" => 7,
        "fps_counter" | "resolution" | "display_mode" | "language" => 8,
        _ => 1,
    }
}

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    tab: usize,
    /// Per tab: the option the cursor is on.
    cursor: [usize; TABS.len()],
    /// While a value is being chosen and not set: its index in the option's
    /// picks (0 the default).
    edit: Option<usize>,
    /// The restart was asked for once: a second time makes it.
    restart: bool,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing until all is let go.
    swallow: bool,
    /// A line for the next screen (a refused change).
    note: Option<String>,
    /// A chord of the player's own is being recorded (the Controle tab).
    capture: Option<chord::Capture>,
    /// The seconds the recording last showed as left.
    capture_left: u64,
    /// The mods kept on top of their tab, by their place in
    /// [`crate::mods::MODS`]; `None`: the default ones.
    favorites: Option<Vec<usize>>,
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
        Menu { favorites, ..Menu::default() }
    }

    /// The mods kept on top of their tab.
    fn favorites(&self) -> Vec<usize> {
        self.favorites.clone().unwrap_or_else(crate::mods::default_favorites)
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
    s.menu.held = held;
    if s.menu.capture.is_some() {
        capture_input(s, pressed, raw);
        return true;
    }
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.swallow = false;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        if s.menu.swallow && anything {
            return true;
        }
        s.menu.swallow = false;
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            if repeats(s.menu.tab, d) {
                act |= d;
            }
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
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
    true
}

/// Whether direction `d`, held, repeats on tab `tab`: on the mods' tab
/// left and right do a mod (a vehicle, a weather, a teleport), and on the
/// Controle tab they change the chord that opens the menu, so on both they
/// act on a new press only; up and down repeat everywhere.
fn repeats(tab: usize, d: u32) -> bool {
    (tab != MODS_TAB && tab != CONTROL_TAB) || d & (UP | DOWN) != 0
}

fn close(s: &mut State) {
    stop_capture(s);
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.restart = false;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = true;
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
        s.menu.edit = None;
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
    let tabs = TABS.len();
    if act & (PREV_PAGE | NEXT_PAGE) != 0 {
        s.menu.edit = None;
        s.menu.tab = (s.menu.tab + if act & NEXT_PAGE != 0 { 1 } else { tabs - 1 }) % tabs;
        return;
    }
    let tab = s.menu.tab;
    if tab == MODS_TAB {
        return act_on_mods(s, act);
    }
    if tab == CONTROL_TAB {
        return act_on_control(s, act);
    }
    let list = on_tab(s, tab);
    let at = s.menu.cursor[tab].min(list.len().saturating_sub(1));
    if act & BACK != 0 {
        if s.menu.edit.take().is_none() {
            close(s);
        }
        return;
    }
    let Some(&o) = list.get(at) else { return };
    if act & (UP | DOWN) != 0 {
        s.menu.edit = None;
        s.menu.cursor[tab] = (at + if act & DOWN != 0 { 1 } else { list.len() - 1 }) % list.len();
        return;
    }
    if let Some(var) = s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
        s.menu.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[&var]));
        return;
    }
    let stands = index(s.opts[o].wanted);
    if act & DEFAULT != 0 {
        s.menu.edit = None;
        change(s, o, None);
    } else if act & (LEFT | RIGHT) != 0 {
        let n = s.opts[o].def.choices.len() + 1;
        let to = (s.menu.edit.unwrap_or(stands) + if act & RIGHT != 0 { 1 } else { n - 1 }) % n;
        if s.opts[o].when(s.live) == When::Now {
            change(s, o, pick(to));
        } else {
            s.menu.edit = (to != stands).then_some(to);
        }
    } else if act & CONFIRM != 0
        && let Some(e) = s.menu.edit.take()
    {
        change(s, o, pick(e));
    }
}

/// The actions on the tab of the mods: up and down move from mod to mod
/// (past the groups' names), A (or left and right, pressed anew: held, they
/// do not repeat here, [`repeats`]) switches the chosen mod or does it once,
/// X switches all off, R3 (Insert) pins it to the favourites on top or takes
/// it out (written to the file at once).
fn act_on_mods(s: &mut State, act: u32) {
    use crate::mods::{Row, favorites_text, mod_row, next_mod_row, rows, toggle_favorite};
    use larp_core::i18n::{format, text};
    if act & BACK != 0 {
        close(s);
        return;
    }
    let mut favorites = s.menu.favorites();
    let list = rows(&favorites);
    let at = mod_row(&list, s.menu.cursor[MODS_TAB]);
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[MODS_TAB] = next_mod_row(&list, at, act & DOWN != 0);
        return;
    }
    let Some(&Row::Mod(i)) = list.get(at) else {
        return;
    };
    if act & PIN != 0 {
        let pinned = toggle_favorite(&mut favorites, i);
        write_own(s, FAVORITES_KEY, &favorites_text(&favorites));
        // The cursor stays on the mod, wherever it went.
        let list = rows(&favorites);
        s.menu.cursor[MODS_TAB] = list.iter().position(|r| *r == Row::Mod(i)).unwrap_or(0);
        s.menu.favorites = Some(favorites);
        let label = text(&format!("mods.{}.label", crate::mods::MODS[i].key)).to_owned();
        s.menu.note = Some(format(if pinned { "mods.note.pinned" } else { "mods.note.unpinned" }, &[&label]));
    } else if act & DEFAULT != 0 {
        let off = crate::mods::all_off();
        s.menu.note = Some(format("mods.note.all_off", &[&off]));
    } else if act & (CONFIRM | LEFT | RIGHT) != 0
        && let Err(why) = crate::mods::press(i)
    {
        s.menu.note = Some(text(mod_state_text(why)).to_owned());
    }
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
    let at = s.menu.cursor[CONTROL_TAB].min(CONTROL_ROWS - 1);
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[CONTROL_TAB] = (at + if act & DOWN != 0 { 1 } else { CONTROL_ROWS - 1 }) % CONTROL_ROWS;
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
    let saved = match save(&s.path, &s.file.text()) {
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
    };
    let record = match &s.menu.capture {
        Some(c) => format("controle.record.listening", &[&c.left_s(chord::now_ms())]),
        None => text("controle.record.value").to_owned(),
    };
    let hold = match chord::hold_ms() {
        0 => text("controle.hold.now").to_owned(),
        ms => format("controle.hold.ms", &[&ms]),
    };
    vec![
        line("open", chord_value(chord::chord(), sony), pad.clone()),
        line("record", record, pad),
        line("hold", hold, String::new()),
        line("key", "F10".to_owned(), String::new()),
    ]
}

/// The mods as lines of the screen, in the tab's rows (the favourites on
/// top, then the groups, [`crate::mods::rows`]), and the chosen line.
fn mod_lines(s: &State) -> (Vec<Line>, usize) {
    use crate::mods::{Kind, Row, State as Mod};
    use larp_core::i18n::text;
    let favorites = s.menu.favorites();
    let list = crate::mods::rows(&favorites);
    let shown = crate::mods::shown();
    let lines = list
        .iter()
        .filter_map(|row| match *row {
            Row::Header(key) => Some(Line {
                label: text(key).to_owned(),
                value: String::new(),
                choosing: false,
                about: String::new(),
                status: String::new(),
                seal: String::new(),
                tone: Tone::Heading,
                header: true,
            }),
            Row::Mod(i) => shown.get(i).map(|m| Line {
                label: text(&format!("mods.{}.label", m.key)).to_owned(),
                value: text(match (m.kind, m.on) {
                    (Kind::Once, _) => "mods.value.once",
                    (Kind::Switch, true) => "menu.choice.on",
                    (Kind::Switch, false) => "menu.choice.off",
                })
                .to_owned(),
                choosing: false,
                about: text(&format!("mods.{}.about", m.key)).to_owned(),
                status: text(mod_state_text(m.state)).to_owned(),
                seal: text(if favorites.contains(&i) { "mods.seal.pinned" } else { "mods.seal.unpinned" }).to_owned(),
                tone: match m.state {
                    Mod::Ready => Tone::Now,
                    Mod::Waiting | Mod::NoTitle => Tone::Later,
                    Mod::Off | Mod::OtherBuild => Tone::Fixed,
                },
                header: false,
            }),
        })
        .collect();
    (lines, crate::mods::mod_row(&list, s.menu.cursor[MODS_TAB]))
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
    let saved = match save(&s.path, &s.file.text()) {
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
    }
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}{}",
        def.key,
        was,
        opt.text(to),
        super::api::follow_said(followed)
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

/// Option `o` as a line of the screen; `edit`, the value being chosen.
fn line(s: &State, o: usize, edit: Option<usize>) -> Line {
    let opt = &s.opts[o];
    let mut line = Line {
        label: setting_label(opt.def).to_owned(),
        value: opt.display_text(edit.map_or(opt.wanted, pick)),
        choosing: edit.is_some(),
        about: setting_about(opt.def).to_owned(),
        status: String::new(),
        seal: String::new(),
        tone: Tone::Now,
        header: false,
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

/// The screen for the menu as it stands, shown from the next present.
fn show(s: &State) {
    use larp_core::i18n::{format, text};
    let tab = s.menu.tab;
    let mods = tab == MODS_TAB;
    let control = tab == CONTROL_TAB;
    let list = if mods || control { Vec::new() } else { on_tab(s, tab) };
    let (lines, at): (Vec<Line>, usize) = if mods {
        mod_lines(s)
    } else {
        let lines: Vec<Line> = if control {
            control_lines(s)
        } else {
            let at = s.menu.cursor[tab].min(list.len().saturating_sub(1));
            list.iter().enumerate().map(|(i, &o)| line(s, o, s.menu.edit.filter(|_| i == at))).collect()
        };
        let at = s.menu.cursor[tab].min(lines.len().saturating_sub(1));
        (lines, at)
    };
    let note = if let Some(note) = &s.menu.note {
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
        tabs: TABS.iter().map(|&(name, icon)| Tab { name: text(name).to_owned(), icon }).collect(),
        tab,
        lines,
        at,
        note,
        hints: format!(
            "{}    {}",
            text(if mods {
                "menu.hints.mods"
            } else if control {
                "menu.hints.controle"
            } else if s.menu.edit.is_some() {
                "menu.hints.edit"
            } else {
                "menu.hints.browse"
            }),
            open_hint()
        ),
    });
}

#[cfg(test)]
mod tests {
    use super::{
        CONTROL_ROWS, CONTROL_TAB, DOWN, LEFT, MECHANICS_TAB, MODS_TAB, RIGHT, TABS, UP, chord, chord_choices, chord_value, hold_choices,
        mod_state_text, next_in, parse_hold, repeats, tab_of,
    };
    use larp_game::settings::SETTINGS;

    #[test]
    fn every_tab_has_options_and_every_name_a_text() {
        for (tab, (name, _)) in TABS.iter().enumerate() {
            // (the mods' tab has the mods and the Controle tab the pad's chord, not options of the file's)
            assert!(
                tab == MODS_TAB || tab == CONTROL_TAB || SETTINGS.iter().any(|s| tab_of(s.key) == tab),
                "{name} has no option"
            );
            assert!(larp_core::i18n::lookup(name).is_some(), "{name} has no text");
        }
        assert!(SETTINGS.iter().all(|s| tab_of(s.key) != MODS_TAB && tab_of(s.key) != CONTROL_TAB));
        assert_eq!(tab_of("rt_local_shadows"), 9);
        assert_eq!(tab_of("shadow_soft_shadows"), 5);
        assert_eq!(tab_of("vehicle_max_texture_quality"), 7);
        assert_eq!(tab_of("gamma"), 4);
        assert_eq!(tab_of("resolution"), 11);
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
        for tab in [MODS_TAB, CONTROL_TAB] {
            assert!(!repeats(tab, LEFT) && !repeats(tab, RIGHT));
            assert!(repeats(tab, UP) && repeats(tab, DOWN));
        }
        // Elsewhere every direction repeats, as before.
        for tab in (0..TABS.len()).filter(|&t| t != MODS_TAB && t != CONTROL_TAB) {
            assert!([UP, DOWN, LEFT, RIGHT].iter().all(|&d| repeats(tab, d)), "{tab}");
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
        assert_eq!(CONTROL_ROWS, 4);
        for key in [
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
}
