//! FAVELA (10/12): where frame generation's time goes on the CPU, for the
//! frame line (`crate::host`'s, at each of its seconds): summed here as it
//! is spent, taken per frame of the title by [`line`]. A few clock reads a
//! picture shown; nothing when frame generation is off.
//!
//! On the title's thread (inside its present): the wait for the presenting
//! side's lock, the recording of the generation's list (NGX's evaluations
//! a part of it, with the wait for NGX's lock), its sending (the host's
//! `ExecuteCommandLists` and signals, with the waits that keep it behind
//! what is shown), and the pictures it shows itself. On the pacer's thread:
//! the pictures it shows. A picture shown splits into the wait for the right
//! to show (another thread showing), its list's recording, its sending and
//! the swap chain's `Present`.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A span of time summed.
#[derive(Clone, Copy)]
pub(super) enum Span {
    /// The title's present through frame generation, all of it.
    Title,
    /// The title's wait for the presenting side's lock.
    TitleLock,
    /// The generation's list recorded (features made, evaluations, copies).
    Record,
    /// NGX's evaluations, with the wait for its lock (a part of `Record`).
    Evaluate,
    /// The generation's list sent.
    Send,
    /// The pacer's thread holding the presenting side's lock for a shown
    /// picture's preparation (with it held through the show, the show too).
    PacerHeld,
}

const SPANS: usize = 6;

/// Of a picture shown, by the thread that shows it ([`Shower`]).
#[derive(Clone, Copy)]
pub(super) enum Step {
    /// Waiting for the right to show.
    Wait,
    Record,
    Send,
    Present,
}

const STEPS: usize = 4;

/// The thread a picture is shown from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Shower {
    Title,
    Pacer,
}

static US: [AtomicU64; SPANS] = [const { AtomicU64::new(0) }; SPANS];
/// By shower, by step.
static SHOW_US: [[AtomicU64; STEPS]; 2] = [const { [const { AtomicU64::new(0) }; STEPS] }; 2];
/// Pictures shown, by shower.
static SHOWN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Present calls of a millisecond or more (any shower).
static LONG_PRESENTS: AtomicU64 = AtomicU64::new(0);
/// The pacer's wakeups.
static WAKEUPS: AtomicU64 = AtomicU64::new(0);

fn us(d: Duration) -> u64 {
    d.as_micros().min(u128::from(u64::MAX)) as u64
}

pub(super) fn add(span: Span, d: Duration) {
    US[span as usize].fetch_add(us(d), Relaxed);
}

pub(super) fn step(shower: Shower, step: Step, d: Duration) {
    SHOW_US[shower as usize][step as usize].fetch_add(us(d), Relaxed);
    if matches!(step, Step::Present) && d >= Duration::from_millis(1) {
        LONG_PRESENTS.fetch_add(1, Relaxed);
    }
}

pub(super) fn shown(shower: Shower) {
    SHOWN[shower as usize].fetch_add(1, Relaxed);
}

pub(super) fn woke() {
    WAKEUPS.fetch_add(1, Relaxed);
}

/// Adds the time from its making to its end to `span`.
pub(super) struct Timed(Span, Instant);

impl Timed {
    pub(super) fn of(span: Span) -> Timed {
        Timed(span, Instant::now())
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        add(self.0, self.1.elapsed());
    }
}

/// What was summed since the last call, per frame of `frames` (ms; counts
/// per frame), as a part of the frame line: empty if nothing was.
pub(crate) fn line(frames: f64) -> String {
    let take = |a: &AtomicU64| a.swap(0, Relaxed) as f64;
    let spans: [f64; SPANS] = std::array::from_fn(|i| take(&US[i]));
    let shows: [[f64; STEPS]; 2] = std::array::from_fn(|s| std::array::from_fn(|i| take(&SHOW_US[s][i])));
    let shown: [f64; 2] = std::array::from_fn(|s| take(&SHOWN[s]));
    let (long, woke) = (take(&LONG_PRESENTS), take(&WAKEUPS));
    if frames <= 0.0 || (spans[Span::Title as usize] == 0.0 && shown == [0.0; 2]) {
        return String::new();
    }
    format(frames, &spans, &shows, &shown, long, woke)
}

fn format(frames: f64, spans: &[f64; SPANS], shows: &[[f64; STEPS]; 2], shown: &[f64; 2], long: f64, woke: f64) -> String {
    let ms = |us: f64| us / 1e3 / frames;
    let show = |s: Shower| {
        let i = s as usize;
        let steps = &shows[i];
        format!(
            "{:.2} ms for {:.2} pictures shown (waiting to show {:.2}, recording {:.2}, sending {:.2}, Present {:.2})",
            ms(steps.iter().sum()),
            shown[i] / frames,
            ms(steps[Step::Wait as usize]),
            ms(steps[Step::Record as usize]),
            ms(steps[Step::Send as usize]),
            ms(steps[Step::Present as usize]),
        )
    };
    format!(
        "; frame generation per frame: the title's thread {:.2} ms (the presenting lock {:.2}, recording {:.2} of which \
         NGX's evaluations {:.2}, sending {:.2}, {}), the pacer {} and {:.2} ms holding the lock, {:.1} wakeups; \
         Present calls of 1 ms or more {:.2}",
        ms(spans[Span::Title as usize]),
        ms(spans[Span::TitleLock as usize]),
        ms(spans[Span::Record as usize]),
        ms(spans[Span::Evaluate as usize]),
        ms(spans[Span::Send as usize]),
        show(Shower::Title),
        show(Shower::Pacer),
        ms(spans[Span::PacerHeld as usize]),
        woke / frames,
        long / frames,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_per_frame_of_the_title_in_milliseconds() {
        let mut spans = [0.0; SPANS];
        spans[Span::Title as usize] = 20_000.0;
        spans[Span::Record as usize] = 4_000.0;
        spans[Span::Evaluate as usize] = 2_000.0;
        let mut shows = [[0.0; STEPS]; 2];
        shows[Shower::Pacer as usize][Step::Present as usize] = 30_000.0;
        shows[Shower::Pacer as usize][Step::Record as usize] = 2_000.0;
        let line = format(10.0, &spans, &shows, &[10.0, 20.0], 5.0, 120.0);
        assert!(line.starts_with("; frame generation per frame: the title's thread 2.00 ms"), "{line}");
        assert!(line.contains("recording 0.40 of which NGX's evaluations 0.20"), "{line}");
        assert!(line.contains("the pacer 3.20 ms for 2.00 pictures shown"), "{line}");
        assert!(line.contains("Present 3.00)"), "{line}");
        assert!(line.contains("12.0 wakeups"), "{line}");
        assert!(line.ends_with("Present calls of 1 ms or more 0.50"), "{line}");
    }
}
