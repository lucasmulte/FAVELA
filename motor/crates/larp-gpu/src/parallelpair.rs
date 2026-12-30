//! FAVELA (30/12/2026): two things that only pay together, behind one key, `LARP_PARALLEL_COMPUTE=1` (off unless set).
//!
//! * The title's own asynchronous compute beside our eight recording threads: `apps/larp`, `subrender/parallel.rs`.
//! * Our own reckoning of when a game tick may begin, in place of the driver's sleep and of its limit: [`crate::reflexlead`]. With the driver's
//!   wait the async work makes frames shorter and mostly takes longer from a tick until the card is through.
//!
//! Both come from Darner (TrustNo1/Darner, requests 1351 and 1388, GPL-3.0-or-later). The one key, its live switch, the watch over it and the
//! way back are ours.
//!
//! The room for it is made before the title runs, where it is asked for or a route may turn it ([`crate::alternate`]); from there on [`on`] is
//! asked at each frame, by both halves. Only on NVIDIA's cards and with the host's rays, as it was measured there: elsewhere nothing of it is
//! placed, and the engine is what it is without it.
//!
//! In 424 automatic runs of theirs the game once stood still for some 15 s, cause unknown. Here no wait of ours is longer than 60 ms a tick
//! ([`crate::reflexlead`]) or 5 ms in Streamline's sleep, and a thread looks whether frames still begin ([`Watch`]): after two seconds without
//! one it says what every thread waits for and turns both off for the rest of the run.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::alternate::{self, Switch};

const VAR: &str = "LARP_PARALLEL_COMPUTE";

/// The room was made in the title's code.
static PLACED: AtomicBool = AtomicBool::new(false);
/// Turned off for the rest of the run ([`stop`]).
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Why it cannot be had here, if it cannot.
fn why_not(nvidia: bool, rays: bool, one_queue: bool, five: bool) -> Option<&'static str> {
    if !nvidia {
        Some("only on NVIDIA's cards")
    } else if !rays {
        Some("only with ray tracing")
    } else if one_queue {
        Some("LARP_ONE_QUEUE=1 sends everything to one queue")
    } else if five {
        Some("LARP_TITLE_ASYNC_COMPUTE=1 keeps the title's five recording threads")
    } else {
        None
    }
}

/// Whether the room for it is to be made: asked for (or a route may turn it) and this PC can have it. The card is looked at only then.
pub fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| {
        if !alternate::wanted(Switch::ParallelCompute, larp_core::switch::on(VAR)) {
            return false;
        }
        // (a card posed by `LARP_VENDOR_AS` counts as what it is posed as)
        let nvidia = crate::vendor_profile::vendor_before_device() == 0x10de;
        let why = why_not(nvidia, crate::host_ray_tracing(), crate::queues::one(), larp_core::switch::on("LARP_TITLE_ASYNC_COMPUTE"));
        if let Some(why) = why {
            tracing::info!(target: "larp_gpu::host", "parallel compute: stays off, {why} ({VAR})");
        }
        why.is_none()
    })
}

/// The room is made for `threads` recording threads: from here on [`on`] may be true.
pub fn placed(threads: usize) {
    if PLACED.swap(true, Relaxed) {
        return;
    }
    tracing::info!(
        target: "larp_gpu::host",
        "parallel compute: room made beside {threads} recording threads; {} ({VAR})",
        if alternate::now(Switch::ParallelCompute) { "on, and ticks wait by our own reckoning" } else { "off until a route turns it on" }
    );
    if let Err(e) = std::thread::Builder::new().name("larp-parallel-watch".into()).spawn(watch) {
        stop(&format!("no thread to watch over it: {e}"));
    }
}

/// The room was not made, or was taken back: why.
pub fn refused(why: &str) {
    tracing::warn!(target: "larp_gpu::host", "parallel compute: stays off: {why}; the title's async work stays on the graphics queue ({VAR})");
}

/// Whether the room is there (for what must run on both sides of a comparison: the card's clock).
pub(crate) fn is_placed() -> bool {
    PLACED.load(Relaxed)
}

/// Whether it is on now. One load where it is not placed.
#[inline]
pub fn on() -> bool {
    PLACED.load(Relaxed) && alternate::now(Switch::ParallelCompute) && !STOPPED.load(Relaxed)
}

/// Off for the rest of the run: the next tick waits by the driver's sleep again, and the frame built next has no async work.
fn stop(why: &str) {
    if !STOPPED.swap(true, Relaxed) {
        tracing::error!(target: "larp_gpu::host", "parallel compute: off for the rest of the run, the driver's sleep is back: {why} ({VAR})");
    }
}

/// What the title made does not fit the room ([`placed`]): off for the rest of the run.
pub fn broke(why: &str) {
    stop(why);
}

/// The title's thread that draws is through with a frame.
pub fn draw_ended() {
    if crate::reflex::ours() {
        crate::reflexlead::ended();
    }
}

/// So long without a frame while it is on is a stop. (A frame of a crowded place takes 50 ms, a hitch of the title's some hundred.)
const STOOD: Duration = Duration::from_secs(2);
/// Only where so many frames began one after the other before it: a load stands still too.
const STEADY: u32 = 120;
/// How far apart those are at the most.
const STEP: Duration = Duration::from_millis(500);
const LOOK: Duration = Duration::from_millis(100);

/// What the thread that looks knows.
struct Watch {
    frame: u64,
    since: Instant,
    /// Frames begun with no gap of [`STEP`] between two looks at them.
    steady: u32,
    /// It was on when the last frame began.
    was_on: bool,
    /// The stop was said.
    stands: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Seen {
    Stood(Duration),
    GoesOn(Duration),
}

impl Watch {
    fn new(frame: u64, now: Instant) -> Watch {
        Watch { frame, since: now, steady: 0, was_on: false, stands: false }
    }

    fn look(&mut self, frame: u64, on: bool, now: Instant) -> Option<Seen> {
        let gone = now.saturating_duration_since(self.since);
        if frame != self.frame {
            let begun = u32::try_from(frame.saturating_sub(self.frame)).unwrap_or(u32::MAX);
            self.steady = if gone > STEP { 0 } else { self.steady.saturating_add(begun) };
            (self.frame, self.since, self.was_on) = (frame, now, on);
            return std::mem::take(&mut self.stands).then_some(Seen::GoesOn(gone));
        }
        if self.was_on && !self.stands && self.steady >= STEADY && gone >= STOOD {
            self.stands = true;
            return Some(Seen::Stood(gone));
        }
        None
    }
}

fn watch() {
    let mut watch = Watch::new(crate::frame::current(), Instant::now());
    loop {
        std::thread::sleep(LOOK);
        match watch.look(crate::frame::current(), on(), Instant::now()) {
            None => {}
            Some(Seen::Stood(gone)) => {
                stop(&format!("no frame began for {:.1} s", gone.as_secs_f64()));
                tracing::error!(target: "larp_gpu::host", "parallel compute: at the stop: {}; {}", crate::host::queues_stand(), crate::reflexlead::stands());
                crate::stall::say("parallel compute: no frame begins");
            }
            Some(Seen::GoesOn(gone)) => {
                tracing::error!(target: "larp_gpu::host", "parallel compute: frames begin again after {:.1} s; it stays off ({VAR})", gone.as_secs_f64());
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_where_it_was_measured() {
        assert_eq!(why_not(true, true, false, false), None);
        for (nvidia, rays, one, five) in [(false, true, false, false), (true, false, false, false), (true, true, true, false), (true, true, false, true)] {
            assert!(why_not(nvidia, rays, one, five).is_some());
        }
    }

    #[test]
    fn it_is_off_where_nothing_was_placed() {
        assert!(!on() && !is_placed());
    }

    /// Frames 40 ms apart looked at every 100, a stop, and frames again.
    fn run(frames: u64, on: bool, stop: Duration) -> Vec<Seen> {
        let start = Instant::now();
        let mut watch = Watch::new(0, start);
        let mut said = Vec::new();
        let went = Duration::from_millis(40) * frames as u32;
        let mut now = Duration::ZERO;
        while now < went + stop + Duration::from_secs(1) {
            now += LOOK;
            let frame = if now <= went { now.as_millis() as u64 / 40 } else if now <= went + stop { frames } else { frames + 1 };
            said.extend(watch.look(frame, on, start + now));
        }
        said
    }

    #[test]
    fn a_stop_is_seen_once_and_its_end_too() {
        let said = run(300, true, Duration::from_secs(15));
        assert!(matches!(said[..], [Seen::Stood(a), Seen::GoesOn(b)] if (STOOD..STOOD + 2 * LOOK).contains(&a) && b >= Duration::from_secs(15)), "{said:?}");
    }

    #[test]
    fn a_hitch_a_load_and_the_other_side_are_no_stop() {
        assert_eq!(run(300, true, Duration::from_millis(1500)), []);
        assert_eq!(run(60, true, Duration::from_secs(15)), [], "it had not gone steadily yet");
        assert_eq!(run(300, false, Duration::from_secs(15)), [], "it was off");
    }
}
