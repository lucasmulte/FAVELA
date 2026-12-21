//! The small window of mods (FAVELA, 2026-12-13): a narrow panel at a side
//! of the screen with every mod of both tabs in one list, the favourites
//! on top, a field that filters the list as it is typed in, and a last line
//! that says what the last mod did. It stays over the game while it is
//! played: the game is not paused, and keeps its input except while the
//! window takes it (opened, or focused again), until Esc (or B) gives it
//! back. Drawn by `larp_gpu::menu::show_compact`, never over the F10 menu.
//!
//! Its key (none at first: F3 to F7), its side and the pad's buttons that
//! open it (none at first: a shoulder held, then down) are the extreme
//! tab's last group ([`crate::mods::Group::Window`]), kept in the settings
//! file by the menu, which tells them here ([`configure`]).
//!
//! The key: the window closed, it opens it and takes the input; open and
//! not taking it, it takes the input again; taking it, it closes it.
//!
//! P5 (F10 input plan, 16/12): what it held when it gave the input back is
//! kept from the game until let go (B02, C2); whether it takes the input is
//! read without its lock (C1); left and right act only on a pick, and only
//! up, down and a pick's left and right repeat (B04); the mouse chooses by
//! passing over a line and a click presses it, a click outside gives the
//! game back (M-J1); LB/RB (Page Up/Down) go from group to group, Home/End
//! to the first and last, Y (Insert) pins a favourite (M-J2); its size,
//! opacity and place (M-J3); "all off" with Shift+Del or X held, asked
//! twice (M-J4); and the last mods pressed on top (M-J5).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::mods::{self, Kind, MODS};
use crate::settings::PointerHold;
use larp_gpu::menu::{CompactHit, HintPart, Pic};

/// The pad's buttons as [`input`] takes them.
pub const PAD_A: u32 = 1;
pub const PAD_B: u32 = 2;
pub const PAD_X: u32 = 4;
pub const PAD_UP: u32 = 8;
pub const PAD_DOWN: u32 = 0x10;
pub const PAD_LEFT: u32 = 0x20;
pub const PAD_RIGHT: u32 = 0x40;
pub const PAD_RB: u32 = 0x80;
pub const PAD_LB: u32 = 0x100;
/// The pad's shortcut of a button held alone was made at this poll
/// (`gameinput::hold`, [`pad_hold`]).
pub const PAD_HOLD: u32 = 0x200;
/// P5 (M-J2): the pad's Y (△), which pins a favourite (the hub sets it).
pub const PAD_Y: u32 = 0x400;
/// Which button [`pad_hold`] names.
pub const HOLD_NONE: u32 = 0;
pub const HOLD_VIEW: u32 = 1;
pub const HOLD_MENU: u32 = 2;
/// P5 (C12): the PS or Guide button.
pub const HOLD_GUIDE: u32 = 3;

/// Virtual keys the window reads.
const VK_BACK: u8 = 0x08;
const VK_RETURN: u8 = 0x0D;
const VK_ESCAPE: u8 = 0x1B;
const VK_PRIOR: u8 = 0x21;
const VK_NEXT: u8 = 0x22;
const VK_END: u8 = 0x23;
const VK_HOME: u8 = 0x24;
const VK_LEFT: u8 = 0x25;
const VK_UP: u8 = 0x26;
const VK_RIGHT: u8 = 0x27;
const VK_DOWN: u8 = 0x28;
const VK_INSERT: u8 = 0x2D;
const VK_DELETE: u8 = 0x2E;
const VK_LSHIFT: u8 = 0xA0;
const VK_RSHIFT: u8 = 0xA1;

/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(70);
/// How often the window is drawn again while open (what the mods did).
const REFRESH: Duration = Duration::from_millis(250);
/// The most typed.
const MOST_TYPED: usize = 32;
/// B02 (C2): what was held when the input went back is kept from the game
/// this long at most.
const SWALLOW_FOR: Duration = Duration::from_secs(2);
/// M-J4: "all off" is asked again within this; X is held this long for it.
const ASK_AGAIN: Duration = Duration::from_secs(3);
const X_HELD: Duration = Duration::from_secs(1);
/// M-J5: how many of the last mods pressed are on top.
const MOST_RECENT: usize = 4;
/// M-J5: the settings file's key of the last mods pressed, and how often
/// it is looked for until the file has it.
pub(crate) const RECENT_KEY: &str = "mods_recent";
const RECENT_LOOK_MS: u64 = 2000;
/// The settings file's key of the favourites (the menu's own).
const FAVORITES_KEY: &str = "mods_favorites";

/// The directions, as one bit each.
const UP: u32 = 1;
const DOWN: u32 = 2;
const LEFT: u32 = 4;
const RIGHT: u32 = 8;

#[derive(Default)]
struct Window {
    open: bool,
    focused: bool,
    search: String,
    at: usize,
    right: bool,
    /// The key that opens it (0: none), the pad's shoulder (0: none), the
    /// button held alone ([`HOLD_VIEW`], [`HOLD_MENU`], [`HOLD_GUIDE`]; 0: none).
    key: u8,
    pad_shoulder: u32,
    pad_hold: u32,
    favorites: Option<Vec<usize>>,
    /// M-J5: the last mods pressed here, the last first.
    recent: Vec<usize>,
    /// What was held at the last poll.
    keys: Vec<u8>,
    buttons: u32,
    repeat: Option<(u32, Instant)>,
    /// A press refused here (the mod's state), shown until the next mod's.
    refused: Option<(String, u64)>,
    /// M-J4: a line said for a while (the question of "all off", its answer).
    notice: Option<(String, Instant)>,
    /// M-J4: "all off" asked once, at this time.
    all_off_asked: Option<Instant>,
    /// M-J4: X held since, and whether its hold asked already.
    x_since: Option<Instant>,
    x_asked: bool,
    /// M-J2: the shoulder that opens it went down with no down after (it
    /// goes to the next group when let go).
    shoulder_alone: bool,
    shown: Option<larp_gpu::menu::Compact>,
    /// C13 (F10 art, B3): what the pointer is over and holds pressed.
    pointer: PointerHold<CompactHit>,
}

static WINDOW: Mutex<Option<Window>> = Mutex::new(None);
static REFRESHING: AtomicBool = AtomicBool::new(false);
/// A key or the pad's buttons open the window: else each poll passes by at once.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The button held alone that opens it and for how long (read at each poll
/// without the window's lock).
static HOLD_BUTTON: AtomicU32 = AtomicU32::new(HOLD_NONE);
static HOLD_MS: AtomicU32 = AtomicU32::new(1000);
/// M-J5: whether the last mods pressed were read from the settings file,
/// and when that was last tried (ms since the start).
static RECENT_READ: AtomicBool = AtomicBool::new(false);
static RECENT_TRIED: AtomicU64 = AtomicU64::new(0);

/// The pad's button held alone that opens the window ([`HOLD_VIEW`],
/// [`HOLD_MENU`]; [`HOLD_NONE`]) and how long, in ms.
pub fn pad_hold() -> (u32, u32) {
    (HOLD_BUTTON.load(Ordering::Relaxed), HOLD_MS.load(Ordering::Relaxed))
}

fn window() -> MutexGuard<'static, Option<Window>> {
    WINDOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Its key ([`mods::WINDOW_KEYS`]' place), side (0 right, 1 left), the
/// pad's buttons ([`mods::WINDOW_PADS`]' place) and how long a button held
/// alone is held ([`mods::WINDOW_HOLDS`]' place), as the menu has them.
pub fn configure(key: usize, side: usize, pad: usize, hold: usize) {
    let mut guard = window();
    let w = guard.get_or_insert_with(|| Window { right: true, ..Window::default() });
    w.key = mods::WINDOW_VKS.get(key).copied().unwrap_or(0);
    w.right = side == 0;
    w.pad_shoulder = match pad {
        1 => PAD_RB,
        2 => PAD_LB,
        _ => 0,
    };
    w.pad_hold = match pad {
        mods::PAD_HOLD_VIEW => HOLD_VIEW,
        mods::PAD_HOLD_MENU => HOLD_MENU,
        mods::PAD_HOLD_GUIDE => HOLD_GUIDE,
        _ => HOLD_NONE,
    };
    HOLD_MS.store(mods::WINDOW_HOLD_MS.get(hold).copied().unwrap_or(1000), Ordering::Relaxed);
    HOLD_BUTTON.store(w.pad_hold, Ordering::Relaxed);
    let any = w.key != 0 || w.pad_shoulder != 0 || w.pad_hold != HOLD_NONE;
    ACTIVE.store(any, Ordering::Release);
    // Neither a key nor buttons: it closes.
    if !any && w.open {
        release(w, true);
        larp_gpu::menu::hide_compact();
    }
    if w.open {
        w.shown = None;
    }
}

/// M-J5: the last mods pressed as the settings file keeps them (keys joined
/// with `,`), for the menu to give at its load (as the favourites).
pub fn set_recent_text(text: &str) {
    let recent = parse_recent(text);
    window().get_or_insert_with(|| Window { right: true, ..Window::default() }).recent = recent;
    RECENT_READ.store(true, Ordering::Relaxed);
}

/// M-J5: the last mods pressed as the settings file has them: mods' keys,
/// a key no mod has left out, each once, [`MOST_RECENT`] at most.
fn parse_recent(text: &str) -> Vec<usize> {
    let mut recent = Vec::new();
    for i in text.split(',').filter_map(|k| mods::index_of(k.trim())) {
        if !recent.contains(&i) && recent.len() < MOST_RECENT && MODS[i].group != mods::Group::Window {
            recent.push(i);
        }
    }
    recent
}

/// The last mods pressed as the settings file writes them.
fn recent_text(recent: &[usize]) -> String {
    recent.iter().filter_map(|&i| MODS.get(i)).map(|m| m.key).collect::<Vec<_>>().join(",")
}

/// M-J5: mod `i` pressed here: first of the last ones.
fn note_recent(recent: &mut Vec<usize>, i: usize) {
    recent.retain(|&r| r != i);
    recent.insert(0, i);
    recent.truncate(MOST_RECENT);
}

/// The favourites as the menu has them.
pub fn set_favorites(favorites: Vec<usize>) {
    window().get_or_insert_with(|| Window { right: true, ..Window::default() }).favorites = Some(favorites);
}

/// Whether the window is open.
pub fn is_open() -> bool {
    window().as_ref().is_some_and(|w| w.open)
}

/// Contract C1 (F10 input plan, 16/12): the window is open and focused,
/// read without the window's lock: kept by [`input`], [`configure`] and
/// [`menu_closed`] at every change ([`release`], [`take`]).
static TAKES_INPUT: AtomicBool = AtomicBool::new(false);

/// Contract C1: whether the window takes the keyboard, the mouse and the
/// pads now (open and focused), so the hub holds them back from the title.
pub fn takes_input() -> bool {
    TAKES_INPUT.load(Ordering::Acquire)
}

/// B02 (C2): what was held when the window gave the input back, and until
/// when at most it is kept from the game.
struct Swallow {
    keys: Vec<u8>,
    buttons: u32,
    until: Option<Instant>,
}

static SWALLOW: Mutex<Swallow> = Mutex::new(Swallow { keys: Vec::new(), buttons: 0, until: None });

fn swallow() -> MutexGuard<'static, Swallow> {
    SWALLOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is kept from the game is let go as it is let go (`held`, `buttons`
/// held now), and all of it at [`SWALLOW_FOR`] after it began.
fn prune_swallow(held: &[u8], buttons: u32, now: Instant) {
    let mut s = swallow();
    if s.until.is_some_and(|until| now >= until) {
        *s = Swallow { keys: Vec::new(), buttons: 0, until: None };
        return;
    }
    s.keys.retain(|k| held.contains(k));
    s.buttons &= buttons;
    if s.keys.is_empty() && s.buttons == 0 {
        s.until = None;
    }
}

/// Contract C2: the keys held when the window gave the input back (Esc,
/// its key...), kept from the title until each is let go (at most 2 s).
pub fn swallowed_keys() -> Vec<u8> {
    let s = swallow();
    if s.until.is_some_and(|until| Instant::now() >= until) { Vec::new() } else { s.keys.clone() }
}

/// Contract C2: the pad's buttons (`PAD_*` bits) held when the window gave
/// the input back (B, RB + ↓...), kept back like [`swallowed_keys`].
pub fn swallowed_buttons() -> u32 {
    let s = swallow();
    if s.until.is_some_and(|until| Instant::now() >= until) { 0 } else { s.buttons }
}

/// The window gives the input back (`close`: and closes): what is held now
/// is kept from the game until let go (B02), the pointer lets go.
fn release(w: &mut Window, close: bool) {
    if w.open && w.focused {
        let mut s = swallow();
        s.keys = w.keys.clone();
        s.buttons = w.buttons & !PAD_HOLD;
        s.until = Some(Instant::now() + SWALLOW_FOR);
    }
    w.focused = false;
    if close {
        w.open = false;
        w.shown = None;
    }
    w.pointer = PointerHold::default();
    w.x_since = None;
    w.all_off_asked = None;
    TAKES_INPUT.store(w.open && w.focused, Ordering::Release);
}

/// The window takes the input (opened, or again).
fn take(w: &mut Window) {
    w.open = true;
    w.focused = true;
    w.pointer = PointerHold::default();
    TAKES_INPUT.store(true, Ordering::Release);
}

/// Contract C7 (B41): the F10 menu closed (`settings::menu`'s
/// `close_with`): the window, if open, is drawn whole again at once, so a
/// menu opened and closed within its refresh never leaves it unseen while
/// it takes the input.
pub fn menu_closed() {
    let mut guard = window();
    let Some(w) = guard.as_mut() else { return };
    w.shown = None;
    w.pointer = PointerHold::default();
    draw(w);
    TAKES_INPUT.store(w.open && w.focused, Ordering::Release);
}

/// `text` without case and accents, to look in.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Whether a mod whose name is `label` (and key `key`) is one `search`
/// asks for: each of its words is in the one or the other.
pub fn matches(label: &str, key: &str, search: &str) -> bool {
    let (label, key) = (fold(label), fold(key));
    fold(search).split_whitespace().all(|word| label.contains(word) || key.contains(word))
}

/// A line of the window's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Header(&'static str),
    Mod(usize),
}

/// The window's list for `search`: the favourites, then every other mod of
/// both tabs under its group's name (the window's own settings left out),
/// each mod once; with `label` the name a mod is shown by. And how many mods
/// match, of how many.
pub fn list(favorites: &[usize], search: &str, label: &dyn Fn(usize) -> String) -> (Vec<Item>, usize, usize) {
    list_with(favorites, &[], search, label)
}

/// [`list`] with the last mods pressed (M-J5) on top, under their own name:
/// those that are not favourites, shown in their group too (counted once).
pub fn list_with(favorites: &[usize], recent: &[usize], search: &str, label: &dyn Fn(usize) -> String) -> (Vec<Item>, usize, usize) {
    let listed = |i: usize| i < MODS.len() && MODS[i].group != mods::Group::Window;
    let wanted = |i: usize| listed(i) && matches(&label(i), MODS[i].key, search);
    let pinned: Vec<usize> = favorites.iter().copied().filter(|&i| listed(i)).collect();
    let mut items = Vec::new();
    let mut add = |key: &'static str, mods: Vec<usize>| {
        if !mods.is_empty() {
            items.push(Item::Header(key));
            items.extend(mods.into_iter().map(Item::Mod));
        }
    };
    add(RECENT_GROUP, recent.iter().copied().filter(|&i| wanted(i) && !pinned.contains(&i)).collect());
    add("mods.group.favorites", pinned.iter().copied().filter(|&i| wanted(i)).collect());
    for group in mods::GROUPS {
        add(group.key(), (0..MODS.len()).filter(|&i| MODS[i].group == group && !pinned.contains(&i) && wanted(i)).collect());
    }
    let total = (0..MODS.len()).filter(|&i| listed(i)).count();
    let mut seen: Vec<usize> = items.iter().filter_map(|i| if let Item::Mod(m) = i { Some(*m) } else { None }).collect();
    seen.sort_unstable();
    seen.dedup();
    (items, seen.len(), total)
}

/// M-J5: the name of the group of the last mods pressed.
pub const RECENT_GROUP: &str = "mods.group.recent";

/// M-J2: the first mod of the group after (`down`) or before the one `at`
/// is in, round.
fn next_group(items: &[Item], at: usize, down: bool) -> usize {
    let heads: Vec<usize> = items.iter().enumerate().filter(|(_, i)| matches!(i, Item::Header(_))).map(|(n, _)| n).collect();
    if heads.is_empty() {
        return on_mod(items, at);
    }
    let here = heads.iter().rposition(|&h| h <= at).unwrap_or(0);
    let n = heads.len();
    let to = if down { (here + 1) % n } else { (here + n - 1) % n };
    on_mod(items, heads[to])
}

/// M-J2: the first (`first`) or the last mod's row.
fn end_mod(items: &[Item], first: bool) -> usize {
    let rows = items.iter().enumerate().filter(|(_, i)| matches!(i, Item::Mod(_))).map(|(n, _)| n);
    if first { rows.clone().next().unwrap_or(0) } else { rows.last().unwrap_or(0) }
}

/// The row of a mod after (or before) `at` among `items`, round; `at` with none.
fn next_mod(items: &[Item], at: usize, down: bool) -> usize {
    let n = items.len();
    (1..=n)
        .map(|k| if down { (at + k) % n } else { (at % n.max(1) + 2 * n - k) % n })
        .find(|&r| matches!(items[r], Item::Mod(_)))
        .unwrap_or(at)
}

/// The first mod's row at or after `at`.
fn on_mod(items: &[Item], at: usize) -> usize {
    match items.get(at) {
        Some(Item::Mod(_)) => at,
        _ if items.is_empty() => 0,
        _ => next_mod(items, at.min(items.len() - 1), true),
    }
}

fn label_of(i: usize) -> String {
    larp_core::i18n::text(&format!("mods.{}.label", MODS[i].key)).to_owned()
}

/// What a mod's state says, as the menu says it.
fn state_text(state: mods::State) -> &'static str {
    use mods::State::{NoTitle, Off, OtherBuild, Ready, Waiting};
    match state {
        Off => "mods.status.off",
        NoTitle => "mods.status.no_title",
        OtherBuild => "mods.status.other_build",
        Waiting => "mods.status.waiting",
        Ready => "mods.status.ready",
    }
}

/// C13 (F10 art, B2): the picture before a group's name (the F10 menu's
/// header and the window's). The extreme tab's groups have their own since
/// Codex's second delivery. (Câmera, Clima, Dificuldade and Recentes have
/// pictures in the kit and no group yet: P5's keys, when it makes them,
/// are `mods.group.camera`, `.weather`, `.difficulty` and `.recent`.)
pub fn group_pic(key: &str) -> Option<Pic> {
    Some(match key {
        "mods.group.favorites" => Pic::GrupoFavoritos,
        "mods.group.player" => Pic::GrupoJogador,
        "mods.group.police" => Pic::GrupoPolicia,
        "mods.group.vehicle" => Pic::GrupoVeiculo,
        "mods.group.spawn" => Pic::GrupoGerar,
        "mods.group.weapons" => Pic::GrupoArmas,
        "mods.group.world" => Pic::GrupoMundo,
        "mods.group.time" => Pic::GrupoTempo,
        "mods.group.places" => Pic::GrupoLugares,
        "mods.group.character" => Pic::GrupoPersonagem,
        "mods.group.size" => Pic::GrupoTamanho,
        "mods.group.cars" => Pic::GrupoCarros,
        "mods.group.fun" => Pic::GrupoDiversao,
        "mods.group.window" => Pic::GrupoJanela,
        "mods.group.camera" => Pic::GrupoCamera,
        "mods.group.weather" => Pic::GrupoClima,
        "mods.group.difficulty" => Pic::GrupoDificuldade,
        "mods.group.recent" => Pic::GrupoRecentes,
        _ => return None,
    })
}

/// C13 (B2): a mod's seal of its state: not in this build yet, on, waiting
/// for the title or what carries orders out, or not usable here. A mod
/// that can be used and is not switched on has none (its value says it).
pub fn state_pic(not_yet: bool, state: mods::State, kind: Kind, on: bool) -> Option<Pic> {
    use mods::State::{NoTitle, Off, OtherBuild, Ready, Waiting};
    if not_yet {
        return Some(Pic::SeloAindaNao);
    }
    match state {
        Ready if kind == Kind::Switch && on => Some(Pic::SeloLigado),
        Ready => None,
        Waiting | NoTitle => Some(Pic::SeloEsperando),
        Off | OtherBuild => Some(Pic::SeloIndisponivel),
    }
}

/// C13 (B2): a mod's risk seal: none for a safe one (D9: a shield on every
/// line is noise; the risk is said in its text only when there is one).
pub fn risk_pic(risk: mods::Risk) -> Option<Pic> {
    match risk {
        mods::Risk::Safe => None,
        mods::Risk::Mission => Some(Pic::RiscoCuidado),
        mods::Risk::Extreme => Some(Pic::RiscoExtremo),
    }
}

/// C13 (B2): what a mod's risk says (a key of the locales), if anything.
pub fn risk_text(risk: mods::Risk) -> Option<&'static str> {
    match risk {
        mods::Risk::Safe => None,
        mods::Risk::Mission => Some("mods.risk.mission"),
        mods::Risk::Extreme => Some("mods.risk.extreme"),
    }
}

/// C13 (B2): the seals of mod `i` as shown (`m`), in their order: its
/// state, then its risk. Its value is said in words as well, always.
pub fn mod_badges(i: usize, m: &mods::Shown) -> Vec<Pic> {
    state_pic(mods::not_yet(i), m.state, m.kind, m.on).into_iter().chain(risk_pic(mods::risk_of(i))).collect()
}

/// C13 (F10 art, B4): the window's last line in pieces, with the buttons of
/// the device used last: what opens it (`key`, a key's name, or `pad`, the
/// pad's buttons in words), then, while it takes the input, what each key does.
fn footer_parts(key: Option<&str>, pad: Option<&str>, focused: bool) -> Vec<HintPart> {
    footer_parts_for(crate::settings::hint_device(), key, pad, focused)
}

/// [`footer_parts`] for `device` (M-J2: the buttons of the device in use,
/// a DualSense's own names and pictures on one).
fn footer_parts_for(device: crate::settings::HintDevice, key: Option<&str>, pad: Option<&str>, focused: bool) -> Vec<HintPart> {
    use crate::settings::{HintDevice, Press, press_parts};
    use larp_core::i18n::text;
    let words = |k: &str| HintPart::Text(text(k).to_owned());
    let gap = || HintPart::Text("   ".to_owned());
    let mut parts: Vec<HintPart> = match (key, pad) {
        (Some(k), None) => vec![HintPart::Key(k.to_owned())],
        (Some(k), Some(_)) if device == HintDevice::Keyboard => vec![HintPart::Key(k.to_owned())],
        (_, Some(p)) => vec![HintPart::Text(p.to_owned())],
        (None, None) => Vec::new(),
    };
    if !focused {
        parts.push(words("mods.window.hint.use"));
        return parts;
    }
    parts.push(words("mods.window.hint.closes"));
    parts.push(gap());
    parts.extend(press_parts(Press::Back, device));
    parts.push(words("mods.window.hint.back"));
    parts.push(gap());
    for press in [Press::Move, Press::Change, Press::Confirm] {
        parts.extend(press_parts(press, device));
    }
    parts.push(gap());
    // (M-J2: LB/RB or Page Up/Down from group to group; Y or Insert pins.)
    parts.extend(press_parts(Press::Tabs, device));
    parts.push(words("mods.window.hint.groups"));
    parts.push(gap());
    parts.push(match device {
        HintDevice::Keyboard => HintPart::Key("Ins".to_owned()),
        HintDevice::Xbox => HintPart::Button(Pic::PadY),
        HintDevice::PlayStation => HintPart::Button(Pic::PsTriangulo),
    });
    parts.push(words("mods.window.hint.pin"));
    parts.push(gap());
    parts.extend(press_parts(Press::Default, device));
    parts.push(words("mods.window.hint.clear"));
    parts
}

/// What [`input`] leaves to do once the window's lock is let go (the
/// settings file is the menu's, whose lock is taken before the window's).
#[derive(Default)]
struct After {
    writes: Vec<(&'static str, String)>,
}

/// C13 (B3), P5 (M-J1): a click let go on `target`: a mod's line is pressed
/// (passing over it chose it already), the chosen pick's ‹ or › chooses,
/// a click outside gives the game back. True if anything changed.
fn pointer_act(w: &mut Window, target: CompactHit, after: &mut After) -> bool {
    let items = items_of(w);
    match target {
        CompactHit::Row(r) if matches!(items.get(r), Some(Item::Mod(_))) => {
            w.at = r;
            press(w, after);
            true
        }
        CompactHit::StepLeft(r) | CompactHit::StepRight(r) => {
            let Some(&Item::Mod(i)) = items.get(r) else { return false };
            // (Final review, 17/12: as the F10 menu's, a line not chosen yet is
            // only chosen; only a pick has its ‹ ›, drawn on the chosen line.)
            if on_mod(&items, w.at) != r {
                w.at = r;
                return true;
            }
            if MODS[i].kind == Kind::Pick {
                mods::step(i, matches!(target, CompactHit::StepRight(_)));
                return true;
            }
            false
        }
        CompactHit::Outside => {
            release(w, false);
            true
        }
        _ => false,
    }
}

/// The window's list as it stands (its favourites, its last mods, its search).
fn items_of(w: &Window) -> Vec<Item> {
    let favorites = w.favorites.clone().unwrap_or_else(mods::default_favorites);
    list_with(&favorites, &w.recent, &w.search, &label_of).0
}

/// M-J1: the pointer's share of a poll while the window takes the input
/// (C4; what is under it, C5): passing over a line chooses it, a click
/// presses it; the right button or the wheel on the chosen pick choose its
/// value, the wheel elsewhere moves the choice. True if anything changed.
fn pointer_poll(w: &mut Window, p: Option<crate::modules::gameinput::mnk::Pointer>, after: &mut After) -> bool {
    let Some(p) = p else { return w.pointer.clear() };
    let before = (w.pointer.hover, w.pointer.shown_pressed());
    let under = larp_gpu::menu::compact_hit(p.x, p.y);
    let mut changed = false;
    // (C4 tells the press, not the hold: a click acts at the next poll.)
    if let Some(target) = w.pointer.step(under, p.left) {
        changed |= pointer_act(w, target, after);
    }
    if !w.focused {
        return true;
    }
    let items = items_of(w);
    // Passing over a line chooses it, once as it comes there (a pointer
    // left still does not take the choice back from the keys).
    if w.pointer.hover != before.0
        && let Some(CompactHit::Row(r)) = w.pointer.hover
        && matches!(items.get(r), Some(Item::Mod(_)))
    {
        changed |= w.at != r;
        w.at = r;
    }
    let chosen_pick = match items.get(on_mod(&items, w.at)) {
        Some(&Item::Mod(i)) if MODS[i].kind == Kind::Pick && !mods::not_yet(i) => Some(i),
        _ => None,
    };
    let over_chosen = matches!(w.pointer.hover, Some(CompactHit::Row(r) | CompactHit::StepLeft(r) | CompactHit::StepRight(r)) if r == on_mod(&items, w.at));
    if p.right
        && over_chosen
        && let Some(i) = chosen_pick
    {
        mods::step(i, true);
        changed = true;
    }
    if p.wheel != 0 {
        match chosen_pick.filter(|_| over_chosen) {
            // (Up is the next value.)
            Some(i) => mods::step(i, p.wheel > 0),
            None if !items.is_empty() => {
                for _ in 0..p.wheel.unsigned_abs().min(10) {
                    w.at = next_mod(&items, on_mod(&items, w.at), p.wheel < 0);
                }
            }
            None => {}
        }
        changed = true;
    }
    changed | (before != (w.pointer.hover, w.pointer.shown_pressed()))
}

/// The window's poll share: the keys held now (with what each writes) and
/// the pad's buttons held ([`PAD_A`]...). True if the game is to get none of
/// this poll's input (the window takes it). Nothing while the F10 menu is
/// open: the menu comes first.
pub fn input(keys: &[(u8, u32)], buttons: u32) -> bool {
    if !ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    let now = Instant::now();
    let held: Vec<u8> = keys.iter().map(|k| k.0).collect();
    // B02: what was kept from the game since the input went back, let go as it is.
    prune_swallow(&held, buttons, now);
    // (`is_open` lets the menu's lock go before the window's is taken.)
    if crate::settings::is_open() {
        // Final review (17/12): the menu over it takes the pointer; a press
        // begun on the window acts on nothing once the menu is gone.
        if let Some(w) = window().as_mut() {
            w.pointer = PointerHold::default();
        }
        return false;
    }
    // M-J5: the last mods pressed, from the settings file, before the
    // window's lock (the menu's is taken before it).
    let recent = recent_from_file();
    let pointer = crate::modules::gameinput::mnk::overlay_pointer();
    let mut after = After::default();
    let taken = {
        let mut guard = window();
        let Some(w) = guard.as_mut() else { return false };
        if let Some(recent) = recent
            && w.recent.is_empty()
        {
            w.recent = recent;
        }
        let taken = input_in(w, keys, buttons, pointer, now, &mut after);
        TAKES_INPUT.store(w.open && w.focused, Ordering::Release);
        taken
    };
    for (key, value) in after.writes {
        crate::settings::own_set(key, &value);
    }
    taken
}

/// M-J5: the last mods pressed as the settings file has them, looked for
/// every [`RECENT_LOOK_MS`] until it is read (C10).
fn recent_from_file() -> Option<Vec<usize>> {
    if RECENT_READ.load(Ordering::Relaxed) {
        return None;
    }
    let now = mods_now_ms();
    if now < RECENT_TRIED.load(Ordering::Relaxed) + RECENT_LOOK_MS && RECENT_TRIED.load(Ordering::Relaxed) != 0 {
        return None;
    }
    RECENT_TRIED.store(now.max(1), Ordering::Relaxed);
    let text = crate::settings::own_get(RECENT_KEY)?;
    RECENT_READ.store(true, Ordering::Relaxed);
    Some(parse_recent(&text))
}

fn mods_now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// [`input`] with the window's lock held.
fn input_in(
    w: &mut Window,
    keys: &[(u8, u32)],
    buttons: u32,
    pointer: Option<crate::modules::gameinput::mnk::Pointer>,
    now: Instant,
    after: &mut After,
) -> bool {
    let held: Vec<u8> = keys.iter().map(|k| k.0).collect();
    let new_keys: Vec<(u8, u32)> = keys.iter().copied().filter(|k| !w.keys.contains(&k.0)).collect();
    let before = w.buttons;
    let new_buttons = buttons & !before;
    let let_go = before & !buttons;
    w.keys = held;
    w.buttons = buttons;
    let combo = w.pad_shoulder != 0 && buttons & w.pad_shoulder != 0 && new_buttons & PAD_DOWN != 0;
    let key = w.key != 0 && new_keys.iter().any(|k| k.0 == w.key);
    let held_alone = w.pad_hold != HOLD_NONE && new_buttons & PAD_HOLD != 0;
    if key || combo || held_alone {
        // (Opened, taken again or closed: what the pointer held before is let go.)
        w.shoulder_alone = false;
        match (w.open, w.focused) {
            (false, _) => {
                take(w);
                start_refresh();
            }
            (true, false) => take(w),
            (true, true) => {
                release(w, true);
                larp_gpu::menu::hide_compact();
                return true;
            }
        }
        draw(w);
        return true;
    }
    if !w.open || !w.focused {
        // (Final review, 17/12: the game has the input: nothing held.)
        w.pointer = PointerHold::default();
        return false;
    }
    // The window has the input: nothing of it goes to the game.
    let mut changed = pointer_poll(w, pointer, after);
    if !w.focused {
        // (A click outside gave the game back.)
        draw(w);
        return true;
    }
    let dir_of = |vk: u8| match vk {
        VK_UP => UP,
        VK_DOWN => DOWN,
        VK_LEFT => LEFT,
        VK_RIGHT => RIGHT,
        _ => 0,
    };
    let pad_dirs = |b: u32| {
        (if b & PAD_UP != 0 { UP } else { 0 })
            | (if b & PAD_DOWN != 0 { DOWN } else { 0 })
            | (if b & PAD_LEFT != 0 { LEFT } else { 0 })
            | (if b & PAD_RIGHT != 0 { RIGHT } else { 0 })
    };
    // B04: left and right act on a pick only (a switch or a deed takes A or
    // Enter, as in the F10 menu), so only a pick's repeat.
    let on_pick = chosen(w).is_some_and(|(_, i)| MODS[i].kind == Kind::Pick && !mods::not_yet(i));
    let sides = if on_pick { LEFT | RIGHT } else { 0 };
    let held_dirs = (keys.iter().fold(0, |all, k| all | dir_of(k.0)) | pad_dirs(buttons)) & (UP | DOWN | sides);
    let mut act = (new_keys.iter().fold(0, |all, k| all | dir_of(k.0)) | pad_dirs(new_buttons)) & (UP | DOWN | sides);
    match w.repeat {
        _ if act != 0 => w.repeat = Some((act & act.wrapping_neg(), now + REPEAT_AFTER)),
        Some((d, _)) if held_dirs & d == 0 => w.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            w.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    changed |= act != 0;
    let shift = w.keys.iter().any(|&k| k == VK_LSHIFT || k == VK_RSHIFT);
    for &(vk, code) in &new_keys {
        match vk {
            VK_ESCAPE => {
                release(w, false);
                changed = true;
            }
            VK_BACK => {
                changed |= w.search.pop().is_some();
            }
            // M-J4: Shift+Del is "all off", asked twice.
            VK_DELETE if shift => {
                ask_all_off(w, now);
                changed = true;
            }
            VK_DELETE => {
                changed |= !w.search.is_empty();
                w.search.clear();
            }
            VK_RETURN => {
                press(w, after);
                changed = true;
            }
            VK_PRIOR | VK_NEXT => {
                jump_group(w, vk == VK_NEXT);
                changed = true;
            }
            VK_HOME | VK_END => {
                w.at = end_mod(&items_of(w), vk == VK_HOME);
                changed = true;
            }
            VK_INSERT => {
                pin(w, after);
                changed = true;
            }
            _ if dir_of(vk) != 0 => {}
            _ => {
                if let Some(c) = char::from_u32(code).filter(|c| !c.is_control()) {
                    if w.search.chars().count() < MOST_TYPED {
                        w.search.push(c);
                        w.at = 0;
                        changed = true;
                    }
                }
            }
        }
    }
    if !w.focused {
        draw(w);
        return true;
    }
    if new_buttons & PAD_B != 0 {
        release(w, false);
        draw(w);
        return true;
    }
    if new_buttons & PAD_X != 0 {
        w.x_since = Some(now);
        w.x_asked = false;
        if !w.search.is_empty() {
            w.search.clear();
            changed = true;
        }
    }
    // M-J4: X held a second asks for "all off" (once per hold).
    match w.x_since {
        Some(_) if buttons & PAD_X == 0 => w.x_since = None,
        Some(since) if !w.x_asked && now.duration_since(since) >= X_HELD => {
            w.x_asked = true;
            ask_all_off(w, now);
            changed = true;
        }
        _ => {}
    }
    if new_buttons & PAD_A != 0 {
        press(w, after);
        changed = true;
    }
    if new_buttons & PAD_Y != 0 {
        pin(w, after);
        changed = true;
    }
    // M-J2: LB and RB go from group to group. The shoulder that opens the
    // window with ↓ goes when let go with no ↓ meanwhile.
    for (shoulder, down) in [(PAD_LB, false), (PAD_RB, true)] {
        if shoulder == w.pad_shoulder {
            if new_buttons & shoulder != 0 {
                w.shoulder_alone = true;
            }
            if buttons & shoulder != 0 && new_buttons & PAD_DOWN != 0 {
                w.shoulder_alone = false;
            }
            if let_go & shoulder != 0 && std::mem::take(&mut w.shoulder_alone) {
                jump_group(w, down);
                changed = true;
            }
        } else if new_buttons & shoulder != 0 {
            jump_group(w, down);
            changed = true;
        }
    }
    if act & (UP | DOWN | LEFT | RIGHT) != 0 {
        let items = items_of(w);
        let at = on_mod(&items, w.at);
        if act & (UP | DOWN) != 0 && !items.is_empty() {
            w.at = next_mod(&items, at, act & DOWN != 0);
        } else if let Some(&Item::Mod(i)) = items.get(at)
            && MODS[i].kind == Kind::Pick
        {
            w.at = at;
            mods::step(i, act & RIGHT != 0);
        }
    }
    if changed {
        draw(w);
    }
    true
}

/// The row of mod `i` among `items` nearest `at` (`at` if it is none).
fn follow(items: &[Item], i: usize, at: usize) -> usize {
    items.iter().enumerate().filter(|(_, it)| **it == Item::Mod(i)).map(|(n, _)| n).min_by_key(|n| n.abs_diff(at)).unwrap_or(at)
}

/// M-J2: the choice to the first mod of the next (or the last) group.
fn jump_group(w: &mut Window, down: bool) {
    let items = items_of(w);
    w.at = next_group(&items, on_mod(&items, w.at), down);
}

/// M-J2: the chosen mod pinned to the favourites (or taken out), written as
/// the F10 menu's pin writes it.
fn pin(w: &mut Window, after: &mut After) {
    let Some((_, i)) = chosen(w) else { return };
    let mut favorites = w.favorites.clone().unwrap_or_else(mods::default_favorites);
    let pinned = mods::toggle_favorite(&mut favorites, i);
    after.writes.push((FAVORITES_KEY, mods::favorites_text(&favorites)));
    w.favorites = Some(favorites);
    let note = larp_core::i18n::format(if pinned { "mods.note.pinned" } else { "mods.note.unpinned" }, &[&label_of(i)]);
    w.notice = Some((note, Instant::now() + ASK_AGAIN));
    // (The choice stays on the mod, wherever it went.)
    let items = items_of(w);
    w.at = items.iter().position(|it| *it == Item::Mod(i)).unwrap_or(0);
}

/// M-J4: "all off" asked: the first time it says what a second time does
/// (within [`ASK_AGAIN`]); the second time every mod goes off.
fn ask_all_off(w: &mut Window, now: Instant) {
    use larp_core::i18n::format;
    match w.all_off_asked {
        Some(at) if now.duration_since(at) < ASK_AGAIN => {
            w.all_off_asked = None;
            let off = mods::all_off();
            w.notice = Some((format("mods.note.all_off", &[&off]), now + ASK_AGAIN));
        }
        _ => {
            w.all_off_asked = Some(now);
            let on = mods::switched_on().len();
            w.notice = Some((format("mods.window.all_off_again", &[&on]), now + ASK_AGAIN));
        }
    }
}

/// The line the window shows as chosen and its mod (what A and Enter press):
/// the same list and the same row [`compact`] draws.
fn chosen(w: &Window) -> Option<(usize, usize)> {
    let items = items_of(w);
    let at = on_mod(&items, w.at);
    match items.get(at) {
        Some(&Item::Mod(i)) => Some((at, i)),
        _ => None,
    }
}

/// The chosen mod pressed, as the menu's A presses it; an order given is
/// among the last mods pressed (M-J5), and the choice stays on its line.
fn press(w: &mut Window, after: &mut After) {
    let Some((at, i)) = chosen(w) else { return };
    w.at = at;
    let number = mods::last_told().map_or(0, |t| t.number);
    if mods::not_yet(i) {
        w.refused = Some((format!("✗ {}: {}", label_of(i), larp_core::i18n::text("mods.status.not_yet")), number));
        return;
    }
    match mods::press(i) {
        Err(state) => w.refused = Some((format!("✗ {}: {}", label_of(i), larp_core::i18n::text(state_text(state))), number)),
        Ok(pressed) => {
            w.refused = None;
            if matches!(pressed, mods::Pressed::Order(_)) && !w.recent.first().is_some_and(|&r| r == i) {
                note_recent(&mut w.recent, i);
                after.writes.push((RECENT_KEY, recent_text(&w.recent)));
                // (The lines may move as the last ones grow: the choice follows
                // its mod, to the line of it nearest where it was.)
                w.at = follow(&items_of(w), i, at);
            }
        }
    }
}

/// What the last mod did, as the last line says it.
fn status(w: &Window) -> Option<(String, larp_gpu::overlay::Tone)> {
    use larp_gpu::overlay::Tone;
    let told = mods::last_told();
    if let Some((text, number)) = &w.refused
        && told.as_ref().is_none_or(|t| t.number == *number)
    {
        return Some((text.clone(), Tone::Fixed));
    }
    let t = told?;
    let label = mods::index_of(t.key).map(label_of).unwrap_or_else(|| t.key.to_owned());
    let said = match t.said.as_str() {
        "done" => larp_core::i18n::text("mods.window.done").to_owned(),
        "on" => larp_core::i18n::text("menu.choice.on").to_owned(),
        "off" => larp_core::i18n::text("menu.choice.off").to_owned(),
        other => other.to_owned(),
    };
    Some((format!("{} {label}: {said}", if t.ok { "✓" } else { "✗" }), if t.ok { Tone::Now } else { Tone::Fixed }))
}

/// Final review (17/12): while the window takes the input on a risky mod,
/// its last line says the risk in words ("do not save with it on"), as the
/// F10 menu's status does: the seal alone says nothing where its picture
/// is missing.
fn risk_status(w: &Window, items: &[Item]) -> Option<(String, larp_gpu::overlay::Tone)> {
    let Some(&Item::Mod(i)) = items.get(on_mod(items, w.at)).filter(|_| w.focused) else { return None };
    let risk = risk_text(mods::risk_of(i))?;
    Some((format!("⚠ {}: {}", label_of(i), larp_core::i18n::text(risk)), larp_gpu::overlay::Tone::Later))
}

/// The window as it stands, for the screen.
fn compact(w: &Window) -> larp_gpu::menu::Compact {
    use larp_core::i18n::{format, text};
    use larp_gpu::overlay::Tone;
    let favorites = w.favorites.clone().unwrap_or_else(mods::default_favorites);
    let (items, found, total) = list_with(&favorites, &w.recent, &w.search, &label_of);
    let shown = mods::shown();
    let lines = items
        .iter()
        .map(|item| match *item {
            Item::Header(key) => larp_gpu::menu::CompactLine {
                label: text(key).to_owned(),
                value: String::new(),
                tone: Tone::Heading,
                header: true,
                // C13 (F10 art, B2): the group's picture.
                lead: group_pic(key),
                ..Default::default()
            },
            Item::Mod(i) => {
                let m = &shown[i];
                let value = match (m.kind, m.on) {
                    _ if mods::not_yet(i) => text("mods.value.not_yet").to_owned(),
                    // (C13: the ‹ › are drawn by the menu, never in the value's text.)
                    (Kind::Pick, _) => m.value.clone(),
                    (Kind::Once, _) => text("mods.value.once").to_owned(),
                    (Kind::Switch, true) => text("menu.choice.on").to_owned(),
                    (Kind::Switch, false) => text("menu.choice.off").to_owned(),
                };
                let tone = match m.state {
                    _ if mods::not_yet(i) => Tone::Fixed,
                    mods::State::Ready => Tone::Now,
                    mods::State::Waiting | mods::State::NoTitle => Tone::Later,
                    mods::State::Off | mods::State::OtherBuild => Tone::Fixed,
                };
                larp_gpu::menu::CompactLine {
                    label: label_of(i),
                    value,
                    tone,
                    header: false,
                    badges: mod_badges(i, m),
                    // (Final review, 17/12: only a pick has ‹ ›, on the chosen line.)
                    steps: m.kind == Kind::Pick && !mods::not_yet(i),
                    ..Default::default()
                }
            }
        })
        .collect();
    let key = mods::WINDOW_VKS.iter().position(|&v| v == w.key && v != 0).map(|k| mods::WINDOW_KEYS[k]);
    let pad = match (w.pad_shoulder, w.pad_hold) {
        (PAD_RB, _) => Some(text(mods::WINDOW_PADS[1])),
        (PAD_LB, _) => Some(text(mods::WINDOW_PADS[2])),
        (_, HOLD_VIEW) => Some(text(mods::WINDOW_PADS[mods::PAD_HOLD_VIEW])),
        (_, HOLD_MENU) => Some(text(mods::WINDOW_PADS[mods::PAD_HOLD_MENU])),
        (_, HOLD_GUIDE) => Some(text(mods::WINDOW_PADS[mods::PAD_HOLD_GUIDE])),
        _ => None,
    };
    // C8 (M-J3): its size, opacity and place as chosen.
    let (scale, opacity, place) = looks();
    let opens = [key, pad].into_iter().flatten().collect::<Vec<_>>().join(" / ");
    larp_gpu::menu::Compact {
        title: text("mods.window.title").to_owned(),
        search: w.search.clone(),
        count: format!("{found} / {total}"),
        lines,
        at: on_mod(&items, w.at),
        right: w.right,
        focused: w.focused,
        footer: format(if w.focused { "mods.window.footer" } else { "mods.window.footer_game" }, &[&opens]),
        status: notice(w).or_else(|| risk_status(w, &items)).or_else(|| status(w)),
        scale,
        opacity,
        place,
        hover: w.pointer.hover,
        pressed: w.pointer.shown_pressed(),
        footer_parts: footer_parts(key, pad, w.focused),
        calm: crate::settings::reduce_motion(),
        ..Default::default()
    }
}

/// M-J4: the line said for a while (asked "all off", a pin), while it is fresh.
fn notice(w: &Window) -> Option<(String, larp_gpu::overlay::Tone)> {
    let (text, until) = w.notice.as_ref()?;
    (Instant::now() < *until).then(|| (text.clone(), larp_gpu::overlay::Tone::Later))
}

/// C8 (M-J3): the window's size, opacity and place, as its settings
/// (`mods::Group::Window`) have them.
fn looks() -> (f32, f32, larp_gpu::menu::Place) {
    use larp_gpu::menu::Place;
    let at = |key: &str| mods::index_of(key).map_or(0, mods::picked);
    let scale = mods::WINDOW_SCALE_OF.get(at("window_scale")).copied().unwrap_or(1.0);
    let opacity = mods::WINDOW_OPACITY_OF.get(at("window_opacity")).copied().unwrap_or(1.0);
    let place = match at("window_place") {
        1 => Place::Top,
        2 => Place::Middle,
        _ => Place::Side,
    };
    (scale, opacity, place)
}

/// The window drawn again, if it changed.
fn draw(w: &mut Window) {
    if !w.open {
        return;
    }
    let now = compact(w);
    if w.shown.as_ref() != Some(&now) {
        larp_gpu::menu::show_compact(now.clone());
        w.shown = Some(now);
    }
}

/// While the window is open: drawn again as the mods' states change (and
/// again after the F10 menu closed over it).
fn start_refresh() {
    if REFRESHING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("favela-mods-window".into()).spawn(|| {
        loop {
            std::thread::sleep(REFRESH);
            // (Asked before the window's lock: the menu takes that one under its own.)
            let menu_open = crate::settings::is_open();
            let mut guard = window();
            let Some(w) = guard.as_mut() else { break };
            if !w.open {
                break;
            }
            if menu_open {
                // (The menu covers it: drawn whole again once the menu is gone.)
                w.shown = None;
                continue;
            }
            draw(w);
        }
        REFRESHING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        REFRESHING.store(false, Ordering::Release);
    }
}

/// One test at a time on what this module keeps for the whole process (the
/// F10 menu's tests set the window's key, which closes it).
#[cfg(test)]
pub(crate) fn test_alone() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_words_without_case_or_accents() {
        assert_eq!(fold("Câmera LENTA, Ação"), "camera lenta, acao");
        assert!(matches("Câmera lenta", "slow_motion", "camera"));
        assert!(matches("Câmera lenta", "slow_motion", "LEN cam"));
        assert!(matches("Câmera lenta", "slow_motion", "slow"));
        assert!(!matches("Câmera lenta", "slow_motion", "carro"));
        assert!(matches("Qualquer", "x", "  "));
    }

    #[test]
    fn the_list_has_both_tabs_once_and_is_filtered_as_typed() {
        let label = |i: usize| MODS[i].key.to_owned();
        let favorites = mods::default_favorites();
        let (items, found, total) = list(&favorites, "", &label);
        assert_eq!(found, total);
        assert_eq!(items[0], Item::Header("mods.group.favorites"));
        let mut seen: Vec<usize> = items.iter().filter_map(|i| if let Item::Mod(m) = i { Some(*m) } else { None }).collect();
        seen.sort_unstable();
        let every: Vec<usize> = (0..MODS.len()).filter(|&i| MODS[i].group != mods::Group::Window).collect();
        assert_eq!(seen, every, "both tabs, each mod once, not the window's own settings");
        assert!(seen.contains(&mods::index_of("become").unwrap()) && seen.contains(&mods::index_of("heal").unwrap()));
        // Typed: only what matches, under its group's name.
        let (items, found, _) = list(&favorites, "vehicle", &label);
        assert!(found > 3 && found < total);
        for (n, item) in items.iter().enumerate() {
            match item {
                Item::Mod(i) => assert!(MODS[*i].key.contains("vehicle"), "{}", MODS[*i].key),
                Item::Header(_) => assert!(matches!(items.get(n + 1), Some(Item::Mod(_)))),
            }
        }
        let (items, found, _) = list(&favorites, "nothing-like-this", &label);
        assert!(items.is_empty() && found == 0);
        // The cursor goes from mod to mod, past the groups' names.
        let (items, _, _) = list(&favorites, "", &label);
        let first = on_mod(&items, 0);
        assert_eq!(first, 1);
        assert!(matches!(items[next_mod(&items, first, true)], Item::Mod(_)));
        assert_eq!(on_mod(&[], 3), 0);
    }

    #[test]
    fn its_key_opens_it_takes_the_input_and_gives_it_back() {
        let _alone = test_alone();
        *window() = None;
        configure(4, 1, 1, 1);
        {
            let guard = window();
            let w = guard.as_ref().unwrap();
            assert_eq!((w.key, w.right, w.pad_shoulder, w.pad_hold), (0x73, false, PAD_RB, HOLD_NONE));
        }
        // Closed: the game gets everything but the key.
        assert!(!input(&[(0x57, 'w' as u32)], 0));
        assert!(!input(&[], 0));
        assert!(input(&[(0x73, 0)], 0), "F4 opens it and is not the game's");
        assert!(is_open());
        // Open and focused: what is typed is looked for; the game gets nothing.
        assert!(input(&[(0x43, 'c' as u32)], 0));
        assert!(input(&[(0x41, 'a' as u32)], 0));
        assert_eq!(window().as_ref().unwrap().search, "ca");
        assert!(input(&[(VK_BACK, 8)], 0));
        assert_eq!(window().as_ref().unwrap().search, "c");
        // Esc gives the input back; the window stays open.
        assert!(input(&[(VK_ESCAPE, 27)], 0));
        assert!(!input(&[(0x57, 'w' as u32)], 0), "the game has the input again");
        assert!(is_open());
        // The key takes it again; again closes it.
        assert!(input(&[(0x73, 0)], 0));
        assert!(window().as_ref().unwrap().focused);
        assert!(input(&[], 0));
        assert!(input(&[(0x73, 0)], 0));
        assert!(!is_open());
        // The pad: RB held, then down.
        assert!(!input(&[], PAD_RB));
        assert!(input(&[], PAD_RB | PAD_DOWN));
        assert!(is_open());
        assert!(input(&[], PAD_RB));
        assert!(input(&[], PAD_B), "B gives the input back");
        assert!(!input(&[], 0));
        // Neither a key nor buttons: closed.
        configure(0, 0, 0, 1);
        assert!(!is_open());
        *window() = None;
    }

    /// The user's 0.6.12 report: A or Enter presses the line the window
    /// shows as chosen, as soon as it opens, after a search and after moves.
    #[test]
    fn a_or_enter_presses_the_line_shown_as_chosen() {
        let _alone = test_alone();
        *window() = None;
        configure(4, 1, 1, 1);
        assert!(input(&[(0x73, 0)], 0), "F4 opens it");
        let drawn = |w: &Window| {
            let favorites = w.favorites.clone().unwrap_or_else(mods::default_favorites);
            let (items, _, _) = list(&favorites, &w.search, &label_of);
            match items.get(compact(w).at) {
                Some(&Item::Mod(i)) => Some(i),
                _ => None,
            }
        };
        {
            let guard = window();
            let w = guard.as_ref().unwrap();
            assert!(chosen(w).is_some(), "at once: a line is chosen, no move first");
            assert_eq!(chosen(w).map(|c| c.1), drawn(w));
        }
        for c in "become".chars() {
            assert!(input(&[(c.to_ascii_uppercase() as u8, c as u32)], 0));
            assert!(input(&[], 0));
        }
        for moves in 0..3 {
            let guard = window();
            let w = guard.as_ref().unwrap();
            let (_, i) = chosen(w).expect("a mod matches");
            assert_eq!(Some(i), drawn(w), "after {moves} move(s) down");
            assert!(MODS[i].key.contains("become") || fold(&label_of(i)).contains("become"), "{}", MODS[i].key);
            drop(guard);
            assert!(input(&[(VK_DOWN, 0)], 0));
            assert!(input(&[], 0));
        }
        // A search shortened keeps a line of the list chosen, the one drawn.
        assert!(input(&[(VK_BACK, 8)], 0));
        {
            let guard = window();
            let w = guard.as_ref().unwrap();
            assert_eq!(chosen(w).map(|c| c.1), drawn(w));
        }
        configure(0, 0, 0, 1);
        *window() = None;
    }

    #[test]
    fn view_held_alone_opens_it_and_the_hold_is_kept() {
        let _alone = test_alone();
        *window() = None;
        configure(0, 0, mods::PAD_HOLD_VIEW, 2);
        assert_eq!(pad_hold(), (HOLD_VIEW, 1500));
        assert!(ACTIVE.load(Ordering::Relaxed), "a button held alone is enough");
        // Without the shortcut made (gameinput's filter says so), the pad is the game's.
        assert!(!input(&[], PAD_DOWN));
        assert!(input(&[], PAD_HOLD), "made: it opens");
        assert!(is_open());
        assert!(input(&[], 0));
        assert!(input(&[], PAD_HOLD), "made again while it has the input: it closes");
        assert!(!is_open());
        configure(0, 0, mods::PAD_HOLD_MENU, 0);
        assert_eq!(pad_hold(), (HOLD_MENU, 500));
        configure(0, 0, 0, 0);
        assert_eq!(pad_hold().0, HOLD_NONE);
        assert!(!ACTIVE.load(Ordering::Relaxed));
        *window() = None;
    }

    /// C13 (F10 art, B2): one seal for each state of a mod, and its value
    /// in words always there (a seal never alone).
    #[test]
    fn selo_segue_o_estado() {
        use mods::State::{NoTitle, Off, OtherBuild, Ready, Waiting};
        assert_eq!(state_pic(true, Ready, Kind::Switch, true), Some(Pic::SeloAindaNao), "not in this build first");
        assert_eq!(state_pic(false, Ready, Kind::Switch, true), Some(Pic::SeloLigado));
        assert_eq!(state_pic(false, Ready, Kind::Switch, false), None, "off: its value says so");
        assert_eq!(state_pic(false, Ready, Kind::Once, false), None);
        for state in [Waiting, NoTitle] {
            assert_eq!(state_pic(false, state, Kind::Pick, false), Some(Pic::SeloEsperando), "{state:?}");
        }
        for state in [Off, OtherBuild] {
            assert_eq!(state_pic(false, state, Kind::Switch, true), Some(Pic::SeloIndisponivel), "{state:?}");
        }
        let w = Window { right: true, ..Window::default() };
        let shown = compact(&w);
        assert!(shown.lines.iter().any(|l| !l.header));
        for line in shown.lines.iter().filter(|l| !l.header) {
            assert!(!line.value.trim().is_empty(), "{}: a value in words", line.label);
            assert!(!line.value.contains(['‹', '›']), "{}: the arrows are the menu's", line.label);
            assert!(line.badges.len() <= 2, "{}: {:?}", line.label, line.badges);
        }
    }

    /// C13 (B2): an extreme mod says not to save with it on, in words and
    /// with its seal; one that takes care in a mission, its own.
    #[test]
    fn risco_extremo_avisa_nao_salvar() {
        assert_eq!(risk_pic(mods::Risk::Extreme), Some(Pic::RiscoExtremo));
        assert_eq!(risk_text(mods::Risk::Extreme), Some("mods.risk.extreme"));
        assert_eq!(risk_pic(mods::Risk::Mission), Some(Pic::RiscoCuidado));
        assert_eq!(risk_text(mods::Risk::Mission), Some("mods.risk.mission"));
        let pt = include_str!("../../../locales/pt-BR.json");
        assert!(pt.contains("\"mods.risk.extreme\": \"Não salve com este mod ligado\""));
        let said = larp_core::i18n::lookup("mods.risk.extreme").expect("its words");
        assert!(!said.is_empty() && said != "mods.risk.extreme");
    }

    /// C13 (B2, D9): a safe mod draws no risk seal.
    #[test]
    fn seguro_sem_figura() {
        assert_eq!(risk_pic(mods::Risk::Safe), None);
        assert_eq!(risk_text(mods::Risk::Safe), None);
        let shown = mods::shown();
        for i in (0..MODS.len()).filter(|&i| mods::risk_of(i) == mods::Risk::Safe) {
            let badges = mod_badges(i, &shown[i]);
            assert!(!badges.iter().any(|b| matches!(b, Pic::RiscoSeguro | Pic::RiscoCuidado | Pic::RiscoExtremo)), "{}: {badges:?}", MODS[i].key);
        }
    }

    /// C13 (B2; Codex's second delivery): every group has its picture, the
    /// extreme tab's their own (no stand-in any more), none shared.
    #[test]
    fn grupo_extremo_tem_figura_propria() {
        assert_eq!(group_pic("mods.group.favorites"), Some(Pic::GrupoFavoritos));
        let mut seen = vec![Pic::GrupoFavoritos];
        for g in mods::GROUPS {
            let pic = group_pic(g.key()).unwrap_or_else(|| panic!("{} has no picture", g.key()));
            assert!(!seen.contains(&pic), "{}: {pic:?} twice", g.key());
            seen.push(pic);
        }
        for (g, pic) in [
            (mods::Group::Character, Pic::GrupoPersonagem),
            (mods::Group::Size, Pic::GrupoTamanho),
            (mods::Group::Cars, Pic::GrupoCarros),
            (mods::Group::Fun, Pic::GrupoDiversao),
            (mods::Group::Window, Pic::GrupoJanela),
        ] {
            assert!(g.extreme());
            assert_eq!(group_pic(g.key()), Some(pic));
        }
        assert_eq!(group_pic("mods.group.nothing"), None);
        // The window's headers carry them too.
        let w = Window { right: true, ..Window::default() };
        for line in compact(&w).lines.iter().filter(|l| l.header) {
            assert!(line.lead.is_some(), "{}", line.label);
        }
    }

    /// C13 (B4): the window's last line in pieces: what opens it first.
    #[test]
    fn rodape_da_janelinha_em_partes() {
        let parts = footer_parts(Some("F4"), None, true);
        assert_eq!(parts.first(), Some(&HintPart::Key("F4".to_owned())));
        assert!(parts.len() > 6);
        let game = footer_parts(None, Some("RB + ↓"), false);
        assert_eq!(game, [HintPart::Text("RB + ↓".to_owned()), HintPart::Text(larp_core::i18n::text("mods.window.hint.use").to_owned())]);
    }

    /// A fresh window with F4 for its key, at the left, no pad's buttons,
    /// and nothing kept from the game.
    fn fresh() {
        *window() = None;
        TAKES_INPUT.store(false, Ordering::Release);
        *swallow() = Swallow { keys: Vec::new(), buttons: 0, until: None };
        RECENT_READ.store(true, Ordering::Relaxed);
        configure(4, 1, 0, 1);
    }

    /// The window opened with F4 and `search` typed in.
    fn open_with(search: &str) {
        assert!(input(&[(0x73, 0)], 0), "F4 opens it");
        assert!(input(&[], 0));
        for c in search.chars() {
            assert!(input(&[(c.to_ascii_uppercase() as u8, c as u32)], 0));
            assert!(input(&[], 0));
        }
    }

    fn chosen_now() -> Option<usize> {
        window().as_ref().and_then(chosen).map(|c| c.1)
    }

    /// P5 (C1): whether the window takes the input follows its focus,
    /// read without its lock.
    #[test]
    fn takes_input_segue_o_foco() {
        let _alone = test_alone();
        fresh();
        assert!(!takes_input());
        open_with("");
        assert!(takes_input(), "open and focused");
        assert!(input(&[(VK_ESCAPE, 27)], 0));
        assert!(!takes_input(), "Esc gave the game back");
        assert!(!input(&[], 0));
        assert!(input(&[(0x73, 0)], 0));
        assert!(takes_input(), "taken again");
        assert!(input(&[], 0));
        assert!(input(&[(0x73, 0)], 0));
        assert!(!takes_input() && !is_open(), "closed");
        // (Let go first: a key held on is no new press.)
        assert!(!input(&[], 0));
        open_with("");
        configure(0, 0, 0, 1);
        assert!(!takes_input(), "no key, no buttons: closed");
        *window() = None;
    }

    /// P5 (B02, C2): Esc (and B) held when the game gets the input back
    /// are kept from it until let go, 2 s at most.
    #[test]
    fn esc_engolido_ate_soltar_depois_de_desfocar() {
        let _alone = test_alone();
        fresh();
        open_with("");
        assert!(input(&[(VK_ESCAPE, 27)], 0));
        assert_eq!(swallowed_keys(), [VK_ESCAPE]);
        assert!(!input(&[(VK_ESCAPE, 27)], 0), "the game has the input...");
        assert_eq!(swallowed_keys(), [VK_ESCAPE], "...but not the Esc still held: no pause");
        assert!(!input(&[], 0));
        assert!(swallowed_keys().is_empty(), "let go: nothing kept");
        // B on the pad, the same.
        assert!(input(&[(0x73, 0)], 0));
        assert!(input(&[], 0));
        assert!(input(&[], PAD_B));
        assert_eq!(swallowed_buttons(), PAD_B);
        assert!(!input(&[], PAD_B | PAD_A));
        assert_eq!(swallowed_buttons(), PAD_B, "only what was held then");
        // Never longer than 2 s.
        prune_swallow(&[], PAD_B, Instant::now() + SWALLOW_FOR + Duration::from_millis(10));
        assert_eq!(swallowed_buttons(), 0);
        // The key that closes it, too.
        assert!(input(&[(0x73, 0)], 0));
        assert!(input(&[], 0));
        assert!(input(&[(0x73, 0)], 0));
        assert_eq!(swallowed_keys(), [0x73]);
        *window() = None;
        *swallow() = Swallow { keys: Vec::new(), buttons: 0, until: None };
    }

    /// P5 (B04): → held on a switch does nothing (no order a poll, as the
    /// player's report had it); only A or Enter turns it, once.
    #[test]
    fn segurar_direita_em_switch_gera_uma_ordem() {
        let _alone = test_alone();
        fresh();
        mods::test_install(Some(true));
        open_with("invincible");
        let i = chosen_now().expect("a mod matches");
        assert_eq!(MODS[i].kind, Kind::Switch, "{}", MODS[i].key);
        let _ = mods::test_orders();
        let until = Instant::now() + Duration::from_millis(600);
        while Instant::now() < until {
            assert!(input(&[(VK_RIGHT, 0)], PAD_RIGHT));
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(input(&[], 0));
        assert!(mods::test_orders().is_empty(), "→ is no press on a switch");
        assert!(input(&[(VK_RETURN, 13)], 0));
        assert!(input(&[], 0));
        assert_eq!(mods::test_orders(), [mods::Order::Set(i, true)], "Enter: one order");
        mods::all_off();
        let _ = mods::test_orders();
        mods::test_install(None);
        *window() = None;
    }

    /// P5 (B04): a pick's ← → repeat while held; ↑ ↓ repeat anywhere.
    #[test]
    fn repeticao_so_em_pick() {
        let _alone = test_alone();
        fresh();
        open_with("hour_pick");
        let i = chosen_now().expect("hour_pick");
        assert_eq!(MODS[i].key, "hour_pick");
        mods::choose(i, 0);
        let until = Instant::now() + REPEAT_AFTER + Duration::from_millis(250);
        while Instant::now() < until {
            assert!(input(&[(VK_RIGHT, 0)], 0));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(input(&[], 0));
        assert!(mods::picked(i) >= 2, "held: repeated ({})", mods::picked(i));
        mods::choose(i, 0);
        // ↑ ↓ repeat on any line.
        assert!(input(&[(VK_BACK, 8)], 0));
        for _ in 0..9 {
            assert!(input(&[(VK_BACK, 8)], 0));
            assert!(input(&[], 0));
        }
        let first = window().as_ref().map(|w| on_mod(&items_of(w), w.at)).unwrap();
        let until = Instant::now() + REPEAT_AFTER + Duration::from_millis(250);
        while Instant::now() < until {
            assert!(input(&[(VK_DOWN, 0)], 0));
            std::thread::sleep(Duration::from_millis(10));
        }
        let now = window().as_ref().map(|w| on_mod(&items_of(w), w.at)).unwrap();
        assert!(now > first + 2, "held ↓ went on ({first} -> {now})");
        *window() = None;
    }

    /// P5 (B41, C7): the menu closed: the window is drawn whole again at once.
    #[test]
    fn menu_closed_redesenha() {
        let _alone = test_alone();
        fresh();
        open_with("");
        if let Some(w) = window().as_mut() {
            w.shown = Some(larp_gpu::menu::Compact { title: "old".to_owned(), ..Default::default() });
        }
        menu_closed();
        {
            let guard = window();
            let w = guard.as_ref().unwrap();
            assert_eq!(w.shown.as_ref(), Some(&compact(w)), "drawn again");
        }
        assert!(takes_input());
        *window() = None;
        menu_closed();
    }

    /// P5 (M-J1): a click on a line presses it (passing over chose it); a
    /// click outside gives the game back.
    #[test]
    fn clique_na_linha_aperta() {
        let _alone = test_alone();
        fresh();
        mods::test_install(Some(true));
        open_with("invincible");
        let _ = mods::test_orders();
        let mut after = After::default();
        {
            let mut guard = window();
            let w = guard.as_mut().unwrap();
            let items = items_of(w);
            let row = items.iter().position(|it| matches!(it, Item::Mod(i) if MODS[*i].key == "invincible")).unwrap();
            assert!(pointer_act(w, CompactHit::Row(row), &mut after));
            assert_eq!(chosen(w).map(|c| c.1), mods::index_of("invincible"));
        }
        let i = mods::index_of("invincible").unwrap();
        assert_eq!(mods::test_orders(), [mods::Order::Set(i, true)], "one click, one press");
        {
            let mut guard = window();
            let w = guard.as_mut().unwrap();
            assert!(pointer_act(w, CompactHit::Outside, &mut after));
            assert!(w.open && !w.focused, "outside: the game has it again");
        }
        assert!(!takes_input() || window().as_ref().is_some_and(|w| !w.focused));
        assert_eq!(after.writes.iter().map(|w| w.0).collect::<Vec<_>>(), [RECENT_KEY], "the mod pressed is a recent one");
        mods::all_off();
        let _ = mods::test_orders();
        mods::test_install(None);
        *window() = None;
    }

    /// P5 (M-J2): on a DualSense the last line has its own pictures:
    /// ○ gives back, △ pins, L1/R1 go from group to group.
    #[test]
    fn rodape_com_nomes_ps() {
        use crate::settings::HintDevice;
        let ps = footer_parts_for(HintDevice::PlayStation, Some("F4"), Some("RB + ↓"), true);
        for pic in [Pic::PsCirculo, Pic::PsTriangulo, Pic::PsL1, Pic::PsR1, Pic::PsCruz] {
            assert!(ps.contains(&HintPart::Button(pic)), "{pic:?}: {ps:?}");
        }
        assert!(!ps.contains(&HintPart::Button(Pic::PadB)), "no Xbox name on a DualSense");
        let xbox = footer_parts_for(HintDevice::Xbox, None, Some("RB + ↓"), true);
        assert!(xbox.contains(&HintPart::Button(Pic::PadY)) && xbox.contains(&HintPart::Button(Pic::PadLb)));
        let keys = footer_parts_for(HintDevice::Keyboard, Some("F4"), None, true);
        assert!(keys.contains(&HintPart::Key("Ins".to_owned())) && keys.contains(&HintPart::Key("PgUp".to_owned())));
    }

    /// P5 (M-J2): LB/RB (and Page Up/Down) go to the first mod of the next
    /// or the last group, round; Home/End to the first and the last.
    #[test]
    fn lb_rb_pulam_grupo() {
        let _alone = test_alone();
        let label = |i: usize| MODS[i].key.to_owned();
        let (items, _, _) = list(&mods::default_favorites(), "", &label);
        let first = on_mod(&items, 0);
        let second = next_group(&items, first, true);
        assert!(matches!(items[second - 1], Item::Header(_)), "the first mod under the next name");
        assert_ne!(second, first);
        assert_eq!(next_group(&items, second, false), first);
        assert_eq!(next_group(&items, end_mod(&items, false), true), first, "round");
        assert_eq!(end_mod(&items, true), first);
        assert!(matches!(items[end_mod(&items, false)], Item::Mod(_)));
        // Through the window: RB (no shoulder of its own here).
        fresh();
        open_with("");
        let at = |_: ()| window().as_ref().map(|w| on_mod(&items_of(w), w.at)).unwrap();
        let before = at(());
        assert!(input(&[], PAD_RB));
        assert!(input(&[], 0));
        let items = window().as_ref().map(items_of).unwrap();
        assert_eq!(at(()), next_group(&items, before, true));
        assert!(input(&[(VK_PRIOR, 0)], 0));
        assert!(input(&[], 0));
        assert_eq!(at(()), before);
        assert!(input(&[(VK_END, 0)], 0));
        assert_eq!(at(()), end_mod(&items, false));
        *window() = None;
    }

    /// P5 (M-J5): the last mods pressed on top, each once, four at most;
    /// written and read back by their keys.
    #[test]
    fn recentes_no_topo() {
        let (a, b) = (mods::index_of("heal").unwrap(), mods::index_of("flip_vehicle").unwrap());
        let mut recent = Vec::new();
        for i in [a, b, a] {
            note_recent(&mut recent, i);
        }
        assert_eq!(recent, [a, b]);
        for key in ["engine", "seatbelt", "no_ragdoll", "fast_run"] {
            note_recent(&mut recent, mods::index_of(key).unwrap());
        }
        assert_eq!(recent.len(), MOST_RECENT);
        assert_eq!(parse_recent(&recent_text(&recent)), recent);
        assert_eq!(parse_recent("heal, nothing,heal,window_key"), [a], "unknown, twice and the window's own left out");
        let label = |i: usize| MODS[i].key.to_owned();
        let (items, found, total) = list_with(&[a], &[b, a], "", &label);
        assert_eq!(items[0], Item::Header(RECENT_GROUP));
        assert_eq!(items[1], Item::Mod(b));
        assert_eq!(items[2], Item::Header("mods.group.favorites"), "a favourite is not among the last ones again");
        assert_eq!(found, total, "a mod shown twice is counted once");
        assert_eq!(follow(&items, b, 40), items.iter().rposition(|it| *it == Item::Mod(b)).unwrap());
        assert_eq!(follow(&items, b, 0), 1);
    }

    /// P5 (M-J4): "all off" asks first, and goes at the second within 3 s.
    #[test]
    fn desligar_tudo_pergunta_antes() {
        let mut w = Window { right: true, ..Window::default() };
        let now = Instant::now();
        ask_all_off(&mut w, now);
        assert!(w.all_off_asked.is_some() && w.notice.is_some());
        ask_all_off(&mut w, now + Duration::from_millis(500));
        assert!(w.all_off_asked.is_none(), "done at the second");
        ask_all_off(&mut w, now);
        ask_all_off(&mut w, now + ASK_AGAIN + Duration::from_millis(1));
        assert!(w.all_off_asked.is_some(), "too late: asked again");
    }

    /// P5 (C8, M-J3): the size, opacity and place as chosen.
    #[test]
    fn tamanho_opacidade_e_lugar() {
        let at = |k: &str| mods::index_of(k).unwrap();
        mods::choose(at("window_scale"), 3);
        mods::choose(at("window_opacity"), 2);
        mods::choose(at("window_place"), 1);
        assert_eq!(looks(), (1.5, 0.7, larp_gpu::menu::Place::Top));
        for k in ["window_scale", "window_opacity", "window_place"] {
            mods::choose(at(k), 0);
        }
        assert_eq!(looks(), (1.0, 1.0, larp_gpu::menu::Place::Side), "as before");
    }
}
