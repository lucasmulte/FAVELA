// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente nucleo rapido para quem grava (23/12/2026). Desenho e codigo nossos.
//
//! `LARP_RECORD_CORES` (off unless given): on a processor with performance and efficient cores,
//! the threads that record the title's lists are kept on the performance ones.
//!
//! The title records a frame on eight threads, beside its render thread. In a kernel trace of the
//! balcony on eight performance and sixteen efficient cores (20/12) they ran 41% of their time on
//! an efficient one, where the same task takes 1.3 to 1.9 times as long, and at 65% of those
//! moments a performance core had no thread of this process on it.
//!
//! **What may be asked for.** Each is of a recording thread alone, from its first task on:
//! - `hint`: a performance core each is named as the thread's ideal processor;
//! - `set`: the thread's CPU sets are the performance cores';
//! - `bound`: its affinity is, and its priority is that of the title's job threads (`HIGHEST`), so
//!   that it waits for them no longer than they wait for each other;
//! - `long`, alone (then `bound`) or with one of those behind a comma: only while the thread runs
//!   one of the title's three long tasks ([`LONG`]; `apps/larp`, `subrender/waves.rs`).
//!
//! **The light's task goes there late.** It reads a pointer that a shorter task of the wave turns
//! over, and no signal stands between the two: it finds the new one because that task is through
//! by the time it gets there (`apps/larp`, `subrender/waves/behind.rs`). In the trace it ran more
//! than half of that time on an efficient core, and going faster it would read last time's far more
//! often. So whatever was asked for, a thread that runs it may go to any core until the tasks it
//! shares data with are recorded, and is on the performance ones from then on. (Without `long` it
//! is on one as it is let go. In the trace the threads that began the task there read the pointer
//! 0.1 ms sooner than the others did; the shorter task, by then on a performance core too, turns it
//! over sooner by as much.) Where the title's tasks cannot be told here ([`told`]) nothing is
//! placed.
//!
//! **The render thread stays free.** It records some lists too, but what it does while the others
//! record is to queue their next tasks. Beside eight threads on eight cores it would be the ninth:
//! it would wait for a core until one of them is through with its task, and they for what it
//! queues. (07/12: with all of the title's threads on those eight, `LARP_CORES=fast`, it stood
//! still for 2.5 s at a time.) So it may go to any core, as the job threads may, and with `bound`
//! it has the recording threads' priority ([`feeds`]), so that none of them pushes it off one.
//!
//! **Where it does nothing.** On a processor whose cores are all of one class; where this process
//! has fewer performance cores than there are threads that may not go elsewhere; on a thread that
//! has an affinity of its own already (`LARP_CORES=fast` and `title`). It keeps within the
//! processors the process was given.
//!
//! **Where they ran** ([`watch`], with `LARP_SUBRENDER_TIMES=1`): a task's thread looks at the
//! number of the processor it is on as the task begins and ends, and at every sixteenth of its
//! calls into a list. Between two looks that agree the time is that core's, between two that do
//! not it is halved.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use larp_core::processor::{self, Processor};
use windows_sys::Win32::System::Kernel::PROCESSOR_NUMBER;
use windows_sys::Win32::System::SystemInformation::GROUP_AFFINITY;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessorNumber, GetCurrentThread, GetCurrentThreadId, GetThreadGroupAffinity, GetThreadPriority,
    SetThreadAffinityMask, SetThreadIdealProcessorEx, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};

use crate::alternate::{self, Switch};
use crate::list::thin::Gate;

// ---- what is asked for ----

/// The title's three long recording tasks (build 1.0.2.1), by the function it posts, or by where
/// that one jumps to if it is only a jump (`apps/larp`, `subrender/waves.rs`, `body_of`): the ray
/// tracing's, the light's and the third. (The ray tracing's reads a word before it jumps to
/// `+0x93cd30`, so it is known by its own address.)
pub const LONG: [u32; 3] = [0x93_CD10, LIGHT, 0x125_8AE0];

/// The one that must not go faster at once (the module's text).
const LIGHT: u32 = 0x15B_4AB0;

/// How a thread is kept on the performance cores (the module's text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Hint,
    Set,
    Bound,
}

/// What `LARP_RECORD_CORES` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    form: Form,
    /// Only while one of [`LONG`] runs.
    long: bool,
}

/// The words of the module's text, in any order. None for unset, empty and off, and with a
/// warning for anything else.
fn parse(value: Option<&str>) -> Option<Asked> {
    let value = value?.trim().to_ascii_lowercase();
    if matches!(value.as_str(), "" | "0" | "off" | "false" | "no") {
        return None;
    }
    let (mut form, mut long) = (None, false);
    for word in value.split([',', '+']).map(str::trim) {
        let named = match word {
            "hint" => Some(Form::Hint),
            "set" => Some(Form::Set),
            "bound" => Some(Form::Bound),
            _ => None,
        };
        if word == "long" && !long {
            long = true;
        } else if named.is_some() && form.is_none() {
            form = named;
        } else {
            tracing::warn!(
                target: "larp_gpu::host",
                value,
                "LARP_RECORD_CORES: neither hint, set or bound, nor long with one of them; off"
            );
            return None;
        }
    }
    Some(Asked { form: form.unwrap_or(Form::Bound), long })
}

// ---- which cores ----

/// Why nothing is placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Not {
    /// Its cores are all of one class, or it is not described.
    Alike,
    /// The process has this many hardware threads of performance cores.
    Few(u32),
}

/// The performance cores the threads are kept on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cores {
    mask: u64,
    /// The hardware thread each recording thread in turn is hinted at: one of every core, then
    /// the cores' second ones.
    own: Vec<u8>,
}

/// Those of `processor` among the hardware threads `may`, for what is asked of that many recording
/// threads. (One that may run on performance cores alone waits for a free one, so there have to be
/// as many of them as of such threads.)
fn cores(processor: Option<&Processor>, may: u64, asked: Asked, recorders: u32) -> Result<Cores, Not> {
    let processor = processor.filter(|p| p.hybrid()).ok_or(Not::Alike)?;
    let mask = processor.fast() & may;
    let least = match asked {
        // (A thread that is only hinted at one runs on any other.)
        Asked { form: Form::Hint, .. } => 1,
        Asked { long: true, .. } => LONG.len() as u32,
        Asked { long: false, .. } => recorders,
    };
    if mask.count_ones() < least {
        return Err(Not::Few(mask.count_ones()));
    }
    let mut own = Vec::new();
    let mut left: Vec<u64> = processor.cores.iter().map(|core| core.threads & mask).collect();
    while left.iter().any(|&threads| threads != 0) {
        for threads in left.iter_mut().filter(|threads| **threads != 0) {
            own.push(threads.trailing_zeros() as u8);
            *threads &= *threads - 1;
        }
    }
    Ok(Cores { mask, own })
}

/// What is done in this run.
struct Plan {
    asked: Asked,
    /// The environment asks for it; else a measured route may, in some of its blocks
    /// ([`crate::alternate`]).
    given: bool,
    cores: Cores,
    /// Their CPU sets, for [`Form::Set`].
    sets: Vec<u32>,
}

/// Made once, by [`asked`]. `None`: nothing is placed.
static PLAN: OnceLock<Option<Plan>> = OnceLock::new();

fn plan() -> Option<&'static Plan> {
    PLAN.get()?.as_ref()
}

fn read(recorders: u32) -> Option<Plan> {
    let said = parse(std::env::var("LARP_RECORD_CORES").ok().as_deref());
    // (A route that turns the switch turns the form the environment names, `bound` without a word.)
    let bound = Asked { form: Form::Bound, long: false };
    let asked = said.or_else(|| alternate::listed(Switch::RecordCores).then_some(bound))?;
    // Within the processors this process was given, by an affinity or by CPU sets.
    let preferred = processor::preferred_for_process();
    let given = (0..64).map(|n| 1u64 << n).filter(|&thread| {
        preferred.is_empty() || processor::cpu_sets(thread).iter().any(|id| preferred.contains(id))
    });
    let may = processor::allowed().unwrap_or(0) & given.fold(0, |all, thread| all | thread);
    let not = match cores(processor::this(), may, asked, recorders) {
        Ok(cores) => {
            let sets = processor::cpu_sets(cores.mask);
            if asked.form != Form::Set || !sets.is_empty() {
                tracing::info!(
                    target: "larp_gpu::host",
                    form = ?asked.form,
                    long_tasks_only = asked.long,
                    cores = format!("{:#x}", cores.mask),
                    "LARP_RECORD_CORES: the threads that record the title's lists are kept on the performance cores"
                );
                return Some(Plan { asked, given: said.is_some(), cores, sets });
            }
            "Windows names no CPU sets".to_owned()
        }
        Err(Not::Alike) => "the processor's cores are all of one class".to_owned(),
        Err(Not::Few(threads)) => {
            format!("{threads} hardware threads of performance cores are too few for {recorders} recording threads")
        }
    };
    tracing::info!(target: "larp_gpu::host", "LARP_RECORD_CORES: nothing is placed: {not}");
    None
}

/// Set once the title's tasks are told here ([`task`]).
static TOLD: AtomicBool = AtomicBool::new(false);

/// Whether the tasks of the title, which has that many recording threads, are to be told here.
pub fn asked(recorders: usize) -> bool {
    PLAN.get_or_init(|| read(recorders as u32)).is_some()
}

/// Each of them is from now on, before the title runs any.
pub fn told() {
    TOLD.store(true, Relaxed);
    // (Its calls into a list are where the light's asks whether it may go on: [`call`].)
    crate::cpustages::tell_list_calls();
}

/// Whether the recording threads run at the title's job threads' priority for it, if only for a
/// long task.
pub(crate) fn raises() -> bool {
    TOLD.load(Relaxed) && plan().is_some_and(|plan| plan.asked.form == Form::Bound)
}

// ---- a thread ----

/// What a thread had before it was placed; what is `None` was not changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Had {
    ideal: Option<u8>,
    sets: bool,
    mask: Option<usize>,
    priority: Option<i32>,
}

fn number(processor: u8) -> PROCESSOR_NUMBER {
    PROCESSOR_NUMBER { Group: 0, Number: processor, Reserved: 0 }
}

/// Gives the calling thread the priority of the title's job threads. What it had, if it was less.
fn raise() -> Option<i32> {
    // SAFETY: the calling thread's own pseudo handle.
    unsafe {
        let thread = GetCurrentThread();
        let now = GetThreadPriority(thread);
        (now < THREAD_PRIORITY_HIGHEST && SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST) != 0).then_some(now)
    }
}

impl Plan {
    /// Puts the calling thread on the performance cores, the `n`th that records.
    fn place(&self, n: usize) -> Had {
        let mut had = Had::default();
        // SAFETY: the calling thread's own pseudo handle, and words of this function's.
        unsafe {
            let thread = GetCurrentThread();
            match self.asked.form {
                Form::Hint => {
                    let own = number(self.cores.own[n % self.cores.own.len()]);
                    let mut before = number(0);
                    if SetThreadIdealProcessorEx(thread, &own, &mut before) != 0 {
                        had.ideal = Some(before.Number);
                    }
                }
                Form::Set => had.sets = processor::keep_this_thread_on(&self.sets),
                Form::Bound => {
                    // (The priority first: bound at its own it would stand behind every job thread.)
                    had.priority = raise();
                    let before = SetThreadAffinityMask(thread, self.cores.mask as usize);
                    had.mask = (before != 0).then_some(before);
                }
            }
        }
        had
    }
}

impl Had {
    /// Gives the calling thread back what it had.
    fn put_back(self) {
        // SAFETY: the calling thread's own pseudo handle, and a word of this function's.
        unsafe {
            let thread = GetCurrentThread();
            if let Some(mask) = self.mask {
                SetThreadAffinityMask(thread, mask);
            }
            if self.sets {
                processor::keep_this_thread_on(&[]);
            }
            if let Some(ideal) = self.ideal {
                SetThreadIdealProcessorEx(thread, &number(ideal), null_mut());
            }
            if let Some(priority) = self.priority {
                SetThreadPriority(thread, priority);
            }
        }
    }
}

/// Whether the calling thread has an affinity narrower than the process's: `LARP_CORES=fast` and
/// `title` give it one, and it stays where that puts it.
fn placed_already() -> bool {
    let mut own = GROUP_AFFINITY { Mask: 0, Group: 0, Reserved: [0; 3] };
    // SAFETY: the calling thread's own pseudo handle and a record to write.
    let told = unsafe { GetThreadGroupAffinity(GetCurrentThread(), &mut own) } != 0;
    !told || processor::allowed().is_none_or(|process| process & !(own.Mask as u64) != 0)
}

/// What is known of a thread.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seat {
    /// It has recorded nothing yet.
    New,
    /// It stays where someone put it.
    Left,
    /// It is the so-manyth that records.
    At(usize),
}

/// A thread in the light's task that may not go faster yet.
struct Wait {
    gate: Gate,
    plan: &'static Plan,
    n: usize,
}

thread_local! {
    static SEAT: Cell<Seat> = const { Cell::new(Seat::New) };
    /// What the thread had, while it is on the performance cores ([`Plan::feeds`]: or raised).
    static HAD: Cell<Option<Had>> = const { Cell::new(None) };
    static WAITS: RefCell<Option<Wait>> = const { RefCell::new(None) };
}

/// The calling thread's, taken now if it has none.
fn seat(plan: &Plan) -> Seat {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    if SEAT.get() == Seat::New {
        let left = placed_already();
        SEAT.set(if left { Seat::Left } else { Seat::At(NEXT.fetch_add(1, Relaxed)) });
        tracing::info!(
            target: "larp_gpu::host",
            // SAFETY: a plain call.
            thread = unsafe { GetCurrentThreadId() },
            "LARP_RECORD_CORES: a thread that records the title's lists {}",
            match (left, plan.asked.long) {
                (true, _) => "left where its affinity puts it",
                (false, true) => "is on the performance cores while it runs a long task",
                (false, false) => "is on the performance cores from now on",
            }
        );
    }
    SEAT.get()
}

/// The guard of a task a thread moves for ([`task`]).
pub struct Task {
    plan: &'static Plan,
    n: usize,
}

/// The calling thread, one of those that record, runs the title's task whose code is at `body` (an
/// offset in its image), until the guard is dropped if there is one. `behind` says whether the
/// tasks that share data with it are recorded.
pub fn task(body: u32, behind: impl FnOnce() -> Gate) -> Option<Task> {
    plan()?.runs(body, behind)
}

/// The calling thread is the title's render thread, about to queue a frame's tasks.
pub fn feeds() {
    if let Some(plan) = plan() {
        plan.feeds();
    }
}

impl Plan {
    /// Whether anything is placed now: a scene may hold the switch on or off.
    fn on(&self) -> bool {
        alternate::held(Switch::RecordCores).unwrap_or(self.given)
    }

    /// Whether a thread moves for the task at `body`.
    fn minds(&self, body: u32) -> bool {
        body == LIGHT || self.asked.long && LONG.contains(&body)
    }

    fn runs(&'static self, body: u32, behind: impl FnOnce() -> Gate) -> Option<Task> {
        let Seat::At(n) = seat(self) else { return None };
        if self.minds(body) {
            return Some(self.task(n, body, behind));
        }
        if !self.asked.long {
            self.go(n);
        }
        None
    }

    /// The render thread's part (the module's text), from its first frame on.
    fn feeds(&self) {
        let theirs = self.asked == Asked { form: Form::Bound, long: false };
        if !self.on() {
            leave();
        } else if theirs && HAD.get().is_none() && !placed_already() {
            HAD.set(Some(Had { priority: raise(), ..Had::default() }));
        }
    }

    fn task(&'static self, n: usize, body: u32, behind: impl FnOnce() -> Gate) -> Task {
        if body == LIGHT {
            leave();
            WAITS.set(Some(Wait { gate: behind(), plan: self, n }));
        } else {
            self.go(n);
        }
        Task { plan: self, n }
    }

    /// The calling thread, the `n`th that records, is on the performance cores from now on, unless
    /// a scene holds the switch off.
    fn go(&self, n: usize) {
        if !self.on() {
            leave();
        } else if HAD.get().is_none() {
            HAD.set(Some(self.place(n)));
        }
    }
}

/// It is where it was before.
fn leave() {
    if let Some(had) = HAD.take() {
        had.put_back();
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        drop(WAITS.take());
        if self.plan.asked.long {
            leave();
        } else {
            self.plan.go(self.n);
        }
    }
}

/// The tasks the calling thread's shares data with are recorded, if it waited for them.
pub(crate) fn through() {
    if let Some(Wait { plan, n, .. }) = WAITS.take() {
        plan.go(n);
    }
}

thread_local! {
    /// The calling thread's calls into a list since the last that was heeded.
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// One in so many of a task's calls into a list is heeded here.
const EVERY: u32 = 16;

/// The calling thread is at a call of the title's into a list ([`crate::cpustages::scope`]).
pub(crate) fn call() {
    let calls = CALLS.get() + 1;
    CALLS.set(calls % EVERY);
    if calls == EVERY {
        look();
        if WAITS.with_borrow_mut(|waits| waits.as_mut().is_some_and(|wait| (wait.gate)())) {
            through();
        }
    }
}

// ---- where they ran ----

/// The hardware threads of the performance cores, while the tasks' threads are looked at; else 0.
static FAST: AtomicU64 = AtomicU64::new(0);

/// From now on [`end`] says where the thread ran since [`begin`]. On a processor whose cores are
/// all of one class there is nothing to say, and it does not.
pub fn watch() {
    let Some(processor) = processor::this().filter(|p| p.hybrid()) else { return };
    FAST.store(processor.fast(), Relaxed);
    crate::cpustages::tell_list_calls();
}

/// A thread's time in a task so far, in ns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stretch {
    /// The last look, and whether it found the thread on a performance core.
    at: u64,
    on_fast: bool,
    pub fast: u64,
    pub all: u64,
}

impl Stretch {
    fn look(self, now: u64, on_fast: bool) -> Self {
        let passed = now.saturating_sub(self.at);
        let fast = match (self.on_fast, on_fast) {
            (true, true) => passed,
            (false, false) => 0,
            _ => passed / 2,
        };
        Self { at: now, on_fast, fast: self.fast + fast, all: self.all + passed }
    }
}

thread_local! {
    /// The task the calling thread is in.
    static WATCHED: Cell<Option<Stretch>> = const { Cell::new(None) };
    /// Its place in [`ROWS`], once it has one.
    static ROW: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The threads' sums since they were last taken: on performance cores, and in all.
static ROWS: [[AtomicU64; 2]; 16] = [const { [const { AtomicU64::new(0) }; 2] }; 16];

/// The time, and whether the calling thread is on a performance core.
fn now() -> (u64, bool) {
    static START: OnceLock<Instant> = OnceLock::new();
    // SAFETY: a plain call.
    let processor = unsafe { GetCurrentProcessorNumber() };
    (START.get_or_init(Instant::now).elapsed().as_nanos() as u64, FAST.load(Relaxed) >> (processor & 63) & 1 != 0)
}

/// The calling thread begins a task.
pub fn begin() {
    if FAST.load(Relaxed) != 0 {
        let (at, on_fast) = now();
        WATCHED.set(Some(Stretch { at, on_fast, ..Stretch::default() }));
    }
}

/// Where it is at this moment of it.
pub(crate) fn look() {
    if let Some(stretch) = WATCHED.get() {
        let (at, on_fast) = now();
        WATCHED.set(Some(stretch.look(at, on_fast)));
    }
}

/// It is through the task: how long it was in it, and on performance cores.
pub fn end() -> Option<Stretch> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let stretch = WATCHED.take()?;
    let (at, on_fast) = now();
    let stretch = stretch.look(at, on_fast);
    let row = ROW.get().unwrap_or_else(|| {
        let row = NEXT.fetch_add(1, Relaxed);
        ROW.set(Some(row));
        row
    });
    if let Some([fast, all]) = ROWS.get(row) {
        fast.fetch_add(stretch.fast, Relaxed);
        all.fetch_add(stretch.all, Relaxed);
    }
    Some(stretch)
}

/// Of each thread that ran tasks since the last call, in the order they first did: the time on
/// performance cores and in all, in ns.
pub fn threads() -> Vec<(u64, u64)> {
    let rows = ROWS.iter().map(|[fast, all]| (fast.swap(0, Relaxed), all.swap(0, Relaxed)));
    rows.filter(|&(_, all)| all != 0).collect()
}

#[cfg(test)]
mod tests {
    use larp_core::processor::simulated;

    use super::*;

    const BOUND: Asked = Asked { form: Form::Bound, long: false };

    /// The cores for the eight recording threads the title has here.
    fn for_eight(processor: &Processor, may: u64, asked: Asked) -> Result<Cores, Not> {
        cores(Some(processor), may, asked, 8)
    }

    #[test]
    fn the_words_are_read_and_anything_else_is_off() {
        for off in ["", "0", " Off ", "no", "fast", "1", "hint,set", "long,long", "bound,"] {
            assert_eq!(parse(Some(off)), None, "{off:?}");
        }
        assert_eq!(parse(None), None);
        for (value, form, long) in [
            ("hint", Form::Hint, false),
            (" Set ", Form::Set, false),
            ("bound", Form::Bound, false),
            ("long", Form::Bound, true),
            ("long,hint", Form::Hint, true),
            ("set, long", Form::Set, true),
            ("bound+long", Form::Bound, true),
        ] {
            assert_eq!(parse(Some(value)), Some(Asked { form, long }), "{value}");
        }
    }

    /// Cores of one class: AMD processors of one block and of two, with a larger cache on one or
    /// none, and Intel ones without efficient cores.
    #[test]
    fn nothing_is_placed_where_the_cores_are_alike() {
        for alike in simulated::all().iter().filter(|p| !p.hybrid()) {
            for form in [Form::Hint, Form::Set, Form::Bound] {
                for long in [false, true] {
                    assert_eq!(for_eight(alike, u64::MAX, Asked { form, long }), Err(Not::Alike), "{}", alike.name);
                }
            }
        }
        for alike in [simulated::ryzen_9950x(), simulated::ryzen_7950x3d(), simulated::core_12400f()] {
            assert!(!alike.hybrid(), "{}", alike.name);
        }
        assert_eq!(cores(None, u64::MAX, BOUND, 8), Err(Not::Alike));
    }

    #[test]
    fn a_core_each_before_a_second_thread_on_any() {
        // Eight performance cores of one thread among sixteen others.
        let owner = for_eight(&simulated::owner(), u64::MAX, BOUND).unwrap();
        assert_eq!((owner.mask, owner.own.as_slice()), (0xC0_3C03, [0, 1, 10, 11, 12, 13, 22, 23].as_slice()));
        // Six of two threads beside eight.
        let six = for_eight(&simulated::core_13600k(), u64::MAX, BOUND).unwrap();
        assert_eq!((six.mask, six.own.as_slice()), (0xFFF, [0, 2, 4, 6, 8, 10, 1, 3, 5, 7, 9, 11].as_slice()));
        // (Neither efficient nor low-power cores of a Core Ultra 100.)
        assert_eq!(for_eight(&simulated::core_ultra_155h(), u64::MAX, BOUND).unwrap().mask, 0xFFF);
        for hybrid in simulated::all().iter().filter(|p| p.hybrid()) {
            let hint = for_eight(hybrid, u64::MAX, Asked { form: Form::Hint, long: false }).unwrap();
            assert_eq!(hint.mask, hybrid.fast(), "{}", hybrid.name);
            assert_eq!(hint.own.iter().fold(0, |all, n| all | 1u64 << n), hybrid.fast(), "{}", hybrid.name);
            assert_eq!(hint.own.len() as u32, hybrid.fast().count_ones(), "{}", hybrid.name);
        }
    }

    #[test]
    fn it_keeps_within_what_the_process_was_given_and_needs_enough_of_it() {
        let owner = simulated::owner();
        let left = |may, form, long| for_eight(&owner, may, Asked { form, long }).map(|c| c.mask);
        // Half of the performance cores: too few for eight threads that may go nowhere else.
        assert_eq!(left(0xFFF, Form::Bound, false), Err(Not::Few(4)));
        assert_eq!(left(0xFFF, Form::Set, false), Err(Not::Few(4)));
        assert_eq!(left(0xFFF, Form::Bound, true), Ok(0xC03));
        assert_eq!(left(0xFFF, Form::Hint, false), Ok(0xC03));
        // No performance core at all.
        assert_eq!(left(0x3FC, Form::Hint, false), Err(Not::Few(0)));
        // Four, without a second thread (Core Ultra 200V): the long tasks alone.
        let four = simulated::core_ultra_258v();
        let long = Asked { long: true, ..BOUND };
        assert_eq!(for_eight(&four, u64::MAX, BOUND), Err(Not::Few(4)));
        assert!(for_eight(&four, u64::MAX, long).is_ok());
        // More recording threads than performance cores: the long tasks alone again.
        assert_eq!(cores(Some(&owner), u64::MAX, BOUND, 10), Err(Not::Few(8)));
        assert!(cores(Some(&owner), u64::MAX, long, 10).is_ok());
    }

    #[test]
    fn a_stretch_is_shared_between_the_cores_it_was_seen_on() {
        let begun = Stretch { at: 100, on_fast: true, ..Stretch::default() };
        let seen = begun.look(200, true).look(300, false).look(500, false).look(600, true);
        assert_eq!((seen.fast, seen.all), (100 + 50 + 50, 500));
    }

    /// Runs `test` on a thread of its own, with a plan whose performance cores are half of this
    /// PC's processors, whatever they are.
    fn on_a_thread(asked: Asked, test: impl FnOnce(&'static Plan) + Send + 'static) {
        // (One of them turns the switch for all.)
        let _one = alternate::ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        let all = processor::allowed().unwrap_or(1);
        let own: Vec<u8> = (0..64).filter(|n| all >> n & 1 != 0).collect();
        let own = own[..own.len().div_ceil(2)].to_vec();
        let mask = own.iter().fold(0, |mask, n| mask | 1u64 << n);
        let sets = processor::cpu_sets(mask);
        let plan: &'static Plan = Box::leak(Box::new(Plan { asked, given: true, cores: Cores { mask, own }, sets }));
        std::thread::spawn(move || test(plan)).join().unwrap();
    }

    /// The calling thread's affinity and its priority.
    fn state() -> (usize, i32) {
        let mut own = GROUP_AFFINITY { Mask: 0, Group: 0, Reserved: [0; 3] };
        // SAFETY: plain calls on the calling thread, and a record to write.
        unsafe {
            GetThreadGroupAffinity(GetCurrentThread(), &mut own);
            (own.Mask, GetThreadPriority(GetCurrentThread()))
        }
    }

    /// On this PC: each form puts a thread there, and gives it back what it had.
    #[test]
    fn a_thread_is_placed_and_put_back() {
        for form in [Form::Hint, Form::Set, Form::Bound] {
            on_a_thread(Asked { form, long: true }, move |plan| {
                let before = state();
                let whole = plan.cores.mask.count_ones() == before.0.count_ones();
                assert!(!placed_already());
                let had = plan.place(3);
                if form == Form::Bound {
                    assert_eq!(state(), (plan.cores.mask as usize, THREAD_PRIORITY_HIGHEST));
                    // SAFETY: a plain call.
                    assert_ne!(plan.cores.mask >> unsafe { GetCurrentProcessorNumber() } & 1, 0);
                    assert!(placed_already() || whole);
                } else {
                    assert_eq!(state(), before);
                    assert!(had.sets || had.ideal.is_some());
                }
                had.put_back();
                assert_eq!(state(), before);
                if form == Form::Hint {
                    // (What it is told as the one before is what was put back.)
                    assert_eq!(plan.place(3).ideal, had.ideal);
                }
            });
        }
    }

    const RAY_TRACING: u32 = LONG[0];

    /// Whether the calling thread is on the performance cores by the plan, and in fact.
    fn there(plan: &Plan) -> bool {
        let bound = state() == (plan.cores.mask as usize, THREAD_PRIORITY_HIGHEST);
        assert_eq!(bound, HAD.get().is_some());
        bound
    }

    /// The calls into a list that are heeded once.
    fn a_heeded_call() {
        (0..EVERY).for_each(|_| call());
    }

    /// A gate the test opens, for a task of the calling thread.
    fn gate() -> (std::rc::Rc<Cell<bool>>, impl FnOnce() -> Gate) {
        let open = std::rc::Rc::new(Cell::new(false));
        let gate = open.clone();
        (open, move || Box::new(move || gate.get()) as Gate)
    }

    fn never() -> Gate {
        unreachable!("only the light's task waits")
    }

    #[test]
    fn the_render_thread_has_their_priority_and_any_core() {
        let long = Asked { long: true, ..BOUND };
        for asked in [BOUND, long, Asked { form: Form::Set, ..BOUND }, Asked { form: Form::Hint, ..BOUND }] {
            on_a_thread(asked, move |plan| {
                let before = state();
                plan.feeds();
                let priority = if asked == BOUND { THREAD_PRIORITY_HIGHEST } else { before.1 };
                assert_eq!(state(), (before.0, priority), "{asked:?}");
                leave();
                assert_eq!(state(), before);
            });
        }
    }

    #[test]
    fn a_thread_there_for_good_leaves_for_the_lights_task_until_it_is_let_through() {
        on_a_thread(BOUND, |plan| {
            let before = state();
            assert!(plan.minds(LIGHT) && !plan.minds(RAY_TRACING) && !plan.minds(0x4A_DB70));
            for body in [0x4A_DB70, RAY_TRACING] {
                assert!(plan.runs(body, never).is_none());
                assert!(there(plan), "from its first task on");
            }
            for opens in [true, false] {
                let (open, behind) = gate();
                let task = plan.runs(LIGHT, behind).unwrap();
                assert_eq!(state(), before);
                a_heeded_call();
                assert!(!there(plan), "the tasks it shares data with are not recorded");
                open.set(opens);
                a_heeded_call();
                assert_eq!(there(plan), opens);
                drop(task);
                assert!(there(plan), "whether it was let through or not");
            }
        });
    }

    /// A route's block says whether it is on, whatever the environment does: a thread follows as
    /// its next task begins, and the scene over it is as the environment says again.
    #[test]
    fn a_route_turns_it_block_by_block() {
        on_a_thread(BOUND, |plan| {
            let scene = |value| {
                let turned = alternate::Plan { switches: alternate::Set::of(Switch::RecordCores), values: [value; 2] };
                alternate::arm(alternate::Pace::USUAL, 1, Some(turned));
                alternate::begin(1, 1);
            };
            let before = state();
            assert!(plan.runs(RAY_TRACING, never).is_none());
            assert!(there(plan), "as the environment says");
            scene(false);
            assert!(plan.runs(RAY_TRACING, never).is_none());
            assert!(!there(plan));
            assert_eq!(state(), before);
            plan.feeds();
            assert_eq!(state(), before, "nor is the render thread raised");
            let (open, behind) = gate();
            let task = plan.runs(LIGHT, behind).unwrap();
            open.set(true);
            a_heeded_call();
            assert!(!there(plan), "let through, but in a block without the switch");
            drop(task);
            assert!(!there(plan));
            scene(true);
            assert!(plan.runs(RAY_TRACING, never).is_none());
            assert!(there(plan));
            alternate::end();
            alternate::arm(alternate::Pace::USUAL, 1, None);
            assert!(plan.runs(RAY_TRACING, never).is_none());
            assert!(there(plan));
        });
    }

    #[test]
    fn with_long_it_is_there_for_the_long_tasks_alone() {
        on_a_thread(Asked { long: true, ..BOUND }, |plan| {
            assert!(LONG.iter().all(|&body| plan.minds(body)));
            assert!(plan.runs(0x4A_DB70, never).is_none());
            assert!(!there(plan));
            let task = plan.runs(RAY_TRACING, never).unwrap();
            assert!(there(plan));
            drop(task);
            assert!(!there(plan));
            let (open, behind) = gate();
            let task = plan.runs(LIGHT, behind).unwrap();
            a_heeded_call();
            assert!(!there(plan));
            open.set(true);
            a_heeded_call();
            assert!(there(plan));
            drop(task);
            assert!(!there(plan));
            // (With its calls written down it is `list::thin` that finds them recorded.)
            let task = plan.runs(LIGHT, gate().1).unwrap();
            through();
            assert!(there(plan));
            drop(task);
            through();
            assert!(!there(plan));
        });
    }
}
