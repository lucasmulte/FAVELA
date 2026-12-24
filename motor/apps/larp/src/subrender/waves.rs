//! When the title's recording threads are woken for a wave of tasks, one
//! yield inside a task, and a clock of the tasks. All of it is off unless
//! asked for, and only for the build whose code was read (retail `1.0.2.1`,
//! by hash, and every place is compared byte for byte first).
//!
//! Port of skuza-oss/vodka v0.9.0 (GPL-3.0-or-later, skuzadev and
//! contributors), `apps/larp/src/subrender.rs`: the wakes held until the
//! empty entries are queued (0f7180a) and the skipped `Sleep(0)` (d16acab).
//! The clock of the tasks (`LARP_SUBRENDER_TIMES`) is ours.
//!
//! Not ported: their longest-first order (`LARP_SUBRENDER_LPT`). It moves
//! any long task whose phase names no unfinished dependency, and the title
//! has tasks that need an earlier one and do not say so: `+0x1258ae0` reads
//! what `+0xd3ac70` writes, with no semaphore between them.
//!
//! What the title does (`frame_run_render_phases`): the render thread goes
//! through the frame's phases, queues each one that may be recorded in
//! parallel in a ring of 128, wakes all recording threads with the first,
//! and at the first phase it must run itself, or at the end, closes the
//! wave: one empty entry for every thread it woke, then the wait for every
//! task. A recording thread takes the ring's first entry, whatever it is,
//! then waits for the task's dependency if it has one that is not done,
//! then records.
//!
//! - `LARP_SUBRENDER_DEFER_WAKE=1`: the threads are woken once the last
//!   empty entry is queued, not at the first task: they do not wake into
//!   the queue's lock while the render thread takes it once per entry.
//! - `LARP_SUBRENDER_SKIP_YIELD=1`: the one `Sleep(0)` a phase makes in the
//!   middle of its recording returns at once.
//! - `LARP_SUBRENDER_TIMES=1`: measures only. Every 512 frames, for the
//!   longest tasks: when they were taken, how long they waited for their
//!   dependency, how long they ran and how often one of them ended last.
//!   With `LARP_CPU_STAGES=1` also how much of the run was calls into our
//!   lists: what recording those calls later, elsewhere, could take away.
//!   On a processor with cores of two kinds a second line says how much of
//!   it, and of each recording thread's time, was on the performance ones.
//! - `LARP_THIN_TASKS`: the calls the tasks it names make into their lists
//!   are written down and made by threads of ours (`larp_gpu::list::thin`,
//!   which is told here what each recording thread runs, and by [`behind`]
//!   from when on). Ours.
//! - `LARP_RECORD_CORES`: the recording threads are kept on the performance
//!   cores (`larp_gpu::recordcores`, which is told here what each of them
//!   runs, and which thread queues it). The light's task starts where it
//!   would without the switch, until [`behind`] says that it may go faster.
//!   Ours.
//! - `LARP_FRAME_TIMELINE`: measures only. Each task is put on the
//!   timeline (`larp_gpu::timeline`): from when to when, on which thread,
//!   and when the thread took it. Ours.
//! - `LARP_RECORD_BEHIND=1`: a task waits, before it is begun, for the older
//!   ones that share data with it and that it is behind as a rule ([`behind`]).
//!   Ours.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use larp_game::mips::CallSite;

mod behind;

/// The build whose code is described here (`larp_game::hooks`).
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// `frame_run_render_phases` in it, the function the waves are in.
const RUN_PHASES: usize = 0x43C_38A0;

// The title's functions the calls below name.
const QUEUE_LOCK: usize = 0x4E9_B640;
const QUEUE_UNLOCK: usize = 0x4E9_B630;
const SET_EVENT: usize = 0x5930;
const WAIT_EVENT: usize = 0x17_84D0;
const RUN_TASK: usize = 0x43C_4370;

/// How many entries the ring of tasks holds, read and written under its lock.
const COUNT: usize = 0x9C3_BE50;
/// The threads woken for the wave in flight (the render thread's own word).
const WOKEN: usize = 0x9C3_D7DC;
const RING_LEN: usize = 128;

/// The render thread's lock for each empty entry: the first one of a wave
/// finds every task of it queued and, with the wakes held, no thread awake.
const SITE_CLOSE: CallSite = CallSite { rva: 0x43C_3B41, bytes: [0xE8, 0xFA, 0x7A, 0xAD, 0x00] };
/// `SetEvent` of a recording thread, at a wave's first task.
const SITE_WAKE: CallSite = CallSite { rva: 0x43C_407A, bytes: [0xE8, 0xB1, 0x18, 0xC4, 0xFB] };
/// The render thread's wait for a task, the first thing after the entries.
const SITE_WAIT: CallSite = CallSite { rva: 0x43C_3D58, bytes: [0xE8, 0x73, 0x47, 0xDB, 0xFB] };
/// A recording thread's lock right before it takes the ring's first entry.
const SITE_TAKE: CallSite = CallSite { rva: 0x43C_42AC, bytes: [0xE8, 0x8F, 0x73, 0xAD, 0x00] };
/// A recording thread's call that runs the task it took.
const SITE_RUN: CallSite = CallSite { rva: 0x43C_430F, bytes: [0xE8, 0x5C, 0x00, 0x00, 0x00] };

/// Title code that has to be as it was read, though it is not changed.
struct Code {
    what: &'static str,
    rva: usize,
    bytes: &'static [u8],
}

/// The take of an entry, up to the wait for its dependency:
/// `lock inc [semaphore]; jg wait`, so a count below 0 is one that is done.
const TAKE_CODE: [Code; 1] = [Code {
    what: "the take of an entry",
    rva: 0x43C_42DC,
    bytes: &[
        0xE8, 0x4F, 0x73, 0xAD, 0x00, 0x4D, 0x85, 0xF6, 0x74, 0x5C, 0x49, 0x8B, 0x06, 0x48, 0x8B, 0x30, 0x48, 0x85,
        0xF6, 0x74, 0x05, 0xF0, 0xFF, 0x06, 0x7F, 0x38,
    ],
}];

/// The loop of the empty entries, its two ways out and the wait they meet.
const CLOSE_CODE: [Code; 5] = [
    Code {
        what: "the entries' loop, its start",
        rva: 0x43C_3B24,
        bytes: &[
            0x83, 0x3D, 0xB1, 0x9C, 0x87, 0x05, 0x00, 0x48, 0xBF, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x0F, 0x84, 0x00, 0x02, 0x00, 0x00, 0x45, 0x31, 0xF6, 0x48, 0x89, 0xD9,
        ],
    },
    Code {
        what: "an empty entry's push",
        rva: 0x43C_3B46,
        bytes: &[
            0x8B, 0x05, 0x04, 0x83, 0x87, 0x05, 0x3D, 0x80, 0x00, 0x00, 0x00, 0x0F, 0x84, 0xAE, 0x00, 0x00, 0x00,
            0x8B, 0x05, 0xEB, 0x82, 0x87, 0x05, 0xFF, 0xC0, 0x89, 0x05, 0xE3, 0x82, 0x87, 0x05, 0x3D, 0x80, 0x00,
            0x00, 0x00, 0x0F, 0x84, 0x86, 0x00, 0x00, 0x00, 0x8B, 0x05, 0xD2, 0x82, 0x87, 0x05, 0x48, 0x8D, 0x0D,
            0xB3, 0x7E, 0x87, 0x05, 0x48, 0x98, 0x48, 0xC7, 0x04, 0xC1, 0x00, 0x00, 0x00, 0x00, 0x48, 0x89, 0xD9,
            0x8B, 0x05, 0xB8, 0x82, 0x87, 0x05, 0xFF, 0x05, 0xBA, 0x82, 0x87, 0x05, 0xE8, 0x95, 0x7A, 0xAD, 0x00,
        ],
    },
    Code {
        what: "the entries' loop, its end",
        rva: 0x43C_3BE1,
        bytes: &[
            0x41, 0xFF, 0xC6, 0x44, 0x3B, 0x35, 0xF1, 0x9B, 0x87, 0x05, 0x0F, 0x82, 0x4D, 0xFF, 0xFF, 0xFF, 0xE9,
            0x45, 0x01, 0x00, 0x00,
        ],
    },
    Code {
        what: "the wait for a wave's tasks",
        rva: 0x43C_3D3B,
        bytes: &[
            0x48, 0x89, 0xEF, 0x45, 0x89, 0xE4, 0x4C, 0x8D, 0x35, 0x40, 0x81, 0x87, 0x05, 0x4C, 0x89, 0xF1, 0x49,
            0x8D, 0x6E, 0xD8, 0xE8, 0xBC, 0x91, 0x1E, 0x01, 0x49, 0x8B, 0x4E, 0xF0,
        ],
    },
    Code {
        what: "the wait for an event",
        rva: WAIT_EVENT,
        bytes: &[0xBA, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0xFF, 0x25, 0x44, 0xB6, 0x61, 0x06],
    },
];

/// Where the `Sleep(0)` in the middle of a phase returns to (it is reached
/// through two tail jumps), and the code from the call to the sleep: a
/// phase's start, the claim of a flag, and `Sleep(0)` if it was free. The
/// claim is compared behind its load of the TLS array, which the loader
/// rewrites.
const YIELD_RETURN: usize = 0x98_6B03;
const YIELD_CODE: [Code; 3] = [
    Code {
        what: "the yielding phase's start",
        rva: 0x98_6AF0,
        bytes: &[
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xB9, 0x01, 0x00, 0x00, 0x00, 0xE8, 0x1D, 0x8F,
            0x79, 0xFF, 0x8B, 0x56, 0x08, 0x48, 0x89, 0xF1, 0x41, 0xB0, 0x01,
        ],
    },
    Code {
        what: "the claim of its flag",
        rva: 0x11_FA29,
        bytes: &[
            0x48, 0x8D, 0x15, 0xEC, 0xA6, 0x87, 0x09, 0x41, 0xB0, 0x01, 0x48, 0x8B, 0x00, 0x89, 0x88, 0xF0, 0x0F,
            0x00, 0x00, 0x89, 0xC9, 0x31, 0xC0, 0xF0, 0x44, 0x0F, 0xB0, 0x04, 0x11, 0x0F, 0x84, 0x44, 0x14, 0xE9,
            0x04, 0xC3,
        ],
    },
    Code { what: "its sleep", rva: 0x4FB_0E90, bytes: &[0x31, 0xC9, 0x48, 0xFF, 0x25, 0xFF, 0x2C, 0x7E, 0x01] },
];

/// The title's image, once the hooks are in.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// What was asked for and is in place.
static SKIP_YIELD: AtomicBool = AtomicBool::new(false);
static TIMES: AtomicBool = AtomicBool::new(false);
static THIN: AtomicBool = AtomicBool::new(false);
static CORES: AtomicBool = AtomicBool::new(false);
static KEPT: AtomicBool = AtomicBool::new(false);
static BEHIND: AtomicBool = AtomicBool::new(false);

/// Microseconds since the first call.
fn now_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

// ---------------------------------------------------------------------------
// The clock of the tasks.

/// A kind of task: a phase's number and its function, and the sums of its
/// runs since the last report.
struct Kind {
    /// Number << 32 | the function's offset; 0 is free.
    key: AtomicU64,
    runs: AtomicU64,
    taken_us: AtomicU64,
    waited_us: AtomicU64,
    ran_us: AtomicU64,
    lists_us: AtomicU64,
    /// Of the time its threads were looked at, that on performance cores.
    fast_ns: AtomicU64,
    seen_ns: AtomicU64,
    last: AtomicU64,
}

impl Kind {
    const fn new() -> Self {
        Self {
            key: AtomicU64::new(0),
            runs: AtomicU64::new(0),
            taken_us: AtomicU64::new(0),
            waited_us: AtomicU64::new(0),
            ran_us: AtomicU64::new(0),
            lists_us: AtomicU64::new(0),
            fast_ns: AtomicU64::new(0),
            seen_ns: AtomicU64::new(0),
            last: AtomicU64::new(0),
        }
    }
}

const KIND_BITS: u32 = 9;
const KINDS: usize = 1 << KIND_BITS;
static KIND: [Kind; KINDS] = [const { Kind::new() }; KINDS];

/// The place of `key` among `kinds`, taken for it if it has none yet. A few
/// neighbours are looked at; with all of them taken by others there is none,
/// and the task is not counted.
fn kind_at(kinds: &[Kind], key: u64) -> Option<usize> {
    if key == 0 {
        return None;
    }
    let first = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as usize;
    for k in 0..8 {
        let at = (first + k) % kinds.len();
        match kinds[at].key.load(Ordering::Acquire) {
            found if found == key => return Some(at),
            0 => match kinds[at].key.compare_exchange(0, key, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(at),
                Err(found) if found == key => return Some(at),
                Err(_) => {}
            },
            _ => {}
        }
    }
    None
}

/// A task's function and number, from the title's records: `task` points at
/// its phase, which is {semaphore, function, argument, a word, number}.
///
/// # Safety
/// `task` is 0 or a queued record of the title's.
unsafe fn phase_of(task: usize) -> Option<(usize, u32)> {
    if task == 0 {
        return None;
    }
    // SAFETY: by contract; the title's own thread reads the same words when
    // it takes the task.
    unsafe {
        let phase = (task as *const usize).read();
        if phase == 0 {
            return None;
        }
        Some((((phase + 8) as *const usize).read(), ((phase + 0x1C) as *const u32).read()))
    }
}

/// A task's key: its number, and its function's offset in the image.
///
/// # Safety
/// As [`phase_of`].
unsafe fn key_of(task: usize, base: usize) -> Option<u64> {
    // SAFETY: by contract.
    let (function, number) = unsafe { phase_of(task) }?;
    Some(u64::from(number) << 32 | u64::from(function.wrapping_sub(base) as u32))
}

/// Where the code of `function` is: most of the functions the title posts as
/// tasks are only a jump to it.
///
/// # Safety
/// `function` is code of the title's.
unsafe fn body_of(function: usize) -> usize {
    // SAFETY: by contract.
    let [first, to @ ..] = unsafe { (function as *const [u8; 5]).read_unaligned() };
    if first != 0xE9 {
        return function;
    }
    (function + 5).wrapping_add_signed(i32::from_le_bytes(to) as isize)
}

thread_local! {
    /// When this thread took its entry (with `LARP_SUBRENDER_TIMES`).
    static TOOK_AT: Cell<u64> = const { Cell::new(0) };
    /// The same on the timeline's clock (with `LARP_FRAME_TIMELINE`).
    static TAKEN: Cell<u64> = const { Cell::new(0) };
}

// ---------------------------------------------------------------------------
// The wakes.

/// Events the title asked to set, kept in order: the render thread's alone.
struct Wakes {
    events: [AtomicUsize; 16],
    len: AtomicUsize,
}

impl Wakes {
    const fn new() -> Self {
        Self { events: [const { AtomicUsize::new(0) }; 16], len: AtomicUsize::new(0) }
    }

    fn len(&self) -> usize {
        self.len.load(Ordering::Relaxed)
    }

    /// Keeps `event`; false if there is no room.
    fn keep(&self, event: usize) -> bool {
        let at = self.len();
        let Some(slot) = self.events.get(at) else { return false };
        slot.store(event, Ordering::Relaxed);
        self.len.store(at + 1, Ordering::Relaxed);
        true
    }

    /// Sets each kept event, once.
    fn make(&self, mut set: impl FnMut(usize)) {
        let n = self.len.swap(0, Ordering::Relaxed);
        for slot in &self.events[..n] {
            set(slot.load(Ordering::Relaxed));
        }
    }
}

static WAKES: Wakes = Wakes::new();
/// The kept wakes belong to a wave that is closed: the loop's later locks
/// leave them to the wait.
static CLOSED: AtomicBool = AtomicBool::new(false);
static HELD_WAVES: AtomicU64 = AtomicU64::new(0);
static NOT_HELD: AtomicU64 = AtomicU64::new(0);
/// When the first of the kept wakes was asked for (with
/// `LARP_SUBRENDER_TIMES`).
static HELD_SINCE: AtomicU64 = AtomicU64::new(0);
static HELD_US: AtomicU64 = AtomicU64::new(0);

/// Whether the wakes can wait for the last empty entry: one for each thread
/// the title counts as woken, and room in the ring for an entry for each of
/// them (nothing is taken meanwhile, so the loop never finds it full).
fn may_hold(wakes: usize, woken: usize, queued: usize) -> bool {
    wakes != 0 && wakes == woken && queued + woken <= RING_LEN
}

fn set_event(event: usize) -> usize {
    // SAFETY: the title's `SetEvent` wrapper, which the call this stands in
    // for names; the image is mapped for good.
    let set: extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + SET_EVENT) };
    set(event)
}

/// Makes the kept wakes.
fn wake() {
    if WAKES.len() == 0 {
        return;
    }
    if TIMES.load(Ordering::Relaxed) {
        HELD_US.fetch_add(now_us().saturating_sub(HELD_SINCE.load(Ordering::Relaxed)), Ordering::Relaxed);
    }
    WAKES.make(|event| {
        set_event(event);
    });
}

fn lock_queue(mutex: usize) -> usize {
    // SAFETY: the title's lock of its queue, which the calls this stands in
    // for name.
    let lock: extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + QUEUE_LOCK) };
    lock(mutex)
}

fn unlock_queue(mutex: usize) {
    // SAFETY: the title's unlock of its queue, which the take of an entry
    // calls (`TAKE_CODE`).
    let unlock: extern "system" fn(usize) =
        unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + QUEUE_UNLOCK) };
    unlock(mutex);
}

// ---------------------------------------------------------------------------
// The hooks: each stands in for the function its call named.

/// In place of `SetEvent(thread)` at a wave's first task: kept until the
/// wave is closed.
extern "system" fn on_wake(event: usize) -> usize {
    if CLOSED.swap(false, Ordering::Relaxed) {
        // A closed wave's, that no wait made: before this one's.
        wake();
    }
    if WAKES.len() == 0 && TIMES.load(Ordering::Relaxed) {
        HELD_SINCE.store(now_us(), Ordering::Relaxed);
    }
    if WAKES.keep(event) { 1 } else { set_event(event) }
}

/// In place of the render thread's lock for an empty entry.
extern "system" fn on_close(mutex: usize) -> usize {
    let result = lock_queue(mutex);
    let wakes = WAKES.len();
    if wakes == 0 || CLOSED.load(Ordering::Relaxed) {
        return result;
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: words of the title's image: the render thread's own, and one
    // written under the lock it holds.
    let word = |rva: usize| unsafe { ((base + rva) as *const u32).read_volatile() as usize };
    let (woken, queued) = (word(WOKEN), word(COUNT));
    if may_hold(wakes, woken, queued) {
        CLOSED.store(true, Ordering::Relaxed);
        HELD_WAVES.fetch_add(1, Ordering::Relaxed);
        return result;
    }
    let n = NOT_HELD.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!(
            target: "larp_gpu::host",
            wakes,
            woken,
            queued,
            waves = n,
            "recording threads: a wave's wakes not held to its end (LARP_SUBRENDER_DEFER_WAKE)"
        );
    }
    wake();
    result
}

/// In place of the render thread's wait for a task of the wave.
extern "system" fn on_wait(event: usize) -> usize {
    if CLOSED.swap(false, Ordering::Relaxed) {
        wake();
    }
    // SAFETY: the title's wait, compared before the hook went in.
    let wait: extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + WAIT_EVENT) };
    wait(event)
}

/// In place of a recording thread's lock before it takes an entry.
extern "system" fn on_take(mutex: usize) -> usize {
    let result = lock_queue(mutex);
    if TIMES.load(Ordering::Relaxed) {
        TOOK_AT.set(now_us());
    }
    if KEPT.load(Ordering::Relaxed) {
        TAKEN.set(larp_hle::timeline::begins());
    }
    result
}

/// In place of a recording thread's call that runs its task.
extern "system" fn on_run(task: usize, context: usize, async_context: usize) -> u64 {
    let base = BASE.load(Ordering::Relaxed);
    let kind = if TIMES.load(Ordering::Relaxed) {
        // SAFETY: the record this thread just took.
        unsafe { key_of(task, base) }.and_then(|key| kind_at(&KIND, key))
    } else {
        None
    };
    let keep = BEHIND.load(Ordering::Relaxed);
    // SAFETY: the record this thread just took.
    if keep && let Some((function, _)) = unsafe { phase_of(task) } {
        behind::keep(base, task, function.wrapping_sub(base));
    }
    let began = if kind.is_some() { now_us() } else { 0 };
    let lists = kind.and_then(|_| larp_hle::cpustages::list_calls());
    let kept = if KEPT.load(Ordering::Relaxed) { larp_hle::timeline::begins() } else { 0 };
    // SAFETY: as above. (Before the task runs: the record may be another's after it.)
    let key = if kept != 0 { unsafe { key_of(task, base) }.unwrap_or(0) } else { 0 };
    // SAFETY: the function the title's call names.
    let run: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(base + RUN_TASK) };
    let result = {
        let _task = SKIP_YIELD.load(Ordering::Relaxed).then(larp_hle::modules::waits::RecordingTask::enter);
        let _cores = cores_of(task, base);
        // (Dropped first, before the title sets the task's event, which the
        // render thread waits for to submit: the lists are made by then, or
        // with `LARP_THIN_LATE` waited for as they are submitted.)
        let _thin = thin_of(task, base);
        if kind.is_some() {
            larp_hle::recordcores::begin();
        }
        run(task, context, async_context)
    };
    larp_hle::timeline::until_now(larp_hle::timeline::What::Task, kept, key, TAKEN.get());
    if keep {
        behind::recorded_one();
    }
    if let Some(at) = kind {
        let ended = now_us();
        let kind = &KIND[at];
        let taken = TOOK_AT.get();
        let since_frame = taken.saturating_sub(FRAME_BEGAN.load(Ordering::Relaxed));
        kind.runs.fetch_add(1, Ordering::Relaxed);
        kind.taken_us.fetch_add(since_frame, Ordering::Relaxed);
        kind.waited_us.fetch_add(began.saturating_sub(taken), Ordering::Relaxed);
        let ran = ended.saturating_sub(began);
        kind.ran_us.fetch_add(ran, Ordering::Relaxed);
        if let (Some(from), Some(to)) = (lists, larp_hle::cpustages::list_calls()) {
            kind.lists_us.fetch_add(share(ran, from, to), Ordering::Relaxed);
        }
        if let Some(stretch) = larp_hle::recordcores::end() {
            kind.fast_ns.fetch_add(stretch.fast, Ordering::Relaxed);
            kind.seen_ns.fetch_add(stretch.all, Ordering::Relaxed);
        }
        // The later end wins; the kind's place is in the low bits.
        FRAME_LAST.fetch_max(ended << KIND_BITS | at as u64, Ordering::Relaxed);
    }
    result
}

/// The function of the task this thread is about to run, as the title posted
/// it, and where its code is: offsets in the image.
///
/// # Safety
/// As [`phase_of`].
unsafe fn code_of(task: usize, base: usize) -> Option<[u32; 2]> {
    // SAFETY: by contract; the function is the one the thread is about to
    // call.
    let (function, body) = unsafe {
        let (function, _) = phase_of(task)?;
        (function, body_of(function))
    };
    Some([function, body].map(|at| at.wrapping_sub(base) as u32))
}

/// With `LARP_THIN_TASKS`: the task this thread is about to run is told to
/// `larp_gpu::list::thin` until the guard is dropped.
fn thin_of(task: usize, base: usize) -> Option<larp_hle::thin::Task> {
    if !THIN.load(Ordering::Relaxed) {
        return None;
    }
    // SAFETY: the record this thread just took.
    let [posted, body] = unsafe { code_of(task, base) }?;
    larp_hle::thin::task(posted, body, || behind::gate(base, task, posted))
}

/// With `LARP_RECORD_CORES`: the task this thread is about to run is told to
/// `larp_gpu::recordcores` until the guard is dropped.
fn cores_of(task: usize, base: usize) -> Option<larp_hle::recordcores::Task> {
    if !CORES.load(Ordering::Relaxed) {
        return None;
    }
    // SAFETY: the record this thread just took.
    let [posted, body] = unsafe { code_of(task, base) }?;
    larp_hle::recordcores::task(body, || behind::gate(base, task, posted))
}

/// The part of `ran` that was calls into our lists, by two readings of
/// [`larp_hle::cpustages::list_calls`] around it: (ticks in calls, ticks).
fn share(ran: u64, from: (u64, u64), to: (u64, u64)) -> u64 {
    let calls = to.0.wrapping_sub(from.0);
    let all = to.1.wrapping_sub(from.1).max(1);
    (u128::from(ran) * u128::from(calls.min(all)) / u128::from(all)) as u64
}

// ---------------------------------------------------------------------------
// The frame, and the report.

static FRAME_BEGAN: AtomicU64 = AtomicU64::new(0);
static FRAME_LAST: AtomicU64 = AtomicU64::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static FRAMES_US: AtomicU64 = AtomicU64::new(0);
const REPORT_FRAMES: u64 = 512;

/// The render thread is about to go through a frame's phases.
pub(super) fn frame_begins() {
    if CORES.load(Ordering::Relaxed) {
        larp_hle::recordcores::feeds();
    }
    if TIMES.load(Ordering::Relaxed) {
        FRAME_LAST.store(0, Ordering::Relaxed);
        FRAME_BEGAN.store(now_us(), Ordering::Relaxed);
    }
}

/// It is through them.
pub(super) fn frame_ends() {
    // A wave always ends in a wait, so none is left. Were one, its threads
    // would sleep for good.
    CLOSED.store(false, Ordering::Relaxed);
    wake();
    if BEHIND.load(Ordering::Relaxed) {
        behind::frame();
    }
    if !TIMES.load(Ordering::Relaxed) {
        return;
    }
    let took = now_us().saturating_sub(FRAME_BEGAN.load(Ordering::Relaxed));
    FRAMES_US.fetch_add(took, Ordering::Relaxed);
    let last = FRAME_LAST.load(Ordering::Relaxed);
    if last != 0 {
        KIND[(last & (KINDS as u64 - 1)) as usize].last.fetch_add(1, Ordering::Relaxed);
    }
    if FRAMES.fetch_add(1, Ordering::Relaxed) + 1 == REPORT_FRAMES {
        FRAMES.store(0, Ordering::Relaxed);
        report(REPORT_FRAMES);
    }
}

/// One line for the frames since the last: the kinds that ran longest, with
/// their phase's number and function, in ms a run but for `n`, the runs a
/// frame, and `last`, the share of frames whose last task was one of them.
/// And one for the cores they ran on ([`on_fast`]).
fn report(frames: u64) {
    let take = |sum: &AtomicU64| sum.swap(0, Ordering::Relaxed);
    let rows = KIND.iter().filter(|kind| kind.runs.load(Ordering::Relaxed) != 0).map(|k| Row {
        key: k.key.load(Ordering::Relaxed),
        runs: take(&k.runs),
        taken_us: take(&k.taken_us),
        waited_us: take(&k.waited_us),
        ran_us: take(&k.ran_us),
        lists_us: take(&k.lists_us),
        fast_ns: take(&k.fast_ns),
        seen_ns: take(&k.seen_ns),
        last: take(&k.last),
    });
    let rows = longest(rows.collect());
    let text = table(&rows, frames);
    let per_frame = |sum: u64| sum as f64 / frames as f64;
    tracing::info!(
        target: "larp_gpu::host",
        "recording tasks (LARP_SUBRENDER_TIMES): frames={frames} phases_ms={:.2} wakes_kept_ms={:.3} waves_held={:.2} yields_skipped={}{text}",
        per_frame(take(&FRAMES_US)) / 1000.0,
        per_frame(take(&HELD_US)) / 1000.0,
        per_frame(take(&HELD_WAVES)),
        larp_hle::modules::waits::task_yields_skipped(),
    );
    if let Some(text) = on_fast(&rows, &larp_hle::recordcores::threads(), frames) {
        tracing::info!(target: "larp_gpu::host", "recording cores (LARP_SUBRENDER_TIMES): frames={frames}{text}");
    }
}

struct Row {
    key: u64,
    runs: u64,
    taken_us: u64,
    waited_us: u64,
    ran_us: u64,
    lists_us: u64,
    fast_ns: u64,
    seen_ns: u64,
    last: u64,
}

/// The twelve kinds that take longest a run, longest first: one long task
/// closes a frame, many short ones do not.
fn longest(mut rows: Vec<Row>) -> Vec<Row> {
    rows.sort_by_key(|row| std::cmp::Reverse(row.ran_us / row.runs.max(1)));
    rows.truncate(12);
    rows
}

fn table(rows: &[Row], frames: u64) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for row in rows {
        let ms = |us: u64| us as f64 / row.runs.max(1) as f64 / 1000.0;
        let _ = write!(
            text,
            " | {}:{:#x} n={:.2} taken={:.2} waited={:.2} ran={:.2} lists={:.2} last={:.0}%",
            row.key >> 32,
            row.key as u32,
            row.runs as f64 / frames as f64,
            ms(row.taken_us),
            ms(row.waited_us),
            ms(row.ran_us),
            ms(row.lists_us),
            row.last as f64 * 100.0 / frames as f64,
        );
    }
    text
}

/// How much of their time the kinds of `rows` ran on a performance core, then
/// each recording thread: its ms a frame in tasks and that share of them.
/// `None` where no thread was looked at.
fn on_fast(rows: &[Row], threads: &[(u64, u64)], frames: u64) -> Option<String> {
    use std::fmt::Write as _;
    if threads.is_empty() {
        return None;
    }
    let share = |fast: u64, all: u64| fast as f64 * 100.0 / all.max(1) as f64;
    let mut text = String::new();
    for row in rows {
        let _ = write!(text, " | {}:{:#x} fast={:.0}%", row.key >> 32, row.key as u32, share(row.fast_ns, row.seen_ns));
    }
    text.push_str(" | threads");
    for &(fast, all) in threads {
        let _ = write!(text, " {:.2}ms:{:.0}%", all as f64 / 1e6 / frames as f64, share(fast, all));
    }
    Some(text)
}

// ---------------------------------------------------------------------------
// Placing them.

/// Compares code that is not changed.
///
/// # Safety
/// The places are readable in the image at `base`.
unsafe fn as_read(base: usize, code: &[Code]) -> Result<(), String> {
    for c in code {
        // SAFETY: by contract.
        let there = unsafe { std::slice::from_raw_parts((base + c.rva) as *const u8, c.bytes.len()) };
        if there != c.bytes {
            return Err(format!("{} at title+{:#x} is other code", c.what, c.rva));
        }
    }
    Ok(())
}

/// Aims every call of `sites` at its function, or none: all are compared
/// first, and if one cannot be placed the ones before it are put back.
///
/// # Safety
/// The image of [`BUILD`] is mapped at `base` and no title code runs yet;
/// each function has the signature of the one its call names.
unsafe fn place(base: usize, sites: &[(CallSite, usize)]) -> Result<(), String> {
    // SAFETY: by contract.
    let now = |rva: usize| unsafe { ((base + rva) as *const [u8; 5]).read_unaligned() };
    for (site, _) in sites {
        if now(site.rva) != site.bytes {
            return Err(format!("the call at title+{:#x} is other code", site.rva));
        }
    }
    for (n, (site, hook)) in sites.iter().enumerate() {
        // SAFETY: by contract; compared above.
        if let Err(e) = unsafe { larp_loader::call_site(base + site.rva, &site.bytes, *hook) } {
            for (placed, _) in &sites[..n] {
                // SAFETY: the five bytes just written there.
                let undone = unsafe { larp_loader::patch(base + placed.rva, &now(placed.rva), &placed.bytes) };
                if let Err(undo) = undone {
                    // It stays and does what the title's call does: no
                    // switch is set.
                    tracing::error!(
                        target: "larp_gpu::host",
                        "recording threads: the call at title+{:#x} could not be put back: {undo}",
                        placed.rva
                    );
                }
            }
            return Err(format!("the call at title+{:#x} not replaced: {e}", site.rva));
        }
    }
    Ok(())
}

/// What the environment asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Asked {
    hold_wakes: bool,
    skip_yield: bool,
    times: bool,
    thin: bool,
    cores: bool,
    kept: bool,
    behind: bool,
}

impl Asked {
    fn read() -> Self {
        Self {
            hold_wakes: larp_core::switch::on("LARP_SUBRENDER_DEFER_WAKE"),
            skip_yield: larp_core::switch::on("LARP_SUBRENDER_SKIP_YIELD"),
            times: larp_core::switch::on("LARP_SUBRENDER_TIMES"),
            thin: larp_hle::thin::asked(),
            cores: larp_hle::recordcores::asked(super::BUILT + super::LIVE.get().map_or(0, |live| live.added.len())),
            kept: larp_hle::timeline::frames() != 0,
            behind: larp_core::switch::on("LARP_RECORD_BEHIND"),
        }
    }

    /// The calls it needs aimed at us.
    fn sites(self) -> Vec<(CallSite, usize)> {
        let mut sites = Vec::new();
        if self.skip_yield || self.times || self.thin || self.cores || self.behind || self.kept {
            sites.push((SITE_RUN, on_run as *const () as usize));
        }
        if self.times || self.kept {
            sites.push((SITE_TAKE, on_take as *const () as usize));
        }
        if self.hold_wakes {
            sites.push((SITE_CLOSE, on_close as *const () as usize));
            sites.push((SITE_WAKE, on_wake as *const () as usize));
            sites.push((SITE_WAIT, on_wait as *const () as usize));
        }
        sites
    }

    /// The code it relies on.
    fn code(self) -> Vec<&'static [Code]> {
        let mut code: Vec<&'static [Code]> = Vec::new();
        // (All of them read the record as the take does: `phase_of`.)
        if self.times || self.thin || self.cores || self.behind || self.kept {
            code.push(&TAKE_CODE);
        }
        // (`behind` reads the queue as this leaves it, and the records.)
        if self.hold_wakes || self.thin || self.cores {
            code.push(&CLOSE_CODE);
        }
        if self.thin || self.cores || self.behind {
            code.push(&behind::RECORD_CODE);
        }
        if self.skip_yield {
            code.push(&YIELD_CODE);
        }
        code
    }
}

/// Places what the environment asks for in the image at `base`, or nothing.
/// Called once the added recording threads are in, before the title runs.
pub(super) fn install(blake3_hex: &str, base: usize, run_phases: usize) {
    let asked = Asked::read();
    if asked == Asked::default() {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(BUILD) || run_phases != RUN_PHASES {
        tracing::warn!(
            target: "larp_gpu::host",
            "recording threads: their waves are known for build 1.0.2.1 only; left as the title has them"
        );
        return;
    }
    // Before the calls are aimed at us: a hook reads it.
    BASE.store(base, Ordering::Relaxed);
    // SAFETY: the image is that build's (its hash), mapped at `base`; no
    // title code runs yet; each hook has the signature of what it replaces.
    let placed = unsafe {
        asked
            .code()
            .into_iter()
            .try_for_each(|code| as_read(base, code))
            .and_then(|()| place(base, &asked.sites()))
    };
    if let Err(e) = placed {
        tracing::warn!(target: "larp_gpu::host", "recording threads: {e}; their waves are left as the title has them");
        return;
    }
    TIMES.store(asked.times, Ordering::Relaxed);
    KEPT.store(asked.kept, Ordering::Relaxed);
    if (asked.thin || asked.cores || asked.behind)
        && let Some(order) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.record_order)
    {
        behind::install(order);
    }
    THIN.store(asked.thin, Ordering::Relaxed);
    if asked.cores {
        larp_hle::recordcores::told();
        CORES.store(true, Ordering::Relaxed);
    }
    BEHIND.store(asked.behind, Ordering::Relaxed);
    if asked.skip_yield {
        larp_hle::modules::waits::skip_task_yield_at(YIELD_RETURN);
        SKIP_YIELD.store(true, Ordering::Relaxed);
    }
    tracing::info!(
        target: "larp_gpu::host",
        defer_wake = asked.hold_wakes,
        skip_yield = asked.skip_yield,
        times = asked.times,
        thin = asked.thin,
        cores = asked.cores,
        timeline = asked.kept,
        behind = asked.behind,
        "recording threads: their waves (LARP_SUBRENDER_DEFER_WAKE, LARP_SUBRENDER_SKIP_YIELD, LARP_SUBRENDER_TIMES, LARP_THIN_TASKS, \
         LARP_RECORD_CORES, LARP_FRAME_TIMELINE, LARP_RECORD_BEHIND)"
    );
    if asked.times {
        larp_hle::recordcores::watch();
        // (The measuring plans look for this line.)
        tracing::info!(
            target: "larp_gpu::host",
            "recording tasks: timed, a line every {REPORT_FRAMES} frames (LARP_SUBRENDER_TIMES=1, a measurement switch)"
        );
    }
}

#[cfg(test)]
mod tests;
