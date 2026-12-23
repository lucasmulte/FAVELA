//! FAVELA (22/12): whose a long frame is (`LARP_HITCH_LEDGER`, off unless
//! asked for): one line for every frame of the title's longer than the
//! limit, with what the thread that submits and presents did in it.
//!
//! The log's frame lines are averages of five seconds, and the longest frame
//! in them has no cause. Driving, the owner's session of 21/12 had twice the
//! frames over 50 ms it had on foot, and nearly none with an event of the log
//! beside it. The time between two presents is taken where the title's
//! present returns ([`crate::host`]'s meter), so it is, to the microsecond,
//! what that one thread did in between: our calls, each [`Part`] of them
//! timed without what it has inside it, and the rest, outside our calls,
//! where the thread runs the title's code or waits for the title's other
//! threads. A part's time over what it usually takes, against the frame's
//! over what a frame usually takes, says whose the frame is ([`whose`]); if
//! the time is outside our calls the frame's steps say which of the title's
//! threads was late (`crate::framechain`); if no one has half of it, the line
//! says so.
//!
//! What the other threads did meanwhile (storage reads landed, pipelines made
//! by workers) is on the line and is never the owner: it is beside the frame,
//! not in it.
//!
//! Measurement only: the calls, their order and their threads stay as they
//! are. Off, each place costs the look at one flag.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// What a thread of ours or the title's does in the layer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub(crate) enum Part {
    /// The title's `ExecuteCommandLists`, less all below.
    Execute,
    /// The write-watch asking of a submission.
    Asking,
    /// The deferred steps of a submission's lists (copies, refreshes, fills).
    Steps,
    /// The host's `ExecuteCommandLists` and `Signal`.
    HostExecute,
    /// The title's present, less all below.
    Present,
    /// The title's queue `Signal` and `Wait`.
    Queue,
    /// Standing at a fence of the card's.
    CardWait,
    /// Standing for the line of flights to move.
    LineWait,
    /// Standing at a lock of the write watch's, a mapping change, or the
    /// jobs of a wide refresh.
    LockWait,
    /// Making a pipeline, a draw or dispatch waiting for it.
    PipelineMake,
    /// Waiting for a pipeline another thread makes.
    PipelineWait,
    /// Making the host texture of streamed levels.
    TextureMake,
    /// Standing at the lock of the streamed textures' handles.
    HandlesWait,
    /// The streamed textures' copies recorded and sent, their slots made
    /// again.
    HandlesSend,
    /// The texture events' uploads.
    TextureSend,
    /// Buffers' and the fed heap's copies gathered and sent.
    CopiesSend,
    /// Ray-tracing structure builds recorded.
    Structures,
    /// The sweep of every second.
    Sweep,
    /// What waited for the card to be let go, let go.
    Bury,
    /// A frame read back (a save's photo, a capture).
    ReadBack,
    /// A storage read's bytes landed in a streamed texture.
    Landed,
}

const PARTS: usize = Part::Landed as usize + 1;

const NAMES: [&str; PARTS] = [
    "ExecuteCommandLists (the rest of it)",
    "write-watch asking",
    "steps (copies, refreshes, fills)",
    "host execute and signal",
    "the present (the rest of it)",
    "queue signals and waits",
    "wait for the card",
    "wait for the line of flights",
    "wait at a watch lock",
    "pipeline made here",
    "wait for a pipeline",
    "streamed textures made",
    "wait at the texture handles' lock",
    "streamed textures' copies",
    "texture events' uploads",
    "buffer and heap copies",
    "ray-tracing builds recorded",
    "the second's sweep",
    "retired objects let go",
    "frame read back (photo, capture)",
    "storage reads landed",
];

/// Things counted beside the times.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Tally {
    /// Bytes of buffer and heap copies sent up.
    SentBytes,
    /// Structures built whole, and structures updated.
    StructuresBuilt,
    StructuresUpdated,
}

const TALLIES: usize = Tally::StructuresUpdated as usize + 1;

/// The threads that submit and present, and all others.
const SUBMITS: usize = 0;
const OTHERS: usize = 1;

/// Nanoseconds and times of each part since the start, by the kind of thread.
static NS: [[AtomicU64; PARTS]; 2] = [const { [const { AtomicU64::new(0) }; PARTS] }; 2];
static TIMES: [[AtomicU64; PARTS]; 2] = [const { [const { AtomicU64::new(0) }; PARTS] }; 2];
static TALLY: [AtomicU64; TALLIES] = [const { AtomicU64::new(0) }; TALLIES];

thread_local! {
    /// The part this thread is in and since when.
    static IN: Cell<Option<(Part, Instant)>> = const { Cell::new(None) };
    /// This thread made a queue call or a present of the title's.
    static SUBMITTER: Cell<bool> = const { Cell::new(false) };
}

/// The limit of `LARP_HITCH_LEDGER` in microseconds: none unless an on word
/// (40 ms) or a number of milliseconds from 5 on.
fn limit_of(value: Option<&str>) -> Option<u64> {
    let value = value?.trim();
    if let Ok(ms) = value.parse::<f64>()
        && ms != 1.0
    {
        return (ms >= 5.0 && ms.is_finite()).then_some((ms * 1e3) as u64);
    }
    ["1", "on", "true", "yes"].iter().any(|w| value.eq_ignore_ascii_case(w)).then_some(40_000)
}

fn limit() -> Option<u64> {
    static LIMIT: OnceLock<Option<u64>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let limit = limit_of(std::env::var("LARP_HITCH_LEDGER").ok().as_deref());
        if let Some(us) = limit {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_HITCH_LEDGER: every frame longer than {:.0} ms is said with whose it is (measurement only)",
                us as f64 / 1e3
            );
        }
        limit
    })
}

pub(crate) fn on() -> bool {
    limit().is_some()
}

/// A part until it is dropped; the part it is inside of goes on after it.
#[must_use]
pub(crate) struct Timed(Option<Option<Part>>);

impl Timed {
    pub(crate) const fn off() -> Timed {
        Timed(None)
    }
}

/// Adds what this thread spent in its part until `now`, and goes on in `next`.
fn go_on(next: Option<Part>, now: Instant) -> Option<Part> {
    let before = IN.with(|i| i.replace(next.map(|n| (n, now))));
    before.map(|(part, since)| {
        let kind = if SUBMITTER.with(Cell::get) { SUBMITS } else { OTHERS };
        NS[kind][part as usize].fetch_add(now.saturating_duration_since(since).as_nanos() as u64, Relaxed);
        part
    })
}

/// In `part` until what this returns is dropped.
pub(crate) fn time(part: Part) -> Timed {
    if !on() {
        return Timed(None);
    }
    if matches!(part, Part::Execute | Part::Present) {
        SUBMITTER.with(|s| s.set(true));
    }
    let outer = go_on(Some(part), Instant::now());
    let kind = if SUBMITTER.with(Cell::get) { SUBMITS } else { OTHERS };
    TIMES[kind][part as usize].fetch_add(1, Relaxed);
    Timed(Some(outer))
}

impl Drop for Timed {
    fn drop(&mut self) {
        if let Some(outer) = self.0.take() {
            go_on(outer, Instant::now());
        }
    }
}

/// The parts that are stages of one `ExecuteCommandLists`.
fn is_stage(part: Part) -> bool {
    matches!(part, Part::Execute | Part::Asking | Part::Steps | Part::HostExecute)
}

/// The submission this thread is in comes to stage `part`; nothing if the
/// thread is in none.
pub(crate) fn stage(part: Part) {
    if on() && IN.with(Cell::get).is_some_and(|(now, _)| is_stage(now) && now != part) {
        go_on(Some(part), Instant::now());
    }
}

/// `n` more of `what`.
pub(crate) fn tally(what: Tally, n: u64) {
    if on() {
        TALLY[what as usize].fetch_add(n, Relaxed);
    }
}

/// The steps of a frame that are the title's own threads', of
/// `crate::framechain`'s: the driver's sleep, the update with its wait for
/// the render thread, to the render thread's start, to the submit thread's.
const STEPS: usize = 4;
const STEP_NAMES: [&str; STEPS] = [
    "the driver's sleep before the tick",
    "the title's update (and its wait for the render thread)",
    "the render thread beginning late",
    "the submit thread beginning late",
];

/// Whose a long frame is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Owner {
    Part(usize),
    Step(usize),
    /// Half of it or more is outside our calls, and no step has it.
    Outside,
    None,
}

const OWNERS: usize = PARTS + STEPS + 2;

impl Owner {
    fn index(self) -> usize {
        match self {
            Owner::Part(i) => i,
            Owner::Step(i) => PARTS + i,
            Owner::Outside => PARTS + STEPS,
            Owner::None => PARTS + STEPS + 1,
        }
    }

    fn name(index: usize) -> &'static str {
        match index {
            i if i < PARTS => NAMES[i],
            i if i < PARTS + STEPS => STEP_NAMES[i - PARTS],
            i if i == PARTS + STEPS => "outside our calls, no step of the title's",
            _ => "no owner",
        }
    }
}

/// A frame's figures in milliseconds: the time between presents, the
/// submitting thread's parts, and the steps (none: Reflex numbers no frames).
#[derive(Clone, Copy, Default)]
struct Frame {
    ms: f64,
    parts: [f64; PARTS],
    steps: Option<[f64; STEPS]>,
}

impl Frame {
    fn outside(&self) -> f64 {
        (self.ms - self.parts.iter().sum::<f64>()).max(0.0)
    }
}

/// Whose `frame` is, against the `usual` one: who took half or more of what
/// it is longer by, the one that took most of it first.
fn whose(frame: &Frame, usual: &Frame) -> Owner {
    let half = (frame.ms - usual.ms) / 2.0;
    if half <= 0.0 {
        return Owner::None;
    }
    let most = |now: &[f64], before: &[f64]| {
        let over = now.iter().zip(before).map(|(n, b)| n - b).enumerate();
        over.max_by(|a, b| a.1.total_cmp(&b.1)).filter(|&(_, over)| over >= half)
    };
    let part = most(&frame.parts, &usual.parts);
    let outside = frame.outside() - usual.outside();
    if let Some((i, over)) = part
        && over >= outside
    {
        return Owner::Part(i);
    }
    if outside < half {
        return Owner::None;
    }
    match (frame.steps, usual.steps) {
        (Some(now), Some(before)) => most(&now, &before).map_or(Owner::Outside, |(i, _)| Owner::Step(i)),
        _ => Owner::Outside,
    }
}

/// Moves `usual` a little towards `frame`, a frame under the limit.
fn learn(usual: &mut Frame, frame: &Frame, seen: u64) {
    let share = 1.0 / (seen.min(63) + 1) as f64;
    let step = |u: &mut f64, n: f64| *u += (n - *u) * share;
    step(&mut usual.ms, frame.ms);
    for (u, n) in usual.parts.iter_mut().zip(frame.parts) {
        step(u, n);
    }
    if let Some(now) = frame.steps {
        match &mut usual.steps {
            Some(before) => before.iter_mut().zip(now).for_each(|(u, n)| step(u, n)),
            none => *none = Some(now),
        }
    }
}

/// What only rises, read at each present.
#[derive(Clone, Copy)]
struct Read {
    ns: [[u64; PARTS]; 2],
    times: [[u64; PARTS]; 2],
    tally: [u64; TALLIES],
    made: [u64; 2],
}

fn read() -> Read {
    Read {
        ns: std::array::from_fn(|k| NS[k].each_ref().map(|n| n.load(Relaxed))),
        times: std::array::from_fn(|k| TIMES[k].each_ref().map(|n| n.load(Relaxed))),
        tally: TALLY.each_ref().map(|n| n.load(Relaxed)),
        made: crate::made::ALL.each_ref().map(|n| n.load(Relaxed)),
    }
}

struct Ledger {
    last: Option<Read>,
    usual: Frame,
    seen: u64,
    /// This thread's cycles and the processor's clock at the present before.
    ran: Option<(u32, u64, u64)>,
    usual_core: f64,
    said: u64,
    since: Option<Instant>,
    frames: u64,
    /// Frames over 33.3 and over 50 ms since the minute's line.
    over: [u64; 2],
    owners: [(u32, f64); OWNERS],
}

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger {
    last: None,
    usual: Frame { ms: 0.0, parts: [0.0; PARTS], steps: None },
    seen: 0,
    ran: None,
    usual_core: 0.0,
    said: 0,
    since: None,
    frames: 0,
    over: [0; 2],
    owners: [(0, 0.0); OWNERS],
});

/// Frames looked at before any is said: the title's start has no usual frame.
const SEEN_FIRST: u64 = 120;
/// Lines of one run at most; the minute's line goes on.
const SAID_MOST: u64 = 5000;
/// A longer time between presents is a loading, not a frame.
const LOADING_US: u32 = 2_000_000;

/// The share of the time since the last call this thread was on a core
/// (none: the first call, or another thread's).
fn on_core(ran: &mut Option<(u32, u64, u64)>) -> Option<f64> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn QueryThreadCycleTime(thread: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
        }
        let mut cycles = 0;
        // SAFETY: the calling thread's own handle and a place for the figure.
        let (ok, clock) = unsafe {
            let thread = windows_sys::Win32::System::Threading::GetCurrentThread();
            (QueryThreadCycleTime(thread, &mut cycles), std::arch::x86_64::_rdtsc())
        };
        if ok == 0 {
            return None;
        }
        let id = crate::host::thread_id();
        let before = ran.replace((id, cycles, clock));
        before.filter(|&(thread, ..)| thread == id).map(|(_, c, t)| {
            cycles.saturating_sub(c) as f64 / clock.saturating_sub(t).max(1) as f64
        })
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = ran;
        None
    }
}

/// The title presented a frame, `interval` microseconds after the one before
/// it (on the thread that presents).
pub(crate) fn frame(interval: Option<u32>) {
    let Some(limit) = limit() else { return };
    // The part under way ends here for this frame and goes on in the next.
    let now = Instant::now();
    let part = IN.with(Cell::get).map(|(part, _)| part);
    go_on(part, now);
    let read = read();
    let mut ledger = LEDGER.lock().unwrap_or_else(|e| e.into_inner());
    let l = &mut *ledger;
    let core = on_core(&mut l.ran);
    let before = l.last.replace(read);
    let (Some(before), Some(interval)) = (before, interval) else { return };
    if interval >= LOADING_US {
        return;
    }
    let mut frame = Frame { ms: f64::from(interval) / 1e3, ..Frame::default() };
    for (i, ms) in frame.parts.iter_mut().enumerate() {
        *ms = read.ns[SUBMITS][i].saturating_sub(before.ns[SUBMITS][i]) as f64 / 1e6;
    }
    let steps = crate::framechain::last();
    frame.steps = steps.map(|s| std::array::from_fn(|i| s[i] as f64 / 1e6));
    l.frames += 1;
    l.over[0] += u64::from(frame.ms > 33.3);
    l.over[1] += u64::from(frame.ms > 50.0);
    if u64::from(interval) <= limit {
        learn(&mut l.usual, &frame, l.seen);
        if let Some(core) = core {
            l.usual_core += (core - l.usual_core) / (l.seen.min(63) + 1) as f64;
        }
        l.seen += 1;
    } else if l.seen >= SEEN_FIRST {
        let owner = whose(&frame, &l.usual);
        let sum = &mut l.owners[owner.index()];
        sum.0 += 1;
        sum.1 += frame.ms - l.usual.ms;
        l.said += 1;
        if l.said <= SAID_MOST {
            let text = text(&frame, &l.usual, owner, &before, &read, core.map(|c| (c, l.usual_core)));
            tracing::info!(target: "larp_gpu::host", "{text}{}", card());
        }
    }
    let since = *l.since.get_or_insert(now);
    if now.duration_since(since).as_secs() >= 60 {
        let text = minute(now.duration_since(since).as_secs_f64() / 60.0, l.frames, l.over, &l.owners);
        (l.since, l.frames, l.over, l.owners) = (Some(now), 0, [0; 2], [(0, 0.0); OWNERS]);
        tracing::info!(target: "larp_gpu::host", "{text}");
    }
}

/// The card's memory in use against its budget, for the end of a line.
fn card() -> String {
    crate::cardmem::figures()
        .map_or(String::new(), |f| format!("; the card's memory {} of {} MB", f.used >> 20, f.budget >> 20))
}

fn text(frame: &Frame, usual: &Frame, owner: Owner, before: &Read, now: &Read, core: Option<(f64, f64)>) -> String {
    let mut parts: Vec<(usize, f64)> =
        frame.parts.iter().zip(&usual.parts).map(|(n, u)| n - u).enumerate().filter(|p| p.1 >= 0.3).collect();
    parts.sort_by(|a, b| b.1.total_cmp(&a.1));
    let parts: Vec<String> = parts
        .iter()
        .take(6)
        .map(|&(i, _)| format!("{} {:.1} ({:.1})", NAMES[i], frame.parts[i], usual.parts[i]))
        .collect();
    let core = core.map_or(String::new(), |(now, usual)| {
        format!("; the submitting thread on a core {:.0}% ({:.0}%)", now * 100.0, usual * 100.0)
    });
    let steps = frame.steps.map_or(String::new(), |now| {
        let before = usual.steps.unwrap_or_default();
        let each: Vec<String> =
            (0..STEPS).map(|i| format!("{} {:.1} ({:.1})", STEP_NAMES[i], now[i], before[i])).collect();
        format!("; the title's threads: {}", each.join(", "))
    });
    let n = |kind: usize, part: Part| now.times[kind][part as usize].saturating_sub(before.times[kind][part as usize]);
    let ms = |kind: usize, part: Part| {
        now.ns[kind][part as usize].saturating_sub(before.ns[kind][part as usize]) as f64 / 1e6
    };
    let t = |what: Tally| now.tally[what as usize].saturating_sub(before.tally[what as usize]);
    format!(
        "hitch: a frame of {:.1} ms (usually {:.1}); owner: {}; the submitting thread's parts over the usual, ms (usually): \
         {}; outside our calls {:.1} ({:.1}){core}{steps}; in the frame, all threads: streamed textures made {} here and {} \
         elsewhere, storage reads landed {} ({:.1} ms), pipelines made {} here and {} elsewhere, host objects made {} ({:.1} \
         MB), copies sent up {:.1} MB, structures built {} and updated {}",
        frame.ms,
        usual.ms,
        Owner::name(owner.index()),
        if parts.is_empty() { "none".to_owned() } else { parts.join(", ") },
        frame.outside(),
        usual.outside(),
        n(SUBMITS, Part::TextureMake),
        n(OTHERS, Part::TextureMake),
        n(OTHERS, Part::Landed),
        ms(OTHERS, Part::Landed),
        n(SUBMITS, Part::PipelineMake),
        n(OTHERS, Part::PipelineMake),
        now.made[0].saturating_sub(before.made[0]),
        now.made[1].saturating_sub(before.made[1]) as f64 / 1e6,
        t(Tally::SentBytes) as f64 / 1e6,
        t(Tally::StructuresBuilt),
        t(Tally::StructuresUpdated),
    )
}

/// The line of every minute: how many long frames, and whose.
fn minute(minutes: f64, frames: u64, over: [u64; 2], owners: &[(u32, f64); OWNERS]) -> String {
    let mut by: Vec<(usize, u32, f64)> =
        owners.iter().enumerate().filter(|(_, o)| o.0 > 0).map(|(i, o)| (i, o.0, o.1)).collect();
    by.sort_by_key(|&(_, n, _)| std::cmp::Reverse(n));
    let by: Vec<String> = by
        .iter()
        .map(|&(i, n, ms)| format!("{} {n} ({:.1} ms over the usual each)", Owner::name(i), ms / f64::from(n)))
        .collect();
    format!(
        "hitches of the last {minutes:.1} min, {frames} frames: over 33.3 ms {:.1} a minute, over 50 ms {:.1} a minute; the \
         ones said, by owner: {}",
        over[0] as f64 / minutes,
        over[1] as f64 / minutes,
        if by.is_empty() { "none".to_owned() } else { by.join(", ") },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usual() -> Frame {
        let mut f = Frame { ms: 30.0, steps: Some([0.0, 20.0, 1.0, 1.0]), ..Frame::default() };
        f.parts[Part::Execute as usize] = 6.0;
        f.parts[Part::CopiesSend as usize] = 4.0;
        f
    }

    #[test]
    fn the_limit_is_an_on_word_or_milliseconds() {
        assert_eq!(limit_of(None), None);
        for off in ["", "0", "off", "3", "-7", "NaN", "inf", "no"] {
            assert_eq!(limit_of(Some(off)), None, "{off}");
        }
        for on in ["1", " on ", "TRUE", "yes"] {
            assert_eq!(limit_of(Some(on)), Some(40_000), "{on}");
        }
        assert_eq!(limit_of(Some("33.3")), Some(33_300));
    }

    #[test]
    fn a_frame_is_the_parts_that_took_half_of_what_it_is_longer_by() {
        let usual = usual();
        let mut long = usual;
        long.ms = 60.0;
        long.parts[Part::TextureMake as usize] = 22.0;
        assert_eq!(whose(&long, &usual), Owner::Part(Part::TextureMake as usize));
        // A part that is long but usually is so is not the owner.
        let mut long = usual;
        long.ms = 60.0;
        assert_ne!(whose(&long, &usual), Owner::Part(Part::Execute as usize));
    }

    #[test]
    fn time_outside_our_calls_goes_to_the_step_that_was_late() {
        let usual = usual();
        let mut long = usual;
        long.ms = 60.0;
        long.steps = Some([0.0, 48.0, 1.0, 1.0]);
        assert_eq!(whose(&long, &usual), Owner::Step(1));
        long.steps = usual.steps;
        assert_eq!(whose(&long, &usual), Owner::Outside);
        long.steps = None;
        assert_eq!(whose(&long, &usual), Owner::Outside);
    }

    #[test]
    fn a_frame_no_one_has_half_of_has_no_owner() {
        let usual = usual();
        let mut long = usual;
        long.ms = 60.0;
        for part in [Part::Steps, Part::CopiesSend, Part::CardWait] {
            long.parts[part as usize] += 10.0;
        }
        assert_eq!(whose(&long, &usual), Owner::None);
        assert_eq!(whose(&usual, &usual), Owner::None);
    }

    #[test]
    fn the_usual_frame_follows_the_frames_under_the_limit() {
        let mut learnt = Frame::default();
        for seen in 0..500 {
            learn(&mut learnt, &usual(), seen);
        }
        assert!((learnt.ms - 30.0).abs() < 0.01);
        assert!((learnt.parts[Part::CopiesSend as usize] - 4.0).abs() < 0.01);
        assert!((learnt.steps.unwrap()[1] - 20.0).abs() < 0.01);
    }

    #[test]
    fn a_part_inside_another_is_timed_apart_from_it() {
        // (On a thread of its own: the part under way is the thread's. The sums are shared with
        // other tests, so only parts no other test enters are looked at.)
        std::thread::spawn(|| {
            let sum = |p: Part| NS[OTHERS][p as usize].load(Relaxed);
            let (outer, inner) = (sum(Part::Sweep), sum(Part::ReadBack));
            let t0 = Instant::now();
            let ms = std::time::Duration::from_millis;
            go_on(Some(Part::Sweep), t0);
            let was = go_on(Some(Part::ReadBack), t0 + ms(2));
            assert_eq!(was, Some(Part::Sweep));
            go_on(was, t0 + ms(7));
            go_on(None, t0 + ms(8));
            assert_eq!(sum(Part::Sweep) - outer, 3_000_000);
            assert_eq!(sum(Part::ReadBack) - inner, 5_000_000);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_lines_name_the_owner_and_what_went_beside() {
        let usual = usual();
        let mut long = usual;
        long.ms = 58.0;
        long.parts[Part::HandlesWait as usize] = 25.0;
        let zero = Read { ns: [[0; PARTS]; 2], times: [[0; PARTS]; 2], tally: [0; TALLIES], made: [0; 2] };
        let mut now = zero;
        now.times[OTHERS][Part::TextureMake as usize] = 41;
        now.tally[Tally::SentBytes as usize] = 3_500_000;
        let line = text(&long, &usual, whose(&long, &usual), &zero, &now, Some((0.4, 0.8)));
        for part in [
            "a frame of 58.0 ms (usually 30.0)",
            "owner: wait at the texture handles' lock;",
            "wait at the texture handles' lock 25.0 (0.0)",
            "on a core 40% (80%)",
            "0 here and 41 elsewhere",
            "3.5 MB",
        ] {
            assert!(line.contains(part), "{part} not in {line}");
        }
        let mut owners = [(0, 0.0); OWNERS];
        owners[Owner::Part(Part::HandlesWait as usize).index()] = (4, 100.0);
        owners[Owner::None.index()] = (1, 12.0);
        let line = minute(2.0, 3600, [90, 5], &owners);
        for part in ["over 33.3 ms 45.0 a minute", "over 50 ms 2.5", "lock 4 (25.0 ms", "no owner 1 (12.0 ms"] {
            assert!(line.contains(part), "{part} not in {line}");
        }
        assert_eq!(OWNERS, Owner::None.index() + 1);
    }
}
