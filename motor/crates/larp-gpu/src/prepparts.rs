//! FAVELA 22/12 (RE do preparo, `RE-PREPARO-2026-12-22.md` section 4):
//! the parts of a title list that hold only draws, which threads of ours
//! could translate side by side (`LARP_PREP_PARTS`), and their census
//! (`LARP_PREP_PARTS_CENSUS=1`).
//!
//! The title records some lists alone on one thread while its other
//! recording threads stand idle, and nearly all of that time is the bind
//! of each draw (`crate::draw::State::bind`). A list of the title's can
//! already be several host lists in order (`crate::list::cut`,
//! `crate::draw::State::replay`): a run of draws with nothing between
//! them that orders memory (no barrier, copy, clear, resolve, query, wait
//! or value write, no work of the layer's, and no program that writes
//! memory or textures) could be cut in parts, each translated by a thread
//! of ours into a host list of its own.
//!
//! What this build has of it is the census and the pure decisions (what
//! ends a run, into how many parts a run goes, the switch's values).
//! `LARP_PREP_PARTS` is read and said, and translates nothing yet: the
//! census projects with its thread count. The census is a measurement
//! switch: nothing it counts changes what the layer records.
//!
//! The census follows each title list on the thread that records it: a
//! draw or dispatch call ([`drawn`]) with the time of its binds and what
//! its programs write ([`bind`]), the calls that end a run ([`broke`]),
//! and the list's close or reset ([`ended`]), where its figures join the
//! thread's sums. The report ([`line`], next to the frame line, under
//! `larp_gpu::host`) gives them per frame.
//!
//! What a sum over the frame cannot say is whether the runs worth cutting
//! are the ones the frame waits for. So the census also keeps when each
//! list was opened and closed ([`opened`], [`closed`]), which submission
//! took it and when that began ([`submitted`]), and at each present
//! ([`presented`]) looks at the frame that ends: the list closed last, how
//! much earlier the other threads were done, and the cuttable runs of the
//! thread that was last ([`frame_tail`]). Medians over the frames are
//! reported, not means: frames differ.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::Relaxed};

use crate::object::This;

/// The fewest draws a part is cut for: a part costs a host list, the
/// fixed state set again (`State::replay`) and its tables' lists made
/// again. A guess until the census and an A/B say otherwise.
pub(crate) const PART_DRAWS: u64 = 64;

/// The most translating threads `LARP_PREP_PARTS` gives.
pub(crate) const PARTS_MOST: usize = 8;

/// The thread count the census projects with when `LARP_PREP_PARTS` is
/// not set.
const CENSUS_PARTS: usize = 3;

/// The translating threads a value of `LARP_PREP_PARTS` asks for: unset,
/// empty or an off word (`0`, `off`, `false`, `no`) none, which is off;
/// an on word (`1`, `on`, `true`, `yes`) two, the fewest that run side by
/// side; a number from 2 up that many, at most [`PARTS_MOST`]. Case and
/// padding are ignored; any other spelling warns and is off.
pub(crate) fn parts_from(value: Option<&str>) -> usize {
    let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return 0;
    };
    match v.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => 0,
        "1" | "on" | "true" | "yes" => 2,
        n => match n.parse::<usize>() {
            Ok(0) => 0,
            Ok(1) => 2,
            Ok(n) => n.min(PARTS_MOST),
            Err(_) => {
                tracing::warn!(
                    target: "larp_gpu::host",
                    value = v,
                    "LARP_PREP_PARTS: not an on or off word nor a thread count; off"
                );
                0
            }
        },
    }
}

/// `LARP_PREP_PARTS` (opt-in, read once): the translating threads asked
/// for, 0 when off ([`parts_from`]).
pub(crate) fn parts() -> usize {
    static ASKED: OnceLock<usize> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let value = std::env::var("LARP_PREP_PARTS").ok();
        let threads = parts_from(value.as_deref());
        tracing::info!(
            target: "larp_gpu::host",
            threads,
            built = false,
            "perf: draw-only parts of a title list translated side by side (LARP_PREP_PARTS): read, not built in this \
             build (lists are recorded as before; the census projects with the thread count)"
        );
        threads
    })
}

/// `LARP_PREP_PARTS_CENSUS=1` (opt-in, read at the title's first list
/// call): whether the census counts. Off, a hook is one relaxed load and
/// a branch.
#[inline]
pub(crate) fn census_on() -> bool {
    // 0: not read yet, 1: off, 2: on.
    static ON: AtomicU8 = AtomicU8::new(0);
    match ON.load(Relaxed) {
        0 => census_read(&ON),
        v => v == 2,
    }
}

#[cold]
fn census_read(cell: &AtomicU8) -> bool {
    let on = larp_core::switch::on("LARP_PREP_PARTS_CENSUS");
    cell.store(if on { 2 } else { 1 }, Relaxed);
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let threads = parts();
        tracing::info!(
            target: "larp_gpu::host",
            on,
            projects_with = projected(threads),
            "perf: census of the draw-only parts of the title's lists (LARP_PREP_PARTS_CENSUS, a measurement switch)"
        );
    });
    on
}

/// The thread count the census projects with: what `LARP_PREP_PARTS`
/// asks for, or [`CENSUS_PARTS`].
fn projected(asked: usize) -> usize {
    if asked == 0 { CENSUS_PARTS } else { asked }
}

/// Why a run of draws ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Why {
    /// The title's barriers and barrier groups.
    Barrier,
    /// Copies of buffers, textures and memory.
    Copy,
    /// Clears of targets.
    Clear,
    /// A multisample resolve.
    Resolve,
    /// A query begun, ended or resolved.
    Query,
    /// A wait for a memory value or for earlier work.
    Wait,
    /// A bottom-of-pipe value write.
    Write,
    /// Work of the layer's recorded in the middle of the list (ray
    /// tracing structures, an upscaler, a copy back).
    Layer,
    /// A draw or dispatch whose programs can store to buffer memory
    /// (`Translated::stores`): what binds after it depends on it
    /// (`HostList::defers_gpu_write`).
    Stores,
    /// A draw or dispatch whose programs can store to textures
    /// (`Translated::stores_images`).
    Images,
}

const WHYS: usize = Why::Images as usize + 1;

const WHY_NAMES: [&str; WHYS] = [
    "barriers",
    "copies",
    "clears",
    "resolves",
    "queries",
    "waits",
    "value writes",
    "layer work",
    "draws that store to memory",
    "draws that store to textures",
];

/// What the programs of a draw or dispatch can write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wrote {
    /// Buffer memory (`Translated::stores`).
    pub(crate) memory: bool,
    /// Textures through unordered access (`Translated::stores_images`).
    pub(crate) images: bool,
}

/// Whether a draw or dispatch that writes `wrote` ends the run it comes
/// in, and why: only one that writes nothing stays in a run.
pub(crate) fn draw_breaks(wrote: Wrote) -> Option<Why> {
    if wrote.memory {
        Some(Why::Stores)
    } else if wrote.images {
        Some(Why::Images)
    } else {
        None
    }
}

/// Into how many parts a run of `draws` draws goes with `threads`
/// translating threads: each part at least [`PART_DRAWS`] draws, at most
/// one part a thread; 1 when the run stays whole.
pub(crate) fn parts_of(draws: u64, threads: usize) -> usize {
    let by_size = usize::try_from(draws / PART_DRAWS).unwrap_or(usize::MAX);
    let parts = by_size.min(threads);
    if parts >= 2 { parts } else { 1 }
}

/// The runs are counted by their draws, in these classes.
const BUCKETS: usize = 5;

const BUCKET_NAMES: [&str; BUCKETS] = ["1-7", "8-63", "64-255", "256-1023", "1024+"];

/// The class of a run of `draws` draws ([`BUCKET_NAMES`]).
pub(crate) fn bucket(draws: u64) -> usize {
    match draws {
        0..=7 => 0,
        8..=63 => 1,
        64..=255 => 2,
        256..=1023 => 3,
        _ => 4,
    }
}

/// The census of one title list, or a sum of several.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListCensus {
    /// The title's draw and dispatch calls (indirect executions and mesh
    /// dispatches included), whether or not they ran.
    pub(crate) draws: u64,
    /// Of them, the compute dispatches.
    pub(crate) dispatches: u64,
    /// The time of their binds, in nanoseconds.
    pub(crate) bind_ns: u64,
    /// The calls that end a run, by [`Why`].
    pub(crate) breaks: [u64; WHYS],
    /// Of them, those that came after a draw and so ended a run.
    pub(crate) ended: [u64; WHYS],
    /// The runs, their draws and their binds' time, by [`bucket`].
    pub(crate) runs: [u64; BUCKETS],
    pub(crate) run_draws: [u64; BUCKETS],
    pub(crate) run_bind_ns: [u64; BUCKETS],
    /// The longest run, in draws.
    pub(crate) longest: u64,
    /// The runs that go in two parts or more ([`parts_of`]), their draws
    /// and their binds' time.
    pub(crate) split_runs: u64,
    pub(crate) split_draws: u64,
    pub(crate) split_bind_ns: u64,
    /// The binds' time of those runs with their parts side by side, at
    /// best: each run's time over its parts.
    pub(crate) side_bind_ns: u64,
    /// Of `split_bind_ns`, the runs that come after a draw or dispatch of
    /// the same list stored to buffer memory: a part's host list would
    /// not know those writes (`HostList::defers_gpu_write` is a host
    /// list's own), so such a run stays whole unless they are carried.
    pub(crate) stored_bind_ns: u64,
}

impl ListCensus {
    /// Adds `other` to this sum.
    pub(crate) fn add(&mut self, other: &ListCensus) {
        self.draws += other.draws;
        self.dispatches += other.dispatches;
        self.bind_ns += other.bind_ns;
        fn sum<const N: usize>(to: &mut [u64; N], from: &[u64; N]) {
            for (a, b) in to.iter_mut().zip(from) {
                *a += *b;
            }
        }
        sum(&mut self.breaks, &other.breaks);
        sum(&mut self.ended, &other.ended);
        sum(&mut self.runs, &other.runs);
        sum(&mut self.run_draws, &other.run_draws);
        sum(&mut self.run_bind_ns, &other.run_bind_ns);
        self.longest = self.longest.max(other.longest);
        self.split_runs += other.split_runs;
        self.split_draws += other.split_draws;
        self.split_bind_ns += other.split_bind_ns;
        self.side_bind_ns += other.side_bind_ns;
        self.stored_bind_ns += other.stored_bind_ns;
    }
}

/// One title list being recorded: its census so far and the run it is in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tracker {
    list: ListCensus,
    /// The open run: its draws and their binds' time.
    run_draws: u64,
    run_bind_ns: u64,
    /// A draw or dispatch of the list stored to buffer memory.
    stored: bool,
    /// When the open run's first and last draws were done ([`now`]).
    run_from: u64,
    run_last: u64,
    /// The list's runs of [`TAIL_RUN`] draws or more, with their times.
    long: Vec<Run>,
}

impl Tracker {
    /// A draw or dispatch call of the title's: `dispatch` a compute
    /// dispatch, `wrote` what its programs can write, `bind_ns` the time
    /// of its binds. `threads`: the translating threads projected with.
    pub(crate) fn draw(&mut self, dispatch: bool, wrote: Wrote, bind_ns: u64, threads: usize) {
        self.list.draws += 1;
        if dispatch {
            self.list.dispatches += 1;
        }
        self.list.bind_ns += bind_ns;
        if let Some(why) = draw_breaks(wrote) {
            self.broke(why, threads);
            return;
        }
        self.run_draws += 1;
        self.run_bind_ns += bind_ns;
    }

    /// The draw just counted was done `at`.
    fn stamp(&mut self, at: u64) {
        if self.run_draws == 1 {
            self.run_from = at;
        }
        self.run_last = at;
    }

    /// A call that ends a run.
    pub(crate) fn broke(&mut self, why: Why, threads: usize) {
        self.list.breaks[why as usize] += 1;
        if self.run_draws > 0 {
            self.list.ended[why as usize] += 1;
        }
        self.end_run(threads);
        // (After the run it ends: the store comes behind it.)
        if why == Why::Stores {
            self.stored = true;
        }
    }

    fn end_run(&mut self, threads: usize) {
        let draws = std::mem::take(&mut self.run_draws);
        let ns = std::mem::take(&mut self.run_bind_ns);
        if draws == 0 {
            return;
        }
        let b = bucket(draws);
        self.list.runs[b] += 1;
        self.list.run_draws[b] += draws;
        self.list.run_bind_ns[b] += ns;
        self.list.longest = self.list.longest.max(draws);
        if draws >= TAIL_RUN {
            self.long.push(Run {
                from: self.run_from,
                last: self.run_last,
                draws,
                bind_ns: ns,
                stored: self.stored,
            });
        }
        let parts = parts_of(draws, threads);
        if parts >= 2 {
            self.list.split_runs += 1;
            self.list.split_draws += draws;
            self.list.split_bind_ns += ns;
            self.list.side_bind_ns += ns / parts as u64;
            if self.stored {
                self.list.stored_bind_ns += ns;
            }
        }
    }

    /// The list is closed or reset: its census, and the tracker empty.
    pub(crate) fn finish(&mut self, threads: usize) -> ListCensus {
        self.end_run(threads);
        self.stored = false;
        std::mem::take(&mut self.list)
    }
}

/// The lists a thread recorded since the last report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Totals {
    /// The lists that recorded a draw or a call that ends a run.
    pub(crate) lists: u64,
    /// Of them, those with draws.
    pub(crate) drawing: u64,
    pub(crate) sum: ListCensus,
    /// The list with the most bind time (then the most draws), and the
    /// thread that recorded it.
    pub(crate) top: ListCensus,
    pub(crate) top_thread: u32,
}

impl Totals {
    /// A list `thread` recorded has ended.
    pub(crate) fn add(&mut self, thread: u32, list: &ListCensus) {
        self.lists += 1;
        if list.draws > 0 {
            self.drawing += 1;
        }
        self.sum.add(list);
        if (list.bind_ns, list.draws) > (self.top.bind_ns, self.top.draws) {
            self.top = list.clone();
            self.top_thread = thread;
        }
    }

    /// Adds another thread's lists.
    pub(crate) fn merge(&mut self, other: &Totals) {
        self.lists += other.lists;
        self.drawing += other.drawing;
        self.sum.add(&other.sum);
        if (other.top.bind_ns, other.top.draws) > (self.top.bind_ns, self.top.draws) {
            self.top = other.top.clone();
            self.top_thread = other.top_thread;
        }
    }
}

fn ms(ns: u64, frames: f64) -> f64 {
    ns as f64 / 1e6 / frames
}

/// The runs of `c` by class, as text; `frames` divides (1 for one list).
fn runs_text(c: &ListCensus, frames: f64) -> String {
    let parts: Vec<String> = (0..BUCKETS)
        .filter(|&b| c.runs[b] > 0)
        .map(|b| {
            format!(
                "{}: {:.1} runs {:.0} draws {:.3} ms",
                BUCKET_NAMES[b],
                c.runs[b] as f64 / frames,
                c.run_draws[b] as f64 / frames,
                ms(c.run_bind_ns[b], frames)
            )
        })
        .collect();
    parts.join("; ")
}

/// The breaks of `c` by kind, as text: each kind's calls and, in
/// brackets, those that ended a run.
fn breaks_text(c: &ListCensus, frames: f64) -> String {
    let parts: Vec<String> = (0..WHYS)
        .filter(|&w| c.breaks[w] > 0)
        .map(|w| format!("{} {:.1} ({:.1})", WHY_NAMES[w], c.breaks[w] as f64 / frames, c.ended[w] as f64 / frames))
        .collect();
    parts.join(", ")
}

/// The report's first line: all threads' lists, per frame.
pub(crate) fn summary(all: &Totals, frames: f64, threads: usize) -> String {
    let frames = frames.max(1.0);
    let s = &all.sum;
    format!(
        "draw-only parts census (LARP_PREP_PARTS_CENSUS=1), per frame: {:.1} lists with a draw or a break, {:.1} with \
         draws; {:.0} draws and dispatches ({:.0} dispatches), bind {:.3} ms; runs of draws with no break, by their \
         draws: [{}], the longest {} draws; breaks by kind, in brackets those that ended a run: [{}]; cut in up to {} \
         parts of {} draws or more: {:.1} runs, {:.0} draws, bind {:.3} ms where they are recorded, {:.3} ms with the \
         parts side by side ({:.3} ms less at best); of that bind, {:.3} ms in runs after a draw of their list stored \
         to memory (they stay whole unless the parts are told of the writes)",
        all.lists as f64 / frames,
        all.drawing as f64 / frames,
        s.draws as f64 / frames,
        s.dispatches as f64 / frames,
        ms(s.bind_ns, frames),
        runs_text(s, frames),
        s.longest,
        breaks_text(s, frames),
        threads,
        PART_DRAWS,
        s.split_runs as f64 / frames,
        s.split_draws as f64 / frames,
        ms(s.split_bind_ns, frames),
        ms(s.side_bind_ns, frames),
        ms(s.split_bind_ns.saturating_sub(s.side_bind_ns), frames),
        ms(s.stored_bind_ns, frames),
    )
}

/// The report's line of the heaviest list (one list, not per frame).
pub(crate) fn top_text(all: &Totals) -> String {
    let t = &all.top;
    format!(
        "draw-only parts census, the list with the most bind time since the last line: thread {}, {} draws and \
         dispatches ({} dispatches), bind {:.3} ms; runs: [{}], the longest {} draws; breaks: [{}]; {} runs of {} \
         draws go in parts: bind {:.3} ms, {:.3} ms side by side",
        all.top_thread,
        t.draws,
        t.dispatches,
        ms(t.bind_ns, 1.0),
        runs_text(t, 1.0),
        t.longest,
        breaks_text(t, 1.0),
        t.split_runs,
        t.split_draws,
        ms(t.split_bind_ns, 1.0),
        ms(t.side_bind_ns, 1.0),
    )
}

/// The report's line of one thread, per frame.
pub(crate) fn thread_text(thread: u32, of: &Totals, frames: f64) -> String {
    let frames = frames.max(1.0);
    let s = &of.sum;
    format!(
        "draw-only parts census, thread {}: {:.1} lists per frame, {:.0} draws and dispatches, bind {:.3} ms, of it \
         {:.3} ms in runs that go in parts ({:.0} draws), the longest run {} draws",
        thread,
        of.lists as f64 / frames,
        s.draws as f64 / frames,
        ms(s.bind_ns, frames),
        ms(s.split_bind_ns, frames),
        s.split_draws as f64 / frames,
        s.longest,
    )
}

/// A title draw or dispatch call in progress on this thread.
struct Draw {
    this: usize,
    dispatch: bool,
    wrote: Wrote,
    bind_ns: u64,
}

/// This thread's side of the census.
struct Mine {
    thread: u32,
    /// The title lists this thread records, by their address.
    open: Vec<(usize, Tracker)>,
    draw: Option<Draw>,
}

/// The most lists a thread follows at once: a list the title drops
/// without closing it is ended when another takes its place.
const OPEN_MOST: usize = 8;

impl Mine {
    fn tracker(&mut self, this: usize, threads: usize) -> &mut Tracker {
        if let Some(i) = self.open.iter().position(|(t, _)| *t == this) {
            return &mut self.open[i].1;
        }
        if self.open.len() >= OPEN_MOST {
            let (_, mut old) = self.open.remove(0);
            done(self.thread, old.finish(threads));
        }
        self.open.push((this, Tracker::default()));
        let last = self.open.len() - 1;
        &mut self.open[last].1
    }
}

thread_local! {
    static MINE: RefCell<Mine> = RefCell::new(Mine {
        // SAFETY: a plain call.
        thread: unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() },
        open: Vec::new(),
        draw: None,
    });
}

/// Runs `f` on this thread's side of the census; nothing while the
/// thread ends or inside another hook.
fn mine<R>(f: impl FnOnce(&mut Mine) -> R) -> Option<R> {
    MINE.try_with(|cell| cell.try_borrow_mut().ok().map(|mut m| f(&mut *m))).ok().flatten()
}

/// The lists that have ended since the last report, by thread.
static DONE: Mutex<Vec<(u32, Totals)>> = Mutex::new(Vec::new());

fn done(thread: u32, list: ListCensus) {
    let mut all = DONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, totals)) = all.iter_mut().find(|(t, _)| *t == thread) {
        totals.add(thread, &list);
        return;
    }
    let mut totals = Totals::default();
    totals.add(thread, &list);
    all.push((thread, totals));
}

/// A title draw or dispatch call being counted until it is dropped.
pub(crate) struct DrawScope(bool);

/// The title calls a draw or a dispatch (`dispatch`: a compute dispatch)
/// on its list `this`: counted when the guard is dropped, with the binds
/// made meanwhile ([`bind`]). Nothing when the census is off.
#[inline]
pub(crate) fn drawn(this: This, dispatch: bool) -> DrawScope {
    crate::timeline::drew(this as usize);
    if !census_on() {
        return DrawScope(false);
    }
    mine(|m| m.draw = Some(Draw { this: this as usize, dispatch, wrote: Wrote::default(), bind_ns: 0 }));
    DrawScope(true)
}

impl Drop for DrawScope {
    #[inline]
    fn drop(&mut self) {
        if !self.0 {
            return;
        }
        let threads = projected(parts());
        mine(|m| {
            if let Some(d) = m.draw.take() {
                let tracker = m.tracker(d.this, threads);
                tracker.draw(d.dispatch, d.wrote, d.bind_ns, threads);
                tracker.stamp(now());
            }
        });
    }
}

/// A bind being timed until it is dropped.
pub(crate) struct BindScope(Option<std::time::Instant>);

/// A bind begins (`State::bind`): inside a title draw or dispatch call
/// ([`drawn`]), its time and what its pipeline's programs can write
/// (`wrote`, asked only then) are the call's. Nothing when the census is
/// off or the bind is the layer's own.
#[inline]
pub(crate) fn bind(wrote: impl FnOnce() -> Wrote) -> BindScope {
    if !census_on() {
        return BindScope(None);
    }
    if mine(|m| m.draw.is_some()) != Some(true) {
        return BindScope(None);
    }
    let w = wrote();
    mine(|m| {
        if let Some(d) = m.draw.as_mut() {
            d.wrote.memory |= w.memory;
            d.wrote.images |= w.images;
        }
    });
    BindScope(Some(std::time::Instant::now()))
}

impl Drop for BindScope {
    #[inline]
    fn drop(&mut self) {
        let Some(at) = self.0 else {
            return;
        };
        let ns = u64::try_from(at.elapsed().as_nanos()).unwrap_or(u64::MAX);
        mine(|m| {
            if let Some(d) = m.draw.as_mut() {
                d.bind_ns = d.bind_ns.saturating_add(ns);
            }
        });
    }
}

/// The title calls something on its list `this` that ends a run of
/// draws: for the census (nothing when it is off), and for what the host
/// list keeps over a run (`crate::cardconstants::kept`: every call that
/// records other work on the card than draws and dispatches comes here).
#[inline]
pub(crate) fn broke(this: This, why: Why) {
    if crate::cardconstants::kept() {
        crate::list::with_recording_quiet(this, |host, _| host.other_work());
    }
    if !census_on() {
        return;
    }
    let threads = projected(parts());
    mine(|m| m.tracker(this as usize, threads).broke(why, threads));
}

/// The title's list `this` ends on this thread: its census joins the
/// thread's sums. The thread, and what the list was; an empty list for one
/// that recorded no draw and no break since it last ended.
fn ended(this: This) -> Option<(u32, ListCensus, Vec<Run>)> {
    let threads = projected(parts());
    mine(|m| {
        let Some(i) = m.open.iter().position(|(t, _)| *t == this as usize) else {
            return (m.thread, ListCensus::default(), Vec::new());
        };
        let (_, mut tracker) = m.open.remove(i);
        let list = tracker.finish(threads);
        done(m.thread, list.clone());
        (m.thread, list, tracker.long)
    })
}

/// The title resets its list `this`, which opens it. Nothing when the
/// census is off.
#[inline]
pub(crate) fn opened(this: This) {
    if !census_on() {
        return;
    }
    let _ = ended(this);
    let list = Recorded { opened: now(), ..Recorded::default() };
    LISTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(this as usize, list);
}

/// The title has closed its list `this`: every list, one with no draw
/// too, for a submission waits for it all the same. Nothing when the
/// census is off.
#[inline]
pub(crate) fn closed(this: This) {
    if !census_on() {
        return;
    }
    let Some((thread, census, long)) = ended(this) else {
        return;
    };
    let at = now();
    let mut lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    let lists = lists.get_or_insert_default();
    // (a list closed twice, or never reset: opened as it is closed)
    let list = lists.entry(this as usize).or_insert_with(|| Recorded { opened: at, ..Recorded::default() });
    list.closed = at;
    list.thread = thread;
    list.draws = census.draws - census.dispatches;
    list.dispatches = census.dispatches;
    list.long = long;
}

/// The title submits `these` lists, in one call that begins now. Nothing
/// when the census is off.
#[inline]
pub(crate) fn submitted(these: &[This]) {
    if !census_on() {
        return;
    }
    let at = now();
    let lists: Vec<Recorded> = {
        let mut all = LISTS.lock().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_default();
        these.iter().filter_map(|&l| all.remove(&(l as usize))).filter(|l| l.closed != 0).collect()
    };
    let mut frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    if frame.sent.len() < SENT_MOST {
        frame.sent.push(Sent { at, lists });
    }
}

/// The title presents: the frame that ends here is looked at, and the
/// next begins. Nothing when the census is off.
#[inline]
pub(crate) fn presented() {
    if !census_on() {
        return;
    }
    let at = now();
    let (from, sent) = {
        let mut frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
        (std::mem::replace(&mut frame.from, at), std::mem::take(&mut frame.sent))
    };
    // (the first present has no frame before it)
    if from == 0 {
        return;
    }
    if let Some(tail) = frame_tail(from, at, &sent, projected(parts())) {
        let mut tails = TAILS.lock().unwrap_or_else(|e| e.into_inner());
        if tails.len() < TAILS_MOST {
            tails.push(tail);
        }
    }
}

/// Where in a frame its tail begins, in nanoseconds after the present
/// before: the deck scene's recorders are full until about here.
const TAIL_FROM: u64 = 20_000_000;

/// The fewest draws of a run counted in the tail: three parts of
/// [`PART_DRAWS`].
const TAIL_RUN: u64 = 3 * PART_DRAWS;

/// A submission that begins this soon after the last of its lists was
/// closed waited for it, as far as the times tell.
const WAITED: u64 = 300_000;

/// The most submissions kept of a frame, and frames of a report.
const SENT_MOST: usize = 256;
const TAILS_MOST: usize = 4096;

/// Nanoseconds since the first look at the clock here, never 0.
fn now() -> u64 {
    static FIRST: OnceLock<std::time::Instant> = OnceLock::new();
    u64::try_from(FIRST.get_or_init(std::time::Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX).max(1)
}

/// A run of draws with no break, of [`TAIL_RUN`] draws or more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Run {
    from: u64,
    last: u64,
    draws: u64,
    bind_ns: u64,
    /// After a store to buffer memory in its list
    /// ([`ListCensus::stored_bind_ns`]).
    stored: bool,
}

/// A list of the title's as recorded, by the times of [`now`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recorded {
    opened: u64,
    /// 0 while it is open.
    closed: u64,
    thread: u32,
    draws: u64,
    dispatches: u64,
    long: Vec<Run>,
}

/// A submission: when its call began, and its lists.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sent {
    at: u64,
    lists: Vec<Recorded>,
}

struct Frame {
    /// When the present before it began; 0 before the first.
    from: u64,
    sent: Vec<Sent>,
}

/// The lists opened or closed and not submitted yet, by their address.
static LISTS: Mutex<Option<HashMap<usize, Recorded>>> = Mutex::new(None);
static FRAME: Mutex<Frame> = Mutex::new(Frame { from: 0, sent: Vec::new() });
static TAILS: Mutex<Vec<Tail>> = Mutex::new(Vec::new());

/// One submission of a frame, in nanoseconds after the present before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Step {
    at: u64,
    /// The last of its lists to close, and what that one held.
    closed: u64,
    draws: u64,
    dispatches: u64,
}

/// The end of a frame's recording, in nanoseconds after the present
/// before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tail {
    /// The present that ends the frame.
    end: u64,
    /// The list closed last: its times, and what it held.
    opened: u64,
    closed: u64,
    draws: u64,
    dispatches: u64,
    /// The submission that took it, from 1.
    taken_by: u64,
    /// When the last list of any other thread closed (0: none did).
    others: u64,
    /// Behind [`TAIL_FROM`], on the thread that closed last: the draws of
    /// its runs of [`TAIL_RUN`] or more and their binds' time; those after
    /// a store in their list apart.
    free_draws: u64,
    free_ns: u64,
    stored_draws: u64,
    stored_ns: u64,
    /// The most the frame's recording could end earlier with those runs in
    /// parts side by side: what their binds save, and no more than the
    /// other threads leave. Without the runs after a store, and with them.
    less: u64,
    less_with_stored: u64,
    steps: Vec<Step>,
}

/// The frame between the presents `from` and `end`, of the submissions
/// `sent`; none where no list was submitted. `threads`: as for
/// [`parts_of`].
pub(crate) fn frame_tail(from: u64, end: u64, sent: &[Sent], threads: usize) -> Option<Tail> {
    let after = |at: u64| at.saturating_sub(from);
    let every = || sent.iter().enumerate().flat_map(|(i, s)| s.lists.iter().map(move |l| (i, l)));
    let (by, last) = every().max_by_key(|(_, l)| l.closed)?;
    let others = every().filter(|(_, l)| l.thread != last.thread).map(|(_, l)| after(l.closed)).max().unwrap_or(0);
    let mut tail = Tail {
        end: after(end),
        opened: after(last.opened),
        closed: after(last.closed),
        draws: last.draws,
        dispatches: last.dispatches,
        taken_by: by as u64 + 1,
        others,
        ..Tail::default()
    };
    let (mut saves, mut saves_stored) = (0, 0);
    for run in every().filter(|(_, l)| l.thread == last.thread).flat_map(|(_, l)| &l.long) {
        // (a run that began before the tail counts by its share of time in it)
        let (a, b) = (after(run.from), after(run.last));
        let share = if a >= TAIL_FROM {
            1.0
        } else if b <= TAIL_FROM {
            continue;
        } else {
            (b - TAIL_FROM) as f64 / (b - a) as f64
        };
        let draws = (run.draws as f64 * share) as u64;
        if draws < TAIL_RUN {
            continue;
        }
        let ns = (run.bind_ns as f64 * share) as u64;
        let saved = ns - ns / parts_of(draws, threads) as u64;
        if run.stored {
            tail.stored_draws += draws;
            tail.stored_ns += ns;
            saves_stored += saved;
        } else {
            tail.free_draws += draws;
            tail.free_ns += ns;
            saves += saved;
        }
    }
    let room = tail.closed.saturating_sub(others);
    tail.less = saves.min(room);
    tail.less_with_stored = (saves + saves_stored).min(room);
    tail.steps = sent
        .iter()
        .map(|s| {
            let last = s.lists.iter().max_by_key(|l| l.closed);
            Step {
                at: after(s.at),
                closed: last.map_or(0, |l| after(l.closed)),
                draws: last.map_or(0, |l| l.draws),
                dispatches: last.map_or(0, |l| l.dispatches),
            }
        })
        .collect();
    Some(tail)
}

/// The value at `part` (0 to 1) of `of` over the frames, sorted.
fn at_part(tails: &[Tail], part: f64, of: impl Fn(&Tail) -> u64) -> u64 {
    let mut v: Vec<u64> = tails.iter().map(of).collect();
    v.sort_unstable();
    if v.is_empty() { 0 } else { v[((v.len() - 1) as f64 * part).round() as usize] }
}

/// The report's lines of the frames' ends; none without a frame.
pub(crate) fn tail_text(tails: &[Tail], threads: usize) -> Vec<String> {
    if tails.is_empty() {
        return Vec::new();
    }
    let ms = |of: &dyn Fn(&Tail) -> u64| {
        format!("{:.2} ({:.2})", at_part(tails, 0.5, of) as f64 / 1e6, at_part(tails, 0.9, of) as f64 / 1e6)
    };
    let n = |of: &dyn Fn(&Tail) -> u64| format!("{} ({})", at_part(tails, 0.5, of), at_part(tails, 0.9, of));
    let share = |of: &dyn Fn(&Tail) -> bool| 100.0 * tails.iter().filter(|t| of(t)).count() as f64 / tails.len() as f64;
    let mut lines = vec![
        format!(
            "draw-only parts census, the end of the frame's recording over {} frames, median (90th percentile), ms after \
             the present before: the present {}; the last list closed {}, opened {}, with {} draws and {} dispatches, \
             taken by submission {}; the last list of another thread closed {}",
            tails.len(),
            ms(&|t| t.end),
            ms(&|t| t.closed),
            ms(&|t| t.opened),
            n(&|t| t.draws),
            n(&|t| t.dispatches),
            n(&|t| t.taken_by),
            ms(&|t| t.others),
        ),
        format!(
            "draw-only parts census, what parts could do for that end, median (90th percentile): behind {:.0} ms, on the \
             thread that closed last, runs of {} draws or more: {} draws, bind {} ms, and after a store in their list {} \
             draws, bind {} ms; side by side in up to {} parts the recording ends at most {} ms earlier, {} ms with the \
             runs after a store too (1 ms or more in {:.0} % and {:.0} % of the frames)",
            TAIL_FROM as f64 / 1e6,
            TAIL_RUN,
            n(&|t| t.free_draws),
            ms(&|t| t.free_ns),
            n(&|t| t.stored_draws),
            ms(&|t| t.stored_ns),
            threads,
            ms(&|t| t.less),
            ms(&|t| t.less_with_stored),
            share(&|t| t.less >= 1_000_000),
            share(&|t| t.less_with_stored >= 1_000_000),
        ),
    ];
    // The submissions by their order, of the frames with the usual number of them.
    let usual = at_part(tails, 0.5, |t| t.steps.len() as u64) as usize;
    let same: Vec<&Tail> = tails.iter().filter(|t| t.steps.len() == usual).collect();
    let steps: Vec<String> = (0..usual.min(16))
        .map(|k| {
            let mid = |of: &dyn Fn(&Step) -> u64| {
                let mut v: Vec<u64> = same.iter().map(|t| of(&t.steps[k])).collect();
                v.sort_unstable();
                v[(v.len() - 1) / 2]
            };
            let with: Vec<&Step> = same.iter().map(|t| &t.steps[k]).filter(|s| s.closed > 0).collect();
            let waited = with.iter().filter(|s| s.at.saturating_sub(s.closed) < WAITED).count();
            format!(
                "{}: begins {:.2}, its last list closed {:.2} with {} draws and {} dispatches, begun within {:.1} ms of it \
                 in {:.0} %",
                k + 1,
                mid(&|s| s.at) as f64 / 1e6,
                mid(&|s| s.closed) as f64 / 1e6,
                mid(&|s| s.draws),
                mid(&|s| s.dispatches),
                WAITED as f64 / 1e6,
                100.0 * waited as f64 / with.len().max(1) as f64,
            )
        })
        .collect();
    lines.push(format!(
        "draw-only parts census, the frame's submissions, medians of the {} frames with {} of them, ms after the present \
         before: {}",
        same.len(),
        usual,
        steps.join("; ")
    ));
    lines
}

/// FAVELA 22/12 (RE-PREPARO §5.2): the host's `ExecuteIndirect` calls, with
/// the census switch: calls, ones of one record with no count buffer, ones
/// with a count buffer, ones whose records lie in memory the card writes
/// (`crate::regions::touches_taken`), ones in parts, and the nanoseconds of
/// the call into the driver itself.
static EI: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
const EI_CALLS: usize = 0;
const EI_SINGLE: usize = 1;
const EI_COUNTED: usize = 2;
const EI_TAKEN: usize = 3;
const EI_PARTS: usize = 4;
const EI_NS: usize = 5;

/// Times one host `ExecuteIndirect` (dropped right after the call).
pub(crate) struct IndirectScope(Option<std::time::Instant>);

impl Drop for IndirectScope {
    fn drop(&mut self) {
        if let Some(t) = self.0 {
            EI[EI_NS].fetch_add(t.elapsed().as_nanos() as u64, Relaxed);
        }
    }
}

/// Counts a host `ExecuteIndirect` of `max` records at the title's
/// `arguments` (`len` bytes); a scope that times the call. Off: nothing.
#[inline]
pub(crate) fn indirect(max: u32, counted: bool, arguments: u64, len: u64, in_parts: bool) -> IndirectScope {
    if !census_on() {
        return IndirectScope(None);
    }
    EI[EI_CALLS].fetch_add(1, Relaxed);
    if max == 1 && !counted {
        EI[EI_SINGLE].fetch_add(1, Relaxed);
    }
    if counted {
        EI[EI_COUNTED].fetch_add(1, Relaxed);
    }
    if crate::regions::touches_taken(arguments as usize, len as usize) {
        EI[EI_TAKEN].fetch_add(1, Relaxed);
    }
    if in_parts {
        EI[EI_PARTS].fetch_add(1, Relaxed);
    }
    IndirectScope(Some(std::time::Instant::now()))
}

/// [`indirect`]'s counts as a line: per frame, and the mean driver time a call.
pub(crate) fn indirect_text(v: [u64; 6], frames: f64) -> String {
    let f = frames.max(1.0);
    let per = |i: usize| v[i] as f64 / f;
    let mean_us = if v[EI_CALLS] == 0 { 0.0 } else { v[EI_NS] as f64 / v[EI_CALLS] as f64 / 1000.0 };
    format!(
        "census of the host's indirect executions, per frame: {:.0} calls ({:.0} of one record with no count, {:.0} with a count buffer, {:.0} with records the card writes, {:.0} in parts); the call itself {:.3} ms a frame, {:.2} us a call (LARP_PREP_PARTS_CENSUS)",
        per(EI_CALLS),
        per(EI_SINGLE),
        per(EI_COUNTED),
        per(EI_TAKEN),
        per(EI_PARTS),
        per(EI_NS) / 1e6,
        mean_us
    )
}

/// The census since the last call, as lines next to the frame line (under
/// `larp_gpu::host`); nothing when off. `frames`: the frames since the
/// last call.
pub(crate) fn line(frames: f64) {
    if !census_on() {
        return;
    }
    let mut by_thread = std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner()));
    let mut all = Totals::default();
    for (_, totals) in &by_thread {
        all.merge(totals);
    }
    let threads = projected(parts());
    tracing::info!(target: "larp_gpu::host", "{}", summary(&all, frames, threads));
    let ei: [u64; 6] = std::array::from_fn(|i| EI[i].swap(0, Relaxed));
    tracing::info!(target: "larp_gpu::host", "{}", indirect_text(ei, frames));
    if all.lists == 0 {
        return;
    }
    tracing::info!(target: "larp_gpu::host", "{}", top_text(&all));
    by_thread.sort_unstable_by(|a, b| b.1.sum.bind_ns.cmp(&a.1.sum.bind_ns));
    for (thread, totals) in by_thread.iter().take(4) {
        tracing::info!(target: "larp_gpu::host", "{}", thread_text(*thread, totals, frames));
    }
    let tails = std::mem::take(&mut *TAILS.lock().unwrap_or_else(|e| e.into_inner()));
    for text in tail_text(&tails, threads) {
        tracing::info!(target: "larp_gpu::host", "{text}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn indirect_text_says_per_frame_and_per_call() {
        // 200 calls in 2 frames, 300 us in all: 100 a frame, 1.5 us a call.
        let t = super::indirect_text([200, 120, 40, 10, 2, 300_000], 2.0);
        assert!(t.contains("100 calls"), "{t}");
        assert!(t.contains("60 of one record"), "{t}");
        assert!(t.contains("20 with a count buffer"), "{t}");
        assert!(t.contains("5 with records the card writes"), "{t}");
        assert!(t.contains("1 in parts"), "{t}");
        assert!(t.contains("0.150 ms a frame"), "{t}");
        assert!(t.contains("1.50 us a call"), "{t}");
        let none = super::indirect_text([0; 6], 0.0);
        assert!(none.contains("0.00 us a call"), "{none}");
    }

    use super::*;

    const NOTHING: Wrote = Wrote { memory: false, images: false };

    #[test]
    fn parts_switch_is_opt_in() {
        for (v, threads) in [
            (None, 0),
            (Some(""), 0),
            (Some("  "), 0),
            (Some("0"), 0),
            (Some("off"), 0),
            (Some("No"), 0),
            (Some("false"), 0),
            (Some("1"), 2),
            (Some(" on "), 2),
            (Some("TRUE\r\n"), 2),
            (Some("yes"), 2),
            (Some("01"), 2),
            (Some("2"), 2),
            (Some("3"), 3),
            (Some("8"), 8),
            (Some("64"), PARTS_MOST),
            (Some("-1"), 0),
            (Some("three"), 0),
            (Some("2.5"), 0),
        ] {
            assert_eq!(parts_from(v), threads, "{v:?}");
        }
    }

    #[test]
    fn census_projects_with_the_asked_threads_or_three() {
        assert_eq!(projected(0), 3);
        assert_eq!(projected(2), 2);
        assert_eq!(projected(8), 8);
    }

    #[test]
    fn only_a_draw_that_writes_nothing_stays_in_a_run() {
        assert_eq!(draw_breaks(NOTHING), None);
        assert_eq!(draw_breaks(Wrote { memory: true, images: false }), Some(Why::Stores));
        assert_eq!(draw_breaks(Wrote { memory: false, images: true }), Some(Why::Images));
        // Memory is the stronger reason: what binds later depends on it.
        assert_eq!(draw_breaks(Wrote { memory: true, images: true }), Some(Why::Stores));
    }

    #[test]
    fn a_run_goes_in_parts_of_at_least_the_fewest_draws() {
        assert_eq!(parts_of(0, 3), 1);
        assert_eq!(parts_of(63, 3), 1);
        assert_eq!(parts_of(64, 3), 1);
        assert_eq!(parts_of(127, 3), 1);
        assert_eq!(parts_of(128, 3), 2);
        assert_eq!(parts_of(191, 3), 2);
        assert_eq!(parts_of(192, 3), 3);
        assert_eq!(parts_of(100_000, 3), 3);
        assert_eq!(parts_of(100_000, 8), 8);
        // Off, or one thread: never cut.
        assert_eq!(parts_of(100_000, 0), 1);
        assert_eq!(parts_of(100_000, 1), 1);
    }

    #[test]
    fn runs_are_classed_by_their_draws() {
        for (draws, class) in [(0, 0), (1, 0), (7, 0), (8, 1), (63, 1), (64, 2), (255, 2), (256, 3), (1023, 3), (1024, 4), (50_000, 4)]
        {
            assert_eq!(bucket(draws), class, "{draws}");
        }
        assert_eq!(BUCKET_NAMES.len(), BUCKETS);
        assert_eq!(WHY_NAMES.len(), WHYS);
    }

    #[test]
    fn a_list_is_cut_in_runs_at_its_breaks() {
        let mut t = Tracker::default();
        // 70 draws, a barrier, 3 draws, a dispatch that stores, 130 draws.
        for _ in 0..70 {
            t.draw(false, NOTHING, 1000, 3);
        }
        t.broke(Why::Barrier, 3);
        for _ in 0..3 {
            t.draw(false, NOTHING, 1000, 3);
        }
        t.draw(true, Wrote { memory: true, images: false }, 5000, 3);
        for _ in 0..130 {
            t.draw(false, NOTHING, 1000, 3);
        }
        let c = t.finish(3);
        assert_eq!(c.draws, 204);
        assert_eq!(c.dispatches, 1);
        assert_eq!(c.bind_ns, 203 * 1000 + 5000);
        assert_eq!(c.breaks[Why::Barrier as usize], 1);
        assert_eq!(c.ended[Why::Barrier as usize], 1);
        assert_eq!(c.breaks[Why::Stores as usize], 1);
        assert_eq!(c.ended[Why::Stores as usize], 1);
        // Runs: 3 draws (class 0), 70 and 130 (class 2).
        assert_eq!(c.runs, [1, 0, 2, 0, 0]);
        assert_eq!(c.run_draws, [3, 0, 200, 0, 0]);
        assert_eq!(c.run_bind_ns, [3000, 0, 200_000, 0, 0]);
        assert_eq!(c.longest, 130);
        // Only the run of 130 goes in parts (two of 65), not the one of 70.
        assert_eq!(c.split_runs, 1);
        assert_eq!(c.split_draws, 130);
        assert_eq!(c.split_bind_ns, 130_000);
        assert_eq!(c.side_bind_ns, 65_000);
        // It comes after the dispatch that stored: counted as such.
        assert_eq!(c.stored_bind_ns, 130_000);
        // The tracker is empty again.
        assert_eq!(t.finish(3), ListCensus::default());
    }

    #[test]
    fn breaks_with_no_draw_before_them_end_no_run() {
        let mut t = Tracker::default();
        t.broke(Why::Clear, 3);
        t.broke(Why::Barrier, 3);
        t.draw(false, Wrote { memory: false, images: true }, 10, 3);
        let c = t.finish(3);
        assert_eq!(c.breaks[Why::Clear as usize], 1);
        assert_eq!(c.breaks[Why::Barrier as usize], 1);
        assert_eq!(c.breaks[Why::Images as usize], 1);
        assert_eq!(c.ended, [0; WHYS]);
        assert_eq!(c.runs, [0; BUCKETS]);
        assert_eq!(c.draws, 1);
        assert_eq!(c.bind_ns, 10);
        assert_eq!(c.longest, 0);
    }

    #[test]
    fn with_parts_off_no_run_is_cut() {
        let mut t = Tracker::default();
        for _ in 0..1000 {
            t.draw(false, NOTHING, 1, 0);
        }
        let c = t.finish(0);
        assert_eq!(c.runs, [0, 0, 0, 1, 0]);
        assert_eq!((c.split_runs, c.split_draws, c.split_bind_ns, c.side_bind_ns), (0, 0, 0, 0));
    }

    #[test]
    fn a_run_before_the_store_or_in_the_next_list_is_not_after_it() {
        let mut t = Tracker::default();
        for _ in 0..200 {
            t.draw(false, NOTHING, 10, 2);
        }
        // The store ends the run before it: that run is not after a store.
        t.draw(true, Wrote { memory: true, images: true }, 10, 2);
        let c = t.finish(2);
        assert_eq!((c.split_runs, c.split_bind_ns, c.stored_bind_ns), (1, 2000, 0));
        // The next recording of the list starts clean.
        for _ in 0..200 {
            t.draw(false, NOTHING, 10, 2);
        }
        let c = t.finish(2);
        assert_eq!((c.split_runs, c.split_bind_ns, c.side_bind_ns, c.stored_bind_ns), (1, 2000, 1000, 0));
    }

    const MS: u64 = 1_000_000;

    fn recorded(thread: u32, opened: u64, closed: u64, long: Vec<Run>) -> Recorded {
        Recorded { opened: opened * MS, closed: closed * MS, thread, draws: 5, dispatches: 2, long }
    }

    fn run(from: u64, last: u64, draws: u64, bind: u64, stored: bool) -> Run {
        Run { from: from * MS, last: last * MS, draws, bind_ns: bind * MS, stored }
    }

    #[test]
    fn long_runs_keep_their_times() {
        let mut t = Tracker::default();
        for at in 1..=TAIL_RUN {
            t.draw(false, NOTHING, 10, 3);
            t.stamp(at);
        }
        t.broke(Why::Barrier, 3);
        // One draw short of a long run, after a store.
        t.draw(true, Wrote { memory: true, images: false }, 10, 3);
        t.stamp(500);
        for at in 1..TAIL_RUN {
            t.draw(false, NOTHING, 10, 3);
            t.stamp(1000 + at);
        }
        t.finish(3);
        let want = Run { from: 1, last: TAIL_RUN, draws: TAIL_RUN, bind_ns: 10 * TAIL_RUN, stored: false };
        assert_eq!(t.long, [want]);
    }

    /// The frame began at 100 ms: thread 1 closes last, at 32 ms, and thread 2 at 27.
    #[test]
    fn a_frame_ends_where_its_last_list_closes() {
        let sent = [
            Sent { at: 101 * MS, lists: vec![recorded(2, 90, 99, vec![])] },
            Sent { at: 128 * MS, lists: vec![recorded(2, 110, 127, vec![run(121, 126, 900, 4, false)])] },
            Sent {
                at: 133 * MS,
                lists: vec![recorded(1, 105, 132, vec![run(121, 124, 600, 3, false), run(125, 131, 600, 6, true)])],
            },
            Sent { at: 134 * MS, lists: vec![] },
        ];
        let t = frame_tail(100 * MS, 135 * MS, &sent, 3).expect("lists");
        assert_eq!((t.end, t.opened, t.closed, t.taken_by), (35 * MS, 5 * MS, 32 * MS, 3));
        assert_eq!(t.others, 27 * MS);
        // Only the last thread's runs; those after the store apart.
        assert_eq!((t.free_draws, t.free_ns, t.stored_draws, t.stored_ns), (600, 3 * MS, 600, 6 * MS));
        // 3 ms in three parts save 2; with the other 6 it would be 6, but thread 2 leaves 5.
        assert_eq!((t.less, t.less_with_stored), (2 * MS, 5 * MS));
        // A list closed before the frame's present stands at 0.
        assert_eq!(t.steps.len(), 4);
        assert_eq!((t.steps[0].at, t.steps[0].closed), (MS, 0));
        assert_eq!((t.steps[2].at, t.steps[2].closed), (33 * MS, 32 * MS));
        assert!(frame_tail(0, 1, &[Sent::default()], 3).is_none());
    }

    #[test]
    fn a_run_counts_by_its_share_of_the_tail() {
        let frame = |r: Run| {
            let sent = [Sent { at: 31 * MS, lists: vec![recorded(1, 1, 30, vec![r])] }];
            frame_tail(0, 35 * MS, &sent, 3).expect("a list")
        };
        // Half of it behind 20 ms.
        let t = frame(run(10, 30, 1000, 8, false));
        assert_eq!((t.free_draws, t.free_ns), (500, 4 * MS));
        // Before the tail, and with too few draws in it.
        assert_eq!(frame(run(5, 20, 1000, 8, false)).free_draws, 0);
        assert_eq!(frame(run(10, 30, 300, 8, false)).free_draws, 0);
    }

    #[test]
    fn the_tail_report_gives_medians() {
        assert!(tail_text(&[], 3).is_empty());
        let sent = |close: u64| {
            [
                Sent { at: 12 * MS, lists: vec![recorded(2, 1, 11, vec![])] },
                Sent { at: close * MS + 100_000, lists: vec![recorded(1, 5, close, vec![run(21, 27, 600, 6, false)])] },
            ]
        };
        let tails: Vec<Tail> =
            [28, 30, 32].iter().map(|&c| frame_tail(1, 35 * MS, &sent(c), 3).expect("lists")).collect();
        let lines = tail_text(&tails, 3);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("over 3 frames"), "{}", lines[0]);
        assert!(lines[0].contains("the last list closed 30.00 (32.00)"), "{}", lines[0]);
        assert!(lines[0].contains("taken by submission 2 (2)"), "{}", lines[0]);
        assert!(lines[1].contains("at most 4.00 (4.00) ms earlier"), "{}", lines[1]);
        assert!(lines[1].contains("in 100 % and 100 %"), "{}", lines[1]);
        assert!(lines[2].contains("of the 3 frames with 2 of them"), "{}", lines[2]);
        assert!(lines[2].contains("1: begins 12.00, its last list closed 11.00 with 5 draws and 2 dispatches"), "{}", lines[2]);
        assert!(lines[2].contains("within 0.3 ms of it in 0 %; 2: begins 30.10"), "{}", lines[2]);
    }

    fn list_of(draws: u64, ns_each: u64) -> ListCensus {
        let mut t = Tracker::default();
        for _ in 0..draws {
            t.draw(false, NOTHING, ns_each, 3);
        }
        t.finish(3)
    }

    #[test]
    fn totals_sum_lists_and_keep_the_heaviest() {
        let mut a = Totals::default();
        a.add(7, &list_of(10, 100));
        a.add(7, &list_of(300, 100));
        a.add(7, &ListCensus::default());
        assert_eq!((a.lists, a.drawing), (3, 2));
        assert_eq!(a.sum.draws, 310);
        assert_eq!(a.sum.bind_ns, 31_000);
        assert_eq!(a.sum.longest, 300);
        assert_eq!((a.top.draws, a.top_thread), (300, 7));
        let mut b = Totals::default();
        b.add(9, &list_of(2000, 100));
        let mut all = Totals::default();
        all.merge(&a);
        all.merge(&b);
        assert_eq!((all.lists, all.drawing), (4, 3));
        assert_eq!(all.sum.draws, 2310);
        assert_eq!(all.sum.runs, [0, 1, 0, 1, 1]);
        assert_eq!((all.top.draws, all.top_thread), (2000, 9));
        // 300 and 2000 draws go in three parts each; 10 do not.
        assert_eq!(all.sum.split_runs, 2);
        assert_eq!(all.sum.split_bind_ns, 230_000);
        assert_eq!(all.sum.side_bind_ns, 10_000 + 66_666);
    }

    #[test]
    fn the_report_names_what_it_counts() {
        let mut all = Totals::default();
        all.add(42, &list_of(2000, 1_000));
        let mut cut = Tracker::default();
        cut.draw(false, NOTHING, 0, 3);
        cut.broke(Why::Copy, 3);
        all.add(43, &cut.finish(3));
        // Two frames: 1000.5 draws a frame, 2 ms of bind over 2 frames.
        let line = summary(&all, 2.0, 3);
        assert!(line.starts_with("draw-only parts census (LARP_PREP_PARTS_CENSUS=1), per frame: 1.0 lists"), "{line}");
        assert!(line.contains("bind 1.000 ms"), "{line}");
        assert!(line.contains("1024+: 0.5 runs 1000 draws 1.000 ms"), "{line}");
        assert!(line.contains("the longest 2000 draws"), "{line}");
        assert!(line.contains("copies 0.5 (0.5)"), "{line}");
        assert!(line.contains("cut in up to 3 parts of 64 draws or more"), "{line}");
        assert!(line.contains("(0.667 ms less at best)"), "{line}");
        assert!(line.contains("of that bind, 0.000 ms in runs after a draw of their list stored"), "{line}");
        let top = top_text(&all);
        assert!(top.contains("thread 42, 2000 draws"), "{top}");
        let thread = thread_text(42, &all, 2.0);
        assert!(thread.contains("thread 42: 1.0 lists per frame"), "{thread}");
        // No frame counted: as one frame, never a division by zero.
        assert!(summary(&Totals::default(), 0.0, 3).contains("0.0 lists"));
    }
}
