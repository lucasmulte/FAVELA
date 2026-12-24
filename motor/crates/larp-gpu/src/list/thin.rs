// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente gravacao fina (22/12/2026). Desenho e codigo nossos; a ideia geral, uma
// lista gravada em forma fina e traduzida por threads proprias, e do VODKA 0.9.0 (GPL-3.0, ver
// CREDITOS.md), sem codigo dele. Entrega tardia (`LARP_THIN_LATE`): frente cpu15 (23/12/2026),
// desenho e codigo nossos.
//
//! `LARP_THIN_TASKS` (off unless given): the calls that some of the title's recording tasks make
//! into their lists are written down as they come, and threads of ours make them into the host
//! lists behind the title.
//!
//! The title records a frame as some sixty tasks on eight threads, and the frame goes out once
//! the last of them ends. Most of a task of draws and dispatches is the layer's work inside the
//! title's calls: in the light task (`+0x15b4ab0`) some 11 of 14 ms (the balcony, 22/12), one
//! call after another on one thread, though they go into five lists that need nothing of each
//! other. Written down, a call costs the title's thread the copy of its arguments, and the lists
//! are made side by side while the task goes on.
//!
//! **The unit is the task** ([`task`]). All it wrote is made as it returns ([`Scope::join`]): the
//! title's thread itself makes what no other has taken up, and waits for the rest. So nothing of
//! the title's that comes after the task finds a list with calls still to be made, and what is
//! submitted, and in what order, is as it was.
//!
//! **Or later than the task** ([`Scope::leave`], `LARP_THIN_LATE=1`, off unless given). Nothing of
//! the title's needs the lists of a task that has ended before the queue does: the title's thread
//! closes them within the task (`+0x43c4370`), and what the render thread does with a task that is
//! recorded (`+0x51706a0`) calls none of their methods. So a task that has closed all its lists ends
//! with its last call written down, and its thread takes the next one. The lists are made behind
//! it, those of the task that began first before the others', and their submission waits for what
//! is not made by then ([`submitting`]).
//!
//! What the calls name is not there for as long: the title gives a buffer's memory back without
//! regard to the card or to the lists that name it (`crate::pieces`). A list made as it is recorded
//! has the layer's copy of that buffer by then and keeps it; one made later would look for it in
//! vain. So before any memory is given back, all that such tasks have left is made ([`released`]).
//!
//! **From when on** ([`Gate`]). Written down, a task goes much faster, and some of the title's
//! tasks share data with no signal between them: what orders them is how long each takes to get
//! there. So a task's calls are made at once, as without the switch, until those it shares data
//! with have been recorded; who runs the tasks says when (`apps/larp`,
//! `subrender/waves/behind.rs`).
//!
//! **What is written down** ([`notes`]): state, draws, dispatches, clears, barriers, value
//! writes, buffer copies, the reset and the close. Whatever the call reads by a pointer is copied
//! within it, and so is what it finds on its own thread: the table fill it binds
//! (`crate::tablefill`) and the size of the root view (`crate::rootsize`).
//!
//! **What is not** goes into the list at once, behind all that was written before it, which is
//! made first ([`before`]): value waits (they cut the list), queries, texture copies, resolves,
//! memory copies, upload memory, what the layer records of its own in the middle of a list
//! (structure builds, the upscaler), and a copy or a value write that meets a buffer object
//! (`crate::bufobj`: it leaves its class there and then, for every list after). Every way into
//! a list passes there, so a call this module does not know of is right too, only slower.
//!
//! **What the title may write meanwhile.** What the card reads of title memory when the list
//! runs the title leaves alone until then, for as long as it has that memory. The rest is waited
//! for on the title's thread: memory given back ([`released`]) and the entries of a persistent
//! table that a call written down binds ([`views_written`]), both of a task that is through too,
//! whatever thread it ran on, and a lock that may write ([`opened`]).
//!
//! **Order** ([`line`]). One thread at a time makes a list's calls, first to last. A list handed
//! to a queue while its task still runs is made first ([`submitting`]); a list one thread wrote
//! and another records into is waited for, however long it takes ([`held`]; the title does not do
//! it, and the report says so).
//!
//! `LARP_THIN_CHECK=1` proves the writing down in the title itself ([`check`]): not for times.
//! With `LARP_THIN_LATE=1` beside it, what the calls named is looked at once more as their lists
//! are submitted, the last moment a list made that late is made at.

mod check;
mod line;
mod methods;
mod notes;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use larp_core::processor::{self, Processor};

use super::List;
use crate::alternate::{self, Switch};
use crate::object::{Table, This};
use crate::timeline::{self, What};
use line::Line;
use notes::{Chunk, Note, Page, Pins};

// ---- what is asked for ----

/// The light task's function, in the title's image (build 1.0.2.1). (The title posts
/// `+0x15b4aa0`, which only jumps to it.)
const LIGHT: u32 = 0x15B_4AB0;

/// The third longest task, by the function the title posts: about 10 ms, four fifths of it the
/// layer's work in its calls.
pub const THIRD: u32 = 0x125_8AD0;

/// The tasks that share data with no other, or (all but `+0x47df60` and `+0xdb6500`) only with
/// `+0x2246990`, whose two pointers they read (`larp_game::record_order`, `shares`, which says how
/// that was found), by the functions the title posts: some 49 of the 127 ms that the recording
/// threads work in a frame, two thirds of it the layer's (the balcony, 20/12).
pub const LONE: [u32; 16] = [
    0x47_DF60, 0xD6_06A0, 0xD8_5520, 0xD8_B440, 0xDB_6500, 0xDC_0120, 0xDC_05C0, 0xE5_0C80, 0xEC_9F30, 0xF0_8D20,
    0xF2_3EA0, 0x111_C540, 0x119_1BF0, 0x11C_E190, 0x122_D9C0, 0x135_3D40,
];

/// The recording tasks whose calls are written down.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tasks {
    All,
    /// By their functions in the title's image.
    These(Vec<u32>),
}

impl Tasks {
    /// Whether the task is among them that the title posts as `function`, whose code is at `body`.
    fn names(&self, function: u32, body: u32) -> bool {
        match self {
            Tasks::All => true,
            Tasks::These(these) => these.contains(&function) || these.contains(&body),
        }
    }
}

/// `LARP_THIN_TASKS`: `light`, `third`, `lone`, `all`, or the tasks' functions in hexadecimal, with
/// commas between: the one the title posts, as the lines of `LARP_SUBRENDER_TIMES` name it, or the
/// one that jumps to. None for unset, empty and off.
fn parse_tasks(value: Option<&str>) -> Option<Tasks> {
    let value = value?.trim().to_ascii_lowercase();
    if matches!(value.as_str(), "" | "0" | "off" | "false" | "no") {
        return None;
    }
    let mut these = Vec::new();
    for word in value.split(',').map(str::trim).filter(|word| !word.is_empty()) {
        match word {
            "all" => return Some(Tasks::All),
            "light" | "1" | "on" | "true" | "yes" => these.push(LIGHT),
            "third" => these.push(THIRD),
            "lone" => these.extend(LONE),
            _ => match u32::from_str_radix(word.trim_start_matches('+').trim_start_matches("0x"), 16) {
                Ok(function) if function != 0 => these.push(function),
                _ => tracing::warn!(
                    target: "larp_gpu::host",
                    word,
                    "LARP_THIN_TASKS: neither light, third, lone, all nor a function's offset; left out"
                ),
            },
        }
    }
    (!these.is_empty()).then_some(Tasks::These(these))
}

/// The threads that make lists unless `LARP_THIN_WORKERS` says otherwise, and the most of them.
/// Three, and the title's own as the task ends: of the light task's five lists one has more than
/// half of the work, so more threads would find nothing to take.
const WORKERS: usize = 3;
const MOST_WORKERS: usize = 12;

/// `LARP_THIN_WORKERS`: how many threads of ours; `0`: the title's thread makes them itself, at
/// the end of the task.
fn parse_workers(value: Option<&str>) -> usize {
    value.and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(WORKERS).min(MOST_WORKERS)
}

/// `LARP_THIN_CORES`: whether our threads keep to a hybrid's efficient cores (`e`, the default)
/// or run on any (`any`).
fn parse_cores(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim().eq_ignore_ascii_case("any"))
}

/// A hybrid's efficient cores; none on any other processor.
fn slow_cores(processor: Option<&Processor>) -> u64 {
    processor.filter(|p| p.hybrid()).map_or(0, Processor::efficient)
}

#[derive(Debug)]
struct Config {
    tasks: Tasks,
    workers: usize,
    /// `LARP_THIN_LATE`: a task's lists may be made after it, up to their submission.
    late: bool,
    check: bool,
    /// The CPU sets our threads keep to; none: every core.
    sets: Vec<u32>,
    /// The processor's efficient cores.
    slow: u64,
}

/// Something is written down in this run: the one load everything here costs without it.
static ARMED: AtomicBool = AtomicBool::new(false);

/// What the environment asks for, read once; `None`: nothing is written down.
fn config() -> Option<&'static Config> {
    static CONFIG: OnceLock<Option<Config>> = OnceLock::new();
    CONFIG.get_or_init(read).as_ref()
}

fn read() -> Option<Config> {
    let var = |name: &str| std::env::var(name).ok();
    // (A route that turns the switch turns the tasks it names, the light task without a word.)
    let tasks = parse_tasks(var("LARP_THIN_TASKS").as_deref())
        .or_else(|| alternate::listed(Switch::ThinTasks).then(|| Tasks::These(vec![LIGHT])))?;
    if crate::prepparts::census_on() {
        tracing::warn!(
            target: "larp_gpu::host",
            "LARP_THIN_TASKS: nothing is written down while LARP_PREP_PARTS_CENSUS counts the title's calls on its threads"
        );
        return None;
    }
    let check = larp_core::switch::on("LARP_THIN_CHECK");
    let workers = if check { 0 } else { parse_workers(var("LARP_THIN_WORKERS").as_deref()) };
    // (With no threads of ours only the submission would make them.)
    let late = larp_core::switch::on("LARP_THIN_LATE") && (check || workers > 0);
    let slow = slow_cores(processor::this());
    let mut sets = Vec::new();
    if parse_cores(var("LARP_THIN_CORES").as_deref()) && slow != 0 {
        // (As for the pipelines' threads: a thread's own CPU sets would replace the process's.)
        let preferred = processor::preferred_for_process();
        sets = processor::cpu_sets(slow & processor::allowed().unwrap_or(0));
        sets.retain(|id| preferred.is_empty() || preferred.contains(id));
        if sets.len() < workers.max(4) {
            sets.clear();
        }
    }
    tracing::info!(
        target: "larp_gpu::host",
        ?tasks,
        workers,
        cores = sets.len(),
        late,
        check,
        "LARP_THIN_TASKS: the calls these recording tasks make into their lists are written down and made by threads of \
         ours (cores: the efficient ones they keep to, 0 for any); all of a task's are made as it ends, or with late \
         (LARP_THIN_LATE) as its lists are submitted"
    );
    ARMED.store(true, Ordering::Relaxed);
    Some(Config { tasks, workers, late, check, sets, slow })
}

/// Whether the environment asks for the tasks ([`config`]); else a measured route does, in some of
/// its blocks (`crate::alternate`).
fn environment_asks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_tasks(std::env::var("LARP_THIN_TASKS").ok().as_deref()).is_some())
}

/// Whether the title's lists get the methods that write down.
pub(super) fn on() -> bool {
    config().is_some()
}

/// Whether some of the title's recording tasks are to be told here as they run ([`task`]).
pub fn asked() -> bool {
    on()
}

/// The methods of a list whose calls may be written down.
pub(super) fn functions(newer: bool) -> &'static Table<160> {
    methods::functions(newer)
}

/// Whether `table` is one of those tables.
pub(super) fn ours(table: *const ()) -> bool {
    [false, true].iter().any(|&newer| std::ptr::eq(table, functions(newer).0.as_ptr().cast()))
}

// ---- the line and its threads ----

fn the_line() -> &'static Line {
    static LINE: Line = Line::new(make, |mut pins| let_go(&mut pins));
    &LINE
}

/// Makes the calls of `chunk` into `list`.
fn make(list: usize, chunk: &Chunk) {
    let _kept = timeline::span(What::Worker, timeline::whose(the_line()), u64::from(chunk.works));
    let _ours = Ours::enter();
    // A fill this thread has made and not bound yet is its own, not these calls'.
    let fill = crate::tablefill::lift();
    methods::make(list as This, chunk);
    crate::tablefill::again(fill.0, fill.1);
}

/// Lets go of what a task kept for its calls, which are all made.
fn let_go(pins: &mut Pins) {
    // (An object that goes with its last reference comes to [`released`].)
    let _ours = Ours::enter();
    let (kept, last) = pins.let_go();
    count(C::Kept, kept);
    if last > 0 {
        count(C::LetGo, last);
    }
}

/// Our threads, made as the first task begins.
fn start(config: &'static Config) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        for i in 0..config.workers {
            let made = std::thread::Builder::new().name(format!("thin lists {i}")).spawn(move || {
                larp_tracy::thread_name("thin lists");
                if !config.sets.is_empty() {
                    processor::keep_this_thread_on(&config.sets);
                }
                raise();
                the_line().work(config.late, || on_slow_core(config));
            });
            if let Err(error) = made {
                // (Its share is made by the title's threads as their tasks end.)
                tracing::warn!(target: "larp_gpu::host", %error, "LARP_THIN_WORKERS: a thread was not made");
            }
        }
    });
}

/// Over the title's recording threads (normal), which wait for what this one makes, and not over
/// its job threads (highest): what they do the recording may wait for too.
fn raise() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST,
    };
    // (`LARP_OPT_RECORD_PRIORITY` puts the recording threads at the highest, and so may
    // `LARP_RECORD_CORES`.)
    let priority = if crate::perf_flags::opt_record_priority() == 0 && !crate::recordcores::raises() {
        THREAD_PRIORITY_ABOVE_NORMAL
    } else {
        THREAD_PRIORITY_HIGHEST
    };
    // SAFETY: the calling thread's own pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), priority) };
}

/// Whether the calling thread is on one of a hybrid's efficient cores now.
fn on_slow_core(config: &Config) -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentProcessorNumber;
    // SAFETY: a plain call.
    config.slow != 0 && config.slow >> (unsafe { GetCurrentProcessorNumber() } & 63) & 1 != 0
}

// ---- the task a thread runs ----

thread_local! {
    /// The task this thread runs, if its calls are written down.
    static NOW: Cell<*mut Scope> = const { Cell::new(null_mut()) };
    /// This thread makes calls that were written down, or (`LARP_THIN_CHECK=1`) one that was
    /// written down too: they go straight into the list.
    static OURS: Cell<bool> = const { Cell::new(false) };
}

/// [`OURS`] while it lives.
struct Ours(bool);

impl Ours {
    fn enter() -> Self {
        Ours(OURS.replace(true))
    }
}

impl Drop for Ours {
    fn drop(&mut self) {
        OURS.set(self.0);
    }
}

/// Says whether a task's calls may be written down yet: asked at each of them, on the task's
/// thread, until it says so once.
pub type Gate = Box<dyn FnMut() -> bool>;

/// What a task has written down.
struct Scope {
    config: &'static Config,
    /// None once it has opened.
    gate: Option<Gate>,
    /// Names the task in the line.
    id: u64,
    open: Vec<Open>,
    /// The place in `open` of the list written into last.
    last: usize,
    pins: Pins,
    /// Something was written since the last join.
    written: bool,
    calls: u64,
}

/// A list the task has written into and not closed.
struct Open {
    list: usize,
    /// The calls that are not in the line yet.
    chunk: Chunk,
    proof: Option<check::Proof>,
}

impl Scope {
    fn new(config: &'static Config) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Scope {
            config,
            gate: None,
            id,
            open: Vec::new(),
            last: 0,
            pins: Pins::default(),
            written: false,
            calls: 0,
        }
    }

    /// Whether the call at hand has to be made at once: the gate is still shut.
    fn shut(&mut self) -> bool {
        let Some(gate) = &mut self.gate else { return false };
        if gate() {
            self.gate = None;
            // (With `LARP_RECORD_CORES` the light's thread waits for the same.)
            crate::recordcores::through();
            return false;
        }
        count(C::Early, 1);
        true
    }

    /// The place in `open` of the list `this`, taken for it if it has none.
    fn place(&mut self, this: This) -> usize {
        let list = this as usize;
        if self.open.get(self.last).is_some_and(|open| open.list == list) {
            return self.last;
        }
        let known = self.open.iter().position(|open| open.list == list);
        if let Some(at) = known {
            self.last = at;
            return at;
        }
        if noted(this).load(Ordering::Acquire) != 0 {
            // Closed by this task and begun again, or another thread's: made to its end first.
            self.join(C::Call);
            held(this);
        }
        let proof = self.config.check.then(|| check::Proof::begin(this));
        if proof.is_none() {
            noted(this).fetch_add(1, Ordering::Relaxed);
        }
        self.open.push(Open { list, chunk: Chunk::default(), proof });
        self.last = self.open.len() - 1;
        self.last
    }

    /// Writes the call on `this` down as `write` does; false where that leaves it to be made at
    /// once.
    fn write(&mut self, this: This, write: impl FnOnce(&mut Page) -> bool) -> bool {
        let at = self.place(this);
        let open = &mut self.open[at];
        if !write(&mut Page { chunk: &mut open.chunk, pins: &mut self.pins }) {
            return false;
        }
        self.written = true;
        self.calls += 1;
        if let Some(proof) = &mut open.proof {
            proof.written(this, &open.chunk);
            return true;
        }
        let closed = matches!(open.chunk.notes.last(), Some(Note::Close));
        if closed || open.chunk.full() {
            self.send(at, true);
        }
        if closed {
            // All of it is in the line, whoever needs it made ([`submitting`]).
            the_line().put_by(self.open.swap_remove(at).chunk);
            self.last = 0;
        }
        true
    }

    /// What is written of list `at` goes to the line.
    fn send(&mut self, at: usize, wake: bool) {
        let open = &mut self.open[at];
        let chunk = std::mem::take(&mut open.chunk);
        count(C::Works, u64::from(chunk.works));
        count(C::Chunks, 1);
        count(C::Bytes, chunk.bytes() as u64);
        crate::recordcores::look();
        open.chunk = the_line().send(self.id, open.list, chunk, wake);
    }

    /// Everything written down so far is made as this returns, with `why` counted.
    fn join(&mut self, why: C) {
        if !self.written && self.open.is_empty() {
            return;
        }
        count(why, 1);
        self.written = false;
        self.last = 0;
        if self.config.check {
            for open in self.open.drain(..) {
                if let Some(proof) = open.proof {
                    let same = proof.compare(&open.chunk);
                    if self.config.late {
                        check::stand(open.list, &open.chunk, same);
                    }
                }
            }
        } else {
            // (Of one list the rest is this thread's to make, of more our threads help with.)
            let wake = self.open.len() > 1;
            for at in 0..self.open.len() {
                if !self.open[at].chunk.notes.is_empty() {
                    self.send(at, wake);
                }
            }
            let id = self.id;
            let wait = the_line().finish(!on_slow_core(self.config), |owner, _| owner == id);
            waited(&wait);
            for open in self.open.drain(..) {
                made(open.list as This);
                the_line().put_by(open.chunk);
            }
        }
        let_go(&mut self.pins);
    }

    /// The task has ended. True (`LARP_THIN_LATE`): what is not made yet of its lists stays in the
    /// line, with what was kept for it. False: it is all to be made now, for it is not to be made
    /// late, or a list is open still, which another task may go on with.
    fn leave(&mut self) -> bool {
        if !self.config.late || self.config.check || !self.open.is_empty() {
            return false;
        }
        if std::mem::take(&mut self.written) {
            let lists = the_line().leave(self.id, std::mem::take(&mut self.pins));
            count(C::Left, 1);
            count(C::LeftLists, u64::from(lists));
        }
        true
    }
}

/// How many times the list `this` was written into and not made to the end yet: by a task until
/// it closes the list, or until its join.
fn noted<'a>(this: This) -> &'a std::sync::atomic::AtomicU32 {
    // SAFETY: one of our lists, as every caller has it from a call of the title's on it.
    unsafe { &(*this.cast::<List>()).noted }
}

/// What a task wrote of the list `this` is made, to the close or to the join.
fn made(this: This) {
    noted(this).fetch_sub(1, Ordering::Release);
}

/// The guard of a recording task the title runs ([`task`]).
pub struct Task {
    mine: *mut Scope,
    outer: *mut Scope,
}

/// The title runs a recording task on this thread until the guard is dropped, which returns once
/// all the task wrote down is made (`LARP_THIN_LATE`: or at once, where the task has closed all its
/// lists): the one it posts as `function`, whose code is at `body` (both offsets in the title's
/// image). Nothing is written down before `gate` says so. `None`: the task's calls are made as
/// they come.
pub fn task(function: u32, body: u32, gate: impl FnOnce() -> Gate) -> Option<Task> {
    let config = config()?;
    let outer = NOW.get();
    if !outer.is_null() {
        // A task run inside another: what the outer one wrote goes first.
        // SAFETY: the scope of a guard that lives, this thread's own; no call is being written.
        unsafe { &mut *outer }.join(C::Inside);
    }
    let mine = if config.tasks.names(function, body) && alternate::held(Switch::ThinTasks).unwrap_or_else(environment_asks) {
        start(config);
        let mut scope = Scope::new(config);
        // (With `LARP_THIN_CHECK=1` every call is made at once too, so the task goes no faster.)
        scope.gate = (!config.check).then(gate);
        Box::into_raw(Box::new(scope))
    } else {
        null_mut()
    };
    if mine.is_null() && outer.is_null() {
        return None;
    }
    NOW.set(mine);
    Some(Task { mine, outer })
}

impl Drop for Task {
    fn drop(&mut self) {
        if !self.mine.is_null() {
            // SAFETY: made by [`task`] for this guard, which alone frees it; this thread's own.
            let mut scope = unsafe { Box::from_raw(self.mine) };
            if !scope.leave() {
                scope.join(C::End);
            }
            count(C::Tasks, 1);
            count(C::Calls, scope.calls);
            count(C::Shut, u64::from(scope.gate.is_some()));
        }
        NOW.set(self.outer);
    }
}

/// A call of the title's on the list `this`: written down as `write` does where this thread runs
/// a task that is, and answered with `answer`; else made now, by `today`.
fn call<R>(this: This, answer: R, write: impl FnOnce(&mut Page) -> bool, today: impl FnOnce() -> R) -> R {
    let scope = NOW.get();
    if scope.is_null() || this.is_null() {
        return today();
    }
    // SAFETY: the scope of the guard that lives, this thread's own. `write` copies the call's
    // arguments and calls nothing that comes back here.
    let scope = unsafe { &mut *scope };
    if scope.shut() || !scope.write(this, write) {
        return today();
    }
    if !scope.config.check {
        return answer;
    }
    let _ours = Ours::enter();
    today()
}

/// The title, or the layer, goes straight into the list `this` on this thread: what was written
/// down before is made first. One load where nothing is ever written down.
#[inline]
pub(super) fn before(this: This) {
    if ARMED.load(Ordering::Relaxed) {
        before_armed(this);
    }
}

#[inline(never)]
fn before_armed(this: This) {
    if OURS.get() {
        return;
    }
    join_now(C::Call);
    held(this);
}

/// What this thread has written down is made now.
fn join_now(why: C) {
    let scope = NOW.get();
    if !scope.is_null() {
        // SAFETY: as in [`call`]; nothing is being written.
        unsafe { &mut *scope }.join(why);
    }
}

/// A list another thread has written into, and is not done with, is waited for. The title
/// records a list on one thread at a time, and a task is done with all its lists as it ends (with
/// `LARP_THIN_LATE` the submission is, and the title begins a list again only after the card has
/// run it): the report says how often this found one (0).
fn held(this: This) {
    if noted(this).load(Ordering::Acquire) != 0 {
        wait_for(the_line(), this, Duration::from_secs(2));
    }
}

/// Returns once nothing another thread wrote of the list `this` is left to be made, however long
/// that takes: gone into before, the list would have two threads in it. What stands in `line` is
/// made here, and of a list the other thread closed that is all of it; the rest is sent as that
/// thread's task ends. (The calls themselves may take long: a draw waits for its pipeline. Two
/// threads that wait for each other the title's own watchdog ends, and what is said after `long`
/// tells why.)
#[cold]
fn wait_for(line: &Line, this: This, long: Duration) {
    count(C::Held, 1);
    let began = Instant::now();
    loop {
        // (Looked for each time: with `LARP_THIN_LATE` that thread's task ends with the rest of it
        // standing in the line.)
        waited(&line.finish(false, |_, list| list == this as usize));
        if noted(this).load(Ordering::Acquire) == 0 {
            return;
        }
        if began.elapsed() > long {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                tracing::error!(
                    target: "larp_gpu::host",
                    "LARP_THIN_TASKS: a list written down by one recording task is recorded into by another thread, and \
                     was not made in two seconds; waited for still (said once)"
                );
            });
        }
        std::thread::sleep(Duration::from_micros(50));
    }
}

/// The title gives memory back, or the last reference to a resource, on this thread, and the layer
/// knows what is there still: the calls it wrote down before are made first, and all that tasks
/// that are through have left (`LARP_THIN_LATE`), whatever thread they ran on. (All of it: a call
/// that binds a table does not say what the table names.)
///
/// The title may do this as soon as those tasks have ended (`crate::pieces`: it waits for no card,
/// and nothing ties it to the lists). Their lists have the layer's copies by then, as without the
/// switch. To be called with no lock held that the making of a list takes.
#[inline]
pub(crate) fn released() {
    if ARMED.load(Ordering::Relaxed) {
        released_armed();
    }
}

#[inline(never)]
fn released_armed() {
    if OURS.get() {
        // (From within a list's making, or behind it: this thread may have one of them in hand.)
        if the_line().any_left() {
            count(C::LeftUnwaited, 1);
        }
        return;
    }
    join_now(C::Memory);
    if let Some(wait) = make_left(the_line(), || !config().is_some_and(on_slow_core)) {
        count(C::LeftReleased, 1);
        count(C::LeftReleasedNs, (wait.making + wait.standing).as_nanos() as u64);
    }
}

/// All that tasks that are through have left in `line` is made as this returns (`fast` as in
/// [`Line::finish`]); `None`: they left nothing.
fn make_left(line: &Line, fast: impl FnOnce() -> bool) -> Option<line::Wait> {
    let left = line.left_owners();
    (!left.is_empty()).then(|| line.finish(fast(), |owner, _| left.contains(&owner)))
}

/// The title opens memory to write, on this thread: the calls it wrote down before that may read
/// there are made first.
///
/// Not the calls of a task that is through (`LARP_THIN_LATE`): the memory is the title's still, and
/// the console's card would read there what the title writes before the list has run. How often
/// this came with some of them standing is counted.
#[inline]
pub(crate) fn opened() {
    if ARMED.load(Ordering::Relaxed) && !OURS.get() {
        join_now(C::Memory);
        if the_line().any_left() {
            count(C::LeftOpened, 1);
        }
    }
}

/// The title writes `len` bytes of views at `at`, on this thread: as [`released`], where a call it
/// wrote down binds a persistent table there, and where one does of a task that is through, on
/// whatever thread that ran: persistent tables the title writes again between two lists.
#[inline]
pub(crate) fn views_written(at: u64, len: u64) {
    if !ARMED.load(Ordering::Relaxed) || OURS.get() {
        return;
    }
    let scope = NOW.get();
    // SAFETY: as in [`call`]; nothing is being written.
    if !scope.is_null() && unsafe { &*scope }.pins.meets(at, len) {
        join_now(C::Memory);
    }
    let left = the_line().left_binding(at, len);
    if !left.is_empty() {
        count(C::LeftTables, 1);
        waited(&the_line().finish(false, |owner, _| left.contains(&owner)));
    }
}

/// `lists` go to a queue: they are made first. A list is closed by then, so all that was written
/// of it is in the line ([`Scope::write`]). The title submits after the tasks, so this finds
/// nothing (`late` in the report: 0), unless they may be made as late as this (`LARP_THIN_LATE`):
/// then it makes what nobody has and waits for the rest.
pub(crate) fn submitting(lists: &[This]) {
    if !ARMED.load(Ordering::Relaxed) || OURS.get() {
        return;
    }
    join_now(C::Submit);
    let these = |_: u64, list: usize| lists.iter().any(|&l| l as usize == list);
    let Some(config) = config().filter(|config| config.late) else {
        let wait = the_line().finish(false, these);
        if wait != line::Wait::default() {
            count(C::Late, 1);
            waited(&wait);
        }
        return;
    };
    if config.check {
        check::submitted(lists);
        return;
    }
    let wait = the_line().finish(!on_slow_core(config), these);
    count(C::Sent, u64::from(wait.made));
    count(C::SentNs, wait.making.as_nanos() as u64);
    count(C::SentStoodNs, wait.standing.as_nanos() as u64);
}

// ---- the report ----

/// What is counted since the last report.
#[derive(Clone, Copy)]
enum C {
    Tasks,
    Calls,
    /// Calls made at once before a task's gate opened, and tasks whose gate never did.
    Early,
    Shut,
    Works,
    Chunks,
    Bytes,
    /// Lists, or rests of lists, the title's threads made; the time of it, and the time they
    /// stood and waited for ours (ns).
    Taken,
    TakenNs,
    StoodNs,
    /// Joins, by why: the task's end, a task inside it, a call not written down, memory given
    /// back or opened, a submission.
    End,
    Inside,
    Call,
    Memory,
    Submit,
    /// What must not happen: [`held`], [`submitting`], [`Pins::let_go`].
    Held,
    Late,
    LetGo,
    Kept,
    /// `LARP_THIN_LATE=1`: tasks that ended with calls written down, and how many lists were not
    /// made then; lists, or rests of lists, the submission made, the time of it and the time it
    /// stood (ns); waits for them before a persistent table was written; waits for them before
    /// memory was given back, and the time of those (ns); how often memory was given back with some
    /// of them standing and not waited for, which must not happen; and how often it was opened to
    /// write with some of them standing.
    Left,
    LeftLists,
    Sent,
    SentNs,
    SentStoodNs,
    LeftTables,
    LeftReleased,
    LeftReleasedNs,
    LeftUnwaited,
    LeftOpened,
    /// `LARP_THIN_CHECK=1`.
    Compared,
    Unlike,
    Looked,
    Changed,
    /// The same with `LARP_THIN_LATE=1`: at the submission.
    LookedLate,
    ChangedLate,
}

const COUNTS: usize = C::ChangedLate as usize + 1;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

fn count(what: C, n: u64) {
    COUNT[what as usize].fetch_add(n, Ordering::Relaxed);
}

fn waited(wait: &line::Wait) {
    count(C::Taken, u64::from(wait.made));
    count(C::TakenNs, wait.making.as_nanos() as u64);
    count(C::StoodNs, wait.standing.as_nanos() as u64);
}

/// A line with the frame rate's, for the `frames` since the last.
pub(crate) fn report(frames: f64) {
    if !ARMED.load(Ordering::Relaxed) {
        return;
    }
    let all = |what: C| COUNT[what as usize].swap(0, Ordering::Relaxed);
    let each = |what: C| all(what) as f64 / frames;
    let ms = |what: C| each(what) / 1e6;
    let tasks = each(C::Tasks);
    if tasks == 0.0 {
        return;
    }
    let (works, time) = the_line().worked();
    tracing::info!(
        target: "larp_gpu::host",
        "thin lists, per frame: {tasks:.2} tasks wrote {:.0} calls ({:.0} draws, dispatches and clears) in {:.0} chunks of {:.0} KB; \
         {:.0} calls were made at once, before the tasks that share data were recorded, and {:.2} tasks wrote none for that; \
         the title's threads made {:.2} lists of them in {:.2} ms and stood {:.2} ms, ours made {:.0} of the draws, dispatches and \
         clears in {:.2} ms; joins at a task's end {:.2}, before a task inside {:.2}, a call made at once {:.2}, memory {:.2}, a \
         submission {:.2}; objects kept {:.0}; to be 0 since the last line: lists another thread went into {}, lists submitted \
         before they were made {}, objects the title let go of {}",
        each(C::Calls),
        each(C::Works),
        each(C::Chunks),
        each(C::Bytes) / 1024.0,
        each(C::Early),
        each(C::Shut),
        each(C::Taken),
        ms(C::TakenNs),
        ms(C::StoodNs),
        works as f64 / frames,
        time.as_secs_f64() * 1e3 / frames,
        each(C::End),
        each(C::Inside),
        each(C::Call),
        each(C::Memory),
        each(C::Submit),
        each(C::Kept),
        all(C::Held),
        all(C::Late),
        all(C::LetGo),
    );
    let left = each(C::Left);
    if left > 0.0 {
        tracing::info!(
            target: "larp_gpu::host",
            "thin lists after their tasks (LARP_THIN_LATE=1), per frame: {left:.2} tasks ended with {:.2} lists not made yet; the \
             submission made {:.2} of them in {:.2} ms and stood {:.2} ms; before a table they bind was written they were waited \
             for {:.2} times; before memory was given back {:.2} times, {:.2} ms; memory was opened to write {:.1} times with \
             some of them standing; to be 0 since the last line: memory given back without a wait for them {}",
            each(C::LeftLists),
            each(C::Sent),
            ms(C::SentNs),
            ms(C::SentStoodNs),
            each(C::LeftTables),
            each(C::LeftReleased),
            ms(C::LeftReleasedNs),
            each(C::LeftOpened),
            all(C::LeftUnwaited),
        );
    }
    let compared = all(C::Compared);
    if compared > 0 {
        tracing::info!(
            target: "larp_gpu::host",
            "thin lists, check (LARP_THIN_CHECK=1): {compared} draws, dispatches and clears compared, {} with other state than \
             today's path had (to be 0); {} tables and root views looked at again at the join, {} with other bytes",
            all(C::Unlike),
            all(C::Looked),
            all(C::Changed),
        );
    }
    let looked = all(C::LookedLate);
    if looked > 0 {
        tracing::info!(
            target: "larp_gpu::host",
            "thin lists, check at the submission (LARP_THIN_CHECK=1, LARP_THIN_LATE=1): {looked} of those tables and root views \
             looked at once more as their lists were submitted, {} with other bytes than at the join",
            all(C::ChangedLate),
        );
    }
}
