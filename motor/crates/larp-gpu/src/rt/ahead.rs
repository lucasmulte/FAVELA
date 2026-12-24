// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente RT em paralelo (22/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_AHEAD=1` (off unless given; needs `LARP_RT_BUILD_MERGE`, on, and no
//! `LARP_RT_TRAIL`): the title's updates of bottom levels are made ready by threads of ours
//! while the title goes on, and recorded where they are without it, by the thread that records
//! them without it.
//!
//! Builds held ([`hold`]) are recorded together at the list's next work, but each of the sixty
//! calls a frame still did all the rest on the title's thread before it returned: the
//! descriptions read, the host copies found, the driver asked for the sizes and the title's
//! arena for the range, one structure after another, 945 a frame (the balcony, 22/12). None of
//! it needs the structure before. Here the call copies what the title may write again as soon as
//! it returns ([`trail::read`]), looks that every structure stands and takes its update in place
//! ([`trail::places`]), leaves the rest to the threads ([`Crew`]) and returns. The flush that
//! records what is held takes what they made ([`Calls::jobs`]).
//!
//! **What the card gets is the same**, command by command:
//!
//! - Nothing is recorded between a call held and the flush, with this or without. The same
//!   thread records the same jobs, into the same list, at the same flush, as the same batch: a
//!   call that would not be held goes the old way, and a structure held already, or more than
//!   are held at once, has what is held recorded first ([`hold::push_ahead`]).
//! - The calls are taken in the title's order, whatever order they were made in, and in a call
//!   its structures; the host copies are asked of the list, and the title's scratch is given,
//!   in that order, by what does so without this.
//! - A wait for a memory value behind a call held stands behind its builds: the list is cut there,
//!   with what is held recorded before the cut, though nothing on the list shows it by then
//!   ([`hold::unrecorded`]).
//! - A job is made by the same functions from the same bytes: what the title's processors may
//!   write again was copied at the call. Two things are read later than the call read them, a
//!   packed index buffer's header with its block records and a quantised vertex buffer's header:
//!   the console's card reads those when the list runs, so the title leaves them until then, and
//!   they are read before the list's next work is recorded.
//! - The title's arena is not asked for the range (its entries are the title's code, and take a
//!   lock of the title's): an update in place writes the bytes the structure stands in, whatever
//!   more the title gave it, so those bound it, in the span they have.
//!
//! **Nobody waits for a thread to wake.** The flush makes what no thread has begun, the last call
//! first while the threads take the first, and waits only for a call under way: with no thread
//! free it does what the calls did. A call that a thread falls on is left to the flush. Making
//! one takes no lock of the title's, and none the flush holds.
//!
//! The threads keep to the processor's efficient cores where it has them ([`economical`]): the
//! title's recording threads need the others. They go over those threads' priority ([`raise`]).
//!
//! `LARP_RT_AHEAD=check` makes the jobs of each call at the call too, records those, and counts
//! in what the threads' are not the same ([`check`]): not for times.

use super::trail::{Place, Update, WHYS, Why};
use super::*;
use crate::timeline::{self, What};
use larp_core::processor::{self, Processor};
use std::collections::{HashSet, VecDeque};
use std::sync::{Condvar, MutexGuard};
use std::time::{Duration, Instant};

// ---- calls made by the threads, taken in their order ----

/// What a call is noted as, and made into (the tests make other things).
pub(super) trait Make: 'static {
    type Note: Send + Sync;
    type Out: Send;
    fn make(note: &Self::Note) -> Self::Out;
}

enum State<T> {
    /// Nobody has begun it.
    Left,
    /// Somebody is at it, or has taken it.
    Making,
    Made(T),
}

/// A call left to who comes first.
pub(super) struct Ticket<M: Make> {
    note: M::Note,
    state: Mutex<State<M::Out>>,
    made: Condvar,
}

impl<M: Make> Ticket<M> {
    fn new(note: M::Note) -> Ticket<M> {
        Ticket { note, state: Mutex::new(State::Left), made: Condvar::new() }
    }

    fn state(&self) -> MutexGuard<'_, State<M::Out>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Makes it, if nobody has begun it: whether it was made here.
    fn make(&self) -> bool {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        {
            let mut state = self.state();
            if !matches!(*state, State::Left) {
                return false;
            }
            *state = State::Making;
        }
        let kept = timeline::span(What::Worker, timeline::whose(self), 1);
        let out = catch_unwind(AssertUnwindSafe(|| M::make(&self.note)));
        drop(kept);
        let through = out.is_ok();
        // (What did not come through is left again, to who takes it.)
        *self.state() = out.map_or(State::Left, State::Made);
        self.made.notify_all();
        through
    }

    /// What it has become, and how long that was waited for if somebody was at it: asked once,
    /// by who records it.
    fn take(&self) -> (M::Out, Option<Duration>) {
        let mut since: Option<Instant> = None;
        let mut state = self.state();
        loop {
            match std::mem::replace(&mut *state, State::Making) {
                State::Made(out) => return (out, since.map(|s| s.elapsed())),
                State::Left => {
                    drop(state);
                    return (M::make(&self.note), since.map(|s| s.elapsed()));
                }
                State::Making => {
                    since.get_or_insert_with(Instant::now);
                    let _kept = timeline::span(What::WorkerWait, timeline::whose(self), 0);
                    state = self.made.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    }
}

/// The calls no thread has taken up, the first first, and how many threads wait for one.
struct Queue<M: Make> {
    left: VecDeque<Arc<Ticket<M>>>,
    idle: usize,
}

/// The threads.
struct Crew<M: Make> {
    queue: Mutex<Queue<M>>,
    more: Condvar,
}

impl<M: Make> Crew<M> {
    /// `many` threads, `name`-0 and on, each of which does `first` first. `None` if none starts.
    fn start(name: &str, many: usize, first: fn()) -> Option<&'static Crew<M>> {
        let queue = Mutex::new(Queue { left: VecDeque::new(), idle: 0 });
        let crew: &'static Crew<M> = Box::leak(Box::new(Crew { queue, more: Condvar::new() }));
        let started = (0..many)
            .filter(|i| {
                let run = move || {
                    first();
                    crew.run();
                };
                std::thread::Builder::new().name(format!("{name}-{i}")).spawn(run).is_ok()
            })
            .count();
        (started > 0).then_some(crew)
    }

    fn queue(&self) -> MutexGuard<'_, Queue<M>> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A thread's: makes the calls left, one after another. It never ends; the process ends it.
    fn run(&self) {
        loop {
            let ticket = {
                let mut queue = self.queue();
                loop {
                    if let Some(ticket) = queue.left.pop_front() {
                        break ticket;
                    }
                    queue.idle += 1;
                    let _noted = crate::stall::doing(crate::stall::Doing::Idle, 0);
                    queue = self.more.wait(queue).unwrap_or_else(|e| e.into_inner());
                    queue.idle -= 1;
                }
            };
            ticket.make();
        }
    }

    /// Leaves a call to the threads.
    fn leave(&self, note: M::Note) -> Arc<Ticket<M>> {
        let ticket = Arc::new(Ticket::new(note));
        let idle = {
            let mut queue = self.queue();
            queue.left.push_back(ticket.clone());
            queue.idle > 0
        };
        // (Threads that are all at a call find this one by themselves.)
        if idle {
            timeline::mark(What::Wake, timeline::whose(&*ticket), 0);
            self.more.notify_one();
        }
        ticket
    }
}

/// The calls left for a host list and not taken, in the title's order.
pub(super) struct Calls<M: Make> {
    left: Vec<Arc<Ticket<M>>>,
    /// The structures they write, none twice.
    names: HashSet<u64>,
}

impl<M: Make> Default for Calls<M> {
    fn default() -> Calls<M> {
        Calls { left: Vec::new(), names: HashSet::new() }
    }
}

impl<M: Make> Calls<M> {
    pub(super) fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    /// How many structures they write.
    pub(super) fn structures(&self) -> usize {
        self.names.len()
    }

    /// Whether one of them writes `name`.
    pub(super) fn writes(&self, name: u64) -> bool {
        self.names.contains(&name)
    }

    /// `call`, which writes `names`, behind the others.
    pub(super) fn add(&mut self, names: &[u64], call: Arc<Ticket<M>>) {
        self.names.extend(names);
        self.left.push(call);
    }

    /// Gives `each` what every call has become, in the title's order, with its note and how long
    /// it was waited for ([`Ticket::take`]). What nobody has begun is made here first, from the
    /// last on: the threads come from the first. How many calls that were.
    fn take(self, mut each: impl FnMut(&M::Note, M::Out, Option<Duration>)) -> usize {
        let here = self.left.iter().rev().filter(|ticket| ticket.make()).count();
        for ticket in &self.left {
            let (out, waited) = ticket.take();
            each(&ticket.note, out, waited);
        }
        here
    }
}

// ---- the builds ----

/// The title's build calls that only update standing bottom levels.
pub(super) struct Updates;
pub(super) type Call = Ticket<Updates>;

/// Such a call, as it was.
pub(super) struct Note {
    /// Each update, and where its structure stands.
    updates: Vec<(Update, Place)>,
    /// The scratch addresses of all the call's descriptions.
    scratches: Vec<u64>,
    /// Its jobs made at the call (`check` alone).
    at_call: Mutex<Option<Jobs>>,
}
// SAFETY: D3D12 objects are free-threaded; the rest is plain data.
unsafe impl Send for Note {}
// SAFETY: as above; the threads only read it, but for what is behind the lock.
unsafe impl Sync for Note {}

/// The jobs of a call, and the host copies they read with the title's range of each ([`COPIES`]),
/// in the call's order.
#[derive(Default)]
pub(super) struct Jobs {
    pub(super) jobs: Vec<Job>,
    pub(super) copies: Vec<(Arc<crate::shadow::Shadow>, u64, u64)>,
}
// SAFETY: D3D12 objects are free-threaded, and the jobs' descriptions name card addresses, not
// memory of a thread.
unsafe impl Send for Jobs {}

/// What the thread had in [`COPIES`], put back as this is dropped: the flush of a list may make
/// calls left to the threads while the jobs of a call that is not held wait behind them.
struct Aside(Vec<(Arc<crate::shadow::Shadow>, u64, u64)>);

impl Drop for Aside {
    fn drop(&mut self) {
        COPIES.set(std::mem::take(&mut self.0));
    }
}

impl Make for Updates {
    type Note = Note;
    type Out = Jobs;

    fn make(note: &Note) -> Jobs {
        let started = Instant::now();
        let _aside = Aside(COPIES.take());
        let mut jobs = Vec::with_capacity(note.updates.len());
        if let Some(ready) = made() {
            jobs.extend(note.updates.iter().filter_map(|(update, place)| prepared(ready, update, place, &note.scratches)));
        }
        let copies = COPIES.take();
        count(FAILED, (note.updates.len() - jobs.len()) as u64);
        count(PREPARE_NS, started.elapsed().as_nanos() as u64);
        Jobs { jobs, copies }
    }
}

/// `update` as [`call_jobs`] makes it, in the `place` its structure stands in; `scratches`: all
/// the call's.
fn prepared(ready: &Ready, update: &Update, place: &Place, scratches: &[u64]) -> Option<Job> {
    let header = Header { top: false, flags: update.flags, count: update.geometries.len() as u32, descs: 0 };
    let mut job = job_of(update.dest, Ok(header), |i, _| Ok(update.geometries[i as usize]))?;
    size_job(ready, &mut job);
    let scratch = title_scratch(update.dest, update.scratch, scratches)?;
    job.block = Some(place.block.clone());
    job.span = place.span.clone().map(|s| (s, place.size));
    job.range = place.size;
    job.scratch = Some(scratch);
    Some(job)
}

impl Calls<Updates> {
    /// The jobs of each call, as the title's thread would have made them at it.
    pub(super) fn jobs(self) -> Vec<Jobs> {
        let started = Instant::now();
        let mut all = Vec::with_capacity(self.left.len());
        let here = self.take(|note, jobs, waited| {
            if let Some(waited) = waited {
                count(WAITED, 1);
                count(WAITED_NS, waited.as_nanos() as u64);
            }
            let at_call = note.at_call.lock().unwrap_or_else(|e| e.into_inner()).take();
            all.push(match at_call {
                None => jobs,
                Some(at_call) => {
                    let names: Vec<u64> = note.updates.iter().map(|u| u.0.dest).collect();
                    check::compared(&names, &jobs, &at_call);
                    at_call
                }
            });
        });
        count(FLUSHES, 1);
        count(HERE, here as u64);
        count(TAKE_NS, started.elapsed().as_nanos() as u64);
        all
    }
}

/// The title's build call of `n` descriptions at `descs`, copied out of its memory, or why it
/// goes the old way.
fn note(n: u64, descs: u64) -> Result<Note, Why> {
    let (updates, scratches) = trail::read(n, descs)?;
    let places = trail::places(&updates).ok_or(Why::Standing)?;
    let at_call = if check::on() { Some(check::at_call(n, descs).ok_or(Why::Standing)?) } else { None };
    Ok(Note { updates: updates.into_iter().zip(places).collect(), scratches, at_call: Mutex::new(at_call) })
}

/// The title's build call of `n` descriptions at `descs` on its list `list`: left to the threads
/// and held, or (`false`) nothing was done with it, and it goes the old way.
pub(super) fn push(list: usize, n: u64, descs: u64) -> bool {
    let Some(crew) = crew() else { return false };
    // (A measured route may turn the switch: each call goes one way or the other by itself.)
    if !check::on() && !crate::alternate::now(crate::alternate::Switch::RtAhead) {
        return false;
    }
    let started = Instant::now();
    count(CALLS, 1);
    let left = note(n, descs).and_then(|note| {
        let names: Vec<u64> = note.updates.iter().map(|u| u.0.dest).collect();
        let held = hold::push_ahead(list, &names, || crew.leave(note));
        held.then_some(names.len()).ok_or(Why::List)
    });
    match left {
        Ok(updates) => count(UPDATES, updates as u64),
        Err(why) => count(OLD + why as usize, 1),
    }
    count(CALL_NS, started.elapsed().as_nanos() as u64);
    due();
    left.is_ok()
}

/// `LARP_RT_AHEAD`: the threads, if the switch is on, or a measured route may turn it, and one
/// started.
fn crew() -> Option<&'static Crew<Updates>> {
    static CREW: OnceLock<Option<&'static Crew<Updates>>> = OnceLock::new();
    *CREW.get_or_init(|| {
        if !check::on() && !crate::alternate::wanted(crate::alternate::Switch::RtAhead, larp_core::switch::on("LARP_RT_AHEAD")) {
            return None;
        }
        let (merge, on_trail) = (hold::on(), trail::on());
        let many = threads_of(std::env::var("LARP_RT_AHEAD_THREADS").ok().as_deref());
        let crew: Option<&'static Crew<Updates>> =
            if merge && !on_trail { Crew::start("larp-rt-ahead", many, settled) } else { None };
        tracing::info!(
            target: "larp_gpu::host",
            on = crew.is_some(),
            merge,
            trail = on_trail,
            threads = many,
            efficient_cores = cores().len(),
            check = check::on(),
            "LARP_RT_AHEAD=1: the title's updates of standing bottom levels are made ready by threads of ours and recorded where they \
             were (needs LARP_RT_BUILD_MERGE; does nothing with LARP_RT_TRAIL)"
        );
        crew
    })
}

/// Whether the title's updates are left to the threads.
pub(super) fn on() -> bool {
    crew().is_some()
}

/// `LARP_RT_AHEAD_THREADS`: 4 unless told, 1 to 8.
fn threads_of(word: Option<&str>) -> usize {
    word.and_then(|w| w.trim().parse::<usize>().ok()).map_or(4, |n| n.clamp(1, 8))
}

/// What each thread does first: it keeps to [`cores`], or without them to where the layer's
/// frame threads run, and goes over the title's recording threads.
fn settled() {
    if cores().is_empty() || !processor::keep_this_thread_on(cores()) {
        crate::host::frame_thread();
    }
    raise();
}

/// Over the title's recording threads (normal), one of which waits where this one is stopped at a
/// call, and not over its job threads (highest): what they do the recording may wait for too.
fn raise() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST,
    };
    // (`LARP_OPT_RECORD_PRIORITY` puts the recording threads at the highest.)
    let recording = crate::perf_flags::opt_record_priority();
    let priority = if recording == 0 { THREAD_PRIORITY_ABOVE_NORMAL } else { THREAD_PRIORITY_HIGHEST };
    // SAFETY: the calling thread's own pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), priority) };
}

/// The fewest cores the threads are kept to.
const FEWEST: usize = 4;

/// The CPU sets the threads keep to; none: all the process's.
fn cores() -> &'static [u32] {
    static CORES: OnceLock<Vec<u32>> = OnceLock::new();
    CORES.get_or_init(|| {
        if !larp_core::switch::pc_rules() {
            return Vec::new();
        }
        let on = economical(processor::this(), processor::allowed().unwrap_or(0), processor::chosen_outside());
        // (CPU sets the process prefers are not left: a thread's own would replace them.)
        let preferred = processor::preferred_for_process();
        let mut sets = processor::cpu_sets(on);
        sets.retain(|id| preferred.is_empty() || preferred.contains(id));
        if sets.len() < FEWEST {
            sets.clear();
        }
        sets
    })
}

/// The efficient cores of `processor` the process may use (`allowed`); none where they are fewer
/// than [`FEWEST`], or where someone chose the process's processors (`outside`).
fn economical(processor: Option<&Processor>, allowed: u64, outside: bool) -> u64 {
    let on = processor.map_or(0, Processor::efficient) & allowed;
    if outside || (on.count_ones() as usize) < FEWEST { 0 } else { on }
}

pub(super) mod check;

const CALLS: usize = 0;
const UPDATES: usize = 1;
const FLUSHES: usize = 2;
/// Calls the flush made itself.
const HERE: usize = 3;
const WAITED: usize = 4;
const WAITED_NS: usize = 5;
const FAILED: usize = 6;
const CALL_NS: usize = 7;
const TAKE_NS: usize = 8;
const PREPARE_NS: usize = 9;
/// Calls the old way, by [`Why`].
const OLD: usize = 10;

/// Since the last report.
static N: [AtomicU64; OLD + WHYS] = [const { AtomicU64::new(0) }; OLD + WHYS];

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

/// The report, every five seconds of build calls.
fn due() {
    static LAST: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    let frame = crate::frame::current();
    let frames = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let Some((at, from)) = *last else {
            *last = Some((Instant::now(), frame));
            return;
        };
        if frame == from || at.elapsed().as_secs() < 5 {
            return;
        }
        *last = Some((Instant::now(), frame));
        (frame - from) as f64
    };
    let n: [f64; OLD + WHYS] = std::array::from_fn(|i| N[i].swap(0, Ordering::Relaxed) as f64 / frames);
    let old = &n[OLD..];
    tracing::info!(
        target: "larp_gpu::host",
        "the title's structure updates made ready by threads of ours (LARP_RT_AHEAD), per frame over {frames:.0} frames: {:.1} build \
         calls, {:.1} updates left to the threads, taken at {:.2} flushes, which made {:.2} of the calls themselves and waited for \
         {:.2}, {:.3} ms; calls the old way: {:.2} unreadable, {:.2} not updates, {:.2} a geometry, {:.2} one named twice, {:.2} none \
         standing, {:.2} no list; {:.3} updates that failed; ms: the title's calls {:.3}, the flushes' taking {:.3}, all the making \
         {:.3}",
        n[CALLS],
        n[UPDATES],
        n[FLUSHES],
        n[HERE],
        n[WAITED],
        n[WAITED_NS] / 1e6,
        old[0],
        old[1],
        old[2],
        old[3],
        old[4],
        old[5],
        n[FAILED],
        n[CALL_NS] / 1e6,
        n[TAKE_NS] / 1e6,
        n[PREPARE_NS] / 1e6,
    );
    check::report(frame);
}

/// For the tests of [`hold`]: what the calls `notes`, left one after another to `many` threads,
/// become, as a flush takes them.
#[cfg(test)]
pub(super) fn taken_from_threads<M: Make<Note: Clone>>(name: &str, many: usize, notes: &[M::Note]) -> Vec<M::Out> {
    let crew = Crew::<M>::start(name, many, || {}).expect("a thread");
    let mut calls = Calls::default();
    for (i, note) in notes.iter().enumerate() {
        calls.add(&[i as u64], crew.leave(note.clone()));
    }
    let mut all = Vec::new();
    calls.take(|_, out, _| all.push(out));
    all
}

/// For the same: a call of no update, left to no thread.
#[cfg(test)]
pub(super) fn left_to_nobody() -> Arc<Call> {
    Arc::new(Ticket::new(Note { updates: Vec::new(), scratches: Vec::new(), at_call: Mutex::new(None) }))
}

#[cfg(test)]
mod tests;
