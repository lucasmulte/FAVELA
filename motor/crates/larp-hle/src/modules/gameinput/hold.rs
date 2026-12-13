//! One button of a pad held alone for a while (FAVELA 2026-12-13): the
//! small window of mods' shortcut (`crate::mods_janela`), View/Select or
//! Menu/Start held 0.5 s to 1.5 s. The button is held back from the title
//! while it may become the shortcut:
//!
//! - let go before its time, it is given to the title as the tap it was
//!   (for [`super::chord::REPLAY_MS`] after it is let go: View still opens
//!   the map, Menu still pauses);
//! - held its time, the shortcut is made and the button is never given,
//!   until it is let go;
//! - another button pressed meanwhile (a chord of the title's or the F10
//!   menu's), it is given on at once and left alone until let go.
//!
//! The same idea as the F10 chord's holding back (`chord.rs`); the code is
//! ours.

use std::sync::Mutex;

use super::chord::{ALL, REPLAY_MS, bits_of, now_ms};
use super::{PADS, PadState};

/// Where a pad stands with the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// Held alone since `since`, held back.
    Waiting { since: u64 },
    /// Made: held back until let go.
    Made,
    /// Tapped and let go: given until `until`.
    Replay { until: u64 },
    /// Pressed with another: given on until let go.
    Free,
}

/// What a reading becomes: what is given on, and whether the shortcut was
/// made at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Out {
    pub pass: u32,
    pub fire: bool,
}

/// One reading, `bits` held at `now` (ms), for `button` held `hold` ms.
pub fn step(phase: &mut Phase, bits: u32, now: u64, button: u32, hold: u64) -> Out {
    let given = Out { pass: bits, fire: false };
    if button == 0 {
        *phase = Phase::Idle;
        return given;
    }
    let down = bits & button != 0;
    let others = bits & ALL & !button != 0;
    let hidden = Out { pass: bits & !button, fire: false };
    match *phase {
        Phase::Idle => start(phase, bits, now, button),
        Phase::Replay { until } => {
            if now < until {
                Out { pass: bits | button, fire: false }
            } else {
                *phase = Phase::Idle;
                start(phase, bits, now, button)
            }
        }
        Phase::Waiting { since } => {
            if !down {
                *phase = Phase::Replay { until: now + REPLAY_MS };
                Out { pass: bits | button, fire: false }
            } else if others {
                *phase = Phase::Free;
                given
            } else if now.saturating_sub(since) >= hold {
                *phase = Phase::Made;
                Out { pass: hidden.pass, fire: true }
            } else {
                hidden
            }
        }
        Phase::Made => {
            if down {
                hidden
            } else {
                *phase = Phase::Idle;
                given
            }
        }
        Phase::Free => {
            if !down {
                *phase = Phase::Idle;
            }
            given
        }
    }
}

fn start(phase: &mut Phase, bits: u32, now: u64, button: u32) -> Out {
    if bits & button == 0 {
        return Out { pass: bits, fire: false };
    }
    if bits & ALL & !button != 0 {
        *phase = Phase::Free;
        return Out { pass: bits, fire: false };
    }
    *phase = Phase::Waiting { since: now };
    Out { pass: bits & !button, fire: false }
}

static PHASES: Mutex<[Phase; PADS]> = Mutex::new([Phase::Idle; PADS]);

/// The host's pads at a poll: `button` (0: none) held back as [`step`]
/// says, for `hold_ms`. True if the shortcut was made on one of them.
pub(super) fn filter(pads: &mut [Option<PadState>; PADS], button: u32, hold_ms: u32) -> bool {
    let mut phases = PHASES.lock().unwrap_or_else(|e| e.into_inner());
    if button == 0 {
        *phases = [Phase::Idle; PADS];
        return false;
    }
    let now = now_ms();
    let mut fired = false;
    for (slot, phase) in pads.iter_mut().zip(phases.iter_mut()) {
        let Some(pad) = slot.as_mut() else {
            *phase = Phase::Idle;
            continue;
        };
        let bits = bits_of(pad);
        let out = step(phase, bits, now, button, u64::from(hold_ms));
        fired |= out.fire;
        pad.buttons = (pad.buttons & !button) | (out.pass & button);
    }
    fired
}

#[cfg(test)]
mod tests {
    use super::super::{A, MENU, VIEW};
    use super::*;

    /// The readings `held` (one every 8 ms from 0), for View held 500 ms:
    /// what the title got of View at each, and when the shortcut was made.
    fn run(held: &[u32]) -> (Vec<bool>, Vec<usize>) {
        let mut phase = Phase::Idle;
        let mut given = Vec::new();
        let mut made = Vec::new();
        for (n, &bits) in held.iter().enumerate() {
            let out = step(&mut phase, bits, n as u64 * 8, VIEW, 500);
            given.push(out.pass & VIEW != 0);
            if out.fire {
                made.push(n);
            }
        }
        (given, made)
    }

    #[test]
    fn a_short_tap_goes_to_the_game_after_it_is_let_go() {
        let mut held = vec![VIEW; 10];
        held.extend([0; 10]);
        let (given, made) = run(&held);
        assert!(made.is_empty(), "a tap is no shortcut");
        assert!(given[..10].iter().all(|g| !g), "held back while it may still be the shortcut");
        assert!(given[10], "given as the tap it was, once let go");
        assert!(given[10..15].iter().all(|g| *g), "for {REPLAY_MS} ms");
        assert!(!given[19]);
    }

    #[test]
    fn held_its_time_it_opens_and_never_reaches_the_game() {
        let mut held = vec![VIEW; 100];
        held.extend([0; 5]);
        let (given, made) = run(&held);
        assert_eq!(made, [63], "at 500 ms (reading 63, 504 ms)");
        assert!(given.iter().all(|g| !g), "the game never sees it");
    }

    #[test]
    fn with_another_button_it_is_the_game_s_at_once() {
        let mut held = vec![VIEW; 3];
        held.extend([VIEW | A; 100]);
        let (given, made) = run(&held);
        assert!(made.is_empty());
        assert!(given[3..].iter().all(|g| *g), "given on with the other button");
        // Pressed together from the start: never held back.
        let (given, made) = run(&[VIEW | MENU; 80]);
        assert!(made.is_empty() && given.iter().all(|g| *g));
    }

    #[test]
    fn other_buttons_pass_untouched_and_none_is_none() {
        let mut phase = Phase::Idle;
        assert_eq!(step(&mut phase, A, 0, VIEW, 500), Out { pass: A, fire: false });
        assert_eq!(step(&mut phase, VIEW, 0, 0, 500), Out { pass: VIEW, fire: false });
        assert_eq!(phase, Phase::Idle);
    }

    #[test]
    fn start_menu_held_works_the_same() {
        let mut phase = Phase::Idle;
        let mut fired = 0;
        for n in 0..200u64 {
            let out = step(&mut phase, MENU, n * 8, MENU, 1000);
            assert_eq!(out.pass & MENU, 0);
            fired += usize::from(out.fire);
        }
        assert_eq!(fired, 1, "once per hold");
    }
}
