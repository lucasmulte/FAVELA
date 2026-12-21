//! FAVELA (20/12): how the pad's sticks feel, as the player chose (F10 >
//! Controle, the launcher's Controle tab): each stick's dead zone, and the
//! right stick's curve, sensitivity and up and down swapped. With nothing
//! chosen a reading goes to the title as it came, bit for bit.
//!
//! The title has a dead zone of its own on the right stick, about
//! [`GAME_DEAD`] of the way (measured by Darner for the mouse,
//! `mouse::stick`). A zone chosen here takes its place: past it the stick
//! starts at the title's edge, so that 5 % is 5 % of the way and not 5 % more.
//! The left stick's own zone in the title is not known, so there the choice
//! only adds to it.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use super::PadState;
use crate::mousehook;

/// The right stick's dead zone in the title, as a part of the way.
const GAME_DEAD: f32 = 0.24;
/// No dead zone chosen.
const NONE: u8 = u8::MAX;
/// The widest one.
const MOST_DEAD: u8 = 50;

static DEAD_LEFT: AtomicU8 = AtomicU8::new(NONE);
static DEAD_RIGHT: AtomicU8 = AtomicU8::new(NONE);
static CURVE: AtomicU8 = AtomicU8::new(0);
/// The sensitivity's bits (1.0).
static LOOK: AtomicU32 = AtomicU32::new(0x3F80_0000);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static NATIVE_SOURCE: AtomicBool = AtomicBool::new(false);

/// How the right stick's way out becomes speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    Linear,
    /// Slower near the middle.
    Smooth,
    /// Slower still: fine aim, the same top speed.
    Precise,
}

/// What is chosen now.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Feel {
    /// Parts of the way; `None`: the title's own.
    dead_left: Option<f32>,
    dead_right: Option<f32>,
    curve: Curve,
    look: f32,
    invert_y: bool,
}

impl Feel {
    const PLAIN: Self = Self { dead_left: None, dead_right: None, curve: Curve::Linear, look: 1.0, invert_y: false };

    fn now() -> Self {
        let dead = |of: &AtomicU8| Some(of.load(Ordering::Relaxed)).filter(|&p| p != NONE).map(|p| f32::from(p) / 100.0);
        Self {
            dead_left: dead(&DEAD_LEFT),
            dead_right: dead(&DEAD_RIGHT),
            curve: match CURVE.load(Ordering::Relaxed) {
                1 => Curve::Smooth,
                2 => Curve::Precise,
                _ => Curve::Linear,
            },
            look: f32::from_bits(LOOK.load(Ordering::Relaxed)),
            invert_y: INVERT_Y.load(Ordering::Relaxed),
        }
    }
}

fn set_dead(of: &AtomicU8, percent: Option<u8>) {
    of.store(percent.map_or(NONE, |p| p.min(MOST_DEAD)), Ordering::Relaxed);
}

/// The left stick's dead zone in percent; `None`: the title's own alone.
pub fn set_dead_left(percent: Option<u8>) {
    set_dead(&DEAD_LEFT, percent);
}

/// The right stick's dead zone in percent; `None`: the title's own.
pub fn set_dead_right(percent: Option<u8>) {
    set_dead(&DEAD_RIGHT, percent);
}

pub fn set_curve(curve: Curve) {
    CURVE.store(curve as u8, Ordering::Relaxed);
}

/// The right stick's sensitivity, a multiplier (0.25 to 3).
pub fn set_look(mult: f32) {
    if mult.is_finite() {
        LOOK.store(mult.clamp(0.25, 3.0).to_bits(), Ordering::Relaxed);
    }
}

/// The right stick's up and down swapped (not in the title's menus and its
/// weapon wheel).
pub fn set_invert_y(on: bool) {
    INVERT_Y.store(on, Ordering::Relaxed);
}

/// Pads read through Windows (XInput, and the PlayStation pads' own reports)
/// and not through SDL: read once, as the title makes its input.
pub fn set_native_source(on: bool) {
    NATIVE_SOURCE.store(on, Ordering::Relaxed);
}

pub(super) fn native_source() -> bool {
    NATIVE_SOURCE.load(Ordering::Relaxed)
}

/// A pad's reading as the title is to have it.
pub(super) fn shaped(pad: PadState) -> PadState {
    let mut feel = Feel::now();
    if feel == Feel::PLAIN {
        return pad;
    }
    if feel.invert_y && (mousehook::menu_or_paused_cause().is_some() || mousehook::is_radial_wheel_active()) {
        feel.invert_y = false;
    }
    shape(pad, feel)
}

/// [`shaped`] with the choices given. Pure.
fn shape(pad: PadState, feel: Feel) -> PadState {
    let (left_x, left_y) = match feel.dead_left {
        Some(dead) => along(pad.left_x, pad.left_y, |way| past(way, dead)),
        None => (pad.left_x, pad.left_y),
    };
    let (right_x, mut right_y) = if feel.dead_right.is_some() || feel.curve != Curve::Linear || feel.look != 1.0 {
        along(pad.right_x, pad.right_y, |way| {
            let way = past(way, feel.dead_right.unwrap_or(GAME_DEAD));
            if way <= 0.0 {
                return 0.0;
            }
            let way = match feel.curve {
                Curve::Linear => way,
                Curve::Smooth => way.powf(1.5),
                Curve::Precise => way * way,
            };
            GAME_DEAD + (1.0 - GAME_DEAD) * (way * feel.look).min(1.0)
        })
    } else {
        (pad.right_x, pad.right_y)
    };
    if feel.invert_y {
        right_y = 0.0 - right_y;
    }
    PadState { left_x, left_y, right_x, right_y, ..pad }
}

/// How far past `dead` a stick `way` out is, of what is left. Pure.
fn past(way: f32, dead: f32) -> f32 {
    ((way - dead) / (1.0 - dead)).clamp(0.0, 1.0)
}

/// A stick's point moved along its own direction to `to` of its way out.
fn along(x: f32, y: f32, to: impl Fn(f32) -> f32) -> (f32, f32) {
    let way = x.hypot(y);
    if way <= f32::EPSILON {
        return (0.0, 0.0);
    }
    let gain = to(way.min(1.0)) / way;
    ((x * gain).clamp(-1.0, 1.0), (y * gain).clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(left: (f32, f32), right: (f32, f32)) -> PadState {
        PadState { left_x: left.0, left_y: left.1, right_x: right.0, right_y: right.1, buttons: 7, left_trigger: 0.3, ..Default::default() }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn nothing_chosen_changes_nothing() {
        for p in [pad((0.0, 0.0), (0.0, 0.0)), pad((0.0039, -0.0039), (0.1, 0.2)), pad((1.0, 1.0), (-1.0, 0.7))] {
            assert_eq!(shape(p, Feel::PLAIN), p);
        }
    }

    #[test]
    fn a_dead_zone_holds_still_and_then_runs_to_the_end() {
        let feel = Feel { dead_left: Some(0.2), dead_right: Some(0.1), ..Feel::PLAIN };
        let rest = shape(pad((0.15, 0.1), (0.06, -0.05)), feel);
        assert_eq!((rest.left_x, rest.left_y, rest.right_x, rest.right_y), (0.0, 0.0, 0.0, 0.0));
        assert_eq!((rest.buttons, rest.left_trigger), (7, 0.3), "the rest of the pad is as it was");
        let full = shape(pad((0.0, -1.0), (1.0, 0.0)), feel);
        assert!(near(full.left_y, -1.0) && near(full.right_x, 1.0));
        let half = shape(pad((0.6, 0.0), (0.0, 0.0)), feel);
        assert!(near(half.left_x, 0.5), "half of what is past the zone: {}", half.left_x);
        // Just past the right stick's zone the title moves at once: its own zone is cleared.
        let just = shape(pad((0.0, 0.0), (0.11, 0.0)), feel);
        assert!(just.right_x > GAME_DEAD && just.right_x < GAME_DEAD + 0.03, "{}", just.right_x);
    }

    #[test]
    fn the_direction_is_kept() {
        let feel = Feel { dead_right: Some(0.05), curve: Curve::Precise, look: 1.5, ..Feel::PLAIN };
        let p = shape(pad((0.0, 0.0), (0.3, 0.4)), feel);
        assert!(near(p.right_y / p.right_x, 0.4 / 0.3));
    }

    #[test]
    fn the_curves_slow_the_middle_and_keep_the_top() {
        let at = |curve, way| shape(pad((0.0, 0.0), (way, 0.0)), Feel { dead_right: Some(0.0), curve, ..Feel::PLAIN }).right_x;
        assert!(at(Curve::Precise, 0.5) < at(Curve::Smooth, 0.5) && at(Curve::Smooth, 0.5) < at(Curve::Linear, 0.5));
        for curve in [Curve::Linear, Curve::Smooth, Curve::Precise] {
            assert!(near(at(curve, 1.0), 1.0));
            let mut last = 0.0;
            for i in 1..=100 {
                let now = at(curve, i as f32 / 100.0);
                assert!(now >= last, "{curve:?} at {i}");
                last = now;
            }
        }
    }

    #[test]
    fn the_sensitivity_alone_keeps_the_titles_zone_and_the_top() {
        let feel = |look| Feel { look, ..Feel::PLAIN };
        let at = |look, way| shape(pad((0.0, 0.0), (way, 0.0)), feel(look)).right_x;
        assert_eq!(at(2.0, 0.2), 0.0, "inside the title's own zone");
        assert!(at(2.0, 0.5) > at(1.0, 0.5) && at(0.5, 0.5) < at(1.0, 0.5));
        assert!(near(at(2.0, 0.9), 1.0), "never past the end");
    }

    #[test]
    fn up_and_down_swap_on_the_right_stick_alone() {
        let p = shape(pad((0.2, 0.6), (0.1, 0.6)), Feel { invert_y: true, ..Feel::PLAIN });
        assert_eq!((p.left_x, p.left_y, p.right_x, p.right_y), (0.2, 0.6, 0.1, -0.6));
    }
}
