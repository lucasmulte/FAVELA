//! Frame generation that follows the game: how many pictures are made to each of the engine's frames is chosen so that what is shown reaches a target,
//! the screen's own rate or one the player names (`frame_generation_target`), with the fewest pictures made. FAVELA's, brought over from its engine
//! (`crates/larp-gpu/src/dlssfg.rs`, GPL-3.0-or-later); the measure and the choice are in [`measure`], as they stand there.
//!
//! Two words of `frame_generation` ask for it:
//!
//! * `dynamic`: the choice is ours, for any generator, up to what that one makes on this card.
//! * `dynamic_nvidia`: NVIDIA's own Dynamic Multi Frame Generation, which only Streamline has, where its library says that this card and driver do it
//!   (`bIsDynamicMFGSupported`: RTX 50, driver 595.41 or later). It chooses by itself then. Anywhere else, or once it was refused, ours runs.
//!
//! Nothing here runs while neither is asked for but one look at a number for each present.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::generate::{Generator, MOST_BY_DLSS as MOST};
use measure::Dynamic;

mod measure;

/// The values of `frame_generation` for the two, above any count.
pub(crate) const OURS: u32 = 100;
pub(crate) const NVIDIAS: u32 = 101;

/// The screen's rate is asked for again after so long: a window can be moved to another.
const LOOKS: Duration = Duration::from_secs(5);

/// What is asked for: 0 neither, else [`OURS`] or [`NVIDIAS`].
static KIND: AtomicU32 = AtomicU32::new(0);
/// So many to a frame now, by our choice.
static COUNT: AtomicU32 = AtomicU32::new(1);
/// Frames a second to reach (0: the screen's).
static TARGET: AtomicU32 = AtomicU32::new(0);
/// Streamline says NVIDIA's is there; and it was refused in this run, which counts whatever is said later.
static THERE: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicBool = AtomicBool::new(false);

struct Follows {
    dynamic: Dynamic,
    /// The screen of which window, its rate, and when that was asked.
    screen: Option<(usize, Option<f64>, Instant)>,
}

static FOLLOWS: Mutex<Follows> = Mutex::new(Follows { dynamic: Dynamic::new(), screen: None });

/// The setting says `value`: how many are to be asked for with it (one at least where the number follows the game).
pub(super) fn ask(value: u32) -> u32 {
    let kind = if matches!(value, OURS | NVIDIAS) { value } else { 0 };
    if KIND.swap(kind, Relaxed) != kind {
        COUNT.store(1, Relaxed);
        FOLLOWS.lock().unwrap_or_else(PoisonError::into_inner).dynamic = Dynamic::new();
    }
    if kind == 0 { value.min(MOST) } else { 1 }
}

/// `frame_generation_target`: frames a second, 0 or none: what the screen shows.
pub(crate) fn ask_target(fps: Option<f64>) {
    TARGET.store(fps.map_or(0, |fps| fps.clamp(0.0, 1000.0) as u32), Relaxed);
}

/// The number of generated pictures follows the game.
pub(crate) fn follows() -> bool {
    KIND.load(Relaxed) != 0
}

/// How many there are to be to a frame by `who`, where the number follows the game.
pub(super) fn count(who: Generator) -> Option<u32> {
    match KIND.load(Relaxed) {
        0 => None,
        // (It takes the card's most as a limit and chooses below it.)
        _ if nvidias_by(who) => Some(MOST),
        _ => Some(COUNT.load(Relaxed)),
    }
}

/// NVIDIA's own is asked for, can be had and was not refused.
fn nvidias_by(who: Generator) -> bool {
    KIND.load(Relaxed) == NVIDIAS && who == Generator::Dlss && THERE.load(Relaxed) && !REFUSED.load(Relaxed) && super::streamline::active()
}

/// The same for whoever is chosen now: how many are shown is NVIDIA's affair then, and no fault of anybody.
pub(super) fn nvidias() -> bool {
    KIND.load(Relaxed) == NVIDIAS && nvidias_by(super::generate::asked().1)
}

/// The rate Streamline is told with NVIDIA's (0: the screen's, which it finds by itself). None: that one does not run.
pub(super) fn toward_nvidia() -> Option<u32> {
    nvidias().then(|| TARGET.load(Relaxed))
}

/// What Streamline says of NVIDIA's with each answer: it may say so only after DLSS's pictures were on for the first time.
pub(super) fn nvidias_there(there: bool) {
    if there && !THERE.swap(true, Relaxed) {
        tracing::info!("frame generation: this card and driver have NVIDIA's Dynamic Multi Frame Generation (frame_generation = dynamic_nvidia)");
    }
}

pub(super) fn nvidias_refused() {
    if !REFUSED.swap(true, Relaxed) {
        tracing::warn!("frame generation: Streamline refuses NVIDIA's Dynamic Multi Frame Generation; ours chooses how many pictures there are from the next frame on");
    }
}

/// The engine presents a frame into `window`: the measure, and with it another number now and then. `most`: what the generator makes to a frame here.
/// On the thread that presents, once a frame, before the number is read for that frame.
pub(super) fn presents(window: Option<usize>, most: impl FnOnce() -> u32) {
    if KIND.load(Relaxed) == 0 || nvidias() {
        return;
    }
    let most = most();
    let now = Instant::now();
    let mut guard = FOLLOWS.lock().unwrap_or_else(PoisonError::into_inner);
    let of = &mut *guard;
    let hertz = match (window, of.screen) {
        (Some(window), Some((of, hertz, when))) if of == window && now.saturating_duration_since(when) < LOOKS => hertz,
        (Some(window), _) => {
            let hertz = super::refresh::mode_of(window).map(|(_, hertz)| f64::from(hertz));
            of.screen = Some((window, hertz, now));
            hertz
        }
        (None, _) => None,
    };
    let asked = TARGET.load(Relaxed);
    let Some(change) = of.dynamic.presented(now, measure::target(asked, hertz), most) else { return };
    COUNT.store(change.to.clamp(1, MOST), Relaxed);
    drop(guard);
    let held = if measure::held_to_monitor(asked, hertz) { ", the screen's most" } else { "" };
    tracing::info!("frame generation: dynamic: {}x from here on: {:.1} frames a second of the game's toward {:.0}{held}", change.to + 1, change.rate, change.target);
}

/// For the menu, behind how frame generation stands.
pub(super) fn words() -> Option<String> {
    let target = || match TARGET.load(Relaxed) {
        0 => "the screen's rate".to_owned(),
        fps => format!("{fps} FPS"),
    };
    match KIND.load(Relaxed) {
        0 => None,
        NVIDIAS if nvidias() => Some(format!(" (NVIDIA's dynamic, toward {})", target())),
        NVIDIAS => Some(format!(" (dynamic, toward {}; NVIDIA's own is not there)", target())),
        _ => {
            let rate = FOLLOWS.lock().unwrap_or_else(PoisonError::into_inner).dynamic.rate();
            Some(format!(" (dynamic, toward {}{})", target(), rate.map_or(String::new(), |fps| format!(", the game at {fps:.0}"))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (One test for all of it: the settings are the program's.)
    #[test]
    fn a_number_is_a_number_and_the_two_words_follow_the_game() {
        assert_eq!([0, 1, 5, 6, 99].map(ask), [0, 1, 5, MOST, MOST]);
        assert_eq!(count(Generator::Fsr), None);
        assert_eq!(words(), None);
        // Nobody measures while neither is asked for.
        presents(None, || panic!("nothing is asked of the generator"));

        assert_eq!((ask(OURS), count(Generator::Dlss), count(Generator::Fsr)), (1, Some(1), Some(1)));
        ask_target(Some(120.0));
        assert!(words().unwrap().contains("120 FPS"));
        // The first present only begins the measure.
        presents(None, || 5);
        assert_eq!(count(Generator::Dlss), Some(1));

        // Without Streamline NVIDIA's own never runs, whatever was said of it: ours does.
        assert_eq!(ask(NVIDIAS), 1);
        nvidias_there(true);
        assert_eq!((count(Generator::Dlss), toward_nvidia()), (Some(1), None));
        assert!(words().unwrap().contains("NVIDIA's own is not there"));
        ask_target(None);
        assert!(words().unwrap().contains("the screen's rate"));
        assert_eq!(ask(0), 0);
        assert_eq!(count(Generator::Dlss), None);
    }
}
