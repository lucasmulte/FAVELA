//! FAVELA (20/12/2026): how F10 is put together over its tabs: the groups
//! (a bar over the menu: LT and RT, or the keys 1 to 6), the first page
//! ("Início": the preset, marking a moment, what the player changed) and the
//! search over every option, mod and tab (Ctrl+F, or the left stick's
//! click, which brings a keyboard to write with a pad).
//!
//! An option on the first page or in the search is the option itself: left
//! and right change it there, as on its own tab, and A goes to that tab.

use larp_gpu::menu::Group;
use larp_gpu::menu::teclado::{self, CellKind, KeyPage, Keyboard, Way};
use larp_gpu::overlay::marca;

use super::*;
use std::sync::atomic::Ordering::Relaxed;

/// The bar's groups: each one's name (a key of the locales) and its tabs, in
/// the order LB and RB go through them.
const GROUPS: [(&str, &[usize]); 6] = [
    ("menu.group.home", &[HOME_TAB, SEARCH_TAB]),
    ("menu.group.game", &[MODS_TAB, EXTREME_TAB, MECHANICS_TAB]),
    ("menu.group.controls", &[MY_PAD_TAB, CONTROL_TAB, KEYS_TAB, SHORTCUTS_TAB]),
    ("menu.group.image", &[6, 7, 8, 9, 10, 11, 12]),
    ("menu.group.speed", &[13, 14, EXPERIMENTS_TAB]),
    ("menu.group.online", &[ONLINE_TAB, REDE_TAB]),
];

/// The groups that have a tab now (the Online one only in a session).
fn groups() -> impl Iterator<Item = (&'static str, &'static [usize])> {
    let tabs = tab_count();
    // (22/12: the drawn pad's tab, the first of its group, only where it is on.)
    let there = |g: &'static [usize]| if g[0] == MY_PAD_TAB && !desenho::on() { &g[1..] } else { g };
    GROUPS.into_iter().filter(move |(_, g)| g.iter().all(|&t| t < tabs)).map(move |(name, g)| (name, there(g)))
}

pub(super) fn group_count() -> usize {
    groups().count()
}

fn group_of(tab: usize) -> usize {
    GROUPS.iter().position(|(_, g)| g.contains(&tab)).unwrap_or(0)
}

/// The groups as the screen draws them.
pub(super) fn screen_groups() -> Vec<Group> {
    groups().map(|(name, tabs)| Group { name: larp_core::i18n::text(name).to_owned(), tabs: tabs.to_vec() }).collect()
}

/// The pad's buttons that go to the group before and after, for the bar's ends.
pub(super) fn group_keys(device: HintDevice) -> Option<(HintPart, HintPart)> {
    let [before, after]: [HintPart; 2] = press_parts(Press::Groups, device).try_into().ok()?;
    Some((before, after)).filter(|_| device != HintDevice::Keyboard)
}

/// The tab after `tab` (`next`) or before it, through the groups in their order, round.
pub(super) fn tab_beside(tab: usize, next: bool) -> usize {
    let order: Vec<usize> = groups().flat_map(|(_, g)| g.iter().copied()).collect();
    let n = order.len();
    let at = order.iter().position(|&t| t == tab).unwrap_or(0);
    order[(at + if next { 1 } else { n - 1 }) % n]
}

/// The menu's tab is `tab` from now on: the value being chosen is set, the
/// group remembers it, and a page made of other tabs' options is made anew.
pub(super) fn enter(s: &mut State, tab: usize) {
    settle_now(s);
    set_list(s, None);
    s.menu.tab = tab;
    s.menu.last_in_group[group_of(tab)] = Some(tab);
    s.menu.keyboard = None;
    arrive(s);
}

/// The tab the menu is on made ready: the first page's list of what was
/// changed (kept as it is until the page is entered again: an option put
/// back to its default stays under the cursor), the search's results, and
/// whether letters are typed into it.
pub(super) fn arrive(s: &mut State) {
    if s.menu.tab == HOME_TAB {
        s.menu.changed = (0..s.opts.len()).filter(|&o| s.opts[o].wanted.is_some()).collect();
        let last = HOME_TOP + s.menu.changed.len();
        s.menu.cursor[HOME_TAB] = s.menu.cursor[HOME_TAB].min(last - 1);
        if s.menu.cursor[HOME_TAB] == HOME_HEADING {
            s.menu.cursor[HOME_TAB] = 0;
        }
    }
    if s.menu.tab == SEARCH_TAB {
        search(s, false);
    }
    SEARCHING.store(s.menu.open && s.menu.tab == SEARCH_TAB, Relaxed);
    desenho::arrive(s);
}

/// Group `n` of those shown, on the tab it was left on.
pub(super) fn enter_group(s: &mut State, n: usize) {
    let Some((name, tabs)) = groups().nth(n) else { return };
    let g = GROUPS.iter().position(|g| g.0 == name).unwrap_or(0);
    let tab = s.menu.last_in_group[g].filter(|t| tabs.contains(t)).unwrap_or(tabs[0]);
    enter(s, tab);
}

/// The group before or after the one shown, round.
pub(super) fn group_beside(s: &mut State, next: bool) {
    let n = group_count();
    let name = GROUPS[group_of(s.menu.tab)].0;
    let at = groups().position(|g| g.0 == name).unwrap_or(0);
    enter_group(s, (at + if next { 1 } else { n - 1 }) % n);
}

/// The tab of the settings file's `menu_tab` (a tab's name without its
/// `menu.tab.`), and back. The search and an online session's tabs are not kept.
pub(super) fn tab_named(name: &str) -> Option<usize> {
    TABS.iter().position(|t| t.0.strip_prefix("menu.tab.") == Some(name.trim())).filter(|&t| t != SEARCH_TAB && (t != MY_PAD_TAB || desenho::on()))
}

pub(super) fn tab_name(tab: usize) -> Option<&'static str> {
    TABS.get(tab).filter(|_| tab != SEARCH_TAB)?.0.strip_prefix("menu.tab.")
}

/// Where tab `tab` is, as a result of the search says it: "Imagem › Texturas".
fn place(tab: usize) -> String {
    use larp_core::i18n::text;
    let name = TABS.get(tab).or_else(|| ONLINE_TABS.get(tab.checked_sub(TABS.len())?)).map_or("", |t| text(t.0));
    format!("{} › {name}", text(GROUPS[group_of(tab)].0))
}

// ---- the first page ----

/// The rows of the first page before the options changed: the preset, the
/// ways to what is asked for the most (23/12: the pad drawn, the mods, and
/// their small window, whose key is picked right there: with none it never
/// opens, and nobody knew it was there), the mark, the search, leaving the
/// game, and the heading of what was changed.
pub(super) const HOME_TOP: usize = 8;
pub(super) const HOME_PAD: usize = 1;
const HOME_MODS: usize = 2;
const HOME_WINDOW: usize = 3;
const HOME_MARK: usize = 4;
const HOME_SEARCH: usize = 5;
const HOME_EXIT: usize = 6;
const HOME_HEADING: usize = 7;

/// The tab "Meu controle" goes to: the drawn one, or the pad's lines where that is off.
fn pad_tab() -> usize {
    if desenho::on() { MY_PAD_TAB } else { CONTROL_TAB }
}

/// The small window's key on the first page, picked there as on the Controle tab.
fn window_line(line: Line) -> Line {
    use larp_core::i18n::text;
    let picked = crate::mods::index_of("window_key").map_or(0, crate::mods::picked);
    Line {
        value: if picked == 0 { text("home.mark.no_key").to_owned() } else { crate::mods::WINDOW_KEYS[picked].to_owned() },
        choosing: true,
        steps: true,
        status: window_warning("window_key").map(|w| text(w).to_owned()).unwrap_or_default(),
        seal: text("menu.effect.now").to_owned(),
        ..line
    }
}

/// Whether the cursor is on "Sair do jogo" (A there is `act_on`'s: asked
/// for once, then done).
pub(super) fn on_exit(s: &State) -> bool {
    s.menu.tab == HOME_TAB && s.menu.cursor[HOME_TAB] == HOME_EXIT
}

/// What a line of the first page or of the search is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Found {
    /// An option of the file's, by its place in the state's.
    Setting(usize),
    /// One of the menu's own options ([`OWN`]).
    Own(usize),
    /// A mod, by its place in `crate::mods::MODS`.
    Mod(usize),
    Tab(usize),
}

/// What the chosen line of the first page or of the search is.
pub(super) fn found_at(s: &State) -> Option<Found> {
    let at = s.menu.cursor[s.menu.tab];
    match s.menu.tab {
        HOME_TAB => s.menu.changed.get(at.checked_sub(HOME_TOP)?).map(|&o| Found::Setting(o)),
        SEARCH_TAB => s.menu.results.get(at.checked_sub(1)?).copied(),
        _ => None,
    }
}

pub(super) fn home_lines(s: &State) -> Vec<Line> {
    use larp_core::i18n::{format, text};
    let at = s.menu.cursor[HOME_TAB];
    let action = |key: &str, value: String, lead: Pic| Line {
        label: text(&format!("home.{key}.label")).to_owned(),
        value,
        about: text(&format!("home.{key}.about")).to_owned(),
        tone: Tone::Now,
        lead: Some(lead),
        ..Default::default()
    };
    let heading = match s.menu.changed.len() {
        0 => text("home.changed.none").to_owned(),
        n => format("home.changed.label", &[&n]),
    };
    let mut lines = vec![
        preset_line(s, s.menu.edit.filter(|_| at == 0)),
        action("pad", text("search.open").to_owned(), Pic::CtlGenerico),
        action("mods", text("search.open").to_owned(), Pic::GrupoFavoritos),
        window_line(action("window", String::new(), Pic::GrupoJanela)),
        action("mark", mark_key_text(), Pic::Aviso),
        action("search", String::new(), Pic::Busca),
        action("exit", String::new(), Pic::SairJogo),
        Line { label: heading, tone: Tone::Heading, header: true, ..Default::default() },
    ];
    lines.extend(s.menu.changed.iter().enumerate().map(|(n, &o)| Line {
        place: place(tab_of(s.opts[o].def.key)),
        ..line(s, o, s.menu.edit.filter(|_| n + HOME_TOP == at))
    }));
    lines
}

/// The actions on the first page that are its own; false: the option's, on
/// its line (or the preset's), as on any tab.
pub(super) fn act_on_home(s: &mut State, act: u32) -> bool {
    let rows = HOME_TOP + s.menu.changed.len();
    let at = s.menu.cursor[HOME_TAB].min(rows - 1);
    s.menu.cursor[HOME_TAB] = at;
    if act & (UP | DOWN) != 0 {
        settle_now(s);
        let step = if act & DOWN != 0 { 1 } else { rows - 1 };
        let mut to = (at + step) % rows;
        if to == HOME_HEADING {
            to = (to + step) % rows;
        }
        s.menu.cursor[HOME_TAB] = to;
        return true;
    }
    if at == HOME_WINDOW && act & (LEFT | RIGHT | DEFAULT) != 0 {
        step_window_setting(s, "window_key", act & LEFT == 0, act & DEFAULT != 0);
        return true;
    }
    if act & CONFIRM == 0 || s.menu.edit.is_some() {
        // (Nothing to change on the lines that only go somewhere or do something.)
        return act & BACK == 0 && (HOME_PAD..HOME_TOP).contains(&at);
    }
    match at {
        0 => return false,
        HOME_PAD => enter(s, pad_tab()),
        HOME_MODS => enter(s, MODS_TAB),
        HOME_WINDOW => {
            // (Where the pad's button for it is too.)
            enter(s, CONTROL_TAB);
            s.menu.cursor[CONTROL_TAB] = ROW_WINDOW;
        }
        HOME_MARK => s.menu.note = Some(mark_note(marca::mark("F10"))),
        HOME_SEARCH => open_search(s),
        _ => {
            if let Some(found) = found_at(s) {
                go_to(s, found);
            }
        }
    }
    true
}

// ---- the mark ----

/// The key that marks a moment (a virtual key; 0: none).
static MARK_VK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0x7A);

/// The keys one can choose for it, as the file has them, the first the
/// default: never F12 (the restart's, and Steam's for its pictures), nor a
/// key of ours (F6, F9, F10) or of sixm's (F8).
pub(super) const MARK_KEYS: &[&str] = &["f11", "f1", "f2", "f3", "f4", "f5", "off"];

pub(super) fn set_mark_key(word: Option<&str>) {
    let word = word.unwrap_or(MARK_KEYS[0]);
    let vk = word.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).map_or(0, |n| 0x6F + n);
    MARK_VK.store(vk, Relaxed);
}

fn mark_key_text() -> String {
    match MARK_VK.load(Relaxed) {
        0 => larp_core::i18n::text("home.mark.no_key").to_owned(),
        vk => format!("F{}", vk - 0x6F),
    }
}

fn mark_note(number: u32) -> String {
    larp_core::i18n::format("mark.note", &[&number])
}

/// Whether the key that marks a moment is among those `down` (the small
/// window's own key first, if it is the same one).
pub fn mark_key_down(mut down: impl Iterator<Item = u8>) -> bool {
    let vk = MARK_VK.load(Relaxed);
    if vk == 0 || !down.any(|d| d == vk) {
        return false;
    }
    let window = crate::mods::index_of("window_key").map_or(0, crate::mods::picked);
    crate::mods::WINDOW_VKS.get(window).is_none_or(|&w| w != vk)
}

/// Marks the moment in the log, and says so: in the menu's note with it
/// open, else as a notice over the game.
pub fn mark_moment() {
    let number = marca::mark(&mark_key_text());
    let mut guard = state();
    if let Some(s) = guard.as_mut().filter(|s| s.menu.open) {
        s.menu.note = Some(mark_note(number));
        show(s);
        return;
    }
    drop(guard);
    let title = larp_core::i18n::format("mark.title", &[&number]);
    menu::toast::tell_so(larp_core::i18n::text("mark.says"), title, menu::Badge::Flag);
}

// ---- the search ----

static SEARCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether what is typed goes to the search (Backspace erases there).
pub fn searching() -> bool {
    SEARCHING.load(Relaxed)
}

/// The menu closed, or open again on its tab.
pub(super) fn opened(s: &mut State, open: bool) {
    if open {
        arrive(s);
        s.menu.installed = instalados::read();
    } else {
        s.menu.keyboard = None;
        SEARCHING.store(false, Relaxed);
        desenho::left(s);
    }
}

/// The most written, and the most results shown.
const MOST_QUERY: usize = 32;
const MOST_RESULTS: usize = 40;

/// The keyboard under the search: its page, the key it is on and the column
/// a wide key was entered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Board {
    page: KeyPage,
    at: usize,
    from: Option<usize>,
}

pub(super) fn screen_keyboard(s: &State) -> Option<Keyboard> {
    let b = s.menu.keyboard.filter(|_| s.menu.tab == SEARCH_TAB)?;
    Some(Keyboard { page: b.page, at: b.at, can_erase: !s.menu.query.is_empty() })
}

/// To the search from anywhere; with a pad in hand, its keyboard up.
pub(super) fn open_search(s: &mut State) {
    if s.menu.tab != SEARCH_TAB {
        enter(s, SEARCH_TAB);
    }
    s.menu.cursor[SEARCH_TAB] = 0;
    if hint_device() != HintDevice::Keyboard {
        s.menu.keyboard = Some(Board::default());
    }
}

/// How well `words` (folded) name what is called `label` and said by `rest`:
/// less is better; none: one of them is nowhere.
fn rank(words: &[String], label: &str, rest: &str) -> Option<u8> {
    use crate::mods_janela::fold;
    let label = fold(label);
    let first = words.first()?;
    if words.iter().all(|w| label.contains(w.as_str())) {
        let begins = label.starts_with(first.as_str());
        let word = label.split(|c: char| !c.is_alphanumeric()).any(|l| l.starts_with(first.as_str()));
        return Some(if begins { 0 } else if word { 1 } else { 2 });
    }
    let all = format!("{label} {}", fold(rest));
    words.iter().all(|w| all.contains(w.as_str())).then_some(3)
}

/// What `query` finds: the options (by their name in the player's language,
/// in English and in the file, and by what they do), the menu's own, the
/// mods and the tabs; the best named first, each kind in the menu's order.
fn find(s: &State, query: &str) -> Vec<Found> {
    use larp_core::i18n::text;
    let words: Vec<String> = crate::mods_janela::fold(query).split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut all: Vec<(u8, u8, usize, Found)> = Vec::new();
    let mut add = |kind: u8, n: usize, found: Found, label: &str, rest: String| {
        if let Some(r) = rank(&words, label, &rest) {
            all.push((r, kind, n, found));
        }
    };
    for (t, (name, _)) in TABS.iter().enumerate().filter(|(t, _)| *t != SEARCH_TAB && (*t != MY_PAD_TAB || desenho::on())) {
        add(0, t, Found::Tab(t), text(name), String::new());
    }
    for (o, opt) in s.opts.iter().enumerate().filter(|(o, _)| !secoes::left_out(s, *o)) {
        let def = opt.def;
        let rest = format!("{} {} {} {}", def.label, def.key.replace('_', " "), setting_about(def), text(TABS[tab_of(def.key)].0));
        add(1 + u8::from(def.page == Page::Experiments), o, Found::Setting(o), setting_label(def), rest);
    }
    for (k, o) in OWN.iter().enumerate().filter(|(k, _)| own_offered(*k)) {
        let rest = format!("{} {}", o.key.replace('_', " "), text(&format!("own.{}.about", o.key)));
        add(1, 1000 + k, Found::Own(k), text(&format!("own.{}.label", o.key)), rest);
    }
    for (i, m) in crate::mods::MODS.iter().enumerate() {
        let rest = format!("{} {} {}", m.key.replace('_', " "), text(&format!("mods.{}.about", m.key)), text(m.group.key()));
        add(1, 2000 + i, Found::Mod(i), text(&format!("mods.{}.label", m.key)), rest);
    }
    all.sort_by_key(|&(r, kind, n, _)| (r, kind, n));
    all.truncate(MOST_RESULTS);
    all.into_iter().map(|(_, _, _, f)| f).collect()
}

/// The results of what is written now; `to_top`: the query changed, the
/// field is the chosen line again.
fn search(s: &mut State, to_top: bool) {
    s.menu.results = find(s, &s.menu.query);
    let at = &mut s.menu.cursor[SEARCH_TAB];
    *at = if to_top { 0 } else { (*at).min(s.menu.results.len()) };
}

/// Letters typed into the search.
pub(super) fn typed(s: &mut State, chars: impl IntoIterator<Item = char>) {
    settle_now(s);
    for c in chars {
        if !c.is_control() && s.menu.query.chars().count() < MOST_QUERY && !(c == ' ' && s.menu.query.is_empty()) {
            s.menu.query.push(c);
        }
    }
    search(s, true);
}

fn erase(s: &mut State) {
    settle_now(s);
    s.menu.query.pop();
    search(s, true);
}

pub(super) fn search_lines(s: &State) -> Vec<Line> {
    use larp_core::i18n::{format, text};
    let at = s.menu.cursor[SEARCH_TAB];
    let written = !s.menu.query.is_empty();
    let found = s.menu.results.len();
    let pad = hint_device() != HintDevice::Keyboard;
    let mut lines = vec![Line {
        label: if written { s.menu.query.clone() } else { text("search.example").to_owned() },
        value: if written { format("search.count", &[&found]) } else { String::new() },
        about: if s.menu.keyboard.is_some() {
            String::new()
        } else if written && found == 0 {
            text("search.nothing").to_owned()
        } else {
            text(if pad { "search.about_pad" } else { "search.about" }).to_owned()
        },
        tone: Tone::Value,
        lead: Some(Pic::Busca),
        field: Some(written),
        ..Default::default()
    }];
    lines.extend(s.menu.results.iter().enumerate().map(|(n, &f)| match f {
        Found::Setting(o) => Line { place: place(tab_of(s.opts[o].def.key)), ..line(s, o, s.menu.edit.filter(|_| n + 1 == at)) },
        Found::Own(k) => Line { place: place(own_tab(k)), ..own_line(s, k) },
        Found::Tab(t) => Line {
            label: text(TABS[t].0).to_owned(),
            value: text("search.open").to_owned(),
            place: text(GROUPS[group_of(t)].0).to_owned(),
            about: text("search.tab_about").to_owned(),
            tone: Tone::Now,
            ..Default::default()
        },
        Found::Mod(i) => mod_found_line(i),
    }));
    lines
}

/// A mod the search found: how it stands; A goes to it (nothing of a mod is
/// done from the search).
fn mod_found_line(i: usize) -> Line {
    use crate::mods::Kind;
    use larp_core::i18n::text;
    let m = &crate::mods::MODS[i];
    let shown = crate::mods::shown();
    let value = match shown.get(i) {
        Some(_) if crate::mods::not_yet(i) => text("mods.value.not_yet").to_owned(),
        Some(v) if m.kind == Kind::Switch => text(if v.on { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
        Some(v) if m.kind == Kind::Pick => v.value.clone(),
        _ => text("search.open").to_owned(),
    };
    Line {
        label: text(&format!("mods.{}.label", m.key)).to_owned(),
        value,
        about: text(&format!("mods.{}.about", m.key)).to_owned(),
        status: text("search.mod_about").to_owned(),
        place: place(if m.group.extreme() { EXTREME_TAB } else { MODS_TAB }),
        lead: crate::mods_janela::group_pic(m.group.key()),
        badges: shown.get(i).map(|v| crate::mods_janela::mod_badges(i, v)).unwrap_or_default(),
        tone: Tone::Now,
        ..Default::default()
    }
}

/// The actions on the search's page that are its own; false: the option's on
/// its line, as on any tab.
pub(super) fn act_on_search(s: &mut State, act: u32) -> bool {
    let rows = 1 + s.menu.results.len();
    let at = s.menu.cursor[SEARCH_TAB].min(rows - 1);
    if act & ERASE != 0 {
        erase(s);
        return true;
    }
    if act & (UP | DOWN) != 0 {
        settle_now(s);
        s.menu.cursor[SEARCH_TAB] = (at + if act & DOWN != 0 { 1 } else { rows - 1 }) % rows;
        return true;
    }
    if at == 0 {
        if act & CONFIRM != 0 {
            if hint_device() != HintDevice::Keyboard {
                s.menu.keyboard = Some(Board::default());
            } else if rows > 1 {
                s.menu.cursor[SEARCH_TAB] = 1;
            }
        } else if act & (DEFAULT | BACK) != 0 && !s.menu.query.is_empty() {
            // (B or Escape clears what is written first, then closes.)
            s.menu.query.clear();
            search(s, true);
        } else if act & BACK != 0 {
            return false;
        }
        return true;
    }
    if act & BACK != 0 && s.menu.edit.is_none() {
        // Back to the field, what was found kept.
        s.menu.cursor[SEARCH_TAB] = 0;
        return true;
    }
    let Some(found) = found_at(s) else { return true };
    if act & CONFIRM != 0 && s.menu.edit.is_none() {
        go_to(s, found);
        return true;
    }
    match found {
        Found::Setting(_) => false,
        Found::Own(k) => {
            act_on_own(s, k, act);
            true
        }
        Found::Mod(_) | Found::Tab(_) => true,
    }
}

/// The tab own option `k` is on.
fn own_tab(k: usize) -> usize {
    if OWN[k].place == OwnPlace::Keys { KEYS_TAB } else { CONTROL_TAB }
}

/// To the tab of what was found, its line chosen.
fn go_to(s: &mut State, found: Found) {
    let (tab, at) = match found {
        Found::Tab(t) => return enter(s, t),
        Found::Mod(i) => {
            enter(s, if crate::mods::MODS[i].group.extreme() { EXTREME_TAB } else { MODS_TAB });
            aim_at_mod(s, i);
            return;
        }
        Found::Setting(o) => {
            let tab = tab_of(s.opts[o].def.key);
            (tab, secoes::rows(s, tab).iter().position(|r| *r == secoes::TabRow::Setting(o)))
        }
        Found::Own(k) if own_tab(k) == KEYS_TAB => (KEYS_TAB, own_rows(OwnPlace::Keys).iter().position(|&n| n == k)),
        Found::Own(k) => (CONTROL_TAB, control_extra().iter().position(|e| *e == ControlExtra::Own(k)).map(|n| n + CONTROL_ROWS)),
    };
    enter(s, tab);
    s.menu.cursor[tab] = at.unwrap_or(0);
}

/// The actions while the keyboard is up: it takes them all.
pub(super) fn act_on_keyboard(s: &mut State, act: u32) {
    let Some(mut b) = s.menu.keyboard else { return };
    for (bit, way) in [(UP, Way::Up), (DOWN, Way::Down), (LEFT, Way::Left), (RIGHT, Way::Right)] {
        if act & bit != 0 {
            (b.at, b.from) = teclado::step(b.page, b.at, way, !s.menu.query.is_empty(), b.from);
            s.menu.keyboard = Some(b);
            return;
        }
    }
    if act & CONFIRM != 0 {
        press_key(s, b.at);
    } else if act & (DEFAULT | ERASE) != 0 {
        erase(s);
        keep_on_a_key(s);
    } else if act & RESTART != 0 {
        typed(s, [' ']);
    } else if act & (BACK | SEARCH) != 0 {
        s.menu.keyboard = None;
    }
}

/// With nothing left to erase, the focus goes from that key to the space.
fn keep_on_a_key(s: &mut State) {
    let Some(b) = s.menu.keyboard.as_mut().filter(|_| s.menu.query.is_empty()) else { return };
    let cells = teclado::cells(b.page);
    if cells.get(b.at).is_some_and(|c| c.kind == CellKind::Erase) {
        b.at = cells.iter().position(|c| c.kind == CellKind::Space).unwrap_or(0);
        b.from = None;
    }
}

/// Key `n` of the keyboard pressed (by A on it, or by a click).
pub(super) fn press_key(s: &mut State, n: usize) {
    let Some(b) = s.menu.keyboard.as_mut() else { return };
    let Some(cell) = teclado::cells(b.page).get(n).copied() else { return };
    if cell.kind == CellKind::Erase && s.menu.query.is_empty() {
        return;
    }
    (b.at, b.from) = (n, None);
    match cell.kind {
        CellKind::Char(c) => typed(s, c.to_lowercase()),
        CellKind::Space => typed(s, [' ']),
        CellKind::Erase => {
            erase(s);
            keep_on_a_key(s);
        }
        CellKind::Page => {
            b.page = if b.page == KeyPage::Abc { KeyPage::Accents } else { KeyPage::Abc };
            b.at = teclado::cells(b.page).iter().position(|c| c.kind == CellKind::Page).unwrap_or(0);
        }
        CellKind::Done => {
            s.menu.keyboard = None;
            s.menu.cursor[SEARCH_TAB] = usize::from(!s.menu.results.is_empty());
        }
    }
}

// ---- the head's frame rate, and the scroll bar ----

const LIVE_EVERY: Duration = Duration::from_millis(500);

/// The frame rate in the menu's head, made anew twice a second: what the
/// screen shows, the title's own frames after it where they are fewer (frame
/// generation). True if it changed.
pub(super) fn live_rate(s: &mut State, now: Instant) -> bool {
    if s.menu.live_at.is_some_and(|at| now.duration_since(at) < LIVE_EVERY) {
        return false;
    }
    s.menu.live_at = Some(now);
    let text = marca::now().filter(|r| r.now > 0.5).map(|r| live_text(r.now, r.shown)).unwrap_or_default();
    let changed = text != s.menu.live;
    s.menu.live = text;
    changed
}

fn live_text(title: f32, shown: f32) -> String {
    if shown > title * 1.3 { format!("{shown:.0} ({title:.0}) fps") } else { format!("{title:.0} fps") }
}

/// The line at `part` (0 to 1) of the list chosen: a click on its scroll bar.
pub(super) fn go_part(s: &mut State, part: f32) {
    let (lines, _) = lines_of(s);
    let Some(last) = lines.len().checked_sub(1) else { return };
    let want = (part.clamp(0.0, 1.0) * last as f32).round() as usize;
    let fits = |n: usize| is_mods_tab(s.menu.tab) || !lines[n].header;
    if let Some(to) = (0..=last).filter(|&n| fits(n)).min_by_key(|&n| n.abs_diff(want)) {
        settle_now(s);
        s.menu.cursor[s.menu.tab] = to;
    }
}

#[cfg(test)]
pub(super) mod tests;
