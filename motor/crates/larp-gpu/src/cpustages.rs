//! FAVELA (16/12, frente C): the layer's CPU time by stage and by thread, in
//! any build, with `LARP_CPU_STAGES=1` (off unless set; read once). A
//! measurement switch: nothing it counts changes what the layer does.
//!
//! A stage is timed by the time stamp counter from its [`scope`] to the
//! guard's drop, on the thread that entered it, and summed in that thread's
//! row (written by its thread alone, read by the report). Stages nest: an
//! inner stage's time is also its outer stage's (the report says which are
//! inside which). Off, a scope is one relaxed load and a branch.
//!
//! With `LARP_FRAME_TIMELINE` the `S*` stages, and those alone, are also kept
//! one by one (`crate::timeline`), with the sums or without them.
//!
//! The report ([`line`], next to the frame line) gives, per frame, each
//! stage's ms and calls summed over threads (and µs a call), then each
//! thread that spent time in the layer: its CPU time by the system's count,
//! the part of it inside the title's calls into our lists and queues, and
//! its heaviest stages.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

/// The stages. The `L*` ones are the title's calls into a list (the
/// method's whole time); `D*` are inside a draw's or dispatch's call; `S*`
/// inside a submission's `small_send` stage (`crate::submitzones`).
#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Stage {
    LDraw,
    LDispatch,
    LIndirect,
    LTable,
    LConstants,
    LView,
    LInput,
    LTargets,
    LPipeline,
    LFixed,
    LBarrier,
    LCopy,
    LClear,
    LOther,
    DPrepare,
    DBind,
    DMark,
    DRoot,
    DTables,
    DMemory,
    DUserData,
    DRootViews,
    DHeapPass,
    DHeapCopies,
    DPromoted,
    DRootUav,
    DInput,
    DTargetsUsed,
    DHostCall,
    DNotes,
    QExecute,
    QPresent,
    SBatch,
    SOwned,
    SHeapFeed,
    SRuns,
    SRecord,
    SExecute,
    SReadback,
    SRetire,
    SSignal,
    SSparse,
    SInline,
}

const N: usize = Stage::SInline as usize + 1;
/// The `L*` stages: the title's list calls, which do not nest in each other.
const LIST_CALLS: std::ops::Range<usize> = Stage::LDraw as usize..Stage::LOther as usize + 1;

pub(crate) const NAMES: [&str; N] = [
    "list: draw/draw_indexed",
    "list: dispatch/mesh",
    "list: execute_indirect",
    "list: set table",
    "list: set constants",
    "list: set root view",
    "list: vertex/index buffers",
    "list: targets",
    "list: set pipeline",
    "list: fixed state (topology, viewports, scissors, blend, stencil, depth bounds, quad mask, heaps)",
    "list: barriers",
    "list: copies/resolves",
    "list: clears",
    "list: other (reset, close, writes, waits, queries, syncs, uploads)",
    "  draw: prepare (bind + inputs + targets)",
    "    bind",
    "      bind: card zone mark",
    "      bind: heaps, root signature, pipeline",
    "      bind: table lists / sampler tables",
    "      bind: memory by address",
    "      bind: user data (+ root constants)",
    "      bind: root CBV/SRV",
    "        root CBV/SRV: the heap pass (buffer views picked by index, once a frame)",
    "          heap pass: the copies held or brought up to date",
    "      bind: promoted table CBVs",
    "      bind: root UAVs",
    "    draw: vertex/index buffers",
    "    draw: targets noted",
    "  draw: the host list's Draw/Dispatch call",
    "  draw: notes (program, queries, counts)",
    "queue: the title's ExecuteCommandLists",
    "queue: the title's present",
    "  small_send: small_and_heap_send (all of it)",
    "    small_send: owned_sends (taken buffers, objects, readback)",
    "    small_send: heapfeed::take_for_send",
    "      copy_send: copy_runs",
    "      copy_send: CopyBufferRegion recording",
    "      copy_send: Close + ExecuteCommandLists (copy queue)",
    "    small_send: readback objects' list (record, Close, ExecuteCommandLists)",
    "    small_send: retire_release",
    "  small_send: signal_copies",
    "  small_send: sparse::send",
    "  small_send: flush_inline_copies",
];

/// What a scope does, as bits: 0 until the environment is read, then [`READ`] and the others.
static ASKED: AtomicU8 = AtomicU8::new(0);
const READ: u8 = 1;
/// Of [`asked`]: the stages are summed (`LARP_CPU_STAGES`).
const SUMMED: u8 = 2;
/// Of [`asked`]: those from [`Stage::SBatch`] on are kept one by one (`LARP_FRAME_TIMELINE`).
const KEPT: u8 = 4;
/// Of [`asked`]: a call into a list is told to [`crate::recordcores`] ([`tell_list_calls`]).
const TELLS: u8 = 8;

/// What a scope does: [`SUMMED`], [`KEPT`], [`TELLS`], or 0 for nothing.
fn asked() -> u8 {
    match ASKED.load(Relaxed) {
        0 => {
            let on = std::env::var("LARP_CPU_STAGES").is_ok_and(|v| v.trim() == "1");
            let kept = crate::timeline::frames() != 0;
            let asked = if on { SUMMED } else { 0 } | if kept { KEPT } else { 0 };
            ASKED.fetch_or(READ | asked, Relaxed);
            if on {
                tracing::info!(
                    "cpu stages: the layer's CPU time by stage and thread is counted (LARP_CPU_STAGES=1, a measurement \
                     switch)"
                );
            }
            asked
        }
        v => v & !READ,
    }
}

/// Whether the stages are summed.
fn on() -> bool {
    asked() & SUMMED != 0
}

/// Whether `stage` is timed at all with `asked`.
#[inline(always)]
fn timed(stage: Stage, asked: u8) -> bool {
    asked & SUMMED != 0 || asked & KEPT != 0 && stage as u8 >= Stage::SBatch as u8
}

/// From now on the title's calls into a list are told to
/// [`crate::recordcores::call`], timed or not.
pub(crate) fn tell_list_calls() {
    asked();
    ASKED.fetch_or(TELLS, Relaxed);
}

/// A thread's sums: written by its thread alone (a load and a store), read
/// by the report.
struct Row {
    tid: u32,
    handle: usize,
    ticks: [AtomicU64; N],
    calls: [AtomicU64; N],
    /// The report's last reading, per stage and of the thread's CPU time
    /// (100 ns).
    seen: Mutex<([u64; N], [u64; N], u64)>,
}

static ROWS: Mutex<Vec<&'static Row>> = Mutex::new(Vec::new());

thread_local! {
    static MINE: Cell<Option<&'static Row>> = const { Cell::new(None) };
}

fn row() -> &'static Row {
    MINE.with(|m| {
        if let Some(r) = m.get() {
            return r;
        }
        use windows_sys::Win32::System::Threading::{GetCurrentThreadId, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
        // SAFETY: plain calls; the handle is kept for the process's life.
        let tid = unsafe { GetCurrentThreadId() };
        let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid) } as usize;
        let r: &'static Row = Box::leak(Box::new(Row {
            tid,
            handle,
            ticks: [const { AtomicU64::new(0) }; N],
            calls: [const { AtomicU64::new(0) }; N],
            seen: Mutex::new(([0; N], [0; N], thread_cpu(handle))),
        }));
        ROWS.lock().unwrap_or_else(|e| e.into_inner()).push(r);
        m.set(Some(r));
        r
    })
}

fn thread_cpu(handle: usize) -> u64 {
    if handle == 0 {
        return 0;
    }
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetThreadTimes;
    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut a, mut b, mut k, mut u) = (z, z, z, z);
    // SAFETY: a live thread handle (or a dead thread's: the call still reads its times).
    unsafe { GetThreadTimes(handle as _, &mut a, &mut b, &mut k, &mut u) };
    let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    t(k) + t(u)
}

#[inline(always)]
fn stamp() -> u64 {
    // SAFETY: rdtsc exists on every x86-64 processor.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// A stage being timed until it is dropped.
pub(crate) struct Scope {
    at: u64,
    /// When it began for the timeline (0: not kept there).
    kept: u64,
    stage: u8,
}

/// Times `stage` on this thread until the guard is dropped (nothing when
/// off).
#[inline(always)]
pub(crate) fn scope(stage: Stage) -> Scope {
    let asked = asked();
    if asked == 0 {
        return Scope { at: 0, kept: 0, stage: u8::MAX };
    }
    if asked & TELLS != 0 && LIST_CALLS.contains(&(stage as usize)) {
        crate::recordcores::call();
    }
    if !timed(stage, asked) {
        return Scope { at: 0, kept: 0, stage: u8::MAX };
    }
    // (Known where this is called: most stages never ask.)
    let kept = if stage as u8 >= Stage::SBatch as u8 { crate::timeline::begins() } else { 0 };
    Scope { at: stamp(), kept, stage: stage as u8 }
}

impl Drop for Scope {
    #[inline(always)]
    fn drop(&mut self) {
        if self.stage == u8::MAX {
            return;
        }
        let d = stamp().wrapping_sub(self.at);
        if self.kept != 0 {
            crate::timeline::until_now(crate::timeline::What::Stage, self.kept, u64::from(self.stage), 0);
        }
        if !on() {
            return;
        }
        let r = row();
        let i = usize::from(self.stage);
        r.ticks[i].store(r.ticks[i].load(Relaxed).wrapping_add(d), Relaxed);
        r.calls[i].store(r.calls[i].load(Relaxed) + 1, Relaxed);
    }
}

/// Of the calling thread, by the time stamp counter: what the title's calls
/// into our lists took so far (the `L*` stages), and now. The difference of
/// two readings says how much of a stretch was such calls. `None` when off.
pub fn list_calls() -> Option<(u64, u64)> {
    if !on() {
        return None;
    }
    let r = row();
    Some((LIST_CALLS.map(|i| r.ticks[i].load(Relaxed)).fold(0, u64::wrapping_add), stamp()))
}

/// The counter's ticks a second, measured between two reports.
fn ticks_per_second() -> f64 {
    static LAST: Mutex<Option<(u64, std::time::Instant, f64)>> = Mutex::new(None);
    let now = (stamp(), std::time::Instant::now());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let rate = match *last {
        Some((t, i, r)) => {
            let s = now.1.saturating_duration_since(i).as_secs_f64();
            if s > 0.5 { now.0.wrapping_sub(t) as f64 / s } else { r }
        }
        None => 0.0,
    };
    *last = Some((now.0, now.1, rate));
    rate
}

/// The stages since the last call, per frame, as lines; empty when off.
/// The first call only takes the starting point. Frames: the title's
/// presents counted since the last call (the report runs every few
/// seconds while `frames` is the last second's count); `frames` when no
/// present was counted.
pub(crate) fn line(frames: f64) -> Vec<String> {
    if !on() {
        return Vec::new();
    }
    let rate = ticks_per_second();
    let frames = frames.max(1.0);
    let rows: Vec<&'static Row> = ROWS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut all_ticks = [0u64; N];
    let mut all_calls = [0u64; N];
    let mut deltas = Vec::with_capacity(rows.len());
    for r in rows {
        let ticks: [u64; N] = std::array::from_fn(|i| r.ticks[i].load(Relaxed));
        let calls: [u64; N] = std::array::from_fn(|i| r.calls[i].load(Relaxed));
        let cpu = thread_cpu(r.handle);
        let mut seen = r.seen.lock().unwrap_or_else(|e| e.into_inner());
        let dt: [u64; N] = std::array::from_fn(|i| ticks[i].wrapping_sub(seen.0[i]));
        let dc: [u64; N] = std::array::from_fn(|i| calls[i].wrapping_sub(seen.1[i]));
        let dcpu = cpu.saturating_sub(seen.2);
        *seen = (ticks, calls, cpu);
        drop(seen);
        for i in 0..N {
            all_ticks[i] += dt[i];
            all_calls[i] += dc[i];
        }
        deltas.push((r.tid, dt, dc, dcpu));
    }
    let presents = all_calls[Stage::QPresent as usize];
    let frames = if presents > 0 { presents as f64 } else { frames };
    let mut threads: Vec<(f64, String)> = Vec::new();
    for (tid, dt, dc, dcpu) in deltas {
        if rate <= 0.0 {
            continue;
        }
        let ms = |t: u64| t as f64 / rate * 1e3 / frames;
        let lists: u64 = LIST_CALLS.map(|i| dt[i]).sum();
        let queue = dt[Stage::QExecute as usize] + dt[Stage::QPresent as usize];
        let small: u64 = [Stage::SBatch, Stage::SSignal, Stage::SSparse, Stage::SInline].iter().map(|&i| dt[i as usize]).sum();
        if ms(lists + queue + small) < 0.05 {
            continue;
        }
        let mut top: Vec<(u64, usize)> = (0..N).filter(|&i| dc[i] > 0).map(|i| (dt[i], i)).collect();
        top.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        let tops: Vec<String> = top
            .iter()
            .take(6)
            .map(|&(t, i)| format!("{} {:.2} ({:.0})", NAMES[i].trim(), ms(t), dc[i] as f64 / frames))
            .collect();
        threads.push((
            ms(lists + queue),
            format!(
                "thread {}: CPU {:.2} ms, in list calls {:.2} ms ({:.0} calls), in queue calls {:.2} ms; {}",
                tid,
                dcpu as f64 / 1e4 / frames,
                ms(lists),
                LIST_CALLS.map(|i| dc[i]).sum::<u64>() as f64 / frames,
                ms(queue),
                tops.join(", ")
            ),
        ));
    }
    if rate <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let parts: Vec<String> = (0..N)
        .filter(|&i| all_calls[i] > 0)
        .map(|i| {
            let ms = all_ticks[i] as f64 / rate * 1e3 / frames;
            let c = all_calls[i] as f64 / frames;
            format!("{} {:.3} ms {:.0} calls {:.2} us", NAMES[i].trim(), ms, c, if c > 0.0 { ms * 1e3 / c } else { 0.0 })
        })
        .collect();
    out.push(format!(
        "cpu stages per frame, summed over threads (LARP_CPU_STAGES; {frames:.0} frames by the title's presents; stages \
         nest as named: bind inside prepare, copy_send's inside small_and_heap_send's): {}",
        parts.join("; ")
    ));
    threads.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    for (_, t) in threads {
        out.push(format!("cpu stages per frame (LARP_CPU_STAGES), {t}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timeline_alone_times_only_the_sends_stages() {
        for stage in [Stage::LDraw, Stage::DBind, Stage::QExecute, Stage::QPresent] {
            assert!(!timed(stage, 0) && !timed(stage, KEPT));
            assert!(timed(stage, SUMMED) && timed(stage, SUMMED | KEPT));
        }
        for stage in [Stage::SBatch, Stage::SHeapFeed, Stage::SInline] {
            assert!(!timed(stage, 0));
            assert!(timed(stage, KEPT) && timed(stage, SUMMED) && timed(stage, SUMMED | KEPT));
        }
        // The names stand by the stages' numbers, in the reports and in the timeline's file.
        assert_eq!(NAMES[Stage::SHeapFeed as usize].trim(), "small_send: heapfeed::take_for_send");
        assert_eq!(NAMES[Stage::SInline as usize].trim(), "small_send: flush_inline_copies");
    }

    #[test]
    fn a_scope_is_nothing_with_both_switches_unset() {
        // (Neither is set in the tests.)
        assert_eq!(asked(), 0);
        let scope = scope(Stage::SHeapFeed);
        assert_eq!((scope.at, scope.kept, scope.stage), (0, 0, u8::MAX));
        assert!(list_calls().is_none());
    }
}
