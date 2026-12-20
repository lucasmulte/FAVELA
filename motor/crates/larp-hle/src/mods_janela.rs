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

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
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
/// Which button [`pad_hold`] names.
pub const HOLD_NONE: u32 = 0;
pub const HOLD_VIEW: u32 = 1;
pub const HOLD_MENU: u32 = 2;

/// Virtual keys the window reads.
const VK_BACK: u8 = 0x08;
const VK_RETURN: u8 = 0x0D;
const VK_ESCAPE: u8 = 0x1B;
const VK_LEFT: u8 = 0x25;
const VK_UP: u8 = 0x26;
const VK_RIGHT: u8 = 0x27;
const VK_DOWN: u8 = 0x28;
const VK_DELETE: u8 = 0x2E;

/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(70);
/// How often the window is drawn again while open (what the mods did).
const REFRESH: Duration = Duration::from_millis(250);
/// The most typed.
const MOST_TYPED: usize = 32;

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
    /// button held alone ([`HOLD_VIEW`], [`HOLD_MENU`]; 0: none).
    key: u8,
    pad_shoulder: u32,
    pad_hold: u32,
    favorites: Option<Vec<usize>>,
    /// What was held at the last poll.
    keys: Vec<u8>,
    buttons: u32,
    repeat: Option<(u32, Instant)>,
    /// A press refused here (the mod's state), shown until the next mod's.
    refused: Option<(String, u64)>,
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
        _ => HOLD_NONE,
    };
    HOLD_MS.store(mods::WINDOW_HOLD_MS.get(hold).copied().unwrap_or(1000), Ordering::Relaxed);
    HOLD_BUTTON.store(w.pad_hold, Ordering::Relaxed);
    let any = w.key != 0 || w.pad_shoulder != 0 || w.pad_hold != HOLD_NONE;
    ACTIVE.store(any, Ordering::Release);
    // Neither a key nor buttons: it closes.
    if !any && w.open {
        w.open = false;
        w.focused = false;
        larp_gpu::menu::hide_compact();
    }
    if w.open {
        w.shown = None;
    }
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
/// read without the window's lock. Kept by [`input`], [`configure`] and
/// closing once P5 wires it; nothing stores it yet, so it stays false.
static TAKES_INPUT: AtomicBool = AtomicBool::new(false);

/// Contract C1: whether the window takes the keyboard, the mouse and the
/// pads now (open and focused), so the hub holds them back from the title.
pub fn takes_input() -> bool {
    TAKES_INPUT.load(Ordering::Acquire)
}

/// Contract C2: the keys held when the window gave the input back, held
/// back from the title until each is let go (at most 2 s). None yet.
pub fn swallowed_keys() -> Vec<u8> {
    Vec::new()
}

/// Contract C2: the pad's buttons (`PAD_*` bits) held when the window gave
/// the input back, held back like [`swallowed_keys`]. None yet.
pub fn swallowed_buttons() -> u32 {
    0
}

/// Contract C7: the F10 menu closed (`settings::menu`'s `close_with`): the
/// window, if open, is drawn again. Nothing yet.
pub fn menu_closed() {}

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
    let listed = |i: usize| MODS[i].group != mods::Group::Window;
    let wanted = |i: usize| listed(i) && matches(&label(i), MODS[i].key, search);
    let pinned: Vec<usize> = favorites.iter().copied().filter(|&i| i < MODS.len() && listed(i)).collect();
    let mut items = Vec::new();
    let mut add = |key: &'static str, mods: Vec<usize>| {
        if !mods.is_empty() {
            items.push(Item::Header(key));
            items.extend(mods.into_iter().map(Item::Mod));
        }
    };
    add("mods.group.favorites", pinned.iter().copied().filter(|&i| wanted(i)).collect());
    for group in mods::GROUPS {
        add(group.key(), (0..MODS.len()).filter(|&i| MODS[i].group == group && !pinned.contains(&i) && wanted(i)).collect());
    }
    let total = (0..MODS.len()).filter(|&i| listed(i)).count();
    let found = items.iter().filter(|i| matches!(i, Item::Mod(_))).count();
    (items, found, total)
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
    use crate::settings::{HintDevice, Press, hint_device, press_parts};
    use larp_core::i18n::text;
    let device = hint_device();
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
    parts.extend(press_parts(Press::Default, device));
    parts.push(words("mods.window.hint.clear"));
    parts
}

/// C13 (B3): a click let go on `target`: a mod's line is chosen (a second
/// click on the chosen one presses it), the chosen pick's ‹ or › chooses.
/// True if anything changed.
fn pointer_act(w: &mut Window, target: CompactHit) -> bool {
    let favorites = w.favorites.clone().unwrap_or_else(mods::default_favorites);
    let (items, _, _) = list(&favorites, &w.search, &label_of);
    match target {
        CompactHit::Row(r) if matches!(items.get(r), Some(Item::Mod(_))) => {
            if on_mod(&items, w.at) == r {
                press(w);
            } else {
                w.at = r;
            }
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
        _ => false,
    }
}

/// The window's poll share: the keys held now (with what each writes) and
/// the pad's buttons held ([`PAD_A`]...). True if the game is to get none of
/// this poll's input (the window takes it). Nothing while the F10 menu is
/// open: the menu comes first.
pub fn input(keys: &[(u8, u32)], buttons: u32) -> bool {
    if !ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    // (`is_open` lets the menu's lock go before the window's is taken.)
    if crate::settings::is_open() {
        // Final review (17/12): the menu over it takes the pointer; a press
        // begun on the window acts on nothing once the menu is gone.
        if let Some(w) = window().as_mut() {
            w.pointer = PointerHold::default();
        }
        return false;
    }
    let mut guard = window();
    let Some(w) = guard.as_mut() else { return false };
    let held: Vec<u8> = keys.iter().map(|k| k.0).collect();
    let new_keys: Vec<(u8, u32)> = keys.iter().copied().filter(|k| !w.keys.contains(&k.0)).collect();
    let new_buttons = buttons & !w.buttons;
    w.keys = held;
    w.buttons = buttons;
    let combo = w.pad_shoulder != 0 && buttons & w.pad_shoulder != 0 && new_buttons & PAD_DOWN != 0;
    let key = w.key != 0 && new_keys.iter().any(|k| k.0 == w.key);
    let held_alone = w.pad_hold != HOLD_NONE && new_buttons & PAD_HOLD != 0;
    if key || combo || held_alone {
        // (Opened, taken again or closed: what the pointer held before is let go.)
        w.pointer = PointerHold::default();
        match (w.open, w.focused) {
            (false, _) => {
                w.open = true;
                w.focused = true;
                start_refresh();
            }
            (true, false) => w.focused = true,
            (true, true) => {
                w.open = false;
                w.focused = false;
                w.shown = None;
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
    // C13 (F10 art, B3): the pointer (C4; what is under it, C5): C4 tells
    // the press, not the hold, so a click acts at the next poll.
    let mut pointed = false;
    match crate::modules::gameinput::mnk::overlay_pointer() {
        Some(p) => {
            let before = (w.pointer.hover, w.pointer.shown_pressed());
            if let Some(target) = w.pointer.step(larp_gpu::menu::compact_hit(p.x, p.y), p.left) {
                pointed |= pointer_act(w, target);
            }
            pointed |= before != (w.pointer.hover, w.pointer.shown_pressed());
        }
        // (Final review, 17/12: no pointer, or the game without the focus.)
        None => pointed |= w.pointer.clear(),
    }
    let now = Instant::now();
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
    let held_dirs = keys.iter().fold(0, |all, k| all | dir_of(k.0)) | pad_dirs(buttons);
    let mut act = new_keys.iter().fold(0, |all, k| all | dir_of(k.0)) | pad_dirs(new_buttons);
    match w.repeat {
        _ if act != 0 => w.repeat = Some((act & act.wrapping_neg(), now + REPEAT_AFTER)),
        Some((d, _)) if held_dirs & d == 0 => w.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            w.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    let mut changed = act != 0 || pointed;
    for &(vk, code) in &new_keys {
        match vk {
            VK_ESCAPE => {
                w.focused = false;
                w.pointer = PointerHold::default();
                changed = true;
            }
            VK_BACK => {
                changed |= w.search.pop().is_some();
            }
            VK_DELETE => {
                changed |= !w.search.is_empty();
                w.search.clear();
            }
            VK_RETURN => {
                press(w);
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
    if new_buttons & PAD_B != 0 {
        w.focused = false;
        w.pointer = PointerHold::default();
        changed = true;
    }
    if new_buttons & PAD_X != 0 && !w.search.is_empty() {
        w.search.clear();
        changed = true;
    }
    if new_buttons & PAD_A != 0 {
        press(w);
        changed = true;
    }
    if act & (UP | DOWN | LEFT | RIGHT) != 0 && w.focused {
        let favorites = w.favorites.clone().unwrap_or_else(mods::default_favorites);
        let (items, _, _) = list(&favorites, &w.search, &label_of);
        let at = on_mod(&items, w.at);
        if act & (UP | DOWN) != 0 && !items.is_empty() {
            w.at = next_mod(&items, at, act & DOWN != 0);
        } else if let Some(&Item::Mod(i)) = items.get(at) {
            w.at = at;
            if MODS[i].kind == Kind::Pick {
                mods::step(i, act & RIGHT != 0);
            } else {
                press(w);
            }
        }
    }
    if changed {
        draw(w);
    }
    true
}

/// The line the window shows as chosen and its mod (what A and Enter press):
/// the same list and the same row [`compact`] draws.
fn chosen(w: &Window) -> Option<(usize, usize)> {
    let favorites = w.favorites.clone().unwrap_or_else(mods::default_favorites);
    let (items, _, _) = list(&favorites, &w.search, &label_of);
    let at = on_mod(&items, w.at);
    match items.get(at) {
        Some(&Item::Mod(i)) => Some((at, i)),
        _ => None,
    }
}

/// The chosen mod pressed, as the menu's A presses it.
fn press(w: &mut Window) {
    let Some((at, i)) = chosen(w) else { return };
    w.at = at;
    let number = mods::last_told().map_or(0, |t| t.number);
    if mods::not_yet(i) {
        w.refused = Some((format!("✗ {}: {}", label_of(i), larp_core::i18n::text("mods.status.not_yet")), number));
        return;
    }
    match mods::press(i) {
        Err(state) => w.refused = Some((format!("✗ {}: {}", label_of(i), larp_core::i18n::text(state_text(state))), number)),
        Ok(_) => w.refused = None,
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
    let (items, found, total) = list(&favorites, &w.search, &label_of);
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
        _ => None,
    };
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
        status: risk_status(w, &items).or_else(|| status(w)),
        scale: 1.0,
        opacity: 1.0,
        place: larp_gpu::menu::Place::Side,
        hover: w.pointer.hover,
        pressed: w.pointer.shown_pressed(),
        footer_parts: footer_parts(key, pad, w.focused),
        calm: crate::settings::reduce_motion(),
        ..Default::default()
    }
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
}
