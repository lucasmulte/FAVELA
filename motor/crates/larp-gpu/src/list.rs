//! Command allocators and command lists.
//!
//! The title's inlined code writes packets into a list only while its put
//! pointer is below a limit, and calls the list's method otherwise. Our
//! lists keep the pointer and every limit at zero, so every command reaches
//! the table as a call.
//!
//! Each list records onto a host command list as its methods are called
//! (decision 0007); draw state lives in `crate::draw`. Methods not
//! written yet log once with their caller, so a run lists what to do next.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::mem::offset_of;

use crate::object::{
    self, ALLOCATOR, E_INVALIDARG, HRESULT, Iid, LIST, Object, S_OK, Table, This, guid,
};
use crate::queue::Written;
use crate::resource::PAGEABLE_IIDS;

const ALLOCATOR_IIDS: [Iid; 4] = [
    guid(
        0x6102dee4,
        0xaf59,
        0x4b09,
        [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

/// The list interfaces up to `ID3D12GraphicsCommandList6` (the table has
/// all their slots): those whose ids are the same as on PC, the console's
/// own List5 and List6 (the title asks for List6), then the
/// device child's.
const LIST_IIDS: [Iid; 10] = [
    guid(
        0x7116d91c,
        0xe7e4,
        0x47ce,
        [0xb8, 0xc6, 0xec, 0x81, 0x68, 0xf4, 0x37, 0xe5],
    ),
    guid(
        0x5b160d0f,
        0xac1b,
        0x4185,
        [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55],
    ),
    guid(
        0x553103fb,
        0x1fe7,
        0x4557,
        [0xbb, 0x38, 0x94, 0x6d, 0x7d, 0x0e, 0x7c, 0xa7],
    ),
    guid(
        0x38c3e585,
        0xff17,
        0x412c,
        [0x91, 0x50, 0x4f, 0xc6, 0xf9, 0xd7, 0x2a, 0x28],
    ),
    guid(
        0x6fda83a7,
        0xb84c,
        0x4e38,
        [0x9a, 0xc8, 0xc7, 0xbd, 0x22, 0x01, 0x6b, 0x3d],
    ),
    guid(
        0x8754318e,
        0xd3a9,
        0x4541,
        [0x98, 0xcf, 0x64, 0x5b, 0x50, 0xdc, 0x48, 0x74],
    ),
    guid(
        0x55050859,
        0x4024,
        0x474c,
        [0x98, 0xcf, 0x64, 0x5b, 0x51, 0xdc, 0x48, 0x74],
    ),
    guid(
        0xc3827890,
        0x4024,
        0x474c,
        [0x98, 0xcf, 0x64, 0x5b, 0x51, 0xdc, 0x48, 0x74],
    ),
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Allocator {
    object: Object,
    kind: u32,
}

/// The layout the title's inlined code reads.
#[repr(C)]
struct List {
    object: Object,
    kind: u32,
    /// The put pointer, then the plain, draw, API and unbiased API limits:
    /// all zero, so every inline check fails.
    put: [u64; 5],
    reserved: [u32; 64],
    /// State the inline code keeps for building packets; unused by us.
    graphics_root_headers: [u32; 128],
    compute_root_headers: [u32; 128],
    pipeline_shadow: [u32; 8],
    /// Newer titles' lists are larger: the title's state flush
    /// (title+0x32786) copies a pipeline's 32 bytes to +0x544..+0x564 and
    /// tests +0x548, so its layout runs past 0x560. Its size is unknown;
    /// this keeps our fields clear of whatever the title writes there.
    newer: [u32; 256],
    /// Ours, after the console layout: memory handed out by
    /// [`allocate_upload`], kept until the list is reset; the host list the
    /// calls record into (decision 0007), and the draw state the title set.
    /// D3D12 command lists are single-threaded during recording (and exclusively
    /// owned during `detach` / `tables_done`), so `UnsafeCell` avoids ~60k-120k
    /// SRWLock acquire/release pairs per frame.
    uploads: std::cell::UnsafeCell<Vec<Vec<u8>>>,
    host: Option<crate::host::HostList>,
    state: std::cell::UnsafeCell<crate::draw::State>,
    #[cfg(debug_assertions)]
    state_busy: std::sync::atomic::AtomicBool,
    /// The parts of the recording before `host`, in order, each closed: the
    /// list is cut at its waits for memory values ([`cut`]).
    earlier: Vec<Part>,
    /// The lists a thread of ours makes of the title's structure updates
    /// (`crate::rt::trail`), each with how many of `earlier` go before it:
    /// put among them as the list is submitted ([`settle`]).
    trails: Vec<(usize, std::sync::Arc<crate::rt::trail::Part>)>,
    /// The waits recorded before the first work of `host`: the queue stands
    /// at them before it runs `host`.
    gate: Vec<ValueWait>,
    /// A submission took the host side since the title last reset the
    /// list; then whether what it took did work besides the title's
    /// pipeline syncs (`crate::host::HostList::untouched`).
    taken: std::sync::atomic::AtomicBool,
    worked: std::sync::atomic::AtomicBool,
    /// The title's waits for earlier work (pipeline sync 0x420) recorded
    /// since its last reset ([`sync_wait`]).
    syncs: std::sync::atomic::AtomicU32,
    /// `LARP_THIN_TASKS`: how many times the list stands written down and is
    /// not made to the end yet ([`thin`]); 0 without it.
    noted: std::sync::atomic::AtomicU32,
}

// ilovetoscam, skuza-oss/vodka #1143 (v0.7.1 0585b408): a list dropped before its submission
// never reaches `crate::dlssfg::submitted`; its frame generation inputs go with it.
impl Drop for List {
    fn drop(&mut self) {
        crate::dlssfg::discard_recording(std::ptr::from_ref(self).cast());
    }
}

/// One part of a title list cut at its waits: the waits the queue stands
/// at, then the host list that runs once they are met.
struct Part {
    waits: Vec<ValueWait>,
    host: crate::host::HostList,
}
const _: () = assert!(offset_of!(List, put) == 0x18);
const _: () = assert!(offset_of!(List, pipeline_shadow) + 32 == 0x560);

/// Runs `f` with the host list and draw state of a title list, if there
/// is a host GPU.
pub(crate) fn with_state(this: This, f: impl FnOnce(&crate::host::HostList, &mut crate::draw::State)) {
    with_state_at(this, false, f);
}

/// [`with_state`] for a call that only sets state, which records no work:
/// a title wait held back on the host list stays held
/// (`LARP_WAIT_MERGE=1`, [`crate::barriers::merge`]).
pub(crate) fn with_state_quiet(this: This, f: impl FnOnce(&mut crate::draw::State)) {
    with_state_at(this, true, |_, state| f(state));
}

/// [`with_state`] for the title's compute dispatches: a title wait held
/// back is recorded first, as with [`with_state`], and counted as one a
/// compute dispatch met (`LARP_WAIT_MERGE=1` with `LARP_CARD_TIMES`: the
/// most a cut that proved dispatches apart could defer).
pub(crate) fn with_state_dispatch(this: This, f: impl FnOnce(&crate::host::HostList, &mut crate::draw::State)) {
    with_state_at(this, true, |list, state| {
        if crate::barriers::merge::active() {
            crate::barriers::merge::flush_before_dispatch(list);
        }
        f(list, state)
    });
}

/// [`with_state`] for the title's indirect executions. One of dispatches
/// (`dispatch`) says itself what becomes of the copies held of depth textures
/// into their twins, as a direct one does (`LARP_TWIN_HOLD=1`,
/// [`crate::twinhold`]): the title's waits alone are recorded here.
fn with_state_indirect(this: This, dispatch: bool, f: impl FnOnce(&crate::host::HostList, &mut crate::draw::State)) {
    if !dispatch || !crate::twinhold::on() {
        with_state(this, f);
        return;
    }
    with_state_at(this, true, |list, state| {
        crate::barriers::merge::flush_waits(list);
        f(list, state)
    });
}

fn with_state_at(this: This, quiet: bool, f: impl FnOnce(&crate::host::HostList, &mut crate::draw::State)) {
    let Some(list) = (if quiet { host_list_quiet(this) } else { host_list(this) }) else { return };
    #[cfg(feature = "diagnostics")]
    let started = std::time::Instant::now();
    // SAFETY: D3D12 command list recording is single-threaded per list.
    let raw = unsafe { &*this.cast::<List>() };
    #[cfg(debug_assertions)]
    {
        let was = raw.state_busy.swap(true, std::sync::atomic::Ordering::Acquire);
        debug_assert!(!was, "concurrent access to List::state during recording");
    }
    let state = unsafe { &mut *raw.state.get() };
    f(list, state);
    #[cfg(debug_assertions)]
    raw.state_busy.store(false, std::sync::atomic::Ordering::Release);
    #[cfg(feature = "diagnostics")]
    crate::copystat::recorded(started);
}

/// The submission of `lists` has run: each gives its descriptor tables'
/// slots back ([`crate::draw::State::tables_done`]). A list cut at waits
/// keeps them: its state goes with its last part.
pub(crate) fn tables_done(lists: &[This]) {
    for &this in lists {
        if this.is_null() {
            continue;
        }
        // SAFETY: the title passes our lists; submission has completed and the
        // title has not reset the list yet.
        let list = unsafe { &*this.cast::<List>() };
        if !waits_in(list) {
            unsafe { &mut *list.state.get() }.tables_done();
        }
    }
}

/// The host lists a title list was recorded into, as the addresses the
/// host knows them by: its earlier parts, then the one it records in.
#[cfg(feature = "diagnostics")]
pub(crate) fn host_parts(this: This) -> Vec<usize> {
    use windows::core::Interface;
    if this.is_null() {
        return Vec::new();
    }
    // SAFETY: the title passes one of our lists, closed: nothing records
    // into it.
    let list = unsafe { &*this.cast::<List>() };
    (list.earlier.iter().map(|p| &p.host).chain(list.host.as_ref()))
        .map(|h| h.list.as_raw() as usize)
        .collect()
}

/// The host list behind a title list, if there is a host GPU, for a call
/// that may record work into it: a title wait held back on it is recorded
/// first (`LARP_WAIT_MERGE=1`, [`crate::barriers::merge`]).
pub(crate) fn host_list<'a>(this: This) -> Option<&'a crate::host::HostList> {
    let list = host_list_quiet(this)?;
    if crate::barriers::merge::active() {
        crate::barriers::merge::flush(list);
    }
    Some(list)
}

/// [`host_list`] for the title's waits and calls that record no work: a
/// wait held back stays held.
pub(crate) fn host_list_quiet<'a>(this: This) -> Option<&'a crate::host::HostList> {
    if this.is_null() {
        return None;
    }
    // (What was only written down of the list is made first: `LARP_THIN_TASKS`.)
    thin::before(this);
    // SAFETY: the title passes one of our lists.
    unsafe { (*this.cast::<List>()).host.as_ref() }
}

/// All the host lists a closed title list was recorded into, in order: its
/// earlier parts (cut at its value writes and waits), then its current
/// one. For a submission that runs them at once, which takes only lists
/// without waits.
pub(crate) fn host_lists_of<'a>(this: This) -> Vec<&'a crate::host::HostList> {
    if this.is_null() {
        return Vec::new();
    }
    // SAFETY: the title passes one of our lists, closed: nothing records
    // into it.
    let list = unsafe { &*this.cast::<List>() };
    list.earlier.iter().map(|p| &p.host).chain(list.host.as_ref()).collect()
}

/// Runs `f` on the host list and draw state of the title's list `this`, if it is one of
/// ours (its function table is ours) and has a host list: for work of the layer's that a
/// hooked call of the title records in the middle of the list (`crate::rt`).
pub(crate) fn with_recording<R>(
    this: This,
    f: impl FnOnce(&crate::host::HostList, &mut crate::draw::State) -> R,
) -> Option<R> {
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): the layer's work ends a run of draws.
    crate::prepparts::broke(this, crate::prepparts::Why::Layer);
    with_recording_quiet(this, |host, state| {
        // The layer's work in the middle of the list goes after a title wait
        // held back (`LARP_WAIT_MERGE=1`).
        if crate::barriers::merge::active() {
            crate::barriers::merge::flush(host);
        }
        f(host, state)
    })
}

/// [`with_recording`] for what records no work: what is held back on the
/// host list stays held.
pub(crate) fn with_recording_quiet<R>(
    this: This,
    f: impl FnOnce(&crate::host::HostList, &mut crate::draw::State) -> R,
) -> Option<R> {
    if this.is_null() {
        return None;
    }
    // SAFETY: the title passes a command list, ours or not: an object whose first field is
    // its function table.
    let table = unsafe { this.cast::<*const ()>().read() };
    if table != LIST_FUNCTIONS.0.as_ptr().cast()
        && table != NEWER_LIST_FUNCTIONS.0.as_ptr().cast()
        && !thin::ours(table)
    {
        return None;
    }
    // (As in `host_list_quiet`.)
    thin::before(this);
    // SAFETY: one of our lists, by its table; single-threaded recording access.
    let list = unsafe { &*this.cast::<List>() };
    let host = list.host.as_ref()?;
    let state = unsafe { &mut *list.state.get() };
    Some(f(host, state))
}

/// The host side of a submitted list, taken from it: a queue that waits
/// for a fence runs it later, and the title may reset the list meanwhile.
/// With it go the upload memory and the dynamic descriptor slots its
/// commands name, kept until it has run.
pub(crate) struct Detached {
    host: crate::host::HostList,
    _uploads: Vec<Vec<u8>>,
    /// The recording's draw state; none with an earlier part of a list cut
    /// at waits (the state goes with the list's last part).
    _state: Option<crate::draw::State>,
}

impl Detached {
    pub(crate) fn host(&self) -> &crate::host::HostList {
        &self.host
    }
}

/// A host list that has run and waits to be used again, and the bytes of
/// upload memory it keeps.
struct Idle(crate::host::HostList, u64);

// SAFETY: D3D12 objects are free-threaded, and an idle list is touched by
// nobody until it is taken out again.
unsafe impl Send for Idle {}

/// Host lists that have run, given back (`crate::host::HostList::release`:
/// closed, holding no allocator): the host side of a list a queue held, or
/// of a part of a list cut at a wait, is taken from the title's list at its
/// submission, and the title's list needs another. Each was made new and
/// thrown away after its run: a hundred a frame in gameplay, each two
/// command allocators and two lists, and for four in ten a budget and an
/// argument buffer (one run: "104 host lists made 21.2 ms" a frame, and the
/// graphics kernel's time to free them).
static IDLE: std::sync::Mutex<[(Vec<Idle>, u64); 2]> = std::sync::Mutex::new([(Vec::new(), 0), (Vec::new(), 0)]);

/// Maps a title command-list kind to the host allocator kind (`DIRECT` or `COMPUTE`).
fn list_alloc_kind(kind: u32) -> usize {
    if crate::queues::for_kind(kind) == crate::queues::COMPUTE && crate::queues::compute_is_compute() {
        crate::allocators::COMPUTE
    } else {
        crate::allocators::DIRECT
    }
}

fn idle_bucket(alloc_kind: usize) -> usize {
    usize::from(alloc_kind == crate::allocators::COMPUTE)
}

/// The most host lists kept idle, and the most upload memory they may keep
/// between them (a list keeps no scratch chunks over a reset). The count is
/// above what a frame's flights hold at once, not a budget: a list dropped
/// here is made again at the next need, with its prelude's list and its
/// budget and argument buffers, and on Microsoft's runtime each
/// of those is an allocation of the graphics kernel's own, mapped into the
/// card's address space and unmapped again (one run, native Windows, at
/// 128: 45 host lists made a frame, 250 allocations a second, the card
/// running packets 8% of the time; under vkd3d-proton they are pieces of
/// larger allocations and 7 lists a frame were made).
const IDLE_MOST: (usize, u64) = (1024, 256 << 20);

/// Draw states of lists that have run, cleared (`State::clear`), for the
/// title's lists whose state goes with their submission ([`detach`]): a
/// state taken new there grew its vectors and maps again in every
/// recording. At most [`IDLE_MOST`]'s count of them.
static SPARE_STATES: std::sync::Mutex<Vec<crate::draw::State>> = std::sync::Mutex::new(Vec::new());

/// A cleared draw state ([`SPARE_STATES`]), or a new one.
fn spare_state() -> crate::draw::State {
    SPARE_STATES.lock().unwrap_or_else(|e| e.into_inner()).pop().unwrap_or_default()
}

/// A host list of `alloc_kind` that has run and was given back ([`IDLE`]), if one is kept.
fn idle_list(alloc_kind: usize) -> Option<crate::host::HostList> {
    let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
    let bucket = &mut idle[idle_bucket(alloc_kind)];
    let Idle(list, bytes) = bucket.0.pop()?;
    bucket.1 -= bytes;
    Some(list)
}

/// A host list of `alloc_kind` open for recording on one of this thread's allocators (for
/// the part after a cut): one that has run, or a new one.
pub(crate) fn fresh_list(alloc_kind: usize) -> Option<crate::host::HostList> {
    match idle_list(alloc_kind) {
        Some(list) => {
            list.open();
            Some(list)
        }
        None => crate::host::host().and_then(|h| {
            let mut list = h.new_list_of(alloc_kind).ok()?;
            list.mark_title();
            Some(list)
        }),
    }
}

/// A closed host list of `alloc_kind` on no allocator, for a title list whose host side a
/// submission takes: the title's next call on its list is a reset, which
/// opens it on the thread that records ([`reset`]). One that has run, or a
/// new one.
fn spare_list(alloc_kind: usize) -> Option<crate::host::HostList> {
    idle_list(alloc_kind).or_else(|| {
        crate::host::host().and_then(|h| {
            let mut list = h.new_closed_list_of(alloc_kind).ok()?;
            list.mark_title();
            Some(list)
        })
    })
}

/// The host sides of lists whose submission has run (submissions are
/// waited for; `ran` names the ones it ran, by their place in `lists`):
/// what they held is let go, as before, and the host lists are given back
/// (their allocators with them) and kept for [`fresh_list`] and
/// [`spare_list`].
pub(crate) fn recycle(lists: Vec<Detached>, ran: &[usize]) {
    if crate::perf_flags::opt_list_reuse() {
        let mut states = Vec::with_capacity(lists.len());
        let mut to_idle = Vec::with_capacity(lists.len());
        let mut projected = {
            let idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
            [idle[0].0.len(), idle[1].0.len()]
        };
        for (i, Detached { host, _uploads, _state }) in lists.into_iter().enumerate() {
            if let Some(mut state) = _state {
                state.clear();
                states.push(state);
            }
            drop(_uploads);
            if !ran.contains(&i) {
                #[cfg(feature = "diagnostics")]
                crate::copystat::add(crate::copystat::C::HostListsNotRun, 1);
                continue;
            }
            let bucket = idle_bucket(host.alloc_kind());
            if projected[bucket] >= IDLE_MOST.0 {
                #[cfg(feature = "diagnostics")]
                crate::copystat::add(crate::copystat::C::HostListsOver, 1);
                continue;
            }
            host.release();
            let bytes = host.scratch_kept();
            to_idle.push((bucket, host, bytes));
            projected[bucket] += 1;
        }
        if !states.is_empty() {
            let mut spare = SPARE_STATES.lock().unwrap_or_else(|e| e.into_inner());
            for state in states {
                if spare.len() < IDLE_MOST.0 {
                    spare.push(state);
                } else {
                    break;
                }
            }
        }
        if !to_idle.is_empty() {
            let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
            for (bucket, host, bytes) in to_idle {
                let slot = &mut idle[bucket];
                if slot.0.len() < IDLE_MOST.0 && slot.1 + bytes <= IDLE_MOST.1 {
                    slot.0.push(Idle(host, bytes));
                    slot.1 += bytes;
                } else {
                    #[cfg(feature = "diagnostics")]
                    crate::copystat::add(crate::copystat::C::HostListsOver, 1);
                }
            }
        }
        return;
    }
    for (i, Detached { host, _uploads, _state }) in lists.into_iter().enumerate() {
        // The descriptor slots and the upload memory its commands named
        // (the state cleared as dropping it did, and kept for another).
        if let Some(mut state) = _state {
            state.clear();
            let mut spare = SPARE_STATES.lock().unwrap_or_else(|e| e.into_inner());
            if spare.len() < IDLE_MOST.0 {
                spare.push(state);
            }
        }
        drop(_uploads);
        if !ran.contains(&i) {
            #[cfg(feature = "diagnostics")]
            crate::copystat::add(crate::copystat::C::HostListsNotRun, 1);
            continue;
        }
        let bucket_idx = idle_bucket(host.alloc_kind());
        if IDLE.lock().unwrap_or_else(|e| e.into_inner())[bucket_idx].0.len() >= IDLE_MOST.0 {
            #[cfg(feature = "diagnostics")]
            crate::copystat::add(crate::copystat::C::HostListsOver, 1);
            continue;
        }
        // As the title's reset does: what the list kept for its commands
        // goes; and its allocators' leases.
        host.release();
        let bytes = host.scratch_kept();
        let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
        let bucket = &mut idle[bucket_idx];
        if bucket.0.len() < IDLE_MOST.0 && bucket.1 + bytes <= IDLE_MOST.1 {
            bucket.0.push(Idle(host, bytes));
            bucket.1 += bytes;
        } else {
            #[cfg(feature = "diagnostics")]
            crate::copystat::add(crate::copystat::C::HostListsOver, 1);
        }
    }
}

/// A wait for a memory value recorded into list `this`: the list is cut
/// there (`crate::queue`). On the console the queue runs the
/// list up to the wait, stands there until the value is in memory, and
/// runs on; the list's bottom-of-pipe writes before the wait are done by
/// then, and other queues may be waiting for exactly those. So the
/// recording is cut here: the host list so far is closed and kept as a
/// part of its own ([`Part`]), the title's calls record into a new host
/// list from here on, and the wait stands before that one. A submission
/// then gives the queue the parts in order ([`detach_parts`]).
///
/// A wait before any work (the first call after a reset, or a wait right
/// after another) cuts nothing: it joins the waits before the current
/// host list. The title's structure updates held back are work: with
/// `LARP_RT_AHEAD` nothing else on the list shows them before they are
/// recorded, which the cut does.
///
/// The host list after a wait begins with no barrier: what another queue
/// wrote before the value, ordered on the console by the signal and the
/// wait alone, ran in an earlier `ExecuteCommandLists` call, whose
/// completion orders it (`crate::barriers`, the module header).
///
/// A bottom-of-pipe value write that a queue may wait for ends its host
/// list too ([`end_at_write`]), so that a waiter goes behind what was
/// recorded before the write and nothing after it.
fn cut(this: This, wait: ValueWait) {
    waited_at(&wait);
    if this.is_null() {
        return;
    }
    if list_join() {
        // SAFETY: the title passes one of our lists.
        let kind = unsafe { &*this.cast::<List>() }.kind;
        let (address, bytes) = wait.place();
        waiters_at(address as u64, bytes as u64, 1 << crate::queues::for_kind(kind));
    }
    // SAFETY: the title passes one of our lists; a list is recorded by one
    // thread at a time and is not submitted while it records.
    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return;
    };
    if current.untouched() && !crate::rt::hold::unrecorded(current) {
        list.gate.push(wait);
        return;
    }
    let Some(fresh) = fresh_list(list_alloc_kind(list.kind)) else {
        // shortcut: without a new host list the wait stands before the part
        // it was recorded in.
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!("command lists: no host list for the part after a wait; the wait moves to the part's start (said once)"));
        list.gate.push(wait);
        return;
    };
    // A title wait held back goes in this part, before its end
    // (`LARP_WAIT_MERGE=1`).
    if crate::barriers::merge::active() {
        crate::barriers::merge::flush(current);
    }
    // The title's queries open here go on in the next part.
    let open = crate::query::hand_over(current);
    current.close();
    static CUTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if CUTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
        tracing::debug!(parts = list.earlier.len() + 2, "command lists: a list is cut at a wait for a memory value");
    }
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::replace(&mut list.gate, vec![wait]);
        list.earlier.push(Part { waits, host: done });
    }
    // What the title set so far, on the new host list.
    if let Some(host) = list.host.as_ref() {
        crate::cardzones::origin(host, crate::cardzones::ORIGIN_WAIT);
        list.state.get_mut().replay(host);
        crate::query::take_over(host, open);
    }
}

/// List `this` is cut for `part`, the list a thread of ours makes of the
/// title's structure updates from here on (`crate::rt::trail`): the host
/// list so far ends (what it holds back recorded in it), `part` goes behind
/// it, and the title's calls record into a new one, which takes what the
/// title set so far, as at a wait ([`cut`]). False, and nothing done, where
/// there is no new host list.
pub(crate) fn cut_for_trail(this: This, part: std::sync::Arc<crate::rt::trail::Part>) -> bool {
    if this.is_null() {
        return false;
    }
    // SAFETY: the caller asked `with_recording_quiet`: one of our lists; a
    // list is recorded by one thread at a time and is not submitted while it
    // records.
    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return false;
    };
    let Some(fresh) = fresh_list(list_alloc_kind(list.kind)) else {
        return false;
    };
    if crate::barriers::merge::active() {
        crate::barriers::merge::flush(current);
    }
    let open = crate::query::hand_over(current);
    current.close();
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::take(&mut list.gate);
        list.earlier.push(Part { waits, host: done });
    }
    list.trails.push((list.earlier.len(), part));
    if let Some(host) = list.host.as_ref() {
        crate::cardzones::origin(host, crate::cardzones::ORIGIN_WAIT);
        list.state.get_mut().replay(host);
        crate::query::take_over(host, open);
    }
    true
}

/// `lists` are about to be submitted: the lists a thread of ours makes for
/// them are waited for and take their places among the parts.
pub(crate) fn settle(lists: &[This]) {
    for &this in lists {
        if this.is_null() {
            continue;
        }
        // SAFETY: one of our lists, closed and submitted by this thread:
        // nothing records into it.
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        if list.trails.is_empty() {
            continue;
        }
        let trails = std::mem::take(&mut list.trails)
            .into_iter()
            .map(|(at, part)| (at, crate::rt::trail::submitted(&part).map(|host| Part { waits: Vec::new(), host })))
            .collect();
        list.earlier = crate::rt::trail::woven(std::mem::take(&mut list.earlier), trails);
    }
}

/// `LARP_LIST_GUARDS` (default on; ported from larpcity/larp #6533): the
/// D3D12 list guards. `CopyResource` onto itself and `CopyTextureRegion`
/// onto the same subresource with an overlapping, empty or missing box are
/// skipped; `ClearDepthStencilView` with neither depth nor stencil is
/// skipped; `ResolveQueryData` needs an 8-byte aligned offset and an
/// overflow-checked range; `ExecuteIndirect` returns at a zero max count,
/// and its arguments (stride times max count, stride at least the record
/// and 4-byte aligned) and count word must lie inside their own buffers,
/// else it is dropped; an MSAA resolve goes as [`resolve_dispatch`] says
/// (larpcity/larp #6862). `0` restores the old unchecked paths, for A/B.
pub(crate) fn list_guards() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_LIST_GUARDS").is_none()
            || larp_core::switch::on("LARP_LIST_GUARDS");
        if !on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_LIST_GUARDS=0: D3D12 list guards off (self-copies, zero-flag depth clears, query resolve, indirect bounds and MSAA resolves unchecked)"
            );
        }
        on
    })
}

/// FAVELA (13/12, M7 of `integ/BOLHAS-PLACA-PLANO-1213.md`): whether a
/// bottom-of-pipe value write that a wait has named ([`end_at_write`]) is
/// left in its host list, uncut, where every wait seen for its words was on
/// the host queue the write's list runs on and no thread of the CPU was
/// seen waiting on them (`LARP_LIST_JOIN=1`; off unless set). Such a waiter
/// is behind the write by the queue's own order, so the write counts at
/// the end of its list's group instead of at its place, no later for that
/// waiter; and one that comes later from elsewhere only goes behind a later
/// fence value. In doubt (a word no wait was seen for on this queue alone)
/// the list is cut, as without the switch. Off: nothing is noted.
pub(crate) fn list_join() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_LIST_JOIN");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_LIST_JOIN=1: a value write waited for only by its own host queue does not cut its list"
            );
        }
        on
    })
}

/// A word's waiter that is a thread of the CPU ([`cpu_waits`]); host queue
/// `q` is bit `1 << q`.
const CPU_WAITER: u8 = 0x80;

/// With [`list_join`]: who was seen waiting for each 8-byte word
/// ([`waiters_at`]).
static WAITERS: std::sync::RwLock<Option<std::collections::HashMap<u64, u8>>> = std::sync::RwLock::new(None);

/// Since the last frame line, with [`list_join`]: value writes left uncut,
/// and those cut as before.
static JOINS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Adds `who` to the waiters of the words of `bytes` at `address` in
/// `words`; whether any changed.
fn note_waiters(words: &mut std::collections::HashMap<u64, u8>, address: u64, bytes: u64, who: u8) -> bool {
    let mut changed = false;
    for word in (address & !7..address + bytes.max(1)).step_by(8) {
        let w = words.entry(word).or_insert(0);
        changed |= *w & who != who;
        *w |= who;
    }
    changed
}

/// Whether a write of `bytes` at `address` on host queue `queue` may stay
/// in its list ([`list_join`]): every word of it has waiters, and they are
/// that queue alone.
fn join_write(words: &std::collections::HashMap<u64, u8>, address: u64, bytes: u64, queue: usize) -> bool {
    let only = 1u8 << queue;
    (address & !7..address + bytes.max(1)).step_by(8).all(|word| words.get(&word) == Some(&only))
}

/// With [`list_join`]: `who` waits for the words of `bytes` at `address`.
fn waiters_at(address: u64, bytes: u64, who: u8) {
    if address == 0 {
        return;
    }
    {
        let waiters = WAITERS.read().unwrap_or_else(|e| e.into_inner());
        if let Some(words) = waiters.as_ref()
            && (address & !7..address + bytes.max(1)).step_by(8).all(|word| words.get(&word).is_some_and(|w| w & who == who))
        {
            return;
        }
    }
    let mut waiters = WAITERS.write().unwrap_or_else(|e| e.into_inner());
    note_waiters(waiters.get_or_insert_with(Default::default), address, bytes, who);
}

/// A thread of the CPU blocks on the 8 bytes at `address` (the title's
/// fence wait, `crate::fence::wait_on_address`): with [`list_join`], a
/// write there always cuts its list.
pub(crate) fn cpu_waits(address: u64) {
    if list_join() {
        waiters_at(address, 8, CPU_WAITER);
    }
}

/// With [`list_join`], the frame line's: value writes per frame left in
/// their list and cut as before.
pub(crate) fn join_line(frames: f64) {
    let j = JOINS.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed));
    if !list_join() {
        return;
    }
    tracing::info!(
        target: "larp_gpu::host",
        "lists not cut at value writes (LARP_LIST_JOIN=1): {:.1} per frame (words waited for by the same queue only), {:.1} cut \
         as a precaution",
        j[0] as f64 / frames,
        j[1] as f64 / frames,
    );
}

/// The memory value waits have named, as the 8-byte words they read: a
/// bottom-of-pipe value write into one of them ends its host list
/// ([`end_at_write`]). The title waits for values in slots it keeps for
/// the purpose and writes them every frame (its cross-queue fences), so a
/// slot is named by the first frame's waits; a write into a slot no wait
/// has named yet counts when its flight has run, later than its place,
/// never earlier.
///
/// Porte de Androtim/MiniXS cb935e1 (PR #462), de gamingwithhomie/larp
/// PR #608, GPL-3.0-or-later: read under a `RwLock` (the recording threads
/// only read once the slots are named), the write lock only for a word not
/// named yet, and [`HAS_WAITED`] so that nothing is locked before any wait.
static WAITED: std::sync::RwLock<Option<std::collections::HashSet<u64>>> = std::sync::RwLock::new(None);

/// Whether [`WAITED`] has a word yet.
static HAS_WAITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Notes the memory `wait` reads ([`WAITED`]).
fn waited_at(wait: &ValueWait) {
    let (address, bytes) = wait.place();
    if address == 0 {
        return;
    }
    let start = address as u64 & !7;
    let end = address as u64 + bytes as u64;
    if HAS_WAITED.load(std::sync::atomic::Ordering::Acquire) {
        let waited = WAITED.read().unwrap_or_else(|e| e.into_inner());
        if let Some(words) = waited.as_ref()
            && (start..end).step_by(8).all(|word| words.contains(&word))
        {
            return;
        }
    }
    let mut waited = WAITED.write().unwrap_or_else(|e| e.into_inner());
    let words = waited.get_or_insert_with(Default::default);
    for word in (start..end).step_by(8) {
        words.insert(word);
    }
    HAS_WAITED.store(true, std::sync::atomic::Ordering::Release);
}

/// Whether a value wait has named any of the `bytes` at `address`
/// ([`WAITED`]).
fn waited(address: u64, bytes: usize) -> bool {
    if !HAS_WAITED.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let waited = WAITED.read().unwrap_or_else(|e| e.into_inner());
    let Some(words) = waited.as_ref() else {
        return false;
    };
    (address & !7..address + bytes as u64).step_by(8).any(|word| words.contains(&word))
}

/// A bottom-of-pipe value write into memory a value wait has named
/// ([`WAITED`]), recorded into list `this`: on the console it is made when
/// the work recorded before it in the queue has run, and a queue waiting
/// for it goes on from there, while the work recorded after it runs on.
/// So the host list so far takes the write as its last thing, is closed
/// and kept as a part of its own ([`Part`], with no wait before the part
/// after it), and the title's calls record into a new host list from here
/// on, which takes what the title set so far, as at a wait ([`cut`]). The
/// submission sends the lists in groups, a fence signal behind each list
/// that ends at such a write (`crate::host::Host::submit`), and a queue
/// waiting for the value goes behind that signal.
///
/// With nothing recorded since a part that ended at a write, and no wait
/// between, the write joins that part: nothing lies between the two
/// places. Without a new host list the write stays in the host list it was
/// recorded in and counts when that one has run (said once, counted).
fn end_at_write(this: This, address: u64, what: Written, bytes: usize) {
    use crate::queues::{WRITE_ENDED, WRITE_JOINED, WRITE_NO_LIST, write};
    // SAFETY: the title passes one of our lists; a list is recorded by one
    // thread at a time and is not submitted while it records.
    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return;
    };
    if list.gate.is_empty()
        && current.untouched()
        && let Some(last) = list.earlier.last()
        && last.host.ends_at_write()
    {
        defer_write_on(&last.host, address, what, bytes);
        write(WRITE_JOINED);
        return;
    }
    defer_write_on(current, address, what, bytes);
    // Waited for by this list's host queue alone: no cut ([`list_join`]).
    if list_join() {
        let queue = crate::queues::for_kind(list.kind);
        let join = {
            let waiters = WAITERS.read().unwrap_or_else(|e| e.into_inner());
            waiters.as_ref().is_some_and(|words| join_write(words, address, bytes as u64, queue))
        };
        JOINS[usize::from(!join)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if join {
            return;
        }
    }
    let Some(fresh) = fresh_list(list_alloc_kind(list.kind)) else {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "command lists: no host list for the part after a bottom-of-pipe write; it counts when its list has run \
                 (said once)"
            )
        });
        write(WRITE_NO_LIST);
        return;
    };
    // The title's queries open here go on in the next part.
    let open = crate::query::hand_over(current);
    current.end_at_write();
    current.close();
    static ENDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if ENDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
        tracing::debug!(
            parts = list.earlier.len() + 2,
            address = format_args!("{address:#x}"),
            "command lists: a host list ends at a bottom-of-pipe write a queue may wait for"
        );
    }
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::take(&mut list.gate);
        list.earlier.push(Part { waits, host: done });
    }
    // What the title set so far, on the new host list.
    if let Some(host) = list.host.as_ref() {
        crate::cardzones::origin(host, crate::cardzones::ORIGIN_WRITE);
        list.state.get_mut().replay(host);
        crate::query::take_over(host, open);
    }
    write(WRITE_ENDED);
}

/// Whether title list `list` recorded a wait for a memory value: then a
/// submission gives it to its queue part by part ([`detach_parts`]).
fn waits_in(list: &List) -> bool {
    !list.gate.is_empty() || list.earlier.iter().any(|p| !p.waits.is_empty())
}

/// Whether list `this` recorded a wait for a memory value (with waits cut
/// into lists).
pub(crate) fn cut_list(this: This) -> bool {
    if this.is_null() {
        return false;
    }
    // SAFETY: one of our lists, closed and submitted: nothing records
    // into it.
    waits_in(unsafe { &*this.cast::<List>() })
}

/// What a queue is given for submitted lists that were cut at their waits:
/// the waits it stands at, the host lists it runs once they are met, and
/// the order those run in.
pub(crate) type Parts = Vec<(Vec<ValueWait>, Vec<Detached>, Vec<usize>)>;

/// Takes the host sides of the submitted `lists`, part by part ([`cut`]),
/// and leaves each list a closed host list for its next reset, as
/// [`detach`] does. What comes back is in the order the queue runs it: a
/// new entry starts at every part that has waits; host lists without
/// waits join the entry before them. The list's upload memory and draw
/// state (its dynamic descriptor slots) go with its last part, which runs
/// last.
/// shortcut: a list the submission names a second time runs again only if
/// it has no wait and its host lists are in the entry being filled;
/// otherwise the second naming is dropped (logged once).
pub(crate) fn detach_parts(lists: &[This]) -> Parts {
    let mut parts: Parts = vec![(Vec::new(), Vec::new(), Vec::new())];
    // The lists taken: where its host lists are (entry, places), or none
    // for a list with a wait.
    let mut seen: Vec<(This, Option<(usize, Vec<usize>)>)> = Vec::new();
    for &this in lists {
        if this.is_null() {
            continue;
        }
        if let Some((_, at)) = seen.iter().find(|(t, _)| *t == this) {
            match at {
                Some((entry, places)) if entry + 1 == parts.len() => parts[*entry].2.extend_from_slice(places),
                _ => {
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| {
                        tracing::warn!(
                            "command lists: a list named twice by a submission that waits for memory values runs once \
                             (said once)"
                        )
                    });
                }
            }
            continue;
        }
        // SAFETY: one of our lists, closed and submitted: nothing records
        // into it until the title resets it.
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        let Some(fresh) = spare_list(list_alloc_kind(list.kind)) else {
            continue;
        };
        let Some(host) = list.host.replace(fresh) else {
            continue;
        };
        taking(list, list.earlier.first().map_or(&host, |part| &part.host));
        let earlier = std::mem::take(&mut list.earlier);
        let gate = std::mem::take(&mut list.gate);
        let uploads = std::mem::take(list.uploads.get_mut());
        let spare = spare_state();
        let state = std::mem::replace(list.state.get_mut(), spare);
        let single = gate.is_empty() && earlier.iter().all(|part| part.waits.is_empty());
        let mut pieces: Vec<(Vec<ValueWait>, Detached)> = earlier
            .into_iter()
            .map(|part| {
                (
                    part.waits,
                    Detached {
                        host: part.host,
                        _uploads: Vec::new(),
                        _state: None,
                    },
                )
            })
            .collect();
        pieces.push((
            gate,
            Detached {
                host,
                _uploads: uploads,
                _state: Some(state),
            },
        ));
        let mut places = Vec::new();
        for (waits, detached) in pieces {
            if !waits.is_empty() {
                parts.push((waits, Vec::new(), Vec::new()));
            }
            let entry = parts.len() - 1;
            let (_, taken, order) = &mut parts[entry];
            let place = taken.len();
            order.push(place);
            taken.push(detached);
            places.push(place);
        }
        seen.push((this, single.then(|| (parts.len() - 1, places))));
    }
    // (The first entry is empty if the first list begins with a wait.)
    parts.retain(|(_, taken, _)| !taken.is_empty());
    parts
}

/// A submission takes `host`, the first host list of title list `list`:
/// it is told what the title's list holds that the host lists do not show
/// ([`crate::host::Repeat`]). A list submitted again with no reset since
/// (the title's setup lists, recorded once) has a host side given back by
/// then, holding nothing (it is not run): what its first submission ran is
/// not run again, but its pipeline syncs are ([`crate::host::Host`]'s
/// submission).
fn taking(list: &List, host: &crate::host::HostList) {
    use std::sync::atomic::Ordering::Relaxed;
    let again = list.taken.swap(true, Relaxed);
    if !again {
        list.worked.store(!host.untouched(), Relaxed);
    }
    host.mark(crate::host::Repeat {
        syncs: list.syncs.load(Relaxed) > 0,
        again,
        worked: again && list.worked.load(Relaxed),
    });
}

/// Takes the host sides of submitted lists without waits for memory values
/// (each once, however often the submission names it) and leaves each list
/// a closed host list for its next reset ([`spare_list`]): what was taken,
/// and which of them run in what order. A list cut at its bottom-of-pipe
/// writes ([`end_at_write`]) gives its parts in order, its upload memory and
/// draw state going with the last.
pub(crate) fn detach(lists: &[This]) -> (Vec<Detached>, Vec<usize>) {
    let mut taken: Vec<Detached> = Vec::new();
    // The lists taken, with the places of their host lists in `taken`.
    let mut seen: Vec<(This, Vec<usize>)> = Vec::new();
    let mut order = Vec::new();
    for &this in lists {
        if this.is_null() {
            continue;
        }
        if let Some((_, places)) = seen.iter().find(|(t, _)| *t == this) {
            order.extend_from_slice(places);
            continue;
        }
        // SAFETY: one of our lists, closed and submitted: nothing records
        // into it until the title resets it.
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        let Some(fresh) = spare_list(list_alloc_kind(list.kind)) else {
            continue;
        };
        let Some(host) = list.host.replace(fresh) else {
            continue;
        };
        taking(list, list.earlier.first().map_or(&host, |part| &part.host));
        let earlier = std::mem::take(&mut list.earlier);
        let uploads = std::mem::take(list.uploads.get_mut());
        let spare = spare_state();
        let state = std::mem::replace(list.state.get_mut(), spare);
        let mut places = Vec::with_capacity(earlier.len() + 1);
        for part in earlier {
            places.push(taken.len());
            taken.push(Detached {
                host: part.host,
                _uploads: Vec::new(),
                _state: None,
            });
        }
        places.push(taken.len());
        taken.push(Detached {
            host,
            _uploads: uploads,
            _state: Some(state),
        });
        order.extend_from_slice(&places);
        seen.push((this, places));
    }
    (taken, order)
}

pub(crate) extern "system" fn create_allocator(
    _: This,
    kind: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let allocator = Box::new(Allocator {
        object: Object::new(&ALLOCATOR_FUNCTIONS),
        kind,
    });
    object::hand_out(ALLOCATOR, allocator, iid, &ALLOCATOR_IIDS, out)
}

/// Lists start open, as in D3D12.
pub(crate) extern "system" fn create_list(
    _: This,
    _nodes: u32,
    kind: u32,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    new_list(kind, allocator, pipeline, iid, out)
}

/// The console's list creation: type, flags, node mask and barrier batch
/// size in a description.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct ListDesc {
    kind: u32,
    flags: u32,
    nodes: u32,
    barrier_batch: u32,
}

pub(crate) extern "system" fn create_list_x(
    _: This,
    desc: *const ListDesc,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(?desc, "command lists: console command list made");
    new_list(desc.kind, allocator, pipeline, iid, out)
}

/// `pipeline` is the list's initial pipeline (null: none), bound until the
/// title sets another, as after a reset.
fn new_list(
    kind: u32,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    tracing::debug!(kind, "command lists: made");
    let list = Box::new(List {
        object: if thin::on() {
            Object::new(thin::functions(crate::device::newer()))
        } else if crate::device::newer() {
            Object::new(&NEWER_LIST_FUNCTIONS)
        } else {
            Object::new(&LIST_FUNCTIONS)
        },
        kind,
        put: [0; 5],
        reserved: [0; 64],
        graphics_root_headers: [0; 128],
        compute_root_headers: [0; 128],
        pipeline_shadow: [0; 8],
        newer: [0; 256],
        uploads: std::cell::UnsafeCell::new(Vec::new()),
        host: crate::host::host().and_then(|h| match h.new_list_of(list_alloc_kind(kind)) {
            Ok(mut list) => {
                list.mark_title();
                Some(list)
            }
            Err(e) => {
                tracing::warn!(error = %e, "command lists: no host command list");
                None
            }
        }),
        state: {
            let mut state = crate::draw::State::default();
            state.set_pipeline(pipeline);
            std::cell::UnsafeCell::new(state)
        },
        #[cfg(debug_assertions)]
        state_busy: std::sync::atomic::AtomicBool::new(false),
        earlier: Vec::new(),
        trails: Vec::new(),
        gate: Vec::new(),
        taken: std::sync::atomic::AtomicBool::new(false),
        worked: std::sync::atomic::AtomicBool::new(false),
        syncs: std::sync::atomic::AtomicU32::new(0),
        noted: std::sync::atomic::AtomicU32::new(0),
    });
    object::hand_out(LIST, list, iid, &LIST_IIDS, out)
}

extern "system" fn allocator_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &ALLOCATOR_IIDS).then_some(this);
    object::answer(ALLOCATOR, iid, found, out)
}
extern "system" fn allocator_release(this: This) -> u32 {
    object::release_boxed::<Allocator>(this)
}
/// Nothing is recorded, so there is nothing to free.
extern "system" fn allocator_reset(_: This) -> HRESULT {
    S_OK
}

extern "system" fn list_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(LIST, iid, object::is(iid, &LIST_IIDS).then_some(this), out)
}
extern "system" fn list_release(this: This) -> u32 {
    object::release_boxed::<List>(this)
}
extern "system" fn list_type(this: This) -> u32 {
    // SAFETY: `this` is one of our lists.
    unsafe { (*this.cast::<List>()).kind }
}
extern "system" fn close(this: This) -> HRESULT {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    let _zone = larp_tracy::zone!("list: close");
    if let Some(host) = host_list(this) {
        host.close();
    }
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): the list's census joins its thread's sums.
    crate::prepparts::closed(this);
    crate::timeline::closed(this as usize);
    S_OK
}
extern "system" fn reset(this: This, allocator: This, pipeline: This) -> HRESULT {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): the list's census joins its thread's sums.
    crate::prepparts::opened(this);
    crate::timeline::opened(this as usize);
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    resets(this);
    begin(this, pipeline);
    S_OK
}

/// The part of [`reset`] that is the calling thread's: one of the title's that records lists.
fn resets(this: This) {
    // (a recording thrown away: its frame generation inputs too, VODKA #1143)
    crate::dlssfg::discard_recording(this);
    larp_tracy::title_thread_name("title: records lists");
    recording_priority();
}

/// The part of [`reset`] that is the list's: it begins again, with `pipeline`.
fn begin(this: This, pipeline: This) {
    let _zone = larp_tracy::zone!("list: reset");
    // Every submission of the list has run (submissions are waited for).
    // SAFETY: the title passes one of our lists (single-threaded recording).
    unsafe { &mut *(*this.cast::<List>()).uploads.get() }.clear();
    // The parts of a recording that was cut and never submitted go with it
    // (a submission takes the parts it runs).
    {
        // SAFETY: the title passes one of our lists, and neither records
        // into it nor submits it during its reset.
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        list.earlier.clear();
        list.trails.clear();
        list.gate.clear();
        list.taken.store(false, std::sync::atomic::Ordering::Relaxed);
        list.worked.store(false, std::sync::atomic::Ordering::Relaxed);
        list.syncs.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    with_state(this, |host, state| {
        host.reset();
        crate::cardzones::origin(host, crate::cardzones::ORIGIN_RESET);
        crate::cardzones::own(host, crate::cardzones::START);
        state.reset(pipeline);
    });
}

/// The title's recording threads (`LARP_OPT_RECORD_PRIORITY`, opt-in): a
/// thread that resets one of the title's lists, below
/// `THREAD_PRIORITY_HIGHEST`, is raised to it for as long as the setting
/// asks, and put back to the priority it had when it no longer does.
///
/// Port of larpcity/larp#6004 by Yahiake (merge 79a3a467, a rebuild of
/// #3751), GPL-3.0. The title runs its job threads at `HIGHEST` and the
/// threads that record its lists at `NORMAL`; on a host with fewer cores
/// than the title keeps busy the scheduler lets any ready job thread go
/// first, and the long recording tasks at the end of a frame wait. Measured
/// upstream: -3.6 ms a frame on 8 cores and -6.1 ms on 6 cores (Ryzen 7
/// 3700X + RTX 3080), -3.6 ms on an i9-9900K + RTX 5070 Ti; nothing when
/// the card is the limit. Only the recording threads are touched: a thread
/// already at `HIGHEST` or above is left as it is, and nothing is ever
/// lowered below where it was.
///
/// `1` (or `on`) raises them for the run; `ab` switches the setting at
/// every frame-rate line of the log, which then says which way the frames
/// above it ran, for an A/B in one run (each thread follows at its next
/// list reset, so the segments are not perfectly clean).
fn recording_priority() {
    let mode = crate::perf_flags::opt_record_priority();
    if mode == 0 {
        return;
    }
    let want = record_priority_wanted(mode, RECORD_PRIORITY_PHASE.load(std::sync::atomic::Ordering::Relaxed));
    #[cfg(not(windows))]
    let _ = want;
    #[cfg(windows)]
    {
        use std::cell::Cell;
        use windows::Win32::System::Threading::{
            GetCurrentThread, GetCurrentThreadId, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY,
            THREAD_PRIORITY_HIGHEST,
        };
        /// Not looked at yet.
        const UNSEEN: i32 = i32::MIN;
        /// At `HIGHEST` or above already, or its priority unreadable: left
        /// as it is for the run.
        const LEFT: i32 = i32::MAX;
        thread_local! {
            /// `UNSEEN`, `LEFT`, or the priority the thread had when it was
            /// raised.
            static RAISED_FROM: Cell<i32> = const { Cell::new(UNSEEN) };
            /// Whether this thread was named in the log yet.
            static NAMED: Cell<bool> = const { Cell::new(false) };
        }
        RAISED_FROM.with(|from| {
            let was = from.get();
            if was == LEFT || (!want && was == UNSEEN) {
                return;
            }
            // SAFETY: the pseudo-handle of this thread.
            unsafe {
                let thread = GetCurrentThread();
                if want && was == UNSEEN {
                    // `THREAD_PRIORITY_ERROR_RETURN` is i32::MAX: left alone.
                    let now = GetThreadPriority(thread);
                    let raised = now < THREAD_PRIORITY_HIGHEST.0
                        && SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST).is_ok();
                    from.set(if raised { now } else { LEFT });
                    if !NAMED.with(|n| n.replace(true)) {
                        tracing::info!(
                            target: "larp_gpu::host",
                            thread = GetCurrentThreadId(),
                            priority = now,
                            "recording threads: a thread that records the title's lists {}",
                            if raised { "raised to HIGHEST" } else { "left as it is" },
                        );
                    }
                } else if !want && was != UNSEEN && SetThreadPriority(thread, THREAD_PRIORITY(was)).is_ok() {
                    from.set(UNSEEN);
                }
            }
        });
    }
}

/// `LARP_OPT_RECORD_PRIORITY=ab`: whether the recording threads run raised
/// until the next frame-rate line.
static RECORD_PRIORITY_PHASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Whether the recording threads are to run raised now, for a setting
/// `mode` ([`crate::perf_flags::opt_record_priority`]) at `ab` phase
/// `phase`. Pure, so the tests pass a phase instead of shared state.
fn record_priority_wanted(mode: u8, phase: bool) -> bool {
    match mode {
        0 => false,
        1 => true,
        _ => phase,
    }
}

#[cfg(test)]
mod record_priority_tests {
    use super::record_priority_wanted;

    #[test]
    fn unset_never_raises() {
        assert!(!record_priority_wanted(0, false));
        assert!(!record_priority_wanted(0, true));
    }

    #[test]
    fn on_always_raises() {
        assert!(record_priority_wanted(1, false));
        assert!(record_priority_wanted(1, true));
    }

    #[test]
    fn ab_follows_the_frame_rate_lines() {
        assert!(!record_priority_wanted(2, false));
        assert!(record_priority_wanted(2, true));
    }
}

/// At each frame-rate line of the log: with `LARP_OPT_RECORD_PRIORITY=ab`,
/// says how the recording threads ran over its frames and switches for the
/// next ones (each thread follows at its next list reset).
pub(crate) fn record_priority_line() {
    if crate::perf_flags::record_priority_if_read() != 2 {
        return;
    }
    let was = RECORD_PRIORITY_PHASE.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
    tracing::info!(
        target: "larp_gpu::host",
        "recording threads (LARP_OPT_RECORD_PRIORITY=ab): {} over the frames of the line above, {} from now",
        if was { "raised" } else { "as the title made them" },
        if was { "as the title made them" } else { "raised" },
    );
}

/// A resource barrier as titles pass it: type, flags, then a resource and
/// either a subresource and two states (transition) or a second resource
/// (aliasing). The same layout as the host's.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Barrier {
    kind: u32,
    flags: u32,
    first: This,
    second: u64,
    last: u64,
}

/// The barrier on host resources, or `None` if it names a resource the host
/// GPU does not have (buffers so far), or is a transition of a texture:
/// recorded here as the texture barrier it stands for
/// (`crate::barriers::title_transition`).
fn host_barrier(list: &crate::host::HostList, b: &Barrier) -> Option<Barrier> {
    use windows::core::Interface;
    // A title texture's host texture is named by enhanced barriers alone
    // (`crate::barriers`): a legacy barrier that names one names no
    // resource on the host, which is every resource. A texture of the
    // layer's own (an object at a loaded handle) is named as it is.
    let host = |r: This| -> Option<This> {
        let (copy, _) = crate::resource::host_side_ref(r)?;
        Some(if copy.rest().is_some() { copy.texture.as_raw().cast_const().cast() } else { std::ptr::null() })
    };
    match b.kind {
        0 => {
            // A split barrier's first half: its second half transitions.
            const BEGIN_ONLY: u32 = 1;
            if b.flags & BEGIN_ONLY != 0 {
                return None;
            }
            if crate::resource::host_side_ref(b.first).is_some() {
                let (subresource, before) = (b.second as u32, (b.second >> 32) as u32);
                crate::barriers::title_transition(list, b.first as usize, subresource, before, b.last as u32);
            }
            None
        }
        1 => Some(Barrier {
            first: if b.first.is_null() {
                b.first
            } else {
                host(b.first)?
            },
            second: if b.second == 0 {
                0
            } else {
                host(b.second as This)? as u64
            },
            ..*b
        }),
        2 => Some(Barrier {
            first: if b.first.is_null() {
                b.first
            } else {
                // A depth texture's unordered access is its colour twin's
                // (the host gives the depth texture none): the barrier is
                // on the texture shaders write, one of the layer's own.
                match crate::resource::twin_resource(b.first) {
                    Some(twin) => twin.as_raw().cast_const().cast(),
                    None => host(b.first)?,
                }
            },
            ..*b
        }),
        _ => None,
    }
}

/// An unordered access barrier on every resource: earlier shader writes
/// finish before later work reads or writes.
const UAV_BARRIER: Barrier = Barrier {
    kind: 2,
    flags: 0,
    first: std::ptr::null(),
    second: 0,
    last: 0,
};

/// Returns the console's barrier "actions" (none).
extern "system" fn barrier(this: This, count: u32, barriers: *const Barrier) -> u32 {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LBarrier);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    if count > 0 {
        crate::prepparts::broke(this, crate::prepparts::Why::Barrier);
    }
    let _zone = larp_tracy::zone_fine!("list: barrier");
    // (`LARP_RT_BUILD_MERGE=1`: waits for shader writes to buffers leave the
    // structure builds held; the wait behind those is of the same kind.)
    let passes = crate::rt::hold::on() && !barriers.is_null() && {
        // SAFETY: the title passes `count` barriers.
        let all = unsafe { std::slice::from_raw_parts(barriers, count as usize) };
        all.iter().all(|b| b.kind == 2 && (b.first.is_null() || crate::resource::buffer_bytes(b.first).is_some()))
    };
    // (Any other barrier records them, counted as a texture's: `host_list` would do it uncounted.)
    if !passes && crate::rt::hold::on() && let Some(list) = host_list_quiet(this) {
        crate::rt::hold::before_textures(list);
    }
    if let Some(list) = (if passes { host_list_quiet(this) } else { host_list(this) })
        && !barriers.is_null()
    {
        // SAFETY: the title passes `count` barriers.
        let barriers = unsafe { std::slice::from_raw_parts(barriers, count as usize) };
        let needs_buf_uav = barriers.iter().any(|b| {
            b.kind != 1 && !b.first.is_null() && crate::resource::buffer_bytes(b.first).is_some()
        });
        let call = HostCall::of(
            barriers.iter().filter_map(|b| host_barrier(list, b)),
            needs_buf_uav,
            larp_shader::emit::promote_table_srv(),
        );
        #[cfg(feature = "diagnostics")]
        if needs_buf_uav {
            crate::copystat::add(crate::copystat::C::WaitsForBuffers, 1);
        }
        let (host_slice, to_constants) = (call.legacy(), call.to_constants);
        if !host_slice.is_empty() || to_constants {
            // Title transitions of this call held (`LARP_BARRIER_COALESCE`): recorded first, in
            // the call's order.
            if passes && crate::rt::hold::holding(list) {
                crate::rt::hold::passed(list, &[]);
            } else {
                crate::barriers::flush_held(list);
            }
            list.noted_barrier();
            #[cfg(feature = "diagnostics")]
            crate::barriers::other_barrier(list);
            use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER;
            const _: () = assert!(size_of::<Barrier>() == size_of::<D3D12_RESOURCE_BARRIER>());
            // SAFETY: the same layout; borrowed resource pointers, never
            // released through this slice.
            let host = unsafe {
                std::slice::from_raw_parts(
                    host_slice.as_ptr().cast::<D3D12_RESOURCE_BARRIER>(),
                    host_slice.len(),
                )
            };
            if !host.is_empty() {
                // SAFETY: an open list and live resources.
                unsafe { list.list.ResourceBarrier(host) };
            }
            if to_constants {
                crate::barriers::uav_to_constants(list);
            }
        }
    }
    0
}

/// What one legacy `ResourceBarrier` call of the title's is recorded as on
/// the host ([`barrier`]).
struct HostCall {
    stack: [Barrier; 16],
    stack_len: usize,
    /// All of them, once they pass `stack`.
    heap: Vec<Barrier>,
    /// `crate::barriers::UAV_TO_CONSTANTS` behind the legacy ones.
    to_constants: bool,
}

impl HostCall {
    /// The host barriers `hosts` ([`host_barrier`], in the call's order) and,
    /// with `buffers` (one of the call's is on a buffer), a wait for every
    /// shader write before it: buffers have host copies, not resources the
    /// barrier can name.
    ///
    /// With `constants` (`LARP_PROMOTE_TABLE_SRV_CB`): a promoted table
    /// shader resource view is read through a root CBV, by the constant
    /// cache, which a legacy UAV barrier does not make writes visible to.
    /// The legacy UAV barriers on every resource (one for the buffers, the
    /// title's own on no resource) become one enhanced global barrier that
    /// makes them visible to constant buffer reads too
    /// (`crate::barriers::UAV_TO_CONSTANTS`), recorded after the call's
    /// other barriers.
    fn of(hosts: impl Iterator<Item = Barrier>, buffers: bool, constants: bool) -> Self {
        let mut call = Self { stack: [UAV_BARRIER; 16], stack_len: 0, heap: Vec::new(), to_constants: false };
        for b in hosts.chain(buffers.then_some(UAV_BARRIER)) {
            if constants && replaced_by_global(&b) {
                call.to_constants = true;
            } else {
                call.push(b);
            }
        }
        call
    }

    fn push(&mut self, b: Barrier) {
        if self.heap.is_empty() && self.stack_len < self.stack.len() {
            self.stack[self.stack_len] = b;
            self.stack_len += 1;
        } else {
            if self.heap.is_empty() {
                self.heap.reserve(2 * self.stack.len());
                self.heap.extend_from_slice(&self.stack[..self.stack_len]);
            }
            self.heap.push(b);
        }
    }

    /// The barriers recorded with `ResourceBarrier`.
    fn legacy(&self) -> &[Barrier] {
        if self.heap.is_empty() { &self.stack[..self.stack_len] } else { &self.heap }
    }
}

/// Whether host barrier `b` (one [`host_barrier`] gave) is a legacy UAV
/// barrier on every resource, which `LARP_PROMOTE_TABLE_SRV_CB` records as
/// `crate::barriers::UAV_TO_CONSTANTS` instead ([`barrier`]).
fn replaced_by_global(b: &Barrier) -> bool {
    b.kind == UAV_BARRIER.kind && b.first.is_null()
}

#[cfg(test)]
mod uav_to_constants_tests {
    use super::{Barrier, HostCall, UAV_BARRIER, replaced_by_global};

    /// `LARP_PROMOTE_TABLE_SRV_CB`: the UAV barrier the layer puts for the
    /// buffers and a title UAV barrier on no resource are recorded as the
    /// enhanced global barrier; a UAV barrier on a texture, an aliasing
    /// barrier and a transition keep their legacy form.
    #[test]
    fn only_uav_barriers_on_every_resource_become_the_global() {
        let texture = 0x1000usize as super::This;
        assert!(replaced_by_global(&UAV_BARRIER));
        assert!(!replaced_by_global(&Barrier { first: texture, ..UAV_BARRIER }));
        assert!(!replaced_by_global(&Barrier { kind: 1, ..UAV_BARRIER }));
        assert!(!replaced_by_global(&Barrier { kind: 0, ..UAV_BARRIER }));
    }

    fn same(a: &[Barrier], b: &[Barrier]) -> bool {
        let key = |b: &Barrier| (b.kind, b.flags, b.first as usize, b.second, b.last);
        a.iter().map(key).eq(b.iter().map(key))
    }

    /// `LARP_PROMOTE_TABLE_SRV_CB`: every legacy call that made shader writes
    /// to buffers visible (a barrier on a buffer, the title's UAV barrier on
    /// no resource) makes them visible to constant buffer reads as well, by
    /// which a promoted view is read; the call's other barriers are all still
    /// recorded, in order. Commit 9ec0a06 alone left these calls out: the
    /// picture could show the constants of before the write.
    #[test]
    fn a_legacy_wait_for_buffers_reaches_constant_reads() {
        let texture = |k: usize| Barrier { first: (0x1000 * (k + 1)) as super::This, ..UAV_BARRIER };
        let to_constants = crate::barriers::UAV_TO_CONSTANTS;
        // D3D12_BARRIER_ACCESS_CONSTANT_BUFFER, _UNORDERED_ACCESS.
        assert_eq!(to_constants.access[1] & 0x2, 0x2);
        assert_eq!(to_constants.access[0] & 0x10, 0x10);
        for textures in [0usize, 1, 15, 16, 17, 40] {
            let named: Vec<Barrier> = (0..textures).map(texture).collect();
            for (null_uav, buffers) in [(true, false), (false, true), (true, true)] {
                let hosts = || null_uav.then_some(UAV_BARRIER).into_iter().chain(named.iter().copied());
                let on = HostCall::of(hosts(), buffers, true);
                assert!(on.to_constants, "{textures} textures, null {null_uav}, buffers {buffers}: constants do not see the writes");
                assert!(same(on.legacy(), &named), "{textures} textures: the others stand");
                // Off: the call as it was, the wait for the buffers last.
                let off = HostCall::of(hosts(), buffers, false);
                let was: Vec<Barrier> = hosts().chain(buffers.then_some(UAV_BARRIER)).collect();
                assert!(!off.to_constants);
                assert!(same(off.legacy(), &was), "{textures} textures, off");
            }
            // Nothing on buffers: nothing added, on or off.
            for on in [false, true] {
                let call = HostCall::of(named.iter().copied(), false, on);
                assert!(!call.to_constants && same(call.legacy(), &named));
            }
        }
    }
}

/// A command of the title's about to be recorded into the list uses
/// title texture `resource` in a way that needs legacy state `state`
/// (`crate::host::HostList::uses`): nothing for a resource with no host
/// texture.
#[cfg_attr(feature = "diagnostics", track_caller)]
pub(crate) fn uses(list: &crate::host::HostList, resource: This, state: u32) {
    if let Some((copy, _)) = crate::resource::host_side_ref(resource) {
        list.uses(resource, copy, state);
    }
}

const COPY_DEST: u32 = 0x400;
const COPY_SOURCE: u32 = 0x800;

/// `len` bytes at `offset` of a title buffer, if they are inside it.
fn buffer_range(buffer: This, offset: u64, len: u64) -> Option<*mut u8> {
    let (data, size) = crate::resource::buffer_bytes(buffer)?;
    let end = offset.checked_add(len)?;
    if end > size {
        tracing::warn!(offset, len, size, "copies: a range reaches outside its buffer");
        return None;
    }
    // SAFETY: inside the buffer, checked above.
    Some(unsafe { data.add(offset as usize) })
}

/// A GPU copy of the title's, `len` bytes from title address `src` to
/// `dst`, of which a side is memory the GPU owns
/// (`crate::regions::owned`), or whose source lies in a buffer object of
/// `crate::bufobj`'s class: recorded where the list stands, on the card,
/// from the source's host copy into the destination's. A side the GPU does
/// not own is handled as a shader's read or write of its copy: the source
/// brought up to date from title memory before the lists, the destination
/// declared written and put back into title memory after the submission. A
/// buffer object's copy holds the object's bytes as they were at the
/// recording (its first use uploads them; `tex_cmd_copy`'s staging buffer
/// is released right after the copy is recorded). False otherwise: the copy
/// is done in title memory at submission, as before.
fn copy_owned(list: &crate::host::HostList, dst: u64, src: u64, len: u64) -> bool {
    let n = len as usize;
    // A buffer object of the class as the destination leaves it first: the
    // copy then finds its mirrored copy.
    crate::bufobj::destination(dst as usize, n);
    // The fed heap (`crate::heapfeed`) as either side: its card buffer holds
    // what the card wrote there, and a copy into it made in title memory
    // would not reach it.
    // A piece (`crate::pieces`) as either side: its bytes are on the card
    // only.
    let owned_side = crate::regions::owned(dst as usize, n)
        || crate::regions::owned(src as usize, n)
        || crate::heapfeed::holds(dst, len)
        || crate::heapfeed::holds(src, len)
        || crate::pieces::holds(dst, len)
        || crate::pieces::holds(src, len);
    if len == 0 || !(owned_side || crate::bufobj::in_one(src as usize, n)) {
        // Partly over a taken buffer (`crate::wcheap`): made in title
        // memory, whose bytes there are not the GPU's (counted).
        if len > 0 && (crate::regions::touches_taken(dst as usize, n) || crate::regions::touches_taken(src as usize, n)) {
            crate::regions::refused(crate::regions::Refused::CopyPart, dst as usize, n);
        }
        return false;
    }
    let (Some(from), Some(to), Some(host)) =
        (crate::shadow::find(src, len), crate::shadow::find(dst, len), crate::host::host())
    else {
        // Only a buffer object's source: done in title memory, which holds
        // its bytes.
        if !owned_side {
            return false;
        }
        crate::regions::refused(crate::regions::Refused::Copy, dst as usize, n);
        return true;
    };
    if from.left(src) < len || to.left(dst) < len {
        if !owned_side {
            return false;
        }
        crate::regions::refused(crate::regions::Refused::Copy, dst as usize, n);
        return true;
    }
    from.refresh(list, src, len, crate::askwhy::Ask::sized(crate::askwhy::Who::CopySource, len));
    to.refresh(list, dst, len, crate::askwhy::Ask::sized(crate::askwhy::Who::CopyDest, len));
    to.gpu_writes(list, dst, len);
    let (at, into) = (from.offset(src), to.offset(dst));
    #[cfg(feature = "diagnostics")]
    if owned_side {
        crate::regions::on_card(dst as usize, src as usize, n);
        list.note_op(|| format!("title copy {src:#x} -> {dst:#x} ({len:#x} bytes) on the card, memory the GPU owns"));
    } else {
        list.note_op(|| format!("title copy {src:#x} -> {dst:#x} ({len:#x} bytes) on the card, from a buffer object's copy"));
    }
    crate::barriers::wait(list, crate::barriers::Wait::CopyBefore);
    // SAFETY: an open list; the ranges lie in the live buffers (checked
    // above), which the list keeps.
    unsafe {
        if std::sync::Arc::ptr_eq(&from, &to) {
            // One buffer: through one of the list's own.
            use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE};
            let Some(through) = host.uav_buffer(crate::hostmem::Pool::Bind, len) else {
                crate::regions::refused(crate::regions::Refused::Copy, dst as usize, n);
                return true;
            };
            list.list.CopyBufferRegion(&through, 0, &from.buffer, at, len);
            list.list.ResourceBarrier(&[crate::host::transition(
                &through,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            crate::barriers::wait(list, crate::barriers::Wait::CopyBetween);
            list.list.CopyBufferRegion(&to.buffer, into, &through, 0, len);
            list.keep(&through);
        } else {
            list.list.CopyBufferRegion(&to.buffer, into, &from.buffer, at, len);
        }
    }
    crate::barriers::wait(list, crate::barriers::Wait::CopyAfter);
    true
}

/// Buffer to buffer: both are host memory, copied at submission (on the
/// card where a side is memory the GPU owns, [`copy_owned`]).
extern "system" fn copy_buffer_region(
    this: This,
    dst: This,
    dst_offset: u64,
    src: This,
    src_offset: u64,
    len: u64,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LCopy);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Copy);
    let _zone = larp_tracy::zone_fine!("list: copy buffer region");
    if let Some(list) = host_list(this)
        && let Some(to) = buffer_range(dst, dst_offset, len)
        && let Some(from) = buffer_range(src, src_offset, len)
        && !crate::rt::size_copied(list, to as usize, from as usize, len)
        && !copy_owned(list, to as u64, from as u64, len)
    {
        list.defer_copy(to, from, len as usize, crate::host::StepFrom::CopyRegion);
    }
}

/// Whether one of two resources is a target in a stand-in format and the
/// other is not ([`crate::resource::target_format`]): their texels differ
/// in size, so the host cannot copy between them (logged once).
fn unlike(dst: This, src: This) -> bool {
    let unlike = crate::resource::stands_in(dst) != crate::resource::stands_in(src);
    if unlike {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(?dst, ?src, "copies: a copy between a stand-in target and title-format texels skipped (said once)")
        });
    }
    unlike
}

extern "system" fn copy_resource(this: This, dst: This, src: This) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LCopy);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Copy);
    let _zone = larp_tracy::zone_fine!("list: copy resource");
    use windows::core::Interface;
    let Some(list) = host_list(this) else {
        return;
    };
    if let (Some(to), Some(from)) = (
        crate::resource::host_resource(dst),
        crate::resource::host_resource(src),
    ) {
        if (list_guards() && to.as_raw() == from.as_raw()) || unlike(dst, src) {
            return;
        }
        // A source the title fills holds what its statements put there
        // (diagnostics: a use before any, counted).
        #[cfg(feature = "diagnostics")]
        if crate::texture::title_written(from) {
            crate::texture::used(src);
        }
        uses(list, dst, COPY_DEST);
        uses(list, src, COPY_SOURCE);
        crate::texture::host_written(dst);
        #[cfg(feature = "diagnostics")]
        list.note_op(|| format!("copy resource {src:?} to {dst:?}"));
        // SAFETY: an open list and live textures.
        unsafe { list.list.CopyResource(to, from) };
    } else if let (Some((to, a)), Some((from, b))) = (
        crate::resource::buffer_bytes(dst),
        crate::resource::buffer_bytes(src),
    ) && !copy_owned(list, to as u64, from as u64, a.min(b))
    {
        list.defer_copy(to, from, a.min(b) as usize, crate::host::StepFrom::CopyResource);
    }
}

extern "system" fn copy_resource_x(this: This, dst: This, src: This, _flags: u32) {
    copy_resource(this, dst, src);
}

/// A copy location as titles pass it, laid out as the host's: a resource,
/// then a subresource index (type 0) or a placed footprint (type 1).
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct CopyLocation {
    resource: This,
    kind: u32,
    footprint: crate::resource::PlacedFootprint,
}

/// Subresource index encoded in `CopyLocation` when `kind == 0`
/// (`D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX`).
fn copy_location_subresource(location: &CopyLocation) -> Option<u32> {
    (location.kind == 0).then_some(location.footprint.offset as u32)
}

/// Whether copying from `src_subresource` (`source_box`) to `dst_subresource`
/// at `(x, y, z)` on the same texture must be skipped: full-subresource copies
/// (`None`), degenerate/empty boxes (`min >= max`), or overlapping regions on
/// the same subresource.
fn same_subresource_copy_conflicts(
    dst_subresource: u32,
    src_subresource: u32,
    x: u32,
    y: u32,
    z: u32,
    source_box: Option<[u32; 6]>,
) -> bool {
    if dst_subresource != src_subresource {
        return false;
    }
    let Some([left, top, front, right, bottom, back]) = source_box else {
        return true;
    };
    if left >= right || top >= bottom || front >= back {
        return true;
    }
    let overlaps_1d = |src_min: u32, src_max: u32, dst_min: u32| -> bool {
        let extent = u64::from(src_max - src_min);
        let dst_max = u64::from(dst_min) + extent;
        u64::from(src_min) < dst_max && u64::from(dst_min) < u64::from(src_max)
    };
    overlaps_1d(left, right, x)
        && overlaps_1d(top, bottom, y)
        && overlaps_1d(front, back, z)
}

/// Texture to texture on the GPU; buffer to texture through an upload
/// buffer filled at submission. Texture to buffer (read back) is not done
/// yet.
extern "system" fn copy_texture_region(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LCopy);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Copy);
    let _zone = larp_tracy::zone_fine!("list: copy texture region");
    use windows::Win32::Graphics::Direct3D12::{D3D12_BOX, D3D12_TEXTURE_COPY_LOCATION};
    use windows::core::Interface;
    const FOOTPRINT: u32 = 1;
    // SAFETY: the title passes both locations (null is tolerated).
    let (Some(list), Some(&dst), Some(&src)) = (host_list(this), unsafe { dst.as_ref() }, unsafe {
        src.as_ref()
    }) else {
        return;
    };
    let Some(to) = crate::resource::host_resource(dst.resource) else {
        // Texture to buffer: a read back. The list copies the texels
        // into a host buffer of ours; once it has run they go to the
        // title's buffer (`HostList::defer_read_back`).
        // The title reads two tiny float targets back every frame (5x1
        // and 1x1 RGBA32F, 80 and 16 bytes: one run), and read a buffer
        // nobody wrote.
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let made = read_back(list, dst, x, y, z, src, source_box);
        if n <= 16 || n.is_multiple_of(4096) || made.is_err() {
            static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if made.is_err() && REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 16 {
                return;
            }
            let source = crate::resource::host_resource(src.resource).map(|r| {
                // SAFETY: a live resource.
                let d = unsafe { r.GetDesc() };
                format!("{}x{} f{} mips {}", d.Width, d.Height, d.Format.0, d.MipLevels)
            });
            tracing::debug!(
                copies = n,
                made = ?made,
                source = ?source,
                source_kind = src.kind,
                destination_kind = dst.kind,
                destination_offset = dst.footprint.offset,
                destination_bytes = ?dst.footprint.bytes(),
                "copies: a texture to buffer copy (a read back)"
            );
        }
        return;
    };
    if unlike(dst.resource, src.resource) {
        return;
    }
    let mut from = src;
    let _upload; // keeps the source alive while this call records it
    #[cfg(feature = "diagnostics")]
    let mut read = None;
    if src.kind == FOOTPRINT {
        let (Some(host), Some(bytes)) = (crate::host::host(), src.footprint.bytes()) else {
            return;
        };
        let Some(data) = buffer_range(src.resource, src.footprint.offset, bytes) else {
            return;
        };
        // Memory the GPU owns: from its host copy, on the card.
        let (buffer, offset) = if crate::regions::owned(data as usize, bytes as usize) {
            let Some(placed) = owned_footprint_source(list, host, data as u64, bytes) else {
                return;
            };
            placed
        } else {
            let Some((buffer, staging)) = list.upload(host, bytes) else {
                return;
            };
            // The list owns this mapped D3D12 upload buffer. Wine can report
            // its address as MEM_FREE, so use the host-upload path.
            if crate::hairtables::read_at_recording(dst.kind == FOOTPRINT, dst.resource as usize) {
                // The title may write the next frame's rows there before the submission.
                crate::host::fill_at_recording(staging, data, bytes as usize);
            } else {
                list.defer_fill(staging, data, bytes as usize, crate::host::StepFrom::FillFootprint);
            }
            (buffer, 0)
        };
        from.resource = buffer.as_raw().cast_const().cast();
        from.footprint.offset = offset;
        #[cfg(feature = "diagnostics")]
        {
            // SAFETY: a live buffer.
            read = Some((unsafe { buffer.GetGPUVirtualAddress() } + offset, bytes));
        }
        _upload = buffer;
    } else {
        let Some(texture) = crate::resource::host_resource(src.resource) else {
            return;
        };
        if list_guards()
            && to.as_raw() == texture.as_raw()
            && let (Some(dst_sub), Some(src_sub)) =
                (copy_location_subresource(&dst), copy_location_subresource(&src))
        {
            // SAFETY: `source_box`, when non-null, points to a readable title
            // `D3D12_BOX` (`[u32; 6]`), as required by `CopyTextureRegion`.
            let src_box = unsafe { source_box.as_ref() }.copied();
            if same_subresource_copy_conflicts(dst_sub, src_sub, x, y, z, src_box) {
                return;
            }
        }
        #[cfg(feature = "diagnostics")]
        if crate::texture::title_written(texture) {
            crate::texture::used(src.resource);
        }
        uses(list, src.resource, COPY_SOURCE);
        from.resource = texture.as_raw().cast_const().cast();
    }
    uses(list, dst.resource, COPY_DEST);
    crate::texture::host_written(dst.resource);
    let mut to_location = dst;
    to_location.resource = to.as_raw().cast_const().cast();
    let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
    #[cfg(feature = "diagnostics")]
    {
        let text = || {
            // SAFETY: a live texture; the box is the title's or null.
            let (d, b) = unsafe { (to.GetDesc(), host_box.map(|b| *b)) };
            format!(
                "copy to {:?} {}x{} f{} sub/kind {} at {x},{y},{z} from {:?} kind {} footprint {:?} box {b:?}",
                dst.resource,
                d.Width,
                d.Height,
                d.Format.0,
                dst.kind,
                src.resource,
                src.kind,
                (src.kind == FOOTPRINT).then_some(src.footprint)
            )
        };
        match read {
            Some(range) => list.note_read(text, range),
            None => list.note_op(text),
        }
    }
    const _: () = {
        assert!(size_of::<CopyLocation>() == size_of::<D3D12_TEXTURE_COPY_LOCATION>());
        assert!(
            std::mem::offset_of!(CopyLocation, footprint)
                == std::mem::offset_of!(D3D12_TEXTURE_COPY_LOCATION, Anonymous)
        );
        assert!(std::mem::offset_of!(crate::resource::PlacedFootprint, offset) == 0);
        assert!(size_of::<[u32; 6]>() == size_of::<D3D12_BOX>());
        assert!(align_of::<[u32; 6]>() == align_of::<D3D12_BOX>());
    };
    // SAFETY: an open list; both locations in the host's layout, naming
    // live resources; the box is the title's (same layout).
    unsafe {
        list.list.CopyTextureRegion(
            (&raw const to_location).cast(),
            x,
            y,
            z,
            (&raw const from).cast(),
            host_box,
        )
    };
}

/// The buffer and offset a buffer-to-texture copy reads `bytes` of title
/// memory at `data` from, memory the GPU owns: its host copy, where the
/// offset suits a placed footprint (512 bytes); else a buffer of the list's
/// own the bytes are first copied into on the card. `None` (said once) if
/// there is no host copy.
fn owned_footprint_source(
    list: &crate::host::HostList,
    host: &crate::host::Host,
    data: u64,
    bytes: u64,
) -> Option<(windows::Win32::Graphics::Direct3D12::ID3D12Resource, u64)> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT,
    };
    let Some(shadow) = crate::shadow::find(data, bytes).filter(|s| s.left(data) >= bytes) else {
        crate::regions::refused(crate::regions::Refused::Copy, data as usize, bytes as usize);
        return None;
    };
    shadow.refresh(list, data, bytes, crate::askwhy::Ask::sized(crate::askwhy::Who::CopySource, bytes));
    #[cfg(feature = "diagnostics")]
    crate::regions::on_card(0, data as usize, bytes as usize);
    let at = shadow.offset(data);
    crate::barriers::wait(list, crate::barriers::Wait::CopyBefore);
    if at.is_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT)) {
        return Some((shadow.buffer.clone(), at));
    }
    let Some(through) = host.uav_buffer(crate::hostmem::Pool::Bind, bytes) else {
        crate::regions::refused(crate::regions::Refused::Copy, data as usize, bytes as usize);
        return None;
    };
    // SAFETY: an open list; the range lies in the live copy (checked
    // above); `through` is fresh, so in the common state until this copy.
    unsafe {
        list.list.CopyBufferRegion(&through, 0, &shadow.buffer, at, bytes);
        list.list.ResourceBarrier(&[crate::host::transition(
            &through,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
    }
    list.keep(&through);
    Some((through, 0))
}

/// Records a texture to buffer copy (a read back) of [`copy_texture_region`]
/// into `list`, or says why not.
#[allow(clippy::too_many_arguments)] // the method's own arguments
fn read_back(
    list: &crate::host::HostList,
    dst: CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: CopyLocation,
    source_box: *const [u32; 6],
) -> Result<(), &'static str> {
    use windows::Win32::Graphics::Direct3D12::D3D12_BOX;
    use windows::core::Interface;
    const FOOTPRINT: u32 = 1;
    if dst.kind != FOOTPRINT || src.kind == FOOTPRINT {
        return Err("not a texture subresource into a placed footprint");
    }
    if (x, y, z) != (0, 0, 0) {
        return Err("a destination corner other than the footprint's");
    }
    let host = crate::host::host().ok_or("no host")?;
    let (footprint, [size, row, rows, pitch]) = dst.footprint.host_rows().ok_or("an unknown format")?;
    // The title's buffer holds every row at its own pitch.
    let bytes = pitch * (rows - 1) + row;
    let data = buffer_range(dst.resource, dst.footprint.offset, bytes).ok_or("a destination outside its buffer")?;
    // A buffer object of `crate::bufobj`'s class there leaves it: the texels
    // go to title memory.
    crate::bufobj::destination(data as usize, bytes as usize);
    let texture = crate::resource::host_resource(src.resource).ok_or("no host texture")?;
    // Memory the GPU owns: straight into its host copy, on the card, where
    // the title's rows are pitched as the host's and the offset suits a
    // placed footprint; else not made (said once).
    let owned = if crate::regions::owned(data as usize, bytes as usize) {
        use windows::Win32::Graphics::Direct3D12::D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT;
        let mut title = dst.footprint;
        title.offset = 0;
        let copy = crate::shadow::find(data as u64, bytes).filter(|s| s.left(data as u64) >= bytes);
        let Some(copy) = copy.filter(|c| {
            title == footprint && c.offset(data as u64).is_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT))
        }) else {
            crate::regions::refused(crate::regions::Refused::ReadBack, data as usize, bytes as usize);
            return Err("into memory the GPU owns, with rows or an offset the host cannot copy to");
        };
        copy.refresh(list, data as u64, bytes, crate::askwhy::Ask::sized(crate::askwhy::Who::CopyDest, bytes as u64));
        copy.gpu_writes(list, data as u64, bytes);
        #[cfg(feature = "diagnostics")]
        crate::regions::on_card(data as usize, 0, bytes as usize);
        title.offset = copy.offset(data as u64);
        Some((copy.buffer.clone(), title))
    } else {
        None
    };
    if let Some((buffer, placed)) = owned {
        #[cfg(feature = "diagnostics")]
        if crate::texture::title_written(texture) {
            crate::texture::used(src.resource);
        }
        uses(list, src.resource, COPY_SOURCE);
        let mut from = src;
        from.resource = texture.as_raw().cast_const().cast();
        let mut to = dst;
        to.resource = buffer.as_raw().cast_const().cast();
        to.footprint = placed;
        let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
        crate::barriers::wait(list, crate::barriers::Wait::CopyBefore);
        // SAFETY: an open list; both locations in the host's layout, naming
        // a live texture and the live host copy, which the list keeps; the
        // footprint lies in the copy (checked above); the box is the
        // title's.
        unsafe {
            list.list
                .CopyTextureRegion((&raw const to).cast(), 0, 0, 0, (&raw const from).cast(), host_box)
        };
        crate::barriers::wait(list, crate::barriers::Wait::CopyAfter);
        return Ok(());
    }
    let buffer = host.read_back_buffer(crate::hostmem::Pool::ReadBack, size).ok_or("no read-back buffer")?;
    #[cfg(feature = "diagnostics")]
    if crate::texture::title_written(texture) {
        crate::texture::used(src.resource);
    }
    uses(list, src.resource, COPY_SOURCE);
    let mut from = src;
    from.resource = texture.as_raw().cast_const().cast();
    let mut to = dst;
    to.resource = buffer.as_raw().cast_const().cast();
    to.footprint = footprint;
    let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
    #[cfg(feature = "diagnostics")]
    list.note_op(|| {
        format!(
            "read back of {:?} sub {} into buffer {:?}+{:#x}: {rows} rows of {row} bytes",
            src.resource, src.footprint.offset as u32, dst.resource, dst.footprint.offset
        )
    });
    // SAFETY: an open list; both locations in the host's layout (asserted
    // in `copy_texture_region`), naming a live texture and our buffer, which
    // the list keeps until it is reset; the box is the title's.
    unsafe {
        list.list
            .CopyTextureRegion((&raw const to).cast(), 0, 0, 0, (&raw const from).cast(), host_box)
    };
    list.defer_read_back(buffer, data, [row as usize, rows as usize, pitch as usize]);
    Ok(())
}

/// The title's copy of a readback item's level, where it states it
/// (`gctx_copy_from_texture_memory_q`, `crate::copyback::buffers`
/// `item_copy`): subresource `subresource` of title texture `resource` into
/// the item's block `buffer` at `footprint`, recorded in title list `this`
/// where it stands, as a read back of [`copy_texture_region`]'s.
/// False if there is no list or host copy.
pub(crate) fn copy_into_block(
    this: This,
    resource: This,
    subresource: u32,
    buffer: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    footprint: windows::Win32::Graphics::Direct3D12::D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) -> bool {
    use windows::Win32::Graphics::Direct3D12::*;
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): the layer's work ends a run of draws.
    crate::prepparts::broke(this, crate::prepparts::Why::Layer);
    let (Some(list), Some(texture)) = (host_list(this), crate::resource::host_resource(resource)) else {
        return false;
    };
    #[cfg(feature = "diagnostics")]
    if crate::texture::title_written(texture) {
        crate::texture::used(resource);
    }
    uses(list, resource, COPY_SOURCE);
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("copy of {resource:?} sub {subresource} into a readback item's block"));
    // SAFETY: an open list; a live texture and our buffer, which the list
    // keeps until it is reset; the footprint lies in the buffer.
    unsafe {
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: subresource },
        };
        list.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
    }
    list.keep(buffer);
    true
}

#[allow(clippy::too_many_arguments)] // the method's own arguments
extern "system" fn copy_texture_region_x(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
    _flags: u32,
) {
    copy_texture_region(this, dst, x, y, z, src, source_box);
}

/// The width and height of the mip subresource `sub` selects in a texture
/// of `desc` and `shape` (mips, array slices, planes): each slice and plane
/// repeats the same mip chain. An index past the texture, or an extent a
/// `RECT` cannot hold, is refused.
fn resolve_extent(
    desc: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    shape: [u32; 3],
    sub: u32,
) -> Result<[i32; 2], &'static str> {
    let count = shape[0].checked_mul(shape[1].max(1)).and_then(|n| n.checked_mul(shape[2].max(1)));
    if shape[0] == 0 || count.is_none_or(|n| sub >= n) {
        return Err("subresource index out of range");
    }
    let mip = sub % shape[0];
    const OVERFLOW: &str = "resolve extent overflow";
    let width = desc.Width.checked_shr(mip).ok_or(OVERFLOW)?;
    let height = desc.Height.checked_shr(mip).ok_or(OVERFLOW)?;
    Ok([
        i32::try_from(width.max(1)).map_err(|_| OVERFLOW)?,
        i32::try_from(height.max(1)).map_err(|_| OVERFLOW)?,
    ])
}

#[derive(Debug, PartialEq)]
enum ResolveDispatch {
    Full,
    Region(windows::Win32::Foundation::RECT),
}

/// How an MSAA resolve goes ([`list_guards`]): `ResolveSubresource` only
/// when the bases (width, height, array size) and the selected mips match,
/// else `ResolveSubresourceRegion` over what both selected mips hold (the
/// console clips a larger source to the destination). Refused: a texture
/// that is not 2D, a source not multisampled or a destination that is, an
/// index past either texture, an extent past a `RECT`. Ported from
/// larpcity/larp #6862 (ExzoTikStyle).
fn resolve_dispatch(
    dst: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    dst_shape: [u32; 3],
    dst_sub: u32,
    src: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    src_shape: [u32; 3],
    src_sub: u32,
) -> Result<ResolveDispatch, &'static str> {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE2D;

    if src.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || dst.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D {
        return Err("non-Texture2D resource");
    }
    if src.SampleDesc.Count <= 1 || dst.SampleDesc.Count != 1 {
        return Err("invalid MSAA sample counts");
    }
    let dst_extent = resolve_extent(dst, dst_shape, dst_sub)?;
    let src_extent = resolve_extent(src, src_shape, src_sub)?;
    if dst.Width == src.Width
        && dst.Height == src.Height
        && dst.DepthOrArraySize == src.DepthOrArraySize
        && dst_extent == src_extent
    {
        return Ok(ResolveDispatch::Full);
    }
    Ok(ResolveDispatch::Region(windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: dst_extent[0].min(src_extent[0]),
        bottom: dst_extent[1].min(src_extent[1]),
    }))
}

/// Resolves refused by [`resolve_dispatch`] (skipped, warned once).
static RESOLVES_REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

extern "system" fn resolve(
    this: This,
    dst: This,
    dst_sub: u32,
    src: This,
    src_sub: u32,
    format: u32,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LCopy);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Resolve);
    let _zone = larp_tracy::zone_fine!("list: resolve");
    if let Some(list) = host_list(this)
        && let (Some(to), Some(from)) = (
            crate::resource::host_texture_ref(dst),
            crate::resource::host_texture_ref(src),
        )
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Direct3D12::D3D12_RESOLVE_MODE_AVERAGE;
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
        const RESOLVE_DEST: u32 = 0x1000;
        const RESOLVE_SOURCE: u32 = 0x2000;
        if unlike(dst, src) {
            return;
        }
        // SAFETY: both host copies' live textures.
        let (a, b) = unsafe { (to.texture.GetDesc(), from.texture.GetDesc()) };
        let dispatch = if list_guards() {
            match resolve_dispatch(&a, to.shape(), dst_sub, &b, from.shape(), src_sub) {
                Ok(dispatch) => dispatch,
                Err(reason) => {
                    RESOLVES_REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| {
                        tracing::warn!(?dst, dst_sub, ?src, src_sub, "resolve: skipped, {reason} (said once; counted)")
                    });
                    return;
                }
            }
        } else if (a.Width, a.Height) == (b.Width, b.Height) {
            ResolveDispatch::Full
        } else {
            // As before the guards: the bases' smaller extent.
            ResolveDispatch::Region(RECT {
                left: 0,
                top: 0,
                right: a.Width.min(b.Width) as i32,
                bottom: a.Height.min(b.Height) as i32,
            })
        };
        let (to, from) = (&to.texture, &from.texture);
        uses(list, dst, RESOLVE_DEST);
        uses(list, src, RESOLVE_SOURCE);
        crate::texture::host_written(dst);
        #[cfg(feature = "diagnostics")]
        list.note_op(|| format!("resolve {src:?} to {dst:?} format {format}"));
        let format = if crate::resource::stands_in(dst) { a.Format } else { DXGI_FORMAT(format as i32) };
        // SAFETY: an open list and live textures; with the guards on,
        // resolve_dispatch checked the subresources and bounded the region by
        // both selected mips.
        unsafe {
            match dispatch {
                ResolveDispatch::Full => list.list.ResolveSubresource(to, dst_sub, from, src_sub, format),
                ResolveDispatch::Region(rect) => list.list7.ResolveSubresourceRegion(
                    to,
                    dst_sub,
                    0,
                    0,
                    from,
                    src_sub,
                    Some(&rect),
                    format,
                    D3D12_RESOLVE_MODE_AVERAGE,
                ),
            }
        }
    }
}

#[repr(C)]
pub(crate) struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

extern "system" fn clear_rtv(
    this: This,
    handle: u64,
    color: *const [f32; 4],
    count: u32,
    rects: *const Rect,
) {
    clear_rtv_of(this, || crate::descriptor::rtv_record(handle), color, count, rects);
}

/// [`clear_rtv`] of the view `named` gives.
fn clear_rtv_of(
    this: This,
    named: impl FnOnce() -> Option<crate::descriptor::RtvRecord>,
    color: *const [f32; 4],
    count: u32,
    rects: *const Rect,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LClear);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Clear);
    let _zone = larp_tracy::zone_fine!("list: clear");
    let (Some(list), Some(record)) = (host_list(this), named()) else {
        return;
    };
    let (Some(copy), Some(host)) = (
        crate::resource::host_texture_ref(record.resource),
        crate::host::host(),
    ) else {
        return;
    };
    // SAFETY: the title passes four floats (null is tolerated).
    let Some(color) = (unsafe { color.as_ref() }) else {
        return;
    };
    let rects = (count > 0 && !rects.is_null()).then(|| {
        // SAFETY: the title passes `count` rectangles, laid out as the host's.
        unsafe { std::slice::from_raw_parts(rects.cast(), count as usize) }
    });
    #[cfg(feature = "diagnostics")]
    crate::capture::op(std::ptr::from_ref(list) as usize, || {
        // SAFETY: a live resource.
        let d = unsafe { copy.texture.GetDesc() };
        format!(
            "clear colour of {:#x} {}x{} f{} to {color:?}, {count} rectangles",
            record.resource as usize, d.Width, d.Height, d.Format.0
        )
    });
    #[cfg(feature = "diagnostics")]
    crate::passrec::clear(list, record.resource as usize, || format!("colour to {color:?}, {count} rectangles"));
    const RENDER_TARGET: u32 = 0x4;
    let rtv = host.rtv_for(0, copy, record.desc().as_ref());
    // SAFETY: an open list, a fresh view of a live texture.
    unsafe {
        uses(list, record.resource, RENDER_TARGET);
        list.list.ClearRenderTargetView(rtv, color, rects);
    }
}

/// Depth (1) and stencil (2) bits accepted by `ClearDepthStencilView`.
/// Zero means neither plane is cleared and the call is a D3D12-invalid no-op.
fn dsv_clear_flags(flags: u32) -> Option<i32> {
    let clear = (flags & 3) as i32;
    (clear != 0).then_some(clear)
}

/// `ClearDepthStencilView(handle, flags, depth, stencil, count, rects)`;
/// flags: 1 depth, 2 stencil.
extern "system" fn clear_dsv(
    this: This,
    handle: u64,
    flags: u32,
    depth: f32,
    stencil: u8,
    count: u32,
    rects: *const Rect,
) {
    clear_dsv_of(this, || crate::descriptor::dsv_record(handle), (flags, depth, stencil), count, rects);
}

/// [`clear_dsv`] of the view `named` gives.
fn clear_dsv_of(
    this: This,
    named: impl FnOnce() -> Option<crate::descriptor::RtvRecord>,
    (flags, depth, stencil): (u32, f32, u8),
    count: u32,
    rects: *const Rect,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LClear);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Clear);
    let _zone = larp_tracy::zone_fine!("list: clear");
    use windows::Win32::Graphics::Direct3D12::D3D12_CLEAR_FLAGS;
    // Guards off: zero flags go through as before (`LARP_LIST_GUARDS=0`).
    let Some(clear_flags) = dsv_clear_flags(flags).or_else(|| (!list_guards()).then_some(0)) else {
        return;
    };
    let (Some(list), Some(record)) = (host_list(this), named()) else {
        return;
    };
    let (Some(texture), Some(host)) = (
        crate::resource::host_resource(record.resource),
        crate::host::host(),
    ) else {
        return;
    };
    let rects = (count > 0 && !rects.is_null()).then(|| {
        // SAFETY: the title passes `count` rectangles, laid out as the host's.
        unsafe { std::slice::from_raw_parts(rects.cast(), count as usize) }
    });
    #[cfg(feature = "diagnostics")]
    crate::capture::op(std::ptr::from_ref(list) as usize, || {
        // SAFETY: a live resource.
        let d = unsafe { texture.GetDesc() };
        format!(
            "clear depth of {:#x} {}x{} f{} flags {flags:#x} to {depth} stencil {stencil}, {count} rectangles",
            record.resource as usize, d.Width, d.Height, d.Format.0
        )
    });
    #[cfg(feature = "diagnostics")]
    crate::passrec::clear(list, record.resource as usize, || {
        format!("depth flags {flags:#x} to {depth} stencil {stencil}, {count} rectangles")
    });
    const DEPTH_WRITE: u32 = 0x10;
    uses(list, record.resource, DEPTH_WRITE);
    if crate::resource::depth_and_unordered(record.resource) {
        crate::resource::DEPTH_UNORDERED[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let dsv = host.dsv(texture, record.depth_desc().as_ref());
    // SAFETY: an open list, a fresh view of a live texture.
    unsafe {
        list.list
            .ClearDepthStencilView(dsv, D3D12_CLEAR_FLAGS(clear_flags), depth, stencil, rects)
    };
}

/// `CopyMemoryToMemoryX(destination, source, size, flags)`: GPU addresses
/// are title memory, copied at submission like buffer copies (if mapped).
extern "system" fn copy_memory(this: This, dst: u64, src: u64, len: u64, _flags: u32) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LCopy);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Copy);
    let _zone = larp_tracy::zone_fine!("list: copy memory");
    if let Some(list) = host_list(this)
        && dst != 0
        && src != 0
        && !copy_owned(list, dst, src, len)
    {
        let len = len as usize;
        list.defer(move || {
            if crate::texture::committed(src as *const u8, len)
                && crate::texture::committed(dst as *const u8, len)
            {
                // SAFETY: both ranges are committed title memory.
                unsafe { std::ptr::copy(src as *const u8, dst as *mut u8, len) };
            }
        });
    }
}

/// `DriverHintX(feature, value)`: no hints for the host.
extern "system" fn driver_hint(_: This, _feature: u64, _value: u64) -> u64 {
    0
}

/// `DispatchX` calls since the last report line, by the value of their
/// flags.
#[cfg(feature = "diagnostics")]
static DISPATCH_X: std::sync::Mutex<std::collections::BTreeMap<u32, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Of the `DispatchX` calls with [`USE_THREAD_DIMENSIONS`] that reached the
/// host since the last report line: the threads they asked for and the
/// groups dispatched for them.
#[cfg(feature = "diagnostics")]
static DISPATCH_X_RUN: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// A `DispatchX` call with [`USE_THREAD_DIMENSIONS`] goes to the host: the
/// threads it asked for and the groups dispatched for it.
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dispatch_x(threads: u64, groups: u64) {
    DISPATCH_X_RUN[0].fetch_add(threads, std::sync::atomic::Ordering::Relaxed);
    DISPATCH_X_RUN[1].fetch_add(groups, std::sync::atomic::Ordering::Relaxed);
}

/// The report's line of `DispatchX` calls by flags.
#[cfg(feature = "diagnostics")]
pub(crate) fn dispatch_x_line(frames: f64) {
    let by = std::mem::take(&mut *DISPATCH_X.lock().unwrap_or_else(|e| e.into_inner()));
    let by: Vec<String> = by.iter().map(|(flags, n)| format!("{flags:#x}: {:.1}", *n as f64 / frames)).collect();
    let [threads, groups] =
        [0, 1].map(|k| DISPATCH_X_RUN[k].swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    tracing::debug!(
        "  DispatchX calls per frame by their flags: [{}]; those with bit 5 (x y z count threads) that ran asked for \
         {threads:.1} threads and {groups:.1} groups were dispatched (each count divided by the program's group size, \
         rounded up)",
        by.join(", ")
    );
}

/// `COMPUTE_DISPATCH_INITIATOR.USE_THREAD_DIMENSIONS` in `DispatchX`'s
/// flags: x, y and z count threads, not thread groups; such a dispatch
/// runs the groups that hold the threads it counts.
const USE_THREAD_DIMENSIONS: u32 = 1 << 5;

/// `DispatchX(x, y, z, flags)`: a dispatch with the hardware's
/// `COMPUTE_DISPATCH_INITIATOR` bits in `flags` (the ray-tracing builder
/// dispatches this way). Of them [`USE_THREAD_DIMENSIONS`] is followed;
/// bit 15, waves of 32 lanes, is the program's own.
extern "system" fn dispatch_x(this: This, x: u32, y: u32, z: u32, flags: u32) {
    let _zone = larp_tracy::zone_fine!("list: dispatch");
    #[cfg(feature = "diagnostics")]
    {
        *DISPATCH_X.lock().unwrap_or_else(|e| e.into_inner()).entry(flags).or_default() += 1;
    }
    state::dispatch_x(this, x, y, z, flags & USE_THREAD_DIMENSIONS != 0);
}

/// `BeginQuery(heap, type, index)`: an occlusion query runs on the host
/// (`crate::query`).
extern "system" fn begin_query(this: This, heap: This, kind: u32, index: u32) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Query);
    if let Some(host) = host_list(this) {
        crate::query::begin(host, heap, kind, index);
    }
}

/// `EndQuery(heap, type, index)`, likewise.
extern "system" fn end_query(this: This, heap: This, kind: u32, index: u32) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Query);
    if let Some(host) = host_list(this) {
        crate::query::end(host, heap, kind, index);
    }
}

/// Checked alignment and bounds test for `ResolveQueryData`:
/// `AlignedDestinationBufferOffset` must be 8-byte aligned and
/// `offset + count * elem_bytes <= size`.
fn resolve_range_fits(offset: u64, count: u64, elem_bytes: u64, size: u64) -> bool {
    if !offset.is_multiple_of(8) {
        return false;
    }
    count
        .checked_mul(elem_bytes)
        .and_then(|total| offset.checked_add(total))
        .is_some_and(|end| end <= size)
}

/// [`resolve_range_fits`] with the guards on; the old unchecked test with
/// `LARP_LIST_GUARDS=0`.
fn resolve_fits(offset: u64, count: u64, elem_bytes: u64, size: u64) -> bool {
    if list_guards() {
        resolve_range_fits(offset, count, elem_bytes, size)
    } else {
        offset.wrapping_add(count.wrapping_mul(elem_bytes)) <= size
    }
}

/// `ResolveQueryData(heap, type, first, count, buffer, offset)`: writes
/// each query's result into the buffer once the list has run. Occlusion
/// counts (0) of an occlusion heap are the answers the host counted
/// (`crate::query`), each as it is when this list has run: the lists that
/// counted them ran before it. Otherwise timestamps (type 2) are the GPU
/// clock then; occlusion counts of a heap the layer does not answer say a
/// million samples passed and binary occlusion (1) visible, so nothing is
/// culled by a query.
/// shortcut: timestamps, binary occlusion and pipeline statistics are not
/// run on the host GPU; their results are plausible values, not measured
/// ones (time spans come out as the submission's length). The title
/// resolves none of them.
extern "system" fn resolve_queries(
    this: This,
    heap: This,
    kind: u32,
    first: u32,
    count: u32,
    buffer: This,
    offset: u64,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Query);
    let _zone = larp_tracy::zone_fine!("list: resolve queries");
    use crate::query::{BINARY_OCCLUSION as BINARY, OCCLUSION, PIPELINE_STATISTICS, TIMESTAMP};
    let Some((data, size)) = crate::resource::buffer_bytes(buffer) else {
        return;
    };
    if let Some((answers, at)) = crate::query::resolved(heap, kind, first, count) {
        if !resolve_fits(offset, at.len() as u64, 8, size) {
            return;
        }
        if let Some(list) = host_list(this) {
            list.queries().hold(answers);
        }
        for (i, &from) in at.iter().enumerate() {
            // SAFETY: inside the buffer, checked above.
            let to = unsafe { data.add((offset + i as u64 * 8) as usize) };
            defer_write(this, to as u64, Written::Answer(from), 8);
        }
        return;
    }
    let (what, bytes) = match kind {
        OCCLUSION => (Written::Value(1 << 20), 8),
        BINARY => (Written::Value(1), 8),
        TIMESTAMP => (Written::GpuTimestamp, 8),
        PIPELINE_STATISTICS => (Written::Value(0), 88),
        _ => (Written::Value(0), 16),
    };
    if !resolve_fits(offset, u64::from(count), bytes, size) {
        return;
    }
    for i in 0..u64::from(count) {
        // Wider results are written as 8-byte pieces.
        for piece in 0..bytes / 8 {
            // SAFETY: inside the buffer, checked above.
            let at = unsafe { data.add((offset + i * bytes + piece * 8) as usize) };
            let what = if piece == 0 { what } else { Written::Value(0) };
            defer_write(this, at as u64, what, 8);
        }
    }
}

/// IUnknown 3, object 4, device child 1, allocator 2.
static ALLOCATOR_FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<ALLOCATOR, 24>());
    f[0] = allocator_query as *const ();
    f[2] = allocator_release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = allocator_reset as *const (); // 0x40
    f[9] = object::ignore as *const (); // 0x48 allocation callback
    Table(f)
};

extern "system" fn set_pipeline(this: This, pipeline: This) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LPipeline);
    let _zone = larp_tracy::zone_fine!("list: set pipeline");
    crate::pipeline::bound(pipeline);
    with_state_quiet(this, |state| state.set_pipeline(pipeline));
}

/// Pipeline syncs `(flags, control, address, size)`: the cache
/// write-back or invalidate (vt+0x418 on newer lists) and the wait for
/// earlier work (vt+0x420) of the title's setup lists, and one cache action
/// a list after a texture is created.
/// The title orders no shader write before a read with a sync (it
/// uses barriers). The cache action records nothing (the host's barriers
/// make memory visible).
extern "system" fn sync_cache(this: This, flags: u32, control: u32, _address: u64, _size: u64) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    #[cfg(feature = "diagnostics")]
    if let Some(list) = host_list_quiet(this) {
        crate::barriers::sync_seen(list, true, flags, control, "nothing recorded");
    }
    let _ = (this, flags, control);
}

/// The wait for earlier work of the pipeline syncs ([`sync_cache`]): a
/// global barrier ALL / COMMON to ALL / COMMON (`crate::barriers::sync_wait`).
extern "system" fn sync_wait(this: This, flags: u32, control: u32, _address: u64, _size: u64) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Wait);
    if !this.is_null() {
        // SAFETY: the title passes one of our lists.
        unsafe { &*this.cast::<List>() }.syncs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    // (A title wait: `crate::barriers` holds it back with
    // `LARP_WAIT_MERGE=1`.)
    if let Some(list) = host_list_quiet(this) {
        #[cfg(feature = "diagnostics")]
        crate::barriers::sync_seen(list, false, flags, control, "a global barrier ALL>ALL access COMMON>COMMON");
        crate::barriers::sync_wait(list);
        #[cfg(feature = "diagnostics")]
        crate::barriers::title_ordered_indirect(list);
    }
    let _ = (this, flags, control);
}

/// Reset with console flags `(allocator, pipeline, flags)`; the flags only
/// tune the console's command memory.
extern "system" fn reset_x(this: This, allocator: This, pipeline: This, _flags: u32) -> HRESULT {
    reset(this, allocator, pipeline)
}

/// Newer lists' 0x4a0 `(size, alignment) -> pointer`: memory the list
/// owns until it is reset, which the CPU writes and the GPU reads at the
/// same address; null on failure. The title's BVH builder puts
/// its instance descriptions and its per-geometry records there and binds
/// them as root views (and wrote through our old `E_NOTIMPL` as a
/// pointer). The block is ours, from our heap: the list's state is told
/// its range, and a root view bound inside it takes the block's bytes
/// (`crate::draw::State::upload_block`).
extern "system" fn allocate_upload(this: This, size: u32, alignment: u32) -> *mut u8 {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    let _zone = larp_tracy::zone_fine!("list: allocate upload");
    // (both 32 bits wide: the upper halves of their registers are not the title's)
    let (size, align) = (u64::from(size), (alignment as usize).max(16));
    let Some(len) = usize::try_from(size).ok().and_then(|s| s.checked_add(align)) else {
        return std::ptr::null_mut();
    };
    if this.is_null() || !align.is_power_of_two() {
        return std::ptr::null_mut();
    }
    let mut block = vec![0u8; len];
    let start = block.as_mut_ptr();
    // SAFETY: the offset is below `align`, so `size` bytes fit after it.
    let at = unsafe { start.add(start.align_offset(align)) };
    // SAFETY: the title passes one of our lists (single-threaded recording).
    // Moving the vector keeps its heap block where it is.
    unsafe { &mut *(*this.cast::<List>()).uploads.get() }.push(block);
    with_state_quiet(this, |s| s.upload_block(at as u64, size));
    at
}

/// Draw state the host has no use for (root signatures: ours come with
/// the pipeline; depth order and shading rate hints): any arguments,
/// nothing returned.
extern "system" fn ignored_state(_: This) {}

/// The title's draw state (decision 0007, step 3), kept for its draws or
/// set on the host list at once. Without a host GPU these do nothing.
mod state {
    use super::{This, with_state, with_state_quiet};
    use crate::draw::{IndexView, VertexView};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

    /// `count` items at `items`, or none.
    fn items<'a, T>(items: *const T, count: u32) -> &'a [T] {
        if items.is_null() || count == 0 {
            return &[];
        }
        // SAFETY: the title passes `count` items.
        unsafe { std::slice::from_raw_parts(items, count as usize) }
    }

    pub(super) extern "system" fn topology(this: This, topology: u32) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        with_state(this, |list, s| s.set_topology(list, topology));
    }
    pub(super) extern "system" fn viewports(
        this: This,
        count: u32,
        viewports: *const D3D12_VIEWPORT,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        // (Through the draw state, which keeps them for the host list
        // that continues this one after a cut: `State::replay`.)
        with_state(this, |list, s| s.set_viewports(list, items(viewports, count)));
    }
    pub(super) extern "system" fn scissors(this: This, count: u32, rects: *const RECT) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        with_state(this, |list, s| s.set_scissors(list, items(rects, count)));
    }
    pub(super) extern "system" fn blend_factor(this: This, factor: *const [f32; 4]) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        with_state(this, |list, s| {
            // SAFETY: the title passes four floats or null.
            s.set_blend_factor(list, unsafe { factor.as_ref() })
        });
    }
    pub(super) extern "system" fn stencil_ref(this: This, reference: u32) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        with_state(this, |list, s| s.set_stencil_ref(list, reference));
    }
    pub(super) extern "system" fn depth_bounds(this: This, min: f32, max: f32) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        with_state(this, |list, s| s.set_depth_bounds(list, min, max));
    }
    pub(super) extern "system" fn quad_mask(this: This, mask: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        with_state_quiet(this, |s| s.set_quad_mask(mask));
    }
    pub(super) extern "system" fn heaps(this: This, count: u32, heaps: *const This) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LFixed);
        with_state_quiet(this, |s| s.set_heaps(items(heaps, count)));
    }
    pub(super) extern "system" fn compute_table(this: This, slot: u32, handle: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LTable);
        let _zone = larp_tracy::zone_fine!("list: table");
        with_state_quiet(this, |s| s.set_table(true, slot, handle));
    }
    pub(super) extern "system" fn graphics_table(this: This, slot: u32, handle: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LTable);
        let _zone = larp_tracy::zone_fine!("list: table");
        with_state_quiet(this, |s| s.set_table(false, slot, handle));
    }
    pub(super) extern "system" fn compute_constant(this: This, slot: u32, value: u32, offset: u32) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LConstants);
        with_state_quiet(this, |s| s.set_constants(true, slot, &[value], offset));
    }
    pub(super) extern "system" fn graphics_constant(
        this: This,
        slot: u32,
        value: u32,
        offset: u32,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LConstants);
        with_state_quiet(this, |s| s.set_constants(false, slot, &[value], offset));
    }
    pub(super) extern "system" fn compute_constants(
        this: This,
        slot: u32,
        count: u32,
        values: *const u32,
        offset: u32,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LConstants);
        let _zone = larp_tracy::zone_fine!("list: constants");
        with_state_quiet(this, |s| s.set_constants(true, slot, items(values, count), offset));
    }
    pub(super) extern "system" fn graphics_constants(
        this: This,
        slot: u32,
        count: u32,
        values: *const u32,
        offset: u32,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LConstants);
        let _zone = larp_tracy::zone_fine!("list: constants");
        with_state_quiet(this, |s| s.set_constants(false, slot, items(values, count), offset));
    }
    /// Root constant buffer, shader resource and unordered access views.
    pub(super) extern "system" fn compute_view(this: This, slot: u32, address: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LView);
        let _zone = larp_tracy::zone_fine!("list: root view");
        #[cfg(feature = "diagnostics")]
        crate::writers::view(true, slot, address, false);
        with_state_quiet(this, |s| s.set_view(true, slot, address, 0));
    }
    pub(super) extern "system" fn graphics_view(this: This, slot: u32, address: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LView);
        let _zone = larp_tracy::zone_fine!("list: root view");
        #[cfg(feature = "diagnostics")]
        crate::writers::view(false, slot, address, false);
        with_state_quiet(this, |s| s.set_view(false, slot, address, 0));
    }
    /// The size the engine's setter stored for a root view bound now on
    /// this thread (`crate::rootsize::bound`; 0: none, and always 0 on a
    /// build without the hooks): it goes with the view to the draws that
    /// use it. Diagnostics: the bind is counted, and with
    /// `LARP_WRITERS=1` its binder noted, apart if the hooks are in and
    /// gave no size.
    pub(super) fn root_size(compute: bool, uav: bool, slot: u32, address: u64) -> u64 {
        let size = crate::rootsize::bound(compute, uav, slot, address);
        #[cfg(feature = "diagnostics")]
        {
            let sizeless = crate::rootsize::is_hooked() && address != 0 && size.is_none();
            crate::writers::view(compute, slot, address, sizeless);
        }
        size.unwrap_or(0)
    }
    /// Root shader resource and unordered access views have entries of
    /// their own: bound as the views above, with the size the engine has
    /// for a shader resource view (`crate::rootsize`).
    pub(super) extern "system" fn compute_srv(this: This, slot: u32, address: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LView);
        let _zone = larp_tracy::zone_fine!("list: root view");
        let size = root_size(true, false, slot, address);
        with_state_quiet(this, |s| s.set_view(true, slot, address, size));
    }
    pub(super) extern "system" fn graphics_srv(this: This, slot: u32, address: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LView);
        let _zone = larp_tracy::zone_fine!("list: root view");
        let size = root_size(false, false, slot, address);
        with_state_quiet(this, |s| s.set_view(false, slot, address, size));
    }
    pub(super) extern "system" fn compute_uav(this: This, slot: u32, address: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LView);
        let _zone = larp_tracy::zone_fine!("list: root view");
        let size = root_size(true, true, slot, address);
        with_state_quiet(this, |s| s.set_view(true, slot, address, size));
    }
    pub(super) extern "system" fn graphics_uav(this: This, slot: u32, address: u64) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LView);
        let _zone = larp_tracy::zone_fine!("list: root view");
        let size = root_size(false, true, slot, address);
        with_state_quiet(this, |s| s.set_view(false, slot, address, size));
    }
    pub(super) extern "system" fn index_buffer(this: This, view: *const IndexView) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LInput);
        let _zone = larp_tracy::zone_fine!("list: index buffer");
        // SAFETY: the title passes a view or null.
        with_state_quiet(this, |s| s.set_index_buffer(unsafe { view.as_ref() }));
    }
    pub(super) extern "system" fn vertex_buffers(
        this: This,
        start: u32,
        count: u32,
        views: *const VertexView,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LInput);
        let _zone = larp_tracy::zone_fine!("list: vertex buffers");
        with_state_quiet(this, |s| {
            if views.is_null() {
                s.clear_vertex_buffers(start, count);
            } else {
                s.set_vertex_buffers(start, items(views, count));
            }
        });
    }
    /// `(count, handles, one range, depth)`: with one range, the handles
    /// follow the first at the render target view size (128 bytes).
    pub(super) extern "system" fn targets(
        this: This,
        count: u32,
        handles: *const u64,
        one_range: i32,
        depth: *const u64,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LTargets);
        let _zone = larp_tracy::zone_fine!("list: targets");
        // SAFETY: the title passes a handle or null.
        let depth = unsafe { depth.as_ref() }.copied().unwrap_or(0);
        target_handles(count, handles, one_range, |handles| {
            with_state(this, |list, s| s.set_targets(list, handles, depth));
        });
    }
    /// Gives `with` the render target handles of a call's `(count, handles, one range)`.
    pub(super) fn target_handles<R>(
        count: u32,
        handles: *const u64,
        one_range: i32,
        with: impl FnOnce(&[u64]) -> R,
    ) -> R {
        // A copy of the handles, on the stack up to the eight targets a
        // list sets at most.
        let mut fixed = [0u64; 8];
        let more: Vec<u64>;
        let handles: &[u64] = if one_range != 0 && !handles.is_null() {
            // SAFETY: the title passes the first handle.
            let first = unsafe { *handles };
            match fixed.get_mut(..count as usize) {
                Some(fixed) => {
                    for (i, h) in fixed.iter_mut().enumerate() {
                        *h = first + 128 * i as u64;
                    }
                    fixed
                }
                None => {
                    more = (0..u64::from(count)).map(|i| first + 128 * i).collect();
                    &more
                }
            }
        } else {
            let given = items(handles, count);
            match fixed.get_mut(..given.len()) {
                Some(fixed) => {
                    fixed.copy_from_slice(given);
                    fixed
                }
                None => {
                    more = given.to_vec();
                    &more
                }
            }
        };
        with(handles)
    }
    pub(super) extern "system" fn draw(
        this: This,
        vertices: u32,
        instances: u32,
        first: u32,
        first_instance: u32,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LDraw);
        // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): this call and its binds are counted.
        let _census = crate::prepparts::drawn(this, false);
        let _zone = larp_tracy::zone_fine!("list: draw");
        super::count_draw();
        with_state(this, |list, s| {
            s.draw(list, vertices, instances, first, first_instance)
        });
    }
    pub(super) extern "system" fn dispatch(this: This, x: u32, y: u32, z: u32) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LDispatch);
        // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): this call and its binds are counted.
        let _census = crate::prepparts::drawn(this, true);
        let _zone = larp_tracy::zone_fine!("list: dispatch");
        super::count_dispatch();
        super::with_state_dispatch(this, |list, s| s.dispatch(list, x, y, z, false));
    }
    /// `DispatchX`; `threads`: x, y and z count threads.
    pub(super) fn dispatch_x(this: This, x: u32, y: u32, z: u32, threads: bool) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LDispatch);
        // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): this call and its binds are counted.
        let _census = crate::prepparts::drawn(this, true);
        super::count_dispatch();
        super::with_state_dispatch(this, |list, s| s.dispatch(list, x, y, z, threads));
    }
    /// `DispatchMesh(x, y, z)` (the PC method of List6); the title's mesh
    /// programs take `x` groups only.
    pub(super) extern "system" fn dispatch_mesh(this: This, x: u32, y: u32, z: u32) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LDispatch);
        // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): this call and its binds are counted.
        let _census = crate::prepparts::drawn(this, false);
        let _zone = larp_tracy::zone_fine!("list: mesh dispatch");
        super::count_draw();
        if y * z != 1 {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!(x, y, z, "mesh dispatches: one with y or z groups; only x is run (said once)"));
        }
        with_state(this, |list, s| s.dispatch_mesh(list, x));
    }
    /// `DispatchMeshX(x, flags, indirect arguments, payload)`.
    /// shortcut: dispatches whose group count is in GPU memory (indirect)
    /// are dropped; make them ExecuteIndirect when the title uses them.
    pub(super) extern "system" fn dispatch_mesh_x(
        this: This,
        x: u32,
        _flags: u64,
        indirect: u64,
        _payload: u64,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LDispatch);
        // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): this call and its binds are counted.
        let _census = crate::prepparts::drawn(this, false);
        let _zone = larp_tracy::zone_fine!("list: mesh dispatch");
        super::count_draw();
        if indirect != 0 {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!("mesh dispatches: an indirect one dropped (said once)"));
            return;
        }
        with_state(this, |list, s| s.dispatch_mesh(list, x));
    }
    pub(super) extern "system" fn draw_indexed(
        this: This,
        indices: u32,
        instances: u32,
        first: u32,
        base: i32,
        first_instance: u32,
    ) {
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::LDraw);
        // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): this call and its binds are counted.
        let _census = crate::prepparts::drawn(this, false);
        let _zone = larp_tracy::zone_fine!("list: draw");
        super::count_draw();
        with_state(this, |list, s| {
            s.draw_indexed(list, indices, instances, first, base, first_instance)
        });
    }
}

fn count_draw() {
    // Only the debug report of attempted commands reads these counters.
    // Leave the native-frame and optional card timing measurements alone.
    if cfg!(feature = "diagnostics") { DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
    crate::framewaits::happened(crate::framewaits::Then::Draw);
}

/// The byte range read by the supported single-argument host signatures.
/// Padded records are allowed, but each record must contain its argument and
/// stay 4-byte aligned.
fn indirect_record_bytes(args: &[[u32; 4]], stride: u32, max: u32) -> Option<u64> {
    let [[kind, ..]] = args else {
        return None;
    };
    let minimum = match *kind {
        0 => 16,             // draw
        1 => 20,             // indexed draw
        2 | 10 | 105 => 12,  // dispatch, mesh, single-pass dispatch
        _ => return None,
    };
    (max != 0 && stride >= minimum && stride.is_multiple_of(4))
        .then(|| u64::from(stride) * u64::from(max))
}

/// Validates an indirect arguments or count buffer offset and byte extent
/// against the buffer's own size without integer overflow.
fn indirect_buffer_address(base: u64, width: u64, offset: u64, bytes: u64) -> Option<u64> {
    if bytes == 0 || !offset.is_multiple_of(4) || offset.checked_add(bytes)? > width {
        return None;
    }
    let address = base.checked_add(offset)?;
    address.checked_add(bytes)?;
    Some(address)
}

/// `ExecuteIndirect(signature, max count, arguments, offset, count buffer,
/// offset)`. The title's signatures (title+0x2479466)
/// hold one argument each: draw (stride 16), indexed draw (20), dispatch
/// (12), mesh dispatch (12), and the console's single-pass dispatch, type
/// 105 (stride 12: the three group counts; its flags live in the
/// signature, the title passes none), run as a plain dispatch. They run
/// through the host's indirect execution (`State::execute_indirect`).
/// shortcut: signatures that change root arguments are dropped (logged
/// once per signature).
extern "system" fn execute_indirect(
    this: This,
    signature: This,
    max: u32,
    arguments: This,
    offset: u64,
    count: This,
    count_offset: u64,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LIndirect);
    let _zone = larp_tracy::zone_fine!("list: ExecuteIndirect");
    let guards = list_guards();
    if guards && max == 0 {
        return;
    }
    count_draw();
    let Some((stride, args)) = crate::signature::layout(signature) else {
        return;
    };
    let (address, counter) = if guards {
        (
            indirect_record_bytes(args, stride, max).and_then(|bytes| {
                crate::resource::buffer_bytes(arguments)
                    .and_then(|(p, width)| indirect_buffer_address(p as u64, width, offset, bytes))
            }),
            crate::resource::buffer_bytes(count)
                .and_then(|(p, width)| indirect_buffer_address(p as u64, width, count_offset, 4)),
        )
    } else {
        (
            crate::resource::buffer_bytes(arguments).map(|(p, _)| p as u64 + offset),
            crate::resource::buffer_bytes(count).map(|(p, _)| p as u64 + count_offset),
        )
    };
    let (mut ran, mut later) = (false, false);
    if let ([[kind, ..]], Some(address)) = (args, address)
        && (count.is_null() || counter.is_some())
    {
        const DISPATCH: u32 = 2;
        const DISPATCH_SINGLE: u32 = 105;
        let kind = if *kind == DISPATCH_SINGLE { DISPATCH } else { *kind };
        // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): this call and its binds are counted.
        let _census = crate::prepparts::drawn(this, kind == DISPATCH);
        with_state_indirect(this, kind == DISPATCH, |list, s| {
            later = s.indirect_for_later(kind);
            ran = !later && s.execute_indirect(list, (kind, stride, max), address, counter);
            if kind != DISPATCH {
                s.queried(list, ran);
            }
        });
    } else {
        #[cfg(feature = "diagnostics")]
        crate::pipeline::note_why(format!(
            "indirect signature {args:?}: arguments in a buffer {}, count in a buffer {}",
            address.is_some(),
            count.is_null() || counter.is_some()
        ));
    }
    if ran {
        return;
    }
    INDIRECT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if later {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(
                "indirect execution: left out of this frame while a worker makes its pipeline; its target is drawn anew \
                 the next (said once)"
            );
        });
        return;
    }
    static SEEN: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&(signature as usize)) {
        seen.push(signature as usize);
        tracing::warn!(
            stride,
            ?args,
            max,
            address = ?address.map(|a| format!("{a:#x}")),
            counted = !count.is_null(),
            "indirect execution: dropped (said once per signature)"
        );
    }
}

/// Indirect executions dropped since the last call.
pub(crate) fn take_indirect() -> u64 {
    INDIRECT.swap(0, std::sync::atomic::Ordering::Relaxed)
}
static INDIRECT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn count_dispatch() {
    if cfg!(feature = "diagnostics") { DISPATCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
}
static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DISPATCHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Draws (any kind, mesh and indirect included) and compute dispatches
/// recorded since the last call.
pub(crate) fn take_counts() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (DRAWS.swap(0, Relaxed), DISPATCHES.swap(0, Relaxed))
}

/// A GPU wait for a memory value: the list's commands after it run when
/// the value at `address` compares as asked with `reference`. Only
/// 32-bit waits mask the observed word.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ValueWait {
    address: u64,
    comparison: u32,
    reference: u64,
    mask: Option<u32>,
}

impl ValueWait {
    /// Whether the memory holds what is waited for now.
    /// shortcut: the comparison codes are taken to be the comparison
    /// functions' (1 never .. 8 always, value against reference); one not
    /// known counts as met, and so does memory that is not mapped.
    ///
    /// The value is read through the kernel, which reports memory that is
    /// not there instead of faulting (as the copies of title memory are
    /// read, `crate::host::copy_mapped`). Asking Windows first whether the
    /// memory is committed (`VirtualQuery`) walks the page tables to the
    /// end of the region: the title keeps these values in a 1.1 GB
    /// allocation (0xd00000000), where one question took about 8 ms, and a
    /// queue asks at every submission and every signal, for each queue that
    /// stands at a wait (the title has five queues). That was
    /// 1.0-2.2 s of every cutscene frame on the thread that submits (several
    /// runs: "between its submissions ... kernel"; 47 of 110 looks at
    /// that thread in one run found it in this question).
    pub(crate) fn met(&self) -> bool {
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        let met = self.holds();
        #[cfg(feature = "diagnostics")]
        {
            use crate::copystat::{C, add};
            add(C::WaitChecks, 1);
            add(C::WaitCheckNs, started.elapsed().as_nanos() as u64);
        }
        met
    }

    fn holds(&self) -> bool {
        let (address, bytes) = self.place();
        if address == 0 {
            return true;
        }
        // The low `bytes` bytes; the rest stays zero.
        let mut raw = [0u8; 8];
        if !crate::host::read_into(address as *const u8, &mut raw[..bytes]) {
            return true;
        }
        self.holds_for(u64::from_le_bytes(raw))
    }

    /// The raw value at the address now, if the memory is there: for the
    /// stall report.
    pub(crate) fn now(&self) -> Option<u64> {
        let (address, bytes) = self.place();
        let mut raw = [0u8; 8];
        (address != 0 && crate::host::read_into(address as *const u8, &mut raw[..bytes]))
            .then(|| u64::from_le_bytes(raw))
    }

    /// Where the value waited for is: address and bytes.
    pub(crate) fn place(&self) -> (usize, usize) {
        (self.address as usize, if self.mask.is_some() { 4 } else { 8 })
    }

    /// Whether the wait is met with `value` at its address.
    pub(crate) fn holds_for(&self, value: u64) -> bool {
        let value = self.mask.map_or(value, |mask| u64::from(value as u32 & mask));
        let reference = self.reference;
        match self.comparison {
            1 => false,
            2 => value < reference,
            3 => value == reference,
            4 => value <= reference,
            5 => value > reference,
            6 => value != reference,
            7 => value >= reference,
            _ => true,
        }
    }
}

fn wait_for(this: This, address: u64, comparison: u32, reference: u64, mask: Option<u32>) {
    let _zone = larp_tracy::zone_fine!("list: wait for a memory value");
    let wait = ValueWait {
        address,
        comparison,
        reference,
        mask,
    };
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 12 {
        tracing::debug!(
            address = format_args!("{address:#x}"),
            comparison,
            reference,
            ?mask,
            met = wait.met(),
            "command lists: a list waits for a memory value"
        );
    }
    #[cfg(feature = "diagnostics")]
    if let Some(host) = host_list(this) {
        crate::capture::op(std::ptr::from_ref(host) as usize, || {
            format!(
                "WAIT VALUE at {address:#x} comparison {comparison} reference {reference:#x} mask {mask:#x?} met {}",
                wait.met()
            )
        });
    }
    // The list is cut here, and the wait stands before what follows.
    cut(this, wait);
}
extern "system" fn wait_value(
    this: This,
    address: u64,
    comparison: u32,
    reference: u32,
    mask: u32,
    _flags: u32,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Wait);
    wait_for(this, address, comparison, u64::from(reference), Some(mask));
}
extern "system" fn wait_value64(
    this: This,
    address: u64,
    comparison: u32,
    reference: u64,
    _flags: u32,
) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Wait);
    wait_for(this, address, comparison, reference, None);
}

/// The enhanced barriers `(group count, groups)`: the title's barrier
/// groups, PC `D3D12_BARRIER_GROUP`s of buffer and texture barriers,
/// passed to the host: the buffer barriers as global barriers with their
/// syncs and accesses, the texture barriers on the textures' host copies,
/// which are in the layouts the title states (`crate::barriers`).
extern "system" fn barrier_groups(this: This, count: u32, groups: *const u8) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LBarrier);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    if count > 0 {
        crate::prepparts::broke(this, crate::prepparts::Why::Barrier);
    }
    let _zone = larp_tracy::zone_fine!("list: barrier groups");
    // Diagnostics: counted.
    #[cfg(feature = "diagnostics")]
    if count > 0 {
        crate::copystat::add(crate::copystat::C::WaitsForGroups, 1);
    }
    // (A title wait: `crate::barriers` holds back its global barriers with
    // `LARP_WAIT_MERGE=1`, and records what is held before its texture
    // barriers.)
    if count > 0
        && let Some(list) = host_list_quiet(this)
    {
        let _orders = crate::barriers::title_groups(list, count, groups);
        #[cfg(feature = "diagnostics")]
        if _orders {
            crate::barriers::title_ordered_indirect(list);
        }
    }
}

/// The bottom-of-pipe value writes `(address, value, flush, flags)`, 32 and
/// 64 bits: made when the work recorded before them has run. Flag 1 writes
/// the GPU timestamp instead (64-bit form), flag 2 the system timestamp.
///
/// A value write into memory a value wait has named ends its host list
/// there ([`end_at_write`]): a queue waiting for it goes on when the work
/// recorded before it has run. Every write is stored in title memory when
/// its flight has run, later than its place and never earlier; for the
/// others that is all there is, which none of their readers can tell: no
/// queue waits for them, and the title's CPU reads them without a fence
/// (the clocks a few frames later for its frame statistics, the
/// watchdog's location markers at a crash).
extern "system" fn write32(this: This, address: u64, value: u32, _flush: u32, _flags: u32) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Write);
    crate::queues::write(crate::queues::WRITE_VALUE32);
    value_written(this, address, u64::from(value));
    write_value(this, address, Written::Value(u64::from(value)), 4);
}
extern "system" fn write64(this: This, address: u64, value: u64, _flush: u32, flags: u32) {
    let _cs = crate::cpustages::scope(crate::cpustages::Stage::LOther);
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): a run of draws ends here.
    crate::prepparts::broke(this, crate::prepparts::Why::Write);
    const GPU_TIMESTAMP: u32 = 1;
    const SYSTEM_TIMESTAMP: u32 = 2;
    let what = match flags {
        GPU_TIMESTAMP => Written::GpuTimestamp,
        SYSTEM_TIMESTAMP => Written::SystemTimestamp,
        _ => Written::Value(value),
    };
    crate::queues::write(match what {
        Written::GpuTimestamp => crate::queues::WRITE_GPU_CLOCK,
        Written::SystemTimestamp => crate::queues::WRITE_SYSTEM_CLOCK,
        _ => crate::queues::WRITE_VALUE64,
    });
    if let Written::Value(value) = what {
        value_written(this, address, value);
        write_value(this, address, what, 8);
    } else {
        defer_write(this, address, what, 8);
    }
}

/// A bottom-of-pipe value write: at its place if a value wait has named
/// its memory ([`end_at_write`]), else when its flight has run. Only where
/// submissions are sent ahead (`crate::host::late`): a submission that
/// runs at once has nothing in the air for a queue to wait behind.
fn write_value(this: This, address: u64, what: Written, bytes: usize) {
    if address != 0 && crate::host::late() && host_list(this).is_some() && waited(address, bytes) {
        crate::queues::write(crate::queues::WRITE_WAITED);
        end_at_write(this, address, what, bytes);
        return;
    }
    defer_write(this, address, what, bytes);
}

/// The title wrote a value at the bottom of the pipe (not a timestamp, not
/// a query result): listed (diagnostics).
fn value_written(this: This, address: u64, value: u64) {
    let _zone = larp_tracy::zone_fine!("list: write a value");
    if address == 0 || this.is_null() {
        return;
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = value;
    #[cfg(feature = "diagnostics")]
    if let Some(host) = host_list(this) {
        crate::capture::op(std::ptr::from_ref(host) as usize, || {
            format!("WRITE VALUE at {address:#x} value {value:#x}")
        });
    }
}

fn defer_write(this: This, address: u64, what: Written, bytes: usize) {
    if address == 0 {
        return;
    }
    if let Some(list) = host_list(this) {
        defer_write_on(list, address, what, bytes);
        return;
    }
    let _ = this;
    // Without a host GPU nothing runs later: write now.
    what.write(address as *mut u8, bytes);
}

/// [`defer_write`] into host list `list`.
fn defer_write_on(list: &crate::host::HostList, address: u64, what: Written, bytes: usize) {
    // At a piece's address (`crate::pieces`): not memory; refused (counted).
    if crate::pieces::holds(address, bytes as u64) {
        crate::pieces::refused(crate::pieces::Refused::ListWrite, address, bytes as u64);
        return;
    }
    // Into a buffer object of `crate::bufobj`'s class: it leaves the
    // class (the write lands in title memory).
    crate::bufobj::destination(address as usize, bytes);
    // Into memory the GPU owns: its host copy does not see it (said
    // once, counted).
    if crate::regions::touches_owned(address as usize, bytes) {
        crate::regions::refused(crate::regions::Refused::Write, address as usize, bytes);
    }
    list.defer_write(address as *mut u8, what, bytes);
}

/// The list methods by their slot in older titles' lists (the 2020-era
/// layout): IUnknown 3, object 4, device child 1, list 1, graphics list 96
/// (59 as on PC, then console ones), then versions 1-6 (6 + 1 + 1 + 11 + 3
/// + 13): 140 slots.
const METHODS: [(usize, *const ()); 52] = [
    (0, list_query as *const ()),
    (2, list_release as *const ()),
    (7, object::parent_device as *const ()),      // 0x38
    (8, list_type as *const ()),                  // 0x40
    (9, close as *const ()),                      // 0x48
    (10, reset as *const ()),                     // 0x50
    (12, state::draw as *const ()),               // 0x60 instanced
    (13, state::draw_indexed as *const ()),       // 0x68 indexed
    (14, state::dispatch as *const ()),           // 0x70
    (15, copy_buffer_region as *const ()),        // 0x78
    (16, copy_texture_region as *const ()),       // 0x80
    (17, copy_resource as *const ()),             // 0x88
    (19, resolve as *const ()),                   // 0x98
    (20, state::topology as *const ()),           // 0xa0
    (21, state::viewports as *const ()),          // 0xa8
    (22, state::scissors as *const ()),           // 0xb0
    (23, state::blend_factor as *const ()),       // 0xb8
    (24, state::stencil_ref as *const ()),        // 0xc0
    (25, set_pipeline as *const ()),              // 0xc8
    (26, barrier as *const ()),                   // 0xd0
    (32, state::heaps as *const ()),              // 0x100
    (33, ignored_state as *const ()),             // 0x108 compute root signature
    (34, ignored_state as *const ()),             // 0x110 graphics root signature
    (35, state::compute_table as *const ()),      // 0x118
    (36, state::graphics_table as *const ()),     // 0x120
    (37, state::compute_constant as *const ()),   // 0x128
    (38, state::graphics_constant as *const ()),  // 0x130
    (39, state::compute_constants as *const ()),  // 0x138
    (40, state::graphics_constants as *const ()), // 0x140
    (41, state::compute_view as *const ()),       // 0x148 CBV
    (42, state::graphics_view as *const ()),      // 0x150 CBV
    (43, state::compute_srv as *const ()),        // 0x158 SRV
    (44, state::graphics_srv as *const ()),       // 0x160 SRV
    (45, state::compute_uav as *const ()),        // 0x168 UAV
    (46, state::graphics_uav as *const ()),       // 0x170 UAV
    (47, state::index_buffer as *const ()),       // 0x178
    (48, state::vertex_buffers as *const ()),     // 0x180
    (50, state::targets as *const ()),            // 0x190
    (51, clear_dsv as *const ()),                 // 0x198
    (52, clear_rtv as *const ()),                 // 0x1a0
    (59, execute_indirect as *const ()),          // 0x1d8 indirect
    (60, copy_memory as *const ()),               // 0x1e0
    (68, state::depth_bounds as *const ()),       // 0x220 depth bounds
    (69, write32 as *const ()),                   // 0x228
    (70, write64 as *const ()),                   // 0x230
    (71, wait_value as *const ()),                // 0x238, 32 bits
    (72, wait_value64 as *const ()),              // 0x240, 64 bits
    (73, ignored_state as *const ()),             // 0x248 pixel shader depth order
    (83, copy_texture_region_x as *const ()),     // 0x298
    (84, copy_resource_x as *const ()),           // 0x2a0
    (124, ignored_state as *const ()),            // 0x3e0 shading rate
    (127, state::dispatch_mesh as *const ()),     // 0x3f8 mesh dispatch
];
/// The rest of [`METHODS`], kept apart only to stay readable.
const MORE_METHODS: [(usize, *const ()); 9] = [
    (28, begin_query as *const ()),            // 0xe0 BeginQuery
    (29, end_query as *const ()),              // 0xe8 EndQuery
    (30, resolve_queries as *const ()),        // 0xf0
    (78, dispatch_x as *const ()),             // 0x270
    (98, state::dispatch_mesh_x as *const ()), // 0x310
    (99, driver_hint as *const ()),            // 0x318
    // Pipeline syncs, 0x408 and 0x410 (0x418 and 0x420 on newer lists):
    // a cache action, a wait for earlier work.
    (129, sync_cache as *const ()),
    (130, sync_wait as *const ()),
    (137, reset_x as *const ()), // 0x448
];

/// Newer titles' lists have two more methods in the console part of the
/// base list, after the clears (0x198/0x1a0 as before) and before
/// ExecuteIndirect, which moved from 0x1d8 to 0x1e8: every slot from 0x1d8
/// on is two later (taken here as starting exactly at 0x1d8). Inferred from
/// The title's call shapes: ExecuteIndirect 0x1e8, bottom-of-pipe
/// writes 0x238/0x240, waits 0x248/0x250, depth bounds 0x230, shading rate
/// 0x3f0/0x400, syncs 0x418/0x420, ResetX 0x458 (asserts on failure).
const fn newer_slot(slot: usize) -> usize {
    if slot >= 59 { slot + 2 } else { slot }
}

/// Methods only newer titles' lists have. 0x490: the enhanced barrier
/// `(group count, groups)`, with 16-byte groups `(type, count, barriers)`
/// and 40-byte buffer barriers (title+0x95e0 builds them). 0x470 `(u64)`:
/// the quad sample mask, sixteen bits of sample enables for each pixel of a
/// 2 x 2 quad, in place of the pipeline's sample mask until the next
/// pipeline set; the title sends it from its state flush before a draw, and
/// fades entities and cross-fades levels of detail with it.
/// Kept by the draw state
/// (`crate::draw::State::set_quad_mask`), which draws with a pipeline's
/// variant that kills the pixels it leaves out.
const NEWER_METHODS: [(usize, *const ()); 3] = [
    (142, state::quad_mask as *const ()),
    (146, barrier_groups as *const ()),
    (148, allocate_upload as *const ()),
];

const fn list_table(newer: bool) -> [*const (); 160] {
    let mut f = object::d3d12_object(object::missing_table::<LIST, 160>());
    let mut i = 0;
    while i < METHODS.len() + MORE_METHODS.len() {
        let (slot, method) = if i < METHODS.len() {
            METHODS[i]
        } else {
            MORE_METHODS[i - METHODS.len()]
        };
        f[if newer { newer_slot(slot) } else { slot }] = method;
        i += 1;
    }
    let mut i = 0;
    while newer && i < NEWER_METHODS.len() {
        f[NEWER_METHODS[i].0] = NEWER_METHODS[i].1;
        i += 1;
    }
    f
}

/// Every slot up to the limit exists and logs, for the methods newer
/// titles add.
static LIST_FUNCTIONS: Table<160> = Table(list_table(false));
static NEWER_LIST_FUNCTIONS: Table<160> = Table(list_table(true));

pub mod thin;

#[cfg(test)]
mod wait_tests;

#[cfg(test)]
mod spec_guard_tests {
    use super::{
        ResolveDispatch, dsv_clear_flags, indirect_buffer_address, indirect_record_bytes, resolve_dispatch,
        resolve_range_fits, same_subresource_copy_conflicts,
    };
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

    // The resolve tests: ported from larpcity/larp #6862 (ExzoTikStyle).
    fn resolve_texture(width: u64, height: u32, mips: u16, slices: u16, samples: u32) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: width,
            Height: height,
            MipLevels: mips,
            DepthOrArraySize: slices,
            SampleDesc: DXGI_SAMPLE_DESC { Count: samples, Quality: 0 },
            ..Default::default()
        }
    }

    fn region(right: i32, bottom: i32) -> Result<ResolveDispatch, &'static str> {
        Ok(ResolveDispatch::Region(RECT { left: 0, top: 0, right, bottom }))
    }

    #[test]
    fn resolve_clips_equal_bases_to_the_selected_mip() {
        let dst = resolve_texture(257, 3, 4, 3, 1);
        let src = resolve_texture(257, 3, 1, 3, 4);
        // Four mips per slice, three slices per plane: plane 1, slice 2, mip 2.
        assert_eq!(resolve_dispatch(&dst, [4, 3, 2], 22, &src, [1, 3, 2], 5), region(64, 1));
        assert_eq!(resolve_dispatch(&dst, [4, 3, 2], 24, &src, [1, 3, 2], 5), Err("subresource index out of range"));
        assert_eq!(resolve_dispatch(&dst, [4, 3, 2], 22, &src, [1, 3, 2], 6), Err("subresource index out of range"));
    }

    #[test]
    fn resolve_uses_region_for_matching_mips_of_different_bases() {
        let dst = resolve_texture(512, 256, 3, 2, 1);
        let src = resolve_texture(256, 128, 1, 2, 4);
        // Slice 1, mip 1 of the destination matches slice 1 of the MSAA source.
        assert_eq!(resolve_dispatch(&dst, [3, 2, 1], 4, &src, [1, 2, 1], 1), region(256, 128));
    }

    #[test]
    fn resolve_uses_full_for_matching_bases_and_selected_slices() {
        let dst = resolve_texture(512, 256, 3, 3, 1);
        let src = resolve_texture(512, 256, 1, 3, 4);
        assert_eq!(resolve_dispatch(&dst, [3, 3, 1], 6, &src, [1, 3, 1], 1), Ok(ResolveDispatch::Full));
    }

    #[test]
    fn resolve_uses_region_for_different_array_sizes() {
        let dst = resolve_texture(128, 64, 1, 1, 1);
        let src = resolve_texture(128, 64, 1, 2, 4);
        assert_eq!(resolve_dispatch(&dst, [1, 1, 1], 0, &src, [1, 2, 1], 1), region(128, 64));
    }

    #[test]
    fn resolve_clips_each_axis_to_the_smaller_extent() {
        let dst = resolve_texture(256, 64, 1, 1, 1);
        let src = resolve_texture(128, 128, 1, 1, 4);
        assert_eq!(resolve_dispatch(&dst, [1; 3], 0, &src, [1; 3], 0), region(128, 64));
    }

    #[test]
    fn resolve_requires_msaa_to_single_sample_2d_textures() {
        use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE3D;

        let dst = resolve_texture(128, 64, 1, 1, 1);
        let src = resolve_texture(128, 64, 1, 1, 4);
        let volume_dst = D3D12_RESOURCE_DESC { Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, ..dst };
        let volume_src = D3D12_RESOURCE_DESC { Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, ..src };
        let dispatch = |to, from| resolve_dispatch(to, [1; 3], 0, from, [1; 3], 0);
        assert_eq!(dispatch(&dst, &src), Ok(ResolveDispatch::Full));
        assert_eq!(dispatch(&volume_dst, &src), Err("non-Texture2D resource"));
        assert_eq!(dispatch(&dst, &volume_src), Err("non-Texture2D resource"));
        assert_eq!(dispatch(&dst, &dst), Err("invalid MSAA sample counts"));
        assert_eq!(dispatch(&src, &src), Err("invalid MSAA sample counts"));
    }

    #[test]
    fn resolve_rejects_extents_outside_rect_range_before_clipping() {
        let dst = resolve_texture(128, 64, 1, 1, 1);
        let src = resolve_texture(128, 64, 1, 1, 4);
        let wide = resolve_texture(i32::MAX as u64 + 1, 64, 1, 1, 1);
        let tall = resolve_texture(128, i32::MAX as u32 + 1, 1, 1, 4);
        let dispatch = |to, from| resolve_dispatch(to, [1; 3], 0, from, [1; 3], 0);
        assert_eq!(dispatch(&dst, &src), Ok(ResolveDispatch::Full));
        assert_eq!(dispatch(&wide, &src), Err("resolve extent overflow"));
        assert_eq!(dispatch(&dst, &tall), Err("resolve extent overflow"));
    }

    #[test]
    fn same_subresource_copy_conflicts_enforces_subresource_and_box_overlap() {
        // Different subresources on the same resource never conflict.
        assert!(!same_subresource_copy_conflicts(1, 0, 0, 0, 0, None));
        assert!(!same_subresource_copy_conflicts(1, 0, 0, 0, 0, Some([0, 0, 0, 64, 64, 1])));

        // Same subresource: full-subresource copy (None) or degenerate boxes must be skipped.
        assert!(same_subresource_copy_conflicts(0, 0, 0, 0, 0, None));
        assert!(same_subresource_copy_conflicts(0, 0, 64, 0, 0, None));
        assert!(same_subresource_copy_conflicts(0, 0, 64, 0, 0, Some([0, 0, 0, 0, 16, 1])));
        assert!(same_subresource_copy_conflicts(0, 0, 64, 0, 0, Some([8, 0, 0, 4, 16, 1])));
        assert!(same_subresource_copy_conflicts(0, 0, 0, 64, 0, Some([0, 16, 0, 16, 16, 1])));
        assert!(same_subresource_copy_conflicts(0, 0, 0, 0, 1, Some([0, 0, 2, 16, 16, 1])));

        // Same subresource: non-overlapping atlas/tile blits along X, Y, Z, and reverse order.
        assert!(!same_subresource_copy_conflicts(0, 0, 64, 0, 0, Some([0, 0, 0, 64, 64, 1])));
        assert!(!same_subresource_copy_conflicts(0, 0, 0, 64, 0, Some([0, 0, 0, 64, 64, 1])));
        assert!(!same_subresource_copy_conflicts(0, 0, 0, 0, 1, Some([0, 0, 0, 64, 64, 1])));
        assert!(!same_subresource_copy_conflicts(0, 0, 0, 0, 0, Some([64, 0, 0, 128, 64, 1])));

        // Same subresource: overlapping boxes on all three axes.
        assert!(same_subresource_copy_conflicts(0, 0, 0, 0, 0, Some([0, 0, 0, 64, 64, 1])));
        assert!(same_subresource_copy_conflicts(0, 0, 32, 32, 0, Some([0, 0, 0, 64, 64, 1])));
        assert!(same_subresource_copy_conflicts(0, 0, 0, 0, 0, Some([32, 32, 0, 96, 96, 1])));

        // High coordinates near u32::MAX must not wrap during dst_max computation.
        assert!(!same_subresource_copy_conflicts(
            0,
            0,
            u32::MAX - 2,
            0,
            0,
            Some([0, 0, 0, 8, 1, 1]),
        ));
        assert!(same_subresource_copy_conflicts(
            0,
            0,
            u32::MAX - 4,
            0,
            0,
            Some([u32::MAX - 8, 0, 0, u32::MAX, 1, 1]),
        ));
    }

    #[test]
    fn dsv_clear_flags_rejects_zero_and_keeps_depth_stencil_bits() {
        assert_eq!(dsv_clear_flags(0), None);
        assert_eq!(dsv_clear_flags(0x8000_0000), None);
        assert_eq!(dsv_clear_flags(0xFFFF_FFFC), None);
        assert_eq!(dsv_clear_flags(1), Some(1));
        assert_eq!(dsv_clear_flags(2), Some(2));
        assert_eq!(dsv_clear_flags(3), Some(3));
        assert_eq!(dsv_clear_flags(0xFFFF_FFFF), Some(3));
    }

    #[test]
    fn resolve_range_fits_rejects_unaligned_overflow_and_out_of_bounds() {
        assert!(resolve_range_fits(0, 4, 8, 32));
        assert!(resolve_range_fits(16, 2, 8, 32));
        assert!(resolve_range_fits(0, 1, 88, 88));
        assert!(resolve_range_fits(8, 0, 8, 8));
        assert!(!resolve_range_fits(4, 1, 8, 32));
        assert!(!resolve_range_fits(1, 1, 8, 32));
        assert!(!resolve_range_fits(7, 1, 8, 32));
        assert!(!resolve_range_fits(24, 2, 8, 32));
        assert!(!resolve_range_fits(u64::MAX - 7, 1, 8, u64::MAX));
        assert!(!resolve_range_fits(0, u64::MAX, 88, u64::MAX));
    }

    #[test]
    fn indirect_record_bytes_validates_stride_alignment_and_max() {
        assert_eq!(indirect_record_bytes(&[[0, 0, 0, 0]], 16, 4), Some(64));
        assert_eq!(indirect_record_bytes(&[[0, 0, 0, 0]], 24, 2), Some(48));
        assert_eq!(indirect_record_bytes(&[[1, 0, 0, 0]], 20, 2), Some(40));
        assert_eq!(indirect_record_bytes(&[[2, 0, 0, 0]], 12, 3), Some(36));
        assert_eq!(indirect_record_bytes(&[[10, 0, 0, 0]], 12, 2), Some(24));
        assert_eq!(indirect_record_bytes(&[[105, 0, 0, 0]], 16, 1), Some(16));
        // Zero max, too-small stride, unaligned stride, empty/multi-arg, or unsupported kind.
        assert_eq!(indirect_record_bytes(&[[0, 0, 0, 0]], 16, 0), None);
        assert_eq!(indirect_record_bytes(&[[1, 0, 0, 0]], 16, 1), None);
        assert_eq!(indirect_record_bytes(&[[2, 0, 0, 0]], 8, 1), None);
        assert_eq!(indirect_record_bytes(&[[0, 0, 0, 0]], 18, 1), None);
        assert_eq!(indirect_record_bytes(&[], 16, 1), None);
        assert_eq!(indirect_record_bytes(&[[0, 0, 0, 0], [1, 0, 0, 0]], 32, 1), None);
        assert_eq!(indirect_record_bytes(&[[99, 0, 0, 0]], 16, 1), None);
    }

    #[test]
    fn indirect_buffer_address_checks_alignment_width_and_overflow() {
        assert_eq!(indirect_buffer_address(0x1000, 64, 16, 32), Some(0x1010));
        assert_eq!(indirect_buffer_address(0x1000, 64, 32, 32), Some(0x1020));
        assert_eq!(indirect_buffer_address(0x1000, 64, 0, 0), None);
        assert_eq!(indirect_buffer_address(0x1000, 64, 2, 16), None);
        assert_eq!(indirect_buffer_address(0x1000, 64, 48, 32), None);
        assert_eq!(indirect_buffer_address(u64::MAX - 8, 64, 16, 16), None);
        assert_eq!(indirect_buffer_address(0x1000, 64, u64::MAX, 4), None);
    }
}
