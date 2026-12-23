//! Which of the host's processors the title runs on.
//!
//! The console is uniform: eight cores of one kind with two hardware
//! threads each, seven of them the title's, which are the fourteen
//! processors its masks count. The title places its threads by those
//! numbers with `SetThreadGroupAffinity`, its only placement call (the five
//! recording threads share 8 to 12). On the console that only keeps groups
//! of threads apart; it says nothing about which of a host's cores are the
//! better ones, and a host has kinds: cores with a larger shared cache, or
//! cores of a faster class.
//!
//! `LARP_CORES` says what is done:
//! - `auto`, the default: what the processor is known to run the title best
//!   with (`larp_core::processor`, [`automatic`]). On an AMD processor of two
//!   core blocks where one has the larger cache and the title's fourteen
//!   threads (7950X3D, 9950X3D): as `fast`, on that block. On an Intel
//!   processor with low-power cores and fourteen threads without them (Core
//!   Ultra 100H): as `free`, with every thread of the process preferring the
//!   others (CPU sets, no affinity). Any other: as `free`. Also `free` where
//!   the process was started on processors of someone's choice.
//! - `fast`: the threads that run the title are bound to the
//!   host's better cores ([`better`]), with the layer's threads that do a
//!   frame's work beside them, and the title's masks are not passed on: the
//!   host's scheduler spreads those threads over those cores. Every other
//!   thread runs on all the processors the process was started with, so
//!   that compiles and writes do not take processors from the title's
//!   threads while the others idle: the layer's pipeline workers, its
//!   writers and watchers, the emulated console units (storage, XMA), and
//!   the host libraries' threads (the host D3D12's, the card driver's, the
//!   host's thread pool). The process itself is not bound: a thread's mask
//!   must lie inside its process's. A new thread starts with its process's
//!   mask, not its creator's (on Windows; Wine's server does the same), so
//!   each thread is bound by itself, before it runs anything of its own:
//!   - the title's main thread first thing (`spawn_main`'s start, [`title_thread`]);
//!   - every thread a title image creates: the title's `CreateThread` is
//!     this module's, which creates it suspended and binds it ([`CreateThread`]);
//!   - the layer's threads that run title code (the task queues' workers,
//!     delayed deliveries and completions, input callbacks, suspend
//!     routines) as each starts ([`title_thread`]);
//!   - the layer's frame threads as each starts (`larp_gpu::on_frame_thread`).
//!
//!   A mask a title image gives a thread with `SetThreadAffinityMask` (the
//!   video library's, for its own threads: one console processor) is not
//!   passed on either ([`SetThreadAffinityMask`]): it would take the thread
//!   off those cores, or put it on one processor of them. In `free` it is
//!   not passed on either, and in `title` it is translated like
//!   `SetThreadGroupAffinity`'s.
//!
//!   A thread the card driver starts from the host's own side under Proton
//!   is not a Windows thread: it takes its creator's mask (Linux), which is
//!   all of the process's processors unless a bound thread created it. A host
//!   whose cores are all alike to the process binds nothing.
//! - `title`: the process is not bound, and a mask of console processors is
//!   translated: each console processor is one host core, taken in the
//!   host's order, and the thread may run on every hardware thread of the
//!   cores its mask names. (The call as it was put the five recording
//!   threads on two cores and a half on Windows, which numbers a core's two
//!   hardware threads next to each other: the other hardware thread of a
//!   recording thread's core busy for 76 to 84% of its running time, kernel
//!   traces.) A host that cannot give each console processor
//!   a core of its own gets no placement.
//! - `free`: nothing is bound and no mask is passed on.
#![allow(non_snake_case)]
// Title code calls this through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

use larp_core::processor::{self, Best, Processor};

use crate::modules::files::host;
use crate::{HleModule, hle_export};

/// `GROUP_AFFINITY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

/// Processors the console gives a title, numbered from 0.
const CONSOLE_PROCESSORS: usize = 14;

/// Why the host has no core for each console processor.
#[derive(Clone, Copy)]
enum NoCores {
    /// The host would not describe its cores.
    NotTold,
    /// Its processors are in more than one group: a thread's mask names
    /// processors of one group only.
    Groups,
    /// It has this many cores of its fastest kind, fewer than the console
    /// has processors.
    Few(usize),
}

/// The host's cores of its fastest kind in the host's order, as the mask of
/// each core's processors: the first [`CONSOLE_PROCESSORS`] of them, one
/// for each console processor.
fn cores() -> &'static Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    static CORES: OnceLock<Result<[u64; CONSOLE_PROCESSORS], NoCores>> = OnceLock::new();
    CORES.get_or_init(|| {
        let cores = host_cores();
        match &cores {
            Ok(cores) => tracing::info!(
                "thread placement: a console processor is a host core; console processors 0 to {} are the host's \
                 processors {}",
                CONSOLE_PROCESSORS - 1,
                cores.iter().map(|&core| listed(core)).collect::<Vec<_>>().join(", ")
            ),
            Err(why) => tracing::info!(
                "thread placement: the host has no core for each of the console's {CONSOLE_PROCESSORS} processors \
                 ({}); the title's placement of its threads is not passed on",
                match why {
                    NoCores::NotTold => "it would not describe its cores".to_owned(),
                    NoCores::Groups => "its processors are in more than one group".to_owned(),
                    NoCores::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                }
            ),
        }
        cores
    })
}

/// `RelationProcessorCore`.
const CORE: u32 = 0;
/// `RelationCache`.
const CACHE: u32 = 2;

/// The host's description of itself by `relation`
/// (`GetLogicalProcessorInformationEx`): of each entry, its bytes.
fn described(relation: u32) -> Option<Vec<Vec<u8>>> {
    let describe = host!("kernel32.dll", "GetLogicalProcessorInformationEx": extern "system" fn(u32, *mut u8, *mut u32) -> i32);
    let mut len = 0u32;
    describe(relation, std::ptr::null_mut(), &mut len);
    // (In 8-byte words: the entries hold 8-byte masks.)
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || describe(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
        return None;
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = word(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if word(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

/// The `n` bytes of `bytes` at `at` as a number.
fn word(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
}

/// The host's cores: of each, its efficiency class and its processors.
fn classed_cores() -> Result<Vec<(u8, u64)>, NoCores> {
    /// A `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` of a core with one group:
    /// relationship and size, flags, efficiency class, 20 reserved bytes,
    /// the group count at 30, the group's mask at 32 and its number at 40.
    const ENTRY: usize = 48;
    let mut found = Vec::new();
    for entry in described(CORE).ok_or(NoCores::NotTold)? {
        if entry.len() < ENTRY {
            return Err(NoCores::NotTold);
        }
        if word(&entry, 30, 2) != 1 || word(&entry, 40, 2) != 0 {
            return Err(NoCores::Groups);
        }
        found.push((entry[9], word(&entry, 32, 8)));
    }
    Ok(found)
}

/// The processors under the largest L3 cache(s), restricted to the fastest core class.
///
/// On symmetric multi-CCD CPUs, equally sized L3 domains would otherwise be
/// unioned and disable `fast` placement. Pick the lowest-numbered domain only
/// when it can provide all console processors; otherwise preserve the union.
fn largest_cache_mask(caches: &[(u64, u64)], fast: u64) -> u64 {
    let largest = caches
        .iter()
        .filter(|(_, mask)| *mask & fast != 0)
        .map(|(size, _)| *size)
        .max();
    let Some(largest) = largest else {
        return 0;
    };
    let mut masks: Vec<u64> = caches
        .iter()
        .filter(|(size, mask)| *size == largest && *mask & fast != 0)
        .map(|(_, mask)| *mask & fast)
        .collect();
    masks.sort_unstable();
    masks.dedup();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() > 1
        && let Some(mask) = masks
            .iter()
            .copied()
            .find(|mask| mask.count_ones() >= CONSOLE_PROCESSORS as u32)
    {
        return mask;
    }
    masks.into_iter().fold(0, |all, mask| all | mask)
}

/// The host's better cores, as a mask of their processors: of its cores of
/// the fastest class, those under the largest third-level cache where cache
/// sizes differ, or one sufficiently large domain when equal-sized L3 caches
/// span multiple CCDs; otherwise all of that class. `None` where the host
/// does not describe its cores or has several processor groups.
fn better() -> Option<u64> {
    /// A cache's entry: its level at 8, its size at 12, its processors'
    /// mask at 40 and their group at 48.
    const ENTRY: usize = 56;
    let cores = classed_cores().ok()?;
    let fastest = cores.iter().map(|core| core.0).max()?;
    let fast = cores.iter().filter(|core| core.0 == fastest).fold(0, |all, core| all | core.1);
    // (size, the processors under it) of each third-level cache over them.
    let caches: Vec<(u64, u64)> = described(CACHE)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.len() >= ENTRY && entry[8] == 3 && word(entry, 48, 2) == 0)
        .map(|entry| (word(entry, 12, 4), word(entry, 40, 8)))
        .filter(|cache| cache.1 & fast != 0)
        .collect();
    let under = largest_cache_mask(&caches, fast);
    Some(if under & fast != 0 { under & fast } else { fast })
}

/// What `LARP_CORES` asks for (the module's text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Fast,
    Title,
    Free,
}

/// The mode, read when first asked ([`start`]).
fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = match by_hand() {
            Some(mode) => mode,
            None => match automatic() {
                Best::Block(_) => Mode::Fast,
                Best::Without(_) | Best::Free => Mode::Free,
            },
        };
        if mode == Mode::Free {
            tracing::info!("thread placement: LARP_CORES=free, or auto's choice; nothing is bound");
        }
        mode
    })
}

/// What `LARP_CORES` (`value`) names; `None` for `auto`: unset, empty, or
/// none of the words (with a warning).
fn asked(value: Option<&str>) -> Option<Mode> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("title") => Some(Mode::Title),
        Some("free") => Some(Mode::Free),
        Some("fast") => Some(Mode::Fast),
        None | Some("" | "auto") => None,
        Some(other) => {
            tracing::warn!("thread placement: LARP_CORES={other} is none of auto, fast, title and free; auto is used");
            None
        }
    }
}

/// The mode `LARP_CORES` names; `None` for `auto`. Unset is `auto` but on the
/// one processor whose defaults wait for a measure, where it is `fast`, as it
/// was: [`unset_on`].
fn by_hand() -> Option<Mode> {
    match std::env::var("LARP_CORES") {
        Ok(value) => asked(Some(&value)),
        Err(_) => unset_on(processor::this()),
    }
}

fn unset_on(processor: Option<&Processor>) -> Option<Mode> {
    processor.is_some_and(Processor::awaits_measure).then_some(Mode::Fast)
}

/// Where `auto` has the title on this processor. Chosen and logged once.
fn automatic() -> Best {
    static CHOICE: OnceLock<Best> = OnceLock::new();
    *CHOICE.get_or_init(|| {
        let outside = processor::chosen_outside();
        let choice = if larp_core::switch::pc_rules() { automatic_on(processor::this(), outside) } else { Best::Free };
        let does = match choice {
            Best::Block(on) => format!("the title's threads and the layer's frame threads on processors {} (the block with the larger cache)", listed(on)),
            Best::Without(on) => format!("every thread prefers processors {} (all but the low-power cores)", listed(on)),
            Best::Free => "nothing is placed".to_owned(),
        };
        tracing::info!(
            target: "larp_gpu::host",
            processors_chosen_before_the_start = outside,
            "thread placement (LARP_CORES=auto): {does}{}",
            if choice == Best::Free { "" } else { "; UNTESTED on such a processor" }
        );
        choice
    })
}

/// [`automatic`] on `processor` (`None`: not described), `outside` whether
/// someone chose the process's processors before it started.
fn automatic_on(processor: Option<&Processor>, outside: bool) -> Best {
    match processor {
        Some(processor) if !outside => processor.best(),
        _ => Best::Free,
    }
}

/// Reads the mode and, in [`Mode::Fast`], which processors threads are
/// bound to, and has the layer's frame threads bound as they start. Called
/// once, before any title code runs.
pub fn start() {
    match processor::this() {
        Some(processor) => tracing::info!(target: "larp_gpu::host", "processor: {}", processor.described()),
        None => tracing::info!(target: "larp_gpu::host", "processor: not described in one group; nothing is chosen by it"),
    }
    let bound = bound_to();
    if by_hand().is_none()
        && let Best::Without(on) = automatic()
    {
        let sets = processor::cpu_sets(on);
        let taken = !sets.is_empty() && processor::prefer_for_process(&sets);
        tracing::info!(target: "larp_gpu::host", sets = sets.len(), taken, "thread placement: the process's preferred processors");
    }
    if bound.is_some() {
        larp_gpu::on_frame_thread(frame_thread);
        #[cfg(feature = "diagnostics")]
        larp_gpu::on_report(report);
    }
}

/// The processors the title's threads and the layer's frame threads are
/// bound to (the module's text): in [`Mode::Fast`] the host's better cores
/// within the process's processors, where they are fewer than those;
/// otherwise none, and nothing is bound.
fn bound_to() -> Option<usize> {
    static BOUND: OnceLock<Option<usize>> = OnceLock::new();
    *BOUND.get_or_init(|| match mode() {
        Mode::Fast => match by_hand() {
            Some(_) => chosen(),
            // (`automatic` leaves a narrowed process alone: all of the block is allowed.)
            None => match automatic() {
                Best::Block(on) => usize::try_from(on).ok(),
                Best::Without(_) | Best::Free => None,
            },
        },
        Mode::Title | Mode::Free => None,
    })
}

fn chosen() -> Option<usize> {
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    if get(process, &mut allowed, &mut system) == 0 {
        tracing::warn!("thread placement: the host would not say the process's processors; nothing is bound");
        return None;
    }
    let Some(better) = better() else {
        tracing::info!("thread placement: the host does not describe its cores in one group; nothing is bound");
        return None;
    };
    // (Inside what the process was started with.)
    let wanted = better & allowed as u64;
    if wanted == 0 || wanted == allowed as u64 {
        tracing::info!(
            processors = listed(allowed as u64),
            "thread placement: the host's cores are all alike to the process; nothing is bound"
        );
        return None;
    }
    tracing::info!(
        bound = listed(wanted),
        free = listed(allowed as u64),
        "thread placement: the title's threads and the layer's frame threads are bound to the host's better cores \
         as each starts; every other thread (pipeline compiles, the layer's writers, storage and XMA, the host \
         libraries' threads) runs on all of the process's processors"
    );
    Some(wanted as usize)
}

/// The fast cores the frame's threads may run on, counted as cores (a
/// core's two hardware threads are one): [`bound_to`]'s where they are
/// bound, else the process's. `None` where the host does not describe its
/// cores or has several processor groups.
pub fn fast_cores() -> Option<usize> {
    let cores = classed_cores().ok()?;
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    if get(process, &mut allowed, &mut system) == 0 {
        return None;
    }
    Some(fast_cores_in(&cores, bound_to().unwrap_or(allowed) as u64))
}

/// Of `cores` (class, processors), how many have a processor in `mask` and
/// are of the fastest class among those that do.
fn fast_cores_in(cores: &[(u8, u64)], mask: u64) -> usize {
    let within = || cores.iter().filter(|core| core.1 & mask != 0);
    let fastest = within().map(|core| core.0).max();
    within().filter(|core| Some(core.0) == fastest).count()
}

thread_local! {
    /// The threads the title made on this thread, while [`threads_made`] asks.
    static MADE: RefCell<Option<Vec<u32>>> = const { RefCell::new(None) };
}

/// Runs `f` and says which threads a title image made on this thread
/// meanwhile ([`CreateThread`]), by their ids.
pub fn threads_made<R>(f: impl FnOnce() -> R) -> (R, Vec<u32>) {
    MADE.with(|made| *made.borrow_mut() = Some(Vec::new()));
    let result = f();
    (result, MADE.with(|made| made.borrow_mut().take()).unwrap_or_default())
}

/// Notes a thread just made for [`threads_made`].
fn note_made(thread: *mut c_void) {
    if thread.is_null() {
        return;
    }
    MADE.with(|made| {
        if let Some(made) = made.borrow_mut().as_mut() {
            // SAFETY: a thread's handle, just made.
            made.push(unsafe { windows_sys::Win32::System::Threading::GetThreadId(thread) });
        }
    });
}

/// Raises the thread `id` of this process to `THREAD_PRIORITY_HIGHEST` if it
/// is below it; whether it was raised. Never lowers one.
pub fn raise_to_highest(id: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetThreadPriority, OpenThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_QUERY_INFORMATION,
        THREAD_SET_INFORMATION,
    };
    // SAFETY: plain calls on a handle opened and closed here. A failed
    // `GetThreadPriority` gives `i32::MAX`, which is not below.
    unsafe {
        let thread = OpenThread(THREAD_QUERY_INFORMATION | THREAD_SET_INFORMATION, 0, id);
        if thread.is_null() {
            return false;
        }
        let raised =
            GetThreadPriority(thread) < THREAD_PRIORITY_HIGHEST && SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST) != 0;
        CloseHandle(thread);
        raised
    }
}

/// Whose a bound thread is.
#[derive(Clone, Copy)]
enum Side {
    Title,
    Layer,
}

/// Threads bound so far: the title's, the layer's frame threads; and binds
/// the host refused.
static BOUND_THREADS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Binds `thread` to [`bound_to`]'s processors, if any.
fn bind(thread: *mut c_void, side: Side) {
    let Some(mask) = bound_to() else { return };
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if set(thread, mask) == 0 {
        if BOUND_THREADS[2].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "thread placement: the host refused to bind a thread; it runs on all of the process's processors"
            );
        }
        return;
    }
    BOUND_THREADS[side as usize].fetch_add(1, Relaxed);
}

fn current_thread() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentThread": extern "system" fn() -> *mut c_void)()
}

/// Binds the calling thread, one that runs title code, where the title's
/// threads run (the module's text). Called first by such a thread.
pub fn title_thread() {
    bind(current_thread(), Side::Title);
}

/// [`title_thread`] for a thread of the layer's that does a frame's work
/// (`larp_gpu::on_frame_thread`).
fn frame_thread() {
    bind(current_thread(), Side::Layer);
}

/// The report's line, when threads were bound since the last one.
#[cfg(feature = "diagnostics")]
fn report() {
    static SAID: Mutex<[u64; 3]> = Mutex::new([0; 3]);
    let now: [u64; 3] = std::array::from_fn(|i| BOUND_THREADS[i].load(Relaxed));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if *said == now {
        return;
    }
    *said = now;
    tracing::debug!(
        "thread placement: bound to the better cores so far: {} title threads, {} of the layer's frame threads; \
         {} binds refused",
        now[0],
        now[1],
        now[2]
    );
}

/// `CREATE_SUSPENDED`.
const CREATE_SUSPENDED: u32 = 4;

/// A title image's new thread, bound where the title's threads run (the
/// module's text) before it runs: created suspended, bound, then let go
/// unless the title asked for it suspended.
pub extern "system" fn CreateThread(
    attributes: *const c_void,
    stack: usize,
    start: *const c_void,
    parameter: *mut c_void,
    flags: u32,
    id: *mut u32,
) -> *mut c_void {
    let create = host!("kernel32.dll", "CreateThread": extern "system" fn(*const c_void, usize, *const c_void, *mut c_void, u32, *mut u32) -> *mut c_void);
    if bound_to().is_none() {
        let thread = create(attributes, stack, start, parameter, flags, id);
        note_made(thread);
        return thread;
    }
    let thread = create(attributes, stack, start, parameter, flags | CREATE_SUSPENDED, id);
    if thread.is_null() {
        return thread;
    }
    note_made(thread);
    bind(thread, Side::Title);
    if flags & CREATE_SUSPENDED == 0 {
        host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
    }
    thread
}

/// What becomes of a mask a title image gives a thread with
/// `SetThreadAffinityMask`, by the mode: no processor goes to the host as
/// it is; in [`Mode::Title`] a mask is translated like
/// [`SetThreadGroupAffinity`]'s; in [`Mode::Fast`] and [`Mode::Free`] it is
/// not passed on.
fn place_affinity_mask(mode: Mode, mask: usize, place_title: impl FnOnce(u64) -> Placed) -> Placed {
    if mask == 0 {
        return Placed::AsItIs;
    }
    match mode {
        Mode::Title => place_title(mask as u64),
        Mode::Fast | Mode::Free => Placed::Dropped,
    }
}

/// Carries out `action` for `SetThreadAffinityMask(thread, mask)`: `set` is
/// the host's call, `current` the mask the thread already has, `note`
/// [`said`].
fn apply_affinity_mask(
    thread: *mut c_void,
    mask: usize,
    action: Placed,
    set: impl FnOnce(*mut c_void, usize) -> usize,
    current: impl FnOnce(*mut c_void) -> usize,
    note: impl FnOnce(u64, Option<u64>, bool),
) -> usize {
    match action {
        Placed::AsItIs => set(thread, mask),
        Placed::Host(host_mask) => {
            let previous = set(thread, host_mask as usize);
            note(mask as u64, Some(host_mask), previous != 0);
            previous
        }
        Placed::Dropped => {
            note(mask as u64, None, true);
            current(thread)
        }
    }
}

/// The mask `thread` runs on, as `SetThreadAffinityMask` would have
/// answered had it changed it (`0` if `thread` is not a thread handle).
fn current_thread_mask(thread: *mut c_void) -> usize {
    let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
    let mut previous = GroupAffinity { mask: 0, group: 0, reserved: [0; 3] };
    if get(thread, &mut previous) == 0 { 0 } else { previous.mask }
}

/// A title image's mask for a thread (the video library's, for its own
/// threads: one console processor): in [`Mode::Fast`] and [`Mode::Free`]
/// not passed on (the module's text; the answer is the mask the thread
/// already has, which in [`Mode::Fast`] is the better cores for a bound
/// thread); in [`Mode::Title`] translated from console processors to host
/// cores like [`SetThreadGroupAffinity`]. The console's raw mask never
/// reaches the host: it would put the thread on one host processor.
pub extern "system" fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize {
    let action = place_affinity_mask(mode(), mask, placed);
    apply_affinity_mask(
        thread,
        mask,
        action,
        |thread, mask| {
            host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize)(
                thread, mask,
            )
        },
        current_thread_mask,
        said,
    )
}

fn host_cores() -> Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    // (efficiency class, the core's processors)
    let found = classed_cores()?;
    // On a host with two kinds of core, the faster kind (the higher class).
    let fastest = found.iter().map(|core| core.0).max().ok_or(NoCores::NotTold)?;
    let mut masks: Vec<u64> = found.iter().filter(|core| core.0 == fastest && core.1 != 0).map(|core| core.1).collect();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() < CONSOLE_PROCESSORS {
        return Err(NoCores::Few(masks.len()));
    }
    Ok(std::array::from_fn(|k| masks[k]))
}

/// The processors of `mask` as text: "8-12", "0-7, 13".
fn listed(mask: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut n = 0;
    while n < 64 {
        if mask >> n & 1 == 0 {
            n += 1;
            continue;
        }
        let first = n;
        while n < 64 && mask >> n & 1 == 1 {
            n += 1;
        }
        out.push(if n - 1 == first { format!("{first}") } else { format!("{first}-{}", n - 1) });
    }
    out.join(", ")
}

/// What the layer does with a mask the title places a thread with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placed {
    /// A mask of console processors, in [`Mode::Title`]: these host processors.
    Host(u64),
    /// Not passed on: in [`Mode::Fast`] and [`Mode::Free`], or in
    /// [`Mode::Title`] on a host with no core for each console processor.
    Dropped,
    /// To the host as it is: no processor, or in [`Mode::Title`] a mask
    /// naming one past the console's (the title's mask of "all", which it
    /// makes from the host's own count).
    AsItIs,
}

fn placed(mask: u64) -> Placed {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return Placed::AsItIs;
    }
    match cores() {
        Ok(cores) => Placed::Host(
            (0..CONSOLE_PROCESSORS).filter(|k| mask >> k & 1 == 1).fold(0, |host, k| host | cores[k]),
        ),
        Err(_) => Placed::Dropped,
    }
}

/// Says each mask of console processors the title places threads with once,
/// with what became of it.
fn said(mask: u64, host: Option<u64>, done: bool) {
    static SAID: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&mask) {
        return;
    }
    said.push(mask);
    match host {
        Some(host) => tracing::debug!(
            console = listed(mask),
            host = listed(host),
            accepted = done,
            "thread placement: the title places a thread on console processors; it runs on the host's"
        ),
        None => tracing::debug!(console = listed(mask), "thread placement: the title places a thread on console processors; not passed on"),
    }
}

/// The title's placement of a thread: not passed on, or translated from the
/// console's processors to the host's, by the mode (the module's text).
pub extern "system" fn SetThreadGroupAffinity(
    thread: *mut c_void,
    affinity: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    if affinity.is_null() {
        return set(thread, affinity, previous);
    }
    // SAFETY: the title passes a `GROUP_AFFINITY`.
    let asked = unsafe { affinity.read_unaligned() };
    let placed = if mode() == Mode::Title { placed(asked.mask as u64) } else { Placed::Dropped };
    match placed {
        Placed::AsItIs => set(thread, affinity, previous),
        Placed::Host(mask) => {
            // (The group as the title has it: it reads the thread's own
            // first, and the cores are all of group 0.)
            let host = GroupAffinity { mask: mask as usize, ..asked };
            let done = set(thread, &host, previous);
            said(asked.mask as u64, Some(mask), done != 0);
            done
        }
        Placed::Dropped => {
            said(asked.mask as u64, None, true);
            if previous.is_null() {
                return 1;
            }
            // What the thread has, as the call would have told it.
            let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
            get(thread, previous)
        }
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "placement",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-processtopology-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![hle_export!(SetThreadGroupAffinity), hle_export!(SetThreadAffinityMask), hle_export!(CreateThread)],
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONSOLE_PROCESSORS, Mode, Placed, apply_affinity_mask, current_thread, current_thread_mask,
        fast_cores, fast_cores_in, largest_cache_mask, place_affinity_mask, placed, raise_to_highest, threads_made,
    };
    use std::ffi::c_void;

    #[test]
    fn symmetric_l3_domains_choose_one_console_sized_domain() {
        let first = 0xffff;
        let second = 0xffff_0000;
        assert_eq!(
            largest_cache_mask(&[(32, second), (32, first)], first | second),
            first
        );
    }

    #[test]
    fn symmetric_l3_domains_smaller_than_console_keep_the_union() {
        let first = 0x0fff;
        let second = 0x0fff_0000;
        assert_eq!(
            largest_cache_mask(&[(32, first), (32, second)], first | second),
            first | second
        );
    }

    #[test]
    fn symmetric_l3_tie_uses_the_exact_console_processor_threshold() {
        let fourteen = (1u64 << CONSOLE_PROCESSORS) - 1;
        let second_fourteen = fourteen << 16;
        assert_eq!(
            largest_cache_mask(
                &[(32, second_fourteen), (32, fourteen)],
                fourteen | second_fourteen
            ),
            fourteen
        );

        let thirteen = (1u64 << (CONSOLE_PROCESSORS - 1)) - 1;
        let second_thirteen = thirteen << 16;
        assert_eq!(
            largest_cache_mask(
                &[(32, second_thirteen), (32, thirteen)],
                thirteen | second_thirteen
            ),
            thirteen | second_thirteen
        );
    }

    #[test]
    fn unequal_l3_sizes_keep_the_largest_domain() {
        let first = 0xffff;
        let second = 0xffff_0000;
        assert_eq!(
            largest_cache_mask(&[(32, first), (96, second)], first | second),
            second
        );
    }

    #[test]
    fn a_single_largest_l3_domain_keeps_existing_selection() {
        let larger_cache = 0x0fff;
        let smaller_cache = 0xffff_0000;
        assert_eq!(
            largest_cache_mask(
                &[(96, larger_cache), (32, smaller_cache)],
                larger_cache | smaller_cache
            ),
            larger_cache
        );
    }

    #[test]
    fn selected_l3_mask_is_limited_to_the_fastest_class() {
        let first = 0xffff;
        let fastest = 0x00ff;
        assert_eq!(largest_cache_mask(&[(96, first)], fastest), fastest);
    }

    #[test]
    fn no_l3_cache_data_returns_an_empty_mask() {
        assert_eq!(largest_cache_mask(&[], u64::MAX), 0);
    }

    #[test]
    fn set_thread_affinity_mask_drops_console_masks_in_fast_and_free() {
        let slot_a = 0u8;
        let slot_b = 1u8;
        let thread_a = (&raw const slot_a).cast_mut().cast::<c_void>();
        let thread_b = (&raw const slot_b).cast_mut().cast::<c_void>();

        for mode in [Mode::Fast, Mode::Free] {
            for mask in [1 << 4, 0x1f00, 0xffff] {
                let action = place_affinity_mask(mode, mask, |_| unreachable!("only Title translates console masks"));
                assert_eq!(action, Placed::Dropped, "{mode:?} mask {mask:#x}");

                for (thread, live_mask) in [(thread_a, 0x303c03), (thread_b, 0x00ff_ffff)] {
                    let mut noted = None;
                    let returned = apply_affinity_mask(
                        thread,
                        mask,
                        action,
                        |_, _| panic!("must not pass mask through in {mode:?}"),
                        |t| {
                            assert_eq!(t, thread);
                            live_mask
                        },
                        |asked, host, done| noted = Some((asked, host, done)),
                    );
                    assert_eq!(returned, live_mask, "{mode:?} must return thread's live mask");
                    assert_eq!(noted, Some((mask as u64, None, true)));
                }
            }
        }
    }

    #[test]
    fn set_thread_affinity_mask_passes_zero_through_in_every_mode() {
        let slot = 0u8;
        let thread = (&raw const slot).cast_mut().cast::<c_void>();

        for mode in [Mode::Fast, Mode::Title, Mode::Free] {
            let action =
                place_affinity_mask(mode, 0, |_| unreachable!("mask == 0 must pass through without consulting cores"));
            assert_eq!(action, Placed::AsItIs, "{mode:?}");

            let mut forwarded = None;
            let returned = apply_affinity_mask(
                thread,
                0,
                action,
                |t, m| {
                    forwarded = Some((t, m));
                    0
                },
                |_| panic!("mask == 0 must not fall back to current_thread_mask"),
                |_, _, _| panic!("mask == 0 must not log via said"),
            );
            assert_eq!(forwarded, Some((thread, 0)), "{mode:?}");
            assert_eq!(returned, 0, "{mode:?}");
        }
    }

    #[test]
    fn set_thread_affinity_mask_translates_drops_or_passes_through_in_title_mode() {
        let slot = 0u8;
        let thread = (&raw const slot).cast_mut().cast::<c_void>();

        let translated = place_affinity_mask(Mode::Title, 1 << 2, |asked| {
            assert_eq!(asked, 1 << 2);
            Placed::Host(0x30)
        });
        assert_eq!(translated, Placed::Host(0x30));
        for (host_prev, expected_accepted) in [(0xffffusize, true), (0usize, false)] {
            let mut forwarded = None;
            let mut noted = None;
            let returned = apply_affinity_mask(
                thread,
                1 << 2,
                translated,
                |t, m| {
                    forwarded = Some((t, m));
                    host_prev
                },
                |_| panic!("Host translation must not query current_thread_mask"),
                |asked, host, done| noted = Some((asked, host, done)),
            );
            assert_eq!(forwarded, Some((thread, 0x30)));
            assert_eq!(noted, Some((1 << 2, Some(0x30), expected_accepted)));
            assert_eq!(returned, host_prev);
        }

        let dropped = place_affinity_mask(Mode::Title, 1 << 2, |_| Placed::Dropped);
        assert_eq!(dropped, Placed::Dropped);
        let mut noted = None;
        let returned = apply_affinity_mask(
            thread,
            1 << 2,
            dropped,
            |_, _| panic!("Dropped must not call host SetThreadAffinityMask"),
            |t| {
                assert_eq!(t, thread);
                0x0fff
            },
            |asked, host, done| noted = Some((asked, host, done)),
        );
        assert_eq!(noted, Some((1 << 2, None, true)));
        assert_eq!(returned, 0x0fff);

        let all_host = 1usize << CONSOLE_PROCESSORS;
        let as_it_is = place_affinity_mask(Mode::Title, all_host, placed);
        assert_eq!(as_it_is, Placed::AsItIs);
        let mut forwarded = None;
        let returned = apply_affinity_mask(
            thread,
            all_host,
            as_it_is,
            |t, m| {
                forwarded = Some((t, m));
                0xffff
            },
            |_| panic!("AsItIs must not query current_thread_mask"),
            |_, _, _| panic!("AsItIs must not log via said"),
        );
        assert_eq!(forwarded, Some((thread, all_host)));
        assert_eq!(returned, 0xffff);
    }

    #[test]
    fn current_thread_mask_reports_live_non_zero_affinity_and_rejects_null() {
        assert_ne!(current_thread_mask(current_thread()), 0);
        assert_eq!(current_thread_mask(std::ptr::null_mut()), 0);
    }

    #[test]
    fn fast_cores_are_cores_of_the_fastest_class_allowed() {
        // Six cores of two hardware threads each: six, not twelve.
        let six: Vec<(u8, u64)> = (0..6).map(|k| (0, 0b11 << (2 * k))).collect();
        assert_eq!(fast_cores_in(&six, u64::MAX), 6);
        // One hardware thread of each is still six cores; two cores are two.
        assert_eq!(fast_cores_in(&six, 0x555), 6);
        assert_eq!(fast_cores_in(&six, 0b1111), 2);
        // Eight fast cores of one thread among sixteen slow ones, spread
        // as an Intel Core Ultra 9 290HX numbers them.
        let fast = [0, 1, 10, 11, 12, 13, 22, 23];
        let mixed: Vec<(u8, u64)> = (0..24).map(|k| (u8::from(fast.contains(&k)), 1 << k)).collect();
        assert_eq!(fast_cores_in(&mixed, 0xFF_FFFF), 8);
        assert_eq!(fast_cores_in(&mixed, 0x3C03), 6);
        assert_eq!(fast_cores_in(&mixed, 0xC03), 4);
        // Only slow ones allowed: those are the fastest there are.
        assert_eq!(fast_cores_in(&mixed, 0b11_1100), 4);
        assert_eq!(fast_cores_in(&mixed, 0), 0);
    }

    #[test]
    fn this_hosts_fast_cores_are_no_more_than_its_processors() {
        if let Some(n) = fast_cores() {
            assert!(n >= 1 && n <= std::thread::available_parallelism().unwrap().get());
        }
    }

    extern "system" fn ends(_: *mut c_void) -> u32 {
        0
    }

    #[test]
    fn threads_made_names_those_of_this_thread_only_while_asked() {
        use windows_sys::Win32::Foundation::CloseHandle;
        let make = || {
            let mut id = 0u32;
            let thread = super::CreateThread(std::ptr::null(), 0, ends as *const c_void, std::ptr::null_mut(), 0, &mut id);
            assert!(!thread.is_null());
            unsafe { CloseHandle(thread) };
            id
        };
        make();
        let ((first, second), made) = threads_made(|| {
            std::thread::spawn(move || make()).join().unwrap();
            (make(), make())
        });
        assert_eq!(made, [first, second]);
        make();
        assert!(threads_made(|| ()).1.is_empty());
    }

    #[test]
    fn a_thread_is_raised_once_and_never_lowered() {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThreadId, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL,
        };
        std::thread::spawn(|| {
            let id = unsafe { GetCurrentThreadId() };
            assert!(raise_to_highest(id));
            assert_eq!(unsafe { GetThreadPriority(current_thread()) }, THREAD_PRIORITY_HIGHEST);
            assert!(!raise_to_highest(id));
            assert_ne!(unsafe { SetThreadPriority(current_thread(), THREAD_PRIORITY_TIME_CRITICAL) }, 0);
            assert!(!raise_to_highest(id));
            assert_eq!(unsafe { GetThreadPriority(current_thread()) }, THREAD_PRIORITY_TIME_CRITICAL);
        })
        .join()
        .unwrap();
    }
}

#[cfg(test)]
mod automatic_tests {
    use larp_core::processor::{Best, simulated};

    use super::{Mode, asked, automatic_on, unset_on};

    #[test]
    fn the_words_are_read_and_anything_else_is_auto() {
        assert_eq!(asked(Some("fast")), Some(Mode::Fast));
        assert_eq!(asked(Some(" FREE ")), Some(Mode::Free));
        assert_eq!(asked(Some("title")), Some(Mode::Title));
        for auto in [None, Some(""), Some("auto"), Some("better")] {
            assert_eq!(asked(auto), None, "{auto:?}");
        }
    }

    #[test]
    fn a_dual_block_x3d_is_placed_and_its_neighbours_and_the_owners_pc_are_not() {
        assert_eq!(automatic_on(Some(&simulated::ryzen_7950x3d()), false), Best::Block(0xFFFF));
        for free in [simulated::ryzen_7900x3d(), simulated::ryzen_9950x(), simulated::core_14900k(), simulated::owner()] {
            assert_eq!(automatic_on(Some(&free), false), Best::Free, "{}", free.name);
        }
        assert_eq!(automatic_on(None, false), Best::Free);
    }

    #[test]
    fn unset_is_auto_but_on_the_owners_pc_where_it_stays_as_it_was() {
        assert_eq!(unset_on(Some(&simulated::owner())), Some(Mode::Fast));
        assert_eq!(unset_on(Some(&simulated::ryzen_7950x3d())), None);
        assert_eq!(unset_on(Some(&simulated::core_14900k())), None);
        assert_eq!(unset_on(Some(&simulated::core_ultra_285k())), None);
        assert_eq!(unset_on(None), None);
    }

    #[test]
    fn processors_someone_chose_are_not_chosen_over() {
        for p in simulated::all() {
            assert_eq!(automatic_on(Some(&p), true), Best::Free, "{}", p.name);
        }
    }
}
