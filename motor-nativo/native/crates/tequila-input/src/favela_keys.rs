//! The launcher's `bindings.ini`: the parts `[foot]`, `[car]`, `[aircraft]` and `[pad]`, as FAVELA's other engine reads it (its `gameinput/mnk.rs`, from
//! which the pad's part is taken over; GPL-3.0-or-later).
//!
//! - `[foot]` is this engine's own file: a line for each button of a pad. Keys it has other names for are told by [`native`].
//! - Of `[car]` and `[aircraft]` what this engine has a line of its own for: the handbrake, the horn and the aim in a car, and an aircraft's yaw, pitch
//!   and roll. The rest of a seat ([`OTHERS`]) this engine has one key for, on foot and there: with a line of the seat's the player's key stands in for
//!   that one while in the seat ([`in_seat`]). What has no key on foot either ([`EXTRAS`]: leaning, looking, A and LS in an aircraft) is put on the
//!   pad itself ([`Over`]). The wheel counts as a key. (A line by this engine's own name, `Handbrake`, counts in any part.)
//! - `[pad]`: what presses a button of the game on the player's own pad, on foot or (`Car.A = B`, `Aircraft.A = B`) in one seat, `Sticks = swapped`,
//!   and `LP1`, `RP1`, `LP2`, `RP2` for the buttons on the back. It holds with the keys off, too, and is read again when the file changes.
//!
//! A file without these parts is read as before, and so are the keys of one that has the pad's part alone (this engine's own, once the menu has changed
//! a button: `favela_mapa`).
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use crate::keys::Keys;
use crate::mnk::{CONTROLS, key, key_held, key_sides, vk_name};
use crate::pad::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADDLE_L1, PADDLE_L2, PADDLE_R1, PADDLE_R2, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW,
    X, Y,
};
use crate::vehicle::Seat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Foot,
    Car,
    Aircraft,
    Pad,
}

/// The part a header names; `None`: a header of another file's, whose lines are as without it.
fn part(line: &str) -> Option<Part> {
    Some(match line.trim().trim_matches(['[', ']']).trim().to_lowercase().as_str() {
        "foot" | "a pé" | "a pe" => Part::Foot,
        "car" | "carro" | "vehicle" => Part::Car,
        "aircraft" | "aeronave" => Part::Aircraft,
        "pad" | "controle" => Part::Pad,
        _ => return None,
    })
}

fn header(line: &str) -> Option<Part> {
    let line = line.split('#').next().unwrap_or("").trim();
    if line.starts_with('[') { part(line) } else { None }
}

/// What a seat's control is by this engine's own name, and its keys if the file has no line for either.
const SEATS: [(Part, &[&str], &str, &str); 9] = [
    (Part::Car, &["A", "Cross"], "Handbrake", "Space"),
    (Part::Car, &["LS", "L3"], "Horn", "E"),
    (Part::Car, &["LB", "L1"], "VehicleAim", "Mouse2"),
    (Part::Aircraft, &["X", "Square"], "AircraftYawLeft", "A"),
    (Part::Aircraft, &["B", "Circle"], "AircraftYawRight", "D"),
    (Part::Aircraft, &["MoveUp", "LeanForward"], "AircraftPitchForward", "Num8, Shift"),
    (Part::Aircraft, &["MoveDown", "LeanBack"], "AircraftPitchBack", "Num5, Ctrl"),
    (Part::Aircraft, &["MoveLeft"], "AircraftRollLeft", "Num4"),
    (Part::Aircraft, &["MoveRight"], "AircraftRollRight", "Num6"),
];

/// Settings a line of has numbers or words behind it, and no keys.
const NO_KEYS: [&str; 16] = [
    "Enabled", "Sensitivity", "AimSensitivity", "MouseSensitivity", "NativeAim", "MenuMouse", "SprintMode", "InvertY", "WalkScale", "Prompts",
    "AutoPadLayout", "KeyboardDriving", "GasRiseMs", "GasFallMs", "VehicleAutoCenter", "NativeActions",
];
/// F6, F9, F10 and F12 are the layer's own: the launcher gives them to nothing.
const RESERVED: [u8; 4] = [0x75, 0x78, 0x79, 0x7B];

/// The key of a name of the launcher's that has another here, or none.
fn others(name: &str) -> Option<u8> {
    Some(match name.trim().to_uppercase().as_str() {
        "Ç" | "CEDILHA" | "CEDILLA" | "OEM_1" => 0xBA,
        "-" => 0xBD,
        "." => 0xBE,
        ";" => 0xBF, // (ABNT2's.)
        "=" => 0xBB,
        "'" => 0xC0,
        "ALTGR" => 0xA5,
        "MULTIPLY" | "NUMPADSTAR" => 0x6A,
        "ADD" | "NUMPADPLUS" => 0x6B,
        "SUBTRACT" | "NUMPADMINUS" => 0x6D,
        "DECIMAL" | "NUMPADDOT" => 0x6E,
        "DIVIDE" | "NUMPADSLASH" => 0x6F,
        "ACUTE" | "AGUDO" => 0xDB,
        "TIL" | "TILDE" => 0xDE,
        "ABNT_C1" => 0xC1,
        "ABNT_C2" => 0xC2,
        _ => return None,
    })
}

/// A list of keys by this engine's names. One nobody knows stays as it is, to be said.
fn keys(list: &str) -> String {
    let named = |name: &str| match others(name).or_else(|| key(name)) {
        Some(vk) if RESERVED.contains(&vk) => None,
        Some(vk) => Some(vk_name(vk)),
        None => Some(name.trim().to_owned()),
    };
    let known: Vec<String> = list.split(',').filter_map(named).collect();
    if known.is_empty() { "none".to_owned() } else { known.join(", ") }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Whether this engine has a line of that name.
fn is_ours(name: &str) -> bool {
    same(name, "WheelWeaponSwitch") || NO_KEYS.iter().any(|n| same(n, name)) || CONTROLS.iter().any(|c| same(c.key, name) || c.aliases.iter().any(|a| same(a, name)))
}

pub(crate) fn split(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split('#').next()?.split_once('=')?;
    Some((name.trim(), value.trim()))
}

/// The launcher's file as this engine's own; any other as it is. (A line keeps its number.)
pub(crate) fn native(file: &str) -> Cow<'_, str> {
    if !file.lines().any(|line| header(line).is_some()) {
        return Cow::Borrowed(file);
    }
    if !file.trim_start_matches('\u{FEFF}').lines().any(|line| matches!(header(line), Some(Part::Foot | Part::Car | Part::Aircraft))) {
        // (This engine's own file with the pad's part put to it: its keys are what they were.)
        let mut pads = false;
        let kept = file.trim_start_matches('\u{FEFF}').lines().map(|line| {
            if line.trim_start().starts_with('[') {
                pads = header(line) == Some(Part::Pad);
            }
            if pads { "" } else { line }
        });
        return Cow::Owned(kept.chain([""]).collect::<Vec<_>>().join("\n"));
    }
    let mut now = Part::Foot;
    let mut out: Vec<String> = Vec::new();
    let mut seats: [Option<String>; SEATS.len()] = Default::default();
    let mut said = Vec::new();
    let buttons = names_buttons(file);
    for line in file.trim_start_matches('\u{FEFF}').lines() {
        if let Some(part) = header(line) {
            now = part;
            out.push(String::new());
            continue;
        }
        let kept = split(line).and_then(|(name, value)| {
            let seat = SEATS.iter().position(|(part, names, ..)| *part == now && names.iter().any(|n| same(n, name)));
            if let Some(i) = seat {
                let keys = keys(value);
                match &mut seats[i] {
                    Some(all) => *all = format!("{all}, {keys}"),
                    none => *none = Some(keys),
                }
                return None;
            }
            // (The half presses of a trigger are read by [`half_keys`].)
            let ours = is_ours(name) && (now == Part::Foot || !on_a_pad_or_stick(name)) && now != Part::Pad;
            if !ours || buttons && same(name, "AutoPadLayout") {
                return None;
            }
            said.push(name.to_owned());
            let settings = same(name, "WheelWeaponSwitch") || NO_KEYS.iter().any(|n| same(n, name));
            Some(format!("{name} = {}", if settings { value.to_owned() } else { keys(value) }))
        });
        out.push(kept.unwrap_or_default());
    }
    // (A seat's own line counts before one by this engine's name.)
    for (i, (_, _, name, usual)) in SEATS.iter().enumerate() {
        match seats[i].take() {
            Some(keys) => {
                for line in &mut out {
                    if split(line).is_some_and(|(of, _)| is_name(name, of)) {
                        line.clear();
                    }
                }
                out.push(format!("{name} = {keys}"));
            }
            None if !said.iter().any(|of| is_name(name, of)) => out.push(format!("{name} = {usual}")),
            None => {}
        }
    }
    // The lines are the buttons of the pad themselves.
    if !said.iter().any(|name| same(name, "AutoPadLayout")) {
        out.push("AutoPadLayout = 0".to_owned());
    }
    out.push(String::new());
    Cow::Owned(out.join("\n"))
}

/// Whether the keys on foot are plainly the launcher's own, whatever an `AutoPadLayout` says that this engine wrote before (the launcher keeps it): A jumps
/// there, by the space bar in every map it has. Taken for this engine's, whose A runs, the space bar would run and Shift crouch.
fn names_buttons(file: &str) -> bool {
    let mut foot = true;
    file.trim_start_matches('\u{FEFF}').lines().any(|line| {
        if let Some(part) = header(line) {
            foot = part == Part::Foot;
        }
        foot && split(line).is_some_and(|(name, value)| same(name, "A") && value.split(',').any(|key| same(key.trim(), "Space")))
    })
}

/// Whether `of` is `name` or another name of it.
fn is_name(name: &str, of: &str) -> bool {
    same(name, of) || CONTROLS.iter().any(|c| same(c.key, name) && c.aliases.iter().any(|a| same(a, of)))
}

/// Whether a name is a button's or a way of a stick's, which mean the seat's own in a seat's part.
fn on_a_pad_or_stick(name: &str) -> bool {
    button(name).is_some() || ["LT", "RT"].iter().any(|n| same(n, name)) || ["Move", "Look"].iter().any(|n| name.get(..4).is_some_and(|s| same(s, n)))
}

/// For a change of one line from a panel of ours: the part of the file it belongs in (`before`, `here`, `after`), and the name it has there. In a file with
/// parts that is the seat's line if it has one, else what is on foot.
pub(crate) fn place<'a>(file: &'a str, name: &'a str) -> Option<([&'a str; 3], &'a str)> {
    let mut parts: Vec<(Part, usize)> = Vec::new();
    let mut at = 0;
    for line in file.split_inclusive('\n') {
        if let Some(part) = header(line) {
            parts.push((part, at));
        }
        at += line.len();
    }
    if parts.is_empty() {
        return None;
    }
    let end_of = |i: usize| parts.get(i + 1).map_or(file.len(), |p| p.1);
    let cut = |from: usize, to: usize, name: &'a str| Some(([&file[..from], &file[from..to], &file[to..]], name));
    if let Some((part, names, ..)) = SEATS.iter().find(|s| is_name(s.2, name)) {
        for (i, _) in parts.iter().enumerate().filter(|(_, p)| p.0 == *part) {
            let here = &file[parts[i].1..end_of(i)];
            if let Some((of, _)) = here.lines().filter_map(split).find(|(of, _)| names.iter().any(|n| same(n, of))) {
                return cut(parts[i].1, end_of(i), of);
            }
        }
    }
    // (What stands before any header is on foot, too.)
    let foot = parts.iter().position(|p| p.0 == Part::Foot);
    match foot {
        Some(i) => cut(parts[i].1, end_of(i), name),
        None => cut(0, parts[0].1, name),
    }
}

// ---- The pad -------------------------------------------------------------------------------------------------------------------------------

/// The triggers, as buttons no pad has.
const LT: u32 = 0x4000_0000;
const RT: u32 = 0x8000_0000;
const TRIGGERS: u32 = LT | RT;
pub(crate) const BACK: [(&str, u32); 4] = [("LP1", PADDLE_L1), ("RP1", PADDLE_R1), ("LP2", PADDLE_L2), ("RP2", PADDLE_R2)];
const PADDLES: u32 = PADDLE_L1 | PADDLE_R1 | PADDLE_L2 | PADDLE_R2;

pub(crate) fn button(name: &str) -> Option<u32> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "a" | "cross" => A,
        "b" | "circle" => B,
        "x" | "square" => X,
        "y" | "triangle" => Y,
        "lb" | "l1" => LEFT_SHOULDER,
        "rb" | "r1" => RIGHT_SHOULDER,
        "ls" | "l3" => LEFT_STICK,
        "rs" | "r3" => RIGHT_STICK,
        "menu" | "options" => MENU,
        "view" | "create" | "touchpad" => VIEW,
        "dpadup" => UP,
        "dpaddown" => DOWN,
        "dpadleft" => LEFT,
        "dpadright" => RIGHT,
        _ => return None,
    })
}

pub(crate) fn control(name: &str) -> Option<u32> {
    button(name).or_else(|| match name.trim().to_ascii_lowercase().as_str() {
        "lt" | "l2" => Some(LT),
        "rt" | "r2" => Some(RT),
        _ => None,
    })
}

/// One seat's: each control of the game with what presses it on the pad, and whether the sticks change places.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Map {
    pub(crate) controls: Vec<(u32, u32)>,
    pub(crate) swapped: Option<bool>,
}

impl Map {
    fn is_empty(&self) -> bool {
        self.controls.is_empty() && self.swapped.is_none()
    }

    /// A second line of a control adds to it.
    fn put(&mut self, control: u32, from: u32) {
        match self.controls.iter_mut().find(|(of, _)| *of == control) {
            Some((_, all)) => *all |= from,
            None => self.controls.push((control, from)),
        }
    }

    /// `own` over this one: a control it names is pressed by what it says alone, and those buttons press nothing else in that seat.
    pub(crate) fn with(&self, own: Map) -> Map {
        let taken = own.controls.iter().fold(0, |all, (_, from)| all | from);
        let rest = self.controls.iter().filter(|(to, _)| !own.controls.iter().any(|(of, _)| of == to));
        let mut controls: Vec<(u32, u32)> = rest.map(|&(to, from)| (to, from & !taken)).collect();
        // (One left as it is that a line of the seat's takes is pressed by nothing.)
        controls.extend(own.controls);
        Map { controls, swapped: own.swapped.or(self.swapped) }
    }

    /// What presses a control of the game.
    pub(crate) fn pressed_by(&self, to: u32) -> u32 {
        match self.controls.iter().find(|(of, _)| *of == to) {
            Some((_, from)) => *from,
            None if self.controls.iter().any(|(_, from)| from & to != 0) => 0,
            None => to,
        }
    }

    fn of(&self, pad: PadState) -> PadState {
        /// A trigger pressed this far presses a button.
        const PRESSED: f32 = 0.5;
        let pad = if self.swapped == Some(true) {
            PadState { left_x: pad.right_x, left_y: pad.right_y, right_x: pad.left_x, right_y: pad.left_y, ..pad }
        } else {
            pad
        };
        if self.controls.is_empty() {
            return PadState { buttons: pad.buttons & !PADDLES, ..pad };
        }
        let taken = self.controls.iter().fold(0, |all, (_, from)| all | from);
        let value = |of: u32| match of {
            LT => pad.left_trigger,
            RT => pad.right_trigger,
            _ => f32::from(u8::from(pad.buttons & of != 0)),
        };
        let bits = |set: u32| (0..32).map(|i| 1 << i).filter(move |bit| set & bit != 0);
        let now = |to: u32| match self.controls.iter().find(|(of, _)| *of == to) {
            Some((_, from)) => bits(*from).map(value).fold(0.0, f32::max),
            None if taken & to != 0 => 0.0,
            None => value(to),
        };
        PadState { buttons: bits(GAMES).filter(|&bit| now(bit) >= PRESSED).fold(pad.buttons & !(GAMES | PADDLES), |all, bit| all | bit), left_trigger: now(LT), right_trigger: now(RT), ..pad }
    }
}

/// The buttons the game knows.
const GAMES: u32 = A | B | X | Y | UP | DOWN | LEFT | RIGHT | LEFT_SHOULDER | RIGHT_SHOULDER | LEFT_STICK | RIGHT_STICK | MENU | VIEW;

#[derive(Clone, Debug, Default, PartialEq)]
struct Maps {
    all: Map,
    car: Option<Map>,
    aircraft: Option<Map>,
}

impl Maps {
    fn is_empty(&self) -> bool {
        self.all.is_empty() && self.car.is_none() && self.aircraft.is_none()
    }

    fn at(&self, seat: Seat) -> &Map {
        match seat {
            Seat::Driver | Seat::BoatDriver => self.car.as_ref(),
            Seat::AircraftPilot => self.aircraft.as_ref(),
            Seat::None | Seat::Passenger => None,
        }
        .unwrap_or(&self.all)
    }
}

/// Whether a line begins the pad's part (`Some(true)`) or another one.
pub(crate) fn begins_the_pads(line: &str) -> Option<bool> {
    line.trim_start().starts_with('[').then(|| header(line) == Some(Part::Pad))
}

/// What one line of the pad's part says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadLine {
    /// In a seat (0: on foot and everywhere, 1: in a car, 2: in an aircraft) a control is pressed by these.
    Button(usize, u32, u32),
    /// There the sticks change places.
    Sticks(usize, bool),
}

/// A line of the pad's part with something in it; none: it is not understood.
pub(crate) fn pad_line((name, value): (&str, &str)) -> Option<PadLine> {
    let (seat, name) = match name.split_once('.') {
        None => (0, name),
        Some((seat, name)) if same(seat.trim(), "car") => (1, name.trim()),
        Some((seat, name)) if same(seat.trim(), "aircraft") => (2, name.trim()),
        Some(_) => return None,
    };
    if same(name, "Sticks") {
        return match value.to_ascii_lowercase().as_str() {
            "swapped" => Some(PadLine::Sticks(seat, true)),
            "normal" => Some(PadLine::Sticks(seat, false)),
            _ => None,
        };
    }
    let press = |name: &str| BACK.iter().find(|(of, _)| same(of, name.trim())).map(|b| b.1).or_else(|| control(name));
    let from = if same(value, "none") { Some(0) } else { value.split(',').map(press).try_fold(0, |all, bit| Some(all | bit?)) };
    Some(PadLine::Button(seat, control(name)?, from?))
}

/// The lines of the pad's part: on foot, in a car and in an aircraft, each as it is written, and those that are not understood.
pub(crate) fn pad_lines(file: &str) -> ([Map; 3], Vec<String>) {
    let mut seats: [Map; 3] = Default::default();
    let mut wrong = Vec::new();
    let mut here = false;
    for (i, line) in file.trim_start_matches('\u{FEFF}').lines().enumerate() {
        if let Some(pads) = begins_the_pads(line) {
            here = pads;
            continue;
        }
        let Some(said) = split(line).filter(|_| here) else { continue };
        match pad_line(said) {
            Some(PadLine::Button(seat, to, from)) => seats[seat].put(to, from),
            Some(PadLine::Sticks(seat, swapped)) => seats[seat].swapped = Some(swapped),
            None => wrong.push(format!("line {}: {line}", i + 1)),
        }
    }
    (seats, wrong)
}

/// What the file says of the pad, and the lines that are not understood.
fn maps(file: &str) -> (Maps, Vec<String>) {
    let ([all, car, aircraft], wrong) = pad_lines(file);
    let seat = |own: Map| (!own.is_empty()).then(|| all.with(own));
    let (car, aircraft) = (seat(car), seat(aircraft));
    (Maps { all, car, aircraft }, wrong)
}

static MAPS: RwLock<Option<Maps>> = RwLock::new(None);
/// Whether there is anything in it: without, nobody asks.
static ANY: AtomicBool = AtomicBool::new(false);

/// What a line of a seat's stands for by this engine's own controls: the gas and the brake are the ways forward and back, the shot is the right trigger.
const OTHERS: [(&[&str], &str); 16] = [
    (&["RT", "R2"], "MoveUp"),
    (&["LT", "L2"], "MoveDown"),
    (&["MoveLeft"], "MoveLeft"),
    (&["MoveRight"], "MoveRight"),
    (&["RB", "R1"], "RT"),
    (&["LB", "L1"], "LT"),
    (&["X", "Square"], "X"),
    (&["B", "Circle"], "B"),
    (&["Y", "Triangle"], "Y"),
    (&["RS", "R3"], "RS"),
    (&["Menu", "Options"], "Menu"),
    (&["View", "Create", "Touchpad"], "View"),
    (&["DpadUp"], "DpadUp"),
    (&["DpadDown"], "DpadDown"),
    (&["DpadLeft"], "DpadLeft"),
    (&["DpadRight"], "DpadRight"),
];

/// Of one seat: this engine's control, and the player's keys for it there.
type SeatKeys = Vec<(&'static str, Vec<u8>)>;

/// What this engine has no key for in a seat, by the seat's names; it goes on the pad itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    LeanForward,
    LeanBack,
    LookLeft,
    LookRight,
    LookUp,
    LookDown,
    Button(u32),
}

const EXTRAS: [(&[Part], &[&str], Extra); 8] = [
    (&[Part::Car], &["LeanForward", "MoveUp"], Extra::LeanForward),
    (&[Part::Car], &["LeanBack", "MoveDown"], Extra::LeanBack),
    (&[Part::Car, Part::Aircraft], &["LookLeft"], Extra::LookLeft),
    (&[Part::Car, Part::Aircraft], &["LookRight"], Extra::LookRight),
    (&[Part::Car, Part::Aircraft], &["LookUp"], Extra::LookUp),
    (&[Part::Car, Part::Aircraft], &["LookDown"], Extra::LookDown),
    (&[Part::Aircraft], &["A", "Cross"], Extra::Button(A)),
    (&[Part::Aircraft], &["LS", "L3"], Extra::Button(LEFT_STICK)),
];

impl Extra {
    /// The keys that did it before the player gave it others.
    fn usual(self, usual: impl Fn(&str) -> Option<u8>) -> Option<u8> {
        match self {
            Extra::LeanForward => Some(0x10),
            Extra::LeanBack => Some(0x11),
            Extra::LookLeft => usual("LookLeft"),
            Extra::LookRight => usual("LookRight"),
            Extra::LookUp => usual("LookUp"),
            Extra::LookDown => usual("LookDown"),
            Extra::Button(_) => None,
        }
    }
}

/// All a seat's part says that is not in [`SEATS`].
#[derive(Clone, Debug, Default, PartialEq)]
struct Own {
    keys: SeatKeys,
    extras: Vec<(Extra, Vec<u8>)>,
    /// The keys some other line of the part names: those of an extra are nobody else's only without one.
    named: Vec<u8>,
}

impl Own {
    fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.extras.is_empty()
    }
}

/// What a seat's own keys put on the pad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Over {
    /// The buttons the seat has keys of its own for, and those of them that are down.
    own: u32,
    down: u32,
    lean: f32,
    look: [f32; 2],
}

impl Over {
    /// `wheel`: the weapons' or the radio's wheel is open, which leaning is left out of. `focus`: the key for both sticks at once is down.
    pub(crate) fn on(self, pad: PadState, wheel: bool, focus: bool) -> PadState {
        if self == Self::default() {
            return pad;
        }
        let own = if focus { self.own & !LEFT_STICK } else { self.own };
        let lean = if wheel { 0.0 } else { self.lean };
        PadState {
            buttons: pad.buttons & !own | self.down,
            left_y: (pad.left_y + lean).clamp(-1.0, 1.0),
            right_x: (pad.right_x + self.look[0]).clamp(-1.0, 1.0),
            right_y: (pad.right_y + self.look[1]).clamp(-1.0, 1.0),
            ..pad
        }
    }
}

/// The keys that pull a trigger half way, on foot (`LTHalf`, `RTHalf`): the left one's, then the right one's.
fn half_keys(file: &str) -> [Vec<u8>; 2] {
    let mut all: [Vec<u8>; 2] = Default::default();
    let mut foot = true;
    for line in file.trim_start_matches('\u{FEFF}').lines() {
        if line.trim_start().starts_with('[') {
            foot = header(line).is_none_or(|part| part == Part::Foot);
            continue;
        }
        let Some((name, value)) = split(line).filter(|_| foot) else { continue };
        if let Some(side) = ["LTHalf", "RTHalf"].iter().position(|n| same(n, name)) {
            all[side].extend(keys(value).split(',').filter_map(key));
        }
    }
    all
}

static HALVES: RwLock<[Vec<u8>; 2]> = RwLock::new([Vec::new(), Vec::new()]);
static ANY_HALF: AtomicBool = AtomicBool::new(false);

/// The pad with the triggers half way that a key holds there; one pulled further stays. `route`: what the player's layout makes of a trigger (bits 14 and
/// 15): a button there is pressed. `blocked`: a trigger the game must see let go first.
pub(crate) fn half_pulls(mut pad: PadState, held: impl Fn(u8) -> bool, route: impl Fn(u32) -> u32, blocked: [bool; 2]) -> PadState {
    const HALF: f32 = 0.5;
    if !ANY_HALF.load(Relaxed) {
        return pad;
    }
    let halves = HALVES.read().unwrap_or_else(PoisonError::into_inner);
    for (side, keys) in halves.iter().enumerate() {
        if blocked[side] || !keys.iter().any(|&vk| held(vk)) {
            continue;
        }
        let to = route(1 << (14 + side));
        if to & (1 << 14) != 0 {
            pad.left_trigger = pad.left_trigger.max(HALF);
        }
        if to & (1 << 15) != 0 {
            pad.right_trigger = pad.right_trigger.max(HALF);
        }
        pad.buttons |= to & !(3 << 14);
    }
    pad
}

/// The keys of the parts `[car]` and `[aircraft]` for what [`SEATS`] has no line of.
fn seat_keys(file: &str) -> [Own; 2] {
    let mut all: [Own; 2] = Default::default();
    let mut now = None;
    for line in file.trim_start_matches('\u{FEFF}').lines() {
        if line.trim_start().starts_with('[') {
            now = header(line);
            continue;
        }
        let Some(part @ (Part::Car | Part::Aircraft)) = now else { continue };
        let Some((name, value)) = split(line) else { continue };
        let found: Vec<u8> = keys(value).split(',').filter_map(key).collect();
        let own = &mut all[usize::from(part == Part::Aircraft)];
        if let Some((.., extra)) = EXTRAS.iter().find(|(of, names, _)| of.contains(&part) && names.iter().any(|n| same(n, name))) {
            match own.extras.iter_mut().find(|(of, _)| of == extra) {
                Some((_, before)) => before.extend(found),
                None if found.is_empty() && !same(value, "none") => {}
                None => own.extras.push((*extra, found)),
            }
            continue;
        }
        own.named.extend(&found);
        if SEATS.iter().any(|(of, names, ..)| *of == part && names.iter().any(|n| same(n, name))) {
            continue;
        }
        let Some((_, ours)) = OTHERS.iter().find(|(names, _)| names.iter().any(|n| same(n, name))) else { continue };
        let seat = &mut own.keys;
        match seat.iter_mut().find(|(of, _)| of == ours) {
            Some((_, before)) => before.extend(found),
            None if found.is_empty() && !same(value, "none") => {}
            None => seat.push((ours, found)),
        }
    }
    all
}

static SEAT_KEYS: RwLock<[Own; 2]> = RwLock::new([const { Own { keys: Vec::new(), extras: Vec::new(), named: Vec::new() } }; 2]);
/// Whether there are any: without, nobody asks.
static ANY_SEAT_KEYS: AtomicBool = AtomicBool::new(false);

/// `down` and the wheel's key as this engine is to see them from `seat`: a key the player gave a control there presses the one the control has (`usual`),
/// and what has none goes on the pad ([`Over`]).
pub(crate) fn in_seat(down: Keys, wheel: Option<u8>, seat: impl FnOnce() -> Seat, usual: impl Fn(&str) -> Option<u8>) -> (Keys, Option<u8>, Over) {
    if !ANY_SEAT_KEYS.load(Relaxed) {
        return (down, wheel, Over::default());
    }
    let of = match seat() {
        Seat::Driver | Seat::BoatDriver => 0,
        Seat::AircraftPilot => 1,
        Seat::None | Seat::Passenger => return (down, wheel, Over::default()),
    };
    pressed(down, wheel, &SEAT_KEYS.read().unwrap_or_else(PoisonError::into_inner)[of], usual)
}

fn pressed(down: Keys, wheel: Option<u8>, seat: &Own, usual: impl Fn(&str) -> Option<u8>) -> (Keys, Option<u8>, Over) {
    let is_down = |key: u8| if matches!(key, 0x0E | 0x0F) { wheel == Some(key) } else { key_held(down, key) };
    let any = |keys: &[u8]| keys.iter().any(|&key| is_down(key));
    let (mut now, mut over) = (down, Over::default());
    let take = |now: &mut Keys, vk: u8| key_sides(vk).into_iter().for_each(|side| now.remove(side));
    let stands: Vec<_> = seat.keys.iter().map(|(control, keys)| (*control, usual(control), keys)).collect();
    for (_, vk, _) in &stands {
        if let Some(vk) = vk {
            take(&mut now, *vk);
        }
    }
    for (extra, keys) in &seat.extras {
        // (Its keys, and the ones it had, do nothing else there, unless another line gives them something.)
        for vk in keys.iter().copied().chain(extra.usual(&usual)) {
            if !key_sides(vk).iter().any(|side| seat.named.iter().any(|&other| key_sides(other).contains(side))) {
                take(&mut now, vk);
            }
        }
        let on = any(keys);
        let push = f32::from(u8::from(on));
        match extra {
            Extra::LeanForward => over.lean += push,
            Extra::LeanBack => over.lean -= push,
            Extra::LookLeft => over.look[0] -= push,
            Extra::LookRight => over.look[0] += push,
            Extra::LookUp => over.look[1] += push,
            Extra::LookDown => over.look[1] -= push,
            Extra::Button(bit) => {
                over.own |= bit;
                over.down |= if on { *bit } else { 0 };
            }
        }
    }
    for (control, vk, keys) in stands {
        match (vk, button(control)) {
            (Some(vk), _) if any(keys) => now.insert(key_sides(vk)[0]),
            // (No key of this engine's stands for it.)
            (None, Some(bit)) if any(keys) => over.down |= bit,
            _ => {}
        }
    }
    let named = |vk: u8| seat.named.contains(&vk) || seat.extras.iter().any(|(_, keys)| keys.contains(&vk));
    (now, wheel.filter(|&vk| !named(vk) || seat_line_has(seat, vk)), over)
}

/// Whether a line of [`SEATS`] has the wheel's key: that one is this engine's own to press.
fn seat_line_has(seat: &Own, vk: u8) -> bool {
    seat.named.contains(&vk) && !seat.keys.iter().any(|(_, keys)| keys.contains(&vk)) && !seat.extras.iter().any(|(_, keys)| keys.contains(&vk))
}

fn use_text(text: &str) {
    let seats = seat_keys(text);
    ANY_SEAT_KEYS.store(seats.iter().any(|keys| !keys.is_empty()), Relaxed);
    *SEAT_KEYS.write().unwrap_or_else(PoisonError::into_inner) = seats;
    let halves = half_keys(text);
    ANY_HALF.store(halves.iter().any(|keys| !keys.is_empty()), Relaxed);
    *HALVES.write().unwrap_or_else(PoisonError::into_inner) = halves;
    let (maps, wrong) = maps(text);
    for line in wrong {
        tracing::warn!("bindings.ini, the pad's part: {line} is not understood and left out");
    }
    let any = !maps.is_empty();
    let mut now = MAPS.write().unwrap_or_else(PoisonError::into_inner);
    if now.as_ref() != Some(&maps) && (any || now.as_ref().is_some_and(|m| !m.is_empty())) {
        tracing::info!("bindings.ini: {} of the game's buttons are pressed by others of the pad's, in a car {}, in an aircraft {}",
            maps.all.controls.len(), maps.car.as_ref().map_or(0, |m| m.controls.len()), maps.aircraft.as_ref().map_or(0, |m| m.controls.len()));
    }
    *now = Some(maps);
    ANY.store(any, Relaxed);
}

static BEGUN: OnceLock<()> = OnceLock::new();

/// What was just written in `path` counts at once, if it is the file in use.
pub(crate) fn wrote(path: &std::path::Path, text: &str) {
    if BEGUN.get().is_some() && crate::favela_mapa::arquivo() == path {
        use_text(text);
    }
}

/// Reads the pad's part of the launcher's file, or of this engine's own, now and whenever it changes.
pub(crate) fn begin() {
    if BEGUN.set(()).is_err() {
        return;
    }
    // (Asked again each time: without the launcher the first file may be made after this, and elsewhere.)
    let state = || {
        let path = crate::favela_mapa::arquivo();
        std::fs::metadata(&path).ok().map(|m| (m.len(), m.modified().ok())).map(|at| (at, path))
    };
    let read = |path: &PathBuf| match std::fs::read_to_string(path) {
        Ok(text) => use_text(&text),
        Err(e) => tracing::warn!("bindings.ini, the pad's part: {e}"),
    };
    let mut before = state();
    if let Some((_, path)) = &before {
        read(path);
    }
    let watch = move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = state();
        if now != before {
            match &now {
                Some((_, path)) => read(path),
                None => use_text(""),
            }
            before = now;
        }
    };
    if let Err(e) = std::thread::Builder::new().name("favela-pad-keys".into()).spawn(watch) {
        tracing::warn!("bindings.ini, the pad's part is read once: {e}");
    }
}

/// A pad across a change of seat: what was down when it changed goes on pressing what it pressed until it is let go. (The button that got the player into
/// the car is not another action there.)
#[derive(Clone, Copy)]
struct Held {
    seat: Seat,
    before: Seat,
    down: u32,
}

impl Held {
    const NEW: Held = Held { seat: Seat::None, before: Seat::None, down: 0 };

    fn step(&mut self, pad: PadState, maps: &Maps, seat: Seat) -> PadState {
        if maps.car.is_none() && maps.aircraft.is_none() {
            *self = Held { seat, before: seat, down: 0 };
            return maps.all.of(pad);
        }
        /// Further than a trigger's rest.
        const TOUCHED: f32 = 0.05;
        let of = |bit: u32, value: f32| if value > TOUCHED { bit } else { 0 };
        let now = pad.buttons & !TRIGGERS | of(LT, pad.left_trigger) | of(RT, pad.right_trigger);
        if seat != self.seat {
            *self = Held { seat, before: self.seat, down: now };
        }
        self.down &= now;
        if self.down == 0 {
            return maps.at(seat).of(pad);
        }
        let part = |keep: u32| PadState {
            buttons: pad.buttons & keep,
            left_trigger: if keep & LT != 0 { pad.left_trigger } else { 0.0 },
            right_trigger: if keep & RT != 0 { pad.right_trigger } else { 0.0 },
            ..pad
        };
        let (old, new) = (maps.at(self.before).of(part(self.down)), maps.at(seat).of(part(!self.down)));
        PadState {
            buttons: old.buttons | new.buttons,
            left_trigger: old.left_trigger.max(new.left_trigger),
            right_trigger: old.right_trigger.max(new.right_trigger),
            ..new
        }
    }
}

/// The pictures of the player's own buttons in the game's prompts: beside each control of the game the first button of the pad's front that presses it.
/// (One on the back has no picture: there the game's own stays.)
pub(crate) fn pictures() -> larp_game::prompts::SeatPictures {
    let maps = MAPS.read().unwrap_or_else(PoisonError::into_inner);
    maps.as_ref().map(pictures_of).unwrap_or_default()
}

fn pictures_of(maps: &Maps) -> larp_game::prompts::SeatPictures {
    use larp_core::pad::PadControl as C;
    use larp_game::prompts::{PadPictures, SeatPictures};
    const ALL: [(u32, C); 16] = [
        (A, C::A), (B, C::B), (X, C::X), (Y, C::Y), (LEFT_SHOULDER, C::LeftShoulder), (RIGHT_SHOULDER, C::RightShoulder), (LT, C::LeftTrigger),
        (RT, C::RightTrigger), (LEFT_STICK, C::LeftStick), (RIGHT_STICK, C::RightStick), (MENU, C::Menu), (VIEW, C::View), (UP, C::Up), (DOWN, C::Down),
        (LEFT, C::Left), (RIGHT, C::Right),
    ];
    let of = |map: &Map| PadPictures {
        buttons: map
            .controls
            .iter()
            .filter(|(to, from)| from & to == 0)
            .filter_map(|&(to, from)| {
                let control = ALL.iter().find(|(bit, _)| *bit == to)?.1;
                Some((control, ALL.iter().find(|(bit, _)| from & bit != 0)?.1))
            })
            .collect(),
        sticks_swapped: map.swapped == Some(true),
    };
    let vehicles = [Seat::Driver, Seat::AircraftPilot].map(|seat| of(maps.at(seat)));
    let foot = of(&maps.all);
    let same = vehicles.iter().all(|pictures| *pictures == foot);
    SeatPictures { foot, vehicles: (!same).then_some(vehicles) }
}

/// The pad as the game gets it. `back`: the buttons on its back, which the rest of this crate has taken off already.
pub(crate) fn remapped(pad: PadState, back: u32) -> PadState {
    if !ANY.load(Relaxed) {
        return pad;
    }
    static HELD: Mutex<Held> = Mutex::new(Held::NEW);
    let maps = MAPS.read().unwrap_or_else(PoisonError::into_inner);
    let Some(maps) = maps.as_ref() else { return pad };
    let seat = if maps.car.is_some() || maps.aircraft.is_some() { crate::vehicle::seat() } else { Seat::None };
    larp_game::prompts::show_pad_seat(match seat {
        Seat::Driver | Seat::BoatDriver => 1,
        Seat::AircraftPilot => 2,
        Seat::None | Seat::Passenger => 0,
    });
    HELD.lock().unwrap_or_else(PoisonError::into_inner).step(PadState { buttons: pad.buttons | back & PADDLES, ..pad }, maps, seat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
        text.lines().filter_map(split).filter(|(of, _)| same(of, name)).map(|(_, value)| value).collect()
    }

    const FILE: &str = "# Teclas do FAVELA.\r\n\r\n[foot]\r\nMoveUp = W\r\nA = Space, Enter\r\nX = Numpad5, NumpadPlus\r\nB = \u{c7}, F10\r\nRS = none\r\nLTHalf = Z\r\nHorn = J\r\n\
        \r\n[car]\r\nA = Alt\r\nLS = E, CapsLock\r\nRB = Mouse1\r\n\r\n[aircraft]\r\nMoveUp = Numpad8\r\n\r\n[pad]\r\nA = B\r\nB = A\r\nCar.X = LP1\r\nSticks = swapped\r\n";

    #[test]
    fn the_launchers_file_is_this_engines() {
        let text = native(FILE);
        assert_eq!((line(&text, "A"), line(&text, "MoveUp"), line(&text, "RS")), (vec!["Space, Enter"], vec!["W"], vec!["none"]));
        assert_eq!((line(&text, "X"), line(&text, "B")), (vec!["Num5, 0x6B"], vec!["Semicolon"]), "names of the launcher's, and no key of the layer's");
        assert_eq!((line(&text, "Handbrake"), line(&text, "Horn")), (vec!["Alt"], vec!["E, CapsLock"]), "the seat's line, not the one on foot");
        assert_eq!((line(&text, "VehicleAim"), line(&text, "AircraftYawLeft"), line(&text, "AircraftPitchForward")), (vec!["Mouse2"], vec!["A"], vec!["Num8"]));
        assert_eq!((line(&text, "RB"), line(&text, "LTHalf"), line(&text, "AutoPadLayout")), (vec![], vec![], vec!["0"]));
        // Any other file is as it was, one of this engine's with a header among them.
        for other in [crate::mnk::DEFAULT_BINDINGS_INI, "[keys]\nA = Space\n", ""] {
            assert!(matches!(native(other), Cow::Borrowed(text) if text == other));
        }
    }

    #[test]
    fn the_launchers_map_over_this_engines_file_presses_the_buttons_it_names() {
        // The launcher's usual map, written over a file this engine began: its settings stay in it, that line among them.
        for auto in ["AutoPadLayout = 1", "auto_pad_layout = on"] {
            let file = format!("[foot]\r\nA = Space, Enter\r\nB = Ctrl, Backspace\r\nX = B, Mouse3\r\nLS = Shift, CapsLock\r\nNativeAim = 0\r\n{auto}\r\n");
            let text = native(&file);
            assert_eq!((line(&text, "AutoPadLayout"), line(&text, "auto_pad_layout"), line(&text, "NativeAim")), (vec!["0"], vec![], vec!["0"]), "{auto}");
        }
        // This engine's own keys, which the launcher only wrote again, go on naming what they do.
        let text = native("[foot]\nA = Shift, Enter\nX = Space, X\nAutoPadLayout = 1\n[car]\nA = Space\n");
        assert_eq!(line(&text, "AutoPadLayout"), ["1"]);
    }

    #[test]
    fn the_pads_part_alone_changes_no_key() {
        let own = crate::mnk::DEFAULT_BINDINGS_INI;
        let with = format!("{own}\n[pad]\nA = B\nB = A\nHorn = X\n[keys]\nWalk = Z\n");
        let text = native(&with);
        assert_eq!((line(&text, "A"), line(&text, "Horn"), line(&text, "Walk")), (line(own, "A"), line(own, "Horn"), vec!["Z"]));
        assert_eq!(line(&text, "AutoPadLayout"), line(own, "AutoPadLayout"));
        assert_eq!(text.lines().count(), with.lines().count(), "a line keeps its number");
        assert_eq!(maps(&with).0.all.controls.len(), 2);
    }

    #[test]
    fn a_change_from_a_panel_stays_in_its_part() {
        let change = |name: &str, value: &str| crate::mnk::upsert_ini_key(FILE, name, &[], value);
        let foot = change("A", "Num1");
        assert_eq!(line(&foot, "A"), ["Num1", "Alt", "B"], "{foot}");
        assert_eq!(line(&native(&foot), "A"), ["Num1"]);
        assert_eq!(line(&native(&change("Handbrake", "H")), "Handbrake"), ["H"]);
        let new = change("NativeAim", "0");
        assert!(new.find("NativeAim").unwrap() < new.find("[car]").unwrap());
        assert_eq!(maps(&new), maps(FILE));
        assert_eq!(line(&native(&change("AircraftYawLeft", "Q")), "AircraftYawLeft"), ["Q"]);
    }

    #[test]
    fn the_pads_part_moves_buttons_and_sticks() {
        let (maps, wrong) = maps(FILE);
        assert_eq!(wrong, Vec::<String>::new());
        let pad = PadState { buttons: A | X, left_x: 0.5, right_trigger: 0.25, ..PadState::REST };
        let on_foot = maps.at(Seat::None).of(pad);
        assert_eq!((on_foot.buttons, on_foot.left_x, on_foot.right_x, on_foot.right_trigger), (B | X, 0.0, 0.5, 0.25));
        // In a car X is pressed by the back button alone, and the rest is as on foot.
        let car = maps.at(Seat::Driver).of(PadState { buttons: A | X | PADDLE_L1, ..PadState::REST });
        assert_eq!(car.buttons, B | X);
        assert_eq!(maps.at(Seat::Driver).of(PadState { buttons: X, ..PadState::REST }).buttons, 0);
        assert_eq!(maps.at(Seat::AircraftPilot), maps.at(Seat::None));
    }

    #[test]
    fn a_trigger_and_a_button_change_places() {
        let (maps, _) = maps("[pad]\nRT = RB\nRB = RT\n");
        let of = |buttons, right_trigger| maps.all.of(PadState { buttons, right_trigger, ..PadState::REST });
        assert_eq!((of(RIGHT_SHOULDER, 0.0).buttons, of(RIGHT_SHOULDER, 0.0).right_trigger), (0, 1.0));
        assert_eq!((of(0, 0.9).buttons, of(0, 0.9).right_trigger, of(0, 0.2).buttons), (RIGHT_SHOULDER, 0.0, 0));
        assert_eq!(super::maps("[pad]\nA = Q\nBoat.A = B\nSticks = both\n").1.len(), 3);
    }

    #[test]
    fn a_seats_own_keys_press_what_the_engine_has_for_them() {
        let [car, aircraft] = seat_keys("[foot]\nY = G\n[car]\nRT = Up, S\nLT = W\nA = Alt\nRB = none\nDpadUp = WheelUp\n[aircraft]\nY = Enter\n[pad]\nX = B\n");
        assert_eq!(car.keys, [("MoveUp", vec![0x26, b'S']), ("MoveDown", vec![b'W']), ("RT", vec![]), ("DpadUp", vec![0x0E])]);
        assert_eq!(aircraft.keys, [("Y", vec![0x0D])]);
        let usual = |control: &str| match control {
            "MoveUp" => Some(b'W'),
            "MoveDown" => Some(b'S'),
            "RT" => Some(1),
            _ => None,
        };
        let of = |down: &[u8]| {
            let mut keys = Keys::default();
            down.iter().for_each(|&vk| keys.insert(vk));
            pressed(keys, None, &car, usual).0.iter().collect::<Vec<_>>()
        };
        // The wheel, and a control without a key of this engine's.
        let (_, wheel, over) = pressed(Keys::default(), Some(0x0E), &car, usual);
        assert_eq!((wheel, over.down), (None, UP));
        let (keys, wheel, over) = pressed(Keys::default(), Some(0x0E), &car, |control| if control == "DpadUp" { Some(b'T') } else { None });
        assert_eq!((keys.iter().collect::<Vec<_>>(), wheel, over), (vec![b'T'], None, Over::default()));
        assert_eq!(pressed(Keys::default(), Some(0x0F), &car, usual).1, Some(0x0F), "the other way is as it was");
        assert_eq!(of(b"W"), b"S");
        assert_eq!(of(b"S"), b"W");
        assert_eq!(of(&[0x26]), [0x26, b'W']);
        assert_eq!(of(&[1, b'D']), b"D", "the shot has no key, the rest is as it was");
        assert!(of(&[]).is_empty());
    }

    #[test]
    fn leaning_looking_and_an_aircrafts_a_and_ls_have_keys_of_their_own() {
        let [car, aircraft] = seat_keys(
            "[car]\nLeanForward = Num8\nLeanBack = Ctrl\nLookLeft = Num4\nLookUp = WheelUp\nRT = Num4\n[aircraft]\nA = K\nLS = none\nLookRight = L\n",
        );
        let of = |seat: &Own, down: &[u8], wheel| {
            let mut keys = Keys::default();
            down.iter().for_each(|&vk| keys.insert(vk));
            let (keys, wheel, over) = pressed(keys, wheel, seat, |control| (control == "LookLeft").then_some(b'J'));
            (keys.iter().collect::<Vec<_>>(), wheel, over.on(PadState { buttons: A | LEFT_STICK | Y, ..PadState::REST }, false, false))
        };
        let (keys, _, pad) = of(&car, &[0x68, 0xA0], None);
        assert_eq!((keys, pad.left_y, pad.buttons), (vec![], 1.0, A | LEFT_STICK | Y), "Shift leans no more");
        assert_eq!(of(&car, &[0xA2], None).2.left_y, -1.0);
        let (keys, wheel, pad) = of(&car, &[0x64, b'J'], Some(0x0E));
        assert_eq!((keys, wheel), (vec![0x64], None), "what another line has too stays");
        assert_eq!((pad.right_x, pad.right_y), (-1.0, 1.0));
        let (keys, _, pad) = of(&aircraft, &[b'K', b'L'], None);
        assert_eq!((keys, pad.buttons, pad.right_x), (vec![], A | Y, 1.0));
        assert_eq!(of(&aircraft, &[], None).2.buttons, Y);
        let focus = Over { own: LEFT_STICK, ..Over::default() }.on(PadState { buttons: LEFT_STICK | RIGHT_STICK, ..PadState::REST }, false, true);
        assert_eq!(focus.buttons, LEFT_STICK | RIGHT_STICK);
    }

    #[test]
    fn a_key_holds_a_trigger_half_way() {
        if !crate::alone(concat!(module_path!(), "::a_key_holds_a_trigger_half_way"), &[]) {
            return;
        }
        assert_eq!(half_keys("[foot]\nRTHalf = R\nLTHalf = Mouse5\n[car]\nRTHalf = K\n"), [vec![6], vec![b'R']]);
        use_text("RTHalf = R\nLTHalf = Mouse5\n");
        let of = |vk: u8, pull: f32, route: fn(u32) -> u32, blocked| {
            let pad = half_pulls(PadState { right_trigger: pull, ..PadState::REST }, |key| key == vk, route, blocked);
            (pad.left_trigger, pad.right_trigger, pad.buttons)
        };
        assert_eq!(of(b'R', 0.0, |t| t, [false; 2]), (0.0, 0.5, 0));
        assert_eq!(of(b'R', 1.0, |t| t, [false; 2]), (0.0, 1.0, 0));
        assert_eq!(of(6, 0.0, |t| t, [false; 2]), (0.5, 0.0, 0));
        assert_eq!(of(6, 0.0, |_| LEFT_SHOULDER, [false; 2]), (0.0, 0.0, LEFT_SHOULDER));
        assert_eq!(of(b'R', 0.0, |t| t, [false, true]), (0.0, 0.0, 0));
    }

    #[test]
    fn the_prompts_picture_the_buttons_the_player_presses() {
        use larp_core::pad::PadControl as C;
        let (maps, _) = maps("[pad]\nA = B\nB = A\nX = X, LP1\nY = LP2\nCar.RT = RB\nSticks = swapped\n");
        let pictures = pictures_of(&maps);
        assert!(pictures.foot.sticks_swapped);
        assert_eq!(pictures.foot.buttons, [(C::A, C::B), (C::B, C::A)]);
        let [car, aircraft] = pictures.vehicles.unwrap();
        assert!(car.buttons.contains(&(C::RightTrigger, C::RightShoulder)));
        assert_eq!(aircraft, pictures.foot);
        assert_eq!(pictures_of(&super::maps("[pad]\nRT = RB\n").0).vehicles, None);
    }

    #[test]
    fn what_was_down_goes_on_through_a_change_of_seat() {
        let (maps, _) = maps("[pad]\nCar.Y = B\nCar.B = Y\n");
        let mut held = Held::NEW;
        let of = |buttons| PadState { buttons, ..PadState::REST };
        assert_eq!(held.step(of(Y), &maps, Seat::None).buttons, Y);
        assert_eq!(held.step(of(Y), &maps, Seat::Driver).buttons, Y, "the button that got the player in");
        assert_eq!(held.step(of(Y | A), &maps, Seat::Driver).buttons, Y | A);
        assert_eq!(held.step(of(0), &maps, Seat::Driver).buttons, 0);
        assert_eq!(held.step(of(Y), &maps, Seat::Driver).buttons, B);
    }
}
