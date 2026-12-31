//! FAVELA's chord: the buttons of a pad that open and close the menu, the player's choice.
//!
//! Brought over from FAVELA's own engine (`gameinput/chord.rs`, GPL-3.0-or-later), so that a pad
//! opens the menu here with what it opens it with there: View + Menu held for 300 ms unless
//! `menu_chord` and `menu_chord_hold` in `settings.ini` under `[menu]` say otherwise. While a chord is being made
//! its buttons are held back from the game and from the menu: a part of it held alone is given on
//! after [`WINDOW_MS`], a tap of a part as the tap it was, and the whole of it never. A tap is not given on where it was
//! none of the game's: a PlayStation pad's Create, or a button that another shortcut took meanwhile.
//!
//! The way the buttons are held back until all are let go, with a limit, follows larpcity's
//! "swallow" of the menu's buttons.
//!
//! Until [`set`] is called (the menu does, once it has read its file) [`crate::chord_gate`] has the pads.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use crate::pad::{
    self, A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW, X, Y,
};

/// The left and right triggers past half way, as buttons of a chord only.
pub const LT: u32 = 0x4000;
pub const RT: u32 = 0x8000;
/// Every button a chord may have.
pub const ALL: u32 = 0xFFFF;
/// The most buttons of a chord.
pub const MOST_BUTTONS: u32 = 3;
/// The pad's PS or Guide button, above [`ALL`]: never one of the game's bits. Alone it is a chord of its
/// own ([`PRESETS`]' last, held at least [`GUIDE_HOLD_MS`]). The Xbox Game Bar may take the Xbox pad's
/// Guide for itself (Windows' settings turn that off).
pub const GUIDE: u32 = 0x1_0000;
/// How long the Guide/PS button is held before it opens or closes the menu
/// (half a second; a longer hold of the player's stays).
pub const GUIDE_HOLD_MS: u64 = 500;
/// The bits a chord may have: the buttons and triggers, and [`GUIDE`].
const CHORD_BITS: u32 = ALL | GUIDE;

/// The chord until the player chooses another: View + Menu (Create +
/// Options), as before.
pub const DEFAULT: u32 = VIEW | MENU;
/// The chords the menu offers, in its order (the player's own and "off"
/// come after them).
/// The last is the Guide/PS button held alone.
pub const PRESETS: [u32; 5] = [VIEW | MENU, Y | UP, LEFT_SHOULDER | RIGHT_SHOULDER | VIEW, LEFT_STICK | RIGHT_STICK, GUIDE];

/// How long a chord is held before the menu opens, by default; the menu's
/// choices (0: as soon as all of it is down).
pub const DEFAULT_HOLD_MS: u32 = 300;
pub const HOLDS: [u32; 4] = [0, 300, 600, 1000];

/// A part of the chord held alone is held back this long at most.
pub const WINDOW_MS: u64 = 150;
/// A part of the chord tapped and let go within [`WINDOW_MS`] is given for
/// this long after, so that the title sees the tap.
pub const REPLAY_MS: u64 = 40;
/// The chord's buttons are held back after it was made until they are let
/// go, for this long at most.
pub const SWALLOW_MAX_MS: u64 = 2000;

/// Each button: its bit, its name in the settings file, and what an Xbox
/// pad and a PlayStation pad have written on it.
const NAMES: [(u32, &str, &str, &str); 17] = [
    (MENU, "menu", "Menu", "Options"),
    (VIEW, "view", "View", "Create"),
    (A, "a", "A", "✕"),
    (B, "b", "B", "○"),
    (X, "x", "X", "□"),
    (Y, "y", "Y", "△"),
    (UP, "up", "↑", "↑"),
    (DOWN, "down", "↓", "↓"),
    (LEFT, "left", "←", "←"),
    (RIGHT, "right", "→", "→"),
    (LEFT_SHOULDER, "lb", "LB", "L1"),
    (RIGHT_SHOULDER, "rb", "RB", "R1"),
    (LEFT_STICK, "ls", "LS", "L3"),
    (RIGHT_STICK, "rs", "RS", "R3"),
    (LT, "lt", "LT", "L2"),
    (RT, "rt", "RT", "R2"),
    (GUIDE, "guide", "Guide", "PS"),
];

/// Other names the settings file takes for a button: the PlayStation's, and
/// older ones.
const ALIASES: [(&str, u32); 20] = [
    ("start", MENU),
    ("options", MENU),
    ("back", VIEW),
    ("select", VIEW),
    ("create", VIEW),
    ("share", VIEW),
    ("cross", A),
    ("circle", B),
    ("square", X),
    ("triangle", Y),
    ("l1", LEFT_SHOULDER),
    ("r1", RIGHT_SHOULDER),
    ("l3", LEFT_STICK),
    ("r3", RIGHT_STICK),
    ("l2", LT),
    ("r2", RT),
    ("dpad_up", UP),
    ("dpad_down", DOWN),
    ("ps", GUIDE),
    ("home", GUIDE),
];

/// A chord as the settings file has it: `default`, `off` (or `none`), or
/// buttons' names joined with `+`, in any case and order. None for text that
/// is none of these, or for more than [`MOST_BUTTONS`] buttons.
pub fn parse(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("default") {
        return Some(DEFAULT);
    }
    if ["off", "none", "0"].iter().any(|t| text.eq_ignore_ascii_case(t)) {
        return Some(0);
    }
    let mut bits = 0;
    for name in text.split('+') {
        let name = name.trim().to_ascii_lowercase();
        let bit = NAMES
            .iter()
            .find(|n| n.1 == name)
            .map(|n| n.0)
            .or_else(|| ALIASES.iter().find(|a| a.0 == name).map(|a| a.1))?;
        bits |= bit;
    }
    (bits != 0 && bits.count_ones() <= MOST_BUTTONS).then_some(bits)
}

/// A chord as the settings file writes it (`off` for none).
pub fn text(chord: u32) -> String {
    if chord & CHORD_BITS == 0 {
        return "off".to_owned();
    }
    NAMES.iter().filter(|n| chord & n.0 != 0).map(|n| n.1).collect::<Vec<_>>().join("+")
}

/// A chord as the player's pad has it written (`playstation`: a Sony pad's
/// names), its buttons joined with " + "; empty for none.
pub fn label(chord: u32, playstation: bool) -> String {
    NAMES
        .iter()
        .filter(|n| chord & n.0 != 0)
        .map(|n| if playstation { n.3 } else { n.2 })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// Whether `chord` may open the menu: two to [`MOST_BUTTONS`] buttons. One
/// alone never: it would be the menu's and no more the title's (RT would
/// no longer shoot, Menu no longer pause), and A, B or an arrow alone drive
/// the menu itself. The Guide/PS button alone is (it is never the title's);
/// with others it is not.
pub fn usable(chord: u32) -> bool {
    chord == GUIDE || (chord & !ALL == 0 && (2..=MOST_BUTTONS).contains(&chord.count_ones()))
}

/// The menu has said which chord it wants.
static ON: AtomicBool = AtomicBool::new(false);
static CHORD: AtomicU32 = AtomicU32::new(DEFAULT);
static HOLD_MS: AtomicU32 = AtomicU32::new(DEFAULT_HOLD_MS);
/// The menu records a chord: none is made meanwhile, and what is held then is held back after it until let go.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// The Guide/PS button held [`GUIDE_HOLD_MS`] opens and closes the menu too, whatever the chord.
static GUIDE_HOLD: AtomicBool = AtomicBool::new(false);

/// The chord that opens the menu (0: none), and how long it is held.
pub fn set(chord: u32, hold_ms: u32) {
    CHORD.store(if chord == 0 || usable(chord) { chord } else { DEFAULT }, Ordering::Relaxed);
    HOLD_MS.store(hold_ms.min(5000), Ordering::Relaxed);
    ON.store(true, Ordering::Relaxed);
}

/// The Guide/PS button held [`GUIDE_HOLD_MS`] opens and closes the menu too (the player's `pad_guide_hold`).
pub fn set_guide_hold(on: bool) {
    GUIDE_HOLD.store(on, Ordering::Relaxed);
}

/// Whether the Guide/PS button is the menu's. (The small window of mods gives way to it then.)
pub fn has_guide() -> bool {
    on() && (chord() == GUIDE || GUIDE_HOLD.load(Ordering::Relaxed))
}

/// The menu records a chord ([`Capture`]), or no longer.
pub fn set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
}

/// The buttons held as the menu reads them before any binding ([`crate::pad_bindings::raw_held`]), as a chord has them.
pub fn from_raw(raw: u32) -> u32 {
    let of = |held: u32, bit: u32| if raw & held != 0 { bit } else { 0 };
    plain_bits(raw) | of(crate::hotkeys::LT, LT) | of(crate::hotkeys::RT, RT)
}

/// Whether the chord is this one's to hear.
pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn chord() -> u32 {
    CHORD.load(Ordering::Relaxed)
}

pub fn hold_ms() -> u32 {
    HOLD_MS.load(Ordering::Relaxed)
}

/// Where a pad stands in the making of a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// None of the chord is held.
    Idle,
    /// A part of it is held since `since` (held back); `seen`, all of it
    /// pressed since then.
    Arming { since: u64, seen: u32 },
    /// All of it is held since `since` (held back): it is made at the hold.
    Holding { since: u64 },
    /// Made (or given up once whole): held back until let go; past
    /// [`SWALLOW_MAX_MS`], what is left of it is given on, unless the menu
    /// is open or the whole of it is still held.
    Swallow { since: u64 },
    /// A part tapped and let go: given until `until`.
    Replay { until: u64, bits: u32 },
    /// A part held past the window: given on until let go, or until the
    /// rest comes (the chord is then made as from [`Phase::Idle`]).
    Free,
}

/// What a pad's buttons become: what is given on, and whether the chord was
/// made at this reading (the menu opens or closes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Out {
    pub pass: u32,
    pub fire: bool,
}

/// One reading of a pad, `bits` held at `now` (ms), for chord `chord` held
/// `hold` ms, the menu `open` or not: its phase goes on, and what is given on
/// is said.
pub fn step(phase: &mut Phase, bits: u32, now: u64, chord: u32, hold: u64, open: bool) -> Out {
    let given = Out { pass: bits, fire: false };
    if chord == 0 {
        *phase = Phase::Idle;
        return given;
    }
    let held = bits & chord;
    let hidden = Out { pass: bits & !chord, fire: false };
    match *phase {
        Phase::Idle => start(phase, bits, now, chord, hold),
        Phase::Replay { until, bits: tapped } => {
            if now < until {
                Out { pass: bits | tapped, fire: false }
            } else {
                *phase = Phase::Idle;
                start(phase, bits, now, chord, hold)
            }
        }
        Phase::Arming { since, seen } => {
            // Each button of the chord that comes starts the window again
            // (three buttons are pressed one after the other).
            let since = if held & !seen != 0 { now } else { since };
            let seen = seen | held;
            if held == chord {
                whole(phase, now, hold, hidden)
            } else if held == 0 {
                *phase = Phase::Replay { until: now + REPLAY_MS, bits: seen };
                Out { pass: bits | seen, fire: false }
            } else if now.saturating_sub(since) >= WINDOW_MS {
                *phase = Phase::Free;
                given
            } else {
                *phase = Phase::Arming { since, seen };
                hidden
            }
        }
        Phase::Holding { since } => {
            if held == 0 {
                *phase = Phase::Idle;
                given
            } else if held != chord {
                // Let go before its time: no menu, and the rest held back.
                *phase = Phase::Swallow { since: now };
                hidden
            } else if now.saturating_sub(since) >= hold {
                *phase = Phase::Swallow { since: now };
                Out { pass: hidden.pass, fire: true }
            } else {
                hidden
            }
        }
        Phase::Swallow { since } => {
            if held == 0 {
                *phase = Phase::Idle;
                given
            } else if !open && held != chord && now.saturating_sub(since) > SWALLOW_MAX_MS {
                // A part kept (the bumpers of LB + RB + View, to aim): the
                // title's again. The whole chord still held, or anything
                // while the menu is open, stays held back until let go: no
                // △ reaching the menu as its RESTART, nor the title.
                *phase = Phase::Free;
                given
            } else {
                hidden
            }
        }
        Phase::Free => {
            if held == chord {
                return whole(phase, now, hold, hidden);
            }
            if held == 0 {
                *phase = Phase::Idle;
            }
            given
        }
    }
}

/// [`step`] from [`Phase::Idle`].
fn start(phase: &mut Phase, bits: u32, now: u64, chord: u32, hold: u64) -> Out {
    let held = bits & chord;
    let hidden = Out { pass: bits & !chord, fire: false };
    if held == 0 {
        Out { pass: bits, fire: false }
    } else if held == chord {
        whole(phase, now, hold, hidden)
    } else {
        *phase = Phase::Arming { since: now, seen: held };
        hidden
    }
}

/// The whole chord is down at `now`.
fn whole(phase: &mut Phase, now: u64, hold: u64, hidden: Out) -> Out {
    if hold == 0 {
        *phase = Phase::Swallow { since: now };
        Out { pass: hidden.pass, fire: true }
    } else {
        *phase = Phase::Holding { since: now };
        hidden
    }
}

/// A pad's plain buttons as a chord sees them. (A PlayStation pad's Create has a bit of its own here; to a chord it is View.)
fn plain_bits(buttons: u32) -> u32 {
    let of = |on: bool, bit: u32| if on { bit } else { 0 };
    buttons & ALL & !(LT | RT) | of(buttons & pad::CREATE != 0, VIEW) | of(buttons & pad::GUIDE != 0, GUIDE)
}

/// [`plain_bits`], and the triggers past half way.
fn bits_of(pad: &PadState) -> u32 {
    let of = |on: bool, bit: u32| if on { bit } else { 0 };
    plain_bits(pad.buttons)
        | of(pad.left_trigger > 0.5, LT)
        | of(pad.right_trigger > 0.5, RT)
}

/// What `pass` says of a pad whose buttons were `bits`: its bits, and a trigger held back let rest (or a
/// trigger's tap given whole).
fn give(pad: &mut PadState, bits: u32, pass: u32) {
    let hidden = bits & !pass;
    if hidden & VIEW != 0 {
        pad.buttons &= !pad::CREATE;
    }
    let created = pad.buttons & pad::CREATE != 0;
    let plain = pass & ALL & !(LT | RT) & if created && pad.buttons & VIEW == 0 { !VIEW } else { !0 };
    pad.buttons = pad.buttons & !(ALL & !(LT | RT)) | plain;
    for (bit, trigger) in [(LT, &mut pad.left_trigger), (RT, &mut pad.right_trigger)] {
        if pass & bit == 0 && bits & bit != 0 {
            *trigger = 0.0;
        } else if pass & bit != 0 && bits & bit == 0 {
            *trigger = 1.0;
        }
    }
}

/// How long `chord` is held before it is made: the Guide/PS button alone at
/// least [`GUIDE_HOLD_MS`] (a tap of PS opens nothing).
pub fn chord_hold(chord: u32, hold: u64) -> u64 {
    if chord == GUIDE { hold.max(GUIDE_HOLD_MS) } else { hold }
}

/// One reading of a pad's Guide/PS button for [`guide_hold`] (the chord
/// being another): made once at [`GUIDE_HOLD_MS`], again only after it was
/// let go.
pub fn guide_step(phase: &mut Phase, bits: u32, now: u64, open: bool) -> bool {
    step(phase, bits & GUIDE, now, GUIDE, GUIDE_HOLD_MS, open).fire
}

/// The recording of a chord: from the menu's A on its line. The A is let go
/// first; then the buttons held together for [`CAPTURE_HOLD_MS`] are the
/// chord (or refused, [`usable`]); B tapped alone cancels; after
/// [`CAPTURE_MOST_MS`] with nothing it is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capture {
    started: u64,
    armed: bool,
    held: u32,
    since: u64,
}

pub const CAPTURE_HOLD_MS: u64 = 600;
pub const CAPTURE_MOST_MS: u64 = 10_000;

/// What a recording heard at a reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Waiting,
    Got(u32),
    Refused(u32),
    Cancelled,
    Late,
}

impl Capture {
    pub fn new(now: u64) -> Capture {
        Capture { started: now, armed: false, held: 0, since: now }
    }

    /// Seconds left before it is over, at `now`.
    pub fn left_s(&self, now: u64) -> u64 {
        CAPTURE_MOST_MS.saturating_sub(now.saturating_sub(self.started)).div_ceil(1000)
    }

    /// A reading: `bits` held at `now`.
    pub fn step(&mut self, bits: u32, now: u64) -> Heard {
        let bits = bits & ALL;
        if now.saturating_sub(self.started) >= CAPTURE_MOST_MS {
            return Heard::Late;
        }
        if !self.armed {
            if bits == 0 {
                self.armed = true;
                self.held = 0;
                self.since = now;
            }
            return Heard::Waiting;
        }
        if bits != self.held {
            let tapped_b = self.held == B && bits == 0 && now.saturating_sub(self.since) < CAPTURE_HOLD_MS;
            self.held = bits;
            self.since = now;
            return if tapped_b { Heard::Cancelled } else { Heard::Waiting };
        }
        if bits == 0 || now.saturating_sub(self.since) < CAPTURE_HOLD_MS {
            return Heard::Waiting;
        }
        // Heard: what comes next waits for all to be let go.
        self.armed = false;
        if usable(bits) {
            Heard::Got(bits)
        } else {
            self.started = now;
            Heard::Refused(bits)
        }
    }
}

/// The chord on the pad the player's pads are together.
pub(crate) struct Maker {
    began: Instant,
    phase: Phase,
    guide: Phase,
    /// Of the part being held back: the buttons it began with, whether the View in it was the game's own (Create is
    /// not), and whether another button went down meanwhile.
    base: u32,
    view: bool,
    mixed: bool,
}

impl Default for Maker {
    fn default() -> Self {
        Self { began: Instant::now(), phase: Phase::Idle, guide: Phase::Idle, base: 0, view: false, mixed: false }
    }
}

impl Maker {
    /// One reading of the pad, which becomes what the game and the menu may see. True: the menu opens or closes.
    /// `taken`: the buttons held that a shortcut or a binding has taken from this reading.
    pub(crate) fn turn(&mut self, pad: &mut PadState, taken: u32, now: Instant, open: bool) -> bool {
        let now = now.saturating_duration_since(self.began).as_millis() as u64;
        if RECORDING.load(Ordering::Relaxed) {
            (self.phase, self.guide) = (Phase::Swallow { since: now }, Phase::Swallow { since: now });
            return false;
        }
        self.made((chord(), u64::from(hold_ms()), GUIDE_HOLD.load(Ordering::Relaxed)), pad, taken, now, open)
    }

    /// [`Maker::turn`] for a chord, its hold, and the Guide button's own.
    fn made(&mut self, (chord, hold, guide): (u32, u64, bool), pad: &mut PadState, taken: u32, now: u64, open: bool) -> bool {
        let bits = bits_of(pad);
        let buttons = pad.buttons;
        // What was held back went to a shortcut: it is no tap any more.
        if let Phase::Arming { seen, .. } = self.phase
            && plain_bits(taken) & seen != 0
        {
            self.phase = Phase::Idle;
        }
        let waited = matches!(self.phase, Phase::Arming { .. });
        let mut out = step(&mut self.phase, bits, now, chord, chord_hold(chord, hold), open);
        match &mut self.phase {
            Phase::Arming { .. } => {
                if !waited {
                    (self.base, self.view, self.mixed) = (buttons, false, false);
                }
                self.view |= buttons & VIEW != 0;
                self.mixed |= buttons & !self.base & !chord & !pad::CREATE != 0;
            }
            // (With another button in between it was a combination of the player's: a View after it would open the map.)
            Phase::Replay { bits: tapped, .. } if waited && (!self.view || self.mixed) => {
                *tapped &= !VIEW;
                out.pass = bits | *tapped;
            }
            _ => {}
        }
        let guide = guide && chord != GUIDE && guide_step(&mut self.guide, bits, now, open);
        give(pad, bits, out.pass);
        out.fire || guide
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_is_read_as_the_file_has_it() {
        for chord in PRESETS {
            assert_eq!(parse(&text(chord)), Some(chord));
            assert!(usable(chord));
        }
        assert_eq!([parse("default"), parse("off"), parse("Triangle + dpad_up"), parse("a+nothing"), parse("a+b+x+y")], [Some(DEFAULT), Some(0), Some(Y | UP), None, None]);
        assert_eq!((label(DEFAULT, false).as_str(), label(DEFAULT, true).as_str()), ("Menu + View", "Options + Create"));
        assert!(!usable(A) && !usable(MENU) && !usable(0));
    }

    #[test]
    fn view_and_menu_held_open_it_and_the_game_never_sees_them() {
        let mut phase = Phase::Idle;
        let mut at = |now, bits| step(&mut phase, bits, now, DEFAULT, 300, false);
        assert_eq!(at(0, VIEW), Out { pass: 0, fire: false });
        assert_eq!(at(40, VIEW | MENU | A), Out { pass: A, fire: false });
        assert_eq!(at(200, VIEW | MENU), Out { pass: 0, fire: false });
        assert_eq!(at(340, VIEW | MENU), Out { pass: 0, fire: true });
        assert_eq!(at(400, MENU), Out { pass: 0, fire: false });
        assert_eq!(at(450, 0), Out { pass: 0, fire: false });
        // A tap of one of them is the game's, a little later; held, it is so after the window.
        assert_eq!(at(1000, VIEW).pass, 0);
        assert_eq!(at(1050, 0).pass, VIEW);
        assert_eq!(at(1100, 0).pass, 0);
        assert_eq!(at(2000, MENU).pass, 0);
        assert_eq!(at(2000 + WINDOW_MS, MENU).pass, MENU);
    }

    #[test]
    fn a_playstation_pads_create_is_view_and_the_triggers_can_be_in_a_chord() {
        let mut pad = PadState { buttons: pad::CREATE | MENU, right_trigger: 0.9, ..PadState::REST };
        let bits = bits_of(&pad);
        assert_eq!(bits, VIEW | MENU | RT);
        give(&mut pad, bits, 0);
        assert_eq!((pad.buttons, pad.right_trigger), (0, 0.0));
        // Given on, Create stays what it is: the game has no View of it.
        let mut pad = PadState { buttons: pad::CREATE, ..PadState::REST };
        give(&mut pad, VIEW, VIEW);
        assert_eq!(pad.buttons, pad::CREATE);
        assert_eq!(chord_hold(GUIDE, 0), GUIDE_HOLD_MS);
        assert_eq!(from_raw(pad::CREATE | crate::hotkeys::RT | pad::GUIDE | A), VIEW | RT | GUIDE | A);
    }

    /// What the game sees of `buttons` at so many milliseconds, behind the shortcuts, and whether the menu was asked for.
    fn seen<const N: usize>(chord: u32, at: [(u64, u32); N]) -> [(u32, bool); N] {
        let mut hotkeys = crate::hotkeys::Hotkeys::from_env();
        let mut maker = Maker::default();
        at.map(|(ms, buttons)| {
            let mut pad = PadState { buttons, ..PadState::REST };
            hotkeys.step(&mut pad, &mut Vec::new());
            let taken = buttons & !pad.buttons;
            let made = maker.made((chord, 300, false), &mut pad, taken, ms, false);
            (pad.buttons & !pad::OURS, made)
        })
    }

    #[test]
    fn a_tap_of_create_is_no_view_of_the_games() {
        use crate::pad::{CREATE, TOUCHPAD};
        let bits = |at: [(u64, u32); 5]| seen(DEFAULT, at).map(|(b, _)| b);
        // Create alone, tapped and held; the touchpad's click and an Xbox pad's View are the game's.
        assert_eq!(bits([(0, CREATE), (60, CREATE), (100, 0), (110, 0), (200, 0)]), [0; 5]);
        assert_eq!(bits([(0, CREATE), (200, CREATE), (400, CREATE), (500, 0), (510, 0)]), [0; 5]);
        assert_eq!(bits([(0, TOUCHPAD | VIEW), (60, 0), (80, 0), (120, 0), (130, 0)]), [0, VIEW, VIEW, 0, 0]);
        assert_eq!(bits([(0, VIEW), (60, 0), (80, 0), (120, 0), (130, 0)]), [0, VIEW, VIEW, 0, 0]);
        // Create, then the touchpad: the first person's shortcut, and nothing else.
        assert_eq!(bits([(0, CREATE), (60, CREATE | TOUCHPAD | VIEW), (90, CREATE), (120, 0), (130, 0)]), [0; 5]);
        // Create and Y: the game has the Y alone. View and A: no map after it. Menu is not kept by an A.
        assert_eq!(bits([(0, CREATE), (30, CREATE | Y), (60, 0), (70, 0), (90, 0)]), [0, Y, 0, 0, 0]);
        assert_eq!(bits([(0, VIEW), (30, VIEW | A), (60, 0), (70, 0), (90, 0)]), [0, A, 0, 0, 0]);
        assert_eq!(bits([(0, MENU), (30, MENU | A), (60, 0), (70, 0), (120, 0)]), [0, A, MENU, MENU, 0]);
        // It still opens the menu, and so does a chord with Create in the middle of it.
        assert_eq!(seen(DEFAULT, [(0, CREATE), (40, CREATE | MENU), (340, CREATE | MENU), (400, 0)]), [(0, false), (0, false), (0, true), (0, false)]);
        let bumpers = LEFT_SHOULDER | RIGHT_SHOULDER;
        assert_eq!(seen(bumpers | VIEW, [(0, bumpers), (40, bumpers | CREATE), (340, bumpers | CREATE), (400, 0)]).map(|(_, made)| made), [false, false, true, false]);
        // A bumper tapped is a bumper, whatever was pressed with it.
        assert_eq!(seen(bumpers | VIEW, [(0, LEFT_SHOULDER), (30, LEFT_SHOULDER | A), (60, 0)]).map(|(b, _)| b), [0, A, LEFT_SHOULDER]);
    }

    #[test]
    fn a_recording_waits_for_the_a_then_takes_what_is_held_together() {
        let mut c = Capture::new(0);
        // The A that started it, still held: nothing.
        assert_eq!(c.step(A, 0), Heard::Waiting);
        assert_eq!(c.step(A, 700), Heard::Waiting);
        assert_eq!(c.step(0, 720), Heard::Waiting);
        // Triangle first, then up: held together long enough.
        assert_eq!(c.step(Y, 800), Heard::Waiting);
        assert_eq!(c.step(Y | UP, 850), Heard::Waiting);
        assert_eq!(c.step(Y | UP, 850 + CAPTURE_HOLD_MS - 8), Heard::Waiting);
        assert_eq!(c.step(Y | UP, 850 + CAPTURE_HOLD_MS), Heard::Got(Y | UP));
        assert_eq!(c.left_s(1000), 9);
    }

    #[test]
    fn a_recording_refuses_the_menus_buttons_and_b_tapped_cancels() {
        let mut c = Capture::new(0);
        assert_eq!(c.step(0, 8), Heard::Waiting);
        assert_eq!(c.step(A, 16), Heard::Waiting);
        assert_eq!(c.step(A, 16 + CAPTURE_HOLD_MS), Heard::Refused(A));
        // Let go, then again.
        assert_eq!(c.step(A, 700), Heard::Waiting);
        assert_eq!(c.step(0, 800), Heard::Waiting);
        assert_eq!(c.step(B, 900), Heard::Waiting);
        assert_eq!(c.step(0, 1000), Heard::Cancelled);
        // Too many buttons.
        let mut c = Capture::new(0);
        c.step(0, 0);
        c.step(A | B | X | Y, 8);
        assert_eq!(c.step(A | B | X | Y, 8 + CAPTURE_HOLD_MS), Heard::Refused(A | B | X | Y));
        // Nothing for too long.
        let mut c = Capture::new(0);
        assert_eq!(c.step(0, CAPTURE_MOST_MS), Heard::Late);
    }
}
