//! 22/12: `bindings.ini` as the player changes it: read, changed one button
//! or key at a time, and written whole. The same rules and the same lines as
//! the launcher's (`MapaDeTeclas`), so that what one writes the other reads;
//! what they mean in the game is `gameinput::mnk`'s alone.
//!
//! `[foot]` is the whole map on foot, so it is always written whole; the
//! others have what was changed. In a vehicle a control without a line has the
//! seat's own keys and those it has on foot, as the engine works them out
//! ([`Map::default_inputs`]): a change on foot goes on to the vehicles (but for the old
//! table's keys, [`Map::old_in_vehicles`]). In `[pad]` a line of one seat alone has the
//! seat's name before the control's (`Car.A = RB`), and `Sticks = swapped`
//! changes the two sticks over.

use std::collections::{BTreeMap, BTreeSet};

use crate::modules::gameinput::mnk;

/// An action: the game's control it stands for in one section, and what
/// presses it when the player has said nothing.
#[derive(Debug)]
pub(super) struct Act {
    pub section: &'static str,
    pub control: &'static str,
    pub default: &'static [&'static str],
}

const fn act(section: &'static str, control: &'static str, default: &'static [&'static str]) -> Act {
    Act { section, control, default }
}

pub(super) const FOOT: usize = 0;
const CAR: usize = 1;
const AIRCRAFT: usize = 2;
/// The seats, by their section's name.
pub(super) const SEATS: [&str; 3] = ["foot", "car", "aircraft"];
const SECTIONS: [&str; 4] = ["foot", "car", "aircraft", "pad"];
/// The lines' names of the seats in `[pad]`.
const PREFIX: [&str; 3] = ["", "Car.", "Aircraft."];

/// The pad's own buttons: what a line of `[pad]` names, on both sides.
pub(super) const BUTTONS: [&str; 16] =
    ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "LS", "RS", "Menu", "View", "DpadUp", "DpadDown", "DpadLeft", "DpadRight"];
/// The buttons at the back: on the right side alone.
pub(super) const BACKS: [&str; 4] = ["LP1", "RP1", "LP2", "RP2"];
/// What always stays on some button on foot: to confirm, to go back, to pause.
const NEEDED: [&str; 3] = ["A", "B", "Menu"];

/// The actions, as the launcher's list has them (the engine's own default keys).
pub(super) const ACTS: [Act; 86] = [
    act("foot", "MoveUp", &["W"]),
    act("foot", "MoveDown", &["S"]),
    act("foot", "MoveLeft", &["A"]),
    act("foot", "MoveRight", &["D"]),
    act("foot", "RT", &["Mouse1"]),
    act("foot", "LT", &["Mouse2"]),
    act("foot", "A", &["Space", "Enter"]),
    act("foot", "B", &["Ctrl", "Backspace"]),
    act("foot", "X", &["B", "Mouse3"]),
    act("foot", "Y", &["F", "E"]),
    act("foot", "LS", &["Shift", "CapsLock"]),
    act("foot", "RB", &["Q"]),
    act("foot", "LB", &["Tab"]),
    act("foot", "DpadLeft", &["Left", "WheelUp"]),
    act("foot", "DpadRight", &["Right", "WheelDown"]),
    act("foot", "RS", &["C", "CapsLock"]),
    act("foot", "DpadUp", &["Up", "T"]),
    act("foot", "DpadDown", &["Down"]),
    act("foot", "View", &["V", "M"]),
    act("foot", "Menu", &["Esc", "P"]),
    act("foot", "LTHalf", &[]),
    act("foot", "RTHalf", &[]),
    act("foot", "LookUp", &["I"]),
    act("foot", "LookDown", &["K"]),
    act("foot", "LookLeft", &["J"]),
    act("foot", "LookRight", &["L"]),
    act("car", "RT", &["W"]),
    act("car", "LT", &["S"]),
    act("car", "MoveLeft", &["A"]),
    act("car", "MoveRight", &["D"]),
    act("car", "A", &["Space", "Enter"]),
    act("car", "Y", &["F"]),
    act("car", "RB", &["Mouse1"]),
    act("car", "LB", &["Mouse2", "Tab"]),
    act("car", "LS", &["E", "CapsLock"]),
    act("car", "DpadLeft", &["Q", "Left", "WheelUp"]),
    act("car", "LeanForward", &["Shift"]),
    act("car", "LeanBack", &["Ctrl"]),
    act("car", "Menu", &["Esc", "P"]),
    act("car", "View", &["V", "M"]),
    act("car", "B", &["Backspace"]),
    act("car", "X", &["B", "Mouse3"]),
    act("car", "RS", &["C", "CapsLock"]),
    act("car", "DpadRight", &["Right", "WheelDown"]),
    act("car", "DpadUp", &["Up", "T"]),
    act("car", "DpadDown", &["Down"]),
    act("car", "LookUp", &["I"]),
    act("car", "LookDown", &["K"]),
    act("car", "LookLeft", &["J"]),
    act("car", "LookRight", &["L"]),
    act("aircraft", "RT", &["W"]),
    act("aircraft", "LT", &["S"]),
    act("aircraft", "X", &["A", "B", "Mouse3"]),
    act("aircraft", "B", &["D", "Backspace"]),
    act("aircraft", "MoveUp", &["Numpad8", "I", "Shift"]),
    act("aircraft", "MoveDown", &["Numpad5", "K", "Ctrl"]),
    act("aircraft", "MoveLeft", &["Numpad4", "J"]),
    act("aircraft", "MoveRight", &["Numpad6", "L"]),
    act("aircraft", "RB", &["Space", "Mouse1", "Q"]),
    act("aircraft", "LB", &["Mouse2", "Tab"]),
    act("aircraft", "Menu", &["Esc", "P"]),
    act("aircraft", "View", &["V", "M"]),
    act("aircraft", "A", &["Enter"]),
    act("aircraft", "Y", &["F", "E"]),
    act("aircraft", "LS", &["CapsLock"]),
    act("aircraft", "RS", &["C", "CapsLock"]),
    act("aircraft", "DpadLeft", &["Left", "WheelUp"]),
    act("aircraft", "DpadRight", &["Right", "WheelDown"]),
    act("aircraft", "DpadUp", &["Up", "T"]),
    act("aircraft", "DpadDown", &["Down"]),
    act("pad", "A", &["A"]),
    act("pad", "B", &["B"]),
    act("pad", "X", &["X"]),
    act("pad", "Y", &["Y"]),
    act("pad", "LB", &["LB"]),
    act("pad", "RB", &["RB"]),
    act("pad", "LT", &["LT"]),
    act("pad", "RT", &["RT"]),
    act("pad", "LS", &["LS"]),
    act("pad", "RS", &["RS"]),
    act("pad", "Menu", &["Menu"]),
    act("pad", "View", &["View"]),
    act("pad", "DpadUp", &["DpadUp"]),
    act("pad", "DpadDown", &["DpadDown"]),
    act("pad", "DpadLeft", &["DpadLeft"]),
    act("pad", "DpadRight", &["DpadRight"]),
];

/// The keys a seat gives its buttons itself, whatever they have on foot.
const SEAT_OWN: [(usize, &str, &[&str]); 8] = [
    (CAR, "RB", &["Mouse1"]),
    (CAR, "LB", &["Mouse2"]),
    (CAR, "LS", &["E"]),
    (CAR, "DpadLeft", &["Q"]),
    (AIRCRAFT, "RB", &["Space", "Mouse1"]),
    (AIRCRAFT, "LB", &["Mouse2"]),
    (AIRCRAFT, "X", &["A"]),
    (AIRCRAFT, "B", &["D"]),
];

/// Whether `seat` keeps `key` for its own scheme: what the key does on foot
/// does not go on to the seat.
fn seat_keeps(seat: usize, key: &str) -> bool {
    let kept: &[&str] = if seat == CAR {
        &["Shift", "Ctrl", "Q", "E"]
    } else {
        &["W", "S", "A", "D", "I", "J", "K", "L", "Space", "Shift", "Ctrl", "Numpad8", "Numpad5", "Numpad4", "Numpad6", "Mouse1", "Mouse2"]
    };
    kept.iter().any(|k| same_key(k, key))
}

/// The table the engine adds to a file of before the sections
/// (`mnk::FALLBACK_BUTTONS`): a key that file gives nothing to.
const OLD_TABLE: [(&str, &str); 15] = [
    ("Esc", "Menu"), ("Tab", "View"), ("Enter", "A"), ("Backspace", "B"), ("Up", "DpadUp"), ("Down", "DpadDown"), ("Left", "DpadLeft"),
    ("Right", "DpadRight"), ("Q", "LB"), ("F", "LS"), ("Space", "A"), ("LShift", "LS"), ("RShift", "LS"), ("LCtrl", "RS"), ("RCtrl", "RS"),
];

/// Every action, by its place.
pub(super) fn acts() -> impl Iterator<Item = (usize, &'static Act)> {
    ACTS.iter().enumerate()
}

fn act_named(section: &str, control: &str) -> Option<usize> {
    acts().find(|(_, a)| a.section == section && a.control.eq_ignore_ascii_case(control)).map(|(n, _)| n)
}

pub(super) fn act_at(n: usize) -> &'static Act {
    ACTS.get(n).unwrap_or(&ACTS[0])
}

/// The keys' names, as the file and the drawings have them.
const KEYS: [&str; 44] = [
    "NumpadPlus", "NumpadMinus", "NumpadStar", "NumpadSlash", "NumpadDot", "Space", "Enter", "Esc", "Tab", "Backspace", "CapsLock", "Shift", "Ctrl",
    "Alt", "LShift", "RShift", "LCtrl", "RCtrl", "LAlt", "RAlt", "Up", "Down", "Left", "Right", "Home", "End", "PgUp", "PgDn", "Insert", "Delete",
    "Minus", "Plus", "Comma", "Period", "Cedilha", "Agudo", "Til", "ABNT_C1", "ABNT_C2", "Mouse1", "Mouse2", "Mouse3", "Mouse4", "Mouse5",
];

/// A key's name as the file has it, from any the engine takes for it; `None`
/// for one it does not know, or keeps for itself.
pub(super) fn key_name(name: &str) -> Option<String> {
    let code = mnk::key(name).filter(|c| !mnk::RESERVED_KEYS.contains(c))?;
    if let Some(known) = KEYS.iter().chain(&["WheelUp", "WheelDown"]).find(|k| mnk::key(k) == Some(code)) {
        return Some((*known).to_owned());
    }
    Some(match code {
        b'0'..=b'9' | b'A'..=b'Z' => char::from(code).to_string(),
        0x60..=0x69 => format!("Numpad{}", code - 0x60),
        0x70..=0x7B => format!("F{}", code - 0x6F),
        _ => format!("0x{code:02X}"),
    })
}

/// Every key there is a name for, for a keyboard that is not drawn.
pub(super) fn every_key() -> impl Iterator<Item = String> {
    let named = KEYS.iter().chain(&["WheelUp", "WheelDown"]).map(|k| (*k).to_owned());
    named.chain((b'0'..=b'9').chain(b'A'..=b'Z').map(|c| char::from(c).to_string())).chain((1..=12).map(|n| format!("F{n}"))).chain((0..=9).map(|n| format!("Numpad{n}")))
}

/// A pad button's name as the file has it, from any the engine takes for it.
fn button_name(name: &str) -> Option<String> {
    let name = name.trim();
    let maker = [
        ("Cross", "A"), ("Circle", "B"), ("Square", "X"), ("Triangle", "Y"), ("L1", "LB"), ("R1", "RB"), ("L2", "LT"), ("R2", "RT"), ("L3", "LS"),
        ("R3", "RS"), ("Options", "Menu"), ("Create", "View"), ("Touchpad", "View"),
    ];
    maker
        .iter()
        .find(|(m, _)| m.eq_ignore_ascii_case(name))
        .map(|&(_, ours)| ours)
        .or_else(|| BUTTONS.iter().chain(&BACKS).copied().find(|b| b.eq_ignore_ascii_case(name)))
        .map(str::to_owned)
}

/// Whether two keys' names are one key to the game: the same, or the plain
/// Shift, Ctrl or Alt and the one of a side.
pub(super) fn same_key(a: &str, b: &str) -> bool {
    let sided = |x: &str, y: &str| ["Shift", "Ctrl", "Alt"].iter().any(|g| x == *g && y.len() == g.len() + 1 && y.ends_with(g));
    a == b || sided(a, b) || sided(b, a)
}

/// What presses each control of the pad in a seat.
pub(super) type Seat = BTreeMap<&'static str, Vec<String>>;

/// The keys of every action of a seat, by its place.
type Keys = BTreeMap<usize, Vec<String>>;

fn sorted(v: &[String]) -> Vec<String> {
    let mut v = v.to_vec();
    v.sort();
    v
}

fn owned(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|k| (*k).to_owned()).collect()
}

/// The file, as it is being changed.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Map {
    /// The actions whose inputs are not their default, by their place.
    changed: BTreeMap<usize, Vec<String>>,
    /// The lines there is no action for (written by hand), in their section.
    others: Vec<(usize, String)>,
    /// `[pad]`'s lines of a seat alone: the car's, the aircraft's.
    own: [Seat; 2],
    /// The sticks changed over, where a seat says so.
    sticks: [Option<bool>; 3],
    /// What presses each action, worked out of all that ([`Map::work_out`]).
    now: Vec<Vec<String>>,
}

impl Default for Map {
    fn default() -> Map {
        let mut map = Map { changed: BTreeMap::new(), others: Vec::new(), own: Default::default(), sticks: [None; 3], now: Vec::new() };
        map.work_out();
        map
    }
}

impl Map {
    /// `text` as the engine reads it: under a `[foot]` header the lines are
    /// the whole map on foot, without one the old table adds to them
    /// ([`Map::foot_of`]). What it does not understand is kept, as a comment.
    pub(super) fn read(text: &str) -> Map {
        let mut map = Map::default();
        let mut section = FOOT;
        let mut whole = false;
        let mut read: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for raw in text.trim_start_matches('\u{FEFF}').lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                // (Those kept as comments before stay.)
                if let Some(kept) = raw.trim().strip_prefix(KEPT) {
                    map.others.push((section, format!("{KEPT}{kept}")));
                }
                continue;
            }
            if line.starts_with('[') {
                let name = line.trim_matches(['[', ']']).trim().to_lowercase();
                section = match name.as_str() {
                    "car" | "carro" | "vehicle" => 1,
                    "aircraft" | "aeronave" => 2,
                    "pad" | "controle" => 3,
                    _ => FOOT,
                };
                whole |= matches!(name.as_str(), "foot" | "a pé" | "a pe");
                continue;
            }
            let mut keep = || map.others.push((section, format!("{KEPT}{line}")));
            let Some((control, inputs)) = line.split_once('=') else {
                keep();
                continue;
            };
            let (control, inputs) = (control.trim(), inputs.trim());
            // (The old stick mode's line, which the engine passes over.)
            if control.eq_ignore_ascii_case("Sensitivity") {
                continue;
            }
            let name = |i: &str| if section == 3 { button_name(i) } else { key_name(i) };
            let names: Option<Vec<String>> = if inputs.eq_ignore_ascii_case("none") { Some(Vec::new()) } else { inputs.split(',').map(name).collect() };
            if section == 3 {
                let (seat, control) = match control.split_once('.') {
                    Some((seat, c)) if seat.trim().eq_ignore_ascii_case("car") => (1, c.trim()),
                    Some((seat, c)) if seat.trim().eq_ignore_ascii_case("aircraft") => (2, c.trim()),
                    Some(_) => {
                        keep();
                        continue;
                    }
                    None => (FOOT, control),
                };
                if control.eq_ignore_ascii_case("Sticks") {
                    match inputs.to_ascii_lowercase().as_str() {
                        "swapped" => map.sticks[seat] = Some(true),
                        "normal" => map.sticks[seat] = (seat != FOOT).then_some(false),
                        _ => keep(),
                    }
                    continue;
                }
                let button = button_name(control).and_then(|b| BUTTONS.iter().copied().find(|x| *x == b));
                match (button, names) {
                    (Some(b), Some(names)) if seat == FOOT => {
                        if let Some(n) = act_named("pad", b) {
                            read.entry(n).or_default().extend(names);
                        }
                    }
                    (Some(b), Some(names)) => map.own[seat - 1].entry(b).or_default().extend(names),
                    _ => keep(),
                }
                continue;
            }
            let Some(names) = names else {
                keep();
                continue;
            };
            // (In a vehicle the file may say the pad's names, and lean for the stick.)
            let control = button_name(control).unwrap_or_else(|| control.to_owned());
            // (Leaning is the left stick, by either name.)
            let control = match (section, control.to_ascii_lowercase().as_str()) {
                (CAR, "moveup") => "LeanForward".to_owned(),
                (CAR, "movedown") => "LeanBack".to_owned(),
                (AIRCRAFT, "leanforward") => "MoveUp".to_owned(),
                (AIRCRAFT, "leanback") => "MoveDown".to_owned(),
                _ => control,
            };
            match act_named(SECTIONS[section], &control) {
                Some(n) => read.entry(n).or_default().extend(names),
                None => map.others.push((section, line.to_owned())),
            }
        }
        let with_line: BTreeSet<usize> = read.keys().copied().collect();
        let table = Map::old_keys(&read, &map.others, whole);
        for (n, inputs) in Map::foot_of(&read, &map.others, whole) {
            map.set(n, inputs);
        }
        for (n, inputs) in read {
            match act_at(n).section {
                "foot" => {}
                "pad" => map.set(n, inputs),
                _ => {
                    map.changed.insert(n, unique(inputs));
                }
            }
        }
        map.work_out();
        // (A button a line of [pad] names presses that alone: its own control, without a line, is left with none.)
        let named: BTreeSet<String> = acts().filter(|(n, a)| a.section == "pad" && map.changed.contains_key(n)).flat_map(|(n, _)| map.inputs(n)).collect();
        for (n, a) in acts().filter(|(n, a)| a.section == "pad" && !with_line.contains(n)) {
            if named.contains(a.control) {
                map.changed.insert(n, Vec::new());
            }
        }
        map.settle();
        map.old_in_vehicles(&table, &with_line);
        map
    }

    /// The keys the file's lines on foot name, those with no action here too.
    fn bound_on_foot(lines: &Keys, others: &[(usize, String)]) -> Vec<String> {
        let by_hand = others.iter().filter(|(s, l)| *s == FOOT && !l.starts_with(KEPT)).filter_map(|(_, l)| l.split_once('=')).flat_map(|(_, i)| i.split(',').filter_map(key_name));
        lines.iter().filter(|(n, _)| act_at(**n).section == "foot").flat_map(|(_, i)| i.iter().cloned()).chain(by_hand).collect()
    }

    /// The old table's keys that no button on foot has in the file, each with
    /// its button and whether it presses that on foot too (not one the file
    /// gives a stick's way or a trigger). To a whole map the table adds only
    /// Esc, while it has no line to pause.
    fn old_keys(lines: &Keys, others: &[(usize, String)], whole: bool) -> Vec<(&'static str, &'static str, bool)> {
        let bound = Map::bound_on_foot(lines, others);
        if bound.is_empty() {
            return Vec::new();
        }
        let is_button = |n: usize| {
            let a = act_at(n);
            a.section == "foot" && BUTTONS.contains(&a.control) && !matches!(a.control, "LT" | "RT")
        };
        let on_buttons: Vec<&String> = lines.iter().filter(|(n, _)| is_button(**n)).flat_map(|(_, i)| i).collect();
        let no_pause = act_named("foot", "Menu").and_then(|n| lines.get(&n)).is_none_or(|i| i.is_empty());
        OLD_TABLE
            .iter()
            .filter(|(k, to)| (!whole || (*to == "Menu" && no_pause)) && !on_buttons.iter().any(|b| same_key(b, k)))
            .map(|&(k, to)| (k, to, !bound.iter().any(|b| same_key(b, k))))
            .collect()
    }

    /// The old table in the vehicles, which the engine does not have as on
    /// foot: a seat with a section of its own has none of it
    /// (`mnk::seat_whole`: Esc alone, with nothing else to pause), and in an
    /// aircraft without one a key the file gives a stick's way on foot still
    /// presses the table's button (`mnk::pilot_pad`: an arrow that walks is
    /// the phone up there).
    fn old_in_vehicles(&mut self, table: &[(&'static str, &'static str, bool)], with_line: &BTreeSet<usize>) {
        if table.is_empty() {
            return;
        }
        for seat in [CAR, AIRCRAFT] {
            let own = with_line.iter().any(|n| act_at(*n).section == SEATS[seat]) || self.others.iter().any(|(s, l)| *s == seat && !l.starts_with(KEPT));
            let mut all = self.keys(seat);
            for &(key, to, on_foot) in table {
                let Some(n) = act_named(SEATS[seat], to) else { continue };
                let Some(keys) = all.get_mut(&n) else { continue };
                if own {
                    let only_pause = to == "Menu" && self.default_inputs(n).iter().all(|k| same_key(k, key));
                    if on_foot && !only_pause && !with_line.contains(&n) {
                        keys.retain(|k| !same_key(k, key));
                    }
                } else if seat == AIRCRAFT && !on_foot && !seat_keeps(seat, key) && !keys.iter().any(|k| same_key(k, key)) {
                    keys.push(key.to_owned());
                }
            }
            self.set_keys(seat, &all);
        }
    }

    /// What the file's lines on foot come to, with what the engine adds to
    /// them: to a whole map the sticks' own letters and, without a key to
    /// pause, Esc; to a file of before the sections its old table and the
    /// mouse's two triggers. No key on foot in the file: nothing, the defaults.
    fn foot_of(lines: &Keys, others: &[(usize, String)], whole: bool) -> Keys {
        let foot = || acts().filter(|(_, a)| a.section == "foot");
        let bound = Map::bound_on_foot(lines, others);
        if bound.is_empty() {
            return Keys::new();
        }
        let free = |k: &str| !bound.iter().any(|b| same_key(b, k));
        foot()
            .map(|(n, a)| {
                let said = lines.get(&n);
                let mut keys = said.cloned().unwrap_or_default();
                if a.control.starts_with("Move") || a.control.starts_with("Look") {
                    if said.is_none() {
                        keys.extend(a.default.iter().filter(|k| free(k)).map(|k| (*k).to_owned()));
                    }
                } else if whole {
                    if a.control == "Menu" && keys.is_empty() && free("Esc") {
                        keys.push("Esc".to_owned());
                    }
                } else {
                    let added: Vec<&str> = match a.control {
                        "RT" => vec!["Mouse1"],
                        "LT" => vec!["Mouse2"],
                        c => OLD_TABLE.iter().filter(|(k, to)| *to == c && free(k)).map(|(k, _)| *k).collect(),
                    };
                    for k in added {
                        // (Both sides are the plain one.)
                        let other = k.strip_prefix('R').filter(|g| matches!(*g, "Shift" | "Ctrl"));
                        match other.and_then(|g| keys.iter().position(|x| x.strip_prefix('L') == Some(g)).map(|at| (at, g))) {
                            Some((at, g)) => keys[at] = g.to_owned(),
                            None => keys.push(k.to_owned()),
                        }
                    }
                }
                (n, unique(keys))
            })
            .collect()
    }

    /// The file's text.
    pub(super) fn text(&self) -> String {
        let mut out = String::from(
            "# Teclas do FAVELA. Escrito pelo menu F10 (Meu controle); o motor rele sozinho.\r\n# FAVELA keys. Written by the F10 menu (My controls); the engine reads it again by itself.\r\n",
        );
        for (s, section) in SECTIONS.iter().enumerate() {
            let here: Vec<(usize, &Act)> = acts().filter(|(_, a)| a.section == *section).collect();
            let mut lines: Vec<String> = Vec::new();
            // (On foot every line, but the ones the engine has a rule of its
            // own for: the look's letters, and the triggers half way. In a
            // vehicle and on the pad what is not as it comes: `changed` has
            // also those that share a key with one, or the engine would take it.)
            for &(n, a) in &here {
                let always = s == FOOT && !a.default.is_empty() && !a.control.starts_with("Look");
                if always || self.changed.contains_key(&n) || s == 3 && self.shares_on_pad(n) {
                    lines.push(format!("{} = {}", a.control, said(&self.inputs(n))));
                }
            }
            if s == 3 {
                if self.sticks[FOOT] == Some(true) {
                    lines.push("Sticks = swapped".to_owned());
                }
                for seat in 1..SEATS.len() {
                    if let Some(swapped) = self.sticks[seat].filter(|w| *w != self.swapped(FOOT)) {
                        lines.push(format!("{}Sticks = {}", PREFIX[seat], if swapped { "swapped" } else { "normal" }));
                    }
                    lines.extend(self.own[seat - 1].iter().map(|(c, i)| format!("{}{c} = {}", PREFIX[seat], said(i))));
                }
            }
            lines.extend(self.others.iter().filter(|(at, _)| *at == s).map(|(_, l)| l.clone()));
            if !lines.is_empty() {
                out.push_str(&format!("\r\n[{section}]\r\n{}\r\n", lines.join("\r\n")));
            }
        }
        out
    }

    /// Whether a button of the pad's action `n`, not touched, is also on one changed.
    fn shares_on_pad(&self, n: usize) -> bool {
        let named: Vec<&String> = self.changed.iter().filter(|(c, _)| act_at(**c).section == "pad").flat_map(|(_, i)| i).collect();
        self.inputs(n).iter().any(|i| named.contains(&i))
    }

    /// What presses action `n`.
    pub(super) fn inputs(&self, n: usize) -> Vec<String> {
        self.now.get(n).cloned().unwrap_or_default()
    }

    /// What presses action `n` without a line of its own. On foot and on the
    /// pad the game's own; in a vehicle, as the engine has it: the seat's own
    /// keys, then those of the same button on foot, less what the seat keeps.
    pub(super) fn default_inputs(&self, n: usize) -> Vec<String> {
        let a = act_at(n);
        let seat = match a.section {
            "car" => CAR,
            "aircraft" => AIRCRAFT,
            _ => return owned(a.default),
        };
        let foot = |control: &str| act_named("foot", control);
        let way = |control: &str| foot(control).map(|n| self.now[n].clone()).unwrap_or_default();
        match (seat, a.control) {
            (CAR, "RT") => way("MoveUp"),
            (CAR, "LT") => way("MoveDown"),
            (CAR, c) if c.starts_with("Move") || c.starts_with("Look") => way(c),
            (_, c) if c.starts_with("Lean") || c.starts_with("Move") || matches!(c, "RT" | "LT") => owned(a.default),
            (_, c) => {
                let own = SEAT_OWN.iter().filter(|(s, to, _)| *s == seat && *to == c).flat_map(|(_, _, k)| owned(k));
                let from_foot = foot(c).map(|n| self.now[n].clone()).unwrap_or_default();
                unique(own.chain(from_foot.into_iter().filter(|k| !seat_keeps(seat, k))))
            }
        }
    }

    /// What presses every action now: the lines, and for a vehicle's without
    /// one its default less the keys its seat's lines name.
    fn work_out(&mut self) {
        self.now = acts().map(|(n, a)| self.changed.get(&n).cloned().unwrap_or_else(|| owned(a.default))).collect();
        for seat in [CAR, AIRCRAFT] {
            let named: Vec<String> = self.changed.iter().filter(|(n, _)| act_at(**n).section == SEATS[seat]).flat_map(|(_, i)| i.clone()).collect();
            for (n, a) in acts() {
                if a.section == SEATS[seat] && !self.changed.contains_key(&n) {
                    self.now[n] = self.default_inputs(n).into_iter().filter(|i| !named.iter().any(|x| same_key(x, i))).collect();
                }
            }
        }
    }

    /// After a change on foot: the vehicles' lines are again only those needed.
    fn settle(&mut self) {
        self.work_out();
        for seat in [CAR, AIRCRAFT] {
            if self.keys_changed(seat) {
                self.set_keys(seat, &self.keys(seat));
            }
        }
    }

    /// The keys of every action of `seat`.
    fn keys(&self, seat: usize) -> Keys {
        acts().filter(|(_, a)| a.section == SEATS[seat]).map(|(n, _)| (n, self.inputs(n))).collect()
    }

    /// The whole of a seat's keys put in place, with the lines it takes for
    /// the engine to come to the same.
    fn set_keys(&mut self, seat: usize, to: &Keys) {
        if seat == FOOT {
            for (&n, inputs) in to {
                self.set(n, inputs.iter().cloned());
            }
            self.settle();
            return;
        }
        let has = |list: &[String], key: &String| list.iter().any(|k| same_key(k, key));
        let mut own: BTreeSet<usize> = to.iter().filter(|(n, i)| i.iter().any(|k| !self.default_inputs(**n).contains(k))).map(|(n, _)| *n).collect();
        loop {
            let before = own.len();
            let named: Vec<String> = own.iter().flat_map(|n| to[n].clone()).collect();
            for (&n, inputs) in to {
                let left: Vec<String> = self.default_inputs(n).into_iter().filter(|k| !has(&named, k)).collect();
                if sorted(&left) != sorted(inputs) {
                    own.insert(n);
                }
            }
            if own.len() == before {
                break;
            }
        }
        self.changed.retain(|n, _| act_at(*n).section != SEATS[seat]);
        self.changed.extend(own.into_iter().map(|n| (n, unique(to[&n].iter().cloned()))));
        self.work_out();
    }

    /// (On foot and on the pad: [`Map::set_keys`] has the vehicles' rule.)
    fn set(&mut self, n: usize, inputs: impl IntoIterator<Item = String>) {
        let list = unique(inputs);
        if list == act_at(n).default {
            self.changed.remove(&n);
        } else {
            self.changed.insert(n, list);
        }
    }

    /// Everything as the game comes.
    pub(super) fn is_default(&self) -> bool {
        self.changed.is_empty() && self.others.iter().all(|(_, l)| l.starts_with(KEPT)) && self.own.iter().all(Seat::is_empty) && self.sticks.iter().all(Option::is_none)
    }

    // ---- the pad ----

    /// What presses each control in `seat`, as the engine works it out: the
    /// seat's lines over `[pad]`'s.
    pub(super) fn pad(&self, seat: usize) -> Seat {
        let mut all: Seat = BUTTONS.iter().map(|&b| (b, act_named("pad", b).map(|n| self.inputs(n)).unwrap_or_default())).collect();
        if seat == FOOT {
            return all;
        }
        let own = &self.own[seat - 1];
        let taken: Vec<&String> = own.values().flatten().collect();
        for (control, inputs) in &mut all {
            match own.get(control) {
                Some(said) => inputs.clone_from(said),
                None => inputs.retain(|i| !taken.contains(&i)),
            }
        }
        all
    }

    /// The whole map of a seat put in place. On foot it is `[pad]`'s own;
    /// the other seats keep the lines they have of their own.
    pub(super) fn set_pad(&mut self, seat: usize, to: &Seat) {
        if seat == FOOT {
            for (control, inputs) in to {
                if let Some(n) = act_named("pad", control) {
                    self.set(n, inputs.iter().cloned());
                }
            }
            self.work_out();
            // (Lines of a seat that now say the same as on foot are not needed.)
            for seat in 1..SEATS.len() {
                if !self.own[seat - 1].is_empty() {
                    let now = self.pad(seat);
                    self.set_pad(seat, &now);
                }
            }
            return;
        }
        let base = self.pad(FOOT);
        let mut own: BTreeSet<&'static str> = BUTTONS.iter().copied().filter(|c| sorted(&to[c]) != sorted(&base[c])).collect();
        // (A button on two controls of the seat, one of them as on foot: that
        // one is said too, or the seat's line would take it.)
        loop {
            let before = own.len();
            let taken: BTreeSet<&String> = own.iter().flat_map(|c| &to[c]).collect();
            own.extend(BUTTONS.iter().copied().filter(|c| to[c].iter().any(|i| taken.contains(i))));
            if own.len() == before {
                break;
            }
        }
        self.own[seat - 1] = own.into_iter().map(|c| (c, to[c].clone())).collect();
    }

    pub(super) fn swapped(&self, seat: usize) -> bool {
        self.sticks[seat].or(self.sticks[FOOT]).unwrap_or(false)
    }

    pub(super) fn swap_sticks(&mut self, seat: usize, on: bool) {
        self.sticks[seat] = Some(on);
        for s in 0..SEATS.len() {
            let without = s != FOOT && self.sticks[FOOT].unwrap_or(false);
            if self.sticks[s] == Some(without) {
                self.sticks[s] = None;
            }
        }
    }

    /// What `button` does in `seat`.
    pub(super) fn does(&self, seat: usize, button: &str) -> Vec<&'static str> {
        let map = self.pad(seat);
        BUTTONS.iter().copied().filter(|c| map[c].iter().any(|i| i == button)).collect()
    }

    /// What `button` does before the player changes it: on foot its own; in a
    /// vehicle, what it does on foot.
    fn default_of(&self, seat: usize, button: &str) -> Vec<&'static str> {
        if seat != FOOT { self.does(FOOT, button) } else { BUTTONS.iter().copied().filter(|b| *b == button).collect() }
    }

    pub(super) fn button_changed(&self, seat: usize, button: &str) -> bool {
        self.does(seat, button) != self.default_of(seat, button)
    }

    pub(super) fn button_back(&mut self, seat: usize, button: &str) {
        let now = self.pad(seat);
        let to = match self.default_of(seat, button).first() {
            Some(old) => assign(&now, button, old, !BACKS.contains(&button)),
            None => now.into_iter().map(|(c, i)| (c, i.into_iter().filter(|x| x != button).collect())).collect(),
        };
        self.set_pad(seat, &to);
    }

    pub(super) fn pad_changed(&self, seat: usize) -> bool {
        self.sticks[seat].is_some()
            || if seat == FOOT { acts().any(|(n, a)| a.section == "pad" && self.changed.contains_key(&n)) } else { !self.own[seat - 1].is_empty() }
    }

    /// One seat of the pad back: on foot to the game's buttons, in a vehicle
    /// to what they are on foot.
    pub(super) fn pad_back(&mut self, seat: usize) {
        if seat == FOOT {
            self.changed.retain(|n, _| act_at(*n).section != "pad");
            self.work_out();
        } else {
            self.own[seat - 1].clear();
        }
        self.sticks[seat] = None;
    }

    // ---- the keys ----

    /// The actions `key` does in `seat`.
    pub(super) fn key_does(&self, seat: usize, key: &str) -> Vec<usize> {
        acts().filter(|(n, a)| a.section == SEATS[seat] && self.inputs(*n).iter().any(|i| same_key(i, key))).map(|(n, _)| n).collect()
    }

    /// `key` does action `to` from now on. `swap`: that action's first key
    /// does what this one did; else the key is one more of the action's, and
    /// leaves those it had. The actions that would be left without a key come
    /// back (then nothing is changed).
    pub(super) fn assign_key(&mut self, key: &str, to: usize, swap: bool) -> Result<(), Vec<usize>> {
        let seat = SEATS.iter().position(|s| *s == act_at(to).section).unwrap_or(FOOT);
        let before: Vec<usize> = self.key_does(seat, key).into_iter().filter(|&n| n != to).collect();
        let had: Vec<String> = self.inputs(to).into_iter().filter(|i| !same_key(i, key)).collect();
        let given = had.first().filter(|_| swap && !before.is_empty()).cloned();
        let mut all = self.keys(seat);
        let mut lost = Vec::new();
        for n in before {
            let inputs: Vec<String> = self.inputs(n).into_iter().filter(|i| !same_key(i, key)).chain(given.clone()).collect();
            if inputs.is_empty() {
                lost.push(n);
            }
            all.insert(n, inputs);
        }
        if !lost.is_empty() {
            return Err(lost);
        }
        all.insert(to, std::iter::once(key.to_owned()).chain(had.into_iter().filter(|i| Some(i) != given.as_ref())).collect());
        self.set_keys(seat, &all);
        Ok(())
    }

    pub(super) fn key_changed(&self, seat: usize, key: &str) -> bool {
        let has = |list: Vec<String>| list.iter().any(|i| same_key(i, key));
        acts().filter(|(_, a)| a.section == SEATS[seat]).any(|(n, _)| has(self.inputs(n)) != has(self.default_inputs(n)))
    }

    /// Every action `key` has or had by default, back to its default.
    pub(super) fn key_back(&mut self, seat: usize, key: &str) {
        let mut all = self.keys(seat);
        for (n, inputs) in &mut all {
            let default = self.default_inputs(*n);
            if default.iter().chain(inputs.iter()).any(|i| same_key(i, key)) {
                *inputs = default;
            }
        }
        self.set_keys(seat, &all);
    }

    pub(super) fn keys_changed(&self, seat: usize) -> bool {
        self.changed.keys().any(|n| act_at(*n).section == SEATS[seat])
    }

    pub(super) fn keys_back(&mut self, seat: usize) {
        self.changed.retain(|n, _| act_at(*n).section != SEATS[seat]);
        self.others.retain(|(s, l)| *s != seat || l.starts_with(KEPT));
        self.settle();
    }

    /// The keys on more than one action of `seat`, other than those the
    /// game's own defaults put together, with those actions.
    pub(super) fn conflicts(&self, seat: usize) -> Vec<(String, Vec<usize>)> {
        let mut found: Vec<(String, Vec<usize>)> = Vec::new();
        for (n, _) in acts().filter(|(_, a)| a.section == SEATS[seat]) {
            for key in self.inputs(n) {
                let owners = self.key_does(seat, &key);
                let by_default = owners.iter().all(|&o| act_at(o).default.iter().any(|d| same_key(d, &key)));
                if owners.len() > 1 && !by_default && !found.iter().any(|(k, o)| *o == owners && same_key(k, &key)) {
                    found.push((key, owners));
                }
            }
        }
        found
    }

    // ---- the ready-made ones ----

    /// A ready-made map in the place of the pad's part, or of the keys'; the
    /// other part stays.
    pub(super) fn apply_ready(&mut self, pad: bool, name: &str) {
        if pad {
            for seat in 0..SEATS.len() {
                self.pad_back(seat);
            }
            self.others.retain(|(s, l)| *s != 3 || l.starts_with(KEPT));
            let swapped = |pairs: &[(&'static str, &'static str)]| -> Seat {
                BUTTONS
                    .iter()
                    .map(|&b| {
                        let from = pairs.iter().find_map(|&(x, y)| if x == b { Some(y) } else { (y == b).then_some(x) });
                        (b, vec![from.unwrap_or(b).to_owned()])
                    })
                    .collect()
            };
            match name {
                "canhoto" => {
                    self.set_pad(FOOT, &swapped(&[("LT", "RT"), ("LB", "RB"), ("LS", "RS")]));
                    self.swap_sticks(FOOT, true);
                }
                "tiro_cima" => {
                    self.set_pad(FOOT, &swapped(&[("LT", "LB"), ("RT", "RB")]));
                    // (The throttle and the brake stay on the triggers, which
                    // know how far they are pulled.)
                    for seat in 1..SEATS.len() {
                        self.set_pad(seat, &swapped(&[]));
                    }
                }
                _ => {}
            }
            return;
        }
        for seat in 0..SEATS.len() {
            self.keys_back(seat);
        }
        let lines: &[(&str, &str, &[&str])] = match name {
            "setas" => &[
                ("foot", "MoveUp", &["Up"]),
                ("foot", "MoveDown", &["Down"]),
                ("foot", "MoveLeft", &["Left"]),
                ("foot", "MoveRight", &["Right"]),
                ("foot", "DpadLeft", &["WheelUp"]),
                ("foot", "DpadRight", &["WheelDown"]),
                ("foot", "DpadUp", &["T"]),
                ("foot", "DpadDown", &["N"]),
                ("car", "RT", &["Up"]),
                ("car", "LT", &["Down"]),
                ("car", "MoveLeft", &["Left"]),
                ("car", "MoveRight", &["Right"]),
                ("car", "DpadLeft", &["Q", "WheelUp"]),
                ("aircraft", "MoveUp", &["Up", "Numpad8"]),
                ("aircraft", "MoveDown", &["Down", "Numpad5"]),
                ("aircraft", "MoveLeft", &["Left", "Numpad4"]),
                ("aircraft", "MoveRight", &["Right", "Numpad6"]),
            ],
            "uma_mao" => &[
                ("foot", "A", &["Space"]),
                ("foot", "B", &["Ctrl"]),
                ("foot", "X", &["R", "Mouse3"]),
                ("foot", "DpadLeft", &["WheelUp"]),
                ("foot", "DpadRight", &["WheelDown"]),
                ("foot", "DpadUp", &["T"]),
                ("foot", "DpadDown", &["G"]),
                ("foot", "View", &["V"]),
                ("foot", "Menu", &["Esc"]),
                // (Z: what Ctrl and Space do on foot, where the vehicle keeps those two for
                // itself. The launcher's `MapaDeTeclas` has the same lines.)
                ("car", "A", &["Space"]),
                ("car", "B", &["Z"]),
                ("car", "DpadLeft", &["Q", "WheelUp"]),
                ("aircraft", "A", &["Z"]),
                ("aircraft", "MoveUp", &["Shift"]),
                ("aircraft", "MoveDown", &["Ctrl"]),
                ("aircraft", "MoveLeft", &["Q"]),
                ("aircraft", "MoveRight", &["E"]),
            ],
            _ => &[],
        };
        for seat in 0..SEATS.len() {
            let mut all = self.keys(seat);
            let mine: Vec<(usize, Vec<String>)> =
                lines.iter().filter(|(s, _, _)| *s == SEATS[seat]).filter_map(|(s, control, keys)| Some((act_named(s, control)?, owned(keys)))).collect();
            // (A key it gives an action leaves the ones it had by default.)
            for inputs in all.values_mut() {
                inputs.retain(|i| !mine.iter().any(|(_, keys)| keys.iter().any(|k| same_key(k, i))));
            }
            all.extend(mine);
            self.set_keys(seat, &all);
        }
    }

    /// The ready-made map in use, by its place in [`ready`]; `None`: the player's own.
    pub(super) fn ready_now(&self, pad: bool) -> Option<usize> {
        let mine = self.part(pad);
        ready(pad).iter().position(|name| {
            let mut m = Map::default();
            m.apply_ready(pad, name);
            m.part(pad) == mine
        })
    }

    /// The pad's part, or the keys', in a form that compares.
    fn part(&self, pad: bool) -> Vec<(String, Vec<String>)> {
        if pad {
            (0..SEATS.len())
                .flat_map(|s| {
                    let sticks = (format!("{s} sticks {}", self.swapped(s)), Vec::new());
                    self.pad(s).into_iter().map(move |(c, i)| (format!("{s} {c}"), i)).chain([sticks])
                })
                .map(|(c, i)| (c, sorted(&i)))
                .collect()
        } else {
            acts().filter(|(_, a)| a.section != "pad").map(|(n, _)| (n.to_string(), sorted(&self.inputs(n)))).collect()
        }
    }
}

fn unique(inputs: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for i in inputs {
        if !list.contains(&i) {
            list.push(i);
        }
    }
    list
}

/// Before a line that was not understood: a comment, so that it is not lost.
const KEPT: &str = "#? ";

fn said(inputs: &[String]) -> String {
    if inputs.is_empty() { "none".to_owned() } else { inputs.join(", ") }
}

/// The ready-made maps' names, the default first.
pub(super) fn ready(pad: bool) -> [&'static str; 3] {
    if pad { ["padrao", "canhoto", "tiro_cima"] } else { ["padrao", "setas", "uma_mao"] }
}

/// `map` with `button` doing `control`. `swap`: what did it before does what
/// the button did, so that nothing is left without a button; else both do it,
/// and what the button did stays only on the others it had.
pub(super) fn assign(map: &Seat, button: &str, control: &str, swap: bool) -> Seat {
    let mut new = map.clone();
    let before: Vec<&'static str> = BUTTONS.iter().copied().filter(|c| map[c].iter().any(|i| i == button)).collect();
    if before == [control] {
        return new;
    }
    let who: Vec<String> = map.get(control).into_iter().flatten().filter(|i| *i != button).cloned().collect();
    // (A button that did nothing joins: nobody loses anything.)
    let joins = !swap || before.is_empty();
    for c in before.into_iter().filter(|c| *c != control) {
        let mut inputs: Vec<String> = map[c].iter().filter(|i| *i != button).cloned().collect();
        if !joins {
            inputs.extend(who.iter().filter(|w| !map[c].contains(w)).cloned());
        }
        new.insert(c, inputs);
    }
    if let Some(inputs) = new.get_mut(control) {
        *inputs = if joins { who.into_iter().chain([button.to_owned()]).collect() } else { vec![button.to_owned()] };
    }
    new
}

/// The first control that cannot be left without a button and is, from one
/// map to the other: on foot to confirm, go back and pause; in a vehicle to pause.
pub(super) fn lost_needed(seat: usize, before: &Seat, after: &Seat) -> Option<&'static str> {
    BUTTONS.iter().copied().find(|c| !before[c].is_empty() && after[c].is_empty() && (*c == "Menu" || seat == FOOT && NEEDED.contains(c)))
}

/// What a change may not leave without a button or a key, in any seat: what
/// was pressed by one before it and by none after. The pad or the keys, the
/// seat, and the control.
pub(super) fn lost_anywhere(before: &Map, after: &Map) -> Option<(bool, usize, &'static str)> {
    (0..SEATS.len()).find_map(|seat| {
        let on_pad = lost_needed(seat, &before.pad(seat), &after.pad(seat)).map(|c| (true, seat, c));
        let key = || {
            let here = NEEDED.iter().copied().filter(|c| *c == "Menu" || seat == FOOT);
            here.filter_map(|c| Some((act_named(SEATS[seat], c)?, c)))
                .find(|(n, _)| !before.inputs(*n).is_empty() && after.inputs(*n).is_empty())
                .map(|(_, c)| (false, seat, c))
        };
        on_pad.or_else(key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(section: &str, control: &str) -> usize {
        act_named(section, control).unwrap_or_else(|| panic!("{section} {control}"))
    }

    #[test]
    fn the_defaults_are_the_engine_s_and_are_written_and_read_back() {
        assert!(Map::read("").is_default());
        let text = Map::default().text();
        assert!(Map::read(&text).is_default(), "{text}");
        assert_eq!(mnk::parse_faults(&text), Vec::<String>::new());
        // Every default on foot is what the engine has without a file.
        assert!(mnk::same_as_default(&text), "{text}");
    }

    /// The launcher's files (its self-test leaves them in `mapas`): read here
    /// and written again they say the same, line by line, and a ready-made
    /// map of its is the same one of ours.
    #[test]
    fn the_launcher_s_files_are_the_same_map_here() {
        let Some(dir) = std::env::var_os("LARP_TEST_LAUNCHER_MAPS") else { return };
        let lines = |text: &str| -> Vec<String> {
            let mut l: Vec<String> = text.lines().map(str::trim).filter(|l| !l.is_empty() && (l.starts_with(KEPT) || !l.starts_with('#'))).map(str::to_owned).collect();
            l.sort();
            l
        };
        let mut seen = 0;
        for file in std::fs::read_dir(dir).unwrap().flatten() {
            let (name, text) = (file.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(file.path()).unwrap());
            let map = Map::read(&text);
            assert_eq!(lines(&map.text()), lines(&text), "{name}");
            assert_eq!(mnk::parse_faults(&text), Vec::<String>::new(), "{name}");
            for (pad, start) in [(true, "controle-"), (false, "teclas-")] {
                if let Some(ready_name) = name.strip_prefix(start).and_then(|n| n.strip_suffix(".ini")) {
                    assert_eq!(map.ready_now(pad).map(|n| ready(pad)[n]), Some(ready_name), "{name}");
                }
            }
            seen += 1;
        }
        assert!(seen >= 9, "{seen} files");
    }

    #[test]
    fn every_ready_made_map_is_read_by_the_engine_and_known_again() {
        for pad in [true, false] {
            for (at, name) in ready(pad).iter().enumerate() {
                let mut m = Map::default();
                m.apply_ready(pad, name);
                let text = m.text();
                assert_eq!(mnk::parse_faults(&text), Vec::<String>::new(), "{name}: {text}");
                assert_eq!(Map::read(&text).ready_now(pad), Some(at), "{name}: {text}");
                assert_eq!(Map::read(&text).text(), text, "{name}");
            }
        }
    }

    /// What the drawing says each button does is what the engine makes of the
    /// file, for every button given to every control, in every seat, both ways.
    #[test]
    fn every_exchange_does_in_the_engine_what_the_screen_says() {
        for seat in 0..SEATS.len() {
            for button in BUTTONS.iter().chain(&BACKS) {
                for control in BUTTONS {
                    for swap in [true, false] {
                        let mut m = Map::default();
                        let before = m.pad(seat);
                        let to = assign(&before, button, control, swap);
                        m.set_pad(seat, &to);
                        assert_eq!(m.pad(seat), to, "{seat} {button} {control} {swap}");
                        let text = m.text();
                        let back = Map::read(&text);
                        for (s, b, pressed) in mnk::pressed_by(&text) {
                            assert_eq!(back.does(s, b), m.does(s, b), "{text}");
                            assert_eq!(pressed, m.does(s, b), "seat {s}, {b}: {text}");
                        }
                        if swap {
                            assert_eq!(BUTTONS.iter().find(|c| to[*c].is_empty()), None, "nothing is left without a button");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_key_changes_over_joins_or_is_refused() {
        let mut m = Map::default();
        let (jump, cover) = (n("foot", "A"), n("foot", "RB"));
        m.assign_key("Q", jump, true).unwrap();
        assert_eq!((m.inputs(jump), m.inputs(cover)), (vec!["Q".to_owned(), "Enter".to_owned()], vec!["Space".to_owned()]));
        let mut m = Map::default();
        assert_eq!(m.assign_key("Q", jump, false), Err(vec![cover]), "cover would have no key");
        assert!(m.is_default());
        m.assign_key("T", jump, false).unwrap();
        assert_eq!(m.inputs(jump), ["T", "Space", "Enter"]);
        assert_eq!(m.inputs(n("foot", "DpadUp")), ["Up"]);
        assert!(m.key_changed(FOOT, "T") && m.conflicts(FOOT).is_empty());
        m.key_back(FOOT, "T");
        assert!(m.is_default());
    }

    #[test]
    fn either_shift_is_the_plain_one() {
        assert!(same_key("Shift", "LShift") && same_key("RCtrl", "Ctrl") && !same_key("LShift", "RShift") && !same_key("Alt", "Shift"));
        assert_eq!(Map::default().key_does(FOOT, "RShift"), [n("foot", "LS")]);
    }

    #[test]
    fn what_the_player_wrote_by_hand_is_not_lost() {
        let text = "[a pé]\r\nA = PageUp\r\nB = Backspace\r\nFoo = Q\r\n[carro]\r\nMenu = Num5\r\nMoveUp = H\r\nRT = Banana\r\n[controle]\r\nCross = R1\r\nSticks = maybe\r\n";
        let m = Map::read(text);
        assert_eq!(m.inputs(n("foot", "A")), ["PgUp"]);
        assert_eq!(m.does(FOOT, "RB"), ["A"]);
        let out = m.text();
        for kept in ["Foo = Q", "Menu = Numpad5", "LeanForward = H", "#? RT = Banana", "#? Sticks = maybe"] {
            assert!(out.contains(kept), "{kept}: {out}");
        }
        assert_eq!(Map::read(&out).text(), out, "written twice it is the same");
        // Nor by a ready-made map, or by all put back.
        let mut m = m;
        m.apply_ready(true, "canhoto");
        m.apply_ready(false, "padrao");
        assert!(m.text().contains("#? RT = Banana") && m.text().contains("#? Sticks = maybe"), "{}", m.text());
    }

    /// Every key there is, pressed in the engine itself with the text of
    /// `map`: in every seat it does what the screen says, no more and no less.
    fn keys_agree(map: &Map, text: &str) {
        for seat in 0..SEATS.len() {
            for key in every_key().filter(|k| key_name(k).is_some()) {
                // (Plain Shift, Ctrl and Alt are a name for either side.)
                let key = if matches!(key.as_str(), "Shift" | "Ctrl" | "Alt") { format!("L{key}") } else { key };
                let mut said: Vec<&str> = map.key_does(seat, &key).into_iter().map(|n| act_at(n).control).collect();
                said.sort_unstable();
                assert_eq!(mnk::pressed_by_key(text, seat, &key), said, "{key} in {}: {text}", SEATS[seat]);
            }
        }
    }

    #[test]
    fn every_key_does_in_the_engine_what_the_screen_says() {
        keys_agree(&Map::default(), "");
        keys_agree(&Map::default(), &Map::default().text());
        for name in ready(false) {
            let mut m = Map::default();
            m.apply_ready(false, name);
            keys_agree(&m, &m.text());
        }
        // Changed on foot, the vehicles follow; changed there too, both are kept.
        let mut m = Map::default();
        m.assign_key("H", n("foot", "MoveUp"), false).unwrap();
        m.assign_key("G", n("foot", "Menu"), false).unwrap();
        keys_agree(&m, &m.text());
        assert!(m.inputs(n("car", "RT")).contains(&"H".to_owned()) && m.inputs(n("car", "Menu")).contains(&"G".to_owned()));
        for (key, to, swap) in [("Space", "LS", true), ("V", "RB", true), ("N", "Y", false), ("LShift", "A", true)] {
            m.assign_key(&key_name(key).unwrap(), n("car", to), swap).unwrap();
            keys_agree(&m, &m.text());
            assert_eq!(Map::read(&m.text()), m, "{}", m.text());
        }
        m.assign_key("Esc", n("aircraft", "RB"), true).unwrap();
        m.assign_key("CapsLock", n("aircraft", "LS"), false).unwrap();
        m.assign_key("O", n("foot", "LS"), true).unwrap();
        keys_agree(&m, &m.text());
        m.keys_back(1);
        keys_agree(&m, &m.text());
        assert!(!m.text().contains("[car]"));
    }

    #[test]
    fn files_written_by_hand_are_read_as_the_engine_does() {
        for text in [
            "RT = X\n",
            "A = J\nB = LShift\nMoveUp = Up\n",
            "RT = Esc\n",
            "RT = F\nMenu = P\n[aircraft]\nX = Left\n",
            "A = J\nMoveUp = Up\n[car]\nLS = O\n",
            "[foot]\nA = Space\nRT = Esc\n",
            "Menu = none\nX = Esc\n",
            "[foot]\nA = Space\nRT = Mouse1\nLT = Mouse2\nY = I\n",
            "[foot]\nMoveUp = none\nMenu = none\nA = W\n",
            "[car]\nLS = Space\n",
            "[car]\nMenu = none\nLeanForward = Esc\n[aircraft]\nX = Left\nB = Right\nRB = Ctrl\n",
            "[foot]\nA = Space\nMenu = P\nMoveUp = R\n[vehicle]\nMenu = T\nMoveDown = Num1\n",
        ] {
            let map = Map::read(text);
            keys_agree(&map, text);
            assert_eq!(Map::read(&map.text()), map, "{text}");
            keys_agree(&map, &map.text());
        }
    }

    #[test]
    fn a_vehicle_is_never_left_without_the_pause() {
        let before = Map::default();
        // On a vehicle's own key: refused by itself.
        let mut m = Map::default();
        m.assign_key("P", n("car", "A"), false).unwrap();
        assert_eq!(m.assign_key("Esc", n("car", "A"), false), Err(vec![n("car", "Menu")]));
        // By a change on foot: the pause there on a key the car has given away.
        let mut m = Map::default();
        m.assign_key("G", n("car", "RB"), false).unwrap();
        let was = m.clone();
        let mut keys = m.keys(FOOT);
        keys.insert(n("foot", "Menu"), vec!["G".to_owned()]);
        m.set_keys(FOOT, &keys);
        assert_eq!(lost_anywhere(&was, &m), Some((false, 1, "Menu")));
        // On the pad: a button of the car's own, taken from it by one on foot.
        let mut m = Map::default();
        m.set_pad(1, &assign(&m.pad(1), "X", "A", true));
        let was = m.clone();
        m.changed.insert(n("pad", "Menu"), vec!["X".to_owned()]);
        m.changed.insert(n("pad", "X"), vec!["Menu".to_owned()]);
        m.work_out();
        assert_eq!(lost_anywhere(&was, &m), Some((true, 1, "Menu")));
        assert_eq!(lost_anywhere(&before, &Map::default()), None);
    }

    #[test]
    fn the_first_file_says_nothing_the_player_did_not() {
        let mut m = Map::default();
        m.set_pad(FOOT, &assign(&m.pad(FOOT), "A", "B", true));
        assert!(!m.text().contains("Look") && !m.text().contains("Half") && !m.text().contains("[car]"), "{}", m.text());
    }

    #[test]
    fn the_needed_ones_keep_a_button() {
        let before = Map::default().pad(FOOT);
        assert_eq!(lost_needed(FOOT, &before, &assign(&before, "Menu", "X", false)), Some("Menu"));
        assert_eq!(lost_needed(FOOT, &before, &assign(&before, "Menu", "X", true)), None);
        assert_eq!(lost_needed(1, &before, &assign(&before, "A", "X", false)), None, "in a car A may go");
        assert_eq!(lost_needed(1, &before, &assign(&before, "Menu", "X", false)), Some("Menu"));
    }

    #[test]
    fn a_seat_s_button_and_sticks_go_back() {
        let mut m = Map::default();
        let to = assign(&m.pad(1), "A", "RB", true);
        m.set_pad(1, &to);
        m.swap_sticks(1, true);
        assert!(m.button_changed(1, "A") && m.button_changed(1, "RB") && !m.button_changed(FOOT, "A") && m.pad_changed(1));
        m.button_back(1, "A");
        assert!(!m.button_changed(1, "A") && !m.button_changed(1, "RB"));
        m.pad_back(1);
        assert!(m.is_default());
        m.swap_sticks(FOOT, true);
        assert!(m.swapped(2));
        m.swap_sticks(2, false);
        assert!(!m.swapped(2) && m.swapped(FOOT) && m.text().contains("Aircraft.Sticks = normal"));
    }
}
