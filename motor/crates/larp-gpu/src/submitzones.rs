//! The submit path's zones in the profiler (builds that are its client,
//! `larp_tracy::ON`; nothing otherwise): the title's queue calls and
//! present, the frame event wait, the layer's places around a submission
//! ([`enter`]), the stages of a submission one after another inside it
//! ([`submission`], [`to`]), and the waits and host calls inside those
//! ([`within`], [`host`]).
//!
//! A place entered is a zone until its guard goes; a stage is a zone from
//! its [`to`] until the next one or the end of the place it is in. A place
//! entered inside a stage is a zone inside the stage's, its own stages end
//! with it, and the stage goes on after it: zones end in the order they
//! began.
//! A reader of the trace finds the frames by "the title's present".

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use larp_tracy::Zone;

/// A place or stage that has a zone.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    // `Host::submit`, stage by stage.
    /// Waiting for the submission lock.
    Lock,
    /// `plan_card_order`.
    Plan,
    /// `late_blocked` and the settle or wait it asks for.
    Blocked,
    /// The sweep, with the settle made for it.
    Sweep,
    /// `make_waiting`, `shadow::preparing`.
    Begin,
    /// The one write-watch asking, its rechecks and the settles they ask for.
    AskOnce,
    /// `run_deferred` of each list (with its planned fills' wait).
    Steps,
    /// `prelude` of each list.
    Preludes,
    /// `Batch::flush`.
    Flush,
    /// `ask_once_end`, `take_snapshots`, the settle for card results.
    Snapshots,
    PiecesSend,
    TextureSend,
    SmallSend,
    CardBefore,
    /// The host's `ExecuteCommandLists` of the lists, its `Signal`, the
    /// card clock's signal.
    Execute,
    /// After the send: the ranges the flight declares, until the return.
    After,
    /// A submission that is waited for: from its execute to the return.
    Sync,
    // Outside `Host::submit`.
    /// The title's `ExecuteCommandLists`, outside what is below.
    Queue,
    /// `execute_late` around its submission: joining the line of flights.
    Join,
    /// `execute_late` after the join: the settle or wait it asks for
    /// (fewer than 256 lists in the air; bottom-of-pipe writes).
    Most,
    /// `land`: landed flights' lists reset and kept.
    Land,
    /// `queue::release_held`, outside the submissions it makes.
    Release,
    /// The title's present, outside the above.
    Present,
    /// The title's queue `Signal`.
    Signal,
    /// The title's queue `Wait`.
    Wait,
    /// The frame event wait (`frame::wait`, sleeping to the tick).
    FrameWait,
}

/// A wait or host call inside a place ([`within`]).
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// Waiting for flights to land, or for the card.
    Landings,
    /// Waiting for the submission lock outside a submission.
    Lock,
    /// A host call of the layer's own: list resets and closes,
    /// `ExecuteCommandLists`, `UpdateTileMappings`, signals.
    Host,
}

thread_local! {
    /// The zone of the stage this thread is in.
    static STAGE: RefCell<Option<Zone>> = const { RefCell::new(None) };
    /// FAVELA (10/12): with [`stages_timed`], the stage of `Host::submit`
    /// this thread is in and since when.
    static TIMED: Cell<Option<(u8, Instant)>> = const { Cell::new(None) };
}

/// FAVELA (10/12): the stages of `Host::submit`, from [`Place::Lock`] to
/// [`Place::Sync`], timed in any build where `LARP_SUBMIT_STAGES=1` (off
/// unless set; read once): the sum of each over the submissions of a frame
/// goes on a line of its own next to the frame line ([`stages_line`]), so
/// that a change of the frame line's "preparing" (`AskOnce` to `CardBefore`,
/// less the settles inside them) says which stage it came from. Settles and
/// waits inside a stage are its time here; a submission made inside another
/// counts in its own stages, not in the outer one's.
fn stages_timed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SUBMIT_STAGES").is_ok_and(|v| v.trim() == "1"))
}

const STAGES: usize = Place::Sync as usize + 1;

const STAGE_NAMES: [&str; STAGES] = [
    "lock",
    "plan",
    "late_blocked",
    "sweep",
    "begin (make_waiting, order, object_send)",
    "write-watch asking",
    "steps",
    "preludes",
    "flushes",
    "snapshots",
    "pieces_send",
    "texture_send",
    "small_send (signal_copies, sparse, inline copies)",
    "card_before (sends_signal)",
    "execute and signal",
    "after the send",
    "waited-for",
];

static STAGE_US: [AtomicU64; STAGES] = [const { AtomicU64::new(0) }; STAGES];
static SUBMISSIONS: AtomicU64 = AtomicU64::new(0);

/// Adds what this thread spent in its stage until `now`, and goes on in
/// `next` (none: the submission is over).
fn stage_to(next: Option<u8>, now: Instant) {
    TIMED.with(|t| {
        let Some((stage, since)) = t.get() else { return };
        if let Some(sum) = STAGE_US.get(usize::from(stage)) {
            sum.fetch_add(now.saturating_duration_since(since).as_micros() as u64, Relaxed);
        }
        t.set(next.map(|n| (n, now)));
    });
}

/// The stages' times since the last call, per frame of `frames` (ms), as a
/// line; empty unless [`stages_timed`].
pub(crate) fn stages_line(frames: f64) -> String {
    if !stages_timed() {
        return String::new();
    }
    let us: [u64; STAGES] = std::array::from_fn(|i| STAGE_US[i].swap(0, Relaxed));
    let submissions = SUBMISSIONS.swap(0, Relaxed);
    stages_text(frames, &us, submissions)
}

fn stages_text(frames: f64, us: &[u64; STAGES], submissions: u64) -> String {
    let frames = frames.max(1.0);
    let parts: Vec<String> =
        STAGE_NAMES.iter().zip(us).map(|(name, &us)| format!("{name} {:.2}", us as f64 / 1e3 / frames)).collect();
    format!(
        "submission stages per frame, ms (LARP_SUBMIT_STAGES): {:.1} submissions; {}",
        submissions as f64 / frames,
        parts.join(", ")
    )
}

/// FAVELA (16/12, frente Kelvaroq): a host queue call ([`queue_call!`]) of the layer's own.
#[derive(Clone, Copy)]
pub(crate) enum QueueCall {
    /// `ExecuteCommandLists`.
    Execute,
    /// `ID3D12CommandQueue::Signal`.
    Signal,
    /// `ID3D12CommandQueue::Wait`.
    Wait,
    /// `UpdateTileMappings`.
    Tiles,
}

const QUEUE_CALLS: usize = QueueCall::Tiles as usize + 1;
const QUEUE_CALL_NAMES: [&str; QUEUE_CALLS] = ["execute", "signal", "wait", "tiles"];
static QUEUE_US: [AtomicU64; QUEUE_CALLS] = [const { AtomicU64::new(0) }; QUEUE_CALLS];
static QUEUE_COUNT: [AtomicU64; QUEUE_CALLS] = [const { AtomicU64::new(0) }; QUEUE_CALLS];

/// With [`stages_timed`], the start of a host queue call ([`queue_call!`]); `None` otherwise
/// (no clock read: the call is made as it is).
#[inline]
pub(crate) fn queue_start() -> Option<Instant> {
    stages_timed().then(Instant::now)
}

/// The end of a host queue call [`queue_start`] began: its time and count, on whatever thread
/// made it (the title's, the relay's, the landing's), go to the queue calls' sums.
#[inline]
pub(crate) fn queue_end(kind: QueueCall, start: Option<Instant>) {
    if let Some(start) = start {
        QUEUE_US[kind as usize].fetch_add(start.elapsed().as_micros() as u64, Relaxed);
        QUEUE_COUNT[kind as usize].fetch_add(1, Relaxed);
    }
}

/// The queue calls' times since the last call, per frame of `frames` (ms), as a line; empty
/// unless [`stages_timed`]. What a thread of queue calls (Kelvaroq's `kelvaroq-card-calls`)
/// could take off the threads that make them: the ceiling of
/// `muse/relatorios/kelvaroq-thread-envio-desenho-2026-12-16.md`.
pub(crate) fn queue_calls_line(frames: f64) -> String {
    if !stages_timed() {
        return String::new();
    }
    let us: [u64; QUEUE_CALLS] = std::array::from_fn(|i| QUEUE_US[i].swap(0, Relaxed));
    let count: [u64; QUEUE_CALLS] = std::array::from_fn(|i| QUEUE_COUNT[i].swap(0, Relaxed));
    queue_calls_text(frames, &us, &count)
}

fn queue_calls_text(frames: f64, us: &[u64; QUEUE_CALLS], count: &[u64; QUEUE_CALLS]) -> String {
    let frames = frames.max(1.0);
    let total: u64 = us.iter().sum();
    let parts: Vec<String> = QUEUE_CALL_NAMES
        .iter()
        .zip(us.iter().zip(count))
        .map(|(name, (&us, &n))| format!("{name} {:.2} ({:.1} calls)", us as f64 / 1e3 / frames, n as f64 / frames))
        .collect();
    format!(
        "host queue calls per frame, ms (LARP_SUBMIT_STAGES): {:.2} in all; {}",
        total as f64 / 1e3 / frames,
        parts.join(", ")
    )
}

/// `$call`, a host queue call of the layer's own ([`QueueCall`]), evaluated where it is and once,
/// as written (a `?` inside it returns as before); with `LARP_SUBMIT_STAGES=1` its time is added
/// to [`queue_calls_line`]. Nothing else changes: the calls keep their order and their threads.
macro_rules! queue_call {
    ($kind:ident, $call:expr) => {{
        let start = $crate::submitzones::queue_start();
        let out = $call;
        $crate::submitzones::queue_end($crate::submitzones::QueueCall::$kind, start);
        out
    }};
}
pub(crate) use queue_call;

fn of(place: Place) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match place {
        Place::Lock => at!("submit: the submission lock"),
        Place::Plan => at!("submit: plan_card_order"),
        Place::Blocked => at!("submit: late_blocked"),
        Place::Sweep => at!("submit: sweep"),
        Place::Begin => at!("submit: make_waiting"),
        Place::AskOnce => at!("submit: the write-watch asking"),
        Place::Steps => at!("submit: steps (copies, refreshes, fills)"),
        Place::Preludes => at!("submit: preludes"),
        Place::Flush => at!("submit: flushes"),
        Place::Snapshots => at!("submit: snapshots"),
        Place::PiecesSend => at!("submit: pieces_send"),
        Place::TextureSend => at!("submit: texture_send"),
        Place::SmallSend => at!("submit: small_send"),
        Place::CardBefore => at!("submit: card_before"),
        Place::Execute => at!("submit: execute and signal"),
        Place::After => at!("submit: after the send"),
        Place::Sync => at!("submit: waited-for submission"),
        Place::Queue => at!("the title's ExecuteCommandLists"),
        Place::Join => at!("execute_late: join the line"),
        Place::Most => at!("execute_late: the wait under 256 lists"),
        Place::Land => at!("land: lists reset"),
        Place::Release => at!("release_held"),
        Place::Present => at!("the title's present"),
        Place::Signal => at!("the title's queue Signal"),
        Place::Wait => at!("the title's queue Wait"),
        Place::FrameWait => at!("frame event wait"),
    })
}

/// A place's zone and the stage it interrupts, until the guard goes.
#[must_use]
pub(crate) struct Opened {
    zone: Option<Zone>,
    outer: Option<Zone>,
    /// A submission timed ([`stages_timed`]): the timed stage it interrupted.
    timed: Option<Option<(u8, Instant)>>,
}

/// In `place` until the guard goes.
pub(crate) fn enter(place: Place) -> Opened {
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, timed: None };
    }
    let zone = of(place);
    let outer = STAGE.with(|s| s.take());
    Opened { zone: Some(zone), outer, timed: None }
}

/// `Host::submit` until the guard goes: its first stage is the lock.
pub(crate) fn submission() -> Opened {
    let timed = stages_timed().then(|| {
        SUBMISSIONS.fetch_add(1, Relaxed);
        let now = Instant::now();
        let outer = TIMED.with(Cell::get);
        // The outer submission's stage stops here; this one's lock begins.
        stage_to(None, now);
        TIMED.with(|t| t.set(Some((Place::Lock as u8, now))));
        outer
    });
    if !larp_tracy::ON {
        return Opened { zone: None, outer: None, timed };
    }
    let zone = larp_tracy::zone!("submission");
    let outer = STAGE.with(|s| s.replace(Some(of(Place::Lock))));
    Opened { zone: Some(zone), outer, timed }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Some(outer) = self.timed.take() {
            // This submission's last stage; the outer one's goes on from now.
            let now = Instant::now();
            stage_to(None, now);
            TIMED.with(|t| t.set(outer.map(|(stage, _)| (stage, now))));
        }
        if !larp_tracy::ON {
            return;
        }
        // Its last stage, then itself, then the stage it interrupted
        // goes on: zones end in the order they began.
        drop(STAGE.with(|s| s.take()));
        drop(self.zone.take());
        let outer = self.outer.take();
        STAGE.with(|s| *s.borrow_mut() = outer);
    }
}

/// The next stage of a submission (or the next part of a place).
pub(crate) fn to(place: Place) {
    crate::hitch::stage(match place {
        Place::AskOnce => crate::hitch::Part::Asking,
        Place::Steps => crate::hitch::Part::Steps,
        Place::Execute => crate::hitch::Part::HostExecute,
        _ => crate::hitch::Part::Execute,
    });
    if stages_timed() {
        stage_to(Some(place as u8), Instant::now());
    }
    if !larp_tracy::ON {
        return;
    }
    drop(STAGE.with(|s| s.take()));
    let next = of(place);
    STAGE.with(|s| *s.borrow_mut() = Some(next));
}

/// A wait or host call, a zone until it goes.
pub(crate) fn within(kind: Kind) -> Zone {
    use larp_tracy::location as at;
    if !larp_tracy::connected() {
        return Zone::off();
    }
    Zone::at(match kind {
        Kind::Landings => at!("wait: landings or the card"),
        Kind::Lock => at!("wait: the submission lock"),
        Kind::Host => at!("host call"),
    })
}

/// `f`, a host call of the layer's own ([`Kind::Host`]).
pub(crate) fn host<R>(f: impl FnOnce() -> R) -> R {
    let _host = within(Kind::Host);
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stages_line_names_each_stage_of_a_submission_per_frame() {
        assert_eq!(STAGE_NAMES[Place::Lock as usize], "lock");
        assert!(STAGE_NAMES[Place::CardBefore as usize].starts_with("card_before"));
        assert_eq!(STAGE_NAMES[Place::Sync as usize], "waited-for");
        let mut us = [0; STAGES];
        us[Place::SmallSend as usize] = 12_000;
        us[Place::Begin as usize] = 3_000;
        let line = stages_text(4.0, &us, 400);
        assert!(line.contains("100.0 submissions"), "{line}");
        assert!(line.contains("small_send (signal_copies, sparse, inline copies) 3.00"), "{line}");
        assert!(line.contains("begin (make_waiting, order, object_send) 0.75"), "{line}");
        assert!(line.contains("lock 0.00"), "{line}");
    }

    #[test]
    fn a_queue_call_is_evaluated_once_in_place_and_its_value_kept() {
        // (`queue_call!` adds a clock around the expression and nothing else: the order of
        // what it wraps and what comes after is as written, whether or not it times.)
        let mut order = Vec::new();
        order.push(1);
        let got = crate::submitzones::queue_call!(Execute, {
            order.push(2);
            7
        });
        order.push(3);
        assert_eq!((got, order), (7, vec![1, 2, 3]));
        fn early() -> Result<u32, ()> {
            let v: u32 = crate::submitzones::queue_call!(Signal, Err::<u32, ()>(())?);
            Ok(v)
        }
        assert_eq!(early(), Err(()));
    }

    #[test]
    fn the_queue_calls_line_says_each_kind_per_frame() {
        let line = queue_calls_text(4.0, &[8_000, 400, 0, 1_600], &[40, 8, 0, 4]);
        assert!(line.contains("2.50 in all"), "{line}");
        assert!(line.contains("execute 2.00 (10.0 calls)"), "{line}");
        assert!(line.contains("tiles 0.40 (1.0 calls)"), "{line}");
    }

    #[test]
    fn a_submission_inside_another_is_timed_in_its_own_stages() {
        // (On this thread only: the sums are shared, so only what the
        // thread-local stage says is looked at.)
        let t0 = Instant::now();
        TIMED.with(|t| t.set(Some((Place::Steps as u8, t0))));
        stage_to(Some(Place::Flush as u8), t0 + std::time::Duration::from_millis(2));
        assert_eq!(TIMED.with(Cell::get).map(|(s, _)| s), Some(Place::Flush as u8));
        stage_to(None, t0 + std::time::Duration::from_millis(3));
        assert!(TIMED.with(Cell::get).is_none());
        // Outside a submission a stage is not taken up.
        stage_to(Some(Place::Most as u8), t0);
        assert!(TIMED.with(Cell::get).is_none());
    }
}
