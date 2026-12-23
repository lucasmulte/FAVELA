//! 22/12: the "Meu controle" tab: the player's own pad, or keyboard and
//! mouse, drawn (`larp_gpu::menu::desenho`), with what each button does, and
//! each one changed there: chosen by a click, by ‹ ›, or by pressing it, its
//! action taken from a list. The same map ([`mapa`]), the same file and the
//! same drawings as the launcher's page. A button already in use is said
//! before anything changes, with the exchange as the first answer; every
//! change can be undone, and the menu itself always opens and moves with the
//! pad's own buttons, whatever was changed.
//!
//! `LARP_F10_DESENHO`: `1` there, `0` not there at all, else [`BY_DEFAULT`].

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_core::i18n::{format, lookup, text};
use larp_gpu::menu::Line;
use larp_gpu::menu::desenho::{Drawing, Light, Part, model as drawing_of};
use larp_gpu::overlay::Tone;

use super::{
    BACK, CONFIRM, DEFAULT, DOWN, HintDevice, LEFT, ListOf, MY_PAD_TAB, RIGHT, State, UP, ValueList, close, hint_device, set_list,
};
use crate::modules::gameinput::mnk::{self, Down};
use crate::modules::gameinput::sdl::{PadFamily, pads_info};
use mapa::{ACTS, BACKS, BUTTONS, FOOT, Map, SEATS, act_at, acts, assign, key_name, lost_anywhere, lost_needed, ready, same_key};

mod mapa;
#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    /// The tab there or not, for a test's own thread.
    static FORCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// The tab without `LARP_F10_DESENHO`: there (the owner's word, 23/12; the row
/// of `docs/environment-variables.md` says the same).
const BY_DEFAULT: bool = true;

/// What `LARP_F10_DESENHO` asks.
fn asked(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => BY_DEFAULT,
    }
}

/// Whether the tab is there. (A test says it for its own thread, whatever the
/// default is.)
pub(super) fn on() -> bool {
    #[cfg(test)]
    return FORCED.get().unwrap_or(false);
    #[cfg(not(test))]
    {
        static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| asked(std::env::var("LARP_F10_DESENHO").ok().as_deref()));
        *ON
    }
}

/// The tab is on the screen: the poll says what is held ([`my_pad_down`]).
static SHOWN: AtomicBool = AtomicBool::new(false);
static HELD: Mutex<Down> = Mutex::new(Down { pad: Vec::new(), keys: Vec::new() });

pub(crate) fn my_pad_shown() -> bool {
    SHOWN.load(Relaxed)
}

pub(crate) fn my_pad_down(down: Down) {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = down;
}

/// The pads drawn, by their folder, and the keyboard with its mouse, last.
const MODELS: [&str; 7] = ["dualsense", "dualsense-edge", "ds4", "xbox", "xbox-elite", "padrao", KEYBOARD];
const KEYBOARD: &str = "teclado";
const MOUSE: &str = "mouse";

/// How long "press it" waits, and how often the pad plugged in is looked at.
const LISTENS: Duration = Duration::from_secs(8);
/// Esc held this long is not the key chosen, but out of here.
const ESC_LEAVES: Duration = Duration::from_millis(700);
const LOOKS: Duration = Duration::from_millis(500);
/// How many changes can be undone.
const MOST_UNDO: usize = 50;

/// What the open list asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Asks {
    /// What the chosen button does: every action of the seat.
    #[default]
    Action,
    /// The action of that place in the list is another button's: change them
    /// over, both, or neither.
    Taken(usize),
    Ready,
}

/// A press being waited for. It is taken once let go, alone: so two at once
/// are a way out for who has only a pad, and what was pressed is not held any
/// more when the list opens (it would act on it).
#[derive(Debug, Clone, PartialEq)]
struct Listens {
    until: Instant,
    /// What was held when it began was let go.
    armed: bool,
    /// The part down now, and since when.
    part: Option<(String, Instant)>,
}

/// The tab, as it stands.
#[derive(Debug, Default)]
pub(super) struct Page {
    map: Map,
    /// The file's text `map` was read from; `None`: not read yet.
    text: Option<String>,
    /// The file is there and could not be read: nothing is written over it.
    unread: bool,
    model: usize,
    /// The model was chosen by the player: a pad plugged in does not change it.
    by_hand: bool,
    seat: usize,
    /// The part chosen on a pad and on the keyboard, by its name.
    button: String,
    key: String,
    undo: Vec<String>,
    asks: Asks,
    /// Waiting for the button or key to be pressed.
    listens: Option<Listens>,
    /// The keyboard drawn is the ABNT2 one, where the player said which.
    abnt2: Option<bool>,
    down: Down,
    looked: Option<Instant>,
    visited: bool,
    #[cfg(test)]
    file: Option<PathBuf>,
}

/// The tab's lines, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Model,
    Seat,
    Part,
    Press,
    PartBack,
    Ready,
    Sticks,
    Layout,
    Undo,
    SeatBack,
    AllBack,
}

/// Where [`Row::Part`] is, the line the tab opens on.
const PART_ROW: usize = 3;

impl Page {
    fn pad(&self) -> bool {
        MODELS[self.model] != KEYBOARD
    }

    fn rows(&self) -> [Row; 10] {
        let own = if self.pad() { Row::Sticks } else { Row::Layout };
        // (23/12: the presets before the button, seen under the drawing as the tab opens; after it they were only seen by scrolling.)
        [Row::Model, Row::Seat, Row::Ready, Row::Part, Row::Press, Row::PartBack, own, Row::Undo, Row::SeatBack, Row::AllBack]
    }

    /// The drawings of the model chosen.
    fn boards(&self) -> Vec<String> {
        if self.pad() {
            return vec![MODELS[self.model].to_owned()];
        }
        let abnt2 = self.abnt2.unwrap_or_else(windows_has_abnt2);
        vec![if abnt2 { "teclado-abnt2" } else { "teclado-us" }.to_owned(), MOUSE.to_owned()]
    }

    /// Every part drawn, by its board and name; without the drawings' files,
    /// the names there are.
    fn parts(&self) -> Vec<(usize, String)> {
        let mut all = Vec::new();
        for (board, name) in self.boards().iter().enumerate() {
            if let Some(model) = drawing_of(name) {
                all.extend(model.places.iter().map(|p| (board, p.part.clone())));
            }
        }
        if all.is_empty() {
            if self.pad() {
                let backs = if matches!(MODELS[self.model], "dualsense-edge" | "xbox-elite") { &BACKS[..] } else { &[] };
                all.extend(BUTTONS.iter().chain(backs).map(|b| (0, (*b).to_owned())));
            } else {
                all.extend(mapa::every_key().map(|k| (0, k)));
            }
        }
        all
    }

    /// The parts that can be given something to do, in the order ‹ › goes
    /// through them: a pad's as its buttons are named, the keys by rows.
    fn pickable(&self) -> Vec<String> {
        let parts = self.parts();
        if self.pad() {
            return BUTTONS.iter().chain(&BACKS).filter(|b| parts.iter().any(|(_, p)| p == *b)).map(|b| (*b).to_owned()).collect();
        }
        let boards = self.boards();
        let mut keys: Vec<((usize, i32, i32), String)> = parts
            .into_iter()
            .filter(|(_, p)| key_name(input_of(p)).is_some())
            .enumerate()
            .map(|(n, (board, p))| {
                let area = boards.get(board).and_then(|b| drawing_of(b)).and_then(|m| m.place(&p).map(|x| x.area));
                let at = area.map_or((0, n as i32), |[x, y, w, h]| (((y + h / 2.0) * 9.0).round() as i32, ((x + w / 2.0) * 1000.0) as i32));
                ((board, at.0, at.1), p)
            })
            .collect();
        keys.sort();
        keys.into_iter().map(|(_, p)| p).collect()
    }

    fn part(&self) -> &str {
        if self.pad() { &self.button } else { &self.key }
    }

    fn set_part(&mut self, part: &str) {
        let to = if self.pad() { &mut self.button } else { &mut self.key };
        *to = part.to_owned();
    }

    /// What `part` does, by the places of [`Page::actions`].
    fn does(&self, part: &str) -> Vec<usize> {
        let actions = self.actions();
        if self.pad() {
            let does = self.map.does(self.seat, part);
            (0..actions.len()).filter(|&n| does.contains(&act_at(actions[n]).control)).collect()
        } else {
            let does = self.map.key_does(self.seat, input_of(part));
            (0..actions.len()).filter(|&n| does.contains(&actions[n])).collect()
        }
    }

    /// The actions there are to choose from: a pad's are the game's own
    /// buttons, by what each does in the seat; the keys' are the seat's.
    fn actions(&self) -> Vec<usize> {
        let section = if self.pad() { "pad" } else { SEATS[self.seat] };
        let mut all: Vec<usize> = acts().filter(|(_, a)| a.section == section).map(|(n, _)| n).collect();
        if self.pad() {
            all.sort_by_key(|&n| BUTTONS.iter().position(|b| *b == ACTS[n].control));
        }
        all
    }

    fn action_name(&self, act: usize) -> String {
        let a = act_at(act);
        if !self.pad() {
            let said = |section: &str| lookup(&format!("my_pad.a.{section}.{}", a.control.to_ascii_lowercase())).map(str::to_owned);
            // (What a vehicle has from on foot: the pause and the look by
            // their names, the others by the button the game has them on.)
            let as_on_foot = || (a.control == "Menu" || a.control.starts_with("Look")).then(|| said("foot")).flatten();
            return said(a.section).or_else(as_on_foot).unwrap_or_else(|| format("my_pad.original", &[&both_names(a.control)]));
        }
        let named = lookup(&format!("my_pad.a.{}.{}", SEATS[self.seat], a.control.to_ascii_lowercase()));
        match named {
            Some(name) => name.to_owned(),
            None if a.control == "Menu" => text("my_pad.a.foot.menu").to_owned(),
            // (Where the game's own word is not known: the button it was made for.)
            None => format("my_pad.original", &[&self.part_name(a.control)]),
        }
    }

    /// What is printed on a part.
    fn part_name(&self, part: &str) -> String {
        if !self.pad() {
            let input = input_of(part);
            return match lookup(&format!("my_pad.k.{}", input.to_ascii_lowercase())) {
                Some(name) => name.to_owned(),
                None => input.strip_prefix("Numpad").map_or_else(|| printed(input), |n| format!("Num {n}")),
            };
        }
        let model = MODELS[self.model];
        match part {
            "DpadUp" => "↑",
            "DpadDown" => "↓",
            "DpadLeft" => "←",
            "DpadRight" => "→",
            "RP1" if model == "xbox-elite" => "P1",
            "RP2" if model == "xbox-elite" => "P2",
            "LP1" if model == "xbox-elite" => "P3",
            "LP2" if model == "xbox-elite" => "P4",
            _ if matches!(model, "xbox" | "xbox-elite" | "padrao") => part,
            "A" => "✕",
            "B" => "○",
            "X" => "□",
            "Y" => "△",
            "LB" => "L1",
            "RB" => "R1",
            "LT" => "L2",
            "RT" => "R2",
            "LS" => "L3",
            "RS" => "R3",
            "Menu" => "Options",
            "View" if model == "ds4" => "Share",
            "View" => "Create",
            "LP1" => text("my_pad.back_left"),
            "RP1" => text("my_pad.back_right"),
            "LP2" => text("my_pad.fn_left"),
            "RP2" => text("my_pad.fn_right"),
            _ => part,
        }
        .to_owned()
    }

    fn does_text(&self, part: &str) -> String {
        let actions = self.actions();
        let names: Vec<String> = self.does(part).into_iter().map(|n| self.action_name(actions[n])).collect();
        if names.is_empty() { text("my_pad.free").to_owned() } else { names.join(", ") }
    }

    /// Whether the part does other than before the player changed it.
    fn part_changed(&self) -> bool {
        let part = self.part();
        if self.pad() { self.map.button_changed(self.seat, part) } else { self.map.key_changed(self.seat, input_of(part)) }
    }

    fn seat_changed(&self) -> bool {
        if self.pad() { self.map.pad_changed(self.seat) } else { self.map.keys_changed(self.seat) }
    }

    /// The first button or key on more than one action, said.
    fn conflict(&self) -> Option<String> {
        let said = |name: String, does: String| format("my_pad.conflict", &[&name, &does]);
        if self.pad() {
            let twice = BUTTONS.iter().chain(&BACKS).find(|b| self.map.does(self.seat, b).len() > 1)?;
            return Some(said(self.part_name(twice), self.does_text(twice)));
        }
        let (key, owners) = self.map.conflicts(self.seat).into_iter().next()?;
        Some(said(self.part_name(&key), owners.iter().map(|&n| self.action_name(n)).collect::<Vec<_>>().join(", ")))
    }

    fn held(&self, part: &str) -> bool {
        if self.pad() { self.down.pad.contains(&part) } else { mnk::key_down(&self.down, part) }
    }
}

/// A button of the game by both makers' names, for who has no pad in sight.
fn both_names(control: &str) -> String {
    let sony = match control {
        "A" => "✕",
        "B" => "○",
        "X" => "□",
        "Y" => "△",
        "LB" => "L1",
        "RB" => "R1",
        "LS" => "L3",
        "RS" => "R3",
        "View" => "Create",
        "DpadUp" => return "↑".to_owned(),
        "DpadDown" => return "↓".to_owned(),
        "DpadLeft" => return "←".to_owned(),
        "DpadRight" => return "→".to_owned(),
        _ => return control.to_owned(),
    };
    format!("{control} · {sony}")
}

/// The key's name in the map: either Shift is the plain one, as in the
/// game's defaults.
fn input_of(part: &str) -> &str {
    match part {
        "LShift" | "RShift" => "Shift",
        "LCtrl" | "RCtrl" => "Ctrl",
        _ => part,
    }
}

/// A key without a name of its own: the letter or sign Windows prints on it.
fn printed(input: &str) -> String {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    if !input.starts_with("0x") {
        return input.to_owned();
    }
    let Some(code) = mnk::key(input) else { return input.to_owned() };
    // SAFETY: a plain query.
    let c = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_CHAR) } & 0xFFFF;
    char::from_u32(c).filter(|c| !c.is_control() && !c.is_whitespace()).map_or_else(|| input.to_owned(), |c| c.to_string())
}

/// Whether Windows' keyboard is the Brazilian ABNT2 one.
fn windows_has_abnt2() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;
    let mut name = [0u16; 9];
    // SAFETY: room for the eight digits and the end, as it asks.
    unsafe { GetKeyboardLayoutNameW(name.as_mut_ptr()) != 0 && String::from_utf16_lossy(&name[..8]) == "00010416" }
}

/// The model of the first pad plugged in, if any.
fn plugged() -> Option<usize> {
    let pad = pads_info().into_iter().next()?;
    let folder = match pad.family {
        PadFamily::DualSense => "dualsense",
        PadFamily::DualSenseEdge => "dualsense-edge",
        PadFamily::DualShock4 => "ds4",
        PadFamily::Xbox if pad.name.to_ascii_lowercase().contains("elite") => "xbox-elite",
        PadFamily::Xbox => "xbox",
        PadFamily::SwitchPro | PadFamily::Generic => "padrao",
    };
    MODELS.iter().position(|m| *m == folder)
}

/// How many models there are to choose: the keyboard's only where the keys
/// press anything in the game.
fn models() -> usize {
    MODELS.len() - usize::from(!keys_play())
}

fn keys_play() -> bool {
    #[cfg(test)]
    if FORCED.get().is_some() {
        return true;
    }
    mnk::enabled()
}

/// The tab entered, or the menu opened on it: the file read, and the pad
/// plugged in drawn.
pub(super) fn arrive(s: &mut State) {
    let shown = s.menu.open && s.menu.tab == MY_PAD_TAB;
    SHOWN.store(shown, Relaxed);
    let page = &mut s.menu.my_pad;
    page.listens = None;
    if s.menu.tab != MY_PAD_TAB {
        return;
    }
    if !page.by_hand {
        let keys = keys_play() && hint_device() == HintDevice::Keyboard;
        page.model = plugged().unwrap_or(if keys { MODELS.len() - 1 } else { 0 });
    }
    page.model = page.model.min(models() - 1);
    reread(page);
    settle_part(page);
    if !page.visited {
        page.visited = true;
        s.menu.cursor[MY_PAD_TAB] = PART_ROW;
    }
}

/// The menu closed: nothing is listened to.
pub(super) fn left(s: &mut State) {
    SHOWN.store(false, Relaxed);
    s.menu.my_pad.listens = None;
    s.menu.my_pad.down = Down::default();
    if s.menu.tab == MY_PAD_TAB {
        my_pad_down(Down::default());
    }
}

/// A part of the model shown is always the chosen one.
fn settle_part(page: &mut Page) {
    let parts = page.pickable();
    if !parts.iter().any(|p| p == page.part()) {
        let first = if page.pad() { "A" } else { "Space" };
        let part = parts.iter().find(|p| *p == first).or(parts.first()).cloned().unwrap_or_default();
        page.set_part(&part);
    }
}

// ---- the file ----

fn text_there(page: &Page) -> std::io::Result<String> {
    #[cfg(test)]
    return match page.file.as_ref().map(std::fs::read_to_string) {
        Some(Ok(text)) => Ok(text),
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(String::new()),
    };
    #[cfg(not(test))]
    {
        let _ = page;
        mnk::bindings_text()
    }
}

/// (A test writes where it says, never the player's own file.)
fn file_of(page: &Page) -> Option<PathBuf> {
    #[cfg(test)]
    return page.file.clone();
    #[cfg(not(test))]
    {
        let _ = page;
        mnk::bindings_to_write()
    }
}

/// The file read again if it changed (the launcher, or a hand): what is
/// there is what is changed from here on.
fn reread(page: &mut Page) {
    match text_there(page) {
        Ok(text) => {
            page.unread = false;
            if page.text.as_ref() != Some(&text) {
                page.map = Map::read(&text);
                page.text = Some(text);
                page.undo.clear();
            }
        }
        Err(e) => {
            if !page.unread {
                tracing::warn!("menu: the bindings' file cannot be read ({e}): nothing is written over it");
            }
            page.unread = true;
        }
    }
}

/// How a file the menu or the launcher wrote begins.
const OURS: &str = "# Teclas do FAVELA.";

/// `text` in the file's place, the one before kept beside it as `.bak`; the
/// engine takes it at once.
fn write(page: &mut Page, text: String) -> Result<(), String> {
    let path = file_of(page).ok_or_else(|| "bindings.ini".to_owned())?;
    let done = (|| -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let beside = |end: &str| {
            let mut name = path.clone().into_os_string();
            name.push(end);
            PathBuf::from(name)
        };
        let put = |bytes: &[u8], at: &PathBuf| -> std::io::Result<()> {
            use std::io::Write;
            // (Written apart and whole before it takes the other's place: a
            // full disk leaves both files as they were, and nothing behind.)
            let new = beside(&format!(".{}.tmp", std::process::id()));
            let made = (|| {
                let mut f = std::fs::File::create(&new)?;
                f.write_all(bytes)?;
                f.sync_all()?;
                drop(f);
                std::fs::rename(&new, at)
            })();
            made.inspect_err(|_| {
                let _ = std::fs::remove_file(&new);
            })
        };
        if path.is_file() {
            let before = std::fs::read(&path)?;
            // (One the player wrote, comments and all, is kept for good beside it.)
            let by_hand = !String::from_utf8_lossy(&before).trim_start_matches('\u{FEFF}').starts_with(OURS);
            let original = beside(".original");
            if by_hand && !before.is_empty() && !original.exists() {
                put(&before, &original)?;
            }
            put(&before, &beside(".bak"))?;
        }
        put(text.as_bytes(), &path)
    })();
    done.map_err(|e| e.to_string())?;
    page.map = Map::read(&text);
    page.text = Some(text);
    // (Seen twice it is taken: no wait of a second for the next look.)
    #[cfg(not(test))]
    for _ in 0..2 {
        mnk::look_at_bindings();
    }
    Ok(())
}

/// A change of the map, written at once, the text before kept for "undo";
/// `made` says why not, where it may not be.
fn change(s: &mut State, said: Option<&str>, made: impl FnOnce(&mut Map) -> Result<(), String>) {
    let page = &mut s.menu.my_pad;
    reread(page);
    if page.unread {
        s.menu.note = Some(text("my_pad.unread").to_owned());
        return;
    }
    let mut map = page.map.clone();
    if let Err(why) = made(&mut map) {
        s.menu.note = Some(why);
        return;
    }
    if map == page.map {
        return;
    }
    // (In every seat, not only the one on the screen: the vehicles have what
    // on foot has.)
    if let Some((pad, seat, control)) = lost_anywhere(&page.map, &map) {
        let name = text(&format!("my_pad.a.foot.{}", control.to_ascii_lowercase())).to_owned();
        let place = text(&format!("my_pad.seat.{}", SEATS[seat])).to_owned();
        let key = if pad { "my_pad.lost_button" } else { "my_pad.lost_key" };
        s.menu.note = Some(format(key, &[&name, &place]));
        return;
    }
    let before = page.text.clone().unwrap_or_default();
    match write(page, map.text()) {
        Ok(()) => {
            page.undo.push(before);
            if page.undo.len() > MOST_UNDO {
                page.undo.remove(0);
            }
            s.menu.note = said.map(str::to_owned);
        }
        Err(why) => s.menu.note = Some(format("my_pad.unsaved", &[&why])),
    }
}

fn undo(s: &mut State) {
    let page = &mut s.menu.my_pad;
    reread(page);
    if page.unread {
        s.menu.note = Some(text("my_pad.unread").to_owned());
        return;
    }
    let Some(before) = page.undo.pop() else { return };
    // (There was no file: one with the defaults, as an empty one is refused.)
    let to = if before.trim().is_empty() { Map::default().text() } else { before.clone() };
    s.menu.note = Some(match write(page, to) {
        Ok(()) => text("my_pad.undone").to_owned(),
        Err(why) => {
            page.undo.push(before);
            format("my_pad.unsaved", &[&why])
        }
    });
}

// ---- the actions ----

/// The actions on the tab.
pub(super) fn act(s: &mut State, act: u32) {
    if act & BACK != 0 {
        close(s);
        return;
    }
    let rows = s.menu.my_pad.rows();
    let at = s.menu.cursor[MY_PAD_TAB].min(rows.len() - 1);
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[MY_PAD_TAB] = (at + if act & DOWN != 0 { 1 } else { rows.len() - 1 }) % rows.len();
        return;
    }
    if act & DEFAULT != 0 {
        part_back(s);
        return;
    }
    if act & (LEFT | RIGHT | CONFIRM) == 0 {
        return;
    }
    // (A goes on, as › does, where there is no list.)
    let next = act & LEFT == 0;
    let step = |at: usize, n: usize| (at + if next { 1 } else { n - 1 }) % n;
    let confirm = act & CONFIRM != 0;
    let page = &mut s.menu.my_pad;
    match rows[at] {
        Row::Model => {
            page.model = step(page.model, models());
            page.by_hand = true;
            settle_part(page);
        }
        Row::Seat => page.seat = step(page.seat, SEATS.len()),
        Row::Part if confirm => open_actions(s),
        Row::Part => {
            let parts = page.pickable();
            let now = parts.iter().position(|p| p == page.part()).unwrap_or(0);
            if let Some(part) = parts.get(step(now, parts.len().max(1))) {
                page.set_part(part);
            }
        }
        Row::Press if confirm => page.listens = Some(Listens { until: Instant::now() + LISTENS, armed: false, part: None }),
        Row::PartBack if confirm => part_back(s),
        Row::Ready => {
            let pad = page.pad();
            page.asks = Asks::Ready;
            let items = ready(pad).iter().map(|r| text(&format!("my_pad.ready.{r}")).to_owned()).collect();
            let list = ValueList::new(ListOf::MyPad, items, page.map.ready_now(pad).unwrap_or(0));
            set_list(s, Some(list));
        }
        Row::Sticks => {
            let (seat, was) = (page.seat, page.map.swapped(page.seat));
            let to = if confirm { !was } else { next };
            change(s, None, |m| {
                m.swap_sticks(seat, to);
                Ok(())
            });
        }
        Row::Layout => page.abnt2 = Some(!page.abnt2.unwrap_or_else(windows_has_abnt2)),
        Row::Undo if confirm => undo(s),
        Row::SeatBack if confirm => {
            let (pad, seat) = (page.pad(), page.seat);
            change(s, Some(text("my_pad.restored")), |m| {
                if pad { m.pad_back(seat) } else { m.keys_back(seat) }
                Ok(())
            });
        }
        Row::AllBack if confirm => change(s, Some(text("my_pad.restored")), |m| {
            *m = Map::default();
            Ok(())
        }),
        _ => {}
    }
}

/// The part chosen alone, back to what it did.
fn part_back(s: &mut State) {
    let page = &s.menu.my_pad;
    let (pad, seat, part) = (page.pad(), page.seat, page.part().to_owned());
    change(s, Some(text("my_pad.restored")), |m| {
        if pad { m.button_back(seat, &part) } else { m.key_back(seat, input_of(&part)) }
        Ok(())
    });
}

/// The list of what the part chosen may do.
fn open_actions(s: &mut State) {
    let page = &mut s.menu.my_pad;
    if page.part().is_empty() {
        return;
    }
    page.asks = Asks::Action;
    let items = page.actions().into_iter().map(|a| page.action_name(a)).collect();
    let list = ValueList::new(ListOf::MyPad, items, page.does(page.part()).first().copied().unwrap_or(0));
    set_list(s, Some(list));
}

/// Item `at` of the open list taken.
pub(super) fn list_set(s: &mut State, at: usize) {
    let page = &mut s.menu.my_pad;
    match std::mem::take(&mut page.asks) {
        Asks::Ready => {
            let pad = page.pad();
            let Some(name) = ready(pad).get(at).copied() else { return };
            change(s, Some(text(&format!("my_pad.ready.{name}.about"))), |m| {
                m.apply_ready(pad, name);
                Ok(())
            });
        }
        Asks::Action => ask_for(s, at),
        Asks::Taken(action) if at < 2 => give(s, action, at == 0),
        Asks::Taken(_) => {}
    }
}

/// The part chosen is asked to do the action at `at`: done at once where
/// nothing else is touched, else asked about, the exchange first.
fn ask_for(s: &mut State, at: usize) {
    let page = &mut s.menu.my_pad;
    let part = page.part().to_owned();
    let does = page.does(&part);
    let Some(&action) = page.actions().get(at) else { return };
    if does.contains(&at) {
        return;
    }
    if does.is_empty() {
        give(s, at, false);
        return;
    }
    let (name, now, wanted) = (page.part_name(&part), page.does_text(&part), page.action_name(action));
    let others: Vec<String> = if page.pad() {
        page.map.pad(page.seat).get(act_at(action).control).into_iter().flatten().map(|b| page.part_name(b)).collect()
    } else {
        page.map.inputs(action).iter().map(|k| page.part_name(k)).collect()
    };
    let question = if others.is_empty() {
        format("my_pad.taken_free", &[&name, &now, &wanted])
    } else {
        format("my_pad.taken", &[&wanted, &others.join(", "), &name, &now])
    };
    let both = if page.pad() { "my_pad.both" } else { "my_pad.this_only" };
    let items = ["my_pad.swap", both, "my_pad.cancel"].map(|k| text(k).to_owned()).to_vec();
    page.asks = Asks::Taken(at);
    s.menu.note = Some(question);
    set_list(s, Some(ValueList::new(ListOf::MyPad, items, 0)));
}

/// The part chosen does the action at `at` from now on.
fn give(s: &mut State, at: usize, swap: bool) {
    let page = &s.menu.my_pad;
    let (pad, seat, part) = (page.pad(), page.seat, page.part().to_owned());
    let Some(&action) = page.actions().get(at) else { return };
    let names: Vec<String> = acts().map(|(n, _)| page.action_name(n)).collect();
    change(s, None, |m| {
        if !pad {
            let key = key_name(input_of(&part)).ok_or_else(|| format("my_pad.reserved", &[&part]))?;
            return m.assign_key(&key, action, swap).map_err(|lost| {
                format("my_pad.no_key", &[&lost.iter().filter_map(|&n| names.get(n).cloned()).collect::<Vec<_>>().join(", ")])
            });
        }
        let before = m.pad(seat);
        let after = assign(&before, &part, act_at(action).control, swap);
        if let Some(lost) = lost_needed(seat, &before, &after) {
            let name = acts().find(|(_, a)| a.section == "pad" && a.control == lost).and_then(|(n, _)| names.get(n).cloned()).unwrap_or_default();
            return Err(format("my_pad.no_button", &[&name]));
        }
        m.set_pad(seat, &after);
        Ok(())
    });
}

/// A part of the drawing clicked: chosen, with what it may do open.
pub(super) fn press_part(s: &mut State, n: usize) -> bool {
    let page = &mut s.menu.my_pad;
    let Some((_, part)) = page.parts().into_iter().nth(n) else { return false };
    if !page.pickable().contains(&part) {
        return false;
    }
    page.set_part(&part);
    s.menu.cursor[MY_PAD_TAB] = PART_ROW;
    s.menu.note = None;
    open_actions(s);
    true
}

// ---- what is pressed ----

/// Whether the next press is the part being chosen, not an action of the menu.
pub(super) fn listening(s: &State) -> bool {
    s.menu.tab == MY_PAD_TAB && s.menu.my_pad.listens.is_some()
}

pub(super) fn stop_listening(s: &mut State) {
    s.menu.my_pad.listens = None;
}

/// One poll of the tab: the parts held lit, the pad plugged in drawn, and,
/// while a press is waited for, that press taken. True if the screen changed.
pub(super) fn poll(s: &mut State, now: Instant, wheel: i32) -> bool {
    if s.menu.tab != MY_PAD_TAB {
        return false;
    }
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let page = &mut s.menu.my_pad;
    let mut changed = held != page.down;
    page.down = held;
    if page.looked.is_none_or(|at| now.duration_since(at) >= LOOKS) {
        page.looked = Some(now);
        // (The one plugged in while the tab is open, unless one was chosen by hand.)
        if !page.by_hand
            && page.pad()
            && page.listens.is_none()
            && s.menu.list.is_none()
            && let Some(model) = plugged().filter(|m| *m != page.model)
        {
            page.model = model;
            settle_part(page);
            changed = true;
        }
    }
    let Some(mut listens) = page.listens.take() else { return changed };
    if now >= listens.until {
        s.menu.note = Some(text("my_pad.not_heard").to_owned());
        return true;
    }
    let (pad, down) = (page.pad(), &page.down);
    let nothing = if pad { down.pad.is_empty() } else { down.keys.is_empty() };
    if !listens.armed {
        listens.armed = nothing && down.keys.is_empty();
        page.listens = Some(listens);
        return changed;
    }
    let esc = mnk::key_down(down, "Esc");
    let turned = (wheel != 0 && !pad).then(|| if wheel > 0 { "WheelUp" } else { "WheelDown" }.to_owned());
    let chosen = if turned.is_some() {
        turned
    } else if nothing && !esc {
        match listens.part.take() {
            Some((part, _)) => Some(part),
            None => {
                page.listens = Some(listens);
                return changed;
            }
        }
    } else {
        // (AltGr is Windows' own left Ctrl with the right Alt: one key.)
        let alt_gr = !pad && mnk::key_down(down, "RAlt");
        let mut held: Vec<String> = page.pickable().into_iter().filter(|p| page.held(p) && !(alt_gr && p == "LCtrl")).collect();
        let many = if pad { down.pad.len() } else { down.keys.len() - usize::from(alt_gr && mnk::key_down(down, "LCtrl")) };
        let since = match &listens.part {
            Some((part, at)) if held.contains(part) => *at,
            _ => now,
        };
        if pad && esc || many > 1 || esc && now.duration_since(since) >= ESC_LEAVES {
            s.menu.note = Some(text("my_pad.cancelled").to_owned());
            s.menu.repeat = None;
            typed_dropped();
            return true;
        }
        let Some(part) = held.pop() else {
            // (One with no name, or FAVELA's own.)
            s.menu.note = Some(text("my_pad.not_one").to_owned());
            typed_dropped();
            return true;
        };
        listens.part = Some((part, since));
        page.listens = Some(listens);
        return changed;
    };
    s.menu.repeat = None;
    typed_dropped();
    if let Some(part) = chosen {
        page.set_part(&part);
        s.menu.cursor[MY_PAD_TAB] = PART_ROW;
        open_actions(s);
    }
    true
}

/// The letters typed while a key was waited for are not typed into the list
/// that opens next (it would jump to a line that begins with them).
fn typed_dropped() {
    let _ = crate::modules::lifecycle::typed_take();
}

// ---- the screen ----

/// The tab as lines.
pub(super) fn lines(s: &State) -> Vec<Line> {
    let page = &s.menu.my_pad;
    let (pad, part) = (page.pad(), page.part());
    let seat = text(&format!("my_pad.seat.{}", SEATS[page.seat])).to_owned();
    page.rows()
        .into_iter()
        .map(|row| {
            let label = |key: &str| text(key).to_owned();
            match row {
                Row::Model => Line {
                    label: label("my_pad.model"),
                    value: label(&format!("my_pad.model.{}", MODELS[page.model].replace('-', "_"))),
                    about: label(if plugged() == Some(page.model) { "my_pad.model.plugged" } else { "my_pad.model.about" }),
                    steps: true,
                    ..Default::default()
                },
                Row::Seat => Line {
                    label: label("my_pad.seat"),
                    value: seat.clone(),
                    about: label(if pad && page.seat != FOOT { "my_pad.seat.menus" } else { "my_pad.seat.about" }),
                    steps: true,
                    ..Default::default()
                },
                Row::Part => Line {
                    label: label(if pad { "my_pad.button" } else { "my_pad.key" }),
                    value: format!("{}  ·  {}", page.part_name(part), page.does_text(part)),
                    about: label(if pad { "my_pad.button.about" } else { "my_pad.key.about" }),
                    steps: true,
                    ..Default::default()
                },
                Row::Press => Line {
                    label: label(if pad { "my_pad.press_button" } else { "my_pad.press_key" }),
                    value: if page.listens.is_some() { label("my_pad.press.now") } else { String::new() },
                    choosing: page.listens.is_some(),
                    about: label(if pad { "my_pad.press_button.about" } else { "my_pad.press_key.about" }),
                    ..Default::default()
                },
                Row::PartBack => {
                    Line { label: format("my_pad.part_back", &[&page.part_name(part)]), dim: !page.part_changed(), ..Default::default() }
                }
                Row::Ready => {
                    let now = page.map.ready_now(pad).map(|n| ready(pad)[n]);
                    let key = now.map_or_else(|| "my_pad.ready.own".to_owned(), |r| format!("my_pad.ready.{r}"));
                    Line { label: label("my_pad.ready"), value: label(&key), about: label(&format!("{key}.about")), ..Default::default() }
                }
                Row::Sticks => Line {
                    label: label("my_pad.sticks"),
                    value: label(if page.map.swapped(page.seat) { "menu.choice.on" } else { "menu.choice.off" }),
                    steps: true,
                    ..Default::default()
                },
                Row::Layout => Line {
                    label: label("my_pad.layout"),
                    value: label(if page.boards()[0] == "teclado-abnt2" { "my_pad.layout.abnt2" } else { "my_pad.layout.us" }),
                    about: label("my_pad.layout.about"),
                    steps: true,
                    ..Default::default()
                },
                Row::Undo => Line { label: label("my_pad.undo"), dim: page.undo.is_empty(), ..Default::default() },
                Row::SeatBack => Line {
                    label: format(if pad { "my_pad.seat_back" } else { "my_pad.seat_back_keys" }, &[&seat]),
                    dim: !page.seat_changed(),
                    ..Default::default()
                },
                Row::AllBack => Line { label: label("my_pad.all_back"), about: label("my_pad.all_back.about"), dim: page.map.is_default(), ..Default::default() },
            }
        })
        .collect()
}

/// What the foot says when nothing else is to be said: a conflict, or that
/// F10 keeps the pad's own buttons.
pub(super) fn note(s: &State) -> Option<(String, Tone)> {
    let page = &s.menu.my_pad;
    if s.menu.tab != MY_PAD_TAB {
        return None;
    }
    if page.unread {
        return Some((text("my_pad.unread").to_owned(), Tone::Fixed));
    }
    if page.listens.is_some() {
        return Some((text(if page.pad() { "my_pad.press_button.now" } else { "my_pad.press_key.now" }).to_owned(), Tone::Value));
    }
    Some(match page.conflict() {
        Some(why) => (why, Tone::Later),
        // (The package came without the drawings: every line works all the same.)
        None if !drawn(page) => (text("my_pad.no_art").to_owned(), Tone::Later),
        None => (text(if page.pad() { "my_pad.f10_pad" } else { "my_pad.f10_keys" }).to_owned(), Tone::Dim),
    })
}

/// Whether the drawings of the model shown are there.
fn drawn(page: &Page) -> bool {
    page.boards().iter().all(|b| drawing_of(b).is_some())
}

/// The drawing over the lines; `None` on another tab, or without its files.
pub(super) fn drawing(s: &State) -> Option<Drawing> {
    if s.menu.tab != MY_PAD_TAB {
        return None;
    }
    let page = &s.menu.my_pad;
    let boards = page.boards();
    if !drawn(page) {
        return None;
    }
    let pick = page.pickable();
    let mut parts: Vec<Part> = page
        .parts()
        .into_iter()
        .map(|(board, part)| {
            let can = pick.contains(&part);
            let chosen = part == page.part();
            let light = if chosen || page.held(&part) {
                Light::On
            } else if !page.pad() && can && !page.does(&part).is_empty() {
                Light::Used
            } else {
                Light::Off
            };
            Part { board, name: page.part_name(&part), does: if can { page.does_text(&part) } else { String::new() }, light, pick: can, rank: (can && page.pad()).then_some(0), part }
        })
        .collect();
    let chosen = parts.iter().position(|p| p.part == page.part());
    if !page.pad() {
        // (The chosen key's label first, then one key of each action, on each drawing.)
        for board in 0..boards.len() {
            for (turn, act) in page.actions().into_iter().enumerate() {
                let inputs = page.map.inputs(act);
                let of = |i: &String| parts.iter().position(|p| p.board == board && p.pick && same_key(&p.part, i));
                if let Some(at) = inputs.iter().find_map(of) {
                    let rank = &mut parts[at].rank;
                    *rank = Some(rank.map_or(turn + 1, |r| r.min(turn + 1)));
                }
            }
        }
        if let Some(at) = chosen {
            parts[at].rank = Some(0);
        }
    }
    Some(Drawing { boards, parts, chosen })
}
