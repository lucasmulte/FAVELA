//! FAVELA (19/12): the title's frame followed by its number from the game
//! tick that makes it to its present (`LARP_FRAME_CHAIN=1`, or with
//! `LARP_CARD_TIMES`/`_LITE` or `LARP_HITCH_LEDGER`; nothing otherwise), where Reflex numbers the
//! frames ([`crate::reflex`]).
//!
//! `crate::framewaits` tells when in the frame draws are recorded and
//! submissions made, but not what the frame stood for before its first draw.
//! That stretch has three owners: the driver's sleep before the tick, the
//! title's update with its wait for the render thread (both end where the
//! frame heaps flip), and the hand-over between threads. The driver's sleep
//! is the one that is ours to shorten (`LARP_REFLEX_SLEEP_MOST_US`), and it
//! is worth shortening only where the card then stands empty.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// A place in a frame's life, in their order.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum At {
    /// The update thread comes to the tick, before the driver's sleep.
    Tick,
    /// The sleep is over: the simulation starts.
    Simulation,
    /// The frame heaps flip: the render thread may begin the frame.
    Built,
    /// The render thread posts the frame's token.
    Posted,
    /// The submit thread begins the frame.
    Submit,
    /// The title presents.
    Present,
}

const PLACES: usize = 6;
/// Frames followed at once (a few are between a tick and its present).
const FRAMES: usize = 16;

/// The frame number each row is of, and its times in nanoseconds (0: not
/// passed).
static OF: [AtomicU64; FRAMES] = [const { AtomicU64::new(0) }; FRAMES];
static TIMES: [[AtomicU64; PLACES]; FRAMES] = [const { [const { AtomicU64::new(0) }; PLACES] }; FRAMES];
/// When the last present of any frame began.
static PRESENT: AtomicU64 = AtomicU64::new(0);
/// The present before a frame's flip, to the flip: sum, and flips counted.
static AFTER_PRESENT: AtomicI64 = AtomicI64::new(0);
static FLIPS: AtomicU64 = AtomicU64::new(0);

/// The steps between the places, and the longest of each, since the last line.
#[derive(Default, Clone, Copy)]
struct Sums {
    frames: u64,
    steps: [u64; PLACES - 1],
    longest: [u64; PLACES - 1],
}

/// The steps of the last frame that passed every place, taken by
/// [`last`].
static LAST: Mutex<Option<[u64; PLACES - 1]>> = Mutex::new(None);

/// The steps of the frame presented last, in nanoseconds; none if it missed
/// a place, or they were taken already (`crate::hitch`).
pub(crate) fn last() -> Option<[u64; PLACES - 1]> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

static SUMS: Mutex<Sums> = Mutex::new(Sums { frames: 0, steps: [0; PLACES - 1], longest: [0; PLACES - 1] });

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_FRAME_CHAIN") || crate::cardzones::times() || crate::hitch::on())
}

/// Nanoseconds since the first look at the clock here, never 0.
pub(crate) fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

/// Frame `frame` (0: none) passes `at` now.
pub(crate) fn pass(frame: u64, at: At) {
    if on() && frame != 0 {
        pass_at(frame, at, now());
    }
}

/// Frame `frame` passed `at` at `when` ([`now`]'s).
pub(crate) fn pass_at(frame: u64, at: At, when: u64) {
    if !on() || frame == 0 {
        return;
    }
    let row = frame as usize % FRAMES;
    if let At::Tick = at {
        for time in &TIMES[row] {
            time.store(0, Relaxed);
        }
        OF[row].store(frame, Relaxed);
    }
    if let At::Present = at {
        PRESENT.store(when, Relaxed);
    }
    if OF[row].load(Relaxed) != frame {
        return;
    }
    TIMES[row][at as usize].store(when, Relaxed);
    if let At::Built = at {
        let present = PRESENT.load(Relaxed);
        if present != 0 {
            AFTER_PRESENT.fetch_add(when as i64 - present as i64, Relaxed);
            FLIPS.fetch_add(1, Relaxed);
        }
    }
    if let At::Present = at {
        let times = TIMES[row].each_ref().map(|t| t.load(Relaxed));
        let steps = steps(times);
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = steps;
        if let Some(steps) = steps {
            let mut sums = SUMS.lock().unwrap_or_else(|e| e.into_inner());
            sums.frames += 1;
            for (i, step) in steps.into_iter().enumerate() {
                sums.steps[i] += step;
                sums.longest[i] = sums.longest[i].max(step);
            }
        }
    }
}

/// The steps of a frame that passed every place, in order; none of one that
/// missed a place or passed them in another order.
fn steps(times: [u64; PLACES]) -> Option<[u64; PLACES - 1]> {
    let mut steps = [0; PLACES - 1];
    for (i, pair) in times.windows(2).enumerate() {
        if pair[0] == 0 {
            return None;
        }
        steps[i] = pair[1].checked_sub(pair[0])?;
    }
    Some(steps)
}

/// The log's line, every five seconds.
pub(crate) fn line() {
    if !on() {
        return;
    }
    let sums = std::mem::take(&mut *SUMS.lock().unwrap_or_else(|e| e.into_inner()));
    let (after, flips) = (AFTER_PRESENT.swap(0, Relaxed), FLIPS.swap(0, Relaxed));
    if sums.frames != 0 {
        tracing::info!(target: "larp_gpu::host", "{}", text(&sums, after, flips));
    }
}

fn text(sums: &Sums, after: i64, flips: u64) -> String {
    let frames = sums.frames.max(1) as f64;
    let ms = |i: usize| format!("{:.1} ({:.1})", sums.steps[i] as f64 / 1e6 / frames, sums.longest[i] as f64 / 1e6);
    format!(
        "the title's frame from its tick to its present (LARP_FRAME_CHAIN), over {} frames, ms on average (the longest): \
         the driver's sleep before the tick {}; the tick to the frame heaps' flip (update, and its wait for the render thread) {}; \
         to the render thread beginning the frame {}; to the submit thread beginning it {}; to the present {}; \
         the flip came {:.1} ms after the present before it",
        sums.frames,
        ms(0),
        ms(1),
        ms(2),
        ms(3),
        ms(4),
        after as f64 / 1e6 / flips.max(1) as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_frame_has_its_steps() {
        assert_eq!(steps([10, 15, 35, 36, 40, 70]), Some([5, 20, 1, 4, 30]));
        assert_eq!(steps([10, 10, 10, 10, 10, 10]), Some([0; 5]));
    }

    #[test]
    fn a_frame_that_missed_a_place_has_none() {
        assert_eq!(steps([10, 15, 0, 36, 40, 70]), None);
        assert_eq!(steps([10, 15, 35, 30, 40, 70]), None);
        assert_eq!(steps([0, 15, 35, 36, 40, 70]), None);
    }

    #[test]
    fn the_line_says_each_step_in_its_place() {
        let sums = Sums { frames: 2, steps: [2_000_000, 40_000_000, 200_000, 8_000_000, 60_000_000], longest: [1_500_000, 21_000_000, 100_000, 5_000_000, 31_000_000] };
        let text = text(&sums, 30_000_000, 2);
        for part in ["over 2 frames", "before the tick 1.0 (1.5)", "render thread) 20.0 (21.0)", "the frame 0.1 (0.1)", "beginning it 4.0 (5.0)", "to the present 30.0 (31.0)", "came 15.0 ms after"] {
            assert!(text.contains(part), "{part} not in {text}");
        }
    }
}
