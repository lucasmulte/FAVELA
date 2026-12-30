//! The title's graphics heap as one buffer in the card's memory, fed from
//! title memory at the moments the title states a range of it written.
//!
//! Title memory stays what the title reads and writes. The heap's title
//! buffer (the title's resource over its transient pool, frame heaps and
//! pools) gets one buffer in the card's memory, which shaders bind and
//! which is the layer's only copy of it (`crate::shadow`, the fed heap).
//! Its whole range goes up once when it is made ([`fill`]). After that the
//! title-side hooks call [`written`] with each range the title announces:
//! the bytes are taken from title memory into upload memory at once, on the
//! caller's thread, and a copy of them into the card buffer is queued. (With
//! `LARP_FEED_COPY_ASIDE` the bytes of the title's large write-backs are
//! taken by a thread of ours: `crate::feedaside`.)
//! Ahead of every host submission the copies queued so far go to the copy
//! queue (`crate::host`, `Host::copy_send`), and the submission's queue
//! waits for them (`Host::behind_copies`). Nothing comes back from the card
//! and nothing is compared: the card's own writes live in the card buffer
//! alone, and the ranges the card alone writes (the title's frame heaps 4
//! and 5, [`cards_own`]) are never a copy's destination.
//!
//! The feed knows nothing of the title's structures: the hooks turn the
//! title's calls into byte ranges.
//!
//! The feed's lock protects what the feed holds; upload memory is made with
//! no lock held, since every submission takes the lock, and the range it
//! was made for is worked out again under the lock before it is cut
//! (`Feed`).
//!
//! Diagnostics builds, `LARP_HEAP_CHECK=1`: the feed keeps a model in
//! the PC's memory of every byte it queued, the first fill's included, and
//! at each flip ([`flipped`]) compares title memory with it over the heap's
//! range but the transient pool ([`transient_pool`]), whose pages of
//! contexts still recording differ rightly. A difference is a CPU write no
//! announcement carried; one in the card's own ranges is a CPU write where
//! the design has the CPU write nothing. And at each list's submission
//! ([`Reads`]) it compares title memory with the model over the ranges of
//! the heap the list's binds read, the transient pool's included: a
//! difference there is bytes a list is sent to read that had not gone up
//! as they are, announced after the list or written after their
//! announcement.
//!
//! Such a difference is one of three things, which the submission alone
//! cannot tell apart: bytes the title wrote for the list's frame and
//! announced only after the submission (the card is stale for the list);
//! bytes inside a wide view that no shader of the list reads; bytes the
//! title already wrote for a later frame, or a list submitted late (a part
//! a queue held behind a wait). So each differing range is said with the
//! list's host queue, whether it is a released part, how many frame-heap
//! flips lie between the recording of its binds and its submission, the
//! program whose bind asked and the runs of differing bytes in it (where in
//! a view they lie); and it is followed ([`Follow`]) to the announcements
//! that cover its runs afterwards: which announcement, before the list's
//! flight landed or by which flip, and whether it carried the bytes the
//! list was sent beside, or never within [`FOLLOW_FLIPS`] flips.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::{CopyClass, CopyUp};
use crate::shadow::Shadow;
use crate::staging::{Made, Piece, Staging, Want};

/// What the title's announcement was (for the counts only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A cache write-back of cached heap memory.
    WriteBack,
    /// The frame heaps' flip: what was allocated after the write-back job.
    Flip,
    /// A transient page released.
    TransientRelease,
    /// A kept transient page at a kick, up to its cursor.
    TransientKick,
    /// A transient page its context retired and still holds, at the enqueue
    /// of lists that read it.
    TransientRetired,
    /// The material constants pool.
    Material,
    /// The record pool.
    RecordPool,
    /// The instance lists a view's finish job fills (frame heap 5).
    InstanceLists,
    /// A write of the layer's own, or a file/storage read, into title memory ([`layer_wrote`]).
    Layer,
}

#[cfg(feature = "diagnostics")]
impl Event {
    /// The announcement in words, for the check's lines.
    fn words(self) -> &'static str {
        match self {
            Event::WriteBack => "a cache write-back",
            Event::Flip => "the frame heaps' flip",
            Event::TransientRelease => "a transient release",
            Event::TransientKick => "a transient kick",
            Event::TransientRetired => "a retired transient page at an enqueue",
            Event::Material => "the material constants",
            Event::RecordPool => "the record pool",
            Event::InstanceLists => "a view's instance lists",
            Event::Layer => "a write of ours",
        }
    }
}

/// How many [`Event`]s there are.
const EVENTS: usize = 9;

/// Whether the title-side hooks are all in ([`hooked`]).
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Whether the heap is not fed: said once, at the first ask for its title
/// buffer that finds it cannot be ([`feeding`], [`refused`]).
static NOT_FED: AtomicBool = AtomicBool::new(false);

/// The title-side hooks are all in: announcements will come. Without this
/// the heap is not fed.
pub fn hooked() {
    HOOKED.store(true, Ordering::Relaxed);
}

/// Whether the heap is fed here (or is to be, once its title buffer is
/// asked for): otherwise a hook has nothing to tell.
pub fn on() -> bool {
    HOOKED.load(Ordering::Relaxed) && !NOT_FED.load(Ordering::Acquire)
}

/// A title buffer `[start, start + len)` of the graphics heap is asked for
/// a copy (`crate::shadow`): whether the heap is fed. Says once why not.
pub(crate) fn feeding(start: u64, len: u64) -> bool {
    if NOT_FED.load(Ordering::Acquire) {
        return false;
    }
    if made() {
        return true;
    }
    if !HOOKED.load(Ordering::Relaxed) {
        refused(
            start,
            len,
            "the heap events' hooks, the title's statements that a range of the heap is written, are not all in \
             for this build (`apps/larp` `heap_events`)",
        );
        return false;
    }
    if !crate::titleviews::shown(start as usize, len as usize) {
        refused(start, len, "the runtime's views do not show all of its memory");
        return false;
    }
    true
}

/// The heap is not fed from now on, for `why`: each title buffer in it has
/// a host copy of its own, as other title memory (said once).
pub(crate) fn refused(start: u64, len: u64, why: &str) {
    if !NOT_FED.swap(true, Ordering::AcqRel) {
        tracing::warn!("the title's graphics heap {start:#x}+{len:#x} is not fed, its buffers have host copies of their own: {why}");
    }
}

/// Whether the card buffer is made ([`fill`]).
pub(crate) fn made() -> bool {
    RANGE[1].load(Ordering::Acquire) != 0
}

/// A title buffer `[start, start + len)` of the graphics heap that the fed
/// heap does not hold has a host copy of its own beside it (said once: the
/// heap has one title buffer over all of it, and that is what is fed).
pub(crate) fn beside(start: u64, len: u64) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!(
            "the title's graphics heap: a title buffer {start:#x}+{len:#x} outside the fed heap's range has a host copy of its own (said once)"
        )
    });
}

/// A named part of the heap's title memory, `[from, to)`, for the check's
/// report ([`regions`]).
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub name: &'static str,
    pub from: usize,
    pub to: usize,
}

/// A copy queued: `len` bytes from `offset` of upload buffer `buffer` (cut
/// from arena `arena`, `crate::staging::Piece`), to offset `at` of the card
/// buffer.
pub(crate) struct Queued {
    pub(crate) buffer: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) arena: Option<usize>,
    pub(crate) at: u64,
    pub(crate) len: u64,
    /// With LARP_FEED_LANES ([`lanes`]): its ticket, its place in the one
    /// order of every staged write (0 otherwise, and for a send's own
    /// copies of small writes).
    pub(crate) order: u64,
    /// With LARP_FEED_COPY_ASIDE: the place of the last piece of its bytes
    /// among those left to the copier (`crate::feedaside`), which the send
    /// that takes it waits for ([`bytes_in`]). 0: its bytes are in.
    pub(crate) aside: u64,
}

/// The card buffer and what it is of.
struct Heap {
    /// Title memory `[start, end)`: the heap's title buffer.
    start: usize,
    end: usize,
    /// Its copy, the fed heap (`Shadow::fed`), which holds the card buffer.
    shadow: Arc<Shadow>,
}

/// What the feed holds, under one lock: an announcement takes its bytes and
/// queues its copy under it, so the copies are queued in the order the
/// bytes were taken, whatever threads announce.
///
/// The lock protects what the feed holds; the host's calls that make memory
/// (upload memory, `crate::staging`) are made with no lock held, since every
/// submission takes this lock ([`send`]). Where a range needs upload memory
/// not yet made, the announcement lets the lock go, has it made, takes the
/// lock again and goes on from that range ([`written`], [`fill`]).
struct Feed {
    heap: Option<Heap>,
    queued: Vec<Queued>,
    /// Cached CPU staging for small announcements, coalesced (overlaps
    /// deduplicated in write order and touching ranges merged) in `send()`.
    small_bytes: Vec<u8>,
    small_spans: Vec<SmallSpan>,
    staging: Staging,
    /// The ranges the card alone writes, `[from, to)`, sorted and apart
    /// ([`cards_own`]).
    cards_own: Vec<(usize, usize)>,
    /// The 64 KiB lines of the heap written directly since the last
    /// send's cut, one bit a line (LARP_HEAP_DIRECT; [`mark_direct`],
    /// [`cut_direct`]). Empty for a copy fed through the copy queue.
    direct_marks: Vec<u64>,
    /// With LARP_FEED_SPLIT ([`split`]): the next small write's sequence,
    /// and the bytes the lanes were given room for, since the last send.
    lane_seq: u64,
    lane_bytes: usize,
    /// The heap's named parts ([`regions`]), for the check's report.
    #[cfg(feature = "diagnostics")]
    regions: Vec<Region>,
    /// With the check ([`check_on`]): the heap's bytes as the feed queued
    /// them, from the heap's start.
    #[cfg(feature = "diagnostics")]
    model: Option<Vec<u8>>,
    /// With the check: the differing ranges of lists' reads being followed
    /// to the announcements that cover them.
    #[cfg(feature = "diagnostics")]
    follow: Follow,
}

static FEED: Mutex<Feed> = Mutex::new(Feed {
    heap: None,
    queued: Vec::new(),
    small_bytes: Vec::new(),
    small_spans: Vec::new(),
    staging: Staging::new("upload memory of the fed graphics heap", uploads_made),
    cards_own: Vec::new(),
    direct_marks: Vec::new(),
    lane_seq: 0,
    lane_bytes: 0,
    #[cfg(feature = "diagnostics")]
    regions: Vec::new(),
    #[cfg(feature = "diagnostics")]
    model: None,
    #[cfg(feature = "diagnostics")]
    follow: Follow::new(),
});

/// Reusable cleared staging buffers for `small_bytes` / `small_spans` to avoid
/// per-send heap reallocations.
static SPARE_SMALL: Mutex<(Vec<u8>, Vec<SmallSpan>)> = Mutex::new((Vec::new(), Vec::new()));

/// K5 uses SPLIT's locked admission and private capture, never the independent
/// LANES ticket domain. SPLIT applies the usual model/direct/wide exclusions.
fn k5() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_FEED_K5");
        let on = asked && split() && !lanes();
        if asked {
            tracing::info!(target: "larp_gpu::host", on, "segmented feed (LARP_FEED_K5)");
        }
        on
    })
}

// Reuse the two existing SPLIT budgets (private + shared) as one bounded
// private budget. On exhaustion the WC copy itself becomes an order barrier.
fn lane_room(k5: bool, behind: bool, used: usize, n: usize) -> bool {
    let limit = if k5 { 2 * SMALL_BATCH_MAX } else { SMALL_BATCH_MAX };
    (k5 || !behind) && n <= SMALL_LIMIT && used <= limit - n
}

/// Whether the feed's plain path stages and sends the writes, none of the switches that lay them
/// another way (what `crate::feedrepeats` follows).
pub(crate) fn plain() -> bool {
    !lanes() && !split() && !k5() && !ahead() && !coalesce_wide() && !crate::perf_flags::heap_direct()
}

/// `LARP_FEED_SPLIT=1` (off unless asked for, read once): a small
/// announcement takes, under the feed's lock, only its place in the order
/// (a sequence) and its room in the batch; its bytes are read from title
/// memory into a staging lane of the announcing thread's own after the
/// feed's lock is let go, the lane's own lock held from before ([`written`]).
/// A send takes every lane's lock in turn under the feed's lock
/// ([`drain_lanes`]), so every sequence handed out before it is in its lane
/// with its bytes when the send takes them, and the small writes then
/// coalesce by sequence as before ([`small_runs`]). A sequence is handed out
/// after the sequences before it, and its bytes are read after that, so
/// where writes overlap the latest bytes win, as with the bytes read under
/// the feed's lock. Not with the check, `LARP_HEAP_COALESCE_WIDE` or
/// `LARP_HEAP_DIRECT`, which keep the staged writes in the feed itself.
fn split() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_FEED_SPLIT") || larp_core::switch::on("LARP_FEED_K5");
        #[cfg(feature = "diagnostics")]
        let checking = check_on();
        #[cfg(not(feature = "diagnostics"))]
        let checking = false;
        let on = asked && !checking && !coalesce_wide() && !crate::perf_flags::heap_direct();
        tracing::info!(
            target: "larp_gpu::host",
            on,
            asked,
            "the fed graphics heap: small writes read into lanes of their threads' own, outside the feed's lock (LARP_FEED_SPLIT)"
        );
        on
    })
}

/// A title thread's small writes staged since the last send
/// (LARP_FEED_SPLIT, [`split`]), and cleared vectors to swap in at a send.
struct Lane {
    bytes: Vec<u8>,
    spans: Vec<SmallSpan>,
    spare: (Vec<u8>, Vec<SmallSpan>),
}

type LaneRef = Arc<Mutex<Lane>>;

/// Every lane made (one a thread that announced).
static LANES: Mutex<Vec<LaneRef>> = Mutex::new(Vec::new());

thread_local! {
    static LANE: std::cell::OnceCell<LaneRef> = const { std::cell::OnceCell::new() };
}

/// This thread's lane, made and listed at its first ask (with no lock but
/// the list's held).
fn my_lane() -> LaneRef {
    LANE.with(|cell| {
        cell.get_or_init(|| {
            let lane = Arc::new(Mutex::new(Lane {
                bytes: Vec::new(),
                spans: Vec::new(),
                spare: (Vec::new(), Vec::new()),
            }));
            LANES.lock().unwrap_or_else(|e| e.into_inner()).push(lane.clone());
            lane
        })
        .clone()
    })
}

fn lock_lane(lane: &LaneRef) -> std::sync::MutexGuard<'_, Lane> {
    lane.lock().unwrap_or_else(|e| e.into_inner())
}

/// A lane's writes taken by a send: the lane, its bytes and its spans.
type TakenLane = (LaneRef, Vec<u8>, Vec<SmallSpan>);

/// At a send, under the feed's lock: every lane's staged writes, their
/// vectors swapped for the lane's spares (each lane's lock taken in turn:
/// an announcement holding its lane is reading its bytes, and the send
/// waits for them); the sequences begin again.
fn drain_lanes(feed: &mut Feed) -> Vec<TakenLane> {
    feed.lane_seq = 0;
    feed.lane_bytes = 0;
    // (With LARP_FEED_LANES the lanes are the tickets': [`gather`].)
    if !split() || lanes() {
        return Vec::new();
    }
    let lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for lane in lanes.iter() {
        let mut l = lock_lane(lane);
        if l.spans.is_empty() {
            continue;
        }
        let (bytes, spans) = std::mem::take(&mut l.spare);
        let bytes = std::mem::replace(&mut l.bytes, bytes);
        let spans = std::mem::replace(&mut l.spans, spans);
        out.push((lane.clone(), bytes, spans));
    }
    out
}

/// With the feed's lock let go: the lanes' writes joined to `bytes` and
/// `spans` (their offsets moved), and the lanes' vectors given back,
/// cleared, as their spares.
fn join_lanes(taken: Vec<TakenLane>, bytes: &mut Vec<u8>, spans: &mut Vec<SmallSpan>) {
    for (lane, mut b, mut sp) in taken {
        let base = bytes.len();
        bytes.extend_from_slice(&b);
        spans.extend(sp.iter().map(|&(at, off, len, seq)| (at, off + base, len, seq)));
        b.clear();
        sp.clear();
        let mut l = lock_lane(&lane);
        if l.spare.0.capacity() < b.capacity() {
            l.spare.0 = b;
        }
        if l.spare.1.capacity() < sp.capacity() {
            l.spare.1 = sp;
        }
    }
}

/// `LARP_FEED_LANES=1` (off unless asked for, read once): a small
/// announcement (up to [`LANE_SMALL`], once the heap's range is known) does
/// not take the feed's lock at all. It takes a ticket from one counter of
/// the whole feed ([`Lanes::ticket`]) and reads its bytes into a lane of the
/// announcing thread's own, under that lane's lock alone ([`Lanes::announce`]).
/// Every other staged write takes a ticket from the same counter, under the
/// feed's lock: the small writes that fall back to it and the larger copies
/// ([`Queued::order`]). A ticket is always had before its bytes are read, so
/// of two writes of the same bytes the one with the later ticket read them
/// after the other's announcement began, and a send lays the writes in
/// ticket order ([`gather`], [`in_ticket_order`]): the later ticket lands
/// last. So a small write no longer takes the upload-memory path just
/// because a larger copy waits ahead of it.
///
/// The lanes of `LARP_FEED_SPLIT` are implied: with this on, the bytes of
/// small writes are staged in their threads' lanes outside the feed's lock
/// whether or not that switch is asked for, and its sequences under the
/// feed's lock are not used. Not with the check, `LARP_HEAP_COALESCE_WIDE`
/// or `LARP_HEAP_DIRECT`, as `LARP_FEED_SPLIT`. `LARP_FEED_AHEAD` gives way
/// to it unless `LARP_FEED_LANES_AHEAD` asks for both ([`lanes_ahead`]).
///
/// Ported from Kelvaroq (GPL-3.0-or-later),
/// engine/crates/kelvaroq-gpu/src/memory/fed_heap/lanes.rs (adapted: the
/// lanes feed FAVELA's `small_runs`, the card's own ranges wait for the
/// announcements in flight, and no hole between writes is bridged). A wait
/// for a lane has no limit and gives nothing up, as a wait for the feed's
/// lock has none: past [`LANE_WAIT_MOST`] it only warns and turns the lanes
/// off for the run.
fn lanes() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_FEED_LANES");
        #[cfg(feature = "diagnostics")]
        let checking = check_on();
        #[cfg(not(feature = "diagnostics"))]
        let checking = false;
        let on = asked && !checking && !coalesce_wide() && !crate::perf_flags::heap_direct();
        tracing::info!(
            target: "larp_gpu::host",
            on,
            asked,
            "the fed graphics heap: small writes announced by ticket in lanes of their threads' own, without the feed's lock (LARP_FEED_LANES)"
        );
        on
    })
}

/// The largest announcement a lane takes without the feed's lock: what the
/// small path under the feed's lock takes ([`SMALL_LIMIT`]), so the lanes
/// cover what `LARP_FEED_SPLIT`'s did.
const LANE_SMALL: usize = SMALL_LIMIT;
/// The most bytes a lane holds between two sends, a small batch's
/// ([`SMALL_BATCH_MAX`]): past it an announcement takes the path under the
/// feed's lock.
const LANE_MOST: usize = SMALL_BATCH_MAX;
/// A lane's `busy` while its thread is about to take a ticket.
const LANE_PENDING: u64 = u64::MAX;
/// How often an announcement tries again when the card's own ranges change
/// under it, before it takes the path under the feed's lock.
const LANE_ATTEMPTS: usize = 4;
/// A wait for a lane: spins, then yields, then sleeps on the lane's word.
const LANE_SPINS: u32 = 512;
const LANE_YIELDS: u32 = 64;
const LANE_SLEEP_MS: u32 = 50;
/// How long a send or a change of the card's own ranges waits for one lane
/// before it says so (an announcement copies at most [`LANE_SMALL`] bytes:
/// tens of microseconds). Past it the wait is counted, warned of once, and
/// the lanes are off for the run ([`Lanes::past_limit`]); the wait itself
/// goes on, and nothing is given up.
const LANE_WAIT_MOST: std::time::Duration = std::time::Duration::from_millis(250);

/// Small writes staged in the order their tickets were had: the bytes, and
/// per write its offset from the heap's start, its offset in the bytes, its
/// length and its ticket. (The shape a send joins: bytes and spans with a
/// `u64` order.)
#[derive(Default)]
struct Batch {
    bytes: Vec<u8>,
    spans: Vec<SmallSpan>,
}

impl Batch {
    const fn new() -> Batch {
        Batch { bytes: Vec::new(), spans: Vec::new() }
    }

    /// The writes with a ticket of `cut` or later move to `rest` (appended,
    /// their offsets moved); those before `cut` stay. How many moved. The
    /// writes lie in ticket order, and their bytes in the same order.
    /// Ported from Kelvaroq (GPL-3.0-or-later),
    /// engine/crates/kelvaroq-gpu/src/memory/fed_heap/lanes.rs (adapted).
    fn split(&mut self, cut: u64, rest: &mut Batch) -> usize {
        let keep = self.spans.partition_point(|s| s.3 < cut);
        let Some(first) = self.spans.get(keep) else { return 0 };
        let base = first.1;
        let to = rest.bytes.len();
        rest.bytes.extend_from_slice(&self.bytes[base..]);
        rest.spans.extend(self.spans[keep..].iter().map(|&(at, off, len, ticket)| (at, off - base + to, len, ticket)));
        let moved = self.spans.len() - keep;
        self.spans.truncate(keep);
        self.bytes.truncate(base);
        moved
    }

    /// Its writes appended to `to` (their offsets moved), and itself cleared.
    fn join_into(&mut self, to: &mut Batch) {
        let base = to.bytes.len();
        to.bytes.extend_from_slice(&self.bytes);
        to.spans.extend(self.spans.iter().map(|&(at, off, len, ticket)| (at, off + base, len, ticket)));
        self.clear();
    }

    fn clear(&mut self) {
        self.bytes.clear();
        self.spans.clear();
    }
}

/// A lane's counts since the last frame line: per [`Event`], copies staged
/// and their bytes; announcements refused in part (the card's own memory)
/// and those bytes; announcements taken and their bytes; announcements that
/// fell back to the feed's lock, the lane full, the card's own ranges
/// changing, and the lanes off.
const LANE_COUNTS: usize = 2 * EVENTS + 7;
const LC_REFUSED: usize = 2 * EVENTS;
const LC_TAKEN: usize = 2 * EVENTS + 2;
const LC_CAPPED: usize = 2 * EVENTS + 4;
const LC_CHANGED: usize = 2 * EVENTS + 5;
const LC_OFF: usize = 2 * EVENTS + 6;

/// A title thread's lane (LARP_FEED_LANES, [`lanes`]): the small writes it
/// announced since the last send that took them, in ticket order. `busy` is
/// 0, [`LANE_PENDING`] while the thread is about to take a ticket, or the
/// ticket whose bytes it is reading into the lane; a send and a change of
/// the card's own ranges wait on it. On lines of its own, so the threads'
/// lanes share none.
/// Ported from Kelvaroq (GPL-3.0-or-later),
/// engine/crates/kelvaroq-gpu/src/memory/fed_heap/lanes.rs (adapted).
#[repr(align(128))]
struct TicketLane {
    busy: AtomicU64,
    /// Threads asleep on `busy`.
    sleepers: AtomicU32,
    /// Its thread ended: another thread may take it over.
    gone: AtomicBool,
    batch: Mutex<Batch>,
    counts: [AtomicU64; LANE_COUNTS],
}

impl TicketLane {
    const fn new() -> TicketLane {
        TicketLane {
            busy: AtomicU64::new(0),
            sleepers: AtomicU32::new(0),
            gone: AtomicBool::new(false),
            batch: Mutex::new(Batch::new()),
            counts: [const { AtomicU64::new(0) }; LANE_COUNTS],
        }
    }

    fn batch(&self) -> std::sync::MutexGuard<'_, Batch> {
        self.batch.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn count(&self, at: usize, n: u64) {
        self.counts[at].fetch_add(n, Ordering::Relaxed);
    }

    /// Whoever sleeps on `busy` looks at it again.
    fn wake(&self) {
        if self.sleepers.load(Ordering::SeqCst) != 0 {
            crate::fence::wake_address(self.busy.as_ptr().cast());
        }
    }

    /// The announcement is over (or stepped back): `busy` is 0, and whoever
    /// sleeps on it is woken.
    fn idle(&self) {
        self.busy.store(0, Ordering::SeqCst);
        self.wake();
    }

    /// Waits while `blocks(busy)`, with no limit: spins, yields, then sleeps
    /// on the word (woken by [`TicketLane::idle`] and when the ticket is
    /// had, or after [`LANE_SLEEP_MS`]). Nothing is given up: the wait ends
    /// when the lane's thread goes on, as a wait for the feed's lock held
    /// by a stopped thread does. `past` is called once if the wait passes
    /// [`LANE_WAIT_MOST`] (the caller warns and turns the lanes off), and
    /// the wait goes on. Whether it waited at all.
    fn wait(&self, blocks: impl Fn(u64) -> bool, past: impl FnOnce()) -> bool {
        let (mut spun, mut yielded, mut waited) = (0u32, 0u32, false);
        let mut since: Option<std::time::Instant> = None;
        let mut past = Some(past);
        loop {
            let busy = self.busy.load(Ordering::SeqCst);
            if !blocks(busy) {
                return waited;
            }
            waited = true;
            if spun < LANE_SPINS {
                std::hint::spin_loop();
                spun += 1;
            } else if yielded < LANE_YIELDS {
                std::thread::yield_now();
                yielded += 1;
            } else {
                let since = *since.get_or_insert_with(std::time::Instant::now);
                if past.is_some() && since.elapsed() >= LANE_WAIT_MOST {
                    if let Some(past) = past.take() {
                        past();
                    }
                }
                self.sleepers.fetch_add(1, Ordering::SeqCst);
                let busy = self.busy.load(Ordering::SeqCst);
                if blocks(busy) {
                    // SAFETY: `busy` is a live 8-byte word of a lane never
                    // freed, compared with the 8-byte value read from it.
                    unsafe {
                        crate::fence::wait_on_own_address(
                            self.busy.as_ptr().cast(),
                            (&raw const busy).cast(),
                            size_of::<u64>(),
                            LANE_SLEEP_MS,
                        );
                    }
                }
                self.sleepers.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}

/// An announcement in flight in a lane: its `busy` goes back to 0 (and its
/// sleepers are woken) when this is dropped, on every return and also if
/// the copy panics, so no send or change of the card's own ranges is left
/// waiting on it.
struct InFlight<'a>(&'a TicketLane);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.idle();
    }
}

/// `[from, to)` without the ranges in `skip` (sorted and apart), in order,
/// as [`outside`] gives them, with no vector made.
struct Outside<'a> {
    at: usize,
    to: usize,
    skip: &'a [(usize, usize)],
}

impl<'a> Outside<'a> {
    fn new(from: usize, to: usize, skip: &'a [(usize, usize)]) -> Outside<'a> {
        Outside { at: from, to, skip }
    }
}

impl Iterator for Outside<'_> {
    type Item = (usize, usize);

    fn next(&mut self) -> Option<(usize, usize)> {
        while self.at < self.to {
            let Some((&(a, b), rest)) = self.skip.split_first() else {
                let piece = (self.at, self.to);
                self.at = self.to;
                return Some(piece);
            };
            if a >= self.to {
                self.skip = &[];
                continue;
            }
            self.skip = rest;
            if b <= self.at {
                continue;
            }
            let from = self.at;
            self.at = b;
            if a > from {
                return Some((from, a));
            }
        }
        None
    }
}

/// Why an announcement left its lane for the path under the feed's lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fell {
    /// The lane holds [`LANE_MOST`] bytes.
    Capped,
    /// The card's own ranges are changing.
    Changed,
    /// The lanes are off for the run ([`Lanes::past_limit`]).
    Off,
}

/// The card's own ranges as a thread last saw them, and their generation;
/// and the ticket of the last write the thread's lane took.
struct OwnSeen {
    generation: u64,
    ranges: Option<Arc<[(usize, usize)]>>,
    ticket: u64,
}

impl OwnSeen {
    /// (An odd generation: none is ever seen as current, so the first
    /// announcement reads the ranges.)
    const fn new() -> OwnSeen {
        OwnSeen { generation: u64::MAX, ranges: None, ticket: 0 }
    }
}

/// The ticket counter on lines of its own: every announcing thread writes
/// it, and what lies beside it in [`Lanes`] is mostly read. (And
/// [`Lanes::marked`], which every announcing thread reads.)
#[repr(align(128))]
struct Padded(AtomicU64);

/// What the lanes share (LARP_FEED_LANES): the ticket counter, the card's
/// own ranges with their generation, the lanes made, and the sends' lock.
/// One for the feed ([`TICKETS`]); the tests make their own.
struct Lanes {
    /// The next ticket (from 1): one order for every staged write, in a
    /// lane or under the feed's lock.
    ticket: Padded,
    /// With the packer beside the lanes: the cut of the last taking, or the
    /// ticket of the announcement that asked for a round since
    /// ([`Lanes::round_due`]).
    marked: Padded,
    /// The generation of `own`: odd while the ranges change
    /// ([`Lanes::own_change`]).
    own_gen: AtomicU64,
    /// The card's own ranges, sorted and apart, as the lanes read them
    /// (the same as `Feed::cards_own` whenever `own_gen` is even).
    own: RwLock<Option<Arc<[(usize, usize)]>>>,
    /// Every lane made, never freed.
    lanes: Mutex<Vec<&'static TicketLane>>,
    /// One change of the card's own ranges at a time.
    changing: Mutex<()>,
    /// One send gathers at a time (not the feed's lock), and the cleared
    /// batches the sends swap in.
    sender: Mutex<Vec<Batch>>,
    /// Since the last frame line: lanes a send waited for, and the
    /// nanoseconds; announcements too large for a lane.
    waits: [AtomicU64; 2],
    large: AtomicU64,
    /// Set when a wait for a lane passed [`LANE_WAIT_MOST`]: no new
    /// announcement enters a lane ([`Lanes::past_limit`]). Nothing staged is
    /// dropped, and every wait still ends only when its lane's thread goes
    /// on. Cleared again at a frame line with no such wait since the one
    /// before ([`Lanes::settle`]): one long preemption does not turn the
    /// lanes off for the run.
    off: AtomicBool,
    /// Waits for a lane that passed [`LANE_WAIT_MOST`], since the start.
    past: AtomicU64,
    /// `past` at the last frame line ([`Lanes::settle`]).
    past_seen: AtomicU64,
    /// The warning of a wait past the limit was said (once per run).
    warned: AtomicBool,
}

/// The feed's lanes.
static TICKETS: Lanes = Lanes::new();

impl Lanes {
    const fn new() -> Lanes {
        Lanes {
            ticket: Padded(AtomicU64::new(1)),
            marked: Padded(AtomicU64::new(0)),
            own_gen: AtomicU64::new(0),
            own: RwLock::new(None),
            lanes: Mutex::new(Vec::new()),
            changing: Mutex::new(()),
            sender: Mutex::new(Vec::new()),
            waits: [const { AtomicU64::new(0) }; 2],
            large: AtomicU64::new(0),
            off: AtomicBool::new(false),
            past: AtomicU64::new(0),
            past_seen: AtomicU64::new(0),
            warned: AtomicBool::new(false),
        }
    }

    /// The next ticket.
    fn ticket(&self) -> u64 {
        self.ticket.0.fetch_add(1, Ordering::SeqCst)
    }

    /// The ticket counter as it is: a send's cut.
    fn cut(&self) -> u64 {
        self.ticket.0.load(Ordering::SeqCst)
    }

    /// With the packer beside the lanes ([`lanes_ahead`]): whether the
    /// announcement that had `ticket` asks for a round. One does each time
    /// `most` tickets went by since the last taking's cut or since the last
    /// that asked (0: none ever does). The word is written only then, and
    /// by one of the announcements that see it due.
    fn round_due(&self, ticket: u64, most: usize) -> bool {
        let last = self.marked.0.load(Ordering::Relaxed);
        most != 0
            && ticket.saturating_sub(last) >= most as u64
            && self.marked.0.compare_exchange(last, ticket, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }

    /// A round or a send takes everything before `cut`: the next round is
    /// due from there on ([`Lanes::round_due`]).
    fn taken_to(&self, cut: u64) {
        self.marked.0.fetch_max(cut, Ordering::Relaxed);
    }

    fn list(&self) -> std::sync::MutexGuard<'_, Vec<&'static TicketLane>> {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The lanes made so far, the list's lock let go: what a send or a
    /// change of the card's own ranges waits for with no lock of the lanes'
    /// held. Lanes are never freed; one made after this takes its first
    /// ticket after it (at a send's cut or later), and reads the card's own
    /// ranges after it (a change made the generation odd before this).
    fn snapshot(&self) -> Vec<&'static TicketLane> {
        self.list().clone()
    }

    /// A lane for a thread: one whose thread ended, if it is idle and
    /// empty, else a new one, listed and never freed.
    /// Ported from Kelvaroq (GPL-3.0-or-later),
    /// engine/crates/kelvaroq-gpu/src/memory/fed_heap/lanes.rs (adapted).
    fn register(&self) -> &'static TicketLane {
        let mut list = self.list();
        for &lane in list.iter() {
            if !lane.gone.load(Ordering::Acquire) {
                continue;
            }
            let Ok(batch) = lane.batch.try_lock() else { continue };
            if batch.spans.is_empty() && lane.busy.load(Ordering::SeqCst) == 0 {
                lane.gone.store(false, Ordering::Release);
                return lane;
            }
        }
        let lane: &'static TicketLane = Box::leak(Box::new(TicketLane::new()));
        list.push(lane);
        lane
    }

    /// A wait for a lane passed [`LANE_WAIT_MOST`] (`at`: where): counted,
    /// and the lanes are off for the run, so every later announcement takes
    /// the path under the feed's lock (said once, with a warning). Nothing
    /// is given up or dropped: the wait goes on until the lane's thread
    /// does, as a wait for the feed's lock held by a stopped thread would
    /// (the announcing thread takes no lock a send or a change holds
    /// between setting `busy` and clearing it, so the wait cannot hold the
    /// thread it waits for).
    fn past_limit(&self, at: &str) {
        self.past.fetch_add(1, Ordering::SeqCst);
        self.off.store(true, Ordering::SeqCst);
        if !self.warned.swap(true, Ordering::SeqCst) {
            tracing::warn!(
                target: "larp_gpu::host",
                at,
                "the fed heap's lanes: a wait for a lane passed {} ms (its thread stopped inside an announcement); the wait \
                 goes on, nothing is dropped, and the lanes are off until a frame line with no such wait: announcements \
                 take the path under the feed's lock meanwhile (LARP_FEED_LANES; said once)",
                LANE_WAIT_MOST.as_millis()
            );
        }
    }

    /// At each frame line: the lanes come back on if no wait passed
    /// [`LANE_WAIT_MOST`] since the line before. Safe at any time: no wait
    /// gives up, so lanes on or off never lose a write. Whether they were
    /// turned back on.
    fn settle(&self) -> bool {
        let past = self.past.load(Ordering::SeqCst);
        let before = self.past_seen.swap(past, Ordering::SeqCst);
        past == before && self.off.swap(false, Ordering::SeqCst)
    }

    /// Title bytes `[from, to)` of the heap that begins at `start`, announced
    /// in `lane` (the calling thread's) without the feed's lock: what of
    /// them lies outside the card's own ranges is read with `take` into the
    /// lane under one ticket. `Ok`: the bytes staged. `Err`: nothing was
    /// staged, and the announcement takes the path under the feed's lock.
    ///
    /// The order of the steps is what a send and a change of the card's own
    /// ranges rely on. `busy` is [`LANE_PENDING`] before the ticket is taken
    /// and the ticket after, until the bytes are in the lane: a send that
    /// read the counter as `cut` and then finds `busy` 0 or at `cut` or
    /// later knows every write of this lane before `cut` is in it. The
    /// generation is read before `busy` is set and again after: a change
    /// that made it odd and then found `busy` 0 knows this thread stages
    /// nothing more with the ranges of before.
    /// Ported from Kelvaroq (GPL-3.0-or-later),
    /// engine/crates/kelvaroq-gpu/src/memory/fed_heap/lanes.rs (adapted).
    fn announce(
        &self,
        lane: &TicketLane,
        seen: &mut OwnSeen,
        (start, from, to): (usize, usize, usize),
        event: Event,
        mut take: impl FnMut(usize, &mut Vec<u8>, usize),
    ) -> Result<usize, Fell> {
        for _ in 0..LANE_ATTEMPTS {
            if self.off.load(Ordering::Relaxed) {
                return Err(Fell::Off);
            }
            let generation = self.own_gen.load(Ordering::SeqCst);
            if generation & 1 != 0 {
                return Err(Fell::Changed);
            }
            if seen.generation != generation {
                seen.ranges = self.own.read().unwrap_or_else(|e| e.into_inner()).clone();
                seen.generation = generation;
            }
            lane.busy.store(LANE_PENDING, Ordering::SeqCst);
            // From here `busy` goes back to 0 when `flight` is dropped.
            let flight = InFlight(lane);
            let ticket = self.ticket();
            lane.busy.store(ticket, Ordering::SeqCst);
            // (A send asleep on the pending word goes on if this ticket is
            // at its cut or later.)
            lane.wake();
            if self.own_gen.load(Ordering::SeqCst) != generation {
                drop(flight);
                continue;
            }
            let mut batch = lane.batch();
            if batch.bytes.len() + (to - from) > LANE_MOST {
                drop(batch);
                drop(flight);
                return Err(Fell::Capped);
            }
            let (mut kept, mut pieces) = (0, 0);
            for (a, b) in Outside::new(from, to, seen.ranges.as_deref().unwrap_or(&[])) {
                let n = b - a;
                let off = batch.bytes.len();
                take(a, &mut batch.bytes, n);
                batch.spans.push(((a - start) as u64, off, n, ticket));
                kept += n;
                pieces += 1;
            }
            drop(batch);
            drop(flight);
            lane.count(2 * event as usize, pieces);
            lane.count(2 * event as usize + 1, kept as u64);
            lane.count(LC_TAKEN, 1);
            lane.count(LC_TAKEN + 1, kept as u64);
            if kept < to - from {
                lane.count(LC_REFUSED, 1);
                lane.count(LC_REFUSED + 1, (to - from - kept) as u64);
            }
            seen.ticket = ticket;
            return Ok(kept);
        }
        Err(Fell::Changed)
    }

    /// The card's own ranges become `joined` (sorted and apart); `set` puts
    /// them in the feed, under its lock. False, and nothing done, if they
    /// are `joined` already.
    ///
    /// Kelvaroq publishes the new ranges and sets the feed's at once. Here
    /// the change also waits for the announcements in flight, which closes
    /// a race of the lanes: an announcement that read the generation before
    /// it became odd, and found it unchanged after taking its ticket, is
    /// still reading bytes into its lane with the ranges of before, without
    /// the feed's lock; were the change to return meanwhile, bytes of a
    /// range the card now owns could be staged after the caller was told
    /// the feed refuses them, and their copy would later land over what the
    /// card wrote. So: the generation becomes odd (no new announcement
    /// enters a lane, and one between its two reads of the generation steps
    /// back); the new ranges are published; every lane is waited for until
    /// its `busy` is 0 (each holds at most the one announcement that passed
    /// its second read; none can pass it now), with no limit
    /// ([`TicketLane::wait`]) and with no lock of the lanes' held; then the
    /// feed's ranges are set under its lock and the generation becomes
    /// even. Under the feed's lock the ranges change as before, so an
    /// announcement on that path is either before the change or after it.
    fn own_change(&self, joined: &[(usize, usize)], set: impl FnOnce()) -> bool {
        let _one = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        if self.own.read().unwrap_or_else(|e| e.into_inner()).as_deref().unwrap_or(&[]) == joined {
            return false;
        }
        self.own_gen.fetch_add(1, Ordering::SeqCst);
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = Some(joined.into());
        for lane in self.snapshot() {
            lane.wait(|busy| busy != 0, || self.past_limit("a change of the card's own ranges"));
        }
        set();
        self.own_gen.fetch_add(1, Ordering::SeqCst);
        true
    }

    /// At a send, under the sends' lock and not the feed's: every lane's
    /// writes with a ticket before `cut` (the ticket counter, read by the
    /// caller before this) joined to `joined`; the writes at `cut` or later
    /// stay in their lanes. Each lane is waited for while its thread is
    /// about to take a ticket or is reading the bytes of one before `cut`,
    /// with no limit ([`TicketLane::wait`]): after that the lane holds
    /// every write of its before `cut`, and its thread's next ticket is
    /// `cut` or later. No lane is passed over and nothing is dropped.
    /// `pool`: cleared batches to swap in.
    /// Ported from Kelvaroq (GPL-3.0-or-later),
    /// engine/crates/kelvaroq-gpu/src/memory/fed_heap/lanes.rs (adapted).
    fn take_below(&self, cut: u64, pool: &mut Vec<Batch>, joined: &mut Batch) {
        for lane in self.snapshot() {
            let blocks = |busy: u64| busy == LANE_PENDING || (busy != 0 && busy < cut);
            if blocks(lane.busy.load(Ordering::SeqCst)) {
                let asked = std::time::Instant::now();
                lane.wait(blocks, || self.past_limit("a send"));
                self.waits[0].fetch_add(1, Ordering::Relaxed);
                self.waits[1].fetch_add(asked.elapsed().as_nanos() as u64, Ordering::Relaxed);
            }
            let mut batch = lane.batch();
            if batch.spans.first().is_none_or(|s| s.3 >= cut) {
                continue;
            }
            let mut taken = std::mem::replace(&mut *batch, pool.pop().unwrap_or_default());
            taken.split(cut, &mut *batch);
            drop(batch);
            taken.join_into(joined);
            pool.push(taken);
        }
    }

    /// The lanes' counts since the last frame line, summed and cleared.
    fn counts(&self) -> [u64; LANE_COUNTS] {
        let mut sum = [0u64; LANE_COUNTS];
        for lane in self.list().iter() {
            for (s, c) in sum.iter_mut().zip(&lane.counts) {
                *s += c.swap(0, Ordering::Relaxed);
            }
        }
        sum
    }
}

/// A thread's hold on its lane (LARP_FEED_LANES), with the card's own
/// ranges as it last saw them: when the thread ends the lane is free for
/// another.
struct LaneHold {
    lane: &'static TicketLane,
    seen: OwnSeen,
}

impl Drop for LaneHold {
    fn drop(&mut self) {
        self.lane.gone.store(true, Ordering::Release);
    }
}

thread_local! {
    static HOLD: std::cell::RefCell<Option<LaneHold>> = const { std::cell::RefCell::new(None) };
}

/// LARP_FEED_LANES: title bytes `[from, to)` of the heap that begins at
/// `start`, announced in the calling thread's lane without the feed's lock
/// ([`Lanes::announce`]). False if they were not (counted by why): the
/// announcement then takes the path under the feed's lock.
fn lane_written(start: usize, from: usize, to: usize, event: Event) -> bool {
    let done = HOLD.try_with(|cell| {
        // (Held already only if an announcement were made from inside one.)
        let mut hold = cell.try_borrow_mut().ok()?;
        let hold = hold.get_or_insert_with(|| LaneHold { lane: TICKETS.register(), seen: OwnSeen::new() });
        let done = TICKETS.announce(hold.lane, &mut hold.seen, (start, from, to), event, take_append);
        Some((hold.lane, done, hold.seen.ticket))
    });
    match done {
        Ok(Some((_, Ok(kept), ticket))) => {
            // After the ticket was taken: a send that took its cut after
            // clearing this takes the write, and one that took it before
            // cleared this before, so the write is never left unflagged.
            if kept > 0 && !QUEUED.load(Ordering::SeqCst) {
                QUEUED.store(true, Ordering::SeqCst);
            }
            // LARP_FEED_AHEAD beside the lanes: enough was announced for a
            // round of the packer's ahead of the next send.
            if ahead_now() && (TICKETS.round_due(ticket, ahead_spans()) | bytes_due(&AHEAD_BYTES, kept as u64, ahead_bytes())) {
                AHEAD.ask();
            }
            true
        }
        Ok(Some((lane, Err(fell), _))) => {
            match fell {
                Fell::Capped => lane.count(LC_CAPPED, 1),
                Fell::Changed => lane.count(LC_CHANGED, 1),
                Fell::Off => lane.count(LC_OFF, 1),
            }
            false
        }
        // The thread is ending, or announces from inside an announcement.
        _ => false,
    }
}

/// LARP_FEED_LANES: the lanes' line, with each frame line.
fn lanes_line(frames: f64, c: &[u64; LANE_COUNTS]) {
    let n = |v: u64| v as f64 / frames;
    let waits = TICKETS.waits.each_ref().map(|w| w.swap(0, Ordering::Relaxed));
    let large = TICKETS.large.swap(0, Ordering::Relaxed);
    // Read before settling: the line says whether the lanes were off over
    // the frames it covers.
    let off = TICKETS.off.load(Ordering::Relaxed);
    let back = TICKETS.settle();
    tracing::info!(
        target: "larp_gpu::host",
        "the fed heap's lanes per frame (LARP_FEED_LANES): {:.0} small writes taken without the feed's lock ({:.1} KB); \
         fell back {:.1} (cap {:.1}, own changed {:.1}, large {:.1}, lanes off {:.1}); the send waited {:.2} times for a \
         lane ({:.1} Ãƒâ€šÃ‚Âµs); waits past the limit since the start {} (lanes off: {}{})",
        n(c[LC_TAKEN]),
        c[LC_TAKEN + 1] as f64 / 1e3 / frames,
        n(c[LC_CAPPED] + c[LC_CHANGED] + c[LC_OFF] + large),
        n(c[LC_CAPPED]),
        n(c[LC_CHANGED]),
        n(large),
        n(c[LC_OFF]),
        n(waits[0]),
        waits[1] as f64 / 1e3 / frames,
        TICKETS.past.load(Ordering::Relaxed),
        off,
        if back { ", back on now" } else { "" },
    );
}

/// Announcements up to this size (when no large copy is ahead of them) stage in
/// cached RAM and coalesce in `send()`.
const SMALL_LIMIT: usize = 1 << 20;
const SMALL_BATCH_MAX: usize = 16 << 20;
/// Maximum size of one arena piece cut from `Staging` (`staging::ARENA_PIECE_MOST`).
const STAGING_CHUNK_MAX: usize = 4 << 20;

/// The transient pool's title range `[from, to)` ([`transient_pool`]).
static TRANSIENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The title's transient pool is `[range.0, range.1)` of title memory: the
/// check leaves it out ([`flipped`]).
pub fn transient_pool(range: (usize, usize)) {
    TRANSIENT[0].store(range.0 as u64, Ordering::Relaxed);
    TRANSIENT[1].store(range.1 as u64, Ordering::Relaxed);
}

/// Whether title memory `[at, at + len)` lies in the fed heap and clear of
/// its transient pool, which the title still fills up to a submission: frame
/// memory, whose bytes the card's copy has as they were announced
/// (`LARP_FED_CBV_CARD`).
pub(crate) fn frame_memory(at: u64, len: u64) -> bool {
    holds(at, len) && clear_of([0, 1].map(|i| TRANSIENT[i].load(Ordering::Relaxed)), at, len)
}

/// Whether `[at, at + len)` shares no byte with the range `[from, to)`.
fn clear_of([from, to]: [u64; 2], at: u64, len: u64) -> bool {
    at >= to || at.saturating_add(len) <= from
}

/// `LARP_HEAP_CHECK=1` (diagnostics builds): the check of what went up
/// against title memory, at each flip and at each list's submission.
#[cfg(feature = "diagnostics")]
pub(crate) fn check_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_HEAP_CHECK").is_some_and(|v| v == "1"))
}

fn feed() -> std::sync::MutexGuard<'static, Feed> {
    if crate::timeline::keeps() {
        return feed_kept();
    }
    FEED.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`feed`], with what this thread waited for it kept on the timeline (`LARP_FRAME_TIMELINE`).
#[cold]
fn feed_kept() -> std::sync::MutexGuard<'static, Feed> {
    match FEED.try_lock() {
        Ok(feed) => feed,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let _waits = crate::timeline::span(crate::timeline::What::Locked, 0, 0);
            FEED.lock().unwrap_or_else(|e| e.into_inner())
        }
    }
}

/// The announcements this long, in bytes, are kept on the timeline; the others are too many.
const KEPT_FROM: usize = 64 << 10;

/// LARP_FEED_LOCKSTAT=1 (telemetry, off by default): the feed's lock
/// measured where the announcements, the sends and the sends' staging take
/// it: the wait to take it (timed only when another held it: a `try_lock`
/// first) and the time held, in nanoseconds, said with each frame line.
fn lockstat() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FEED_LOCKSTAT");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "the fed graphics heap: its lock measured where it is taken, waits and holds in nanoseconds (LARP_FEED_LOCKSTAT)"
            );
        }
        on
    })
}

/// [`lockstat`]'s places: announcements whose ranges all took the small
/// path (cached RAM or a lane), announcements with a range copied into
/// upload memory under the lock (over [`SMALL_LIMIT`], behind a larger
/// copy, past the small batch, or wanting upload memory made), the sends'
/// swaps, the staging the sends cut, announcements before the heap was made.
const LS_SMALL: usize = 0;
const LS_SLOW: usize = 1;
const LS_SEND: usize = 2;
const LS_CUT: usize = 3;
const LS_OTHER: usize = 4;
const LS_PLACES: usize = 5;
/// Per place: takings, of them waited, nanoseconds waited, nanoseconds
/// held; then small ranges copied under the lock behind a larger copy,
/// ranges over [`SMALL_LIMIT`] copied under it and their bytes, and the
/// nanoseconds the sends' lane drains held it.
static LS: [AtomicU64; 4 * LS_PLACES + 7] = [const { AtomicU64::new(0) }; 4 * LS_PLACES + 7];
const LS_OPPORTUNITY: usize = 4 * LS_PLACES + 4;
const LS_RECOVERED: usize = 4 * LS_PLACES + 5;
const LS_FULL: usize = 4 * LS_PLACES + 6;
const LS_BEHIND: usize = 4 * LS_PLACES;
const LS_LARGE: usize = 4 * LS_PLACES + 1;
const LS_LARGE_BYTES: usize = 4 * LS_PLACES + 2;
const LS_DRAIN_NS: usize = 4 * LS_PLACES + 3;

/// One taking of the feed's lock under [`lockstat`]: when it was had, and
/// the nanoseconds waited for it (0: no other held it).
struct LsTake {
    had: std::time::Instant,
    waited: u64,
}

/// The feed's lock, its taking measured with LARP_FEED_LOCKSTAT.
fn feed_ls() -> (std::sync::MutexGuard<'static, Feed>, Option<LsTake>) {
    if !lockstat() {
        return (feed(), None);
    }
    let (guard, waited) = match FEED.try_lock() {
        Ok(g) => (g, 0),
        Err(std::sync::TryLockError::Poisoned(e)) => (e.into_inner(), 0),
        Err(std::sync::TryLockError::WouldBlock) => {
            let asked = std::time::Instant::now();
            let g = feed();
            (g, (asked.elapsed().as_nanos() as u64).max(1))
        }
    };
    (guard, Some(LsTake { had: std::time::Instant::now(), waited }))
}

/// Counts a taking of [`feed_ls`] at `place`, its lock just let go.
fn ls_done(place: usize, take: Option<LsTake>) {
    let Some(take) = take else { return };
    let held = take.had.elapsed().as_nanos() as u64;
    let at = 4 * place;
    LS[at].fetch_add(1, Ordering::Relaxed);
    if take.waited > 0 {
        LS[at + 1].fetch_add(1, Ordering::Relaxed);
        LS[at + 2].fetch_add(take.waited, Ordering::Relaxed);
    }
    LS[at + 3].fetch_add(held, Ordering::Relaxed);
}

/// [`lockstat`]'s line, with each frame line: per frame, by place.
fn ls_line(frames: f64) {
    let v: [u64; 4 * LS_PLACES + 7] = std::array::from_fn(|i| LS[i].swap(0, Ordering::Relaxed));
    let n = |x: u64| x as f64 / frames;
    let ms = |x: u64| x as f64 / 1e6 / frames;
    let place = |p: usize| {
        format!(
            "{:.0} taken ({:.0} waited) {:.3} ms waited {:.3} ms held",
            n(v[4 * p]),
            n(v[4 * p + 1]),
            ms(v[4 * p + 2]),
            ms(v[4 * p + 3])
        )
    };
    tracing::info!(
        target: "larp_gpu::host",
        "the fed heap's lock per frame (LARP_FEED_LOCKSTAT): small announcements {}; announcements copying under the lock {}; \
         sends {}; the sends' staging {}; before the heap {}; small ranges copied under the lock behind a larger copy {:.1}; \
         ranges over 1 MiB copied under it {:.2} ({:.2} MB); the sends' lane drains {:.3} ms; small ranges behind a larger copy {:.1}; K5 recovered {:.1}; batch full WC {:.1}",
        place(LS_SMALL),
        place(LS_SLOW),
        place(LS_SEND),
        place(LS_CUT),
        place(LS_OTHER),
        n(v[LS_BEHIND]),
        n(v[LS_LARGE]),
        v[LS_LARGE_BYTES] as f64 / 1e6 / frames,
        ms(v[LS_DRAIN_NS]),
        n(v[LS_OPPORTUNITY]),
        n(v[LS_RECOVERED]),
        n(v[LS_FULL]),
    );
}

/// The heap's title range `[start, end)` once its card buffer is made (0, 0
/// before): asked with no lock. Set once, under the feed's lock.
static RANGE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Whether copies are queued (asked at every submission).
static QUEUED: AtomicBool = AtomicBool::new(false);

/// Since the last frame line: per [`Event`], copies queued and their bytes;
/// then ranges refused (in the card's own memory) and their bytes; ranges
/// dropped before the card buffer was made and their bytes; reads of title
/// memory that faulted and went through the kernel; microseconds the
/// feed's lock was held by announcements.
static COUNTS: [AtomicU64; 2 * EVENTS + 6] = [const { AtomicU64::new(0) }; 2 * EVENTS + 6];
const REFUSED: usize = 2 * EVENTS;
const DROPPED: usize = 2 * EVENTS + 2;
const FAULTED: usize = 2 * EVENTS + 4;
const HELD_US: usize = 2 * EVENTS + 5;

fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Ordering::Relaxed);
}

/// Upload buffers made for the feed since the start: arenas, buffers of
/// their own; and their bytes.
static MADE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// [`Staging`]'s note of an upload buffer made.
fn uploads_made(arena: bool, bytes: u64) {
    let i = usize::from(!arena);
    MADE[i].fetch_add(1, Ordering::Relaxed);
    MADE[2 + i].fetch_add(bytes, Ordering::Relaxed);
}

/// Copies `len` bytes of title memory at `src` into `dst` (upload memory
/// of ours). The source lies in the heap's range, which the runtime's views
/// showed whole when the card buffer was made and which stays reserved for
/// the run, so it is read where it is; a fault all the same goes to the
/// kernel's read, and a range the kernel cannot read either is zeros.
pub(crate) fn take(src: usize, dst: *mut u8, len: usize) {
    if crate::safecopy::copy_known(src as *const u8, dst, len) {
        return;
    }
    count(FAULTED, 1);
    // SAFETY: `dst` is mapped upload memory of `len` bytes, written only
    // by this thread, under the feed's lock or as the copy left to it
    // (`crate::feedaside`).
    let into = unsafe { std::slice::from_raw_parts_mut(dst, len) };
    if !crate::host::read_title(src as *const u8, into) {
        into.fill(0);
    }
}

impl Feed {
    /// Title bytes `[from, to)` of the heap into upload memory, and their
    /// copy queued, in this one section of the feed's lock. `made`: upload
    /// memory made for this range's [`Want`] with the lock let go, taken
    /// first; what of it is not used stays there for the caller to drop
    /// with the lock let go. `Err`: the range needs upload memory not yet
    /// made, and nothing was taken or queued. `aside`
    /// (LARP_FEED_COPY_ASIDE): its upload memory is cut and its copy queued
    /// here all the same, and its bytes are left to a thread of ours.
    fn queue(&mut self, start: usize, from: usize, to: usize, made: &mut Option<Made>, aside: bool) -> Result<(), Want> {
        let n = to - from;
        // Fast path: small runtime announcements stage in cached RAM and coalesce
        // (overlap-deduplicated + touching ranges merged) in `send()`, avoiding
        // per-announcement write-combined cuts and COM resource clones.
        // With LARP_FEED_LANES every staged write has a ticket and the sends lay
        // them in ticket order, so a small write stays small behind a larger
        // copy. Its ticket is had before its bytes are read ([`lanes`]).
        let lanes = lanes();
        if !aside
            && !k5()
            && (lanes || self.queued.is_empty())
            && n <= SMALL_LIMIT
            && self.small_bytes.len() + n <= SMALL_BATCH_MAX
        {
            let ticket = if lanes { TICKETS.ticket() } else { 0 };
            let off = self.small_bytes.len();
            if coalesce_wide() || no_zero_now() {
                take_append(from, &mut self.small_bytes, n);
            } else {
                self.small_bytes.resize(off + n, 0);
                take(from, self.small_bytes[off..].as_mut_ptr(), n);
            }
            #[cfg(feature = "diagnostics")]
            if let Some(model) = &mut self.model {
                model[from - start..to - start].copy_from_slice(&self.small_bytes[off..off + n]);
            }
            // With LARP_FEED_SPLIT the lanes' writes number from `lane_seq`; a small
            // write that falls here (its lane's batch full) takes the next one too,
            // or it would tie with older lane writes and could lose to them in
            // `small_runs`.
            let seq = if lanes {
                ticket
            } else if split() {
                let s = self.lane_seq;
                self.lane_seq += 1;
                s
            } else {
                self.small_spans.len() as u64
            };
            self.small_spans.push(((from - start) as u64, off, n, seq));
            QUEUED.store(true, Ordering::Release);
            return Ok(());
        }
        let len = n as u64;
        let Piece { buffer, offset, data, arena } = self.staging.cut_from(len, made)?;
        // LARP_FEED_LANES: the copy's ticket, had before its bytes are read.
        let order = if lanes {
            TICKETS.ticket()
        } else if k5() {
            // Reserve only after cut_from succeeds: retries cannot consume a barrier.
            let order = self.lane_seq;
            self.lane_seq += 1;
            order
        } else {
            0
        };
        // With LARP_HEAP_COALESCE_WIDE=1: the small writes staged before this
        // one that it covers whole go up under it (the small ones are copied
        // first, [`send`]) and are dropped, once its upload memory is had.
        if coalesce_wide() && !self.small_spans.is_empty() {
            prune_covered(&mut self.small_spans, (from - start) as u64, (to - start) as u64);
        }
        // LARP_FEED_REPEATS: taken into memory of its own, kept for the comparison at the
        // send, and from there into the upload memory.
        if crate::feedrepeats::on() {
            let mut bytes = vec![0u8; n];
            take(from, bytes.as_mut_ptr(), n);
            // SAFETY: `data` is mapped upload memory of `n` bytes, apart from `bytes`.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, n) };
            #[cfg(feature = "diagnostics")]
            if let Some(model) = &mut self.model {
                model[from - start..to - start].copy_from_slice(&bytes);
            }
            self.queued.push(Queued { buffer, offset, arena, at: (from - start) as u64, len, order, aside: 0 });
            QUEUED.store(true, Ordering::Release);
            crate::feedrepeats::large((from - start) as u64, bytes);
            return Ok(());
        }
        // With the check: taken into the model, and from there into the
        // upload memory (write-combined: not read back).
        #[cfg(feature = "diagnostics")]
        if let Some(model) = &mut self.model {
            let beside = &mut model[from - start..to - start];
            take(from, beside.as_mut_ptr(), n);
            // SAFETY: `data` is mapped upload memory of `n` bytes,
            // apart from the model.
            unsafe { std::ptr::copy_nonoverlapping(beside.as_ptr(), data, n) };
            self.queued.push(Queued { buffer, offset, arena, at: (from - start) as u64, len, order, aside: 0 });
            QUEUED.store(true, Ordering::Release);
            return Ok(());
        }
        // LARP_FEED_COPY_ASIDE: left in this section of the lock, so the
        // pieces left are in the order of the copies queued.
        let aside = if aside {
            crate::feedaside::push(from, data, n)
        } else {
            take(from, data, n);
            0
        };
        self.queued.push(Queued { buffer, offset, arena, at: (from - start) as u64, len, order, aside });
        QUEUED.store(true, Ordering::Release);
        Ok(())
    }
}

/// No upload memory could be made for a range of the heap: it did not go
/// up (said once).
fn no_upload_memory() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| tracing::warn!("the fed graphics heap: no upload memory; a range did not go up (said once)"));
}

/// `LARP_FEED_RETAKE` (off): the ranges of the fed heap that did not go up
/// because no upload memory could be had are read from title memory again and
/// go up at the next send, asked for even with nothing else queued. Before,
/// they were dropped, and the card kept the older bytes until the title
/// announced them again. From skuza-oss/vodka 259f05c (GPL-3.0). Read at the
/// first range lost.
fn retake() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FEED_RETAKE");
        tracing::info!(
            target: "larp_gpu::host",
            "the fed graphics heap: a range had no upload memory; such ranges {} (LARP_FEED_RETAKE)",
            if on { "go up again at the next send" } else { "are dropped" }
        );
        on
    })
}

/// Ranges that did not go up, as offsets from the heap's start and lengths,
/// apart and in order ([`retake`]); and whether there are any (asked at every
/// send, with no lock).
static LOST: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
static ANY_LOST: AtomicBool = AtomicBool::new(false);

/// `ranges` (offset, length) did not go up: kept for the next send, which is
/// asked for ([`queued`]).
fn lost(ranges: impl Iterator<Item = (u64, u64)>) {
    if !retake() {
        return;
    }
    let mut held = LOST.lock().unwrap_or_else(|e| e.into_inner());
    held.extend(ranges);
    lost_joined(&mut held);
    if !held.is_empty() {
        ANY_LOST.store(true, Ordering::Release);
    }
}

/// `ranges` in order, empty ones gone, those that overlap or touch joined
/// (never those a gap apart: a gap may be the card's own).
fn lost_joined(ranges: &mut Vec<(u64, u64)>) {
    ranges.retain(|&(_, len)| len > 0);
    ranges.sort_unstable();
    ranges.dedup_by(|next, last| {
        let touches = next.0 <= last.0 + last.1;
        if touches {
            last.1 = last.1.max(next.0 + next.1 - last.0);
        }
        touches
    });
}

/// Ahead of a send: what was lost is announced again, its bytes as title
/// memory has them now (the ones lost could be older than a copy that did go
/// up since), what the card owns by now left out ([`written`]). What still
/// finds no upload memory is lost again, for the send after this one.
fn take_lost_again() {
    if !ANY_LOST.swap(false, Ordering::AcqRel) {
        return;
    }
    let ranges = std::mem::take(&mut *LOST.lock().unwrap_or_else(|e| e.into_inner()));
    let start = RANGE[0].load(Ordering::Acquire);
    for (at, len) in ranges {
        written((start + at) as usize, len as usize, Event::Layer);
    }
}

/// The fed heap `shadow` (`Shadow::fed`) is made: it is registered, and its
/// whole range goes up from title memory, under the feed's lock (an
/// announcement is then either before it, and inside it, or after it, and
/// queued). Its upload memory is made first with no lock held
/// ([`Feed`]); the lock is then taken again, and if another fill came first
/// what was made is dropped with the lock let go. False if no upload memory
/// could be had for it (the heap is then not fed), or if another fill came
/// first.
pub(crate) fn fill(shadow: &Arc<Shadow>) -> bool {
    let (start, len) = shadow.span();
    let (start, end) = (start as usize, (start + len) as usize);
    // LARP_HEAP_DIRECT: the copy is mapped; its whole range goes up
    // where it lies, under the feed's lock, and nothing is queued.
    if let Some(data) = shadow.direct_data() {
        let mut feed = feed();
        if feed.heap.is_some() {
            return false;
        }
        // SAFETY: `data` maps the copy's buffer, of `len` on 64 KiB.
        take(start, data, len as usize);
        // SAFETY: a store fence behind the fill's writes.
        unsafe { std::arch::x86_64::_mm_sfence() };
        feed.direct_marks = vec![u64::MAX; ((len as usize) >> 16).div_ceil(64)];
        feed.heap = Some(Heap { start, end, shadow: shadow.clone() });
        // (Before the range: a caller that finds the range finds the bytes.)
        let _ = FED.set(shadow.clone());
        RANGE[0].store(start as u64, Ordering::Release);
        RANGE[1].store(end as u64, Ordering::Release);
        drop(feed);
        tracing::info!(
            "the title's graphics heap {start:#x}+{len:#x}: one buffer in GPU_UPLOAD memory the CPU maps, fed from title \
             memory at the title's announcements by writing into it where they lie; nothing compared, nothing fetched \
             back, no guards (LARP_HEAP_DIRECT)"
        );
        return true;
    }
    let mut made: Option<Made> = None;
    loop {
        let mut feed = feed();
        if feed.heap.is_some() {
            drop(feed);
            drop(made);
            return false;
        }
        #[cfg(feature = "diagnostics")]
        if check_on() {
            feed.model = Some(vec![0; end - start]);
        }
        if let Err(want) = feed.queue(start, start, end, &mut made, false) {
            #[cfg(feature = "diagnostics")]
            {
                feed.model = None;
            }
            drop(feed);
            drop(made.take());
            match want.make() {
                Some(m) => {
                    made = Some(m);
                    continue;
                }
                None => {
                    no_upload_memory();
                    return false;
                }
            }
        }
        #[cfg(feature = "diagnostics")]
        if check_on() {
            tracing::debug!(
                "the fed graphics heap's check (LARP_HEAP_CHECK=1): title memory against what went up, at each flip and at \
                 each list's submission over the ranges its binds read"
            );
        }
        feed.heap = Some(Heap { start, end, shadow: shadow.clone() });
        // (Before the range: a caller that finds the range finds the copy.)
        let _ = FED.set(shadow.clone());
        RANGE[0].store(start as u64, Ordering::Release);
        RANGE[1].store(end as u64, Ordering::Release);
        drop(feed);
        drop(made);
        tracing::info!(
            "the title's graphics heap {start:#x}+{len:#x}: one buffer in the card's memory, fed from title memory at the \
             title's announcements through the copy queue; nothing compared, nothing fetched back, no guards"
        );
        return true;
    }
}

/// The fed heap, if it holds title memory `[start, start + len)`: another
/// title buffer inside the heap's shares its copy.
pub(crate) fn holding(start: u64, len: u64) -> Option<Arc<Shadow>> {
    holds(start, len).then(|| feed().heap.as_ref().map(|h| h.shadow.clone())).flatten()
}

/// Whether title memory `[at, at + len)` lies in the fed heap (two loads).
pub(crate) fn holds(at: u64, len: u64) -> bool {
    let end = RANGE[1].load(Ordering::Acquire);
    end != 0 && at >= RANGE[0].load(Ordering::Acquire) && at.saturating_add(len) <= end
}

/// The fed heap's copy once its card buffer is made, with no lock: it is
/// made once and never let go (the feed holds it for the run), so what
/// is made on its buffer or answers with it needs no count of its own.
static FED: OnceLock<Arc<Shadow>> = OnceLock::new();

/// [`FED`], if title memory `[at, at + len)` lies in the fed heap.
pub(crate) fn copy_holding(at: u64, len: u64) -> Option<&'static Arc<Shadow>> {
    if !holds(at, len) {
        return None;
    }
    FED.get()
}

/// The card buffer, with the title range it is of (start, bytes), once it
/// is made.
pub(crate) fn card_buffer() -> Option<(ID3D12Resource, u64, u64)> {
    let feed = feed();
    let heap = feed.heap.as_ref()?;
    Some((heap.shadow.buffer.clone(), heap.start as u64, (heap.end - heap.start) as u64))
}

/// `[from, to)` without the ranges in `skip` (sorted and apart), in order.
pub(crate) fn outside(from: usize, to: usize, skip: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    for &(a, b) in skip.iter().filter(|&&(a, b)| a < to && b > from) {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

/// The fed heap's copy's CPU mapping, where the feed writes directly
/// (LARP_HEAP_DIRECT): `None` for a copy fed through the copy queue.
fn direct_data(feed: &Feed) -> Option<*mut u8> {
    feed.heap.as_ref().and_then(|h| h.shadow.direct_data())
}

/// Whether a copy of part of `[from, to)` (title addresses) still waits
/// in the feed: a copy sent later would put its older bytes over a direct
/// write of the same bytes, so such a range takes the queued path.
fn pending_over(feed: &Feed, from: usize, to: usize) -> bool {
    let Some(heap) = &feed.heap else { return true };
    let (a, b) = ((from - heap.start) as u64, (to - heap.start) as u64);
    feed.queued.iter().any(|q| q.at < b && a < q.at + q.len)
        || feed.small_spans.iter().any(|&(at, _, len, _)| at < b && a < at + len as u64)
}

/// Announcements and bytes the feed wrote directly since the start
/// (LARP_HEAP_DIRECT).
static DIRECT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Notes the 64 KiB lines of `[off, off + len)` (offsets in the heap) as
/// written directly since the last send's cut, and counts the write
/// ([`DIRECT`]).
fn mark_direct(feed: &mut Feed, off: usize, len: usize) {
    if !feed.direct_marks.is_empty() && len > 0 {
        let first = off >> 16;
        let last = (off + len - 1) >> 16;
        for line in first..=last {
            if let Some(word) = feed.direct_marks.get_mut(line / 64) {
                *word |= 1u64 << (line % 64);
            }
        }
    }
    DIRECT[0].fetch_add(1, Ordering::Relaxed);
    DIRECT[1].fetch_add(len as u64, Ordering::Relaxed);
}

/// The cut, at a send ([`send`], [`take_for_send`]): the send publishes
/// what the feed holds, and the direct marks begin again from it. (What
/// PLANO-0616's P3 calls `cut_locked`: under the feed's lock, which every
/// send and every announcement takes, so a direct write and a send never
/// interleave.)
fn cut_direct(feed: &mut Feed) {
    for word in &mut feed.direct_marks {
        *word = 0;
    }
}

/// These bytes of title memory, `[address, address + len)`, are final now
/// (`event`: what the title's announcement was). Cut to the heap's range:
/// their copy into the card buffer is queued, with the bytes as they are
/// now, ahead of the next host submission; what lies in the card's own
/// ranges ([`cards_own`]) is refused (counted). Before the card buffer is
/// made they are dropped (counted): its first fill carries them. Called
/// from any title thread.
///
/// Where a range needs upload memory not yet made, the feed's lock is let
/// go while it is made ([`Feed`]) and the announcement goes on from that
/// range with the lock taken again, the ranges worked out again with the
/// card's own ranges as they are then. Each range's bytes are taken and
/// its copy queued in one section of the lock, so a later copy of the same
/// bytes holds later bytes.
pub fn written(address: usize, len: usize, event: Event) {
    if len == 0 || !on() {
        return;
    }
    let end = address.saturating_add(len);
    // Outside the heap, once its range is known: no lock.
    let (start, stop) = (RANGE[0].load(Ordering::Acquire) as usize, RANGE[1].load(Ordering::Acquire) as usize);
    if stop != 0 && (address >= stop || end <= start) {
        return;
    }
    let _kept = (len >= KEPT_FROM).then(|| crate::timeline::span(crate::timeline::What::Announced, event as u64, len as u64));
    // LARP_FEED_LANES: a small announcement, once the heap's range is known,
    // goes into this thread's lane with the feed's lock never taken. One
    // that cannot (the lane full, the card's own ranges changing, too
    // large) goes on below, under the feed's lock, counted.
    if stop != 0 && lanes() {
        if len > LANE_SMALL {
            TICKETS.large.fetch_add(1, Ordering::Relaxed);
        } else if lane_written(start, address.max(start), end.min(stop), event) {
            crate::feedaside::told(address.max(start), end.min(stop) - address.max(start));
            return;
        }
    }
    // Where the bytes not yet queued begin, and upload memory made for the
    // range there.
    let mut at = address;
    let mut made: Option<Made> = None;
    // Whether this announcement is counted among those refused in part.
    let mut refused = false;
    // Whether any of it went in directly (LARP_HEAP_DIRECT).
    let mut direct = false;
    // LARP_FEED_SPLIT: this thread's lane, had before the feed's lock.
    // (Not with LARP_FEED_LANES: what comes here then is staged in the feed
    // itself, with a ticket.)
    let segmented = k5();
    let lane = if split() && !lanes() { Some(my_lane()) } else { None };
    loop {
        // LARP_FEED_SPLIT: the lane's lock, taken under the feed's lock at
        // the first range given a sequence, and the ranges to read into it
        // once the feed's lock is let go: (offset in the heap, title
        // address, length, sequence).
        let mut lane_held: Option<std::sync::MutexGuard<'_, Lane>> = None;
        let mut later: Vec<SmallSpan> = Vec::new();
        let (mut feed, ls) = feed_ls();
        let held = std::time::Instant::now();
        // LARP_FEED_LOCKSTAT: whether a range was copied into upload memory
        // under the lock in this section.
        let mut slow = false;
        let Some(heap) = &feed.heap else {
            drop(feed);
            ls_done(LS_OTHER, ls);
            drop(made);
            count(DROPPED, 1);
            count(DROPPED + 1, len as u64);
            return;
        };
        let (start, from, to) = (heap.start, at.max(heap.start), end.min(heap.end));
        // The range that wants upload memory, and where it begins.
        let mut wanted: Option<(Want, usize)> = None;
        if from < to {
            let pieces = outside(from, to, &feed.cards_own);
            let mut kept = 0;
            for (a, b) in pieces {
                // LARP_HEAP_DIRECT: the range goes into the mapped copy
                // where it lies, unless a copy of part of it still waits
                // in the feed (a copy sent later would put its older
                // bytes over these): then it takes the queued path, in
                // order, as everything else does.
                if let Some(data) = direct_data(&feed) {
                    if !pending_over(&feed, a, b) {
                        // SAFETY: `data` maps the copy's buffer, of the
                        // heap's size on 64 KiB; `[a, b)` is the heap's.
                        take(a, unsafe { data.add(a - start) }, b - a);
                        mark_direct(&mut feed, a - start, b - a);
                        count(2 * event as usize, 1);
                        count(2 * event as usize + 1, (b - a) as u64);
                        kept += b - a;
                        direct = true;
                        continue;
                    }
                }
                let behind = !feed.queued.is_empty();
                // SPLIT: K5 also admits small ranges behind a WC barrier. Each is
                // read into the lane once the feed's lock is let go.
                if let Some(lane) = &lane {
                    let n = b - a;
                    if lane_room(segmented, behind, feed.lane_bytes, n) {
                        if behind && ls.is_some() {
                            LS[LS_OPPORTUNITY].fetch_add(1, Ordering::Relaxed);
                            LS[LS_RECOVERED].fetch_add(1, Ordering::Relaxed);
                        }
                        if lane_held.is_none() {
                            lane_held = Some(lock_lane(lane));
                        }
                        let seq = feed.lane_seq;
                        feed.lane_seq += 1;
                        feed.lane_bytes += n;
                        later.push(((a - start) as u64, a, n, seq));
                        crate::feedaside::told(a, n);
                        QUEUED.store(true, Ordering::Release);
                        kept += n;
                        count(2 * event as usize, 1);
                        count(2 * event as usize + 1, n as u64);
                        continue;
                    }
                }
                let n = b - a;
                let full = feed.small_bytes.len() + n > SMALL_BATCH_MAX;
                let staged = feed.small_spans.len();
                // LARP_FEED_COPY_ASIDE: a large range of the write-back job's.
                let aside = event == Event::WriteBack && crate::feedaside::takes(n);
                match feed.queue(start, a, b, &mut made, aside) {
                    Ok(()) => {
                        if crate::feedrepeats::on() {
                            crate::feedrepeats::said(event as u8, feed.small_spans.len() > staged);
                        }
                        if !aside {
                            crate::feedaside::told(a, n);
                        }
                        if ls.is_some() && !aside {
                            if n > SMALL_LIMIT {
                                LS[LS_LARGE].fetch_add(1, Ordering::Relaxed);
                                LS[LS_LARGE_BYTES].fetch_add(n as u64, Ordering::Relaxed);
                                slow = true;
                            } else {
                                if behind && !lanes() {
                                    LS[LS_OPPORTUNITY].fetch_add(1, Ordering::Relaxed);
                                    LS[LS_BEHIND].fetch_add(1, Ordering::Relaxed);
                                    slow = true;
                                }
                                if segmented || full {
                                    LS[LS_FULL].fetch_add(1, Ordering::Relaxed);
                                    slow = true;
                                }
                            }
                        }
                        kept += b - a;
                        count(2 * event as usize, 1);
                        count(2 * event as usize + 1, (b - a) as u64);
                        // With the check: the differing runs this covers are stated.
                        #[cfg(feature = "diagnostics")]
                        if let Feed { follow, model: Some(model), .. } = &mut *feed {
                            follow.stated(a, b, event, model, start);
                        }
                    }
                    Err(want) => {
                        wanted = Some((want, a));
                        break;
                    }
                }
            }
            // The card's own bytes passed over in this section.
            let passed = wanted.as_ref().map_or(to, |w| w.1) - from;
            if kept < passed {
                if !refused {
                    count(REFUSED, 1);
                    refused = true;
                }
                count(REFUSED + 1, (passed - kept) as u64);
            }
        }
        // LARP_FEED_AHEAD: enough is staged for a round of the packer's ahead
        // of the next send; asked for once the feed's lock is let go. (With
        // the lanes beside it the tickets say how much, and a larger copy
        // asks for nothing: no small write goes another way behind one.)
        let round = ahead()
            && if lanes() {
                TICKETS.round_due(TICKETS.cut(), ahead_spans())
            } else {
                ahead_due(ahead_spans(), feed.small_spans.len(), feed.queued.len())
            };
        drop(feed);
        ls_done(if slow { LS_SLOW } else { LS_SMALL }, ls);
        if round && ahead_now() {
            AHEAD.ask();
        }
        if direct {
            // SAFETY: a store fence behind this announcement's direct
            // writes, before any submission sent after it can run.
            unsafe { std::arch::x86_64::_mm_sfence() };
        }
        count(HELD_US, held.elapsed().as_micros() as u64);
        // LARP_FEED_SPLIT: the ranges given a sequence, read into the lane
        // with the feed's lock let go and the lane's still held.
        if let Some(mut l) = lane_held.take() {
            for &(at, from, n, seq) in &later {
                let off = l.bytes.len();
                take_append(from, &mut l.bytes, n);
                l.spans.push((at, off, n, seq));
            }
        }
        // Made for a range that came out otherwise: dropped unlocked.
        drop(made.take());
        let Some((want, a)) = wanted else { return };
        match want.make() {
            Some(m) => made = Some(m),
            None => {
                no_upload_memory();
                let (start, stop) = (RANGE[0].load(Ordering::Acquire), RANGE[1].load(Ordering::Acquire));
                lost(std::iter::once(((a as u64).saturating_sub(start), (end as u64).min(stop).saturating_sub(a as u64))));
                return;
            }
        }
        at = a;
    }
}

/// The layer itself wrote title memory `[at, at + len)` on the CPU (a value
/// a title list writes when it has run, what a card wrote put back, a title
/// copy carried out in memory, a file or storage read into it:
/// `crate::watch::our_write`, `crate::watch::writing`,
/// `crate::watch::kernel_wrote`, `crate::queue::Written`): what of it lies
/// in the fed heap goes up to the card buffer as an announcement does, since
/// title memory is the truth of every byte the CPU writes there.
pub(crate) fn layer_wrote(at: usize, len: usize) {
    let (start, end) = (RANGE[0].load(Ordering::Acquire) as usize, RANGE[1].load(Ordering::Acquire) as usize);
    if end != 0 && at < end && at.saturating_add(len) > start {
        written(at, len, Event::Layer);
    }
}

/// The set of title address ranges `[from, to)` the card alone writes (the
/// title's frame heaps 4 and 5) is now `ranges`: what an announcement holds
/// there is refused ([`written`]). The hooks tell it at each frame flip.
pub fn cards_own(ranges: &[(usize, usize)]) {
    let mut own: Vec<(usize, usize)> = ranges.iter().copied().filter(|&(a, b)| a < b).collect();
    own.sort_unstable();
    let mut joined: Vec<(usize, usize)> = Vec::with_capacity(own.len());
    for (a, b) in own {
        match joined.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => joined.push((a, b)),
        }
    }
    // LARP_FEED_LANES: the lanes read the ranges without the feed's lock,
    // so the change waits for the announcements in flight
    // ([`Lanes::own_change`]).
    if lanes() {
        TICKETS.own_change(&joined, || feed().cards_own = joined.clone());
        return;
    }
    feed().cards_own = joined;
}

/// The heap's named parts are now `named` (the title's frame heaps' buffers
/// and pools, as the hooks know them): the checks report the bytes that
/// differ by them. The hooks tell it at each frame flip.
pub fn regions(named: &[Region]) {
    crate::feedaside::parts(named);
    #[cfg(feature = "diagnostics")]
    if check_on() {
        let mut feed = feed();
        if feed.regions.len() != named.len() || feed.regions.iter().zip(named).any(|(a, b)| (a.from, a.to) != (b.from, b.to)) {
            feed.regions = named.to_vec();
        }
    }
}

/// The title's frame heaps flipped (after the flip's own [`written`]
/// calls): with the check, title memory is compared with what went up, the
/// flip is counted ([`FLIPS`]), and the differing ranges of lists' reads
/// that are followed far enough are settled ([`Follow::flipped`]).
pub fn flipped() {
    // LARP_FEED_COPY_ASIDE: no bytes of the ending frame are still to be read.
    crate::feedaside::frame_ends();
    #[cfg(feature = "diagnostics")]
    crate::passrec::flip();
    #[cfg(feature = "diagnostics")]
    if check_on() && on() {
        check();
        let flips = FLIPS.fetch_add(1, Ordering::Relaxed) + 1;
        let lines = feed().follow.flipped(flips);
        for line in lines {
            tracing::debug!("{line}");
        }
    }
}

/// The check's counts since the last report: flips checked, bytes that
/// differed, the 4 KiB pages they lay in, and of the bytes those in the
/// card's own ranges.
#[cfg(feature = "diagnostics")]
static CHECKED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// At a flip, with the check: title memory over the heap's range but the
/// transient pool against the model, under the feed's lock (no announcement
/// changes either meanwhile). One line when something differs: the bytes,
/// the 4 KiB pages they lie in, those in the card's own ranges, and the
/// first sixteen differing bytes with what went up and what is there now.
#[cfg(feature = "diagnostics")]
fn check() {
    const CHUNK: usize = 1 << 20;
    let feed = feed();
    let (Some(heap), Some(model)) = (&feed.heap, &feed.model) else { return };
    let transient = (TRANSIENT[0].load(Ordering::Relaxed) as usize, TRANSIENT[1].load(Ordering::Relaxed) as usize);
    // Not before the transient pool is known: its pages would be compared.
    if transient.0 >= transient.1 {
        return;
    }
    let skip = [transient];
    // The bytes that differ, by named part; the last count is of those in
    // none.
    let mut by_part = vec![0u64; feed.regions.len() + 1];
    let own = |at: usize| {
        let i = feed.cards_own.partition_point(|&(_, b)| b <= at);
        feed.cards_own.get(i).is_some_and(|&(a, _)| a <= at)
    };
    let mut now = vec![0u8; CHUNK];
    let (mut bytes, mut pages, mut in_own, mut unread) = (0u64, 0u64, 0u64, 0u64);
    let mut last_page = usize::MAX;
    // The first differing bytes: the address, what went up, what title
    // memory holds.
    let mut first: Vec<(usize, u8, u8)> = Vec::new();
    for (a, b) in outside(heap.start, heap.end, &skip) {
        let mut at = a;
        while at < b {
            let n = (b - at).min(CHUNK);
            let now = &mut now[..n];
            if !crate::safecopy::copy_known(at as *const u8, now.as_mut_ptr(), n) && !crate::host::read_title(at as *const u8, now) {
                unread += n as u64;
                at += n;
                continue;
            }
            let was = &model[at - heap.start..at - heap.start + n];
            if now != was {
                for (i, (&is, &went)) in now.iter().zip(was).enumerate().filter(|(_, (x, y))| x != y) {
                    let address = at + i;
                    bytes += 1;
                    if address >> 12 != last_page {
                        last_page = address >> 12;
                        pages += 1;
                    }
                    in_own += u64::from(own(address));
                    let part = feed.regions.iter().position(|r| (r.from..r.to).contains(&address));
                    by_part[part.unwrap_or(feed.regions.len())] += 1;
                    if first.len() < 16 {
                        first.push((address, went, is));
                    }
                }
            }
            at += n;
        }
    }
    let parts: Vec<String> = by_part
        .iter()
        .enumerate()
        .filter(|(_, n)| **n > 0)
        .map(|(i, n)| format!("{} {n}", feed.regions.get(i).map_or("elsewhere in the heap", |r| r.name)))
        .collect();
    drop(feed);
    for (c, v) in CHECKED.iter().zip([1, bytes, pages, in_own]) {
        c.fetch_add(v, Ordering::Relaxed);
    }
    if bytes > 0 || unread > 0 {
        let first: Vec<String> = first.iter().map(|(a, went, is)| format!("{a:#x} {went:02x}>{is:02x}")).collect();
        tracing::debug!(
            "the fed graphics heap at the flip: {bytes} bytes of title memory differ from what went up, in {pages} pages \
             of 4 KiB, {in_own} of them in the card's own ranges; by part: {}; the first (address, the byte that went \
             up > the byte there now) {}; {unread} bytes could not be read",
            parts.join(", "),
            first.join(", ")
        );
    }
}

/// The frame heaps' flips since the check began ([`flipped`]): the clock
/// the check measures lists and announcements by. The title records the
/// lists of frame k between the flip that begins k and the next one, and
/// states frame k's frame-heap bytes final at its write-back job (after
/// the first flip) and at the next flip's ranges.
#[cfg(feature = "diagnostics")]
static FLIPS: AtomicU64 = AtomicU64::new(0);

/// A program whose bind asked for a range: its stage and the first 8 bytes
/// of its hash, as other lines print programs.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Program {
    stage: &'static str,
    hash: u64,
}

#[cfg(feature = "diagnostics")]
fn program_words(program: Option<Program>) -> String {
    match program {
        Some(p) => format!("{} {:016x}", p.stage, p.hash),
        None => "no program (a bind outside a stage's roots and tables)".to_owned(),
    }
}

#[cfg(feature = "diagnostics")]
thread_local! {
    /// With the check: the program whose stage this thread binds
    /// ([`Binding`]).
    static PROGRAM: std::cell::Cell<Option<Program>> = const { std::cell::Cell::new(None) };
    /// With the check: the submission this thread prepares: its host
    /// queue ([`Submitting`], `usize::MAX` none), and whether its lists are
    /// a part a queue held behind a wait and released ([`Released`]).
    static SUBMITTING: std::cell::Cell<(usize, bool)> = const { std::cell::Cell::new((usize::MAX, false)) };
}

/// With the check, while a stage of a draw or dispatch is bound
/// (`crate::draw`, `State::bind`): the asks of the fed heap this thread
/// makes meanwhile are that stage's program's. Nothing without the check.
#[cfg(feature = "diagnostics")]
#[must_use]
pub(crate) struct Binding(Option<Option<Program>>);

#[cfg(feature = "diagnostics")]
impl Binding {
    /// The stage `stage` of the program whose hash is `hash` (as logged).
    pub(crate) fn stage(stage: &'static str, hash: &str) -> Binding {
        if !check_on() {
            return Binding(None);
        }
        let hash = hash.get(..16).and_then(|h| u64::from_str_radix(h, 16).ok()).unwrap_or(0);
        Binding(Some(PROGRAM.replace(Some(Program { stage, hash }))))
    }
}

#[cfg(feature = "diagnostics")]
impl Drop for Binding {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            PROGRAM.set(before);
        }
    }
}

/// With the check, while `Host::submit` prepares a submission on this
/// thread: the host queue its lists go to (`crate::queues`).
#[cfg(feature = "diagnostics")]
#[must_use]
pub(crate) struct Submitting(Option<usize>);

#[cfg(feature = "diagnostics")]
impl Submitting {
    pub(crate) fn to(queue: usize) -> Submitting {
        if !check_on() {
            return Submitting(None);
        }
        let (before, held) = SUBMITTING.get();
        SUBMITTING.set((queue, held));
        Submitting(Some(before))
    }
}

#[cfg(feature = "diagnostics")]
impl Drop for Submitting {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            SUBMITTING.set((before, SUBMITTING.get().1));
        }
    }
}

/// With the check, while a part a queue held behind a wait is submitted
/// (`crate::queue::release_held`): its lists are such a part.
#[cfg(feature = "diagnostics")]
#[must_use]
pub(crate) struct Released(Option<bool>);

#[cfg(feature = "diagnostics")]
impl Released {
    pub(crate) fn part() -> Released {
        if !check_on() {
            return Released(None);
        }
        let (queue, before) = SUBMITTING.get();
        SUBMITTING.set((queue, true));
        Released(Some(before))
    }
}

#[cfg(feature = "diagnostics")]
impl Drop for Released {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            SUBMITTING.set((SUBMITTING.get().0, before));
        }
    }
}

/// Who asked for a range: the bind's kind (`crate::askwhy`), and the
/// program whose bind it was.
#[cfg(feature = "diagnostics")]
type Asker = (&'static str, Option<Program>);

/// With the check: the ranges of the fed heap a list's binds read (each
/// ask of the fed heap's copy, `Shadow::refresh`), each once, compared with
/// the model at the list's submission ([`Reads::check`]). Left out: asks
/// that declare no size, asks of what the card writes (unordered views, a
/// copy's destination), asks spanning a whole copy, and asks of more than
/// [`reads::WIDEST`] bytes (a view of a pool, a frame heap or the heap
/// itself that its stage reads a part of by an index: most of it is other
/// lists' memory, some still being written), each counted. A range asked
/// for twice in a list is its first asker's.
#[cfg(feature = "diagnostics")]
#[derive(Default)]
pub(crate) struct Reads {
    /// The first address, the bytes, and who asked.
    ranges: Vec<(u64, u64, Asker)>,
    seen: std::collections::HashSet<(u64, u64)>,
    /// [`FLIPS`] when the first range was noted: the frame the list's
    /// binds were recorded in.
    recorded: u64,
}

/// The reads' counts since the last report: ranges compared and their
/// bytes; ranges that differed, their differing bytes, and of the ranges
/// those in the transient pool; asks left out for no size, for their kind;
/// ranges cut for the card's own memory; ranges that could not be read;
/// asks left out for their width.
#[cfg(feature = "diagnostics")]
static READS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
#[cfg(feature = "diagnostics")]
mod reads {
    pub(super) const RANGES: usize = 0;
    pub(super) const BYTES: usize = 1;
    pub(super) const DIFFER: usize = 2;
    pub(super) const DIFFER_BYTES: usize = 3;
    pub(super) const DIFFER_TRANSIENT: usize = 4;
    pub(super) const NO_SIZE: usize = 5;
    pub(super) const KIND: usize = 6;
    pub(super) const OWN: usize = 7;
    pub(super) const UNREAD: usize = 8;
    pub(super) const WIDE: usize = 9;
    /// The bytes of the widest ask compared.
    pub(super) const WIDEST: u64 = 1 << 20;
    /// The differing ranges said in full between two reports, at most:
    /// this many for each part of the heap, none of them said before (the
    /// ranges of a run's start do not use up the world's).
    pub(super) const SAID_MOST: u32 = 8;
    /// And in a whole run, at most: each differing range is looked for
    /// among those said.
    pub(super) const SAID_IN_ALL: usize = 1024;
    /// The readers the report names, the most differing ranges first.
    pub(super) const READERS_SAID: usize = 16;
}

/// The list being submitted, for the check ([`Reads::check`]): its host
/// queue (`usize::MAX`: not known), whether it is a part a queue held and
/// released, its submission's number (`crate::host::started`), and
/// [`FLIPS`] when its binds were recorded.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Sent {
    queue: usize,
    held: bool,
    number: u64,
    recorded: u64,
}

/// A reader of a differing range in the tally: who asked, the heap's part,
/// the host queue, whether the list was a released part, and whether it was
/// submitted after a flip that followed the recording of its binds.
#[cfg(feature = "diagnostics")]
type ReaderKey = (Asker, &'static str, usize, bool, bool);

/// The differing ranges and their differing bytes since the last report, by
/// reader.
#[cfg(feature = "diagnostics")]
static READS_BY: Mutex<Vec<(ReaderKey, (u64, u64))>> = Mutex::new(Vec::new());

/// The differing ranges said in full so far (their first address and
/// bytes), and how many of each part of the heap since the last report
/// ([`reads::SAID_MOST`]).
#[cfg(feature = "diagnostics")]
type Said = (Vec<(usize, usize)>, Vec<(&'static str, u32)>);
#[cfg(feature = "diagnostics")]
static READS_SAID: Mutex<Said> = Mutex::new((Vec::new(), Vec::new()));

/// Whether the differing range `[a, b)` in `part` is to be said in full:
/// not said before, and its part's count not full.
#[cfg(feature = "diagnostics")]
fn say(a: usize, b: usize, part: &'static str) -> bool {
    let mut said = READS_SAID.lock().unwrap_or_else(|e| e.into_inner());
    let (ranges, parts) = &mut *said;
    if ranges.len() >= reads::SAID_IN_ALL || ranges.contains(&(a, b - a)) {
        return false;
    }
    let at = match parts.iter().position(|(p, _)| *p == part) {
        Some(at) => at,
        None => {
            parts.push((part, 0));
            parts.len() - 1
        }
    };
    if parts[at].1 >= reads::SAID_MOST {
        return false;
    }
    parts[at].1 += 1;
    ranges.push((a, b - a));
    true
}

#[cfg(feature = "diagnostics")]
impl Reads {
    /// A bind asks for `len` bytes at title address `address` of the fed
    /// heap (cut to the heap's end), by `ask`, for the program this thread
    /// binds ([`Binding`]).
    pub(crate) fn note(&mut self, address: u64, len: u64, ask: crate::askwhy::Ask) {
        use crate::askwhy::Who;
        if matches!(ask.who(), Who::RootUav | Who::TableUav | Who::CopyDest | Who::HeapViews | Who::RtWhole) {
            READS[reads::KIND].fetch_add(1, Ordering::Relaxed);
            return;
        }
        let Some(declared) = ask.declared() else {
            READS[reads::NO_SIZE].fetch_add(1, Ordering::Relaxed);
            return;
        };
        let len = len.min(declared);
        if len > reads::WIDEST {
            READS[reads::WIDE].fetch_add(1, Ordering::Relaxed);
            return;
        }
        if len != 0 && self.seen.insert((address, len)) {
            if self.ranges.is_empty() {
                self.recorded = FLIPS.load(Ordering::Relaxed);
            }
            self.ranges.push((address, len, (ask.who_words(), PROGRAM.get())));
        }
    }

    /// At the list's submission, before the copies queued are sent: each
    /// range's bytes in title memory against the model, the submission
    /// as this thread prepares it ([`Submitting`], [`Released`]).
    pub(crate) fn check(&mut self) {
        if !self.ranges.is_empty() {
            let (queue, held) = SUBMITTING.get();
            compare(&self.ranges, Sent { queue, held, number: crate::host::started(), recorded: self.recorded });
        }
        self.ranges.clear();
        self.seen.clear();
    }

    /// At the list's reset.
    pub(crate) fn reuse(&mut self) {
        use crate::host::Reuse;
        self.ranges.reuse();
        self.seen.reuse();
    }
}

/// Differing bytes less than this far apart are one run.
#[cfg(feature = "diagnostics")]
const RUN_GAP: usize = 16;
/// The runs of a differing range said and followed, at most: its first.
#[cfg(feature = "diagnostics")]
const RUNS: usize = 8;
/// The bytes of title memory kept from a run's start at the submission,
/// against which an announcement's are held ([`Stated::same`]).
#[cfg(feature = "diagnostics")]
const SAMPLE: usize = 16;
/// The flips after a submission over which its differing ranges are
/// followed: as many as a frame heap has buffers at most, so a range of a
/// frame heap is not followed into its buffer's next frame.
#[cfg(feature = "diagnostics")]
const FOLLOW_FLIPS: u64 = 3;
/// The differing ranges followed at once, at most; more are counted.
#[cfg(feature = "diagnostics")]
const FOLLOW_MOST: usize = 4096;

/// An announcement ([`written`]) that covered the first byte of a run of
/// differing bytes after the list's submission.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Stated {
    event: Event,
    /// Whether the list's flight had landed (`crate::host::finished`).
    landed: bool,
    /// Flips between the submission and the announcement.
    flips: u64,
    /// Whether the announcement carried, from the run's start, the bytes
    /// title memory held at the submission: the bytes the list was sent
    /// beside are the ones the title stated final then.
    same: bool,
}

/// A run of differing bytes of a followed range: title memory `[from, to)`,
/// the first [`SAMPLE`] bytes from `from` at the submission (`n` of them),
/// and the first announcement that covered `from`.
#[cfg(feature = "diagnostics")]
struct Run {
    from: usize,
    to: usize,
    now: [u8; SAMPLE],
    n: u8,
    stated: Option<Stated>,
}

/// A differing range of a list's reads, followed from the list's
/// submission until each of its runs is stated or [`FOLLOW_FLIPS`] flips
/// have passed.
#[cfg(feature = "diagnostics")]
struct Followed {
    /// Its number in the lines.
    id: u64,
    /// Whether the range was said in full: its outcome is said too.
    said: bool,
    /// Title memory `[at, at + len)`, in the heap's part `part`.
    at: usize,
    len: usize,
    part: &'static str,
    asker: Asker,
    sent: Sent,
    /// [`FLIPS`] at the submission.
    flip: u64,
    runs: Vec<Run>,
    /// The range's runs beyond those followed.
    more: u32,
}

#[cfg(feature = "diagnostics")]
impl Followed {
    /// The line said when a range said in full is settled.
    fn line(&self) -> String {
        let stated = self.runs.iter().filter(|r| r.stated.is_some()).count();
        let runs: Vec<String> = self
            .runs
            .iter()
            .map(|r| {
                let place = format!("+{:#x} ({} bytes)", r.from - self.at, r.to - r.from);
                match r.stated {
                    None => format!("{place}: not stated"),
                    Some(s) => format!(
                        "{place}: {} {} {} flips after the submission, {} bytes",
                        s.event.words(),
                        if s.landed { "after its flight landed," } else { "before its flight landed," },
                        s.flips,
                        if s.same { "the same" } else { "other" },
                    ),
                }
            })
            .collect();
        format!(
            "the fed graphics heap's range {} ({:#x} bytes at {:#x} in {}, read by a {} of {}, submission {}) followed to the \
             title's statements: {stated} of its first {} runs of differing bytes (of {}) stated by the flip {FOLLOW_FLIPS} \
             after the submission: {}",
            self.id,
            self.len,
            self.at,
            self.part,
            self.asker.0,
            program_words(self.asker.1),
            self.sent.number,
            self.runs.len(),
            self.runs.len() + self.more as usize,
            runs.join(", "),
        )
    }
}

/// The outcome of a settled range, by its first run: stated before the
/// list's flight landed (the same bytes, other bytes), after it landed and
/// before the next flip (same, other), by flip [`FOLLOW_FLIPS`] (same,
/// other), or not by then.
#[cfg(feature = "diagnostics")]
const OUTCOMES: usize = 7;

#[cfg(feature = "diagnostics")]
fn outcome(stated: Option<Stated>) -> usize {
    match stated {
        Some(s) if !s.landed => usize::from(!s.same),
        Some(s) if s.flips == 0 => 2 + usize::from(!s.same),
        Some(s) => 4 + usize::from(!s.same),
        None => 6,
    }
}

/// The ranges settled since the last report, by the heap's part, whether
/// the list was submitted after a flip that followed its recording, and
/// whether it was a released part ([`outcome`]); and the differing ranges
/// not followed ([`FOLLOW_MOST`]).
#[cfg(feature = "diagnostics")]
type OutcomeKey = (&'static str, bool, bool);
#[cfg(feature = "diagnostics")]
static SETTLED: Mutex<Vec<(OutcomeKey, [u64; OUTCOMES])>> = Mutex::new(Vec::new());
#[cfg(feature = "diagnostics")]
static UNFOLLOWED: AtomicU64 = AtomicU64::new(0);

/// The differing ranges being followed, under the feed's lock: a range is
/// added at its list's submission ([`compare`]), every announcement queued
/// marks the runs whose first byte it covers ([`Follow::stated`]), and at
/// each flip the ranges whose runs are all stated, or whose
/// [`FOLLOW_FLIPS`] flips have passed, are settled ([`Follow::flipped`]).
#[cfg(feature = "diagnostics")]
struct Follow {
    ranges: Vec<Followed>,
    /// Each followed run's first byte, its range's place in `ranges` and
    /// its place in that range's runs; sorted by the first byte when
    /// `sorted`.
    index: Vec<(usize, u32, u8)>,
    sorted: bool,
    next: u64,
}

#[cfg(feature = "diagnostics")]
impl Follow {
    const fn new() -> Follow {
        Follow { ranges: Vec::new(), index: Vec::new(), sorted: true, next: 0 }
    }

    /// A differing range `[at, at + now.len())` of a list's reads at its
    /// submission: `runs` its first runs of differing bytes (offsets from
    /// `at`), `more` the others, `now` title memory over it. Its number,
    /// unless [`FOLLOW_MOST`] are followed already.
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        at: usize,
        now: &[u8],
        part: &'static str,
        asker: Asker,
        sent: Sent,
        runs: &[(usize, usize)],
        more: u32,
        said: bool,
    ) -> Option<u64> {
        if self.ranges.len() >= FOLLOW_MOST {
            UNFOLLOWED.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let id = self.next;
        self.next += 1;
        let place = self.ranges.len() as u32;
        let index = &mut self.index;
        let runs = runs
            .iter()
            .enumerate()
            .map(|(k, &(from, to))| {
                let n = SAMPLE.min(now.len() - from);
                let mut sample = [0; SAMPLE];
                sample[..n].copy_from_slice(&now[from..from + n]);
                index.push((at + from, place, k as u8));
                Run { from: at + from, to: at + to, now: sample, n: n as u8, stated: None }
            })
            .collect();
        self.sorted = false;
        self.ranges.push(Followed {
            id,
            said,
            at,
            len: now.len(),
            part,
            asker,
            sent,
            flip: FLIPS.load(Ordering::Relaxed),
            runs,
            more,
        });
        Some(id)
    }

    /// An announcement `event` of `[from, to)` was queued, its bytes now in
    /// `model` (the heap's from `start`): each followed run whose first
    /// byte it covers and that nothing stated yet is stated by it.
    fn stated(&mut self, from: usize, to: usize, event: Event, model: &[u8], start: usize) {
        if self.index.is_empty() {
            return;
        }
        if !self.sorted {
            self.index.sort_unstable_by_key(|r| r.0);
            self.sorted = true;
        }
        let Follow { ranges, index, .. } = self;
        let (flips, finished) = (FLIPS.load(Ordering::Relaxed), crate::host::finished());
        let first = index.partition_point(|r| r.0 < from);
        for &(at, place, k) in index[first..].iter().take_while(|r| r.0 < to) {
            let range = &mut ranges[place as usize];
            let run = &mut range.runs[usize::from(k)];
            if run.stated.is_some() {
                continue;
            }
            let n = usize::from(run.n).min(to - at);
            run.stated = Some(Stated {
                event,
                landed: finished >= range.sent.number,
                flips: flips.saturating_sub(range.flip),
                same: model[at - start..at - start + n] == run.now[..n],
            });
        }
    }

    /// Flip `now` ([`FLIPS`]): the ranges whose runs are all stated, or
    /// whose [`FOLLOW_FLIPS`] flips have passed, are settled and counted;
    /// the lines of those said in full come back.
    fn flipped(&mut self, now: u64) -> Vec<String> {
        let mut lines = Vec::new();
        let before = self.ranges.len();
        let mut settled = SETTLED.lock().unwrap_or_else(|e| e.into_inner());
        self.ranges.retain(|r| {
            if now < r.flip + FOLLOW_FLIPS && r.runs.iter().any(|run| run.stated.is_none()) {
                return true;
            }
            let key = (r.part, r.flip > r.sent.recorded, r.sent.held);
            let at = match settled.iter().position(|(k, _)| *k == key) {
                Some(at) => at,
                None => {
                    settled.push((key, [0; OUTCOMES]));
                    settled.len() - 1
                }
            };
            settled[at].1[outcome(r.runs.first().and_then(|run| run.stated))] += 1;
            if r.said {
                lines.push(r.line());
            }
            false
        });
        if self.ranges.len() != before {
            self.index.clear();
            for (place, r) in self.ranges.iter().enumerate() {
                for (k, run) in r.runs.iter().enumerate() {
                    self.index.push((run.from, place as u32, k as u8));
                }
            }
            self.sorted = false;
        }
        lines
    }
}

/// The ranges a list being submitted reads in the fed heap (the first
/// address, the bytes, who asked), outside the card's own: title memory now
/// against the model, under the feed's lock (every announcement so far is
/// in the model, and its copy goes ahead of the submission). A range that
/// differs is counted by its reader ([`ReaderKey`]), followed ([`Follow`]),
/// and the first [`reads::SAID_MOST`] apart ones of each part since the
/// last report are said with
/// the list's submission, the runs of differing bytes, and sixteen bytes of
/// both from the first that differs.
#[cfg(feature = "diagnostics")]
fn compare(ranges: &[(u64, u64, Asker)], sent: Sent) {
    let add = |at: usize, n: u64| {
        READS[at].fetch_add(n, Ordering::Relaxed);
    };
    let mut feed = feed();
    let Feed { heap, model, follow, cards_own, regions, .. } = &mut *feed;
    let (Some(heap), Some(model)) = (heap.as_ref(), model.as_ref()) else { return };
    let transient = (TRANSIENT[0].load(Ordering::Relaxed) as usize, TRANSIENT[1].load(Ordering::Relaxed) as usize);
    let late = FLIPS.load(Ordering::Relaxed).saturating_sub(sent.recorded);
    let mut now: Vec<u8> = Vec::new();
    for &(address, len, asker) in ranges {
        let (from, to) = ((address as usize).max(heap.start), (address.saturating_add(len) as usize).min(heap.end));
        if from >= to {
            continue;
        }
        let pieces = outside(from, to, cards_own.as_slice());
        if pieces.iter().map(|&(a, b)| b - a).sum::<usize>() < to - from {
            add(reads::OWN, 1);
        }
        for (a, b) in pieces {
            now.resize(b - a, 0);
            if !crate::safecopy::copy_known(a as *const u8, now.as_mut_ptr(), b - a) && !crate::host::read_title(a as *const u8, &mut now) {
                add(reads::UNREAD, 1);
                continue;
            }
            add(reads::RANGES, 1);
            add(reads::BYTES, (b - a) as u64);
            let went = &model[a - heap.start..b - heap.start];
            if now.as_slice() == went {
                continue;
            }
            // The differing bytes, and their runs (offsets from `a`): the
            // first [`RUNS`] kept, the others counted.
            let mut runs: Vec<(usize, usize)> = Vec::new();
            let (mut differing, mut more, mut end, mut kept) = (0u64, 0u32, None::<usize>, false);
            for (i, _) in now.iter().zip(went).enumerate().filter(|(_, (x, y))| x != y) {
                differing += 1;
                if end.is_some_and(|e| i < e + RUN_GAP) {
                    if kept && let Some(run) = runs.last_mut() {
                        run.1 = i + 1;
                    }
                } else {
                    kept = runs.len() < RUNS;
                    if kept {
                        runs.push((i, i + 1));
                    } else {
                        more += 1;
                    }
                }
                end = Some(i + 1);
            }
            let first = runs.first().map_or(0, |r| r.0);
            let in_transient = (transient.0..transient.1).contains(&a);
            let part = if in_transient {
                "the transient pool"
            } else {
                regions.iter().find(|r| (r.from..r.to).contains(&a)).map_or("elsewhere in the heap", |r| r.name)
            };
            add(reads::DIFFER, 1);
            add(reads::DIFFER_BYTES, differing);
            add(reads::DIFFER_TRANSIENT, u64::from(in_transient));
            {
                let key = (asker, part, sent.queue, sent.held, late > 0);
                let mut by = READS_BY.lock().unwrap_or_else(|e| e.into_inner());
                match by.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, n)) => {
                        n.0 += 1;
                        n.1 += differing;
                    }
                    None => by.push((key, (1, differing))),
                }
            }
            let said = say(a, b, part);
            let id = follow.add(a, &now, part, asker, sent, &runs, more, said);
            if said {
                let hex = |bytes: &[u8]| bytes[first..bytes.len().min(first + 16)].iter().map(|b| format!("{b:02x}")).collect::<String>();
                let places: Vec<String> = runs.iter().map(|&(x, y)| format!("+{x:#x} ({} bytes)", y - x)).collect();
                tracing::warn!(
                    "the fed graphics heap at a list's submission (frame {}, submission {} to the {} queue{}, {late} flips after \
                     its binds were recorded): the {:#x} bytes at {a:#x} in {part} that a {} of {} reads differ from what \
                     went up in {differing} bytes, in {} runs (bytes under {RUN_GAP} apart are one run), the first {}; at \
                     +{first:#x}: went up {}, there now {}; the ask was {len:#x} bytes at {address:#x}; {}",
                    crate::frame::current(),
                    sent.number,
                    queue_words(sent.queue),
                    if sent.held { ", a part held behind a wait and released" } else { "" },
                    b - a,
                    asker.0,
                    program_words(asker.1),
                    runs.len() + more as usize,
                    places.join(", "),
                    hex(went),
                    hex(&now),
                    match id {
                        Some(id) => format!("followed as range {id}"),
                        None => format!("not followed ({FOLLOW_MOST} are)"),
                    },
                );
            }
        }
    }
}

/// A host queue's name for the check's lines.
#[cfg(feature = "diagnostics")]
fn queue_words(queue: usize) -> &'static str {
    if queue == usize::MAX { "unknown" } else { crate::queues::name(queue) }
}

/// The diagnostics report's lines of the check ([`CHECKED`], [`READS`],
/// [`SETTLED`]), per frame.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if !check_on() {
        return;
    }
    let [flips, bytes, pages, own] = CHECKED.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    tracing::debug!(
        "the fed graphics heap's check per frame: {flips:.2} flips checked, {bytes:.0} bytes of title memory differing \
         from what went up, in {pages:.1} pages of 4 KiB, {own:.0} of the bytes in the card's own ranges"
    );
    let r = READS.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    let mut by = std::mem::take(&mut *READS_BY.lock().unwrap_or_else(|e| e.into_inner()));
    by.sort_unstable_by_key(|&(_, (ranges, _))| std::cmp::Reverse(ranges));
    let (named, rest) = by.split_at(by.len().min(reads::READERS_SAID));
    let mut readers: Vec<String> = named
        .iter()
        .map(|&(((who, program), part, queue, held, late), (ranges, bytes))| {
            format!(
                "a {who} of {} in {part}, {} queue{}{}: {ranges} ({bytes} bytes)",
                program_words(program),
                queue_words(queue),
                if held { ", released parts" } else { "" },
                if late { ", submitted after a flip since their recording" } else { "" },
            )
        })
        .collect();
    if !rest.is_empty() {
        readers.push(format!(
            "{} other readers: {} ({} bytes)",
            rest.len(),
            rest.iter().map(|(_, (n, _))| n).sum::<u64>(),
            rest.iter().map(|(_, (_, b))| b).sum::<u64>()
        ));
    }
    tracing::debug!(
        "the fed graphics heap's reads at lists' submissions per frame: {:.1} ranges ({:.2} MB) of binds compared with \
         what went up, {:.2} differing ({:.1} bytes), {:.2} of them in the transient pool; not compared: {:.1} asks with \
         no size, {:.1} of what the card writes or of a whole copy, {:.1} wider than {} bytes, {:.2} ranges cut for the \
         card's own memory, {:.2} not readable; differing since the last line, by reader (ranges, not per frame): [{}]; \
         said in full since the start {} (at most {} apart ones of each part between two lines)",
        r[reads::RANGES],
        r[reads::BYTES] / 1e6,
        r[reads::DIFFER],
        r[reads::DIFFER_BYTES],
        r[reads::DIFFER_TRANSIENT],
        r[reads::NO_SIZE],
        r[reads::KIND],
        r[reads::WIDE],
        reads::WIDEST,
        r[reads::OWN],
        r[reads::UNREAD],
        readers.join(", "),
        READS_SAID.lock().unwrap_or_else(|e| e.into_inner()).0.len(),
        reads::SAID_MOST,
    );
    READS_SAID.lock().unwrap_or_else(|e| e.into_inner()).1.clear();
    let settled = std::mem::take(&mut *SETTLED.lock().unwrap_or_else(|e| e.into_inner()));
    let settled: Vec<String> = settled
        .iter()
        .map(|&((part, late, held), n)| {
            format!(
                "{part}, lists submitted {}{}: before their flights landed {}/{}, after and before the next flip {}/{}, by \
                 flip {FOLLOW_FLIPS} {}/{}, not stated {}",
                if late { "after a flip since their recording" } else { "in the frame they were recorded in" },
                if held { ", released parts" } else { "" },
                n[0],
                n[1],
                n[2],
                n[3],
                n[4],
                n[5],
                n[6],
            )
        })
        .collect();
    tracing::debug!(
        "the fed graphics heap's differing ranges settled since the last line (ranges, not per frame), by the first \
         announcement after the submission that covered the first byte of their first run of differing bytes, the \
         same/other bytes as title memory held there at the submission: [{}]; {} differing ranges not followed",
        settled.join("; "),
        UNFOLLOWED.swap(0, Ordering::Relaxed),
    );
}

/// For the frame line, when the heap is fed: per frame, the copies queued
/// and their megabytes by [`Event`], the ranges refused and dropped, and
/// the microseconds announcements held the feed's lock. (What the copy
/// queue was sent, and the submissions put behind it: `crate::host`
/// `copy_line`.)
pub(crate) fn line(frames: f64) {
    if lockstat() {
        ls_line(frames);
    }
    let mut c: [u64; 2 * EVENTS + 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed));
    // LARP_FEED_LANES: the lanes' copies by event and their ranges refused
    // join the feed's.
    let lanes_counts = lanes().then(|| TICKETS.counts());
    if let Some(lc) = &lanes_counts {
        for (sum, n) in c.iter_mut().zip(&lc[..LC_REFUSED + 2]) {
            *sum += n;
        }
    }
    if !made() {
        return;
    }
    if let Some(lc) = &lanes_counts {
        lanes_line(frames, lc);
    }
    if ahead() {
        ahead_line(frames);
    }
    crate::host::scatter::line(frames);
    crate::feedaside::line(frames);
    let n = |v: u64| v as f64 / frames;
    let mb = |v: u64| v as f64 / 1e6 / frames;
    let e = |event: Event| (n(c[2 * event as usize]), mb(c[2 * event as usize + 1]));
    let [w, f, r, k, t, m, p, i, l] = [
        Event::WriteBack,
        Event::Flip,
        Event::TransientRelease,
        Event::TransientKick,
        Event::TransientRetired,
        Event::Material,
        Event::RecordPool,
        Event::InstanceLists,
        Event::Layer,
    ]
    .map(e);
    tracing::debug!(
        "the fed graphics heap per frame: copies queued (MB) at cache write-backs {:.1} ({:.2}), the frame heaps' flip \
         {:.1} ({:.2}), transient releases {:.1} ({:.2}), transient kicks {:.1} ({:.2}), retired transient pages still held at an \
         enqueue {:.1} ({:.2}), the material constants {:.1} \
         ({:.2}), the record pool {:.1} ({:.2}), views' instance lists {:.1} ({:.2}), writes of ours {:.1} ({:.2}); ranges refused in the card's own \
         memory {:.2} ({:.3} MB), dropped before \
         the card buffer was made {:.2} ({:.3} MB); the feed's lock held by announcements {:.0} microseconds; reads of \
         title memory that faulted {:.2}",
        w.0,
        w.1,
        f.0,
        f.1,
        r.0,
        r.1,
        k.0,
        k.1,
        t.0,
        t.1,
        m.0,
        m.1,
        p.0,
        p.1,
        i.0,
        i.1,
        l.0,
        l.1,
        n(c[REFUSED]),
        mb(c[REFUSED + 1]),
        n(c[DROPPED]),
        mb(c[DROPPED + 1]),
        n(c[HELD_US]),
        n(c[FAULTED]),
    );
    let d = DIRECT.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    if d[1] > 0.0 {
        tracing::debug!(
            "the fed graphics heap written directly per frame: {:.1} announcements, {:.2} MB (LARP_HEAP_DIRECT)",
            d[0],
            d[1] / 1e6,
        );
    }
    lie_line(frames);
}

/// How the copies of the sends since the last line lie in the card buffer
/// ([`lie`]): sends, their copies; of the copies, sorted by where they go
/// in their send and each held against the furthest byte those before it
/// reach, those that begin before it, at it (and of these, those whose
/// upload piece also begins where that copy's ends), within [`LIE_NEAR`]
/// bytes behind it and those bytes, within [`LIE_CLOSE`] and those bytes,
/// and further.
static LIE: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
const LIE_NEAR: u64 = 64;
const LIE_CLOSE: u64 = 4096;

/// Counts how the copies of one send lie in the card buffer ([`LIE`]), for
/// what fewer and larger copies could be: copies that touch are one copy
/// if their upload pieces touch as well; copies with a gap between are one
/// only by a copy that writes the gap too.
fn lie(copies: &[CopyUp]) {
    let mut order: Vec<&CopyUp> = copies.iter().collect();
    order.sort_unstable_by_key(|q| q.at);
    let mut counts = [0u64; 10];
    (counts[0], counts[1]) = (1, order.len() as u64);
    // The copy before that reaches furthest.
    let mut reach: Option<&CopyUp> = None;
    for q in order {
        if let Some(r) = reach {
            let end = r.at + r.len;
            match q.at.checked_sub(end) {
                None => counts[2] += 1,
                Some(0) => {
                    counts[3] += 1;
                    counts[4] += u64::from(q.from == r.from && q.offset == r.offset + r.len);
                }
                Some(gap) if gap <= LIE_NEAR => (counts[5], counts[6]) = (counts[5] + 1, counts[6] + gap),
                Some(gap) if gap <= LIE_CLOSE => (counts[7], counts[8]) = (counts[7] + 1, counts[8] + gap),
                Some(_) => counts[9] += 1,
            }
            if q.at + q.len <= end {
                continue;
            }
        }
        reach = Some(q);
    }
    for (sum, n) in LIE.iter().zip(counts) {
        sum.fetch_add(n, Ordering::Relaxed);
    }
}

/// Cuts a `Staging` piece of `len` bytes and marks it taken by submission `number`.
fn cut_staging(len: u64, number: u64) -> Option<Piece> {
    cut_staging_for(len, Some(number))
}

/// [`cut_staging`]; with no `number` (LARP_FEED_AHEAD, a round of the
/// packer's) the piece waits in its arena, as an announcement's does, until
/// the send that takes its copy marks it taken ([`take_for_send_ahead`]).
fn cut_staging_for(len: u64, number: Option<u64>) -> Option<Piece> {
    let mut made: Option<Made> = None;
    loop {
        let (mut feed, ls) = feed_ls();
        match feed.staging.cut_from(len, &mut made) {
            Ok(piece) => {
                if let Some(number) = number {
                    feed.staging.taken(piece.arena, number);
                }
                drop(feed);
                ls_done(LS_CUT, ls);
                drop(made);
                return Some(piece);
            }
            Err(want) => {
                drop(feed);
                ls_done(LS_CUT, ls);
                drop(made.take());
                match want.make() {
                    Some(m) => made = Some(m),
                    None => {
                        no_upload_memory();
                        return None;
                    }
                }
            }
        }
    }
}

/// Behind [`line`], where sends were counted ([`lie`]).
fn lie_line(frames: f64) {
    let c = LIE.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    if c[0] == 0.0 {
        return;
    }
    tracing::info!(
        "the fed graphics heap's copies by where they lie (LARP_CARD_TIMES), per frame: {:.1} sends of {:.1} copies; sorted by where they go in their send, each against the furthest byte those before it reach: {:.1} begin          before it, {:.1} at it ({:.1} of them with their upload pieces touching too), {:.1} within {LIE_NEAR} bytes          behind it ({:.0} bytes between), {:.1} within {LIE_CLOSE} ({:.1} KB between), {:.1} further; the first of          each send and those further make {:.1} blocks",
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
        c[7],
        c[8] / 1e3,
        c[9],
        c[0] + c[9],
    );
}

/// Whether copies wait for a submission ([`send`]).
pub(crate) fn queued() -> bool {
    // (LARP_FEED_AHEAD: or packed by a round and not yet taken by a send.)
    // (LARP_FEED_RETAKE: or lost for want of upload memory.)
    QUEUED.load(Ordering::Acquire) || AHEAD.waiting() || ANY_LOST.load(Ordering::Acquire)
}

/// LARP_FEED_COPY_ASIDE: a send is about to hand `copies` to the host:
/// returns once the bytes of each are in its upload memory.
fn bytes_in(copies: &[Queued]) {
    if !crate::feedaside::on() {
        return;
    }
    let last = copies.iter().map(|q| q.aside).max().unwrap_or(0);
    if last != 0 {
        crate::feedaside::sent_up_to(last);
    }
}

fn lie_queued(copies: &[Queued]) {
    let mut order: Vec<&Queued> = copies.iter().collect();
    order.sort_unstable_by_key(|q| q.at);
    let mut counts = [0u64; 10];
    (counts[0], counts[1]) = (1, order.len() as u64);
    let mut reach: Option<&Queued> = None;
    for q in order {
        if let Some(r) = reach {
            let end = r.at + r.len;
            match q.at.checked_sub(end) {
                None => counts[2] += 1,
                Some(0) => {
                    counts[3] += 1;
                    counts[4] += u64::from(q.buffer == r.buffer && q.offset == r.offset + r.len);
                }
                Some(gap) if gap <= LIE_NEAR => (counts[5], counts[6]) = (counts[5] + 1, counts[6] + gap),
                Some(gap) if gap <= LIE_CLOSE => (counts[7], counts[8]) = (counts[7] + 1, counts[8] + gap),
                Some(_) => counts[9] += 1,
            }
            if q.at + q.len <= end {
                continue;
            }
        }
        reach = Some(q);
    }
    for (sum, n) in LIE.iter().zip(counts) {
        sum.fetch_add(n, Ordering::Relaxed);
    }
}

/// One small write staged in `Feed::small_bytes`: its offset from the heap's
/// start, its offset in the staged bytes, its length and its sequence (with
/// LARP_FEED_LANES its ticket, [`lanes`]).
type SmallSpan = (u64, usize, usize, u64);

/// A run to copy: (offset from the heap's start, whether its bytes are in the
/// merged bytes (else in the staged ones), their offset there, length).
type SmallRun = (u64, bool, usize, usize);

/// `LARP_HEAP_COALESCE_WIDE=1` (off unless asked for): the fed heap's small
/// writes a gap of at most [`WIDE_GAP`] bytes apart, outside the card's own
/// ranges, go up as one copy with the gap's bytes read from title memory at
/// the send ([`Bridge`]); a small write's bytes are staged without zeroing
/// them first; a run whose latest write covers it whole goes up from that
/// write alone; and small writes a larger write queued after them covers
/// whole are dropped ([`Feed::queue`]). Port of larpcity/larp#6315
/// (Koscheiles), GPL-3.0, to FAVELA's feed (which stages writes of up to
/// [`SMALL_LIMIT`] and merges touching ones already, where upstream's staged
/// 4 KiB and bridged 512 B).
fn coalesce_wide() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_HEAP_COALESCE_WIDE");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                gap = WIDE_GAP,
                "the fed graphics heap: small writes a gap apart go up as one copy (LARP_HEAP_COALESCE_WIDE)"
            );
        }
        on
    })
}

/// `LARP_FEED_NO_ZERO` (on by default since 0.6.28, read once): a small write's
/// bytes are staged without zeroing their room first, as `coalesce_wide`
/// does ([`take_append`]), and nothing else changes: the same bytes end up in
/// the same place.
fn no_zero() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::asked("LARP_FEED_NO_ZERO").unwrap_or(true);
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "the fed graphics heap: small writes are staged without zeroing their room first (LARP_FEED_NO_ZERO)"
            );
        }
        on
    })
}

/// [`no_zero`] for a write now: a route may alternate it (`crate::alternate`).
#[inline]
fn no_zero_now() -> bool {
    crate::alternate::held(crate::alternate::Switch::FeedNoZero).unwrap_or_else(no_zero)
}

/// The largest gap between two small writes' runs bridged ([`coalesce_wide`]).
const WIDE_GAP: u64 = 4096;
/// The most bytes one bridged run spans.
const WIDE_RUN_MOST: u64 = 1 << 20;
/// The most gap bytes bridged in one send.
const WIDE_BRIDGED_MOST: u64 = 2 << 20;

/// What bridging the gaps between small writes needs ([`coalesce_wide`]):
/// the heap's title start, where the gaps' bytes are read, and the card's
/// own ranges as offsets from it, which a gap never crosses.
struct Bridge {
    start: usize,
    cards_own: Vec<(u64, u64)>,
    /// The largest gap bridged: [`WIDE_GAP`], or what
    /// `LARP_FEED_AHEAD_BRIDGE` says ([`ahead_bridge`]).
    gap: u64,
}

impl Bridge {
    /// For the feed as it is (under its lock): `None` with the switch off,
    /// before the card's own ranges are known (bridging could write over the
    /// card's own bytes) or with the check on (its model has no gap bytes).
    fn of(feed: &Feed) -> Option<Bridge> {
        if !coalesce_wide() || feed.cards_own.is_empty() {
            return None;
        }
        // With a direct copy (LARP_HEAP_DIRECT): no bridging. A bridged
        // run's copy covers its gaps' whole span; a direct write inside
        // the span after the run was staged would be put back by it
        // (PLANO-0616 P3's reviewers' condition: the direct marks cover
        // the whole span of every joined copy, or there is no bridge).
        if direct_data(feed).is_some() {
            return None;
        }
        #[cfg(feature = "diagnostics")]
        if check_on() {
            return None;
        }
        let heap = feed.heap.as_ref()?;
        let cards_own = feed
            .cards_own
            .iter()
            .filter(|&&(a, b)| a < heap.end && b > heap.start)
            .map(|&(a, b)| ((a.max(heap.start) - heap.start) as u64, (b.min(heap.end) - heap.start) as u64))
            .collect();
        Some(Bridge { start: heap.start, cards_own, gap: WIDE_GAP })
    }

    /// LARP_FEED_AHEAD_BRIDGE: for the feed as it is (under its lock), with
    /// gaps of up to `gap` bytes bridged: `None` with no gap asked for,
    /// before the card's own ranges are known or with the check on, as
    /// [`Bridge::of`]. (No direct copy with LARP_FEED_AHEAD.)
    fn ahead(feed: &Feed, gap: u64) -> Option<Bridge> {
        if gap == 0 || feed.cards_own.is_empty() {
            return None;
        }
        #[cfg(feature = "diagnostics")]
        if check_on() {
            return None;
        }
        let heap = feed.heap.as_ref()?;
        let cards_own = feed
            .cards_own
            .iter()
            .filter(|&&(a, b)| a < heap.end && b > heap.start)
            .map(|&(a, b)| ((a.max(heap.start) - heap.start) as u64, (b.min(heap.end) - heap.start) as u64))
            .collect();
        Some(Bridge { start: heap.start, cards_own, gap })
    }

    /// Whether the gap `[from, to)` (offsets from the heap's start) may be
    /// bridged: it crosses none of the card's own ranges.
    fn may_bridge(&self, from: u64, to: u64) -> bool {
        !self.cards_own.iter().any(|&(a, b)| a < to && b > from)
    }
}

/// The small writes `spans` (their bytes in `bytes`) as runs to copy, in
/// offset order: overlapping or touching writes make one run, with the later
/// write's bytes where they overlap, built in `merged`. With `bridge`
/// ([`coalesce_wide`]) runs a gap apart join too, the gap's bytes read from
/// title memory now, and a run whose latest write covers it whole is that
/// write's bytes alone. Sorts `spans`.
fn small_runs(spans: &mut [SmallSpan], bytes: &[u8], merged: &mut Vec<u8>, bridge: Option<&Bridge>) -> Vec<SmallRun> {
    spans.sort_unstable_by_key(|&(at, _, _, seq)| (at, seq));
    let mut runs: Vec<SmallRun> = Vec::with_capacity(spans.len());
    let mut bridged = 0u64;
    let mut i = 0;
    while i < spans.len() {
        let run_start = spans[i].0;
        let mut run_end = run_start + spans[i].2 as u64;
        let mut gaps = false;
        let mut j = i + 1;
        while j < spans.len() {
            let (at, len) = (spans[j].0, spans[j].2 as u64);
            if at <= run_end {
                run_end = run_end.max(at + len);
                j += 1;
                continue;
            }
            let Some(bridge) = bridge else { break };
            let gap = at - run_end;
            let end = run_end.max(at + len);
            if gap > bridge.gap
                || bridged + gap > WIDE_BRIDGED_MOST
                || end - run_start > WIDE_RUN_MOST
                || !bridge.may_bridge(run_end, at)
            {
                break;
            }
            bridged += gap;
            gaps = true;
            run_end = end;
            j += 1;
        }
        if j == i + 1 {
            runs.push((run_start, false, spans[i].1, spans[i].2));
            i = j;
            continue;
        }
        let run_len = (run_end - run_start) as usize;
        if bridge.is_some()
            && !gaps
            && let Some((off, len)) = full_cover_latest(run_start, run_end, &spans[i..j])
        {
            // The latest write covers the run whole: the earlier ones are under it.
            runs.push((run_start, false, off, len));
            i = j;
            continue;
        }
        let moff = merged.len();
        merged.resize(moff + run_len, 0);
        if let Some(bridge) = bridge
            && gaps
        {
            // The gaps' bytes, from title memory as it is now (in offset order).
            let mut cursor = run_start;
            for &(at, _, len, _) in &spans[i..j] {
                if at > cursor {
                    let rel = (cursor - run_start) as usize;
                    let n = (at - cursor) as usize;
                    take(bridge.start + cursor as usize, merged[moff + rel..moff + rel + n].as_mut_ptr(), n);
                }
                cursor = cursor.max(at + len as u64);
            }
        }
        spans[i..j].sort_unstable_by_key(|&(_, _, _, seq)| seq);
        for &(at, off, len, _) in &spans[i..j] {
            let rel = (at - run_start) as usize;
            merged[moff + rel..moff + rel + len].copy_from_slice(&bytes[off..off + len]);
        }
        runs.push((run_start, true, moff, run_len));
        i = j;
    }
    runs
}

/// If the latest write of `group` (by sequence) covers `[start, end)` whole:
/// where its bytes for that range begin in the staged bytes, and the length.
/// From larpcity/larp#6315 (Koscheiles).
fn full_cover_latest(start: u64, end: u64, group: &[SmallSpan]) -> Option<(usize, usize)> {
    let &(at, off, len, _) = group.iter().max_by_key(|s| s.3)?;
    (at <= start && at + len as u64 >= end).then(|| (off + (start - at) as usize, (end - start) as usize))
}

/// Appends `len` bytes of title memory at `src` to `dst` without zeroing them
/// first on the path that does not fault ([`take`] on a fault). From
/// larpcity/larp#6315 (Koscheiles).
fn take_append(src: usize, dst: &mut Vec<u8>, len: usize) {
    dst.reserve(len);
    let start = dst.len();
    // SAFETY: `reserve` made room for `len` bytes past `start`.
    let into = unsafe { dst.as_mut_ptr().add(start) };
    if crate::safecopy::copy_known(src as *const u8, into, len) {
        // SAFETY: `copy_known` wrote all `len` bytes when it returns true.
        unsafe { dst.set_len(start + len) };
        return;
    }
    count(FAULTED, 1);
    dst.resize(start + len, 0);
    if !crate::host::read_title(src as *const u8, &mut dst[start..start + len]) {
        dst[start..start + len].fill(0);
    }
}

/// Drops the small writes `[from, to)` covers whole (offsets from the heap's
/// start); how many. From larpcity/larp#6315 (Koscheiles).
fn prune_covered(spans: &mut Vec<SmallSpan>, from: u64, to: u64) -> usize {
    let before = spans.len();
    spans.retain(|&(at, _, len, _)| !(at >= from && at + len as u64 <= to));
    before - spans.len()
}

/// What a send lays, in order ([`in_ticket_order`]): small writes' runs
/// (with the merged bytes some of them lie in), or the larger copy at this
/// index.
enum Laid<'a> {
    Runs(&'a [SmallRun], &'a [u8]),
    Large(usize),
}

/// LARP_FEED_LANES: the small writes `spans` (their bytes in `bytes`; the
/// fourth field the ticket) and the larger copies whose tickets are `orders`
/// (ascending), given to `lay` in ticket order: the runs ([`small_runs`]) of
/// the small writes before the first larger copy, that copy, the runs of
/// those between it and the next, and so on. The host records the copies in
/// the order given and never lets an earlier copy land over a later one of
/// the same bytes (`crate::host` `copy_runs`: it is left out if later copies
/// cover it whole, else the later one begins a run behind a barrier), so
/// where writes overlap the one with the latest ticket lands last. With no
/// larger copy the small writes are one group, as without the switch.
/// Sorts `spans`.
fn in_ticket_order(spans: &mut [SmallSpan], bytes: &[u8], orders: &[u64], mut lay: impl FnMut(Laid<'_>)) {
    let mut merged: Vec<u8> = Vec::new();
    if orders.is_empty() {
        if !spans.is_empty() {
            let runs = small_runs(spans, bytes, &mut merged, None);
            lay(Laid::Runs(&runs, &merged));
        }
        return;
    }
    spans.sort_unstable_by_key(|s| s.3);
    let mut from = 0;
    for (k, &order) in orders.iter().enumerate() {
        let to = from + spans[from..].partition_point(|s| s.3 < order);
        if from < to {
            merged.clear();
            let runs = small_runs(&mut spans[from..to], bytes, &mut merged, None);
            lay(Laid::Runs(&runs, &merged));
        }
        lay(Laid::Large(k));
        from = to;
    }
    if from < spans.len() {
        merged.clear();
        let runs = small_runs(&mut spans[from..], bytes, &mut merged, None);
        lay(Laid::Runs(&runs, &merged));
    }
}

/// LARP_FEED_LANES: what a send takes, every staged write with a ticket
/// before its cut: the small writes (the lanes' and those staged under the
/// feed's lock, joined), the larger copies in ticket order, and the card
/// buffer.
///
/// Under the sends' lock ([`Lanes::sender`]): [`QUEUED`] is cleared, then
/// the cut is read (the ticket counter), then the lanes are taken with no
/// feed's lock ([`Lanes::take_below`]), then the feed's lock is taken only
/// for what it holds: its small writes and its larger copies before the cut
/// (both lie in ticket order, their tickets had under that lock; those at
/// the cut or later stay, with their bytes, for the next send) and the
/// staging pieces taken by `number`. A write under the feed's lock with a
/// ticket before the cut was staged in the section that took the ticket, so
/// it is there when the send has the lock. A write with a ticket at the cut
/// or later set [`QUEUED`] after the send cleared it.
///
/// With no `number` the taking is a round of the packer's
/// (`LARP_FEED_LANES_AHEAD`, [`lanes_ahead`]): the same, and the larger
/// copies' staging pieces are taken by no submission yet
/// ([`Packed::waiting`]).
fn gather(number: Option<u64>) -> Option<(Batch, Vec<Queued>, ID3D12Resource)> {
    let mut pool = TICKETS.sender.lock().unwrap_or_else(|e| e.into_inner());
    QUEUED.store(false, Ordering::SeqCst);
    let cut = TICKETS.cut();
    if ahead() {
        TICKETS.taken_to(cut);
        if ahead_bytes() != 0 {
            AHEAD_BYTES.store(0, Ordering::Relaxed);
        }
    }
    let mut joined = pool.pop().unwrap_or_default();
    TICKETS.take_below(cut, &mut pool, &mut joined);
    let mut locked = Batch::new();
    let mut rest = pool.pop().unwrap_or_default();
    let (queued, buffer) = {
        let (mut feed, ls) = feed_ls();
        let Some(buffer) = feed.heap.as_ref().map(|heap| heap.shadow.buffer.clone()) else {
            drop(feed);
            ls_done(LS_SEND, ls);
            joined.clear();
            pool.push(joined);
            pool.push(rest);
            return None;
        };
        if !feed.small_spans.is_empty() {
            locked.bytes = std::mem::take(&mut feed.small_bytes);
            locked.spans = std::mem::take(&mut feed.small_spans);
            locked.split(cut, &mut rest);
            feed.small_bytes = std::mem::take(&mut rest.bytes);
            feed.small_spans = std::mem::take(&mut rest.spans);
        }
        let keep = feed.queued.partition_point(|q| q.order < cut);
        let later = feed.queued.split_off(keep);
        let queued = std::mem::replace(&mut feed.queued, later);
        if let Some(number) = number {
            for q in &queued {
                feed.staging.taken(q.arena, number);
            }
        }
        cut_direct(&mut feed);
        drop(feed);
        ls_done(LS_SEND, ls);
        (queued, buffer)
    };
    locked.join_into(&mut joined);
    for spare in [locked, rest] {
        if spare.bytes.capacity() > 0 && pool.len() < 16 {
            pool.push(spare);
        }
    }
    if joined.spans.is_empty() && queued.is_empty() {
        joined.clear();
        pool.push(joined);
        return None;
    }
    Some((joined, queued, buffer))
}

/// Small writes' runs packed into as few staging pieces as may be, each
/// piece taken by submission `number`, and their copies appended to `out`
/// in the runs' order; pieces with a buffer of their own to `own_buffers`.
/// With no `number` (LARP_FEED_AHEAD, a round of the packer's) the pieces
/// are taken by no submission yet, and the arenas of those cut from one are
/// appended to `waiting`, once a piece ([`cut_staging_for`]).
fn stage_runs_for(
    runs: &[SmallRun],
    bytes: &[u8],
    merged: &[u8],
    number: Option<u64>,
    out: &mut Vec<Queued>,
    own_buffers: &mut Vec<(ID3D12Resource, usize)>,
    waiting: &mut Vec<usize>,
) {
    let mut idx = 0;
    while idx < runs.len() {
        let mut chunk_bytes = 0usize;
        let mut end = idx;
        while end < runs.len() {
            let len = runs[end].3;
            if chunk_bytes > 0 && chunk_bytes + len > STAGING_CHUNK_MAX {
                break;
            }
            chunk_bytes += len;
            end += 1;
            if chunk_bytes >= STAGING_CHUNK_MAX {
                break;
            }
        }
        if let Some(piece) = cut_staging_for(chunk_bytes as u64, number) {
            if number.is_none()
                && let Some(arena) = piece.arena
            {
                waiting.push(arena);
            }
            let mut cursor = 0usize;
            for &(at, from_merged, off, len) in &runs[idx..end] {
                let src = if from_merged { &merged[off..off + len] } else { &bytes[off..off + len] };
                // SAFETY: `piece.data` maps `chunk_bytes` of write-combined upload memory.
                unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), piece.data.add(cursor), len) };
                out.push(Queued {
                    buffer: piece.buffer.clone(),
                    offset: piece.offset + cursor as u64,
                    // Non-arena pieces are retired once via `own_buffers`.
                    arena: Some(usize::MAX),
                    at,
                    len: len as u64,
                    order: 0,
                    aside: 0,
                });
                cursor += len;
            }
            if piece.arena.is_none() {
                own_buffers.push((piece.buffer, chunk_bytes));
            }
        } else {
            lost(runs[idx..end].iter().map(|r| (r.0, r.3 as u64)));
        }
        idx = end;
    }
}

/// Small writes and larger copies as copies in ticket (or sequence) order
/// ([`in_ticket_order`]), the small ones' pieces cut as [`stage_runs_for`]
/// says.
fn stage_ordered(
    spans: &mut [SmallSpan],
    bytes: &[u8],
    queued: Vec<Queued>,
    number: Option<u64>,
    out: &mut Vec<Queued>,
    own_buffers: &mut Vec<(ID3D12Resource, usize)>,
    waiting: &mut Vec<usize>,
) {
    debug_assert!(queued.windows(2).all(|pair| pair[0].order < pair[1].order));
    let orders: Vec<u64> = queued.iter().map(|q| q.order).collect();
    let mut larger: Vec<Option<Queued>> = queued.into_iter().map(Some).collect();
    in_ticket_order(spans, bytes, &orders, |laid| match laid {
        Laid::Runs(runs, merged) => stage_runs_for(runs, bytes, merged, number, out, own_buffers, waiting),
        Laid::Large(k) => out.extend(larger[k].take()),
    });
}

/// LARP_FEED_LANES: what [`gather`] took, as copies in ticket order
/// ([`stage_ordered`]). `number`: the submission whose send this is, which
/// takes the pieces; none for a round of the packer's, whose pieces wait
/// ([`Packed::waiting`]). `None`: nothing was staged.
fn pack_lanes(number: Option<u64>) -> Option<Packed> {
    let (mut small, queued, buffer) = gather(number)?;
    let mut out: Vec<Queued> = Vec::with_capacity(small.spans.len() + queued.len());
    let mut own_buffers: Vec<(ID3D12Resource, usize)> = Vec::new();
    let mut waiting: Vec<usize> = Vec::new();
    if number.is_none() {
        waiting.extend(queued.iter().filter_map(|q| q.arena));
    }
    stage_ordered(&mut small.spans, &small.bytes, queued, number, &mut out, &mut own_buffers, &mut waiting);
    small.clear();
    {
        let mut pool = TICKETS.sender.lock().unwrap_or_else(|e| e.into_inner());
        if pool.len() < 16 {
            pool.push(small);
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(Packed { out, own_buffers, waiting, buffer, recording: None })
}

/// [`take_for_send`] with LARP_FEED_LANES and no packer ([`pack_lanes`]).
fn take_for_send_lanes(number: u64) -> Option<(Vec<Queued>, ID3D12Resource, Vec<(ID3D12Resource, usize)>)> {
    let Packed { out, own_buffers, buffer, .. } = pack_lanes(Some(number))?;
    bytes_in(&out);
    if crate::cardzones::times() {
        lie_queued(&out);
    }
    Some((out, buffer, own_buffers))
}

/// `LARP_FEED_AHEAD=1` (off unless asked for, read once): the work a send
/// did on the fed heap's staged writes (sorting the small writes, joining
/// those that touch, copying them into upload memory, a copy made for each
/// run) is done ahead of it in rounds by a thread of ours, the packer
/// (`crate::feedahead`); the send takes what the rounds packed and packs
/// itself only what was staged since the last round.
///
/// A round takes everything the feed holds in one section of the feed's
/// lock, exactly as a send does (the small writes, and the larger copies
/// queued behind them), so the batches lie in the order their bytes were
/// taken. A send hands the host every batch in that order, its own last:
/// within a batch the small writes are joined with the later write's bytes
/// where they overlap ([`small_runs`]) and the larger copies follow in the
/// order queued, as a send without the switch lays them; between batches
/// the host never lets an earlier copy land over a later one of the same
/// bytes (`crate::host` `copy_runs`: it is left out if later copies cover
/// it whole, else the later one begins a run behind the earlier). So the
/// card buffer holds after a send the bytes it holds without the switch:
/// every write announced before the send, the latest where they overlap.
/// What changes is the thread that packs them, and that bytes written twice
/// between two sends may go up twice.
///
/// A round is asked for when an announcement leaves [`ahead_spans`] small
/// writes or more staged, or a larger copy queued (small writes behind one
/// take the upload-memory path until the feed is taken), and at the start
/// of every submission's preparing ([`submitting`]), so that the packing
/// runs beside the preparing of the lists and not behind it.
///
/// A round's pieces of upload memory are taken by no submission when they
/// are cut: they wait in their arenas, as an announcement's larger copy
/// does, and the send that takes their copies marks them taken by its
/// number ([`take_for_send_ahead`]), so no arena is cut from again before
/// that submission has finished.
///
/// Not with `LARP_FEED_SPLIT`, `LARP_FEED_K5` (their sends lay the writes by
/// sequence, which the rounds do not carry), `LARP_HEAP_COALESCE_WIDE` (its
/// gaps are read from title memory at the send) or `LARP_HEAP_DIRECT`; with
/// `LARP_FEED_LANES` only where `LARP_FEED_LANES_AHEAD` asks for both
/// ([`lanes_ahead`]).
pub(crate) fn ahead() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = crate::alternate::wanted(crate::alternate::Switch::FeedAhead, larp_core::switch::on("LARP_FEED_AHEAD"));
        let on = asked
            && ahead_allowed(
                split() || k5() || coalesce_wide() || crate::perf_flags::heap_direct(),
                lanes(),
                lanes_ahead(),
            );
        let mut packer = false;
        if on {
            AHEAD.started();
            let spawned = std::thread::Builder::new().name("larp-feed-packer".into()).spawn(|| {
                while AHEAD.round_then(&mut pack_round, &mut record_round) {}
            });
            match spawned {
                Ok(_) => packer = true,
                Err(e) => {
                    AHEAD.ended();
                    tracing::warn!(target: "larp_gpu::host", error = %e, "the fed graphics heap: no thread for the packer; the sends pack everything themselves (LARP_FEED_AHEAD)");
                }
            }
        }
        if asked {
            tracing::info!(
                target: "larp_gpu::host",
                on,
                asked,
                packer,
                spans = ahead_spans(),
                "the fed graphics heap: staged writes packed ahead of the sends by a thread of ours (LARP_FEED_AHEAD)"
            );
        }
        on
    })
}

/// `LARP_FEED_LANES_AHEAD=1` (off unless asked for, read once; FAVELA):
/// `LARP_FEED_LANES` and `LARP_FEED_AHEAD` run together, where the packer
/// gave way to the lanes: the small announcements take no lock of the
/// feed's, and the sends find most of the writes packed.
///
/// A round of the packer's is then a taking like a lanes' send
/// ([`gather`], [`pack_lanes`]): it reads its cut of the ticket counter,
/// waits for the announcements in flight before it, takes every write with
/// a ticket before the cut and lays them in ticket order. What the two
/// switches each promise still holds, and that is all that is needed:
///
/// - Takings go one at a time, a send's own behind every round, with no
///   round under way ([`crate::feedahead`]); and the counter only grows. So
///   a batch holds the tickets from the cut before it to its own, no batch
///   misses one or has one of another's, and the batches one after the
///   other are the writes in ticket order from the first to the last, as
///   one send without the packer lays them.
/// - A write is always asked for: a taking clears [`QUEUED`] before it reads
///   its cut, so a write past the cut finds it cleared and sets it; and one
///   a round took is said by the round before that ([`queued`] asks both,
///   in that order).
/// - Nobody waits in a circle: an announcement in a lane holds that lane
///   alone and waits for nothing; the packer waits for announcements in
///   flight, and then for the feed's lock; a send waits for the round under
///   way, as it waited for the same announcements itself. A change of the
///   card's own ranges waits for announcements alone, as before.
///
/// The announcements ask for a round by their tickets
/// ([`Lanes::round_due`]), since nobody holds the count of the writes staged
/// in all lanes; no larger copy asks for one, since behind one the small
/// writes stay small. `LARP_FEED_AHEAD_BRIDGE` bridges nothing here.
fn lanes_ahead() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_FEED_LANES_AHEAD");
        if asked {
            tracing::info!(
                target: "larp_gpu::host",
                lanes = lanes(),
                "the fed graphics heap: the packer's rounds take the lanes' writes too, in ticket order (LARP_FEED_LANES_AHEAD)"
            );
        }
        asked
    })
}

/// Whether the packer may run ([`ahead`]) beside what else is on: `others`,
/// a switch whose sends lay the writes another way; `lanes`; and whether
/// the lanes and the packer are asked for `together` ([`lanes_ahead`]).
fn ahead_allowed(others: bool, lanes: bool, together: bool) -> bool {
    !others && (!lanes || together)
}

/// The small writes staged that ask for a round ahead of the next send
/// ([`ahead`]) unless `LARP_FEED_AHEAD_SPANS` says another number; 0 there:
/// rounds are asked for only at the start of a submission's preparing.
const AHEAD_SPANS: usize = 1024;

/// `LARP_FEED_AHEAD_SPANS` (read once), or [`AHEAD_SPANS`].
fn ahead_spans() -> usize {
    static SPANS: OnceLock<usize> = OnceLock::new();
    *SPANS.get_or_init(|| {
        let said = std::env::var("LARP_FEED_AHEAD_SPANS").ok();
        ahead_spans_of(said.as_deref())
    })
}

/// [`ahead_spans`] of what the variable says: a number, else the default.
fn ahead_spans_of(said: Option<&str>) -> usize {
    said.and_then(|v| v.trim().parse().ok()).unwrap_or(AHEAD_SPANS)
}

/// `LARP_FEED_AHEAD_BYTES=<bytes>` (0, off, unless asked for; read once;
/// FAVELA 30/12, not measured in the game; only with the lanes and the packer
/// together, [`lanes_ahead`]): a round is asked for too each time the lanes'
/// writes of [`BYTES_COUNTED`] or more add up to that many bytes since the
/// last taking.
///
/// In an hour of play the sends waited about three times a frame for a round
/// under way, 1.5 ms a frame with 230 copies in it and up to 7 ms in the slow
/// stretches: what a round costs is its bytes (some 10 to 20 MB of small
/// writes a frame, copied into upload memory), and the tickets do not see
/// them, 490 writes being 9.8 MB. Those rounds are asked for by the
/// submission ([`submitting`]), whose send then comes while they run. Asked
/// for as the bytes are announced, they run while the title still records.
///
/// It changes when a round begins and nothing else: a round may be asked for
/// at any moment ([`crate::feedahead::Ahead::ask`]), and the batches lie in
/// the order taken as before.
fn ahead_bytes() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| {
        let asked = std::env::var("LARP_FEED_AHEAD_BYTES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let most = if ahead() && lanes() { asked } else { 0 };
        if asked != 0 {
            tracing::info!(
                target: "larp_gpu::host",
                most,
                asked,
                "the fed graphics heap: rounds of the packer's asked for by the bytes announced too (LARP_FEED_AHEAD_BYTES)"
            );
        }
        most
    })
}

/// The smallest write [`bytes_due`] counts: the word it counts in is shared
/// by the announcing threads, and the smaller ones, most of them, add little.
const BYTES_COUNTED: u64 = 4096;

/// The bytes counted since the last taking or the last that asked ([`bytes_due`]).
static AHEAD_BYTES: AtomicU64 = AtomicU64::new(0);

/// Whether an announcement that staged `kept` bytes asks for a round, `most`
/// being what [`ahead_bytes`] says (0: never): one does each time `most`
/// were counted in `held`.
fn bytes_due(held: &AtomicU64, kept: u64, most: u64) -> bool {
    if most == 0 || kept < BYTES_COUNTED {
        return false;
    }
    let now = held.fetch_add(kept, Ordering::Relaxed) + kept;
    // (another counted meanwhile: that one sees them due)
    now >= most && held.compare_exchange(now, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// Whether an announcement that leaves `spans` small writes staged and
/// `larger` larger copies queued asks for a round, with `most` what
/// [`ahead_spans`] says (0: never).
fn ahead_due(most: usize, spans: usize, larger: usize) -> bool {
    most != 0 && (spans >= most || larger != 0)
}

/// A batch packed (LARP_FEED_AHEAD): what the feed held at one moment, as
/// copies in the order to lay them.
struct Packed {
    out: Vec<Queued>,
    /// Upload buffers of their own among the small writes' pieces, and their bytes.
    own_buffers: Vec<(ID3D12Resource, usize)>,
    /// The arenas of the pieces no submission has taken yet, once a piece
    /// (a round's; empty for a send's own batch).
    waiting: Vec<usize>,
    /// The card buffer.
    buffer: ID3D12Resource,
    /// LARP_FEED_AHEAD_RECORD: where the packer leaves the lists it records
    /// for `out`, for the send that takes the batch (none for a send's own
    /// batch, or with the switch off).
    recording: Option<Arc<Recording<crate::host::RecordedCopies>>>,
}

/// The packer's rounds and the sends (LARP_FEED_AHEAD). What a send is done
/// with (its copies, each a reference to its upload buffer) is dropped on
/// the packer's thread.
static AHEAD: crate::feedahead::Ahead<Packed, Vec<Queued>> = crate::feedahead::Ahead::new();

/// Since the last frame line: copies the rounds packed and their bytes,
/// copies the sends packed themselves and their bytes.
static AHEAD_PACKED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Whether rounds are asked for now: [`ahead`], unless a route holds the
/// switch off (`crate::alternate`; the thread is there from the start where
/// one may). Then the packer's thread only waits, and each send, which takes
/// what earlier rounds packed first and in order either way ([`take_ahead`]),
/// packs all that was staged since itself.
fn ahead_now() -> bool {
    ahead() && crate::alternate::now(crate::alternate::Switch::FeedAhead)
}

/// LARP_FEED_AHEAD: at the start of a submission's preparing, under the
/// submission lock: what is staged now is packed by a round while the
/// submission prepares its lists; its send takes the batch
/// ([`take_for_send_ahead`]).
pub(crate) fn submitting() {
    if ahead_now() && QUEUED.load(Ordering::Acquire) {
        AHEAD.ask();
    }
}

/// LARP_FEED_AHEAD: a send's copies, once the host has recorded them: their
/// references to the upload buffers are let go on the packer's thread (the
/// buffers are kept by their arenas, and those of their own by what the
/// send retired). Held off ([`ahead_now`]), here, as without the switch.
pub(crate) fn spent(copies: Vec<Queued>) {
    if ahead_now() {
        AHEAD.spent(copies);
    }
}

/// The cleared staging of a batch, kept for the next ([`SPARE_SMALL`]).
fn spare_small(mut bytes: Vec<u8>, mut spans: Vec<SmallSpan>) {
    bytes.clear();
    spans.clear();
    let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
    if s.0.capacity() < bytes.capacity() {
        s.0 = bytes;
    }
    if s.1.capacity() < spans.capacity() {
        s.1 = spans;
    }
}

/// LARP_FEED_AHEAD: everything the feed holds now, taken in one section of
/// its lock and packed as a send without the switch packs it
/// ([`take_for_send`]): the small writes as runs in upload memory, then the
/// larger copies in the order queued. `number`: the submission whose send
/// this is, which takes the pieces; none for a round of the packer's, whose
/// pieces wait ([`Packed::waiting`]). `None`: the feed held nothing. With
/// the lanes, as they pack it ([`pack_lanes`]).
fn pack_staged(number: Option<u64>) -> Option<Packed> {
    if lanes() {
        return pack_lanes(number).inspect(|packed| packed_counted(number, &packed.out));
    }
    let (spare_bytes, spare_spans) = {
        let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
        (std::mem::take(&mut s.0), std::mem::take(&mut s.1))
    };
    let gap = ahead_bridge();
    let (small_bytes, mut small_spans, queued, buffer, bridge) = {
        let (mut feed, ls) = feed_ls();
        QUEUED.store(false, Ordering::Release);
        let small_bytes = std::mem::replace(&mut feed.small_bytes, spare_bytes);
        let small_spans = std::mem::replace(&mut feed.small_spans, spare_spans);
        let queued = std::mem::take(&mut feed.queued);
        let buffer = feed.heap.as_ref().map(|heap| heap.shadow.buffer.clone());
        // LARP_FEED_AHEAD_BRIDGE: the card's own ranges as they are now.
        let bridge = if small_spans.len() > 1 { Bridge::ahead(&feed, gap) } else { None };
        // A send's own: taken by it now. A round's with no card buffer
        // (nothing is queued before it is made): never sent, taken by none.
        if number.is_some() || buffer.is_none() {
            for q in &queued {
                feed.staging.taken(q.arena, number.unwrap_or(0));
            }
        }
        drop(feed);
        ls_done(LS_SEND, ls);
        (small_bytes, small_spans, queued, buffer, bridge)
    };
    let Some(buffer) = buffer else {
        spare_small(small_bytes, small_spans);
        return None;
    };
    if small_spans.is_empty() && queued.is_empty() {
        spare_small(small_bytes, small_spans);
        return None;
    }
    let mut out: Vec<Queued> = Vec::with_capacity(small_spans.len() + queued.len());
    let mut own_buffers: Vec<(ID3D12Resource, usize)> = Vec::new();
    let mut waiting: Vec<usize> = Vec::new();
    if !small_spans.is_empty() {
        let mut merged: Vec<u8> = Vec::new();
        let staged = small_spans.len();
        let runs = small_runs(&mut small_spans, &small_bytes, &mut merged, bridge.as_ref());
        if bridge.is_some() {
            AHEAD_BRIDGED[0].fetch_add(staged as u64, Ordering::Relaxed);
            AHEAD_BRIDGED[1].fetch_add(runs.len() as u64, Ordering::Relaxed);
        }
        stage_runs_for(&runs, &small_bytes, &merged, number, &mut out, &mut own_buffers, &mut waiting);
    }
    spare_small(small_bytes, small_spans);
    if number.is_none() {
        waiting.extend(queued.iter().filter_map(|q| q.arena));
    }
    out.extend(queued);
    if out.is_empty() {
        return None;
    }
    packed_counted(number, &out);
    Some(Packed { out, own_buffers, waiting, buffer, recording: None })
}

/// Counts the copies of a round's batch, or of a send's own ([`AHEAD_PACKED`]).
fn packed_counted(number: Option<u64>, out: &[Queued]) {
    let at = if number.is_none() { 0 } else { 2 };
    AHEAD_PACKED[at].fetch_add(out.len() as u64, Ordering::Relaxed);
    AHEAD_PACKED[at + 1].fetch_add(out.iter().map(|q| q.len).sum(), Ordering::Relaxed);
}

/// `LARP_FEED_AHEAD_RECORD=1` (off unless asked for, read once; only with
/// [`ahead`]): the packer also records each round's copies on copy lists
/// of its own (`Host::copy_record`), and the send only runs those lists on
/// the copy queue (`Host::copy_execute_recorded`) where it recorded a
/// `CopyBufferRegion` for each copy itself.
///
/// The recording follows the round ([`crate::feedahead::Ahead::round_then`]):
/// the batch is with the others first, so no send waits for a list. A send
/// asks each batch's [`Recording`] once: lists that are ready are its to
/// run; a batch whose lists are not ready is left, and it and every batch
/// behind it in this send go the way of today, the host recording their
/// copies itself ([`take_ahead`]). The lists a send left are given back
/// unused.
///
/// The order is the batches': the lists of the batches at the head of a
/// send run first, in the order packed, each a call of its own on the copy
/// queue; then the rest of the send's copies, the fed heap's among them, as
/// before. Within a batch's lists the copies lie as the host lays a send's
/// (`copy_runs`: its runs in order, a barrier or a list between two).
pub(crate) fn ahead_record() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_FEED_AHEAD_RECORD");
        // (LARP_FEED_SCATTER does away with the same recording. A scene that
        // alternates it would have it away on both sides, and the side without
        // the scatter would be this switch's no more: such a run ends with the
        // reason, `crate::alternate::cannot`.)
        let on = asked && ahead() && !AHEAD.gone() && !crate::host::scatter::on();
        if asked {
            tracing::info!(
                target: "larp_gpu::host",
                on,
                asked,
                "the fed graphics heap: the packer's batches recorded on copy lists of its own, which the sends only run (LARP_FEED_AHEAD_RECORD)"
            );
        }
        on
    })
}

/// `LARP_FEED_AHEAD_BRIDGE=<bytes>` (0 unless asked for, read once; only
/// with [`ahead`]): the small writes of a batch a gap of at most that many
/// bytes apart, outside the card's own ranges, go up as one copy, the
/// gap's bytes read from title memory when the batch is packed
/// ([`Bridge::ahead`], [`small_runs`]): what `LARP_HEAP_COALESCE_WIDE` does
/// at the send with a gap of [`WIDE_GAP`], here with the gap asked for (at
/// most [`WIDE_GAP`]). The gap bytes are bytes the title did not announce:
/// they go up as they are in title memory at that moment, which is why
/// this is its own switch and off. After skuza-oss/vodka (GPL-3.0),
/// 7fc1ea06, whose joiner bridges gaps of up to 2048 bytes this way; the
/// code is ours (the bridge of larpcity/larp#6315 already here).
fn ahead_bridge() -> u64 {
    static GAP: OnceLock<u64> = OnceLock::new();
    *GAP.get_or_init(|| {
        let said = std::env::var("LARP_FEED_AHEAD_BRIDGE").ok();
        let asked = ahead_bridge_of(said.as_deref());
        let gap = if ahead() && !lanes() { asked } else { 0 };
        if asked != 0 {
            tracing::info!(
                target: "larp_gpu::host",
                gap,
                asked,
                "the fed graphics heap: a batch's small writes a gap apart go up as one copy, the gap read from title memory (LARP_FEED_AHEAD_BRIDGE)"
            );
        }
        gap
    })
}

/// [`ahead_bridge`] of what the variable says: a number of bytes, at most
/// [`WIDE_GAP`]; else 0.
fn ahead_bridge_of(said: Option<&str>) -> u64 {
    said.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0).min(WIDE_GAP)
}

/// Since the last frame line (LARP_FEED_AHEAD_BRIDGE): small writes staged
/// in the batches bridged, and the copies they made.
static AHEAD_BRIDGED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Since the last frame line (LARP_FEED_AHEAD_RECORD): batches the sends
/// ran from the packer's lists and their copies; batches the sends found
/// not recorded yet; batches recorded whose lists went unused (ready too
/// late, or behind a batch that was not ready); batches no list could be
/// recorded for.
static AHEAD_RECORDED: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const AR_RUN: usize = 0;
const AR_RUN_COPIES: usize = 1;
const AR_NOT_READY: usize = 2;
const AR_UNUSED: usize = 3;
const AR_FAILED: usize = 4;

/// Where the packer leaves what it recorded for a batch, and where the
/// send that takes the batch asks for it, once: neither waits for the
/// other past this lock, held for a move.
enum Rec<L> {
    /// The packer has not finished.
    Pending,
    /// Recorded, and no send has asked.
    Ready(L),
    /// A send asked: it took what was ready, or went on without.
    Left,
}

struct Recording<L>(Mutex<Rec<L>>);

impl<L> Recording<L> {
    fn new() -> Recording<L> {
        Recording(Mutex::new(Rec::Pending))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Rec<L>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The send's, once a batch: what is recorded, if it is ready. Whatever
    /// it finds, the recording is left: what the packer finishes later is
    /// given back to it ([`Recording::ready`]).
    fn take(&self) -> Option<L> {
        match std::mem::replace(&mut *self.lock(), Rec::Left) {
            Rec::Ready(lists) => Some(lists),
            Rec::Pending | Rec::Left => None,
        }
    }

    /// Whether a send has asked already (the packer need not record).
    fn left(&self) -> bool {
        matches!(*self.lock(), Rec::Left)
    }

    /// The packer's: `lists` are recorded. Given back if the send has asked
    /// already: they are not run.
    fn ready(&self, lists: L) -> Option<L> {
        let mut state = self.lock();
        if matches!(*state, Rec::Pending) {
            *state = Rec::Ready(lists);
            None
        } else {
            Some(lists)
        }
    }

    /// The packer's: nothing could be recorded.
    fn failed(&self) {
        *self.lock() = Rec::Left;
    }
}

/// What follows a round with LARP_FEED_AHEAD_RECORD: the batch's copies as
/// a plan of the packer's own (the batch itself is with the sends by then),
/// the card buffer, and where the lists go.
struct RecordWork {
    plan: crate::host::CopyPlan,
    to: ID3D12Resource,
    recording: Arc<Recording<crate::host::RecordedCopies>>,
}

/// The copies `out` as a plan: each upload buffer held once, and per copy
/// its buffer's place there, its offset in it, where it goes and its bytes,
/// in the order of `out`.
fn copy_plan(out: &[Queued]) -> crate::host::CopyPlan {
    use windows::core::Interface;
    let mut froms: Vec<ID3D12Resource> = Vec::new();
    let mut items: Vec<(u32, u64, u64, u64)> = Vec::with_capacity(out.len());
    let mut last = usize::MAX;
    for q in out {
        let raw = q.buffer.as_raw();
        if last == usize::MAX || froms[last].as_raw() != raw {
            last = match froms.iter().position(|f| f.as_raw() == raw) {
                Some(i) => i,
                None => {
                    froms.push(q.buffer.clone());
                    froms.len() - 1
                }
            };
        }
        items.push((last as u32, q.offset, q.at, q.len));
    }
    crate::host::CopyPlan { froms, items }
}

/// The packer's round: what the feed holds, packed ([`pack_staged`]); with
/// LARP_FEED_AHEAD_RECORD also the work that follows it ([`record_round`]).
fn pack_round() -> Option<(Packed, Option<RecordWork>)> {
    let mut packed = pack_staged(None)?;
    if !ahead_record() {
        return Some((packed, None));
    }
    let recording = Arc::new(Recording::new());
    packed.recording = Some(recording.clone());
    let work = RecordWork { plan: copy_plan(&packed.out), to: packed.buffer.clone(), recording };
    Some((packed, Some(work)))
}

/// LARP_FEED_AHEAD_RECORD, behind a round, on the packer's thread with no
/// send waiting: the batch's copies recorded on copy lists and left for the
/// send that takes the batch. If that send has come already, nothing is
/// recorded, or what was recorded meanwhile is given back unused.
fn record_round(work: Option<RecordWork>) {
    let Some(RecordWork { plan, to, recording }) = work else { return };
    if recording.left() {
        AHEAD_RECORDED[AR_NOT_READY].fetch_add(1, Ordering::Relaxed);
        return;
    }
    let Some(host) = crate::host::host() else {
        recording.failed();
        return;
    };
    match host.copy_record(CopyClass::Heap, &to, &plan) {
        Some(lists) => {
            if let Some(unused) = recording.ready(lists) {
                host.copy_unrecord(unused);
                AHEAD_RECORDED[AR_UNUSED].fetch_add(1, Ordering::Relaxed);
            }
        }
        None => {
            recording.failed();
            AHEAD_RECORDED[AR_FAILED].fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// What a send takes of the fed heap that the packer recorded
/// (LARP_FEED_AHEAD_RECORD): the lists of the batches at the head of the
/// send, in the order packed; their copies, in that order, for the host to
/// keep until the submission has finished (and to record itself if it
/// cannot run the lists); their upload buffers of their own; and the card
/// buffer they all go into.
pub(crate) struct RecordedSend {
    pub(crate) to: ID3D12Resource,
    pub(crate) lists: Vec<crate::host::RecordedCopies>,
    pub(crate) copies: Vec<Queued>,
    pub(crate) own_buffers: Vec<(ID3D12Resource, usize)>,
}

/// What [`take_for_send`] gives.
type Taken = (Vec<Queued>, ID3D12Resource, Vec<(ID3D12Resource, usize)>);

/// A send with LARP_FEED_AHEAD: the batches the packer's rounds packed, in
/// the order packed, and behind them what was staged since, packed here
/// ([`crate::feedahead::Ahead::collect`]); the rounds' pieces of upload
/// memory are taken by submission `number` ([`ahead`]).
///
/// With `recorded` (LARP_FEED_AHEAD_RECORD, [`ahead_record`]) the batches
/// at the head whose lists the packer has ready come apart, for the host to
/// run their lists; from the first batch that is not ready on, every batch
/// comes in the rest, whose copies the host records itself, and lists
/// recorded for those are given back unused. So the lists run are always
/// of the oldest batches, and what the host records itself is newer than
/// all of them. Without `recorded` every batch comes in the rest.
fn take_ahead(number: u64, recorded: bool) -> (Option<RecordedSend>, Option<Taken>) {
    let batches = AHEAD.collect(|| pack_staged(Some(number)));
    if batches.iter().any(|b| !b.waiting.is_empty()) {
        let (mut feed, ls) = feed_ls();
        for &arena in batches.iter().flat_map(|b| &b.waiting) {
            feed.staging.taken(Some(arena), number);
        }
        drop(feed);
        ls_done(LS_CUT, ls);
    }
    let mut head: Option<RecordedSend> = None;
    let mut rest: Option<Taken> = None;
    let mut unused: Vec<crate::host::RecordedCopies> = Vec::new();
    let mut at_head = recorded;
    // LARP_FEED_SCATTER_CENSUS: the batches' lengths, in the order laid.
    let counting = census_settings().is_some();
    let mut lens: Vec<usize> = Vec::new();
    for batch in batches {
        let Packed { mut out, mut own_buffers, buffer, recording, .. } = batch;
        if counting {
            lens.push(out.len());
        }
        // Asked once a batch, whatever becomes of it: the packer then
        // knows its lists will not be run.
        let asked = recording.is_some();
        let lists = recording.and_then(|r| r.take());
        match lists {
            Some(lists) if at_head => {
                AHEAD_RECORDED[AR_RUN].fetch_add(1, Ordering::Relaxed);
                AHEAD_RECORDED[AR_RUN_COPIES].fetch_add(out.len() as u64, Ordering::Relaxed);
                let head = head.get_or_insert_with(|| RecordedSend {
                    to: buffer.clone(),
                    lists: Vec::new(),
                    copies: Vec::new(),
                    own_buffers: Vec::new(),
                });
                head.lists.push(lists);
                head.copies.append(&mut out);
                head.own_buffers.append(&mut own_buffers);
            }
            lists => {
                at_head = false;
                match lists {
                    Some(lists) => {
                        AHEAD_RECORDED[AR_UNUSED].fetch_add(1, Ordering::Relaxed);
                        unused.push(lists);
                    }
                    None if asked && recorded => {
                        AHEAD_RECORDED[AR_NOT_READY].fetch_add(1, Ordering::Relaxed);
                    }
                    None => {}
                }
                match &mut rest {
                    Some((all, _, own)) => {
                        all.append(&mut out);
                        own.append(&mut own_buffers);
                    }
                    None => rest = Some((out, buffer, own_buffers)),
                }
            }
        }
    }
    if counting {
        *CENSUS_BATCHES.lock().unwrap_or_else(|e| e.into_inner()) = lens;
    }
    if !unused.is_empty()
        && let Some(host) = crate::host::host()
    {
        for lists in unused {
            host.copy_unrecord(lists);
        }
    }
    // LARP_FEED_COPY_ASIDE: the lists recorded ahead read this memory only
    // once the send runs them.
    if let Some(head) = &head {
        bytes_in(&head.copies);
    }
    if let Some((out, _, _)) = &rest {
        bytes_in(out);
    }
    if crate::cardzones::times() {
        if let Some(head) = &head {
            lie_queued(&head.copies);
        }
        if let Some((out, _, _)) = &rest {
            lie_queued(out);
        }
    }
    (head, rest)
}

/// [`take_for_send`] with LARP_FEED_AHEAD ([`take_ahead`]); lists the
/// packer recorded are not run by this send.
fn take_for_send_ahead(number: u64) -> Option<Taken> {
    take_ahead(number, false).1
}

/// [`take_for_send`] with LARP_FEED_AHEAD_RECORD ([`take_ahead`]): what the
/// packer recorded, for the host to run, and the rest as [`take_for_send`]
/// gives it.
pub(crate) fn take_for_send_recorded(number: u64) -> (Option<RecordedSend>, Option<Taken>) {
    take_ahead(number, true)
}

/// `LARP_FEED_SCATTER_CENSUS=<folder>` (measuring only, off unless set, read
/// once): for the first `LARP_FEED_SCATTER_CENSUS_LIMIT` sends (12) of
/// `LARP_FEED_SCATTER_CENSUS_MIN_COPIES` fed-heap copies or more (512), the
/// whole sequence of the send's fed-heap copies is written to the folder in
/// the order the host lays them, metadata alone: per copy its upload buffer
/// as an ordinal (`arena0`, `arena1`, by first appearance in the send), its
/// offset there, where it goes in the card buffer and its bytes. No bytes
/// of the title's and no addresses. Beside it, the lengths of the batches
/// the sequence is made of, in order (with LARP_FEED_AHEAD the packer's
/// rounds and then the send's own; one batch without): a later batch is
/// the later write. For `integ\codex-scatter-feed\scatter_plan.py --json
/// <file> --native-only`, which counts the copies an exact resolution of
/// the overlaps would leave. Writing the files takes time on the submitting
/// thread: never in a run that measures time. (The census and its reader
/// are Codex's, `CODEX-SCATTER-FEED-15MS-2026-12-22`; adapted here to the
/// batches of LARP_FEED_AHEAD.)
fn census_settings() -> Option<&'static (std::path::PathBuf, usize, usize)> {
    static SETTINGS: OnceLock<Option<(std::path::PathBuf, usize, usize)>> = OnceLock::new();
    SETTINGS
        .get_or_init(|| {
            let dir = std::path::PathBuf::from(std::env::var_os("LARP_FEED_SCATTER_CENSUS").filter(|v| !v.is_empty())?);
            let read = |key: &str, default: usize| std::env::var(key).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default);
            let (min_copies, limit) = (read("LARP_FEED_SCATTER_CENSUS_MIN_COPIES", 512), read("LARP_FEED_SCATTER_CENSUS_LIMIT", 12));
            tracing::info!(
                target: "larp_gpu::host",
                folder = %dir.display(),
                min_copies,
                limit,
                "the fed graphics heap: the copies of a few sends written as metadata, in order (LARP_FEED_SCATTER_CENSUS; measuring only, it takes time on the submitting thread)"
            );
            Some((dir, min_copies, limit))
        })
        .as_ref()
}

/// The lengths of the batches of the last send taken with LARP_FEED_AHEAD,
/// in order, while the census is on ([`take_ahead`], [`census`]).
static CENSUS_BATCHES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// How many sends the census has written.
static CENSUS_SAMPLES: AtomicU64 = AtomicU64::new(0);

/// The census's file of one send: `copies` as (upload buffer, offset there,
/// offset in the card buffer, bytes), in order; the buffers named by first
/// appearance.
fn census_json(copies: &[(usize, u64, u64, u64)]) -> String {
    use std::fmt::Write;
    let mut arenas: Vec<usize> = Vec::new();
    let mut out = String::with_capacity(64 * copies.len() + 4);
    out.push_str("[\n");
    for (i, &(buffer, src, dst, size)) in copies.iter().enumerate() {
        let arena = match arenas.iter().position(|&a| a == buffer) {
            Some(at) => at,
            None => {
                arenas.push(buffer);
                arenas.len() - 1
            }
        };
        let sep = if i == 0 { "" } else { "," };
        let _ = writeln!(out, r#"{sep}{{"source":"arena{arena}","src":{src},"dst":{dst},"size":{size}}}"#);
    }
    out.push_str("]\n");
    out
}

/// LARP_FEED_SCATTER_CENSUS: the fed heap's copies of submission `number`'s
/// send, `first` and then `rest`, as the host lays them ([`census_settings`]).
pub(crate) fn census(number: u64, first: &[Queued], rest: &[Queued]) {
    use windows::core::Interface;
    let Some((dir, min_copies, limit)) = census_settings() else { return };
    let total = first.len() + rest.len();
    let mut batches = std::mem::take(&mut *CENSUS_BATCHES.lock().unwrap_or_else(|e| e.into_inner()));
    if total == 0 || total < *min_copies {
        return;
    }
    let limit = *limit as u64;
    let Ok(sample) = CENSUS_SAMPLES.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < limit).then_some(n + 1)) else {
        return;
    };
    // Without LARP_FEED_AHEAD the send is one batch.
    if batches.iter().sum::<usize>() != total {
        batches = vec![total];
    }
    let copies: Vec<(usize, u64, u64, u64)> =
        first.iter().chain(rest).map(|q| (q.buffer.as_raw() as usize, q.offset, q.at, q.len)).collect();
    let written = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(format!("send-{number}-{sample:04}.json")), census_json(&copies))?;
        let lens: Vec<String> = batches.iter().map(|n| n.to_string()).collect();
        std::fs::write(dir.join(format!("send-{number}-{sample:04}.batches.json")), format!("[{}]\n", lens.join(",")))
    })();
    if let Err(error) = written {
        tracing::warn!(target: "larp_gpu::host", %error, "the fed graphics heap's census could not be written (LARP_FEED_SCATTER_CENSUS)");
    }
}

/// LARP_FEED_AHEAD: the packer's line, with each frame line.
fn ahead_line(frames: f64) {
    use crate::feedahead::{EMPTY, ROUND_NS, ROUNDS, TAKEN_BACK, WAITS, WAIT_NS};
    let c = AHEAD.counts();
    let p = AHEAD_PACKED.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let n = |v: u64| v as f64 / frames;
    tracing::info!(
        target: "larp_gpu::host",
        "the fed heap's packer per frame (LARP_FEED_AHEAD): {:.1} rounds packed {:.0} copies ahead of their sends ({:.1} KB), \
         {:.1} rounds found nothing; the sends packed {:.0} copies themselves ({:.1} KB); a send waited {:.2} times for a \
         round under way ({:.1} microseconds) and took {:.2} rounds back before they began (no packer: {}); the rounds took \
         {:.1} microseconds in all",
        n(c[ROUNDS]),
        n(p[0]),
        p[1] as f64 / 1e3 / frames,
        n(c[EMPTY]),
        n(p[2]),
        p[3] as f64 / 1e3 / frames,
        n(c[WAITS]),
        c[WAIT_NS] as f64 / 1e3 / frames,
        n(c[TAKEN_BACK]),
        AHEAD.gone(),
        c[ROUND_NS] as f64 / 1e3 / frames,
    );
    if ahead_record() {
        let r = AHEAD_RECORDED.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
        tracing::info!(
            target: "larp_gpu::host",
            "the fed heap's recorded batches per frame (LARP_FEED_AHEAD_RECORD): the sends ran {:.1} batches from the              packer's lists ({:.0} copies they did not record); {:.1} batches were not recorded when their send came and              went the old way, {:.1} were recorded and not run, {:.1} could not be recorded",
            n(r[AR_RUN]),
            n(r[AR_RUN_COPIES]),
            n(r[AR_NOT_READY]),
            n(r[AR_UNUSED]),
            n(r[AR_FAILED]),
        );
    }
    let b = AHEAD_BRIDGED.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    if b[0] != 0 {
        tracing::info!(
            target: "larp_gpu::host",
            "the fed heap's bridged batches per frame (LARP_FEED_AHEAD_BRIDGE, {} bytes): {:.0} small writes went up as {:.0} copies",
            ahead_bridge(),
            n(b[0]),
            n(b[1]),
        );
    }
}

/// Drains queued fed-heap copies (both coalesced small writes and large queued
/// staging copies) for submission `number` so `Host::submit` can batch them
/// with disjoint `pieces_send` / `small_send` copies in one zero-clone send.
pub(crate) fn take_for_send(number: u64) -> Option<(Vec<Queued>, ID3D12Resource, Vec<(ID3D12Resource, usize)>)> {
    take_lost_again();
    // (Before the lanes: with both, the rounds took part of their writes.)
    if ahead() {
        return take_for_send_ahead(number);
    }
    if lanes() {
        return take_for_send_lanes(number);
    }
    let (spare_bytes, spare_spans) = {
        let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
        (std::mem::take(&mut s.0), std::mem::take(&mut s.1))
    };
    // LARP_FEED_REPEATS: what the feed was told of these writes.
    let mut told = None;
    let (mut small_bytes, mut small_spans, queued, buffer, bridge, lanes) = {
        let (mut feed, ls) = feed_ls();
        QUEUED.store(false, Ordering::Release);
        let small_bytes = std::mem::replace(&mut feed.small_bytes, spare_bytes);
        let small_spans = std::mem::replace(&mut feed.small_spans, spare_spans);
        let queued = std::mem::take(&mut feed.queued);
        if crate::feedrepeats::on() {
            told = crate::feedrepeats::taken();
        }
        for q in &queued {
            feed.staging.taken(q.arena, number);
        }
        cut_direct(&mut feed);
        let drained = lockstat().then(std::time::Instant::now);
        let lanes = drain_lanes(&mut feed);
        if let Some(t) = drained {
            LS[LS_DRAIN_NS].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
        let Some(heap) = feed.heap.as_ref() else {
            drop(feed);
            ls_done(LS_SEND, ls);
            join_lanes(lanes, &mut Vec::new(), &mut Vec::new());
            return None;
        };
        let bridge = if small_spans.len() > 1 { Bridge::of(&feed) } else { None };
        let taken = (small_bytes, small_spans, queued, heap.shadow.buffer.clone(), bridge, lanes);
        drop(feed);
        ls_done(LS_SEND, ls);
        taken
    };
    join_lanes(lanes, &mut small_bytes, &mut small_spans);
    if small_spans.is_empty() && queued.is_empty() {
        small_bytes.clear();
        let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
        if s.0.capacity() < small_bytes.capacity() {
            s.0 = small_bytes;
        }
        if s.1.capacity() < small_spans.capacity() {
            s.1 = small_spans;
        }
        return None;
    }

    let mut out: Vec<Queued> = Vec::with_capacity(small_spans.len() + queued.len());
    let mut own_buffers: Vec<(ID3D12Resource, usize)> = Vec::new();

    let mut queued = queued;
    if k5() && !queued.is_empty() {
        stage_ordered(
            &mut small_spans,
            &small_bytes,
            std::mem::take(&mut queued),
            Some(number),
            &mut out,
            &mut own_buffers,
            &mut Vec::new(),
        );
    } else if !small_spans.is_empty() {
        let mut merged_bytes: Vec<u8> = Vec::new();
        let runs = small_runs(&mut small_spans, &small_bytes, &mut merged_bytes, bridge.as_ref());
        if let Some(told) = told.take() {
            crate::feedrepeats::sent(told, &small_spans, &small_bytes, &runs, &merged_bytes);
        }

        let mut idx = 0;
        while idx < runs.len() {
            let mut chunk_bytes = 0usize;
            let mut end = idx;
            while end < runs.len() {
                let len = runs[end].3;
                if chunk_bytes > 0 && chunk_bytes + len > STAGING_CHUNK_MAX {
                    break;
                }
                chunk_bytes += len;
                end += 1;
                if chunk_bytes >= STAGING_CHUNK_MAX {
                    break;
                }
            }
            if let Some(piece) = cut_staging(chunk_bytes as u64, number) {
                let mut cursor = 0usize;
                for &(at, from_merged, off, len) in &runs[idx..end] {
                    let src = if from_merged { &merged_bytes[off..off + len] } else { &small_bytes[off..off + len] };
                    // SAFETY: `piece.data` maps `chunk_bytes` of write-combined upload memory.
                    unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), piece.data.add(cursor), len) };
                    out.push(Queued {
                        buffer: piece.buffer.clone(),
                        offset: piece.offset + cursor as u64,
                        // Non-arena pieces are retired once via `own_buffers` below.
                        arena: Some(usize::MAX),
                        at,
                        len: len as u64,
                        order: 0,
                        aside: 0,
                    });
                    cursor += len;
                }
                if piece.arena.is_none() {
                    own_buffers.push((piece.buffer, chunk_bytes));
                }
            } else {
                lost(runs[idx..end].iter().map(|r| (r.0, r.3 as u64)));
            }
            idx = end;
        }
    }

    if let Some(told) = told {
        crate::feedrepeats::sent(told, &[], &[], &[], &[]);
    }
    small_bytes.clear();
    small_spans.clear();
    {
        let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
        if s.0.capacity() < small_bytes.capacity() {
            s.0 = small_bytes;
        }
        if s.1.capacity() < small_spans.capacity() {
            s.1 = small_spans;
        }
    }

    out.extend(queued);
    if out.is_empty() {
        return None;
    }
    bytes_in(&out);
    if crate::cardzones::times() {
        lie_queued(&out);
    }
    Some((out, buffer, own_buffers))
}

/// Ahead of host submission `number`'s lists: every copy queued so far goes
/// inline onto the graphics queue when small/medium (`Host::queue_copies`), or
/// to the copy queue (`Host::copy_send`) for large uploads, in the order
/// queued, the staging pieces taken by `number`.
pub(crate) fn send(host: &crate::host::Host, number: u64, inline: Option<&mut Vec<CopyUp>>) {
    // Both ordered modes use the same submission path, and so do the
    // batches of LARP_FEED_AHEAD.
    if lanes() || k5() || ahead() || crate::feedrepeats::on() {
        let Some((out, buffer, own_buffers)) = take_for_send(number) else { return };
        let copies: Vec<CopyUp> = out
            .iter()
            .map(|q| CopyUp {
                class: CopyClass::Heap,
                to: buffer.clone(),
                from: q.buffer.clone(),
                offset: q.offset,
                at: q.at,
                len: q.len,
            })
            .collect();
        host.queue_copies(number, copies, inline);
        for (buf, _) in own_buffers {
            crate::host::retire_submitted(buf);
        }
        for q in out {
            if q.arena.is_none() {
                crate::host::retire_submitted(q.buffer);
            }
        }
        return;
    }
    take_lost_again();
    let (spare_bytes, spare_spans) = {
        let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
        (std::mem::take(&mut s.0), std::mem::take(&mut s.1))
    };
    let (mut small_bytes, mut small_spans, queued, buffer, bridge, lanes) = {
        let (mut feed, ls) = feed_ls();
        QUEUED.store(false, Ordering::Release);
        let small_bytes = std::mem::replace(&mut feed.small_bytes, spare_bytes);
        let small_spans = std::mem::replace(&mut feed.small_spans, spare_spans);
        let queued = std::mem::take(&mut feed.queued);
        for q in &queued {
            feed.staging.taken(q.arena, number);
        }
        cut_direct(&mut feed);
        let drained = lockstat().then(std::time::Instant::now);
        let lanes = drain_lanes(&mut feed);
        if let Some(t) = drained {
            LS[LS_DRAIN_NS].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
        let Some(heap) = &feed.heap else {
            drop(feed);
            ls_done(LS_SEND, ls);
            join_lanes(lanes, &mut Vec::new(), &mut Vec::new());
            return;
        };
        let bridge = if small_spans.len() > 1 { Bridge::of(&feed) } else { None };
        let taken = (small_bytes, small_spans, queued, heap.shadow.buffer.clone(), bridge, lanes);
        drop(feed);
        ls_done(LS_SEND, ls);
        taken
    };
    join_lanes(lanes, &mut small_bytes, &mut small_spans);
    if small_spans.is_empty() && queued.is_empty() {
        small_bytes.clear();
        let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
        if s.0.capacity() < small_bytes.capacity() {
            s.0 = small_bytes;
        }
        if s.1.capacity() < small_spans.capacity() {
            s.1 = small_spans;
        }
        return;
    }

    let mut copies: Vec<CopyUp> = Vec::with_capacity(small_spans.len() + queued.len());
    let mut own_buffers: Vec<ID3D12Resource> = Vec::new();

    if !small_spans.is_empty() {
        // Sort by destination offset, then sequence number, and collapse every
        // overlapping or touching run into a single contiguous range with
        // latest-write-wins semantics (and, with LARP_HEAP_COALESCE_WIDE=1,
        // runs a small gap apart, [`Bridge`]).
        let mut merged_bytes: Vec<u8> = Vec::new();
        // (dst_at, from_merged, byte_off, len)
        let runs = small_runs(&mut small_spans, &small_bytes, &mut merged_bytes, bridge.as_ref());

        // Pack the coalesced disjoint runs sequentially into as few Staging pieces
        // as possible (typically one single 16 MiB arena cut per send).
        let mut idx = 0;
        while idx < runs.len() {
            let mut chunk_bytes = 0usize;
            let mut end = idx;
            while end < runs.len() {
                let len = runs[end].3;
                if chunk_bytes > 0 && chunk_bytes + len > STAGING_CHUNK_MAX {
                    break;
                }
                chunk_bytes += len;
                end += 1;
                if chunk_bytes >= STAGING_CHUNK_MAX {
                    break;
                }
            }
            if let Some(piece) = cut_staging(chunk_bytes as u64, number) {
                let mut cursor = 0usize;
                for &(at, from_merged, off, len) in &runs[idx..end] {
                    let src = if from_merged { &merged_bytes[off..off + len] } else { &small_bytes[off..off + len] };
                    // SAFETY: `piece.data` maps `chunk_bytes` of write-combined upload memory.
                    unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), piece.data.add(cursor), len) };
                    copies.push(CopyUp {
                        class: CopyClass::Heap,
                        to: buffer.clone(),
                        from: piece.buffer.clone(),
                        offset: piece.offset + cursor as u64,
                        at,
                        len: len as u64,
                    });
                    cursor += len;
                }
                if piece.arena.is_none() {
                    own_buffers.push(piece.buffer);
                }
            } else {
                lost(runs[idx..end].iter().map(|r| (r.0, r.3 as u64)));
            }
            idx = end;
        }
    }

    small_bytes.clear();
    small_spans.clear();
    {
        let mut s = SPARE_SMALL.lock().unwrap_or_else(|e| e.into_inner());
        if s.0.capacity() < small_bytes.capacity() {
            s.0 = small_bytes;
        }
        if s.1.capacity() < small_spans.capacity() {
            s.1 = small_spans;
        }
    }

    bytes_in(&queued);
    copies.extend(queued.iter().map(|q| CopyUp {
        class: CopyClass::Heap,
        to: buffer.clone(),
        from: q.buffer.clone(),
        offset: q.offset,
        at: q.at,
        len: q.len,
    }));

    if crate::cardzones::times() && !copies.is_empty() {
        lie(&copies);
    }
    if !copies.is_empty() {
        host.queue_copies(number, copies, inline);
    }
    // A buffer of its own is kept until this submission has finished (its
    // queue ran behind the copy); an arena's piece by its arena.
    for buf in own_buffers {
        crate::host::retire_submitted(buf);
    }
    for q in queued {
        if q.arena.is_none() {
            crate::host::retire_submitted(q.buffer);
        }
    }
}

#[cfg(test)]
mod wide_tests {
    use super::{
        Batch, Bridge, Event, Fell, Laid, Lane, LaneRef, Lanes, Outside, OwnSeen, SmallRun, SmallSpan, TakenLane,
        full_cover_latest, in_ticket_order, join_lanes, outside, prune_covered, small_runs, take_append,
    };
    use std::sync::{Arc, Mutex};

    /// The bytes the runs put at each offset, `len` long, untouched bytes 0xEE.
    fn lay(runs: &[(u64, bool, usize, usize)], bytes: &[u8], merged: &[u8], len: usize) -> Vec<u8> {
        let mut out = vec![0xEE; len];
        for &(at, from_merged, off, n) in runs {
            let src = if from_merged { &merged[off..off + n] } else { &bytes[off..off + n] };
            out[at as usize..at as usize + n].copy_from_slice(src);
        }
        out
    }

    #[test]
    fn k5_switch_respects_lane_exclusion() {
        let expected = larp_core::switch::on("LARP_FEED_K5")
            && !super::lanes() && !super::coalesce_wide() && !crate::perf_flags::heap_direct();
        #[cfg(feature = "diagnostics")]
        let expected = expected && !super::check_on();
        assert_eq!(super::k5(), expected);
        if expected {
            assert!(super::split());
        }
    }

    #[test]
    fn k5_admission_is_bounded_and_opt_in() {
        use super::{lane_room, SMALL_BATCH_MAX as batch, SMALL_LIMIT as limit};
        assert!(!lane_room(false, true, 0, 1));
        assert!(lane_room(true, true, batch, limit));
        assert!(lane_room(true, true, 2 * batch - 1, 1));
        assert!(!lane_room(true, true, 2 * batch, 1));
        assert!(!lane_room(true, false, 0, limit + 1));
    }

    #[test]
    fn k5_replays_split_lanes_across_wc_barriers() {
        // P1 P2 G3 P4 P5 G6 P7: join out of order, including a partial overwrite.
        let mut spans = [(1, 0, 2, 7), (0, 2, 2, 4), (0, 4, 4, 1), (2, 8, 2, 5), (1, 10, 2, 2)];
        let bytes = b"774411115522";
        let mut steps = Vec::new();
        let mut image = [0; 4];
        in_ticket_order(&mut spans, bytes, &[3, 6], |part| {
            match part {
                Laid::Large(k) => image.fill(if k == 0 { b'3' } else { b'6' }),
                Laid::Runs(runs, merged) => {
                    for &(at, combined, off, len) in runs {
                        let src = if combined { merged } else { bytes };
                        image[at as usize..at as usize + len].copy_from_slice(&src[off..off + len]);
                    }
                }
            }
            steps.push(image);
        });
        assert_eq!(steps, [*b"1221", *b"3333", *b"4455", *b"6666", *b"6776"]);
    }

    #[test]
    fn without_bridge_runs_merge_only_touching_writes() {
        let bytes: Vec<u8> = vec![1; 8].into_iter().chain(vec![2; 8]).chain(vec![3; 4]).collect();
        // [0,8) then [4,12) later (overlap), [20,24) apart.
        let mut spans: Vec<SmallSpan> = vec![(20, 16, 4, 2), (4, 8, 8, 1), (0, 0, 8, 0)];
        let mut merged = Vec::new();
        let runs = small_runs(&mut spans, &bytes, &mut merged, None);
        assert_eq!(runs.len(), 2);
        let laid = lay(&runs, &bytes, &merged, 24);
        assert_eq!(&laid[0..4], &[1; 4]);
        assert_eq!(&laid[4..12], &[2; 8]);
        assert_eq!(&laid[12..20], &[0xEE; 8]);
        assert_eq!(&laid[20..24], &[3; 4]);
    }

    #[test]
    fn bridge_joins_gaps_from_title_memory_but_not_across_cards_own() {
        let title: Vec<u8> = (0..=255u8).cycle().take(0x3000).collect();
        let start = title.as_ptr() as usize;
        let bytes = vec![0xA0; 16].into_iter().chain(vec![0xB0; 16]).chain(vec![0xC0; 16]).collect::<Vec<u8>>();
        // [0x100,0x110) and [0x200,0x210) a 0xF0 gap apart: bridged. [0x900,0x910)
        // a gap of less than 4 KiB on, but past the card's own [0x400, 0x500): not bridged.
        let mut spans: Vec<SmallSpan> = vec![(0x100, 0, 16, 0), (0x200, 16, 16, 1), (0x900, 32, 16, 2)];
        let bridge = Bridge { start, cards_own: vec![(0x400, 0x500)], gap: super::WIDE_GAP };
        let mut merged = Vec::new();
        let runs = small_runs(&mut spans, &bytes, &mut merged, Some(&bridge));
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[0].0, runs[0].3), (0x100, 0x110));
        let laid = lay(&runs, &bytes, &merged, 0x3000);
        assert_eq!(&laid[0x100..0x110], &[0xA0; 16]);
        assert_eq!(&laid[0x110..0x200], &title[0x110..0x200]);
        assert_eq!(&laid[0x200..0x210], &[0xB0; 16]);
        assert_eq!(&laid[0x900..0x910], &[0xC0; 16]);
        assert_eq!(&laid[0x210..0x900], &vec![0xEE; 0x900 - 0x210][..]);
    }

    #[test]
    fn a_gap_wider_than_4k_is_not_bridged() {
        let title = vec![7u8; 0x3000];
        let bytes = vec![1u8; 32];
        let mut spans: Vec<SmallSpan> = vec![(0, 0, 16, 0), (16 + 4097, 16, 16, 1)];
        let bridge = Bridge { start: title.as_ptr() as usize, cards_own: vec![(0x2F00, 0x3000)], gap: super::WIDE_GAP };
        let mut merged = Vec::new();
        assert_eq!(small_runs(&mut spans, &bytes, &mut merged, Some(&bridge)).len(), 2);
        let mut spans: Vec<SmallSpan> = vec![(0, 0, 16, 0), (16 + 4096, 16, 16, 1)];
        assert_eq!(small_runs(&mut spans, &bytes, &mut merged, Some(&bridge)).len(), 1);
    }

    #[test]
    fn the_latest_write_covering_a_run_goes_up_alone() {
        let mut bytes = vec![0xAA; 10];
        bytes.extend((0..128u8).collect::<Vec<u8>>());
        let group: Vec<SmallSpan> = vec![(10, 0, 10, 0), (0, 10, 128, 1)];
        assert_eq!(full_cover_latest(0, 128, &group), Some((10, 128)));
        assert_eq!(full_cover_latest(32, 96, &group), Some((42, 64)));
        // a later partial write turns it off
        let mut group = group;
        group.push((40, 0, 8, 2));
        assert_eq!(full_cover_latest(0, 128, &group), None);
        // and the merged result matches the plain replay
        let title = vec![0u8; 256];
        let bridge = Bridge { start: title.as_ptr() as usize, cards_own: vec![(200, 256)], gap: super::WIDE_GAP };
        let mut spans: Vec<SmallSpan> = vec![(10, 0, 10, 0), (0, 10, 128, 1)];
        let mut plain_spans = spans.clone();
        let (mut m1, mut m2) = (Vec::new(), Vec::new());
        let wide = small_runs(&mut spans, &bytes, &mut m1, Some(&bridge));
        let plain = small_runs(&mut plain_spans, &bytes, &mut m2, None);
        assert_eq!(lay(&wide, &bytes, &m1, 128), lay(&plain, &bytes, &m2, 128));
        assert!(!wide[0].1, "the covering write is copied from the staged bytes");
    }

    /// LARP_FEED_AHEAD: the same small writes taken in several batches (the
    /// packer's rounds, then the send's own), each batch's runs laid in the
    /// order of the batches, leave the bytes one batch of them all leaves,
    /// which are the writes replayed in the order announced.
    #[test]
    fn batches_laid_in_order_leave_the_bytes_one_batch_leaves() {
        const HEAP: usize = 4096;
        let mut seed: u64 = 0x5EED_FEED_0A4E_AD01;
        let mut next = move |most: u64| -> u64 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        // One batch as the feed stages it: the sequence is the place in the batch.
        let batch = |writes: &[(usize, Vec<u8>)]| -> (Vec<u8>, Vec<SmallSpan>) {
            let (mut bytes, mut spans) = (Vec::new(), Vec::new());
            for (seq, (at, data)) in writes.iter().enumerate() {
                spans.push((*at as u64, bytes.len(), data.len(), seq as u64));
                bytes.extend_from_slice(data);
            }
            (bytes, spans)
        };
        let over = |heap: &mut [u8], writes: &[(usize, Vec<u8>)]| {
            let (bytes, mut spans) = batch(writes);
            let mut merged = Vec::new();
            let runs = small_runs(&mut spans, &bytes, &mut merged, None);
            // A batch's runs are apart: no order among them.
            let mut order: Vec<&SmallRun> = runs.iter().collect();
            order.sort_by_key(|r| std::cmp::Reverse(r.0));
            for &&(at, from_merged, off, n) in &order {
                let src = if from_merged { &merged[off..off + n] } else { &bytes[off..off + n] };
                heap[at as usize..at as usize + n].copy_from_slice(src);
            }
            let mut ends: Vec<(u64, u64)> = runs.iter().map(|r| (r.0, r.0 + r.3 as u64)).collect();
            ends.sort_unstable();
            assert!(ends.windows(2).all(|w| w[0].1 < w[1].0), "a batch's runs neither overlap nor touch");
        };
        for round in 0..200 {
            let count = 1 + next(120) as usize;
            let writes: Vec<(usize, Vec<u8>)> = (0..count)
                .map(|i| {
                    let len = 1 + next(if round % 2 == 0 { 24 } else { 400 }) as usize;
                    let at = next((HEAP - len) as u64 + 1) as usize;
                    (at, (0..len).map(|k| (i * 31 + k * 7 + round) as u8).collect())
                })
                .collect();
            let mut replayed = vec![0xEE; HEAP];
            for (at, data) in &writes {
                replayed[*at..*at + data.len()].copy_from_slice(data);
            }
            let mut one = vec![0xEE; HEAP];
            over(&mut one, &writes);
            assert_eq!(one, replayed, "round {round}: one batch");
            // Cut where the rounds happened to take the feed, some of them empty.
            let mut cuts: Vec<usize> = (0..next(6)).map(|_| next(count as u64 + 1) as usize).collect();
            cuts.push(count);
            cuts.sort_unstable();
            let mut several = vec![0xEE; HEAP];
            let mut from = 0;
            for cut in cuts {
                if from < cut {
                    over(&mut several, &writes[from..cut]);
                }
                from = cut;
            }
            assert_eq!(several, replayed, "round {round}: several batches");
        }
    }

    #[test]
    fn a_round_is_due_at_the_spans_asked_for_or_behind_a_larger_copy() {
        use super::{AHEAD_SPANS, ahead_due, ahead_spans_of};
        assert!(!ahead_due(1024, 0, 0));
        assert!(!ahead_due(1024, 1023, 0));
        assert!(ahead_due(1024, 1024, 0));
        assert!(ahead_due(1024, 1, 1));
        // 0: only at the start of a submission's preparing.
        assert!(!ahead_due(0, 1 << 20, 3));
        assert_eq!(ahead_spans_of(None), AHEAD_SPANS);
        assert_eq!(ahead_spans_of(Some(" 256 ")), 256);
        assert_eq!(ahead_spans_of(Some("0")), 0);
        assert_eq!(ahead_spans_of(Some("many")), AHEAD_SPANS);
    }

    /// LARP_FEED_AHEAD_BYTES: off it counts nothing; on, one announcement
    /// asks each time the bytes add up, whatever the threads.
    #[test]
    fn a_round_is_due_by_the_bytes_announced() {
        use super::{BYTES_COUNTED, bytes_due};
        use std::sync::atomic::{AtomicU64, Ordering};
        let held = AtomicU64::new(0);
        assert!((0..100).all(|_| !bytes_due(&held, 1 << 20, 0)));
        assert!((0..100).all(|_| !bytes_due(&held, BYTES_COUNTED - 1, 1)));
        assert_eq!(held.load(Ordering::Relaxed), 0);
        let asked: Vec<u32> = (1..=8).filter(|_| bytes_due(&held, 1 << 20, 3 << 20)).collect();
        assert_eq!(asked, [3, 6]);
        held.store(0, Ordering::Relaxed);
        let held = &held;
        let asked: usize = std::thread::scope(|s| {
            let threads: Vec<_> =
                (0..4).map(|_| s.spawn(move || (0..10_000).filter(|_| bytes_due(held, 4096, 100 * 4096)).count())).collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        // (never more often than the bytes say, and none forgotten for good)
        assert!((1..=400).contains(&asked), "{asked}");
        assert!(held.load(Ordering::Relaxed) < 200 * 4096);
    }

    /// LARP_FEED_AHEAD stays off beside the switches whose sends lay the
    /// writes another way, and beside the lanes unless both are asked for.
    #[test]
    fn the_packer_respects_the_other_feeds_switches() {
        use super::ahead_allowed;
        for others in [false, true] {
            // Without the lanes the switch for both changes nothing; with them and
            // without it the packer gives way, as before there was one.
            assert_eq!(ahead_allowed(others, false, false), !others);
            assert_eq!(ahead_allowed(others, false, true), !others);
            assert!(!ahead_allowed(others, true, false));
            assert_eq!(ahead_allowed(others, true, true), !others);
        }
        let expected = larp_core::switch::on("LARP_FEED_AHEAD")
            && (!super::lanes() || super::lanes_ahead())
            && !super::split()
            && !super::k5()
            && !super::coalesce_wide()
            && !crate::perf_flags::heap_direct();
        assert_eq!(super::ahead(), expected);
    }

    /// LARP_FEED_AHEAD_RECORD: a send that finds the lists ready takes
    /// them; one that comes first goes on without, and the lists recorded
    /// meanwhile come back to the packer, not run.
    #[test]
    fn a_send_takes_the_recorded_lists_only_if_they_are_ready_and_never_waits() {
        use super::Recording;
        // Ready first: the send has them, once.
        let r: Recording<u32> = Recording::new();
        assert!(!r.left());
        assert_eq!(r.ready(7), None);
        assert_eq!(r.take(), Some(7));
        assert!(r.left());
        assert_eq!(r.take(), None);
        // The send first: it goes on without, and what the packer finishes is given back.
        let r: Recording<u32> = Recording::new();
        assert_eq!(r.take(), None);
        assert!(r.left());
        assert_eq!(r.ready(8), Some(8));
        assert_eq!(r.take(), None);
        // Nothing could be recorded: the send goes on without.
        let r: Recording<u32> = Recording::new();
        r.failed();
        assert_eq!(r.take(), None);
        assert_eq!(r.ready(9), Some(9));
    }

    /// LARP_FEED_AHEAD_RECORD: whichever of the packer and the send comes
    /// first, the lists are run by the send or given back to the packer,
    /// never both and never neither.
    #[test]
    fn recorded_lists_are_run_or_given_back_whoever_comes_first() {
        use super::Recording;
        for round in 0..2000u32 {
            let r: Arc<Recording<u32>> = Arc::new(Recording::new());
            let packer = {
                let r = r.clone();
                std::thread::spawn(move || {
                    if round % 2 == 0 {
                        std::thread::yield_now();
                    }
                    r.ready(round)
                })
            };
            if round % 3 == 0 {
                std::thread::yield_now();
            }
            let run = r.take();
            let back = packer.join().unwrap();
            assert!(run.is_some() != back.is_some(), "round {round}: run {run:?}, given back {back:?}");
            assert_eq!(run.or(back), Some(round));
        }
    }

    /// LARP_FEED_AHEAD_BRIDGE: the gap asked for is the gap bridged, the
    /// bytes laid are the writes' own with title memory in the gaps, and a
    /// wider gap or the card's own bytes are not bridged.
    #[test]
    fn the_bridge_asked_for_joins_gaps_up_to_its_bytes_and_no_wider() {
        use super::{WIDE_GAP, ahead_bridge_of};
        assert_eq!(ahead_bridge_of(None), 0);
        assert_eq!(ahead_bridge_of(Some("2048")), 2048);
        assert_eq!(ahead_bridge_of(Some(" 64 ")), 64);
        assert_eq!(ahead_bridge_of(Some("1000000")), WIDE_GAP);
        assert_eq!(ahead_bridge_of(Some("wide")), 0);
        let title: Vec<u8> = (0..1024usize).map(|i| (i % 251) as u8).collect();
        let bridge = Bridge { start: title.as_ptr() as usize, cards_own: vec![(600, 640)], gap: 64 };
        // Writes at 0..16, 80..96 (gap 64: joined), 161..177 (gap 65: apart),
        // 560..576 and 660..676 (gap 84, and the card's own bytes between).
        let bytes = vec![0xAB; 16 * 5];
        let mut spans: Vec<SmallSpan> = vec![(0, 0, 16, 0), (80, 16, 16, 1), (161, 32, 16, 2), (560, 48, 16, 3), (660, 64, 16, 4)];
        let mut merged = Vec::new();
        let runs = small_runs(&mut spans, &bytes, &mut merged, Some(&bridge));
        let ends: Vec<(u64, usize)> = runs.iter().map(|r| (r.0, r.3)).collect();
        assert_eq!(ends, vec![(0, 96), (161, 16), (560, 16), (660, 16)]);
        let laid = lay(&runs, &bytes, &merged, 1024);
        for (i, &byte) in laid.iter().enumerate() {
            let written = matches!(i, 0..=15 | 80..=95 | 161..=176 | 560..=575 | 660..=675);
            let gap = (16..80).contains(&i);
            let expected = if written { 0xAB } else if gap { title[i] } else { 0xEE };
            assert_eq!(byte, expected, "byte {i}");
        }
        // With a gap of 100 the fourth and fifth stay apart all the same: the card's own bytes lie between.
        let bridge = Bridge { start: title.as_ptr() as usize, cards_own: vec![(600, 640)], gap: 100 };
        let mut spans: Vec<SmallSpan> = vec![(560, 48, 16, 3), (660, 64, 16, 4)];
        let mut merged = Vec::new();
        assert_eq!(small_runs(&mut spans, &bytes, &mut merged, Some(&bridge)).len(), 2);
    }

    /// LARP_FEED_SCATTER_CENSUS: a send's copies as the reader takes them,
    /// in order, the upload buffers named by first appearance.
    #[test]
    fn the_census_writes_a_sends_copies_in_order_with_buffers_by_first_appearance() {
        let text = super::census_json(&[(0xB0, 0, 128, 32), (0xA0, 16, 4096, 8), (0xB0, 32, 144, 16)]);
        assert_eq!(
            text,
            "[\n{\"source\":\"arena0\",\"src\":0,\"dst\":128,\"size\":32}\n,{\"source\":\"arena1\",\"src\":16,\"dst\":4096,\"size\":8}\n,{\"source\":\"arena0\",\"src\":32,\"dst\":144,\"size\":16}\n]\n"
        );
        assert_eq!(super::census_json(&[]), "[\n]\n");
    }

    #[test]
    fn covered_small_writes_are_pruned_and_partial_ones_kept() {
        let mut spans: Vec<SmallSpan> = vec![(0x1000, 0, 512, 0), (0x1800, 512, 1024, 1), (0x20000, 1536, 256, 2), (0x0E00, 0, 1024, 3)];
        assert_eq!(prune_covered(&mut spans, 0x1000, 0x11000), 2);
        assert_eq!(spans.iter().map(|s| s.0).collect::<Vec<_>>(), vec![0x20000, 0x0E00]);
    }

    #[test]
    fn take_append_copies_without_zero_fill() {
        let src: Vec<u8> = (0u8..=255u8).collect();
        let mut dst = vec![0xDE, 0xAD];
        take_append(src.as_ptr() as usize, &mut dst, src.len());
        assert_eq!(&dst[..2], &[0xDE, 0xAD]);
        assert_eq!(&dst[2..], src.as_slice());
    }

    fn lane_of(bytes: Vec<u8>, spans: Vec<SmallSpan>) -> LaneRef {
        Arc::new(Mutex::new(Lane { bytes, spans, spare: (Vec::new(), Vec::new()) }))
    }

    /// LARP_FEED_SPLIT: writes of two lanes joined at a send coalesce by
    /// their sequences, whatever lane holds them, and the lanes get their
    /// vectors back as spares.
    #[test]
    fn lanes_join_by_sequence() {
        // Lane a: offset 0..8 at sequence 2, and 16..20 at sequence 0.
        let a = lane_of(vec![0xA2; 8].into_iter().chain([0xA0; 4]).collect(), vec![(0, 0, 8, 2), (16, 8, 4, 0)]);
        // Lane b: offset 4..12 at sequence 1, and 18..22 at sequence 3.
        let b = lane_of(vec![0xB1; 8].into_iter().chain([0xB3; 4]).collect(), vec![(4, 0, 8, 1), (18, 8, 4, 3)]);
        let taken: Vec<TakenLane> = [&a, &b]
            .iter()
            .map(|lane| {
                let mut l = lane.lock().unwrap();
                let bytes = std::mem::take(&mut l.bytes);
                let spans = std::mem::take(&mut l.spans);
                ((*lane).clone(), bytes, spans)
            })
            .collect();
        let (mut bytes, mut spans) = (Vec::new(), Vec::new());
        join_lanes(taken, &mut bytes, &mut spans);
        assert_eq!(spans.len(), 4);
        let mut merged = Vec::new();
        let runs = small_runs(&mut spans, &bytes, &mut merged, None);
        assert_eq!(runs.len(), 2);
        let run = |r: SmallRun| -> Vec<u8> {
            let (_, from_merged, off, len) = r;
            if from_merged { merged[off..off + len].to_vec() } else { bytes[off..off + len].to_vec() }
        };
        // 0..12: sequence 2 (lane a) over sequence 1 (lane b) where they overlap.
        assert_eq!(runs[0].0, 0);
        let mut want = vec![0xA2; 8];
        want.extend([0xB1; 4]);
        assert_eq!(run(runs[0]), want);
        // 16..22: sequence 3 (lane b) over sequence 0 (lane a).
        assert_eq!(runs[1].0, 16);
        assert_eq!(run(runs[1]), vec![0xA0, 0xA0, 0xB3, 0xB3, 0xB3, 0xB3]);
        assert!(a.lock().unwrap().spare.0.capacity() >= 12);
        assert!(b.lock().unwrap().spare.1.capacity() >= 2);
    }

    /// LARP_FEED_LANES: the pieces an announcement in a lane walks are the
    /// pieces the path under the feed's lock gets.
    #[test]
    fn outside_without_a_vector_gives_the_same_pieces() {
        let skip = [(10, 20), (30, 35), (40, 50), (90, 95)];
        for from in 0..100 {
            for to in from..=100 {
                assert_eq!(Outside::new(from, to, &skip).collect::<Vec<_>>(), outside(from, to, &skip), "{from}..{to}");
                assert_eq!(Outside::new(from, to, &[]).collect::<Vec<_>>(), outside(from, to, &[]), "{from}..{to}");
            }
        }
    }

    /// Title memory of the test's own, zeroed, never freed: its address.
    fn title(len: usize) -> usize {
        Box::leak(vec![0u8; len].into_boxed_slice()).as_mut_ptr() as usize
    }

    /// The title writes `len` bytes of `value` at `at`.
    fn poke(at: usize, len: usize, value: u8) {
        // SAFETY: memory of [`title`], written by one thread at a time (the
        // tests order their threads by channels).
        unsafe { std::ptr::write_bytes(at as *mut u8, value, len) };
    }

    /// The tests' path under the feed's lock: a new ticket, then the bytes
    /// as they are now, outside the card's own ranges `own`.
    fn locked_write(tl: &Lanes, locked: &mut Batch, own: &[(usize, usize)], (start, from, to): (usize, usize, usize)) {
        let ticket = tl.ticket();
        for (a, b) in outside(from, to, own) {
            let off = locked.bytes.len();
            take_append(a, &mut locked.bytes, b - a);
            locked.spans.push(((a - start) as u64, off, b - a, ticket));
        }
    }

    /// One send of the tests: the lanes' writes and those of the tests'
    /// locked path before the cut, laid over `heap` in ticket order; the
    /// later ones stay. The cut, and the lanes' tickets taken.
    fn test_send(tl: &Lanes, heap: &mut [u8], locked: &mut Batch) -> (u64, Vec<u64>) {
        let cut = tl.cut();
        let (mut pool, mut joined) = (Vec::new(), Batch::new());
        tl.take_below(cut, &mut pool, &mut joined);
        let mut tickets: Vec<u64> = joined.spans.iter().map(|s| s.3).collect();
        tickets.sort_unstable();
        let mut rest = Batch::new();
        locked.split(cut, &mut rest);
        locked.join_into(&mut joined);
        *locked = rest;
        joined.spans.sort_by_key(|s| s.3);
        for &(at, off, len, _) in &joined.spans {
            heap[at as usize..at as usize + len].copy_from_slice(&joined.bytes[off..off + len]);
        }
        (cut, tickets)
    }

    /// LARP_FEED_LANES: a lane whose thread stops inside an announcement
    /// (while it reads its bytes) is waited for by a send past the wait
    /// limit, with no limit: nothing is given up. At the limit the wait is
    /// counted and the lanes go off for the run, with one warning. When the
    /// thread comes back the send goes on, and every write before its cut
    /// is in what it took, the stopped one too: the card's copy is what the
    /// path under the feed's lock would have laid. With the lanes off an
    /// announcement steps back to that path, and what the lanes still hold
    /// is still taken.
    #[test]
    fn a_lane_stuck_in_an_announcement_is_waited_for_and_loses_no_write() {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc::channel;
        use std::time::{Duration, Instant};
        let tl: &'static Lanes = Box::leak(Box::new(Lanes::new()));
        let start = title(32);
        // The card's copy as the sends lay it, and the tests' locked path.
        let (mut heap, mut locked) = (vec![0u8; 32], Batch::new());
        // SAFETY: memory of [`title`], read when no thread writes it.
        let now = || unsafe { std::slice::from_raw_parts(start as *const u8, 32) }.to_vec();

        // A healthy lane: 0..16 holds 1.
        poke(start, 16, 1);
        let healthy = tl.register();
        let mut seen = OwnSeen::new();
        assert_eq!(tl.announce(healthy, &mut seen, (start, start, start + 16), Event::Layer, take_append), Ok(16));

        // Another thread announces 8..24, holding 2, and stops in its copy.
        poke(start + 8, 16, 2);
        let (in_copy, copied) = channel::<()>();
        let (let_go, released) = channel::<()>();
        let stopped = std::thread::spawn(move || {
            let lane = tl.register();
            let mut seen = OwnSeen::new();
            let done = tl.announce(lane, &mut seen, (start, start + 8, start + 24), Event::Layer, |src, dst, n| {
                in_copy.send(()).unwrap();
                released.recv().unwrap();
                take_append(src, dst, n);
            });
            (lane, done)
        });
        copied.recv_timeout(Duration::from_secs(30)).expect("the announcement did not come to its copy");
        // It comes back well after the wait limit.
        let back = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            let_go.send(()).unwrap();
        });

        // A send waits for it, past the limit, and takes both writes.
        let since = Instant::now();
        let (_, tickets) = test_send(tl, &mut heap, &mut locked);
        assert!(since.elapsed() >= Duration::from_millis(500), "the send did not wait for the stopped lane");
        assert_eq!(tickets.len(), 2, "a write before the cut did not come to the send");
        assert!(tl.off.load(Ordering::SeqCst));
        assert_eq!(tl.past.load(Ordering::SeqCst), 1);
        // The next frame line saw the wait: still off; a quiet one after it: back on.
        assert!(!tl.settle());
        assert!(tl.off.load(Ordering::SeqCst));
        assert!(tl.settle());
        assert!(!tl.off.load(Ordering::SeqCst));
        tl.off.store(true, Ordering::SeqCst);
        back.join().unwrap();
        let (lane, done) = stopped.join().unwrap();
        assert_eq!(done, Ok(16));
        assert_eq!(lane.busy.load(Ordering::SeqCst), 0);
        assert!(lane.batch().spans.is_empty());
        assert_eq!(heap, now());
        assert_eq!(&heap[8..24], &[2; 16]);

        // The lanes are off: an announcement steps back, and its write is
        // made under the lock.
        poke(start + 4, 8, 3);
        assert_eq!(tl.announce(healthy, &mut seen, (start, start + 4, start + 12), Event::Layer, take_append), Err(Fell::Off));
        assert_eq!(healthy.busy.load(Ordering::SeqCst), 0);
        locked_write(tl, &mut locked, &[], (start, start + 4, start + 12));
        let since = Instant::now();
        let (_, tickets) = test_send(tl, &mut heap, &mut locked);
        assert!(since.elapsed() < Duration::from_millis(200));
        assert!(tickets.is_empty());
        assert_eq!(heap, now());
    }

    /// LARP_FEED_LANES: a change of the card's own ranges waits for an
    /// announcement in flight in a lane, past the wait limit too (counted,
    /// the lanes off, nothing given up): the write staged with the ranges
    /// of before has its ticket, and is whole in its lane, before the
    /// change returns.
    #[test]
    fn a_change_of_the_cards_own_waits_for_a_lane_stuck_in_an_announcement() {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc::channel;
        use std::time::{Duration, Instant};
        let tl: &'static Lanes = Box::leak(Box::new(Lanes::new()));
        let start = title(16);
        poke(start, 16, 7);
        let (in_copy, copied) = channel::<()>();
        let (let_go, released) = channel::<()>();
        let stopped = std::thread::spawn(move || {
            let lane = tl.register();
            let mut seen = OwnSeen::new();
            let done = tl.announce(lane, &mut seen, (start, start, start + 16), Event::Layer, |src, dst, n| {
                in_copy.send(()).unwrap();
                released.recv().unwrap();
                take_append(src, dst, n);
            });
            (lane, done)
        });
        copied.recv_timeout(Duration::from_secs(30)).expect("the announcement did not come to its copy");
        let back = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            let_go.send(()).unwrap();
        });
        let since = Instant::now();
        assert!(tl.own_change(&[(start + 8, start + 16)], || {}));
        let after = tl.cut();
        assert!(since.elapsed() >= Duration::from_millis(500), "the change did not wait for the lane");
        assert!(tl.off.load(Ordering::SeqCst));
        assert_eq!(tl.past.load(Ordering::SeqCst), 1);
        back.join().unwrap();
        let (lane, done) = stopped.join().unwrap();
        // Whole, with the ranges of before, and before the change returned.
        assert_eq!(done, Ok(16));
        let spans = lane.batch().spans.clone();
        assert_eq!(spans.len(), 1);
        assert!(spans[0].3 < after);
        assert_eq!(lane.busy.load(Ordering::SeqCst), 0);
    }

    /// LARP_FEED_LANES: a send takes from a lane only the writes with a
    /// ticket before its cut; those at the cut or later stay, with their
    /// bytes, for the next send.
    #[test]
    fn a_lane_batch_splits_at_the_cut() {
        let mut batch = Batch {
            bytes: vec![1, 1, 2, 2, 2, 3, 4, 4],
            spans: vec![(0, 0, 2, 5), (8, 2, 3, 7), (16, 5, 1, 7), (24, 6, 2, 9)],
        };
        let mut rest = Batch { bytes: vec![9], spans: vec![(99, 0, 1, 3)] };
        assert_eq!(batch.split(7, &mut rest), 3);
        assert_eq!(batch.bytes, vec![1, 1]);
        assert_eq!(batch.spans, vec![(0, 0, 2, 5)]);
        assert_eq!(rest.bytes, vec![9, 2, 2, 2, 3, 4, 4]);
        assert_eq!(rest.spans, vec![(99, 0, 1, 3), (8, 1, 3, 7), (16, 4, 1, 7), (24, 5, 2, 9)]);
        // A cut past every ticket moves nothing.
        assert_eq!(batch.split(100, &mut rest), 0);
        assert_eq!(batch.spans.len(), 1);
        // A cut before every ticket moves all.
        let mut all = Batch::new();
        assert_eq!(batch.split(1, &mut all), 1);
        assert!(batch.spans.is_empty() && batch.bytes.is_empty());
        assert_eq!((all.bytes, all.spans), (vec![1, 1], vec![(0, 0, 2, 5)]));
    }

    /// LARP_FEED_LANES: small writes and larger copies laid in ticket order
    /// leave, where they overlap, the bytes of the latest ticket: for every
    /// order of the tickets of five writes and every choice of which of
    /// them are larger copies.
    #[test]
    fn tickets_lay_newer_writes_over_older_with_larger_copies_between() {
        // (offset, length): four that overlap and one apart.
        let writes: [(usize, usize); 5] = [(0, 8), (4, 8), (6, 4), (2, 12), (20, 4)];
        let mut tickets = [0u64; 5];
        let mut cases = 0;
        for code in 0..5usize.pow(5) {
            let digits: [usize; 5] = std::array::from_fn(|i| code / 5usize.pow(i as u32) % 5);
            if (0..5).any(|i| (0..i).any(|j| digits[i] == digits[j])) {
                continue;
            }
            for (t, d) in tickets.iter_mut().zip(digits) {
                *t = 10 + d as u64;
            }
            for large in 0..32u32 {
                cases += 1;
                // The plain replay, in ticket order.
                let mut want = vec![0xEE; 24];
                let mut by_ticket: Vec<usize> = (0..5).collect();
                by_ticket.sort_by_key(|&i| tickets[i]);
                for &i in &by_ticket {
                    want[writes[i].0..writes[i].0 + writes[i].1].fill(i as u8 + 1);
                }
                // The small ones staged in the array's order (as lanes join:
                // not by ticket), the larger ones by ticket.
                let (mut bytes, mut spans): (Vec<u8>, Vec<SmallSpan>) = (Vec::new(), Vec::new());
                let mut larger: Vec<usize> = Vec::new();
                for i in 0..5 {
                    if large & (1 << i) != 0 {
                        larger.push(i);
                    } else {
                        spans.push((writes[i].0 as u64, bytes.len(), writes[i].1, tickets[i]));
                        bytes.extend(std::iter::repeat_n(i as u8 + 1, writes[i].1));
                    }
                }
                larger.sort_by_key(|&i| tickets[i]);
                let orders: Vec<u64> = larger.iter().map(|&i| tickets[i]).collect();
                let mut got = vec![0xEE; 24];
                in_ticket_order(&mut spans, &bytes, &orders, |laid| match laid {
                    Laid::Runs(runs, merged) => {
                        for &(at, from_merged, off, n) in runs {
                            let src = if from_merged { &merged[off..off + n] } else { &bytes[off..off + n] };
                            got[at as usize..at as usize + n].copy_from_slice(src);
                        }
                    }
                    Laid::Large(k) => {
                        let i = larger[k];
                        got[writes[i].0..writes[i].0 + writes[i].1].fill(i as u8 + 1);
                    }
                });
                assert_eq!(got, want, "tickets {tickets:?}, larger copies {large:#07b}");
            }
        }
        assert_eq!(cases, 120 * 32);
    }

    /// One send of the stress below: the lanes' writes before the cut,
    /// checked and laid over `model`.
    fn stress_send(tl: &Lanes, model: &mut [u8], last_cut: &mut u64, record: &mut Vec<(u64, usize, usize)>, pool: &mut Vec<Batch>) {
        let cut = tl.cut();
        let mut joined = Batch::new();
        tl.take_below(cut, pool, &mut joined);
        // The plain replay in ticket order. Every write is whole 8-byte
        // words holding its thread's round, which only grows: a word never
        // goes back.
        let mut plain = model.to_vec();
        let mut by_ticket = joined.spans.clone();
        by_ticket.sort_by_key(|s| s.3);
        for &(at, off, len, ticket) in &by_ticket {
            assert!(ticket < cut, "a send took ticket {ticket} at its cut {cut} or later");
            assert!(ticket >= *last_cut, "ticket {ticket} came to a send after the cut {last_cut} of the one before");
            let at = at as usize;
            for w in (0..len).step_by(8) {
                let new = u64::from_ne_bytes(joined.bytes[off + w..off + w + 8].try_into().unwrap());
                let old = u64::from_ne_bytes(plain[at + w..at + w + 8].try_into().unwrap());
                assert!(new >= old, "ticket {ticket} put round {new} over round {old}");
                plain[at + w..at + w + 8].copy_from_slice(&joined.bytes[off + w..off + w + 8]);
            }
            record.push((ticket, at, len));
        }
        // The send's own join lays the same bytes.
        let (bytes, spans) = (&joined.bytes[..], &mut joined.spans[..]);
        in_ticket_order(spans, bytes, &[], |laid| {
            if let Laid::Runs(runs, merged) = laid {
                for &(at, from_merged, off, n) in runs {
                    let src = if from_merged { &merged[off..off + n] } else { &bytes[off..off + n] };
                    model[at as usize..at as usize + n].copy_from_slice(src);
                }
            }
        });
        assert!(model[..] == plain[..], "the send's join differs from the replay in ticket order");
        *last_cut = cut;
    }

    /// LARP_FEED_LANES_AHEAD: one announcement in so many asks for a round,
    /// counted from the last that asked or from the last taking's cut,
    /// whichever came later; and one alone of those that see it due at once.
    #[test]
    fn one_announcement_asks_for_a_round_each_so_many_tickets() {
        let tl = Lanes::new();
        assert!(!(1..5000).any(|ticket| tl.round_due(ticket, 0)), "0: at the start of a submission's preparing alone");
        let asked: Vec<u64> = (1..=100).filter(|&ticket| tl.round_due(ticket, 32)).collect();
        assert_eq!(asked, [32, 64, 96]);
        // A send took everything before 120: the next is due 32 further on.
        tl.taken_to(120);
        assert_eq!((101..=200).filter(|&ticket| tl.round_due(ticket, 32)).collect::<Vec<u64>>(), [152, 184]);
        // The round the 184th asked for takes up to 190, and an older cut changes nothing.
        tl.taken_to(190);
        tl.taken_to(150);
        assert!(!tl.round_due(221, 32));
        assert!(tl.round_due(222, 32));
        // Announcements that come late, or two that see it due at once: no second round.
        assert!(!tl.round_due(222, 32) && !tl.round_due(180, 32));
        let tl: &'static Lanes = Box::leak(Box::new(Lanes::new()));
        let asked: usize = (0..4)
            .map(|_| std::thread::spawn(move || (0..20_000).filter(|_| tl.round_due(tl.ticket(), 100)).count()))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .sum();
        assert!((1..=800).contains(&asked), "{asked} rounds asked for by 80,000 tickets, one each 100");
    }

    /// LARP_FEED_LANES_AHEAD, the takings whole: four threads write the
    /// words of a title memory they share and announce them, the small
    /// writes in their lanes, some larger ones and some small ones under a
    /// lock that stands for the feed's, each with its ticket. They ask for
    /// rounds by their tickets; a packer takes a batch at each; sends come
    /// when the feed says it holds something ([`super::queued`]'s two
    /// questions) and lay the batches on a "card buffer" in the order given.
    /// Checked: each batch holds tickets from the cut before to its own, in
    /// ticket order; when the feed says it holds nothing nothing is left in
    /// it; and the card buffer is then title memory: no older bytes landed
    /// over newer ones, whatever the threads did.
    #[test]
    fn rounds_and_sends_over_the_lanes_leave_the_card_as_title_memory() {
        use crate::feedahead::{Ahead, ROUNDS};
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::time::{Duration, Instant};
        const WORDS: usize = 512;
        const WRITERS: usize = 4;
        const WRITES: usize = 12_000;
        const SPANS: usize = 64;

        /// The feed's side: what [`super::Feed`] holds under its lock (small
        /// writes; larger copies as ticket, offset and bytes), the lanes,
        /// [`super::QUEUED`] and the packer.
        struct Fed {
            title: Vec<AtomicU64>,
            lanes: Lanes,
            locked: Mutex<(Batch, Vec<(u64, usize, Vec<u8>)>)>,
            queued: AtomicBool,
            ahead: Ahead<Taking, ()>,
        }

        /// A batch: its cut, its writes' tickets, and its copies in the
        /// order to lay them (offset, bytes).
        struct Taking {
            cut: u64,
            tickets: Vec<u64>,
            copies: Vec<(usize, Vec<u8>)>,
        }

        impl Fed {
            fn start(&self) -> usize {
                self.title.as_ptr() as usize
            }

            /// Title bytes as they are now, whole words, onto `into`.
            fn read(src: usize, into: &mut Vec<u8>, n: usize) {
                for at in (src..src + n).step_by(8) {
                    // SAFETY: a word of `title`, which lives for the test.
                    let word = unsafe { &*(at as *const AtomicU64) };
                    into.extend_from_slice(&word.load(Ordering::SeqCst).to_ne_bytes());
                }
            }

            /// [`super::gather`] and [`super::stage_ordered`] over this feed.
            fn take(&self) -> Option<Taking> {
                let mut pool = self.lanes.sender.lock().unwrap();
                self.queued.store(false, Ordering::SeqCst);
                let cut = self.lanes.cut();
                self.lanes.taken_to(cut);
                let mut joined = Batch::new();
                self.lanes.take_below(cut, &mut pool, &mut joined);
                let (mut small, larger) = {
                    let mut feed = self.locked.lock().unwrap();
                    let mut rest = Batch::new();
                    feed.0.split(cut, &mut rest);
                    let small = std::mem::replace(&mut feed.0, rest);
                    let keep = feed.1.partition_point(|q| q.0 < cut);
                    let later = feed.1.split_off(keep);
                    (small, std::mem::replace(&mut feed.1, later))
                };
                drop(pool);
                small.join_into(&mut joined);
                if joined.spans.is_empty() && larger.is_empty() {
                    return None;
                }
                let orders: Vec<u64> = larger.iter().map(|q| q.0).collect();
                let mut tickets: Vec<u64> = joined.spans.iter().map(|s| s.3).chain(orders.iter().copied()).collect();
                tickets.sort_unstable();
                let (bytes, mut copies) = (joined.bytes, Vec::new());
                in_ticket_order(&mut joined.spans, &bytes, &orders, |laid| match laid {
                    Laid::Runs(runs, merged) => copies.extend(runs.iter().map(|&(at, from_merged, off, n)| {
                        let src = if from_merged { merged } else { &bytes[..] };
                        (at as usize, src[off..off + n].to_vec())
                    })),
                    Laid::Large(k) => copies.push((larger[k].1, larger[k].2.clone())),
                });
                Some(Taking { cut, tickets, copies })
            }

            /// [`super::queued`].
            fn holds_something(&self) -> bool {
                self.queued.load(Ordering::Acquire) || self.ahead.waiting()
            }
        }

        let fed: &'static Fed = Box::leak(Box::new(Fed {
            title: (0..WORDS).map(|_| AtomicU64::new(0)).collect(),
            lanes: Lanes::new(),
            locked: Mutex::new((Batch::new(), Vec::new())),
            queued: AtomicBool::new(false),
            ahead: Ahead::new(),
        }));
        fed.ahead.started();
        let packer = std::thread::spawn(move || while fed.ahead.round(&mut || fed.take()) {});
        let writers: Vec<_> = (0..WRITERS as u64)
            .map(|w| {
                std::thread::spawn(move || {
                    let lane = fed.lanes.register();
                    let mut seen = OwnSeen::new();
                    let mut seed = 0x9E37_79B9_7F4A_7C15u64 ^ (w + 1);
                    for i in 0..WRITES as u64 {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        // The writers share the words: the last announcement of a word reads it
                        // after every write of it that an announcement followed.
                        let words = 1 + (seed >> 40) as usize % 12;
                        let first = (seed % (WORDS - words) as u64) as usize;
                        for word in &fed.title[first..first + words] {
                            word.store((w << 60) | (i << 8) | (seed >> 56), Ordering::SeqCst);
                        }
                        let (at, n) = (8 * first, 8 * words);
                        let from = fed.start() + at;
                        // One in eight goes under the lock, by halves small and larger.
                        let ticket = if i % 8 != 0
                            && fed.lanes.announce(lane, &mut seen, (fed.start(), from, from + n), Event::Layer, Fed::read).is_ok()
                        {
                            if !fed.queued.load(Ordering::SeqCst) {
                                fed.queued.store(true, Ordering::SeqCst);
                            }
                            seen.ticket
                        } else {
                            let mut feed = fed.locked.lock().unwrap();
                            let ticket = fed.lanes.ticket();
                            if i % 16 == 0 {
                                let mut bytes = Vec::new();
                                Fed::read(from, &mut bytes, n);
                                feed.1.push((ticket, at, bytes));
                            } else {
                                let off = feed.0.bytes.len();
                                Fed::read(from, &mut feed.0.bytes, n);
                                feed.0.spans.push((at as u64, off, n, ticket));
                            }
                            fed.queued.store(true, Ordering::Release);
                            ticket
                        };
                        if fed.lanes.round_due(ticket, SPANS) {
                            fed.ahead.ask();
                        }
                    }
                })
            })
            .collect();

        let mut card = vec![0u8; 8 * WORDS];
        let (mut last_cut, mut laid, mut sends, mut batches) = (0, 0, 0, 0);
        let mut send = || {
            for batch in fed.ahead.collect(|| fed.take()) {
                assert!(batch.cut >= last_cut, "a batch was cut behind the one before it");
                assert!(batch.tickets.iter().all(|&t| last_cut <= t && t < batch.cut), "a ticket out of its batch");
                assert!(batch.tickets.windows(2).all(|t| t[0] < t[1]), "a ticket twice");
                laid += batch.tickets.len();
                last_cut = batch.cut;
                for (at, bytes) in batch.copies {
                    card[at..at + bytes.len()].copy_from_slice(&bytes);
                }
                batches += 1;
            }
            sends += 1;
        };
        let limit = Instant::now() + Duration::from_secs(60);
        // The first send comes once a round has begun: at least one runs, however busy the PC is.
        while !fed.ahead.waiting() {
            assert!(Instant::now() < limit, "no round began: the announcements asked for none");
            std::thread::yield_now();
        }
        while writers.iter().any(|w| !w.is_finished()) {
            assert!(Instant::now() < limit, "the writers did not end: a wait of the lanes hangs");
            if fed.holds_something() {
                send();
            }
            // (The rounds get their turn between two sends.)
            let next = Instant::now() + Duration::from_micros(300);
            while Instant::now() < next {
                std::thread::yield_now();
            }
        }
        for w in writers {
            w.join().unwrap();
        }
        while fed.holds_something() {
            send();
        }
        assert_eq!(laid, WRITERS * WRITES, "every write came to a send, once");
        assert!(fed.lanes.list().iter().all(|lane| lane.batch().spans.is_empty()));
        {
            let feed = fed.locked.lock().unwrap();
            assert!(feed.0.spans.is_empty() && feed.1.is_empty());
        }
        let now: Vec<u8> = fed.title.iter().flat_map(|word| word.load(Ordering::SeqCst).to_ne_bytes()).collect();
        assert!(card == now, "the card's copy is not title memory");
        let rounds = fed.ahead.counts()[ROUNDS];
        println!("lanes and packer: {laid} writes in {batches} batches, {rounds} of them the packer's, {sends} sends");
        assert!(rounds > 0, "no round ran: the test looked at sends alone");
        fed.ahead.stop();
        packer.join().unwrap();
    }

    /// LARP_FEED_LANES, the race of the card's own ranges changing under
    /// announcements in lanes (the lanes' protocol with memory of the
    /// test's own; the feed's lock, upload memory and the host are not in
    /// it). Four threads announce in their lanes without pause, one changes
    /// the card's own ranges again and again (more, fewer, wider, narrower),
    /// one sends: cuts, takes and joins. Checked: no write whose ticket was
    /// had after a change finished, and before the next began, holds a byte
    /// of the ranges that change made the card's; a send takes exactly the
    /// tickets between the cut before and its own; where writes overlap the
    /// later ticket holds the later bytes, in the plain replay and in the
    /// send's join alike; and it all ends within the test's time.
    #[test]
    fn lanes_stress_cards_own_changes_under_announcers_and_sends() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};
        const THREADS: usize = 4;
        const REGION: usize = 4096;
        const CHANGES: usize = 600;
        let tl: &'static Lanes = Box::leak(Box::new(Lanes::new()));
        let stop: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let start = Box::leak(vec![0u8; THREADS * REGION].into_boxed_slice()).as_mut_ptr() as usize;
        let step = |rng: &mut u64| {
            *rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (*rng >> 33) as usize
        };

        let announcers: Vec<_> = (0..THREADS)
            .map(|i| {
                std::thread::spawn(move || {
                    let lane = tl.register();
                    let mut seen = OwnSeen::new();
                    let base = start + i * REGION;
                    let mut rng = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(i as u64 + 1);
                    let (mut round, mut staged, mut fell) = (0u64, 0u64, 0u64);
                    while !stop.load(Ordering::Relaxed) {
                        // (A bound on what the test records, should the
                        // changes take long on a busy machine.)
                        if staged >= 200_000 {
                            std::thread::yield_now();
                            continue;
                        }
                        round += 1;
                        let words = 1 + step(&mut rng) % 16;
                        let first = step(&mut rng) % (REGION / 8 - words);
                        let (from, to) = (base + 8 * first, base + 8 * (first + words));
                        for at in (from..to).step_by(8) {
                            // SAFETY: the region is this thread's alone, and
                            // only this thread reads it (into its lane).
                            unsafe { (at as *mut u64).write_unaligned(round) };
                        }
                        match tl.announce(lane, &mut seen, (start, from, to), Event::Layer, take_append) {
                            Ok(_) => staged += 1,
                            // (Under the feed's lock in the feed; here the
                            // write is simply not staged.)
                            Err(_) => fell += 1,
                        }
                    }
                    (staged, fell)
                })
            })
            .collect();

        let changer = std::thread::spawn(move || {
            // Per change: the ticket counter before it began and after it
            // finished, and the ranges it set.
            let mut log: Vec<(u64, u64, Vec<(usize, usize)>)> = Vec::new();
            let mut rng = 0x1234_5678u64;
            let mut changed = 0;
            for k in 0..CHANGES {
                let mut own: Vec<(usize, usize)> = (0..k % 4)
                    .map(|_| {
                        let a = start + 8 * (step(&mut rng) % (THREADS * REGION / 8 - 256));
                        (a, a + 8 * (1 + step(&mut rng) % (1 + 36 * (k % 7))))
                    })
                    .collect();
                own.sort_unstable();
                let mut joined: Vec<(usize, usize)> = Vec::new();
                for (a, b) in own {
                    match joined.last_mut() {
                        Some(last) if a <= last.1 => last.1 = last.1.max(b),
                        _ => joined.push((a, b)),
                    }
                }
                let before = tl.cut();
                changed += usize::from(tl.own_change(&joined, || {}));
                let after = tl.cut();
                log.push((before, after, joined));
                // Announcements get through between two changes.
                let until = Instant::now() + Duration::from_micros(50);
                while Instant::now() < until {
                    std::hint::spin_loop();
                }
            }
            stop.store(true, Ordering::Relaxed);
            (log, changed)
        });

        let sender = std::thread::spawn(move || {
            let mut model = vec![0u8; THREADS * REGION];
            let (mut last_cut, mut record, mut pool, mut sends) = (0u64, Vec::new(), Vec::new(), 0u64);
            while !stop.load(Ordering::Relaxed) {
                stress_send(tl, &mut model, &mut last_cut, &mut record, &mut pool);
                sends += 1;
                std::thread::yield_now();
            }
            (model, last_cut, record, pool, sends)
        });

        // No wait of the lanes hangs: every thread ends within the limit.
        let limit = Instant::now() + Duration::from_secs(120);
        while !(changer.is_finished() && sender.is_finished() && announcers.iter().all(|a| a.is_finished())) {
            assert!(Instant::now() < limit, "the lanes' stress did not end: a wait of the lanes hangs");
            std::thread::sleep(Duration::from_millis(2));
        }
        let (log, changed) = changer.join().unwrap();
        let (mut model, mut last_cut, mut record, mut pool, sends) = sender.join().unwrap();
        let (mut staged, mut fell) = (0, 0);
        for a in announcers {
            let (s, f) = a.join().unwrap();
            staged += s;
            fell += f;
        }
        // What the lanes still hold.
        stress_send(tl, &mut model, &mut last_cut, &mut record, &mut pool);
        assert!(tl.list().iter().all(|lane| lane.batch().spans.is_empty() && lane.busy.load(Ordering::SeqCst) == 0));

        let mut held = 0u64;
        for &(ticket, at, len) in &record {
            // The last change finished when this ticket was had.
            let k = log.partition_point(|c| c.1 <= ticket);
            if k == 0 {
                continue;
            }
            // (Had after the next change began: between two sets.)
            if log.get(k).is_some_and(|next| next.0 <= ticket) {
                continue;
            }
            held += 1;
            let (a, b) = (start + at, start + at + len);
            let own = &log[k - 1].2;
            assert!(
                !own.iter().any(|&(x, y)| x < b && a < y),
                "ticket {ticket}, had after change {} finished, holds bytes {a:#x}..{b:#x} of the card's own {own:x?}",
                k - 1
            );
        }
        println!(
            "lanes' stress: {staged} announcements staged, {fell} fell back, {} writes in {sends} sends, {held} held against \
             a finished change, {changed} of {CHANGES} changes changed the ranges; {} waits past the limit",
            record.len(),
            tl.past.load(Ordering::SeqCst),
        );
        assert!(staged > 0 && held > 0 && changed > CHANGES / 2 && sends > 0);
    }
}

#[cfg(test)]
mod lost_tests {
    use super::lost_joined;

    #[test]
    fn frame_memory_is_what_shares_no_byte_with_the_transient_pool() {
        let pool = [100, 200];
        assert!(super::clear_of(pool, 0, 100) && super::clear_of(pool, 200, 8));
        assert!(!super::clear_of(pool, 99, 2) && !super::clear_of(pool, 199, 2) && !super::clear_of(pool, 0, 300));
        // No pool told yet: nothing of it to share.
        assert!(super::clear_of([0, 0], 0, 8));
    }

    fn joined(mut v: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
        lost_joined(&mut v);
        v
    }

    #[test]
    fn lost_ranges_join_where_they_touch_and_never_over_a_gap() {
        assert_eq!(joined(vec![(64, 16), (0, 32), (32, 8)]), [(0, 40), (64, 16)]);
        assert_eq!(joined(vec![(0, 100), (10, 20), (90, 20)]), [(0, 110)]);
        // One byte apart: that byte may be the card's own.
        assert_eq!(joined(vec![(0, 10), (11, 5)]), [(0, 10), (11, 5)]);
        assert!(joined(vec![(5, 0)]).is_empty());
        assert_eq!(joined(vec![(8, 4), (8, 4)]), [(8, 4)]);
    }
}
