//! The F10 menu from a pad (FAVELA, 10/12/2026): a chord the player chooses
//! in the menu's "Controle" tab, two or three buttons of an Xbox or a
//! PlayStation pad pressed together, which opens and closes the menu the
//! way F10 does on the keyboard. F10 always stays.
//!
//! The chord is held for a moment ([`hold_ms`]) before the menu opens, so a
//! press in the middle of the game does not open it by chance. While a
//! chord is being made its buttons are held back from the title and from
//! the menu's own buttons: a part of it held alone is given on after
//! [`WINDOW_MS`] (or, tapped and let go sooner, given as the tap it was), and
//! the whole of it is never given at all. So `△ + ↑` does not take a car nor
//! bring the phone up, and `View + Menu` neither the map nor the pause. A
//! part given on still makes the chord when the rest comes (held first, the
//! bumpers of `LB + RB + View` reach the title until View comes; then the
//! three are held back and the chord is made at its hold), as the fixed
//! chord did before.
//!
//! The chord used to be fixed (View + Menu, or LB + RB + View: larpcity's,
//! its issue #32). The way its buttons are held back until all are let go,
//! with a limit, follows larpcity's own "swallow" of the menu's buttons
//! (#1254, #1315); the code is ours.
//!
//! The triggers are axes to the title; past half way they are buttons of a
//! chord here ([`LT`], [`RT`]), never given to the title as bits.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADS, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW, X, Y,
};

/// The left and right triggers past half way, as buttons of a chord only.
pub const LT: u32 = 0x4000;
pub const RT: u32 = 0x8000;
/// Every button a chord may have.
pub const ALL: u32 = 0xFFFF;
/// The most buttons of a chord.
pub const MOST_BUTTONS: u32 = 3;
/// A pad's B, which cancels a recording (the keyboard's Escape does too).
pub const PAD_B: u32 = B;
/// Contract C12 (F10 input plan, 16/12; M-C1): the pad's PS or Guide
/// button, above [`ALL`]: never one of the title's bits. SDL's guide button
/// and the HID readers' PS button set it; [`filter`] takes it out of every
/// pad before the title (or the menu's own buttons) see it, so nothing past
/// the chord ever gets it. Alone it is a chord of its own ([`PRESETS`]'s
/// last, held at least [`GUIDE_HOLD_MS`]); [`guide_hold_enabled`] makes it
/// open the menu besides another chord. The Xbox Game Bar may take the
/// Xbox pad's Guide for itself (Windows' settings turn that off).
pub const GUIDE: u32 = 0x1_0000;
/// How long the Guide/PS button is held before it opens or closes the menu
/// (M-C1: half a second; a longer hold of the player's stays).
pub const GUIDE_HOLD_MS: u64 = 500;
/// The bits a chord may have: the buttons and triggers, and [`GUIDE`].
const CHORD_BITS: u32 = ALL | GUIDE;

/// The chord until the player chooses another: View + Menu (Create +
/// Options), as before.
pub const DEFAULT: u32 = VIEW | MENU;
/// The chords the menu offers, in its order (the player's own and "off"
/// come after them).
/// FAVELA (M-C1): the last is the Guide/PS button held alone.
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

static CHORD: AtomicU32 = AtomicU32::new(DEFAULT);
static HOLD_MS: AtomicU32 = AtomicU32::new(DEFAULT_HOLD_MS);
/// The menu records a chord: no chord is made meanwhile, and every button
/// held then is held back after it until let go.
static CAPTURING: AtomicBool = AtomicBool::new(false);
/// Contract C9 (M-C1): the Guide/PS button held [`GUIDE_HOLD_MS`] opens and
/// closes the menu too, whatever the chord ([`filter`]).
static GUIDE_HOLD: AtomicBool = AtomicBool::new(false);
/// The Guide/PS button was down on a pad at the last [`filter`] (for P5's
/// "hold PS" of the small window; the title never sees it).
static GUIDE_DOWN: AtomicBool = AtomicBool::new(false);

/// Contract C9: whether holding [`GUIDE`] opens and closes the menu.
pub fn guide_hold_enabled(on: bool) {
    GUIDE_HOLD.store(on, Ordering::Relaxed);
}

/// Whether holding [`GUIDE`] opens and closes the menu besides the chord.
pub fn guide_hold() -> bool {
    GUIDE_HOLD.load(Ordering::Relaxed)
}

/// Whether a pad held the Guide/PS button at the last poll (C12).
pub fn guide_down() -> bool {
    GUIDE_DOWN.load(Ordering::Relaxed)
}

/// The chord that opens the menu (0: none), and how long it is held.
pub fn set(chord: u32, hold_ms: u32) {
    CHORD.store(chord & CHORD_BITS, Ordering::Relaxed);
    HOLD_MS.store(hold_ms.min(5000), Ordering::Relaxed);
}

pub fn chord() -> u32 {
    CHORD.load(Ordering::Relaxed)
}

pub fn hold_ms() -> u32 {
    HOLD_MS.load(Ordering::Relaxed)
}

pub fn set_capturing(on: bool) {
    CAPTURING.store(on, Ordering::Relaxed);
}

/// Milliseconds since the first ask.
pub fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Whether the pad the player last used is a PlayStation one (its names are
/// then the menu's): the last pad's kind, kept while the keyboard is used.
/// Before any pad was used: whether a PlayStation pad is connected (as the
/// title's prompts at the start, `playstation_pad_present`), asked again
/// every [`PRESENT_AGAIN_MS`] at most (it lists the HID devices).
pub fn playstation() -> bool {
    const UNKNOWN: u32 = 0;
    const XBOX: u32 = 1;
    const SONY: u32 = 2;
    static LAST_PAD: AtomicU32 = AtomicU32::new(UNKNOWN);
    match super::last_used() {
        super::Used::PlayStation => LAST_PAD.store(SONY, Ordering::Relaxed),
        super::Used::Pad => LAST_PAD.store(XBOX, Ordering::Relaxed),
        super::Used::Nothing | super::Used::Keys => {}
    }
    match LAST_PAD.load(Ordering::Relaxed) {
        SONY => true,
        XBOX => false,
        _ => present(),
    }
}

/// How often [`playstation`] asks again whether a PlayStation pad is connected.
const PRESENT_AGAIN_MS: u64 = 5000;

/// Whether a PlayStation pad is connected, as last asked.
fn present() -> bool {
    static ASKED: Mutex<Option<(u64, bool)>> = Mutex::new(None);
    let now = now_ms();
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    match *asked {
        Some((at, present)) if now.saturating_sub(at) < PRESENT_AGAIN_MS => present,
        _ => {
            let present = super::playstation_pad_present();
            *asked = Some((now, present));
            present
        }
    }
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

/// A pad's buttons as a chord sees them: its bits, and the triggers past
/// half way.
pub(super) fn bits_of(pad: &PadState) -> u32 {
    let lt = if pad.left_trigger > 0.5 { LT } else { 0 };
    let rt = if pad.right_trigger > 0.5 { RT } else { 0 };
    (pad.buttons & CHORD_BITS & !(LT | RT)) | lt | rt
}

/// What `pass` says of a pad whose buttons were `bits`: its bits, and a
/// trigger held back let rest (or a trigger's tap given whole).
/// [`GUIDE`] is never given (C12: not one of the title's bits).
fn give(pad: &mut PadState, bits: u32, pass: u32) {
    pad.buttons = (pad.buttons & !CHORD_BITS) | (pass & ALL & !(LT | RT));
    for (bit, trigger) in [(LT, &mut pad.left_trigger), (RT, &mut pad.right_trigger)] {
        if pass & bit == 0 && bits & bit != 0 {
            *trigger = 0.0;
        } else if pass & bit != 0 && bits & bit == 0 {
            *trigger = 1.0;
        }
    }
}

/// Each host slot's phase, and its Guide/PS button's ([`guide_hold`]).
static PHASES: Mutex<[Phase; PADS]> = Mutex::new([Phase::Idle; PADS]);
static GUIDE_PHASES: Mutex<[Phase; PADS]> = Mutex::new([Phase::Idle; PADS]);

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

/// The host's pads at a poll, the menu `open` or not: the chord's buttons
/// held back as [`step`] says. True if the chord was made on one of them (the
/// menu opens or closes). While the menu records a chord, nothing is held
/// back and none is made.
pub(super) fn filter(pads: &mut [Option<PadState>; PADS], open: bool) -> bool {
    let chord = chord();
    let hold = chord_hold(chord, u64::from(hold_ms()));
    let capturing = CAPTURING.load(Ordering::Relaxed);
    let guide_too = guide_hold() && chord != GUIDE;
    let now = now_ms();
    let mut phases = PHASES.lock().unwrap_or_else(|e| e.into_inner());
    let mut guide_phases = GUIDE_PHASES.lock().unwrap_or_else(|e| e.into_inner());
    let mut fired = false;
    let mut guide_down = false;
    for ((slot, phase), guide_phase) in pads.iter_mut().zip(phases.iter_mut()).zip(guide_phases.iter_mut()) {
        let Some(pad) = slot.as_mut() else {
            *phase = Phase::Idle;
            *guide_phase = Phase::Idle;
            continue;
        };
        guide_down |= pad.buttons & GUIDE != 0;
        if capturing {
            // (What is held when the recording ends is held back until let go.)
            *phase = Phase::Swallow { since: now };
            *guide_phase = Phase::Swallow { since: now };
            pad.buttons &= !GUIDE;
            continue;
        }
        let bits = bits_of(pad);
        let out = step(phase, bits, now, chord, hold, open);
        fired |= out.fire;
        if guide_too {
            fired |= guide_step(guide_phase, bits, now, open);
        } else {
            *guide_phase = Phase::Idle;
        }
        give(pad, bits, out.pass);
    }
    GUIDE_DOWN.store(guide_down, Ordering::Relaxed);
    fired
}

/// Everything held on the host's pads, as a chord sees it: what the menu
/// records from.
pub(super) fn raw(pads: &[Option<PadState>; PADS]) -> u32 {
    pads.iter().flatten().fold(0, |all, pad| all | bits_of(pad))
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

#[cfg(test)]
mod tests {
    use super::*;

    const HOLD: u64 = 300;

    /// Readings every 8 ms (the poll's) of `bits` from `from` for `ms`: the
    /// last [`Out`], and whether any made the chord.
    fn hold_for(phase: &mut Phase, bits: u32, from: u64, ms: u64, chord: u32) -> (Out, bool) {
        let mut fired = false;
        let mut last = Out { pass: 0, fire: false };
        let mut t = from;
        while t <= from + ms {
            last = step(phase, bits, t, chord, HOLD, false);
            fired |= last.fire;
            t += 8;
        }
        (last, fired)
    }

    #[test]
    fn the_files_text_is_read_back_and_both_pads_names_are_taken() {
        assert_eq!(parse("default"), Some(DEFAULT));
        assert_eq!(parse(" OFF "), Some(0));
        assert_eq!(parse("none"), Some(0));
        assert_eq!(parse("y+up"), Some(Y | UP));
        assert_eq!(parse("Triangle + UP"), Some(Y | UP));
        assert_eq!(parse("create+options"), Some(VIEW | MENU));
        assert_eq!(parse("l1 + r1 + share"), Some(LEFT_SHOULDER | RIGHT_SHOULDER | VIEW));
        assert_eq!(parse("l2+r2"), Some(LT | RT));
        // Unknown names, nothing, and more than three buttons are no chord.
        assert_eq!(parse("y+jump"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("a+b+x+y"), None);
        for chord in PRESETS.into_iter().chain([Y | UP | RT, LEFT_STICK]) {
            assert_eq!(parse(&text(chord)), Some(chord), "{}", text(chord));
        }
        assert_eq!(text(0), "off");
        assert_eq!(text(VIEW | MENU), "menu+view");
        assert_eq!(label(Y | UP, true), "△ + ↑");
        assert_eq!(label(Y | UP, false), "Y + ↑");
        assert_eq!(label(VIEW | MENU, true), "Options + Create");
        assert_eq!(label(LEFT_SHOULDER | RIGHT_SHOULDER | VIEW, false), "View + LB + RB");
        assert_eq!(label(0, false), "");
    }

    #[test]
    fn the_presets_are_usable_and_the_menus_own_buttons_alone_are_not() {
        assert!(PRESETS.iter().all(|&c| usable(c)));
        assert!(PRESETS.contains(&DEFAULT));
        // One button alone never (it would be the title's no more), nor four.
        for refused in [A, B, UP, DOWN, LEFT, RIGHT, Y, MENU, RIGHT_STICK, RT, 0, A | B | X | Y, Y | GUIDE, 0x2_0000] {
            assert!(!usable(refused), "{refused:#x}");
        }
        for fine in [A | UP, LT | RT, B | DOWN, Y | UP | RT, LEFT_STICK | RIGHT_STICK] {
            assert!(usable(fine), "{fine:#x}");
        }
        assert!(HOLDS.contains(&DEFAULT_HOLD_MS));
    }

    #[test]
    fn a_whole_chord_held_opens_once_and_none_of_it_reaches_the_title() {
        let chord = Y | UP;
        let mut phase = Phase::Idle;
        // Pressed together, with a stick's button besides: held back, the rest given.
        let out = step(&mut phase, chord | A, 0, chord, HOLD, false);
        assert_eq!(out, Out { pass: A, fire: false });
        // Made at the hold, once; held back all the while, and after.
        let (out, fired) = hold_for(&mut phase, chord, 8, HOLD + 200, chord);
        assert!(fired);
        assert_eq!(out.pass & chord, 0);
        let mut fires = 0;
        for t in (HOLD + 300..HOLD + 1000).step_by(8) {
            let out = step(&mut phase, chord, t, chord, HOLD, false);
            assert_eq!(out.pass & chord, 0);
            fires += u32::from(out.fire);
        }
        assert_eq!(fires, 0);
        // Let go: nothing is given late, and the next chord is made again.
        assert_eq!(step(&mut phase, 0, 2000, chord, HOLD, false), Out { pass: 0, fire: false });
        assert_eq!(phase, Phase::Idle);
        let (_, fired) = hold_for(&mut phase, chord, 3000, HOLD + 20, chord);
        assert!(fired);
    }

    #[test]
    fn one_button_then_the_other_within_the_window_is_the_chord_too() {
        let chord = VIEW | MENU;
        let mut phase = Phase::Idle;
        // The first button, alone for 100 ms: held back (no map, no pause).
        let (out, _) = hold_for(&mut phase, VIEW, 0, 100, chord);
        assert_eq!(out.pass, 0);
        let (out, fired) = hold_for(&mut phase, chord, 104, HOLD + 8, chord);
        assert!(fired);
        assert_eq!(out.pass, 0);
    }

    #[test]
    fn a_tap_of_one_button_of_the_chord_still_reaches_the_title() {
        let chord = Y | UP;
        let mut phase = Phase::Idle;
        assert_eq!(step(&mut phase, Y, 0, chord, HOLD, false).pass, 0);
        assert_eq!(step(&mut phase, Y, 8, chord, HOLD, false).pass, 0);
        // Let go: given now, and for a few readings more.
        assert_eq!(step(&mut phase, 0, 16, chord, HOLD, false).pass, Y);
        assert_eq!(step(&mut phase, 0, 24, chord, HOLD, false).pass, Y);
        assert_eq!(step(&mut phase, 0, 16 + REPLAY_MS, chord, HOLD, false).pass, 0);
        assert_eq!(phase, Phase::Idle);
    }

    #[test]
    fn one_button_of_the_chord_held_long_is_given_on_and_the_rest_coming_late_still_makes_it() {
        let chord = Y | UP;
        let mut phase = Phase::Idle;
        let (out, _) = hold_for(&mut phase, Y, 0, WINDOW_MS + 8, chord);
        assert_eq!(out.pass, Y);
        assert_eq!(phase, Phase::Free);
        // The other comes while it is held: both held back, made at the hold.
        assert_eq!(step(&mut phase, Y | UP, 200, chord, HOLD, false), Out { pass: 0, fire: false });
        let (out, fired) = hold_for(&mut phase, Y | UP, 208, HOLD, chord);
        assert_eq!((out.pass, fired), (0, true));
        assert_eq!(step(&mut phase, 0, 1300, chord, HOLD, false).pass, 0);
        assert_eq!(phase, Phase::Idle);
        // Alone and let go, it never made one.
        let (_, fired) = hold_for(&mut phase, Y, 2000, 1000, chord);
        assert!(!fired);
    }

    #[test]
    fn the_bumpers_held_first_then_view_late_make_lb_rb_view() {
        let chord = LEFT_SHOULDER | RIGHT_SHOULDER | VIEW;
        let mut phase = Phase::Idle;
        // The bumpers, held past the window: the title's (to aim, to cover).
        let (out, _) = hold_for(&mut phase, LEFT_SHOULDER | RIGHT_SHOULDER, 0, 400, chord);
        assert_eq!(out.pass, LEFT_SHOULDER | RIGHT_SHOULDER);
        // View comes: the three held back, and the menu opens at the hold.
        let (out, fired) = hold_for(&mut phase, chord, 408, HOLD + 8, chord);
        assert_eq!((out.pass, fired), (0, true));
    }

    #[test]
    fn three_buttons_one_after_the_other_each_within_the_window_make_the_chord() {
        let chord = LEFT_SHOULDER | RIGHT_SHOULDER | VIEW;
        let mut phase = Phase::Idle;
        let (out, _) = hold_for(&mut phase, LEFT_SHOULDER, 0, 120, chord);
        assert_eq!(out.pass, 0);
        // 240 ms after the first, 120 after the second: still held back.
        let (out, _) = hold_for(&mut phase, LEFT_SHOULDER | RIGHT_SHOULDER, 128, 120, chord);
        assert_eq!(out.pass, 0);
        let (out, fired) = hold_for(&mut phase, chord, 256, HOLD + 8, chord);
        assert_eq!((out.pass, fired), (0, true));
    }

    #[test]
    fn a_chord_let_go_before_its_hold_opens_nothing_and_leaks_nothing() {
        let chord = VIEW | MENU;
        let mut phase = Phase::Idle;
        let (out, fired) = hold_for(&mut phase, chord, 0, HOLD / 2, chord);
        assert_eq!((out.pass, fired), (0, false));
        // One let go: the other stays held back until it is let go too.
        let (out, fired) = hold_for(&mut phase, MENU, HOLD / 2 + 8, 400, chord);
        assert_eq!((out.pass, fired), (0, false));
        assert_eq!(step(&mut phase, 0, 1000, chord, HOLD, false).pass, 0);
        assert_eq!(phase, Phase::Idle);
    }

    #[test]
    fn held_back_has_a_limit_and_no_chord_holds_nothing() {
        let chord = VIEW | MENU;
        let mut phase = Phase::Idle;
        let (_, fired) = hold_for(&mut phase, chord, 0, HOLD + 8, chord);
        assert!(fired);
        // The whole chord kept held: held back past the limit, made no more.
        let (out, fired) = hold_for(&mut phase, chord, HOLD + 16, SWALLOW_MAX_MS + 100, chord);
        assert_eq!((out.pass, fired), (0, false));
        // A part of it kept past the limit: the title's again.
        let at = HOLD + SWALLOW_MAX_MS + 200;
        assert_eq!(step(&mut phase, MENU, at, chord, HOLD, false).pass, MENU);
        assert_eq!(phase, Phase::Free);
        // Off: everything goes through, always.
        let mut phase = Phase::Idle;
        assert_eq!(step(&mut phase, VIEW | MENU, 0, 0, HOLD, false), Out { pass: VIEW | MENU, fire: false });
        // Held 0 ms: made as soon as all of it is down.
        let mut phase = Phase::Idle;
        assert!(step(&mut phase, Y | UP, 0, Y | UP, 0, false).fire);
    }

    #[test]
    fn while_the_menu_is_open_the_chord_held_long_never_reaches_it() {
        // △ + ↑ opened the menu and is kept held past the limit, then △ is let
        // go: neither △ (its RESTART) nor ↑ reaches the menu until both are.
        let chord = Y | UP;
        let mut phase = Phase::Idle;
        let (_, fired) = hold_for(&mut phase, chord, 0, HOLD + 8, chord);
        assert!(fired);
        let mut t = HOLD + 16;
        while t < HOLD + SWALLOW_MAX_MS + 500 {
            assert_eq!(step(&mut phase, chord, t, chord, HOLD, true).pass, 0);
            t += 8;
        }
        assert_eq!(step(&mut phase, UP, t, chord, HOLD, true).pass, 0);
        assert_eq!(step(&mut phase, 0, t + 8, chord, HOLD, true).pass, 0);
        assert_eq!(phase, Phase::Idle);
    }

    #[test]
    fn the_triggers_are_buttons_of_a_chord_and_axes_to_the_title() {
        let mut pad = PadState { buttons: Y, left_trigger: 0.9, right_trigger: 0.2, ..PadState::default() };
        assert_eq!(bits_of(&pad), Y | LT);
        // Held back: the trigger rests; given back: whole.
        give(&mut pad, Y | LT, Y);
        assert_eq!((pad.buttons, pad.left_trigger, pad.right_trigger), (Y, 0.0, 0.2));
        give(&mut pad, Y, Y | LT);
        assert_eq!((pad.buttons, pad.left_trigger), (Y, 1.0));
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
    /// M-C1, C12: the Guide/PS button held half a second opens the menu,
    /// alone as a preset or besides the chord, and never reaches the title.
    #[test]
    fn preset_segurar_guide() {
        assert!(PRESETS.contains(&GUIDE) && usable(GUIDE));
        assert_eq!(parse("ps"), Some(GUIDE));
        assert_eq!(parse(&text(GUIDE)), Some(GUIDE));
        assert_eq!(label(GUIDE, true), "PS");
        assert_eq!(label(GUIDE, false), "Guide");
        // As the chord: at least half a second, whatever the hold.
        assert_eq!(chord_hold(GUIDE, 0), GUIDE_HOLD_MS);
        assert_eq!(chord_hold(GUIDE, 1000), 1000);
        assert_eq!(chord_hold(VIEW | MENU, 0), 0);
        let mut phase = Phase::Idle;
        let mut fired_at = None;
        let mut t = 0;
        while t <= 800 {
            let out = step(&mut phase, GUIDE, t, GUIDE, chord_hold(GUIDE, 300), false);
            assert_eq!(out.pass & GUIDE, 0, "the chord's own bit is held back");
            if out.fire {
                assert!(fired_at.is_none(), "once a hold");
                fired_at = Some(t);
            }
            t += 8;
        }
        assert!(fired_at.is_some_and(|at| (GUIDE_HOLD_MS..GUIDE_HOLD_MS + 8).contains(&at)), "{fired_at:?}");
        // A tap opens nothing.
        let mut phase = Phase::Idle;
        assert!(!(0..=200).step_by(8).any(|t| guide_step(&mut phase, GUIDE, t, false)));
        assert!(!guide_step(&mut phase, 0, 208, false));
        // Besides another chord: made at the half second, once until let go.
        let mut phase = Phase::Idle;
        let fired: Vec<u64> = (0..=1600).step_by(8).filter(|&t| guide_step(&mut phase, GUIDE | A, t, false)).collect();
        assert_eq!(fired.len(), 1);
        assert!(!guide_step(&mut phase, 0, 1608, false));
        assert!((1616..=1616 + GUIDE_HOLD_MS + 8).step_by(8).any(|t| guide_step(&mut phase, GUIDE, t, false)));
        // Given on, the pad never has the bit.
        let mut pad = PadState { buttons: GUIDE | A, ..Default::default() };
        let bits = bits_of(&pad);
        assert_eq!(bits, GUIDE | A);
        give(&mut pad, bits, bits);
        assert_eq!(pad.buttons, A);
    }
}
