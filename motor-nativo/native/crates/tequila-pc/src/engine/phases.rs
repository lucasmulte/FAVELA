//! Where the time of a frame's recording jobs goes: how long each kind takes, how much of that is in the renderer's calls (ours, with the driver's), and
//! how much of it its thread was on a processor at all. What is left is the engine's own code.
//!
//! `LARP_PC_PHASE_STATS=1` (off): a line every ten seconds. Without it nothing is measured. Which job is the last of a frame, and which kinds take
//! longest, the `recording:` line says already ([`super::order`]).
//!
//! After Mandy's (OreoFR, `engine/phases.rs`, GPL-3.0-or-later), of which this is the part about the jobs.
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::GetCurrentThread;
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

/// Between two lines.
const EVERY: Duration = Duration::from_secs(10);
/// The engine numbers its kinds of jobs below this.
const KINDS: usize = 256;
/// Kinds the line names.
const NAMED: usize = 8;

/// Of one kind since the last line; nanoseconds, and the processor's ticks.
#[derive(Clone, Copy, Default)]
struct Kind {
    n: u64,
    takes: u64,
    ours: u64,
    calls: u64,
    ran: u64,
    ticks: u64,
}

struct Sums {
    kinds: [Kind; KINDS],
    since: Option<Instant>,
}

static SUMS: Mutex<Sums> = Mutex::new(Sums { kinds: [Kind { n: 0, takes: 0, ours: 0, calls: 0, ran: 0, ticks: 0 }; KINDS], since: None });
/// Lines said, for the tests.
static SAID: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// In calls of ours since this thread began its job (nanoseconds), and how many; and whether it is in one, whose calls are counted with it.
    static OURS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Whether anything is measured.
#[inline]
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_PHASE_STATS").is_ok_and(|v| v.trim() == "1"))
}

/// The ticks this thread was on a processor for, and those that went by.
fn ticks() -> (u64, u64) {
    let mut ran = 0;
    // SAFETY: the calling thread's own handle, and room for the answer; the processor's clock.
    unsafe {
        QueryThreadCycleTime(GetCurrentThread(), &mut ran);
        (ran, std::arch::x86_64::_rdtsc())
    }
}

/// `f` is a call of the engine's that the renderer answers.
#[inline]
pub(crate) fn ours<T>(f: impl FnOnce() -> T) -> T {
    if !on() || INSIDE.replace(true) {
        return f();
    }
    in_ours(f)
}

fn in_ours<T>(f: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let answer = f();
    let (time, calls) = OURS.get();
    OURS.set((time + began.elapsed().as_nanos() as u64, calls + 1));
    INSIDE.set(false);
    answer
}

/// `f` records a job of this kind.
#[inline]
pub(super) fn records<T>(kind: usize, name: impl Fn(usize) -> String, f: impl FnOnce() -> T) -> T {
    if !on() {
        return f();
    }
    let (answer, done) = measured(f);
    if let Some(line) = SUMS.lock().unwrap_or_else(PoisonError::into_inner).add(kind, done, Instant::now(), name) {
        SAID.fetch_add(1, Relaxed);
        tracing::info!("{line}");
    }
    answer
}

fn measured<T>(f: impl FnOnce() -> T) -> (T, Kind) {
    OURS.set((0, 0));
    let (began, (ran, went)) = (Instant::now(), ticks());
    let answer = f();
    let (takes, (ran_since, went_since)) = (began.elapsed().as_nanos() as u64, ticks());
    let (ours, calls) = OURS.get();
    (answer, Kind { n: 1, takes, ours, calls, ran: ran_since.saturating_sub(ran), ticks: went_since.saturating_sub(went) })
}

impl Sums {
    /// One job more; the line, if it is time for one.
    fn add(&mut self, kind: usize, done: Kind, now: Instant, name: impl Fn(usize) -> String) -> Option<String> {
        let k = &mut self.kinds[kind % KINDS];
        for (sum, one) in [
            (&mut k.n, done.n),
            (&mut k.takes, done.takes),
            (&mut k.ours, done.ours),
            (&mut k.calls, done.calls),
            (&mut k.ran, done.ran),
            (&mut k.ticks, done.ticks),
        ] {
            *sum += one;
        }
        let since = *self.since.get_or_insert(now);
        let went = now.saturating_duration_since(since);
        if went < EVERY {
            return None;
        }
        let line = self.line(went, name);
        self.kinds = [Kind::default(); KINDS];
        self.since = Some(now);
        Some(line)
    }

    fn line(&self, went: Duration, name: impl Fn(usize) -> String) -> String {
        let ms = |ns: u64, n: u64| ns as f64 / 1e6 / n.max(1) as f64;
        let part = |a: u64, b: u64| 100.0 * a as f64 / b.max(1) as f64;
        let all = |of: fn(&Kind) -> u64| self.kinds.iter().map(of).sum::<u64>();
        let mut kinds: Vec<_> = self.kinds.iter().enumerate().filter(|(_, k)| k.n > 0).collect();
        // (Those first that take most in all: there is most to be had.)
        kinds.sort_by_key(|(_, k)| std::cmp::Reverse(k.takes));
        let named: Vec<_> = kinds
            .iter()
            .take(NAMED)
            .map(|(kind, k)| {
                format!(
                    "{} {}x {:.2} ms, {:.2} of it in our {:.0} calls, {:.0} % on a processor",
                    name(*kind),
                    k.n,
                    ms(k.takes, k.n),
                    ms(k.ours, k.n),
                    k.calls as f64 / k.n as f64,
                    part(k.ran, k.ticks)
                )
            })
            .collect();
        format!(
            "phases: in {:.1} s {} jobs were recorded in {:.0} ms of threads, {:.0} % of it in our calls, {:.0} % on a processor; most of it: {}",
            went.as_secs_f64(),
            all(|k| k.n),
            ms(all(|k| k.takes), 1),
            part(all(|k| k.ours), all(|k| k.takes)),
            part(all(|k| k.ran), all(|k| k.ticks)),
            named.join("; ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jobs_time_is_parted_into_ours_and_the_engines() {
        let long = Duration::from_millis(4);
        let (answer, k) = measured(|| {
            std::thread::sleep(long);
            in_ours(|| std::thread::sleep(long));
            7
        });
        assert_eq!((answer, k.n, k.calls), (7, 1, 1));
        assert!(k.ours >= long.as_nanos() as u64 && k.takes >= k.ours + long.as_nanos() as u64, "{} of {}", k.ours, k.takes);
        assert!(k.ran < k.ticks, "it slept");
        // The next one begins with nothing.
        assert_eq!(measured(|| ()).1.calls, 0);
    }

    #[test]
    fn nothing_is_measured_unless_asked_for() {
        assert_eq!(records(3, |_| unreachable!(), || ours(|| ours(|| 5))), 5);
        assert_eq!((SAID.load(Relaxed), INSIDE.get()), (0, false));
    }

    #[test]
    fn a_line_comes_every_ten_seconds_and_names_what_takes_most() {
        let mut sums = Sums { kinds: [Kind::default(); KINDS], since: None };
        let began = Instant::now();
        let of = |takes: u64| Kind { n: 1, takes, ours: takes / 2, calls: 10, ran: 3, ticks: 4 };
        let name = |kind: usize| format!("kind {kind}");
        assert_eq!(sums.add(1, of(1_000_000), began, name), None);
        assert_eq!(sums.add(2, of(4_000_000), began + EVERY / 2, name), None);
        let line = sums.add(1, of(1_000_000), began + EVERY, name).expect("a line");
        assert_eq!(
            line,
            "phases: in 10.0 s 3 jobs were recorded in 6 ms of threads, 50 % of it in our calls, 75 % on a processor; most of it: \
             kind 2 1x 4.00 ms, 2.00 of it in our 10 calls, 75 % on a processor; kind 1 2x 1.00 ms, 0.50 of it in our 10 calls, 75 % on a processor"
        );
        assert_eq!(sums.add(1, of(1), began + EVERY * 3 / 2, name), None);
        assert_eq!(sums.kinds[2].n, 0);
    }
}
