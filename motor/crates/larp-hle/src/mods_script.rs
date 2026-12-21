//! The mods' second executor (FAVELA 2026-12-13): jobs run on a thread of
//! the title's script runtime, right after one of its scripts was run, with
//! the runtime's context of that script still on the thread. Some script
//! commands only work there: making a person or an animal (its task belongs
//! to a script), changing the player's model, anything an entity's owner
//! must do.
//!
//! The title runs every script through one function, `script_call(thread,
//! function, argc, args, ret, retc)`. Its entry is hooked (`callhook`):
//! while a job waits, each call's return is taken, and when the outermost
//! call of a thread returns, the jobs run there. Nothing else is touched;
//! with no job waiting the hook costs two loads.
//!
//! What was learned elsewhere and is used here as facts of build 1.0.2.1
//! (our own code; ideas, places and layouts only): ScriptHook VI
//! (modpapi/scripthook-vi, GPL-3.0, `docs/TRAINER.md` §5 and its Xbox
//! profile) found that its tick after the outermost `script_call` can call
//! commands, that the title's own person-making function of program
//! `native` (0x48391B87, code +0x18247) makes a person when it runs under
//! script heap 2 and its task is held by a strong handle (`0x381A110` /
//! `0x205D410`), and that `0x4F61E80` says whether the script on the thread
//! may own what it makes. The places were checked in the user's own dump.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use larp_loader::callhook::{self, Regs};

use crate::mods::{self, Site};

/// `script_call(thread, function, argc, args, ret, retc)`.
pub const SCRIPT_CALL: Site = Site { name: "ScriptCall", rva: 0x03DE_1F10, hash: 0xda23_e7b7_8c61_4fec };
/// Its first instructions (seven pushes and `sub rsp, 30h`), moved by the hook.
const SCRIPT_CALL_PROLOGUE: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30];
/// `program_link(program)`: every program of scripts once it is loaded.
pub const PROGRAM_LINK: Site = Site { name: "ProgramLink", rva: 0x03E0_9470, hash: 0x32d2_e0a7_7d45_63dc };
const PROGRAM_LINK_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30];
/// `pin(holder, object)`: a strong handle on a script object, owned by the
/// script on the thread; `unpin(holder)` lets it go.
pub const PIN: Site = Site { name: "PinScriptObject", rva: 0x0381_A110, hash: 0xc305_379c_6f82_2b8c };
pub const UNPIN: Site = Site { name: "UnpinScriptObject", rva: 0x0205_D410, hash: 0x15a4_331a_a054_c760 };
/// `heap_enter(saved, index)` / `heap_leave(saved)`: the thread's script heap.
pub const HEAP_ENTER: Site = Site { name: "ScriptHeapEnter", rva: 0x0064_4B10, hash: 0xfbcc_1e99_239a_c90f };
pub const HEAP_LEAVE: Site = Site { name: "ScriptHeapLeave", rva: 0x0064_4920, hash: 0x5ae2_3c1a_c788_d29f };
/// `script_owner(&id)`: the script on the thread that may own entities (0: none).
pub const OWNER: Site = Site { name: "ScriptOwner", rva: 0x04F6_1E80, hash: 0xf6c2_78e9_b0f2_641a };

/// In the title's thread-local block: the script thread running now.
const TLS_SCRIPT_THREAD: usize = 0x1478;
/// A script thread's state byte: 1 while it runs (`script_call` does nothing
/// for a thread left at 2, "returned").
const THREAD_STATE: usize = 0x10;
const RUNNING: u8 = 1;
/// A script thread's count of `script_call`s under way on it (+1 on entry).
const THREAD_NESTING: usize = 0x60;

/// A program: its name's hash, the layout's version (111), its code.
const PROGRAM_NAME: usize = 0x10;
const PROGRAM_VERSION: usize = 0x18;
const VERSION: u16 = 111;
const PROGRAM_CODE: usize = 0xE8;
/// Program `native` and its function that makes a person (13 cells in, the
/// task out), with its first bytes as build 1.0.2.1 has them (compared
/// before every call).
const NATIVE_PROGRAM: u32 = 0x4839_1B87;
const MAKE_PERSON: u32 = 0x0001_8247;
const MAKE_PERSON_CODE: [u8; 35] = [
    0x37, 0xAB, 0x95, 0x7A, 0x08, 0xB0, 0x17, 0xE0, 0x5E, 0xA4, 0xEB, 0x85, 0xC2, 0x1C, 0xE0, 0xAB, 0x9D, 0xAA, 0x66, 0x33, 0x47,
    0x96, 0x6D, 0xA7, 0xB6, 0x1F, 0xCD, 0x35, 0xA8, 0x8B, 0x22, 0x47, 0xB5, 0x8D, 0xE6,
];
/// The heap the title's pooled script objects (a task among them) live in.
const POOLED_HEAP: u32 = 2;
/// A making's task: its state (byte 2 of the word at +0x10; 5: over) and the
/// reference of what it made (two cells at +0x28).
const TASK_STATE: usize = 0x10;
const TASK_OVER: u8 = 5;
const TASK_MADE: usize = 0x28;
/// The most programs remembered (the title has a few thousand).
const MOST_PROGRAMS: usize = 16_384;
/// Jobs run at most this often (several script threads return each frame).
const GAP_MS: u64 = 4;

/// One run of the jobs: the title's image and the script thread whose
/// outermost call just returned (the jobs may run script functions on it).
#[derive(Debug, Clone, Copy)]
pub struct Tick {
    pub base: usize,
    pub thread: usize,
    pub now: u64,
}

/// A job: true once it is over (it is dropped), false to run again at the
/// next run of the jobs.
pub type Job = Box<dyn FnMut(&Tick) -> bool + Send>;

static BASE: AtomicUsize = AtomicUsize::new(0);
static TLS_BLOCK: OnceLock<fn() -> usize> = OnceLock::new();
static AFTER: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);
/// How many jobs wait (what the hook looks at first).
static WAITING: AtomicUsize = AtomicUsize::new(0);
static JOBS: Mutex<Queue> = Mutex::new(Queue::new());
/// Some thread runs the jobs now.
static RUNNING_JOBS: AtomicBool = AtomicBool::new(false);
static LAST_RUN: AtomicU64 = AtomicU64::new(0);
static RUNS: AtomicU64 = AtomicU64::new(0);
static PROGRAMS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// While jobs wait: the calls of `script_call` seen at the outermost level,
/// their returns, and the returns left alone because they named no script
/// thread (said when a job is dropped unrun).
static SEEN: AtomicU64 = AtomicU64::new(0);
static RETURNS: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
/// What the title's data says at an outermost return was logged.
static SAID_MARKS: AtomicBool = AtomicBool::new(false);
/// When the first job that never ran is due to be dropped (0: none); the
/// mods' tick is woken for it ([`overdue`]).
static DROP_AT: AtomicU64 = AtomicU64::new(0);

/// The most jobs that wait at once.
const MOST_JOBS: usize = 32;
/// A job no script thread ran in this long is dropped (its mod says so and
/// may be asked for again); one that ran keeps its own times.
pub const UNRUN_MS: u64 = 10_000;

/// A job and what the queue knows of it.
struct Entry {
    name: &'static str,
    job: Job,
    /// When it was posted.
    posted: u64,
    /// Whether it ran once at least.
    ran: bool,
}

/// The jobs that wait, in their order. Pure (no title, no clock): what
/// [`post`], [`waits`], the hook and [`look_after`] do with it is tested.
pub struct Queue {
    entries: Vec<Entry>,
}

impl Queue {
    pub const fn new() -> Self {
        Self { entries: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Adds a job posted at `now`.
    pub fn post(&mut self, name: &'static str, job: Job, now: u64) -> Result<(), &'static str> {
        if self.entries.len() >= MOST_JOBS {
            return Err("too many jobs wait already");
        }
        self.entries.push(Entry { name, job, posted: now, ran: false });
        Ok(())
    }

    /// Whether a job of this name waits.
    pub fn waits(&self, name: &str) -> bool {
        self.entries.iter().any(|e| e.name == name)
    }

    /// Drops the jobs that never ran and were posted [`UNRUN_MS`] or more
    /// before `now`; their names and how long they waited.
    pub fn expire(&mut self, now: u64) -> Vec<(&'static str, u64)> {
        let mut gone = Vec::new();
        self.entries.retain(|e| {
            let waited = now.saturating_sub(e.posted);
            let late = !e.ran && waited >= UNRUN_MS;
            if late {
                gone.push((e.name, waited));
            }
            !late
        });
        gone
    }

    /// Runs every job once: one that says it is over, or panics, is
    /// dropped (its name in the second list); the others wait on.
    pub fn run(&mut self, tick: &Tick) -> Vec<&'static str> {
        let mut failed = Vec::new();
        self.entries.retain_mut(|e| {
            e.ran = true;
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (e.job)(tick))) {
                Ok(over) => !over,
                Err(_) => {
                    failed.push(e.name);
                    false
                }
            }
        });
        failed
    }

    /// When the first job that never ran is due to be dropped.
    pub fn drop_at(&self) -> Option<u64> {
        self.entries.iter().filter(|e| !e.ran).map(|e| e.posted + UNRUN_MS).min()
    }

    /// The jobs of `other` after these.
    fn append(&mut self, other: &mut Queue) {
        self.entries.append(&mut other.entries);
    }
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether the jobs may run on script thread `thread` right after the
/// outermost `script_call` made on this thread returned: whenever it is one.
///
/// (df2ba58 also asked that the title's thread-local data not name the
/// thread as the script running, and ran nothing: the V1 run of 2026-12-13
/// saw 80 635 outermost returns in 20 s and every one named its own thread.
/// The title runs a thread's script with its interpreter, not through
/// `script_call`; the calls are made by commands of the script running,
/// on that same thread, to resume its continuations. `script_call` is made
/// for that: it pushes its cells over the thread's stack top (+0x90),
/// counts the nesting (+0x60) and puts the frame (+0x50), the stack top and
/// the thread-local data back. A call of ours right after one of the
/// title's returned is one more of the same kind, made where the title
/// made its own; ScriptHook VI's tick runs there too and asks nothing more.)
pub fn may_run_on(thread: usize) -> bool {
    thread > 0x10000
}

thread_local! {
    /// The calls of `script_call` on this thread whose return was taken:
    /// where the return address was, what it was, the script thread.
    static CALLS: std::cell::RefCell<Vec<(usize, u64, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// The jobs run on this thread now (calls they make are not taken).
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn now_ms() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// `LARP_MODS_SCRIPT=0`: no second executor (the mods that need it say so).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_MODS_SCRIPT").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no")))
}

/// Whether the jobs can run (the hook is placed).
pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

/// How many times the jobs ran so far.
pub fn runs() -> u64 {
    RUNS.load(Ordering::Relaxed)
}

/// Since the queue was last empty: the outermost `script_call`s seen, their
/// returns, and the returns left alone (for a run's result: what the
/// executor saw while its jobs waited).
pub fn counters() -> (u64, u64, u64) {
    (SEEN.load(Ordering::Relaxed), RETURNS.load(Ordering::Relaxed), BUSY.load(Ordering::Relaxed))
}

/// The places this executor uses, all where build 1.0.2.1 has them.
fn all_there(base: usize) -> Result<(), &'static str> {
    for site in [&SCRIPT_CALL, &PROGRAM_LINK, &PIN, &UNPIN, &HEAP_ENTER, &HEAP_LEAVE, &OWNER] {
        if !mods::there(base, site) {
            return Err(site.name);
        }
    }
    Ok(())
}

/// Hooks the title's `script_call` and program link, if they and the
/// functions the jobs call are build 1.0.2.1's; otherwise changes nothing.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize, tls_block: fn() -> usize) {
    if !enabled() {
        println!("mods           script executor: off (LARP_MODS_SCRIPT=0)");
        return;
    }
    if let Err(name) = all_there(base) {
        println!("mods           script executor: {name} is not where build 1.0.2.1 has it: none (becoming someone, making people: not done)");
        return;
    }
    let _ = TLS_BLOCK.set(tls_block);
    let after = match callhook::after_stub(returned) {
        Ok(a) => a,
        Err(e) => {
            println!("mods           script executor: no return stub ({e}): none");
            return;
        }
    };
    AFTER.store(after, Ordering::Release);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; whole pushes and a `sub rsp` naming no
    // address, compared again by `hook_entry`.
    if let Err(e) = unsafe { callhook::hook_entry(base + PROGRAM_LINK.rva, &PROGRAM_LINK_PROLOGUE, linked) } {
        println!("mods           script executor: the program link was not hooked ({e}): none");
        return;
    }
    // SAFETY: as above.
    if let Err(e) = unsafe { callhook::hook_entry(base + SCRIPT_CALL.rva, &SCRIPT_CALL_PROLOGUE, called) } {
        println!("mods           script executor: script_call was not hooked ({e}): none");
        return;
    }
    READY.store(true, Ordering::Release);
    println!(
        "mods           script executor: ready (jobs run after the outermost script_call of a script thread; title+{:#x}, LARP_MODS_SCRIPT=0 for none)",
        SCRIPT_CALL.rva
    );
}

/// Adds a job; it runs at the next return of a script.
pub fn post(name: &'static str, job: Job) -> Result<(), &'static str> {
    if !ready() {
        return Err("the script executor is not there (LARP_MODS_SCRIPT=0, or another build)");
    }
    let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    if jobs.is_empty() {
        SEEN.store(0, Ordering::Relaxed);
        RETURNS.store(0, Ordering::Relaxed);
        BUSY.store(0, Ordering::Relaxed);
    }
    jobs.post(name, job, now_ms())?;
    settle(&jobs);
    Ok(())
}

/// Whether a job of this name waits (one no script thread ran in
/// [`UNRUN_MS`] is dropped first: it never holds its mod up for good).
pub fn waits(name: &str) -> bool {
    if WAITING.load(Ordering::Relaxed) == 0 {
        return false;
    }
    look_after();
    JOBS.lock().unwrap_or_else(|e| e.into_inner()).waits(name)
}

/// What the hook and the mods' tick look at, after the queue changed.
fn settle(jobs: &Queue) {
    DROP_AT.store(jobs.drop_at().unwrap_or(0), Ordering::Relaxed);
    WAITING.store(jobs.len(), Ordering::Release);
}

/// Whether a job that never ran is due to be dropped (the mods' tick is
/// woken for it: a job that waits alone wakes nothing else).
pub fn overdue() -> bool {
    let at = DROP_AT.load(Ordering::Relaxed);
    at != 0 && now_ms() >= at
}

/// Drops the jobs no script thread ran in [`UNRUN_MS`], each said in the
/// log and to its mod. Called by the mods' own tick and by [`waits`].
pub fn look_after() {
    if WAITING.load(Ordering::Relaxed) == 0 {
        return;
    }
    let gone = {
        let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        let gone = jobs.expire(now_ms());
        settle(&jobs);
        gone
    };
    for (name, waited) in gone {
        println!(
            "mods           script executor: job {name} dropped, no script thread ran it in {} ms (script_call seen {} time(s) at the outermost while it waited, {} return(s), {} left alone: they named no script thread)",
            waited,
            SEEN.load(Ordering::Relaxed),
            RETURNS.load(Ordering::Relaxed),
            BUSY.load(Ordering::Relaxed)
        );
        mods::report(name, false, "the title's scripts did not run it in time; ask again");
    }
}

fn peek<const N: usize>(at: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    mods::here(at, &mut b[..N]).then(|| u64::from_le_bytes(b))
}

/// The title's thread-local block of the calling thread, if it has one.
fn tls() -> Option<usize> {
    let block = TLS_BLOCK.get()?();
    (block > 0x10000).then_some(block)
}

unsafe extern "C" fn linked(regs: *mut Regs) {
    // SAFETY: `callhook` saved the registers; rcx is the program.
    let program = unsafe { (*regs).rcx } as usize;
    if program < 0x10000 {
        return;
    }
    let mut list = PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
    if !list.contains(&program) && list.len() < MOST_PROGRAMS {
        list.push(program);
    }
}

/// The loaded program of name `name` (its layout's version checked).
fn program(name: u32) -> Option<usize> {
    let list = PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
    list.iter().rev().copied().find(|&p| {
        peek::<4>(p + PROGRAM_NAME) == Some(u64::from(name)) && peek::<2>(p + PROGRAM_VERSION) == Some(u64::from(VERSION))
    })
}

/// In front of every `script_call`, on the calling thread.
unsafe extern "C" fn called(regs: *mut Regs) {
    if WAITING.load(Ordering::Relaxed) == 0 && DEPTH.with(Cell::get) == 0 {
        return;
    }
    if INSIDE.with(Cell::get) {
        return;
    }
    // SAFETY: `callhook` saved the registers; `ret` lies on the stack.
    let regs = unsafe { &mut *regs };
    let thread = regs.rcx as usize;
    // (Every call is counted, as ScriptHook VI does: the title makes most of
    // them from inside a script it runs, a native resuming another script,
    // so "a script runs on this thread" says nothing of the outermost call.
    // 0.6.12 left alone every call made so and ran no job at all. Whether a
    // job may run on the thread is asked when its call returns.)
    if DEPTH.with(Cell::get) == 0 {
        SEEN.fetch_add(1, Ordering::Relaxed);
    }
    let slot = std::ptr::addr_of_mut!(regs.ret) as usize;
    CALLS.with(|c| c.borrow_mut().push((slot, regs.ret, thread)));
    DEPTH.with(|d| d.set(d.get() + 1));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

/// Where a `script_call` whose return was taken returns to.
unsafe extern "C" fn returned(_rax: u64, slot: *mut u64) {
    let at = slot as usize;
    let found = CALLS.with(|c| {
        let mut c = c.borrow_mut();
        // (Calls left by an unwinding lie deeper: lower on the stack.)
        while c.last().is_some_and(|&(s, _, _)| s < at) {
            c.pop();
        }
        match c.last() {
            Some(&(s, ret, thread)) if s == at => {
                c.pop();
                Some((ret, thread, c.len()))
            }
            _ => None,
        }
    });
    let Some((ret, thread, left)) = found else {
        println!("mods           script executor: a return that was not taken; the title cannot go on");
        std::process::abort();
    };
    // SAFETY: the stub's slot for the real return address.
    unsafe { *slot = ret };
    DEPTH.with(|d| d.set(left));
    if left == 0 && WAITING.load(Ordering::Relaxed) != 0 {
        RETURNS.fetch_add(1, Ordering::Relaxed);
        if !SAID_MARKS.swap(true, Ordering::Relaxed) {
            say_marks(thread);
        }
        if may_run_on(thread) {
            run_jobs(thread);
        } else {
            BUSY.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Said once, at the first outermost return while a job waits: what the
/// title's data says there (the thread, the script running in the
/// thread-local data, the thread's state and nesting count).
fn say_marks(thread: usize) {
    let running = tls().and_then(|b| peek::<8>(b + TLS_SCRIPT_THREAD));
    let readable = thread > 0x10000;
    let state = readable.then(|| peek::<1>(thread + THREAD_STATE)).flatten();
    let nesting = readable.then(|| peek::<4>(thread + THREAD_NESTING)).flatten();
    println!(
        "mods           script executor: at an outermost return: script thread {thread:#x}, the running one in the thread's data {}, its state {}, its nesting {} (jobs run here)",
        running.map_or("unreadable".into(), |r| format!("{r:#x}")),
        state.map_or("unreadable".into(), |s| s.to_string()),
        nesting.map_or("unreadable".into(), |n| n.to_string())
    );
}

/// The jobs, run on this thread (one thread at a time, at most every
/// [`GAP_MS`]).
fn run_jobs(thread: usize) {
    let now = now_ms();
    if now.saturating_sub(LAST_RUN.load(Ordering::Relaxed)) < GAP_MS || RUNNING_JOBS.swap(true, Ordering::Acquire) {
        return;
    }
    LAST_RUN.store(now, Ordering::Relaxed);
    INSIDE.with(|i| i.set(true));
    let tick = Tick { base: BASE.load(Ordering::Relaxed), thread, now };
    let mut jobs = std::mem::take(&mut *JOBS.lock().unwrap_or_else(|e| e.into_inner()));
    if RUNS.fetch_add(1, Ordering::Relaxed) == 0 {
        let script = tls().and_then(|b| peek::<8>(b + TLS_SCRIPT_THREAD)).unwrap_or(0);
        println!(
            "mods           script executor: first run, on script thread {thread:#x} (the running one in the thread's data: {script:#x}); {} job(s), after {} outermost script_call(s)",
            jobs.len(),
            SEEN.load(Ordering::Relaxed)
        );
    }
    for name in jobs.run(&tick) {
        println!("mods           script executor: job {name} failed; dropped");
        mods::report(name, false, "it failed in the title; dropped");
    }
    let mut all = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    jobs.append(&mut all);
    *all = jobs;
    settle(&all);
    drop(all);
    INSIDE.with(|i| i.set(false));
    RUNNING_JOBS.store(false, Ordering::Release);
}

/// Whether the script on this thread may own what it makes (and its id).
///
/// # Safety
/// On a [`Tick`]'s thread.
pub unsafe fn owner(base: usize) -> u32 {
    let mut id = 0u32;
    // SAFETY: the function writes the id it finds; build 1.0.2.1's (checked
    // at install).
    unsafe {
        let f: extern "system" fn(*mut u32) -> u8 = std::mem::transmute(base + OWNER.rva);
        f(&mut id);
    }
    id
}

/// `f` with the thread's script thread in the title's thread-local data
/// set to `thread` where none is (what the strong handles are registered
/// with); put back after.
unsafe fn with_script_thread<T>(thread: usize, f: impl FnOnce() -> T) -> T {
    let slot = tls().map(|b| b + TLS_SCRIPT_THREAD);
    let was = slot.and_then(|s| peek::<8>(s)).unwrap_or(1);
    let set = was == 0;
    if set && let Some(s) = slot {
        // SAFETY: the calling thread's own block.
        unsafe { (s as *mut u64).write(thread as u64) };
    }
    let r = f();
    if set && let Some(s) = slot {
        // SAFETY: as above.
        unsafe { (s as *mut u64).write(0) };
    }
    r
}

/// `f` under script heap `index` (the title's own enter and leave).
unsafe fn in_heap<T>(base: usize, index: u32, f: impl FnOnce() -> T) -> T {
    #[repr(C, align(16))]
    struct Saved([u32; 16]);
    let mut saved = Saved([0; 16]);
    // SAFETY: build 1.0.2.1's functions (checked at install); `saved` lives
    // over both calls.
    unsafe {
        let enter: extern "system" fn(*mut u32, u32) -> usize = std::mem::transmute(base + HEAP_ENTER.rva);
        let leave: extern "system" fn(*mut u32) -> i64 = std::mem::transmute(base + HEAP_LEAVE.rva);
        enter(saved.0.as_mut_ptr(), index);
        let r = f();
        leave(saved.0.as_mut_ptr());
        r
    }
}

/// A strong handle on a task, owned by the script of the thread it was made on.
#[repr(C, align(16))]
pub struct Holder([u32; 4]);

/// A making of a person under way: its task and the handle that holds it.
pub struct Making {
    pub task: usize,
    holder: Box<Holder>,
    held: bool,
}

/// Starts making a person (or an animal) of model `model` at `place`,
/// facing `heading` (radians): the title's own function of program
/// `native`, run on the tick's thread under heap 2, its task held.
/// `Ok(None)`: the script on this thread may not own it; try again at a
/// later tick.
///
/// # Safety
/// On a [`Tick`]'s thread, from a job.
pub unsafe fn start_person(tick: &Tick, model: u64, [x, y, z]: [f32; 3], heading: f32) -> Result<Option<Making>, &'static str> {
    let base = tick.base;
    // SAFETY: the caller's promise.
    if unsafe { owner(base) } == 0 {
        return Ok(None);
    }
    let native = program(NATIVE_PROGRAM).ok_or("the program native is not loaded yet")?;
    let code = peek::<8>(native + PROGRAM_CODE).filter(|&c| c > 0x10000).ok_or("program native has no code")? as usize;
    let mut first = [0u8; MAKE_PERSON_CODE.len()];
    if !mods::here(code + MAKE_PERSON as usize, &mut first) || first != MAKE_PERSON_CODE {
        return Err("program native's person-making function is not build 1.0.2.1's");
    }
    if peek::<1>(tick.thread + THREAD_STATE).is_none() {
        return Err("the script thread is not readable");
    }
    let mut args = [0u64; 13];
    args[0] = model;
    args[1] = u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32;
    args[2] = u64::from(z.to_bits());
    args[3] = u64::from(heading.to_bits());
    args[6] = 1;
    args[10] = 1;
    #[repr(C)]
    struct FnRef {
        offset: u32,
        pad: u32,
        program: usize,
    }
    let function = FnRef { offset: MAKE_PERSON, pad: 0, program: native };
    let mut ret = [0u64; 2];
    // SAFETY: the caller's promise; `script_call` takes these (its code read
    // in the dump: thread, function {offset, program}, count, cells, results,
    // count); the thread's state set to running as a call needs.
    // (The thread's state is put back after: the call leaves it at 2,
    // "returned", and a thread of the title's left so would stop.)
    let task = unsafe {
        in_heap(base, POOLED_HEAP, || {
            let state = (tick.thread + THREAD_STATE) as *mut u8;
            let was = state.read();
            state.write(RUNNING);
            let call: extern "system" fn(usize, *const FnRef, u32, *const u64, *mut u64, u32) -> i64 =
                std::mem::transmute(base + SCRIPT_CALL.rva);
            call(tick.thread, &function, args.len() as u32, args.as_ptr(), ret.as_mut_ptr(), 1);
            state.write(was);
        });
        ret[0] as usize
    };
    if task < 0x10000 {
        return Err("the title gave no task for the person");
    }
    let mut making = Making { task, holder: Box::new(Holder([0; 4])), held: false };
    // SAFETY: the caller's promise; build 1.0.2.1's pin (checked at
    // install), the holder boxed: it stays where it is until let go.
    unsafe {
        with_script_thread(tick.thread, || {
            let pin: extern "system" fn(*mut u32, u64) -> u8 = std::mem::transmute(base + PIN.rva);
            pin(making.holder.0.as_mut_ptr(), task as u64);
        });
    }
    making.held = making.holder.0[0] != 0;
    println!(
        "mods           script executor: a person of {model:#018x} asked for (task {task:#x}, held: {}, state {})",
        making.held,
        task_state(task).unwrap_or(0xFF)
    );
    Ok(Some(making))
}

/// A task's state (5: over).
pub fn task_state(task: usize) -> Option<u8> {
    peek::<8>(task + TASK_STATE).map(|w| (w >> 16) as u8)
}

impl Making {
    /// Whether the title is done with it, and the reference of what it made
    /// (two cells; none when it refused).
    pub fn made(&self) -> Option<Option<[u64; 2]>> {
        if task_state(self.task)? != TASK_OVER {
            return None;
        }
        let r = [peek::<8>(self.task + TASK_MADE)?, peek::<8>(self.task + TASK_MADE + 8)?];
        Some((r != [0, 0]).then_some(r))
    }

    /// Lets the task go (only once it is over: a task let go while it runs
    /// spoils the heap).
    ///
    /// # Safety
    /// On a [`Tick`]'s thread.
    pub unsafe fn let_go(mut self, tick: &Tick) {
        if !self.held {
            return;
        }
        self.held = false;
        // SAFETY: the caller's promise; build 1.0.2.1's unpin (checked at install).
        unsafe {
            with_script_thread(tick.thread, || {
                let unpin: extern "system" fn(*mut u32) -> i64 = std::mem::transmute(tick.base + UNPIN.rva);
                unpin(self.holder.0.as_mut_ptr());
            });
        }
    }

    /// Keeps the handle for good (a task that never ended is not let go).
    pub fn keep(self) {
        std::mem::forget(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prologues_are_whole_instructions_of_the_dump() {
        // (The dump's bytes, as `integ\mods-1213\ferramentas\sites_script.py` printed them.)
        assert_eq!(SCRIPT_CALL_PROLOGUE.len(), 14);
        assert_eq!(PROGRAM_LINK_PROLOGUE.len(), 7);
        assert_eq!(&SCRIPT_CALL_PROLOGUE[..2], &[0x41, 0x57]);
    }

    #[test]
    fn a_job_is_refused_before_the_hook() {
        assert!(post("test", Box::new(|_| true)).is_err());
    }

    fn tick(now: u64) -> Tick {
        Tick { base: 0, thread: 0x2_0000, now }
    }

    #[test]
    fn a_job_that_is_over_or_fails_lets_its_mod_go() {
        let mut q = Queue::new();
        q.post("become", Box::new(|_| true), 0).unwrap();
        // (A failing job says so to its mod and is over too.)
        q.post("spawn_ped", Box::new(|_| true), 0).unwrap();
        assert!(q.waits("become") && q.waits("spawn_ped"));
        assert!(q.run(&tick(5)).is_empty());
        assert!(!q.waits("become") && !q.waits("spawn_ped") && q.is_empty());
    }

    #[test]
    fn a_job_that_panics_is_dropped_and_named() {
        let mut q = Queue::new();
        q.post("become", Box::new(|_| panic!("in the title")), 0).unwrap();
        assert_eq!(q.run(&tick(1)), vec!["become"]);
        assert!(!q.waits("become"));
    }

    #[test]
    fn a_job_runs_again_until_it_is_over() {
        let mut q = Queue::new();
        let mut turns = 0;
        q.post(
            "become",
            Box::new(move |_| {
                turns += 1;
                turns == 3
            }),
            0,
        )
        .unwrap();
        q.run(&tick(1));
        q.run(&tick(2));
        assert!(q.waits("become"));
        q.run(&tick(3));
        assert!(!q.waits("become"));
    }

    #[test]
    fn a_job_no_script_ran_is_dropped_after_its_time() {
        let mut q = Queue::new();
        q.post("become", Box::new(|_| true), 1_000).unwrap();
        assert!(q.expire(1_000 + UNRUN_MS - 1).is_empty());
        assert!(q.waits("become"));
        assert_eq!(q.expire(1_000 + UNRUN_MS), vec![("become", UNRUN_MS)]);
        assert!(!q.waits("become"), "the mod may be asked for again");
    }

    #[test]
    fn a_job_that_ran_keeps_its_own_times() {
        let mut q = Queue::new();
        q.post("spawn_ped", Box::new(|_| false), 0).unwrap();
        q.run(&tick(1));
        assert!(q.expire(10 * UNRUN_MS).is_empty(), "a running making is never dropped under it");
        assert!(q.waits("spawn_ped"));
    }

    #[test]
    fn the_queue_takes_so_many_jobs() {
        let mut q = Queue::new();
        for _ in 0..MOST_JOBS {
            q.post("x", Box::new(|_| true), 0).unwrap();
        }
        assert!(q.post("x", Box::new(|_| true), 0).is_err());
        assert_eq!(q.len(), MOST_JOBS);
    }

    #[test]
    fn jobs_run_on_any_script_thread_its_outermost_call_named() {
        // (The V1 run: every outermost return was made inside a script of
        // its own thread; df2ba58 left them all alone and ran nothing.)
        assert!(may_run_on(0x2_0000));
        assert!(!may_run_on(0));
        assert!(!may_run_on(0x1_0000));
    }

    #[test]
    fn the_tick_is_woken_when_the_first_job_that_never_ran_is_due() {
        let mut q = Queue::new();
        assert_eq!(q.drop_at(), None);
        q.post("become", Box::new(|_| false), 1_000).unwrap();
        q.post("spawn_ped", Box::new(|_| false), 3_000).unwrap();
        assert_eq!(q.drop_at(), Some(1_000 + UNRUN_MS));
        let tick = Tick { base: 0, thread: 0x2_0000, now: 4_000 };
        assert!(q.run(&tick).is_empty());
        assert_eq!(q.drop_at(), None, "jobs that ran keep their own times");
        q.post("become", Box::new(|_| false), 5_000).unwrap();
        assert_eq!(q.drop_at(), Some(5_000 + UNRUN_MS));
        assert_eq!(q.expire(5_000 + UNRUN_MS), vec![("become", UNRUN_MS)]);
        assert_eq!(q.drop_at(), None);
    }

    #[test]
    fn a_task_reads_its_state_from_the_third_byte() {
        let task = [0u64, 0, 0x0005_0000, 0, 0, 0x11, 0x22];
        let at = task.as_ptr() as usize;
        assert_eq!(task_state(at), Some(5));
        let m = Making { task: at, holder: Box::new(Holder([0; 4])), held: false };
        assert_eq!(m.made(), Some(Some([0x11, 0x22])));
    }
}
