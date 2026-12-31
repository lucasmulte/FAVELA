//! The FAVELA's small window of mods: a narrow panel at a side of the screen with every mod in one list, the last ones and the favourites on top, a
//! field that filters the list as it is typed in, and a line that says what the last mod did.
//!
//! It stays over the game while that is played. The game keeps its input but while the window takes it: opened, or taken again, until Esc (or B, or a
//! click outside) gives it back. Its key: closed, it opens the window; open without the input, it takes the input again; with the input, it closes it.
//!
//! What it does is as in the FAVELA engine's `larp-hle` `mods_janela.rs` (GPL-3.0-or-later). The mods are the trainer's (`crate::trainer`), as in the
//! menu of F10, and so are the favourites. Never over that menu. All of it is on the panels' thread ([`super::Panels`]).
//!
//! It looks as there too (`larp-gpu` `menu/look.rs`, `paint_compact`): the same lengths in points, 1080 of them on a picture 1080 lines high.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_core::i18n;
use tequila_input::pad;

use super::f1::look::favela::acoes::{self as menu, UmMod};
use super::f1::look::favela::fora;
use super::page::{self, Frame, How, Mark, Page, Side};
use super::teclas::{self, Peca, rodape};
use super::{Event, arte, cartao, f1, paint, tell};
use crate::trainer::{self, rows};

/// The keys it can open with, by Windows' numbers.
static TECLA: AtomicU8 = AtomicU8::new(0);
static ESQUERDA: AtomicBool = AtomicBool::new(false);
/// Its size and how much of the game it covers, in percent.
static TAMANHO: AtomicU8 = AtomicU8::new(100);
static COBRE: AtomicU8 = AtomicU8::new(100);
/// 0 at the chosen side, 1 near the top, 2 in the middle.
static POSICAO: AtomicU8 = AtomicU8::new(0);
/// The last mods pressed in it, as the player's file has them.
static RECENTES: Mutex<String> = Mutex::new(String::new());

/// The window is open and has the input.
static TOMA: AtomicBool = AtomicBool::new(false);
/// It is to open as soon as the menu of F10 is closed.
static ABRE: AtomicBool = AtomicBool::new(false);
/// That menu is still to be told to close, once.
static FECHA: AtomicBool = AtomicBool::new(false);
/// The key that went down last was its key: what that key writes is not typed in the field.
static DA_TECLA: AtomicBool = AtomicBool::new(false);

const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(70);
/// How often it is looked at again what the mods did.
const REFRESH: Duration = Duration::from_millis(250);
const MOST_TYPED: usize = 32;
/// "All off" is asked again within this; X is held this long for it. A note stays as long.
const ASK_AGAIN: Duration = Duration::from_secs(3);
const X_HELD: Duration = Duration::from_secs(1);
const MOST_RECENT: usize = 4;
const RECENTES_NO_ARQUIVO: &str = "mods_recent";

pub(in crate::panels) const GRUPO_RECENTES: &str = "mods.group.recent";
const GRUPO_FAVORITOS: &str = "mods.group.favorites";

/// What the player set of it, from the menu's rows.
#[derive(Clone, Copy, Debug)]
pub(in crate::panels) enum Ajuste {
    Tecla(u8),
    Esquerda(bool),
    Tamanho(u8),
    Cobre(u8),
    Posicao(u8),
}

pub(in crate::panels) fn configura(ajuste: Ajuste) {
    match ajuste {
        Ajuste::Tecla(vk) => TECLA.store(vk, Relaxed),
        Ajuste::Esquerda(is) => ESQUERDA.store(is, Relaxed),
        Ajuste::Tamanho(n) => TAMANHO.store(n, Relaxed),
        Ajuste::Cobre(n) => COBRE.store(n, Relaxed),
        Ajuste::Posicao(n) => POSICAO.store(n, Relaxed),
    }
    super::changed();
}

/// The last mods pressed, from the player's file.
pub(in crate::panels) fn recentes_do_arquivo(text: &str) {
    *super::lock(&RECENTES) = text.to_owned();
}

/// Opens it once the menu it is asked from is closed.
pub(in crate::panels) fn abre_depois_do_menu() {
    ABRE.store(true, Relaxed);
    FECHA.store(true, Relaxed);
}

/// (For a test that asked for it with no panels to open it: the next one's would.)
#[cfg(test)]
pub(in crate::panels) fn foi_pedida() -> bool {
    ABRE.swap(false, Relaxed)
}

/// Whether the menu of F10 is to close for it: said once.
pub(in crate::panels) fn fecha_o_menu() -> bool {
    FECHA.swap(false, Relaxed)
}

/// Whether it has the keys, the mouse and the pads now.
pub(super) fn toma() -> bool {
    TOMA.load(Relaxed)
}

/// Whether `vk` is the key that opens and closes it.
pub(super) fn e_a_tecla(vk: usize) -> bool {
    vk != 0 && vk == usize::from(TECLA.load(Relaxed))
}

/// A key went down or up while no other panel has the input. True: it was the window's own.
pub(super) fn tecla(vk: usize, down: bool, again: bool) -> bool {
    let ours = e_a_tecla(vk);
    if down {
        DA_TECLA.store(ours, Relaxed);
    }
    if ours && down && !again {
        tell(Event::Mods);
    }
    ours
}

/// What a key wrote.
pub(super) fn letra(code: usize) {
    if toma()
        && !DA_TECLA.load(Relaxed)
        && let Some(c) = u32::try_from(code).ok().and_then(char::from_u32).filter(|c| !c.is_control())
    {
        tell(Event::Letter(c));
    }
}

/// What the mouse did over the game's window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Rato {
    Aperta([f32; 2]),
    Direito([f32; 2]),
    /// Up is more than nought.
    Roda(i32),
}

// ---------------------------------------------------------------- the list

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Linha {
    Titulo(&'static str),
    Mod(usize),
    /// A class of vehicles or weapons: the one picked is made or given.
    Classe(usize),
    /// A mod of people or cars ([`crate::funcoes::mods_gente`]), by its number in [`fora`].
    Fora(usize),
}

impl Linha {
    fn is_mod(self) -> bool {
        !matches!(self, Linha::Titulo(_))
    }

    fn nome(self) -> String {
        match self {
            Linha::Titulo(key) => i18n::text(key).to_owned(),
            Linha::Mod(i) => rows::label(i),
            Linha::Classe(c) => rows::class_label(c),
            Linha::Fora(n) => fora::com(n, |l| l.rotulo.clone()).unwrap_or_default(),
        }
    }

    fn chave(self) -> String {
        match self {
            Linha::Mod(i) => trainer::ACTIONS[i].key.to_owned(),
            Linha::Fora(n) => fora::com(n, |l| l.chave.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// It has values that left and right go through.
    fn escolhe(self) -> bool {
        match self {
            Linha::Titulo(_) => false,
            Linha::Mod(i) => trainer::is_list(i),
            Linha::Classe(_) => true,
            Linha::Fora(n) => fora::com(n, |l| l.valores.len() > 1).unwrap_or(false),
        }
    }

    /// What it says at the right, and whether it is on.
    fn valor(self) -> (String, bool) {
        let of = |(names, at): (Vec<String>, usize)| names.get(at).cloned().unwrap_or_default();
        match self {
            Linha::Titulo(_) => (String::new(), false),
            Linha::Mod(i) if self.escolhe() => (of(rows::values(i)), trainer::group_is_on(i)),
            Linha::Mod(i) if rows::is_toggle(i) => (of(rows::values(i)), trainer::is_on(i)),
            Linha::Mod(_) => (String::new(), false),
            Linha::Classe(c) => (of(rows::class_values(c)), false),
            Linha::Fora(n) => fora::com(n, |l| {
                let value = l.valores.get(l.agora).filter(|_| l.valores.len() > 1).cloned().unwrap_or_default();
                (value, !l.faz && l.agora != 0 && !l.chave.ends_with("_class"))
            })
            .unwrap_or_default(),
        }
    }
}

/// `text` without case and accents, to look in.
fn fold(text: &str) -> String {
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

/// Whether what has this name and key is asked for: each word is in the one or the other.
fn matches(name: &str, key: &str, search: &str) -> bool {
    let (name, key) = (fold(name), fold(key));
    fold(search).split_whitespace().all(|word| name.contains(word) || key.contains(word))
}

/// Every mod there is, by the heading it is under.
fn todos() -> Vec<(&'static str, Vec<Linha>)> {
    let mut groups: Vec<(&'static str, Vec<Linha>)> = (0..rows::BOUND)
        .map(|k| {
            let mut lines: Vec<Linha> = Vec::new();
            if rows::is_spawn(k) {
                lines.extend((0..rows::vehicle_classes()).map(Linha::Classe));
            }
            if rows::is_weapons(k) {
                lines.extend(rows::weapon_classes().map(Linha::Classe));
                lines.push(Linha::Classe(rows::loadout_row()));
            }
            lines.extend(rows::fold_items(k).into_iter().map(Linha::Mod));
            (rows::section_key(k), lines)
        })
        .collect();
    for (n, key) in fora::mods() {
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, lines)) => lines.push(Linha::Fora(n)),
            None => groups.push((key, vec![Linha::Fora(n)])),
        }
    }
    groups
}

/// The list for what is typed: the last ones pressed (that are no favourites), the favourites, then every other one under its heading. And how many
/// are found, of how many.
fn lista(groups: &[(&'static str, Vec<Linha>)], pinned: &[Linha], recent: &[Linha], search: &str) -> (Vec<Linha>, usize, usize) {
    let wanted = |line: &Linha| matches(&line.nome(), &line.chave(), search);
    let mut lines = Vec::new();
    let mut add = |key: &'static str, of: Vec<Linha>| {
        if !of.is_empty() {
            lines.push(Linha::Titulo(key));
            lines.extend(of);
        }
    };
    add(GRUPO_RECENTES, recent.iter().copied().filter(|l| !pinned.contains(l) && wanted(l)).collect());
    add(GRUPO_FAVORITOS, pinned.iter().copied().filter(wanted).collect());
    let mut found = pinned.iter().filter(|l| wanted(l)).count();
    let mut all = pinned.len();
    for (key, of) in groups {
        let here: Vec<Linha> = of.iter().copied().filter(|l| !pinned.contains(l)).collect();
        all += here.len();
        let here: Vec<Linha> = here.into_iter().filter(wanted).collect();
        found += here.len();
        add(key, here);
    }
    (lines, found, all)
}

/// The mod's line after (or before) `at`, round; `at` where there is none.
fn next_mod(lines: &[Linha], at: usize, down: bool) -> usize {
    let n = lines.len();
    (1..=n).map(|k| if down { (at + k) % n } else { (at % n + 2 * n - k) % n }).find(|&r| lines[r].is_mod()).unwrap_or(at)
}

/// The first mod's line at or after `at`.
fn on_mod(lines: &[Linha], at: usize) -> usize {
    match lines.get(at) {
        Some(l) if l.is_mod() => at,
        _ if lines.is_empty() => 0,
        _ => next_mod(lines, at.min(lines.len() - 1), true),
    }
}

/// The first mod of the group after (or before) the one `at` is in, round.
fn next_group(lines: &[Linha], at: usize, down: bool) -> usize {
    let heads: Vec<usize> = (0..lines.len()).filter(|&n| !lines[n].is_mod()).collect();
    if heads.is_empty() {
        return on_mod(lines, at);
    }
    let here = heads.iter().rposition(|&h| h <= at).unwrap_or(0);
    let n = heads.len();
    on_mod(lines, heads[if down { (here + 1) % n } else { (here + n - 1) % n }])
}

/// The favourites of the menu of F10.
fn favoritos() -> Vec<Linha> {
    let line = |of| match of {
        UmMod::Lista(i) => Linha::Mod(i),
        UmMod::Fora(n) => Linha::Fora(n),
    };
    menu::mods_favoritos().into_iter().map(line).collect()
}

/// The mods a text names, each once, the first few.
fn recentes_de(text: &str) -> Vec<Linha> {
    let mut recent = Vec::new();
    let of = |key: &str| match trainer::action_index(key) {
        Some(i) => Some(Linha::Mod(i)).filter(|_| !trainer::in_group(i)),
        None => fora::o_mod(key).map(Linha::Fora),
    };
    for line in text.split(',').filter_map(|key| of(key.trim())) {
        if !recent.contains(&line) && recent.len() < MOST_RECENT {
            recent.push(line);
        }
    }
    recent
}

// ---------------------------------------------------------------- the window

/// What is held on the keyboard and the pad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Preso {
    keys: u32,
    pad: u32,
}

impl Preso {
    fn all(self) -> u32 {
        self.keys | self.pad
    }
}

const SIDES: u32 = f1::LEFT | f1::RIGHT;
const AROUND: u32 = f1::UP | f1::DOWN | SIDES;

#[derive(Default)]
pub(super) struct Janela {
    open: bool,
    /// It has the input.
    focus: bool,
    search: String,
    at: usize,
    favourites: Vec<Linha>,
    recent: Vec<Linha>,
    lines: Vec<Linha>,
    found: usize,
    all: usize,
    held: Preso,
    repeat: Option<(u32, Instant)>,
    /// Said for a while.
    note: Option<(String, Instant)>,
    /// What the last press here said, until the mod itself says something.
    asked: Option<(String, u64)>,
    /// When a mod of people or cars was asked for, while nothing else was since.
    asked_fora: Option<Instant>,
    all_off: Option<Instant>,
    x_since: Option<Instant>,
    x_asked: bool,
    /// The shoulder that opens it went down, and down not yet after it.
    shoulder_alone: bool,
    mouse: Option<[f32; 2]>,
    by_pad: bool,
    /// The first line that is seen.
    top: usize,
    looked: Option<Instant>,
    /// What was painted, and where: its place and size in the picture, and each line's upper and lower edge, as parts of the picture.
    painted: String,
    place: Option<[f32; 4]>,
    edges: Vec<(usize, [f32; 2])>,
    /// The two arrows of the chosen line: that line, and the left and right edge of each. And the bar beside a list that is longer than the window:
    /// its left, upper and lower edge.
    arrows: Option<(usize, [[f32; 2]; 2])>,
    bar: Option<[f32; 3]>,
    /// The size of the picture it was painted for.
    picture: [u32; 2],
}

/// What the thread heard, for [`Janela::turn`].
pub(super) struct Ouviu<'a> {
    /// The keys that are held, and the one that went down (not one that repeats).
    pub(super) keys: &'a [u8],
    pub(super) key: Option<u8>,
    pub(super) letter: Option<char>,
    pub(super) mouse: Option<Rato>,
    /// Its key or its buttons on the pad.
    pub(super) asked: bool,
    /// The menu of F10, or another panel, has the input.
    pub(super) under: bool,
}

impl Janela {
    fn renew(&mut self) {
        let groups = todos();
        (self.lines, self.found, self.all) = lista(&groups, &self.favourites, &self.recent, &self.search);
        self.at = on_mod(&self.lines, self.at);
    }

    fn chosen(&self) -> Option<Linha> {
        self.lines.get(self.at).copied().filter(|l| l.is_mod())
    }

    fn take(&mut self) {
        if !self.open {
            self.favourites = favoritos();
            self.recent = recentes_de(&super::lock(&RECENTES));
            self.mouse = super::tequila::mouse();
        }
        (self.open, self.focus) = (true, true);
        (self.repeat, self.x_since, self.x_asked, self.all_off) = (None, None, true, None);
        self.shoulder_alone = false;
        TOMA.store(true, Relaxed);
        tequila_input::favela_janela::toma(true);
        self.renew();
    }

    /// The game has its input again; `close`: and the window goes.
    pub(super) fn release(&mut self, close: bool) {
        self.focus = false;
        self.open &= !close;
        self.all_off = None;
        TOMA.store(false, Relaxed);
        tequila_input::favela_janela::toma(false);
    }

    /// Whether there is something to see of it.
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// One turn of the thread. True: something else is to be painted.
    pub(super) fn turn(&mut self, heard: &Ouviu<'_>, now: Instant) -> bool {
        if heard.under {
            // (The menu comes first; what it holds now is not the window's afterwards.)
            if self.focus {
                self.release(false);
            }
            return self.open;
        }
        let abre = ABRE.swap(false, Relaxed);
        if !self.open && !heard.asked && !abre {
            return false;
        }
        let pads = tequila_input::pads_now();
        let held = Preso { keys: super::wanted(heard.keys) & AROUND, pad: super::wanted_of_pad(&pads) };
        let before = std::mem::replace(&mut self.held, held);
        if heard.asked || abre {
            if self.focus && !abre {
                self.release(true);
            } else {
                self.take();
            }
            return true;
        }
        if !self.focus {
            return self.due(now);
        }
        let mut changed = false;
        if heard.key.is_some() || held.keys & !before.keys != 0 {
            changed |= std::mem::replace(&mut self.by_pad, false);
        } else if held.pad & !before.pad != 0 {
            changed |= !std::mem::replace(&mut self.by_pad, true);
        }
        changed |= self.point(heard.mouse);
        if let Some(c) = heard.letter
            && self.search.chars().count() < MOST_TYPED
        {
            self.search.push(c);
            self.at = 0;
            self.renew();
            changed = true;
        }
        if let Some(vk) = heard.key.filter(|_| self.focus) {
            changed |= self.key(vk, heard.keys, now);
        }
        if self.focus {
            changed |= self.pad(held.pad, before.pad, now);
        }
        if self.focus {
            changed |= self.around(held.all(), before.all(), now);
        }
        changed | self.due(now)
    }

    /// Whether it is time to look at what the mods say.
    fn due(&mut self, now: Instant) -> bool {
        if self.note.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.note = None;
        }
        self.looked.is_none_or(|at| now.duration_since(at) >= REFRESH)
    }

    /// The directions, which go on while they are held.
    fn around(&mut self, held: u32, before: u32, now: Instant) -> bool {
        // (Left and right are for a line that has values: a switch or a deed takes Enter or A.)
        let mine = f1::UP | f1::DOWN | if self.chosen().is_some_and(Linha::escolhe) { SIDES } else { 0 };
        let mut act = held & !before & mine;
        match self.repeat {
            _ if act != 0 => self.repeat = Some((act & act.wrapping_neg(), now + REPEAT_AFTER)),
            Some((d, _)) if held & mine & d == 0 => self.repeat = None,
            Some((d, at)) if now >= at => {
                act = d;
                self.repeat = Some((d, now + REPEAT_EVERY));
            }
            _ => {}
        }
        if act & (f1::UP | f1::DOWN) != 0 && !self.lines.is_empty() {
            self.at = next_mod(&self.lines, self.at, act & f1::DOWN != 0);
        } else if act & SIDES != 0 {
            self.step(act & f1::RIGHT != 0);
        }
        act != 0
    }

    fn key(&mut self, vk: u8, keys: &[u8], now: Instant) -> bool {
        const BACKSPACE: u8 = 0x08;
        const ENTER: u8 = 0x0d;
        const ESCAPE: u8 = 0x1b;
        const PAGE_UP: u8 = 0x21;
        const PAGE_DOWN: u8 = 0x22;
        const END: u8 = 0x23;
        const HOME: u8 = 0x24;
        const INSERT: u8 = 0x2d;
        const DELETE: u8 = 0x2e;
        match vk {
            ESCAPE => self.release(false),
            BACKSPACE => {
                self.search.pop();
                self.renew();
            }
            DELETE if keys.iter().any(|k| matches!(k, 0x10 | 0xa0 | 0xa1)) => self.ask_all_off(now),
            DELETE => self.clear(),
            ENTER => self.press(now),
            PAGE_UP | PAGE_DOWN => self.at = next_group(&self.lines, self.at, vk == PAGE_DOWN),
            HOME => self.at = on_mod(&self.lines, 0),
            END => self.at = next_mod(&self.lines, 0, false),
            INSERT => self.pin(now),
            _ => return false,
        }
        true
    }

    fn pad(&mut self, held: u32, before: u32, now: Instant) -> bool {
        use tequila_input::favela_janela::{Como, como};
        let new = held & !before;
        let mut changed = new & !AROUND != 0;
        if new & f1::BACK != 0 {
            self.release(false);
            return true;
        }
        // X clears the field; held a second it asks for "all off".
        if new & f1::RESET != 0 {
            (self.x_since, self.x_asked) = (Some(now), false);
            self.clear();
        }
        if held & f1::RESET == 0 {
            self.x_since = None;
        } else if !self.x_asked && self.x_since.is_some_and(|since| now.duration_since(since) >= X_HELD) {
            self.x_asked = true;
            self.ask_all_off(now);
            changed = true;
        }
        if new & f1::CONFIRM != 0 {
            self.press(now);
        }
        if new & f1::RESET_ALL != 0 {
            self.pin(now);
        }
        // The shoulder that opens the window with down goes to the next group when it is let go without that.
        for (shoulder, down, opens) in [(f1::PREV_PAGE, false, Como::Lb), (f1::NEXT_PAGE, true, Como::Rb)] {
            let goes = if como() == opens {
                if new & shoulder != 0 {
                    self.shoulder_alone = true;
                } else if held & f1::DOWN != 0 {
                    self.shoulder_alone = false;
                }
                before & !held & shoulder != 0 && std::mem::take(&mut self.shoulder_alone)
            } else {
                new & shoulder != 0
            };
            if goes {
                self.at = next_group(&self.lines, self.at, down);
                changed = true;
            }
        }
        changed
    }

    fn clear(&mut self) {
        self.search.clear();
        self.renew();
    }

    /// The mouse: to pass over a line chooses it, a click presses it, one outside gives the game back; the right button and the wheel go through the
    /// values of the chosen line, the wheel elsewhere through the lines.
    fn point(&mut self, did: Option<Rato>) -> bool {
        let line_at = |s: &Self, [x, y]: [f32; 2]| {
            let [left, top, right, bottom] = s.place?;
            let inside = (left..right).contains(&x) && (top..bottom).contains(&y);
            let on_line = inside && s.bar.is_none_or(|bar| x < bar[0]);
            Some(if on_line { s.edges.iter().find(|(_, e)| (e[0]..e[1]).contains(&y)).map(|e| e.0) } else { None }).map(|line| (inside, line))
        };
        let mut changed = false;
        let now_at = super::tequila::mouse();
        if now_at != self.mouse
            && let Some(at) = now_at
        {
            self.mouse = now_at;
            if let Some((true, Some(line))) = line_at(self, at) {
                changed = std::mem::replace(&mut self.at, line) != line;
            }
        }
        // (A click beside the list goes to that part of it.)
        if let (Some(Rato::Aperta([x, y])), Some([left, top, bottom]), Some(place)) = (did, self.bar, self.place)
            && (left..place[2]).contains(&x)
            && (top..bottom).contains(&y)
            && !self.lines.is_empty()
        {
            let there = (y - top) / (bottom - top) * self.lines.len() as f32;
            self.at = on_mod(&self.lines, (there as usize).min(self.lines.len() - 1));
            return true;
        }
        match did {
            Some(Rato::Aperta(at) | Rato::Direito(at)) => match line_at(self, at) {
                Some((true, Some(line))) => {
                    self.at = line;
                    let arrows = self.arrows.filter(|arrows| arrows.0 == line).map(|arrows| arrows.1);
                    let arrow = arrows.and_then(|both| both.iter().position(|edge| (edge[0]..edge[1]).contains(&at[0])));
                    match (did, arrow) {
                        (Some(Rato::Aperta(_)), Some(arrow)) => self.step(arrow == 1),
                        (Some(Rato::Aperta(_)), None) => self.press(Instant::now()),
                        _ => self.step(true),
                    }
                }
                Some((true, None)) | None => return changed,
                Some((false, _)) => self.release(false),
            },
            Some(Rato::Roda(by)) if by != 0 => {
                let over = now_at.and_then(|at| line_at(self, at)).and_then(|(_, line)| line);
                if over == Some(self.at) && self.chosen().is_some_and(Linha::escolhe) {
                    self.step(by > 0);
                } else if !self.lines.is_empty() {
                    self.at = next_mod(&self.lines, self.at, by < 0);
                }
            }
            _ => return changed,
        }
        true
    }

    /// The chosen line's next value, or the one before.
    fn step(&mut self, on: bool) {
        match self.chosen() {
            Some(line @ Linha::Mod(i)) if line.escolhe() => match menu::caminho() {
                Some(path) => _ = rows::step(&path, i, !on),
                None => trainer::step_list(i, !on),
            },
            Some(Linha::Classe(c)) => {
                let (names, at) = rows::class_values(c);
                let n = names.len().max(1);
                rows::pick_vehicle(c, if on { (at + 1) % n } else { (at + n - 1) % n });
            }
            Some(Linha::Fora(n)) => self.step_fora(n, on),
            _ => {}
        }
    }

    /// The next value of row `n` of [`fora`], or the one before.
    fn step_fora(&mut self, n: usize, on: bool) {
        let Some((many, at)) = fora::com(n, |l| (l.valores.len(), l.agora)).filter(|l| l.0 > 1) else { return };
        // (One that is done with Enter only gets its choice here: nothing is asked of the game.)
        if !fora::com(n, |l| l.faz).unwrap_or(true) {
            self.asked_fora = Some(Instant::now());
        }
        _ = fora::escolhe(n, Some(if on { (at + 1) % many } else { (at + many - 1) % many }));
    }

    fn press(&mut self, now: Instant) {
        let Some(line) = self.chosen() else { return };
        if let Linha::Fora(n) = line {
            if !fora::com(n, |l| l.faz).unwrap_or(false) {
                return self.step_fora(n, true);
            }
            self.asked_fora = Some(now);
            self.asked = fora::escolhe(n, None).map(|said| (said, trainer::notes()));
            self.note_recent(line);
            return;
        }
        self.asked_fora = None;
        // (Counted before: the title may be done with it by the time it is said to be asked for.)
        let before = trainer::notes();
        let said = match line {
            Linha::Titulo(_) | Linha::Fora(_) => return,
            Linha::Classe(c) => Some(rows::spawn_picked(c)),
            Linha::Mod(i) if rows::is_all_off(i) => return self.all_off_now(now),
            Linha::Mod(i) if rows::is_toggle(i) && !trainer::is_list(i) => match menu::caminho() {
                Some(path) => rows::set(&path, i, !trainer::is_on(i)),
                None => Some(rows::run(i)),
            },
            Linha::Mod(i) => {
                let said = rows::run(i);
                self.note_recent(line);
                Some(said)
            }
        };
        self.asked = said.map(|said| (said, before));
    }

    /// Mod `line` is the first of the last ones; the choice stays on its line.
    fn note_recent(&mut self, line: Linha) {
        self.recent.retain(|&r| r != line);
        self.recent.insert(0, line);
        self.recent.truncate(MOST_RECENT);
        let text = self.recent.iter().map(|l| l.chave()).collect::<Vec<_>>().join(",");
        if *super::lock(&RECENTES) != text {
            *super::lock(&RECENTES) = text.clone();
            menu::guarda_da_janela(RECENTES_NO_ARQUIVO, &text);
        }
        let was = self.at;
        self.renew();
        let there = (0..self.lines.len()).filter(|&n| self.lines[n] == line);
        self.at = there.min_by_key(|n| n.abs_diff(was)).unwrap_or(self.at);
    }

    fn say(&mut self, what: String, now: Instant) {
        self.note = Some((what, now + ASK_AGAIN));
    }

    fn pin(&mut self, now: Instant) {
        let Some(line) = self.chosen() else { return };
        let of = match line {
            Linha::Mod(i) => UmMod::Lista(i),
            Linha::Fora(n) => UmMod::Fora(n),
            _ => return,
        };
        let Some(pinned) = menu::fixa_mod(of) else { return };
        self.favourites = favoritos();
        self.say(i18n::format(if pinned { "favela.pinned" } else { "favela.unpinned" }, &[&line.nome()]), now);
        self.renew();
        self.at = self.lines.iter().position(|l| *l == line).unwrap_or(0);
    }

    /// "All off": the first time it says what a second time does.
    fn ask_all_off(&mut self, now: Instant) {
        if self.all_off.take().is_some_and(|at| now.duration_since(at) < ASK_AGAIN) {
            return self.all_off_now(now);
        }
        self.all_off = Some(now);
        self.say(i18n::text("mods.window.all_off_again").to_owned(), now);
    }

    fn all_off_now(&mut self, now: Instant) {
        let said = match menu::caminho() {
            Some(path) => rows::all_off(&path),
            None => {
                trainer::set_switches(0);
                trainer::picks_back();
                crate::funcoes::mods_gente::desliga_tudo();
                i18n::text("trainer.done.all_off").to_owned()
            }
        };
        self.say(said, now);
    }

    /// The line at the foot: a note, what was asked last, or what the last mod did.
    fn says(&self) -> (String, page::Colour) {
        if let Some((note, _)) = &self.note {
            return (note.clone(), page::WARN);
        }
        if let Some(did) = self.asked_fora.and_then(crate::funcoes::mods_gente::dito) {
            return (did, page::GOOD);
        }
        let last = trainer::last();
        match &self.asked {
            Some((asked, before)) if *before == trainer::notes() => (asked.clone(), page::QUIET),
            _ if last.starts_with("trainer.") => (trainer::last_text(&last, trainer::weather()), page::GOOD),
            _ => (String::new(), page::QUIET),
        }
    }

    /// What each key or button does.
    fn hints(&self) -> Vec<Vec<Peca>> {
        let t = |key: &str| Peca::Texto(i18n::text(key).to_owned());
        let key = |name: &str| Peca::Tecla(name.to_owned());
        let own = nome_do_que_abre(self.by_pad);
        let own = |says: &str| (!own.is_empty()).then(|| vec![key(&own), t(says)]);
        if !self.focus {
            return vec![own("mods.window.hint.use").unwrap_or_else(|| vec![t("mods.window.hint.use")])];
        }
        let playstation = self.by_pad && f1::base::modules::gameinput::playstation_pad_present();
        // (A button without its picture is its name in a box, as a key is.)
        let button = |xbox: (&'static str, &str), ps: (&'static str, &str)| {
            let (picture, name) = if playstation { ps } else { xbox };
            if arte::ha(picture) { Peca::Figura(picture) } else { key(name) }
        };
        let [back, go, mut groups, pin, clear] = if self.by_pad {
            [
                vec![button(("pad-b", "B"), ("ps-circulo", "O"))],
                vec![button(("pad-dpad", "↑↓ ←→"), ("pad-dpad", "↑↓ ←→")), button(("pad-a", "A"), ("ps-cruz", "X"))],
                vec![button(("pad-lb", "LB"), ("ps-l1", "L1")), button(("pad-rb", "RB"), ("ps-r1", "R1"))],
                vec![button(("pad-y", "Y"), ("ps-triangulo", "△"))],
                vec![button(("pad-x", "X"), ("ps-quadrado", "□"))],
            ]
        } else {
            [vec![key("Esc")], vec![key("↑↓"), key("←→"), key("Enter")], vec![key("PgUp"), key("PgDn")], vec![key("Ins")], vec![key("Del")]]
        };
        groups.push(t("mods.window.hint.groups"));
        let with = |mut keys: Vec<Peca>, says: &str| {
            keys.push(t(says));
            keys
        };
        let mut all: Vec<Vec<Peca>> = own("mods.window.hint.closes").into_iter().collect();
        all.extend([with(back, "mods.window.hint.back"), go, groups, with(pin, "mods.window.hint.pin"), with(clear, "mods.window.hint.clear")]);
        all
    }

    /// The window for a picture of this size, and how many texels a point of it has; none: there is nothing else to see than what was painted last.
    pub(super) fn page(&mut self, picture: [u32; 2], now: Instant) -> Option<(Page, f32)> {
        const INSET: f32 = 16.0;
        const HEAD: f32 = 24.0;
        const FIELD: f32 = 26.0;
        const LINE: f32 = 25.0;
        /// From the upper edge to the first line of the list.
        const LIST: f32 = INSET + HEAD + FIELD + 8.0;
        const ICON: f32 = 16.0;
        /// An arrow's side, and the room of the bar beside the list.
        const ARROW: f32 = 24.0;
        const BAR: f32 = 28.0;
        /// How much of the game the glass covers.
        const GLASS: f32 = 0.76;
        self.looked = Some(now);
        self.renew();
        let em = cartao::point(picture) * f32::from(TAMANHO.load(Relaxed)) / 100.0;
        let [width, height] = picture.map(|n| n as f32);
        let wide = (0.3 * width / em).clamp(1.0, 360.0);
        let inner = (wide - 2.0 * INSET).max(1.0);
        let long = |text: &str, size: f32| paint::width(text, size * em, false) / em;
        let (foot, foot_high) = rodape(self.hints(), inner, &long);
        let (said, colour) = self.says();
        let said_high = if said.is_empty() { 0.0 } else { (paint::room(&said, 13.0 * em, false, inner * em)[1] / em).ceil() + 6.0 };
        let bottom = 10.0 + said_high + foot_high;
        // (It is as high as what is in it, up to so much of the picture.)
        let seen = (((0.62 * height / em - LIST - bottom - INSET) / LINE) as usize).max(3);
        // (The chosen line is always seen, and the heading over the first one.)
        let last = self.lines.len().saturating_sub(seen);
        if self.at < self.top + 1 {
            self.top = self.at.saturating_sub(1);
        } else if self.at >= self.top + seen {
            self.top = self.at + 1 - seen;
        }
        self.top = self.top.min(last);

        let lines = self.lines.len().clamp(1, seen) as f32 * LINE;
        let mut p = Page::wide(wide);
        p.more((LIST + lines + bottom + INSET).max(160.0));
        (p.ground, p.covers) = (page::GLASS, GLASS * f32::from(COBRE.load(Relaxed)) / 100.0 * if self.focus { 1.0 } else { 0.7 });
        p.frame = Frame { round: 16.0, wide: 1.5, colour: page::EDGE, hides: 1.0 };
        let far = wide - INSET;
        let count = format!("{} / {}", self.found, self.all);
        let room = long(&count, 12.0) + 2.0;
        p.words([INSET, INSET - 2.0], [inner - room - 8.0, 20.0], i18n::text("mods.window.title"), How::of(page::ACCENT).em(15.0));
        p.words([far - room, INSET - 1.0], [room, 20.0], count, How::of(page::QUIET).em(12.0).at(Side::Right));

        let y = INSET + HEAD;
        p.marks.push(Mark::Round { at: [INSET, y], size: [inner, FIELD], round: 6.0, colour: page::GROUND, hides: 0.45, line: None });
        if arte::ha("ic-busca") {
            p.icon([INSET + 8.0, y + (FIELD - ICON) / 2.0], ICON, "ic-busca");
        } else {
            p.ring([INSET + 9.0, y + 6.0], [10.0; 2], 5.0, 1.6, page::QUIET);
            p.stroke([INSET + 18.0, y + 15.0], [INSET + 22.0, y + 19.0], 1.8, page::QUIET);
        }
        let (x, room) = (INSET + 30.0, inner - 38.0);
        if self.search.is_empty() {
            p.words([x + 3.0, y], [room - 3.0, FIELD], i18n::text("mods.window.search"), How::of(page::QUIET).em(14.0));
        }
        // (Of more than there is room for its end is seen.)
        let ends = self.search.char_indices().map(|(at, _)| &self.search[at..]).find(|end| long(end, 14.0) <= room).unwrap_or_default().to_owned();
        if self.focus {
            p.fill_over([x + long(&ends, 14.0) + 0.5, y + 6.0], [1.5, FIELD - 12.0], page::ACCENT);
        }
        p.words([x, y], [room + 2.0, FIELD], ends, How::of(page::TEXT).em(14.0));

        self.edges.clear();
        (self.arrows, self.bar) = (None, None);
        let scrolls = self.lines.len() > seen;
        let row = if scrolls { inner - BAR } else { inner };
        let mut ring = None;
        for (n, line) in self.lines.iter().enumerate().skip(self.top).take(seen) {
            let y = LIST + (n - self.top) as f32 * LINE;
            let name = line.nome();
            if let Linha::Titulo(key) = *line {
                let picture = icone(key);
                let x = if arte::ha(picture) { INSET + ICON + 6.0 } else { INSET };
                p.icon([INSET, y + (LINE - ICON) / 2.0 + 2.0], ICON, picture);
                p.words([x, y + 2.0], [INSET + row - x, LINE], name, How::of(page::QUIET).em(12.0));
                continue;
            }
            // (In points for now.)
            self.edges.push((n, [y, y + LINE]));
            let (chosen, steps) = (n == self.at, line.escolhe());
            let (value, on) = line.valor();
            let value = if value.is_empty() { i18n::text("menu.hint.do").to_owned() } else { value };
            let room = (long(&value, 13.0) + 2.0).min(0.45 * row);
            // (The values stand one under the other. Where the window is narrow, one without arrows goes to the end of its line.)
            let after = if steps || wide >= 300.0 { ARROW + 2.0 } else { 6.0 };
            let at = INSET + row - after - room;
            let mut end = at - if steps { ARROW + 6.0 } else { 8.0 };
            if on && arte::ha("selo-ligado") {
                p.icon([end - ICON, y + (LINE - ICON) / 2.0], ICON, "selo-ligado");
                end -= ICON + 6.0;
            }
            if chosen {
                ring = Some(y);
            }
            if chosen && self.focus && steps {
                let both = [at - 2.0 - ARROW, INSET + row - ARROW];
                for (x, on) in both.into_iter().zip([-1.0, 1.0]) {
                    p.marks.push(Mark::Round { at: [x, y + 0.5], size: [ARROW; 2], round: 8.0, colour: page::TEXT, hides: 0.08, line: None });
                    let (x, y) = (x + ARROW / 2.0, y + LINE / 2.0);
                    p.stroke([x - 2.2 * on, y - 4.5], [x + 2.2 * on, y], 1.8, page::TEXT);
                    p.stroke([x + 2.2 * on, y], [x - 2.2 * on, y + 4.5], 1.8, page::TEXT);
                }
                self.arrows = Some((n, both.map(|x| [x, x + ARROW])));
            }
            p.words([INSET + 6.0, y], [end - INSET - 6.0, LINE], name, How::of(page::TEXT).em(14.0));
            p.words([at, y], [room, LINE], value, How::of(page::GOOD).em(13.0).at(Side::Right));
        }
        // (Around the line, over its neighbours; while the game has the input only a little light on it.)
        if let Some(y) = ring {
            let (at, size) = ([INSET - 4.0, y - 0.5], [row + 8.0, LINE + 1.0]);
            if self.focus {
                p.ring(at, size, 8.0, 2.0, page::FOCUS);
            } else {
                p.marks.push(Mark::Round { at, size, round: 8.0, colour: page::TEXT, hides: 0.06, line: None });
            }
        }
        if self.lines.is_empty() {
            p.words([INSET, LIST], [inner, LINE], i18n::text("mods.window.none"), How::of(page::QUIET).em(14.0));
        }
        if scrolls {
            let x = far - 10.0;
            let all = self.lines.len() as f32;
            let thumb = (lines * seen as f32 / all).max(32.0).min(lines);
            let down = (lines - thumb) * self.top as f32 / last.max(1) as f32;
            p.marks.push(Mark::Round { at: [x, LIST], size: [8.0, lines], round: 4.0, colour: page::TEXT, hides: 0.12, line: None });
            p.round([x, LIST + down], [8.0, thumb], 4.0, page::QUIET);
            self.bar = Some([far - BAR + 6.0, LIST, LIST + lines]);
        }

        let mut y = p.size[1] - INSET - bottom + 10.0;
        p.fill_over([INSET, y - 6.0], [inner, 1.0], page::EDGE);
        if !said.is_empty() {
            p.words([INSET, y], [inner + 1.0, said_high], said, How::of(colour).em(13.0).wrap());
            y += said_high;
        }
        teclas::poe(&mut p, foot, [INSET, y], 1.0);

        let em = em.min(0.94 * height / p.size[1]);
        let printed = format!("{em} {picture:?} {} {} {p:?}", ESQUERDA.load(Relaxed), POSICAO.load(Relaxed));
        if printed == self.painted && self.place.is_some() {
            // (The edges are where they were.)
            self.place_edges(em);
            return None;
        }
        (self.painted, self.picture) = (printed, picture);
        Some((p, em))
    }

    /// The lines' edges as parts of the picture, by where the window lies.
    fn place_edges(&mut self, em: f32) {
        let Some([left, top, ..]) = self.place else { return };
        let [width, height] = self.picture.map(|n| (n as f32).max(1.0));
        let (across, down) = (|x: f32| left + x * em / width, |y: f32| top + y * em / height);
        for (_, edge) in &mut self.edges {
            *edge = edge.map(down);
        }
        if let Some((_, both)) = &mut self.arrows {
            *both = both.map(|edge| edge.map(across));
        }
        self.bar = self.bar.map(|[x, above, below]| [across(x), down(above), down(below)]);
    }

    /// Where a window of this size lies in the picture; from now on the mouse finds it there.
    pub(super) fn lies(&mut self, size: [u32; 2], em: f32) -> [u32; 2] {
        let [width, height] = self.picture;
        let free = [width.saturating_sub(size[0]), height.saturating_sub(size[1])];
        let aside = ((24.0 * em) as u32).min(free[0]);
        let x = if ESQUERDA.load(Relaxed) { aside } else { free[0] - aside };
        let y = match POSICAO.load(Relaxed) {
            1 => ((24.0 * em) as u32).min(height * 3 / 100),
            2 => free[1] / 2,
            _ => ((120.0 * em) as u32).min(height * 12 / 100),
        };
        let at = [x, y.min(free[1])];
        let [w, h] = [width.max(1) as f32, height.max(1) as f32];
        self.place = Some([at[0] as f32 / w, at[1] as f32 / h, (at[0] + size[0]) as f32 / w, (at[1] + size[1]) as f32 / h]);
        self.place_edges(em);
        at
    }

    /// It is not painted any more: next time it is anew.
    pub(super) fn unpainted(&mut self) {
        self.painted.clear();
        (self.place, self.looked) = (None, None);
    }
}

/// The kit's picture of a heading.
fn icone(key: &str) -> &'static str {
    match key {
        GRUPO_RECENTES => "grupo-recentes",
        GRUPO_FAVORITOS => "grupo-favoritos",
        "trainer.section.player" => "grupo-jogador",
        "trainer.section.weapons" => "grupo-armas",
        "trainer.section.vehicle" => "grupo-veiculo",
        "trainer.section.spawn" => "grupo-gerar",
        "trainer.section.police" => "grupo-policia",
        "trainer.section.world" => "grupo-mundo",
        "trainer.section.teleport" => "grupo-lugares",
        "trainer.section.camera" => "grupo-camera",
        "trainer.section.character" | "favela.section.people" => "grupo-personagem",
        "favela.section.cars" => "grupo-carros",
        "trainer.section.money" | "trainer.section.story" => "ic-extremo",
        _ => "ic-mods",
    }
}

/// The key or the buttons that open it, in words; empty: none.
fn nome_do_que_abre(by_pad: bool) -> String {
    use tequila_input::favela_janela::{Como, como};
    let key = || match TECLA.load(Relaxed) {
        0 => String::new(),
        vk => rows::key_name(u16::from(vk)),
    };
    let buttons = || {
        let shoulders = |of| format!("{} + ↓", tequila_input::favela_chord::label(of, f1::base::modules::gameinput::playstation_pad_present()));
        match como() {
            Como::Nada => String::new(),
            Como::Rb => shoulders(pad::RIGHT_SHOULDER),
            Como::Lb => shoulders(pad::LEFT_SHOULDER),
            Como::View => "View".into(),
            Como::Menu => "Menu".into(),
            Como::Guia => "PS / Guide".into(),
        }
    };
    let (first, other) = if by_pad { (buttons(), key()) } else { (key(), buttons()) };
    if first.is_empty() { other } else { first }
}

/// (What the player set is one for the whole program: the tests that change it go one after the other.)
#[cfg(test)]
pub(in crate::panels) static UM_POR_VEZ: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn mod_of(key: &str) -> Linha {
        Linha::Mod(trainer::action_index(key).unwrap())
    }

    fn groups() -> Vec<(&'static str, Vec<Linha>)> {
        vec![("a", vec![mod_of("invincible"), mod_of("noclip")]), ("b", vec![mod_of("slow_motion"), mod_of("game_speed")])]
    }

    fn janela() -> Janela {
        let (lines, found, all) = lista(&groups(), &[], &[], "");
        Janela { open: true, focus: true, lines, found, all, at: 1, ..Janela::default() }
    }

    #[test]
    fn every_mod_is_in_the_list_once_and_the_favourites_only_on_top() {
        let all = todos();
        let there = |i: usize| all.iter().flat_map(|(_, of)| of).filter(|l| **l == Linha::Mod(i)).count();
        for i in 0..trainer::ACTIONS.len() {
            assert_eq!(there(i), usize::from(!trainer::in_group(i)), "{}", trainer::ACTIONS[i].key);
        }
        let (lines, found, count) = lista(&groups(), &[mod_of("noclip")], &[mod_of("game_speed"), mod_of("noclip")], "");
        let expected = [
            Linha::Titulo(GRUPO_RECENTES),
            mod_of("game_speed"),
            Linha::Titulo(GRUPO_FAVORITOS),
            mod_of("noclip"),
            Linha::Titulo("a"),
            mod_of("invincible"),
            Linha::Titulo("b"),
            mod_of("slow_motion"),
            mod_of("game_speed"),
        ];
        assert_eq!((lines.as_slice(), found, count), (&expected[..], 4, 4));
    }

    /// The mods of people and cars are in the list too, under their headings, and are stepped and done from it.
    #[test]
    fn the_mods_of_people_and_cars_are_there_too() {
        let _alone = crate::settings::alone();
        let folder = std::env::temp_dir().join(format!("favela-janelinha-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        fora::esvazia();
        fora::registra(crate::funcoes::mods_gente::para_o_menu(&folder));
        let all = todos();
        let keys: Vec<String> = all.iter().flat_map(|(_, of)| of).filter(|l| matches!(l, Linha::Fora(_))).map(|l| l.chave()).collect();
        assert_eq!(keys.len(), 17, "{keys:?}");
        assert!(all.iter().filter(|(key, _)| *key == "trainer.section.player").count() == 1 && all.iter().any(|(key, _)| *key == "favela.section.people"));
        let (lines, ..) = lista(&all, &[], &[], "fast_run");
        let mut w = Janela { open: true, focus: true, at: on_mod(&lines, 0), lines, ..Janela::default() };
        assert_eq!(w.chosen().map(|l| (l.escolhe(), l.valor().1)), Some((true, false)));
        w.press(Instant::now());
        assert!(w.chosen().unwrap().valor().1, "Enter turns it on");
        w.step(false);
        assert!(!w.chosen().unwrap().valor().1);
        (w.lines, ..) = lista(&all, &[], &[], "vehicle_jump");
        w.at = on_mod(&w.lines, 0);
        assert!(!w.chosen().unwrap().escolhe() && w.chosen().unwrap().valor().0.is_empty());
        w.press(Instant::now());
        assert!(w.asked.is_some());
        // It is one of the last ones too, by its own name in the file.
        assert_eq!(w.recent.iter().map(|l| l.chave()).collect::<Vec<_>>(), ["vehicle_jump"]);
        assert_eq!(recentes_de("vehicle_jump,nothing"), w.recent);
        fora::esvazia();
        crate::funcoes::mods_gente::desliga_tudo();
        let _ = crate::funcoes::mods_gente::pedidos_do_teste();
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn what_is_typed_is_looked_for_without_accents_and_in_the_key_too() {
        assert!(matches("Câmera lenta", "slow_motion", "camera LENTA") && matches("Câmera lenta", "slow_motion", "slow"));
        assert!(!matches("Câmera lenta", "slow_motion", "camera rapida"));
        let (lines, found, count) = lista(&groups(), &[], &[], "slow_motion");
        assert_eq!((lines.as_slice(), found, count), (&[Linha::Titulo("b"), mod_of("slow_motion")][..], 1, 4));
    }

    #[test]
    fn the_choice_goes_round_and_from_group_to_group() {
        let lines = janela().lines;
        assert_eq!([next_mod(&lines, 2, true), next_mod(&lines, 1, false), on_mod(&lines, 3)], [4, 5, 4]);
        assert_eq!([next_group(&lines, 1, true), next_group(&lines, 5, true), next_group(&lines, 1, false)], [4, 1, 4]);
        assert_eq!((next_mod(&[], 0, true), on_mod(&[], 7), next_group(&[], 0, true)), (0, 0, 0));
    }

    #[test]
    fn the_last_ones_are_mods_there_are_each_once() {
        assert_eq!(recentes_de("lightning_now, nothing,lightning_now,game_speed"), [mod_of("lightning_now"), mod_of("game_speed")]);
        assert_eq!(recentes_de("invincible,noclip,slow_motion,no_trains,freeze_time").len(), MOST_RECENT);
        assert!(recentes_de("").is_empty());
    }

    #[test]
    fn a_direction_repeats_and_left_and_right_are_for_values() {
        let (mut w, t) = (janela(), Instant::now());
        assert!(w.around(f1::DOWN, 0, t) && w.at == 2);
        assert!(!w.around(f1::DOWN, f1::DOWN, t + REPEAT_AFTER / 2));
        assert!(w.around(f1::DOWN, f1::DOWN, t + REPEAT_AFTER) && w.at == 4);
        assert!(w.around(f1::DOWN, f1::DOWN, t + REPEAT_AFTER + REPEAT_EVERY) && w.at == 5);
        assert!(!w.around(0, f1::DOWN, t + REPEAT_AFTER * 2));
        w.at = 1;
        assert!(!w.around(f1::RIGHT, 0, t), "a switch has nothing at its sides");
    }

    #[test]
    fn all_off_is_asked_twice_in_time() {
        let (mut w, t) = (janela(), Instant::now());
        w.ask_all_off(t);
        assert!(w.all_off.is_some() && w.note.is_some());
        w.all_off = Some(t);
        w.ask_all_off(t + ASK_AGAIN);
        assert_eq!(w.all_off, Some(t + ASK_AGAIN), "too late is a first time again");
    }

    #[test]
    fn the_keys_and_the_pad_do_what_the_foot_says() {
        let (mut w, t) = (janela(), Instant::now());
        w.search = "abc".into();
        assert!(w.key(0x08, &[], t) && w.search == "ab");
        assert!(w.key(0x2e, &[], t) && w.search.is_empty());
        assert!(!w.key(b'A', &[], t), "a letter comes as what it writes");
        assert!(w.key(0x23, &[], t) && w.at + 1 == w.lines.len());
        assert!(w.key(0x24, &[], t) && w.at == 1);
        assert!(w.key(0x2e, &[0x10, 0x2e], t) && w.all_off.take().is_some(), "with Shift it asks for all off");
        w.note = None;
        // X held asks once.
        assert!(w.pad(f1::RESET, 0, t) && w.note.is_none());
        assert!(w.pad(f1::RESET, f1::RESET, t + X_HELD) && w.all_off.is_some());
        assert!(!w.pad(f1::RESET, f1::RESET, t + X_HELD * 2));
        assert!(w.pad(f1::BACK, 0, t) && !w.focus && w.open);
    }

    #[test]
    fn every_heading_has_a_picture() {
        assert!(todos().iter().all(|(key, _)| icone(key).starts_with("grupo-") || icone(key).starts_with("ic-")));
    }

    #[test]
    fn it_is_painted_with_the_chosen_line_seen_and_the_mouse_finds_the_lines() {
        let _one = super::super::lock(&UM_POR_VEZ);
        // (Other tests put mods of theirs in the list, and take them out.)
        let _alone = crate::settings::alone();
        let pictures = [[1280, 720], [1280, 800], [1920, 1080], [2560, 1440], [3840, 2160], [3440, 1440], [2560, 1080]];
        for (scale, picture) in pictures.into_iter().flat_map(|picture| [85, 100, 125, 150].map(|scale| (scale, picture))) {
            TAMANHO.store(scale, Relaxed);
            let (mut w, t) = (Janela { open: true, focus: true, ..Janela::default() }, Instant::now());
            w.renew();
            w.at = w.lines.len() - 1;
            let (page, em) = w.page(picture, t).unwrap();
            assert!(page.text().contains(&w.lines[w.at].nome().as_str()));
            let (size, _) = super::super::paint::paint(&page, em).unwrap();
            assert!(size[1] as f32 <= 0.70 * picture[1] as f32, "{size:?} of {picture:?}");
            let at = w.lies(size, em);
            assert!(at[0] > picture[0] / 2 && at[0] + size[0] < picture[0]);
            // It is at most as wide as in the older engine, and what is at its foot is inside it.
            assert!(page.size[0] <= 360.0 && size[0] as f32 <= 0.31 * picture[0] as f32, "{size:?} of {picture:?}");
            let ends = |mark: &Mark| match mark {
                Mark::Words { at, size, .. } | Mark::Round { at, size, .. } => [at[0] + size[0], at[1] + size[1]],
                _ => [0.0; 2],
            };
            assert!(page.marks.iter().map(ends).all(|end| end[0] <= page.size[0] && end[1] <= page.size[1]), "{page:?}");
            let bar = w.bar.unwrap();
            assert!(bar[0] < w.place.unwrap()[2] && bar[1] < w.edges[0].1[1] && bar[2] <= w.place.unwrap()[3]);
            let (last, edge) = *w.edges.last().unwrap();
            assert!(last == w.at && edge[0] > w.place.unwrap()[1] && edge[1] < w.place.unwrap()[3]);
            // (A test of the mods beside this one may turn one on meanwhile.)
            assert!((0..50).any(|_| w.page(picture, t).is_none()), "nothing else to see");
            assert_eq!(w.edges.last(), Some(&(last, edge)));
        }
        TAMANHO.store(100, Relaxed);
    }

    #[test]
    fn retrato_da_janelinha() {
        use crate::panels::retratos::{TELAS, de_pagina, grava, nas_duas};
        let _um = super::super::lock(&UM_POR_VEZ);
        TAMANHO.store(100, Relaxed);
        let pasta = std::env::temp_dir().join(format!("favela-retrato-janelinha-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        nas_duas(|lingua| {
            let t = Instant::now();
            // (In here no other test has the menu's rows.)
            super::super::f1::linhas_de_fora::esvazia();
            super::super::f1::linhas_de_fora::registra(crate::funcoes::mods_gente::para_o_menu(&pasta));
            let base = || {
                let mut w = Janela { open: true, focus: true, ..Janela::default() };
                w.renew();
                w.at = on_mod(&w.lines, 6);
                w
            };
            type Muda = fn(&mut Janela, Instant);
            let casos: [(&str, Muda); 8] = [
                ("lista", |_, _| {}),
                ("valores", |w, _| w.at = w.lines.iter().position(|l| l.escolhe()).unwrap()),
                ("de-lado", |w, _| w.focus = false),
                ("procura", |w, _| {
                    w.search = "car".into();
                    w.renew();
                }),
                ("nada", |w, _| {
                    w.search = "xyzzy".into();
                    w.renew();
                }),
                ("controle", |w, _| w.by_pad = true),
                ("todos", |w, t| w.ask_all_off(t)),
                ("favoritos", |w, _| {
                    w.favourites = ["invincible", "infinite_ammo"].iter().filter_map(|k| trainer::action_index(k)).map(Linha::Mod).collect();
                    w.recent = ["slow_motion", "noclip"].iter().filter_map(|k| trainer::action_index(k)).map(Linha::Mod).collect();
                    w.renew();
                    w.at = on_mod(&w.lines, 1);
                }),
            ];
            for (nome, muda) in casos {
                for picture in TELAS.into_iter().take(if nome == "lista" { 4 } else { 1 }) {
                    let mut w = base();
                    muda(&mut w, t);
                    let (page, em) = w.page(picture, t).unwrap();
                    let pane = de_pagina(&page, em, |size| w.lies(size, em));
                    grava(&format!("janelinha-{nome}-{lingua}"), picture, &[&pane]);
                    if nome == "lista" {
                        grava(&format!("janelinha-{nome}-{lingua}-clara"), picture, &[&pane]);
                    }
                }
            }
            super::super::f1::linhas_de_fora::esvazia();
        });
        std::fs::remove_dir_all(&pasta).ok();
    }
}
