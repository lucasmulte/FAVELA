//! FAVELA's `reflex_sleep_limit`: how long the game's tick may be held for the sake of a short delay.
//!
//! Reflex can hold the game back while the card stands empty: the frames come later, and the pad answers sooner. `15ms` never lets it hold a tick for
//! longer than that, whoever holds it, the driver ([`super::reflex`]) or the hold of our own ([`super::tickhold`]). `auto` does so only where the
//! driver holds, the card stands empty by it and the frame does get shorter ([`super::sleep_auto`]): our own hold goes by the card's empty time already.
//! A frame limit that the driver keeps with the same sleep is not cut.
//!
//! The driver's sleep has no limit of its own and cannot be ended, so it runs on a thread of its own and is left after a while.
//!
//! From FAVELA's engine, `crates/larp-gpu/src/reflex.rs` (GPL-3.0-or-later).
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::sleep_auto::{Auto, Said, Tick};

/// The setting: 0 none, [`AUTO`], else the milliseconds.
static LIMIT: AtomicU8 = AtomicU8::new(0);
const AUTO: u8 = u8::MAX;
static CHOOSER: Mutex<Chooser> = Mutex::new(Chooser::new());
/// What the automatic limit says now, in microseconds; 0: none.
static CHOSEN: AtomicU64 = AtomicU64::new(0);
/// The card without work since the start, in microseconds, as the hold's follower tells it.
static DRY_US: AtomicU64 = AtomicU64::new(0);
/// Sleeps left before their end, or not asked for behind one still under way, since the last line.
static CUT: AtomicU64 = AtomicU64::new(0);

/// The automatic limit with what it was told last: a tick's start, and the card's empty time by then.
struct Chooser {
    auto: Auto,
    last: Option<(Instant, u64)>,
}

impl Chooser {
    const fn new() -> Self {
        Self { auto: Auto::new(), last: None }
    }
}

/// The setting's number: a negative one is automatic, nought or none is as long as whoever holds says.
pub(crate) fn set(value: Option<f64>) {
    let asked = match value.unwrap_or(0.0) {
        ms if ms < 0.0 => AUTO,
        ms => ms.min(100.0) as u8,
    };
    let mut chooser = CHOOSER.lock().unwrap_or_else(PoisonError::into_inner);
    if LIMIT.swap(asked, Relaxed) == asked {
        return;
    }
    *chooser = Chooser::new();
    CHOSEN.store(0, Relaxed);
    drop(chooser);
    match asked {
        0 => tracing::info!("reflex_sleep_limit=off: a tick is held as long as the card can spare it"),
        AUTO => tracing::info!("reflex_sleep_limit=auto: the driver's sleep before a tick is cut where the card stands empty by it and the frame gets shorter"),
        ms => tracing::info!("reflex_sleep_limit={ms}ms: a tick is held for {ms} ms at the most"),
    }
}

/// For the menu: why it does nothing now.
pub(crate) fn status() -> String {
    if LIMIT.load(Relaxed) != 0 && super::reflex::now() == 0 { "Needs NVIDIA Reflex at work.".into() } else { String::new() }
}

fn limit_us(limit: u8, chosen: u64) -> Option<u64> {
    match limit {
        0 => None,
        AUTO => (chosen != 0).then_some(chosen),
        ms => Some(u64::from(ms) * 1000),
    }
}

/// When a tick that is ready at `now` and was to begin at `at` begins, in microseconds: our own hold's side. (The flip clock keeps the limit of the
/// frame rate by itself, whenever the tick begins.)
pub(super) fn hold_until(now: i64, at: i64) -> i64 {
    until(LIMIT.load(Relaxed), now, at)
}

fn until(limit: u8, now: i64, at: i64) -> i64 {
    match limit {
        0 | AUTO => at,
        ms => at.min(now + i64::from(ms) * 1000),
    }
}

/// A frame the card stood without work for so long in.
pub(super) fn dry(us: i64) {
    DRY_US.fetch_add(us.max(0) as u64, Relaxed);
}

/// The driver's sleep, `job`, as long as it may be: whether it was taken. `keeps`: the driver keeps a frame limit with it, so it is not cut.
pub(super) fn sleep(keeps: bool, job: impl FnOnce() -> bool + Send + 'static) -> bool {
    let limit = if keeps { 0 } else { LIMIT.load(Relaxed) };
    let most = limit_us(limit, CHOSEN.load(Relaxed));
    let came = Instant::now();
    let asked = match (most, THREAD.get()) {
        // (Once there was a limit it stays on that thread, so that it is never asked for beside one left to run on.)
        (None, Some(true)) => SLEEPER.ask(Duration::from_secs(1), Box::new(job)),
        (Some(most), _) if *THREAD.get_or_init(|| std::thread::Builder::new().name("pc-reflex-sleep".into()).spawn(|| SLEEPER.run()).is_ok()) => {
            SLEEPER.ask(Duration::from_micros(most), Box::new(job))
        }
        _ => Asked::Ended(job()),
    };
    let cut = !matches!(asked, Asked::Ended(_));
    CUT.fetch_add(cut.into(), Relaxed);
    if limit == AUTO {
        choose(came, came.elapsed().as_micros() as u64, cut);
    }
    !matches!(asked, Asked::Ended(false))
}

/// Tells the automatic limit of the tick whose sleep began at `came`.
fn choose(came: Instant, slept_us: u64, cut: bool) {
    let idle = DRY_US.load(Relaxed);
    let said = {
        let mut chooser = CHOOSER.lock().unwrap_or_else(PoisonError::into_inner);
        if LIMIT.load(Relaxed) != AUTO {
            return;
        }
        let Some((last, was)) = chooser.last.replace((came, idle)) else { return };
        let interval_us = came.saturating_duration_since(last).as_micros() as u64;
        let said = chooser.auto.tick(Tick { interval_us, idle_us: idle.saturating_sub(was), slept_us, cut });
        CHOSEN.store(chooser.auto.limit().unwrap_or(0), Relaxed);
        said
    };
    let ms = |us: u64| us as f64 / 1e3;
    match said {
        None => {}
        Some(Said::Held { before, with }) => tracing::info!("reflex_sleep_limit=auto: the sleep is cut here: the frame went from {:.1} to {:.1} ms", ms(before), ms(with)),
        Some(Said::Refused { before, with }) => {
            tracing::info!("reflex_sleep_limit=auto: a cut gave too little here ({:.1} to {:.1} ms): the driver's sleep is back", ms(before), ms(with));
        }
        Some(Said::Released) => tracing::info!("reflex_sleep_limit=auto: the driver's sleep is short here: no cut any more"),
    }
}

/// How many sleeps were cut since the last line.
pub(super) fn cuts() -> u64 {
    CUT.swap(0, Relaxed)
}

/// What came of a sleep asked of the [`Sleeper`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    /// It ended in time, with what it gave back.
    Ended(bool),
    /// Left to run on.
    Left,
    /// Not asked for: the one before was still under way.
    Behind,
}

/// The driver's sleep on a thread of its own, left after a while: it has no
/// time limit and cannot be ended. While one is still under way the next is
/// not asked for.
struct Sleeper {
    state: Mutex<Sleeping>,
    moved: Condvar,
}

#[derive(Default)]
struct Sleeping {
    job: Option<Box<dyn FnOnce() -> bool + Send>>,
    busy: bool,
    /// What the last one gave back.
    ok: bool,
}

impl Sleeper {
    const fn new() -> Self {
        Self { state: Mutex::new(Sleeping { job: None, busy: false, ok: true }), moved: Condvar::new() }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Sleeping> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `job` on the sleeper's thread ([`Self::run`]) and waits for it at
    /// most `most`. With the one before still under way: nothing at once.
    fn ask(&self, most: Duration, job: Box<dyn FnOnce() -> bool + Send>) -> Asked {
        let mut state = self.state();
        if state.busy || most.is_zero() {
            return Asked::Behind;
        }
        state.busy = true;
        state.job = Some(job);
        self.moved.notify_all();
        let (state, _) = self.moved.wait_timeout_while(state, most, |s| s.busy).unwrap_or_else(PoisonError::into_inner);
        if state.busy { Asked::Left } else { Asked::Ended(state.ok) }
    }

    fn run(&self) {
        loop {
            let mut state = self.moved.wait_while(self.state(), |s| s.job.is_none()).unwrap_or_else(PoisonError::into_inner);
            let job = state.job.take();
            drop(state);
            let ok = job.is_some_and(|job| job());
            let mut state = self.state();
            state.ok = ok;
            state.busy = false;
            self.moved.notify_all();
        }
    }
}

static SLEEPER: Sleeper = Sleeper::new();
/// Whether [`SLEEPER`]'s thread was made; empty until a sleep first has a limit.
static THREAD: OnceLock<bool> = OnceLock::new();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sleep_ends_in_time_or_is_left_and_never_asked_for_twice() {
        static ONE: Sleeper = Sleeper::new();
        std::thread::spawn(|| ONE.run());
        let long = Duration::from_secs(20);
        assert_eq!(ONE.ask(long, Box::new(|| true)), Asked::Ended(true));
        assert_eq!(ONE.ask(long, Box::new(|| false)), Asked::Ended(false));
        let (end, ended) = std::sync::mpsc::channel::<()>();
        assert_eq!(ONE.ask(Duration::from_millis(1), Box::new(move || ended.recv().is_ok())), Asked::Left);
        assert_eq!(ONE.ask(long, Box::new(|| panic!("asked for behind one under way"))), Asked::Behind);
        end.send(()).unwrap();
        drop(ONE.moved.wait_while(ONE.state(), |s| s.busy).unwrap());
        assert_eq!(ONE.ask(long, Box::new(|| true)), Asked::Ended(true));
    }

    #[test]
    fn the_settings_numbers() {
        assert_eq!([limit_us(0, 9), limit_us(15, 9), limit_us(AUTO, 0), limit_us(AUTO, 17_000)], [None, Some(15_000), None, Some(17_000)]);
        // Our own hold: only a fixed limit, and never later than it was to begin.
        assert_eq!([until(0, 100, 40_000), until(AUTO, 100, 40_000), until(15, 100, 40_000), until(15, 100, 900)], [40_000, 40_000, 15_100, 900]);
    }
}
