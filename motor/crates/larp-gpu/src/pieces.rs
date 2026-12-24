//! Buffers of streamed memory on the card: pieces of the layer's own
//! buffers, named by addresses of the layer's.
//!
//! **What the title does.** A buffer object (`rage_gpu_buffer`) holds its
//! CPU memory at +0x18 and the address the GPU reads at +0x38 (for bind & 4
//! a constant-view record made from it). The title's `gbuf_create_resource`
//! is the one writer of both for the buffers it creates and those placed in
//! a streamed resource; on the console the two are the same bytes. The
//! streaming allocator's arena (`crate::pager`) holds the system copy of
//! every streamed buffer: the bytes the loader read, final from the place
//! to the release (`crate::streamed`), and a vertex copy's bytes, written
//! at each of its fills.
//!
//! **What is done with it.** The front end replaces `gbuf_create_resource`
//! (`apps/larp` `pieces.rs`): a buffer whose memory lies in the arena
//! gets a piece here ([`make`]), its +0x18 stays the system copy and its
//! +0x38 is the piece's address, and the title's readers of +0x38 as a GPU
//! address (the root view setters, the ray-tracing geometry, its views and
//! resource objects, made from it by the title's own callers) name the
//! piece. Its readers of +0x18 as one are rewritten to read +0x38.
//!
//! - **The address.** A range the front end reserves beside the arena at
//!   start-up, by the same call, and never backs with memory ([`open`]): a
//!   piece's address is a number under the title's 40 bits, held wherever
//!   the title and the layer hold a title address (views, records, the
//!   raw-view directory), told apart by a range test ([`holds`]), and a CPU
//!   access through one faults at once. Each [`LARGE`] bytes of the range
//!   is a slot: a large buffer's, or one of an own buffer's.
//! - **The buffers.** Large buffers: buffers on the card of [`LARGE`]
//!   bytes (one raw-view section, `crate::memory`), which shaders may write
//!   (the compute graph's constants are written by programs), made as they
//!   are needed; pieces take their first [`LARGE`] - [`TAIL`] bytes, so a
//!   read rounded up past a piece at the end (a constant view's size to
//!   256, the packed indices' estimate) stays inside the buffer. A piece
//!   over half of one gets a committed buffer of its own, of its size and
//!   the tail.
//! - **A large buffer's memory** is where its pieces lie. The buffer is a
//!   reserved one (`crate::sparse`, class `Geometry`), its memory mapped in
//!   chunks of [`CHUNK`]: a piece holds the chunks it lies on from its
//!   making until its space is free again, and a chunk no piece holds is
//!   unmapped after the reserved buffers' idle time. So the card holds the
//!   pieces' bytes on [`CHUNK`], not [`LARGE`] bytes a buffer: a drive as a
//!   Series S had 611 MB of pieces in four large buffers, 1,024 MB. Pieces
//!   are placed first fit, which keeps them low and the chunks few. Where
//!   the host cannot do it (`crate::sparse` has from which tier and why)
//!   the buffer is committed whole.
//! - **A piece** is a range of one: on 256 bytes (a constant view's
//!   alignment), its length the buffer's count times stride rounded up to
//!   256. Free space per large buffer: a first-fit list in 256-byte units.
//! - **Bytes up.** At the making the system copy's bytes are read into
//!   upload memory on the making thread (a placed buffer's are final then);
//!   a vertex copy's go up again at each fill ([`filled`]). The copies go
//!   to the copy queue ahead of the next host submission, which runs behind
//!   them (`Host::pieces_send`, [`take`]). Upload bytes waiting are bounded
//!   ([`MOST`]): a making past the bound waits for a submission or a
//!   cancellation to free room, at most a second. The table's lock protects the table: upload
//!   memory is made with no lock held and installed under the lock
//!   afterwards ([`upload`]).
//! - **A piece lives as long as its buffer object.** It is made where the
//!   title makes the object's resource (`gbuf_create_resource`) and
//!   released where the title ends it: `gbuf_release`, which every buffer
//!   class's destructor reaches while the object has memory or a resource,
//!   and which the title also calls on an object it will make again
//!   ([`ended`], told by the front end's detour). Some placed objects the
//!   title never ends: their headers are file data in a chunk, gone when
//!   the chunk is used again.
//!   Those are released
//!   with the system copy: every piece whose system range meets memory the
//!   streaming allocator takes back, a block or a small page's slots
//!   (`crate::pager`, [`released`]), whatever the memory was handed out
//!   for. A released piece's space, and an own buffer's slots, are free
//!   again once the host submissions started before the release have
//!   finished. The title releases memory and waits for no GPU work, and
//!   nothing of its ties a release to the lists that name the buffer:
//!   a list it recorded before a release and sends after the rest reads
//!   what the space holds by then, as the console's card reads memory the
//!   title has freed.
//! - **Several buffer objects over the same bytes.** The title makes more
//!   than one buffer object over one range, or over a part of another's (a
//!   geometry's vertex buffer and its meshlet descriptors' buffers; the
//!   instance lists of map data, each a part of the data another object
//!   holds). Each object has a piece of its own, with the bytes as they
//!   are at its making: nothing is concluded from two objects' addresses
//!   meeting, as nothing tells whether the earlier one is still the
//!   title's. The title's CPU code writes no placed buffer's bytes after
//!   the load, so the copies are equal; a program's write through one
//!   object is not seen through another (the compute graph's constants,
//!   the one place the title does that, name their source's piece:
//!   [`alias_source`]). The makings over bytes a live piece has are
//!   counted, with those bytes.
//! - **Found** by address (a bind; the layer's reads, [`system`]), by
//!   system range (the release, the fills) and by buffer object (the
//!   compute graph's constants, [`alias_source`]).
//!
//! **A bind.** Each large or own buffer has one host copy object
//! (`Shadow::pieces`), owned (the card's memory is the only holder) and
//! never refreshed; `crate::shadow` `found` answers an address in the range
//! with it ([`answer`]) before anything else, so every path that reaches
//! the card through a title address serves pieces with no change. Shader
//! writes declared into one mark the piece ([`gpu_written`]): it is the
//! GPU's from then on, and nothing is copied back.
//!
//! **Where the layer itself reads or writes memory at an address it was
//! given**, a piece's address is not memory. A read goes to the piece's
//! system copy ([`readable`]), counted when a program was declared to
//! write the piece; a write is refused and counted ([`refused`]); none is
//! expected. A copy to or from a piece is made on the card (`crate::list`
//! `copy_owned`).
//!
//! **Pieces of the layer's own.** What is made of a piece's bytes for the
//! card alone (the title's meshlets cut, `crate::meshcuts`,
//! `LARP_MESHLET_CUT`) lies in a piece too, of no buffer object: made after
//! the piece it comes from ([`source`], [`add_cut`]) and released with it.
//!
//! Diagnostics builds count it in the frame lines ([`report`]), with the
//! title's premises the design rests on.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::shadow::Shadow;

/// A large buffer's bytes, and a slot of the address range.
pub(crate) const LARGE: u64 = 256 << 20;
/// The bytes at the end of every buffer no piece takes.
const TAIL: u64 = 1 << 20;
/// A piece's alignment and unit.
const UNIT: u64 = 256;
/// The units of a large buffer pieces may take.
const UNITS: u32 = ((LARGE - TAIL) / UNIT) as u32;
/// A piece over this many bytes gets a buffer of its own.
const OWN: u64 = LARGE / 2;
/// The bytes of a large buffer that get their memory together: large enough
/// that the pieces made and released each frame map and unmap few of them
/// (a mapping is an operation on the graphics queue, which the copy queue
/// then waits for: `Host::copies_behind_tiles`), small against what a
/// buffer holds.
const CHUNK: u64 = 4 << 20;
/// Upload memory is cut from buffers of this size; a request over
/// [`OWN_UPLOAD`] gets a buffer of its own.
const UPLOAD: u64 = 32 << 20;
const OWN_UPLOAD: u64 = 8 << 20;
/// The most upload bytes that wait for a submission before a making waits.
const MOST: u64 = 256 << 20;
/// The arena's bytes one entry of the index by system copy stands for.
const REACH: usize = 1 << 16;

/// The reserved range: start and length (0 before [`open`]).
static RANGE: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// The address range `[base, base + len)` was reserved for pieces (by the
/// front end, beside the arena, before the title runs).
pub fn open(base: usize, len: usize) {
    let slots = len as u64 / LARGE;
    RANGE[0].store(base as u64, Relaxed);
    RANGE[1].store(slots * LARGE, Relaxed);
    write_all(stripes()).clear(slots as usize);
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{:#x}", slots * LARGE),
        slots,
        "pieces: buffers of streamed memory are named by addresses in this range"
    );
}

#[cfg(test)]
mod lookup_tests {
    use super::*;

    #[test]
    #[ignore = "requires D3D12 and a private pieces reservation"]
    fn a_lookup_must_fit_the_backing_buffer_even_inside_one_slot() {
        const CHILD: &str = "LARP_TEST_PIECE_BUFFER_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
                .args([
                    "--exact",
                    "pieces::lookup_tests::a_lookup_must_fit_the_backing_buffer_even_inside_one_slot",
                    "--ignored",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .expect("the test binary started again");
            let report = String::from_utf8_lossy(&out.stdout);
            eprint!("{}", String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && report.contains("test result: ok. 1 passed;"), "{report}");
            return;
        }
        if crate::host::host().is_none() {
            eprintln!("skipped: no compatible D3D12 device");
            return;
        }
        let base = 0x7000_0000u64;
        let bytes = 64 << 10;
        open(base as usize, LARGE as usize);
        let mut table = State::default();
        assert_eq!(table.new_buffer(1, bytes, false), Some(0));
        let last = base + bytes - 16;
        let copy = crate::shadow::find(last, 16).expect("a view ending at the buffer boundary");
        assert_eq!(copy.span(), (base, bytes));
        assert!(crate::shadow::find(last, 17).is_none());
        assert!(crate::shadow::find(base + bytes, 1).is_none());
    }
}

/// How often the bytes in each 64 KiB of the range may have become others ([`moved`]); places that
/// far apart share one.
static MOVES: [AtomicU32; 1 << 16] = [const { AtomicU32::new(0) }; 1 << 16];

fn moves(address: u64) -> &'static AtomicU32 {
    &MOVES[(address >> 16) as usize % MOVES.len()]
}

/// The piece `[address, address + len)` is made, filled, written by a shader or released: its bytes
/// may be others. Called with the state held.
fn moved(address: u64, len: u64) {
    if watched() {
        (address >> 16..=(address + len.max(1) - 1) >> 16).for_each(|part| {
            moves(part << 16).fetch_add(1, Ordering::Release);
        });
    }
}

/// Whether anything asks [`bytes_as_of`]: `LARP_RT_UPDATES_LEAN` alone.
fn watched() -> bool {
    cfg!(test) || crate::rt::lean::asked()
}

/// A number that stays as it is while the bytes of the piece `address` lies in do: what is read of
/// them after asking is good for as long as the answer is the same. None outside of the range, in
/// title memory, which the title writes as it likes.
pub(crate) fn bytes_as_of(address: u64) -> Option<u32> {
    (holds(address, 1) && watched()).then(|| moves(address).load(Ordering::Acquire))
}

#[cfg(test)]
mod moves_tests {
    use super::*;

    #[test]
    fn a_piece_that_changes_is_told_all_over_it_and_not_beside() {
        // (A place no other test has pieces at.)
        let base = 0x7E_5700_0000u64;
        let all = || -> Vec<u32> { (0..6).map(|n| moves(base + (n << 16)).load(Ordering::Acquire)).collect() };
        let told = |before: &[u32]| -> Vec<u32> { all().iter().zip(before).map(|(a, b)| a.wrapping_sub(*b)).collect() };
        // Within one part; to the end of one; over an end; of no byte.
        for (at, len, parts) in [
            (0x1_0100u64, 0x100u64, [0, 1, 0, 0, 0, 0]),
            (0x1_0000, 0x1_0000, [0, 1, 0, 0, 0, 0]),
            (0x1_FF00, 0x200, [0, 1, 1, 0, 0, 0]),
            (0x1_FF00, 0x2_0200, [0, 1, 1, 1, 1, 0]),
            (0x3_0000, 0, [0, 0, 0, 1, 0, 0]),
        ] {
            let before = all();
            moved(base + at, len);
            assert_eq!(told(&before), parts, "{at:#x}+{len:#x}");
        }
        // Not a piece's address: nothing is said of it.
        assert_eq!(bytes_as_of(1 << 40), None);
    }
}

/// The address range could not be reserved: no buffer gets a piece (said).
pub fn not_reserved(len: usize) {
    tracing::warn!(
        len = format_args!("{len:#x}"),
        "pieces: their address range could not be reserved; streamed buffers are served from title memory"
    );
}

/// Whether `[at, at + len)` starts in the range of pieces' addresses.
#[inline]
pub fn holds(at: u64, len: u64) -> bool {
    let _ = len;
    let (base, size) = (RANGE[0].load(Relaxed), RANGE[1].load(Relaxed));
    at.wrapping_sub(base) < size
}

/// Whether the watch `[start, end)` touches the synthetic address
/// reservation. A watch can start below it, unlike an address passed to `answer`.
/// (larpcity/larp #5071.)
pub(crate) fn meets_reservation(start: u64, end: u64) -> bool {
    let (base, size) = (RANGE[0].load(Relaxed), RANGE[1].load(Relaxed));
    start < end && size != 0 && end > base && (start < base || start - base < size)
}

/// The classes of buffer objects a piece is counted by: the vtables of a
/// buffer placed in a streamed resource (`gbuf_place_from_resource`) and of
/// a vertex buffer (`gbuf_vertex_buffer_create`; in the arena, a vertex
/// copy's). Set by the front end before the title runs.
static CLASSES: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

pub fn classes(placed: usize, vertex: usize) {
    CLASSES[0].store(placed, Relaxed);
    CLASSES[1].store(vertex, Relaxed);
}

/// A piece's kind, by its buffer object's class; for the report, and for
/// whether the title fills it again ([`source`]).
/// The class of placed buffers is also that of the title's plain buffer
/// objects whose bind has no vertex, index or constant bit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Placed = 0,
    VertexCopy = 1,
    Other = 2,
}

#[cfg(feature = "diagnostics")]
const KINDS: [&str; 3] = ["placed", "vertex copy", "other"];

fn kind_of(vtable: usize) -> Kind {
    if vtable != 0 && vtable == CLASSES[0].load(Relaxed) {
        Kind::Placed
    } else if vtable != 0 && vtable == CLASSES[1].load(Relaxed) {
        Kind::VertexCopy
    } else {
        Kind::Other
    }
}

struct Piece {
    /// Which making this is (a copy queued for an older one is dropped).
    id: u64,
    /// The slot of its buffer, its offset there and its bytes (on 256).
    slot: u32,
    offset: u64,
    len: u64,
    /// The system copy: the buffer object's memory, and the bytes it uses
    /// (count x stride).
    system: usize,
    used: usize,
    object: usize,
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    bind: u16,
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    kind: Kind,
    /// A program was declared to write it.
    written: bool,
    /// What `crate::meshcuts` knows of its bytes ends with them: it asked for
    /// them once ([`source`]).
    asked: bool,
    /// How often its bytes changed since it was made ([`Piece::changed`]).
    changes: u32,
    /// The pieces of the layer's own made of its bytes ([`add_cut`]), by
    /// address: released with it.
    cuts: Vec<u64>,
    /// It is one of those (counted in [`State::cut_bytes`]).
    cut: bool,
    /// The chunks of its buffer it lies on, where the buffer is a reserved
    /// one: they keep their memory while this is held.
    span: Option<crate::sparse::Span>,
    /// A bind was answered from it (diagnostics).
    #[cfg(feature = "diagnostics")]
    bound: bool,
}

impl Piece {
    fn meets(&self, a: usize, b: usize) -> bool {
        self.system < b && a < self.system + self.used.max(1)
    }

    /// The bytes of the piece, at `address`, are other ones from now on:
    /// what was made of those it had is used no more.
    fn changed(&mut self, address: u64) {
        self.changes = self.changes.wrapping_add(1);
        if self.asked {
            crate::meshcuts::left(address, address + self.len.max(1));
        }
    }
}

/// A buffer of pieces: a large one (its free units) or one of its own.
struct Buffer {
    resource: ID3D12Resource,
    /// The slots it takes.
    slots: u32,
    /// A large buffer's free units.
    free: Option<Free>,
    /// A large buffer that is a reserved one: its memory follows its
    /// pieces' spans.
    sparse: Option<Arc<crate::sparse::Sparse>>,
}

/// What waits for the submissions started at a release to finish.
enum Rest {
    /// Units of a large buffer, with the chunks the piece held: a list
    /// started before the release may still read them.
    Units(u32, u32, u32, Option<crate::sparse::Span>),
    /// An own buffer's slots.
    Own(u32),
}

struct Upload {
    buffer: ID3D12Resource,
    data: *mut u8,
    used: u64,
}

/// Objects removed from `State` during [`State::settle`] to be dropped
/// after releasing `STATE` (and offloaded to `larp-reaper` on the submit path).
#[allow(dead_code)]
enum SettledDrop {
    Span(crate::sparse::Span),
    Buffer(Buffer),
}
// SAFETY: `ID3D12Resource`, `Sparse`, and `Span` are free-threaded / Send.
unsafe impl Send for SettledDrop {}

#[derive(Default)]
struct State {
    /// By first slot.
    buffers: BTreeMap<u32, Buffer>,
    /// Slots taken, by any buffer.
    taken: Vec<bool>,
    /// By address.
    pieces: BTreeMap<u64, Piece>,
    /// By each [`REACH`] bytes of the arena its system copy meets (pieces'
    /// system ranges may meet each other's).
    by_system: crate::host::FastMap<usize, Vec<u64>>,
    /// A buffer object's piece.
    by_object: crate::host::FastMap<usize, u64>,
    resting: VecDeque<(u64, Rest)>,
    /// Copies waiting for the next submission.
    copies: Vec<crate::host::CopyUp>,
    /// The queued copies' bytes plus room reserved by makings still reading
    /// their bytes outside the lock ([`wait_for_room`]).
    bytes: u64,
    upload: Option<Upload>,
    next_id: u64,
    large_made: u64,
    own_made: u64,
    /// The bytes of the live pieces of the layer's own ([`add_cut`]).
    cut_bytes: u64,
}
// SAFETY: D3D12 objects are free-threaded; the upload mapping is written
// only by the thread that cut its range.
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Lock-free mirrors of `State::copies` non-empty and the earliest
/// `State::resting` submission number so [`take`] skips `STATE` when idle.
static HAS_COPIES: AtomicBool = AtomicBool::new(false);
static NEXT_REST: AtomicU64 = AtomicU64::new(u64::MAX);
/// Signalled when a submission or a cancellation frees upload room.
static DRAINED: Condvar = Condvar::new();

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `LARP_PIECES_INDEX=1` (or `on`; opt-in, read once): a large buffer's
/// free runs are searched by blocks ([`Free`]) and a thread of the title's
/// under above-normal priority is raised while it holds the pieces' state
/// ([`held`]). Port of skuza-oss/vodka #1294 by marquezinii, GPL-3.0
/// ("perf(gpu): keep the submit thread from waiting behind a piece's
/// search"); upstream has no switch. One key for both halves: they aim at
/// the same wait (a submission's [`take`] behind the thread that makes and
/// ends pieces), so one A/B says what the pair gives. Off, the search
/// walks the runs and no priority is touched, as before.
fn index_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = index_asked(std::env::var("LARP_PIECES_INDEX").ok().as_deref());
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "pieces: free runs searched by blocks of {BLOCK} units, and a thread under above-normal priority raised to HIGHEST while it \
                 holds the pieces' state (LARP_PIECES_INDEX=1; port of skuza-oss/vodka #1294)"
            );
        }
        on
    })
}

/// Whether `LARP_PIECES_INDEX` holds a word that turns it on.
fn index_asked(text: Option<&str>) -> bool {
    matches!(text.map(|t| t.trim().to_ascii_lowercase()).as_deref(), Some("1" | "on"))
}

/// `THREAD_PRIORITY_ABOVE_NORMAL`, `THREAD_PRIORITY_HIGHEST` and
/// `THREAD_PRIORITY_ERROR_RETURN`.
const ABOVE_NORMAL: i32 = 1;
const HIGHEST: i32 = 2;
const NO_PRIORITY: i32 = 0x7fff_ffff;

/// What a thread at `priority` is raised to while it holds the pieces'
/// state, if it is raised: one under the threads that make the frame goes
/// above them.
fn raised_from(priority: i32) -> Option<i32> {
    (priority != NO_PRIORITY && priority < ABOVE_NORMAL).then_some(HIGHEST)
}

/// The calling thread raised while it holds the pieces' state
/// ([`raised_from`]), and put back where it was when this is dropped.
///
/// Every submission takes the state for the copies that wait ([`take`]),
/// on the title's submit thread, which is time critical. The title makes
/// and ends its buffers on threads under normal priority, which on the
/// console have processors of their own; on a host with no idle processor
/// such a thread is taken off its processor with the state held and stays
/// off while the frame's threads have work, and the submission stands
/// behind it. Windows gives a lock's holder nothing of its waiter's
/// priority. Sampled upstream on a 6C/12T host driving through the city:
/// the submit thread at this lock in 76 of 1494 samples, nine times in two
/// samples running (118 ms), its holder the title's thread below normal in
/// 50 of the 52 where the holder was sampled.
struct Raised(Option<i32>);

impl Raised {
    fn now() -> Raised {
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY};
        // SAFETY: the calling thread's pseudo-handle.
        unsafe {
            let was = GetThreadPriority(GetCurrentThread());
            match raised_from(was) {
                Some(to) if SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(to)).is_ok() => Raised(Some(was)),
                _ => Raised(None),
            }
        }
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        if let Some(was) = self.0 {
            use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY};
            // SAFETY: the calling thread's pseudo-handle.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(was)) };
        }
    }
}

/// The pieces' state held by a thread of the title's ([`held`]): the state
/// is let go first, then the thread goes back to its priority.
struct Held {
    state: std::sync::MutexGuard<'static, Option<State>>,
    _raised: Raised,
}

impl std::ops::Deref for Held {
    type Target = Option<State>;

    fn deref(&self) -> &Option<State> {
        &self.state
    }
}

impl std::ops::DerefMut for Held {
    fn deref_mut(&mut self) -> &mut Option<State> {
        &mut self.state
    }
}

/// The pieces' state for a thread that makes, fills, ends or releases a
/// piece, raised while it holds it ([`Raised`]) when [`index_on`].
fn held() -> Held {
    held_as(index_on())
}

/// [`held`], raised or not as `raise` says.
fn held_as(raise: bool) -> Held {
    let raised = if raise { Raised::now() } else { Raised(None) };
    Held { state: state(), _raised: raised }
}

/// `LARP_PIECES_STRIPES` (read once, on by default since 0.6.28).
fn striped() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::asked("LARP_PIECES_STRIPES").unwrap_or(true);
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                stripes = STRIPES,
                "pieces: the buffers' host copies found through a table of the thread's own stripe (LARP_PIECES_STRIPES)"
            );
        }
        on
    })
}

/// The equal tables of [`SHADOWS`] with `LARP_PIECES_STRIPES`: over the
/// title's eight recording threads and ours.
const STRIPES: usize = 16;

/// A table by slot under a lock of its own, on cache lines of its own.
#[repr(align(128))]
struct Stripe<T>(RwLock<Vec<Option<Arc<T>>>>);

/// The host copy object of each slot (an own buffer's in each of its
/// slots), read at every bind without the state's lock. One table, the
/// first; with `LARP_PIECES_STRIPES` all of them, equal, each thread reading
/// one: a reader writes its lock's count, and the recording threads then no
/// longer pass that line of memory between them at every bind (the copy's
/// own count of references they still do). A write (a buffer made or let
/// go) holds every table's lock at once
/// ([`write_all`]), so no thread sees a change another does not.
static SHADOWS: [Stripe<Shadow>; STRIPES] = [const { Stripe(RwLock::new(Vec::new())) }; STRIPES];

/// The tables in use: written all, where a route may turn the switch
/// (`crate::alternate`) too.
fn stripes() -> &'static [Stripe<Shadow>] {
    if striped() || crate::alternate::listed(crate::alternate::Switch::PiecesStripes) { &SHADOWS } else { &SHADOWS[..1] }
}

/// The tables a reader has its own among now: those in use, or the first alone
/// without the switch.
fn read_stripes() -> &'static [Stripe<Shadow>] {
    if crate::alternate::held(crate::alternate::Switch::PiecesStripes).unwrap_or_else(striped) { &SHADOWS } else { &SHADOWS[..1] }
}

/// The table of `tables` the calling thread reads: threads take them in
/// turn, each at its first ask.
fn own_stripe<T>(tables: &[Stripe<T>]) -> &Stripe<T> {
    if tables.len() == 1 {
        return &tables[0];
    }
    thread_local! {
        static MINE: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mut mine = MINE.get();
    if mine == usize::MAX {
        mine = NEXT.fetch_add(1, Relaxed) % STRIPES;
        MINE.set(mine);
    }
    &tables[mine % tables.len()]
}

/// What `slot` has in the calling thread's table of `tables`; None past the
/// table's end too.
fn read_slot<T>(tables: &[Stripe<T>], slot: usize) -> Option<Arc<T>> {
    own_stripe(tables).0.read().unwrap_or_else(|e| e.into_inner()).get(slot)?.clone()
}

/// Every table of [`SHADOWS`] in use, held for a write.
struct AllTables<'a, T>(Vec<std::sync::RwLockWriteGuard<'a, Vec<Option<Arc<T>>>>>);

/// Every table's lock, taken in their order. A reader holds one and asks
/// for no other.
fn write_all<T>(tables: &[Stripe<T>]) -> AllTables<'_, T> {
    AllTables(tables.iter().map(|t| t.0.write().unwrap_or_else(|e| e.into_inner())).collect())
}

impl<T> AllTables<'_, T> {
    /// `slots` slots, all empty.
    fn clear(&mut self, slots: usize) {
        for table in &mut self.0 {
            **table = (0..slots).map(|_| None).collect();
        }
    }

    fn set(&mut self, slot: usize, copy: Option<&Arc<T>>) {
        for table in &mut self.0 {
            if let Some(e) = table.get_mut(slot) {
                *e = copy.cloned();
            }
        }
    }
}

#[cfg(test)]
mod stripes_tests {
    use super::*;

    fn tables(n: usize, slots: usize) -> Vec<Stripe<u64>> {
        let tables: Vec<_> = (0..n).map(|_| Stripe(RwLock::new(Vec::new()))).collect();
        write_all(&tables).clear(slots);
        tables
    }

    /// Every table answers alike, one or sixteen, and a slot let go keeps
    /// no count of what it had.
    #[test]
    fn every_table_has_what_was_set() {
        for n in [1, STRIPES] {
            let tables = tables(n, 4);
            let copy = Arc::new(7u64);
            {
                let mut all = write_all(&tables);
                all.set(1, Some(&copy));
                all.set(2, Some(&copy));
                all.set(9, Some(&copy)); // past the end: nothing
            }
            assert_eq!(Arc::strong_count(&copy), 1 + 2 * n);
            for t in &tables {
                let t = t.0.read().unwrap();
                assert_eq!(t.iter().map(|e| e.as_deref().copied()).collect::<Vec<_>>(), [None, Some(7), Some(7), None]);
            }
            assert!(Arc::ptr_eq(&read_slot(&tables, 1).unwrap(), &copy));
            assert!(read_slot(&tables, 0).is_none() && read_slot(&tables, 9).is_none());
            {
                let mut all = write_all(&tables);
                all.set(1, None);
                all.set(2, None);
            }
            assert!(read_slot(&tables, 1).is_none());
            assert_eq!(Arc::strong_count(&copy), 1);
        }
    }

    /// A thread reads the same table at every ask, and threads that ask
    /// together read more than one.
    #[test]
    fn threads_read_tables_of_their_own() {
        let tables = tables(STRIPES, 1);
        let at: std::collections::BTreeSet<usize> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        let mine = std::ptr::from_ref(own_stripe(&tables)) as usize;
                        assert_eq!(std::ptr::from_ref(own_stripe(&tables)) as usize, mine);
                        mine
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(at.len() > 1, "{at:?}");
        assert_eq!(size_of::<Stripe<u64>>() % 128, 0);
    }

    /// A change seen by one thread is seen by every thread asked after it:
    /// the threads read a number that only grows, and what one read is
    /// never above what another reads later.
    #[test]
    fn no_thread_sees_a_change_another_does_not() {
        let tables = tables(STRIPES, 1);
        write_all(&tables).set(0, Some(&Arc::new(0)));
        let seen = AtomicU64::new(0);
        std::thread::scope(|s| {
            for _ in 0..7 {
                s.spawn(|| {
                    loop {
                        let before = seen.load(Ordering::SeqCst);
                        let now = *read_slot(&tables, 0).unwrap();
                        seen.fetch_max(now, Ordering::SeqCst);
                        assert!(now >= before, "{now} after {before}");
                        if now == 5000 {
                            break;
                        }
                    }
                });
            }
            for n in 1..=5000u64 {
                write_all(&tables).set(0, Some(&Arc::new(n)));
            }
        });
    }
}

fn slot_of(address: u64) -> u32 {
    ((address - RANGE[0].load(Relaxed)) / LARGE) as u32
}

fn slot_address(slot: u32) -> u64 {
    RANGE[0].load(Relaxed) + u64::from(slot) * LARGE
}

impl State {
    /// The piece holding `address`.
    fn at(&self, address: u64) -> Option<(&u64, &Piece)> {
        self.pieces.range(..=address).next_back().filter(|(a, p)| address < **a + p.len.max(UNIT))
    }

    /// Live pieces whose system range meets `[a, b)`, by address.
    fn meeting(&self, a: usize, b: usize) -> Vec<u64> {
        let mut found = Vec::new();
        for part in a / REACH..=(b.max(a + 1) - 1) / REACH {
            let Some(there) = self.by_system.get(&part) else { continue };
            found.extend(there.iter().copied().filter(|address| self.pieces.get(address).is_some_and(|p| p.meets(a, b))));
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// What waited for submissions that have now finished is free again.
    /// Returns detached buffers/spans so the caller drops them outside `STATE`.
    fn settle(&mut self) -> Vec<SettledDrop> {
        let finished = crate::host::submissions().1;
        let mut dropped = Vec::new();
        while self.resting.front().is_some_and(|r| r.0 <= finished) {
            let Some((_, rest)) = self.resting.pop_front() else { break };
            add(SETTLED, 1);
            match rest {
                Rest::Units(slot, first, n, span) => {
                    if let Some(free) = self.buffers.get_mut(&slot).and_then(|b| b.free.as_mut()) {
                        free.give(first, n);
                    }
                    if let Some(span) = span {
                        dropped.push(SettledDrop::Span(span));
                    }
                }
                Rest::Own(slot) => {
                    if let Some(b) = self.buffers.remove(&slot) {
                        let mut shadows = write_all(stripes());
                        for s in slot..slot + b.slots {
                            self.taken[s as usize] = false;
                            shadows.set(s as usize, None);
                        }
                        // Views staged there answer no more.
                        let start = slot_address(slot);
                        crate::descriptor::stage::changed(start, start + u64::from(b.slots) * LARGE);
                        // Lists not yet run that still hold the host copy
                        // keep the buffer; drop outside `STATE`.
                        dropped.push(SettledDrop::Buffer(b));
                    }
                }
            }
        }
        NEXT_REST.store(self.resting.front().map_or(u64::MAX, |r| r.0), Ordering::Release);
        dropped
    }

    /// The first run of `n` free slots.
    fn free_slots(&self, n: u32) -> Option<u32> {
        let mut run = 0;
        for (i, &t) in self.taken.iter().enumerate() {
            run = if t { 0 } else { run + 1 };
            if run == n {
                return Some(i as u32 + 1 - n);
            }
        }
        None
    }

    /// A buffer of `slots` slots, `size` bytes, its host copy over its
    /// slots' addresses; `large` with all its units free.
    fn new_buffer(&mut self, slots: u32, size: u64, large: bool) -> Option<u32> {
        if self.taken.is_empty() {
            self.taken = vec![false; (RANGE[1].load(Relaxed) / LARGE) as usize];
        }
        let Some(slot) = self.free_slots(slots) else {
            add(NO_SLOT, 1);
            said_once(&SAID_SLOTS, "pieces: their address range is full; buffers made from now on are served from title memory (said once; counted)");
            return None;
        };
        let host = crate::host::host()?;
        // A large buffer is a reserved one where the host can (module
        // comment): in the common state, as a committed one is.
        let sparse = if large {
            let sparse = crate::sparse::Sparse::new(
                size,
                CHUNK,
                windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATE_COMMON,
                crate::sparse::Class::Geometry,
            );
            if sparse.is_none() {
                crate::sparse::whole(crate::sparse::Class::Geometry);
            }
            sparse
        } else {
            None
        };
        let resource = match &sparse {
            Some(s) => {
                crate::host::note_buffer("streamed geometry's pieces, reserved", s.resource(), size);
                Some(s.resource().clone())
            }
            None => host.uav_buffer(crate::hostmem::Pool::Geometry, size),
        };
        let Some(resource) = resource else {
            add(NO_BUFFER, 1);
            said_once(&SAID_BUFFER, "pieces: no buffer on the card for more pieces; buffers made from now on are served from title memory (said once; counted)");
            return None;
        };
        let start = slot_address(slot);
        crate::host::name(&resource, || {
            format!("pieces {start:#x}+{size:#x}, {}", if large { "large" } else { "a piece's own" })
        });
        let shadow = Arc::new(Shadow::pieces(resource.clone(), start, size));
        {
            let mut shadows = write_all(stripes());
            for s in slot..slot + slots {
                self.taken[s as usize] = true;
                shadows.set(s as usize, Some(&shadow));
            }
            crate::descriptor::stage::changed(start, start + u64::from(slots) * LARGE);
        }
        let free = large.then(|| Free::whole(UNITS, index_on()));
        self.buffers.insert(slot, Buffer { resource, slots, free, sparse });
        if large {
            self.large_made += 1;
            add(LARGE_MADE, 1);
        } else {
            self.own_made += 1;
            add(OWN_MADE, 1);
        }
        Some(slot)
    }

    /// Room for a piece of `len` bytes: its slot and offset, and the chunks
    /// it holds of a reserved buffer. `None` too (counted with no buffer)
    /// where the card has no memory for a chunk it needs.
    fn room(&mut self, len: u64) -> Option<(u32, u64, Option<crate::sparse::Span>)> {
        if len > OWN {
            let size = (len + TAIL).next_multiple_of(1 << 16);
            let slot = self.new_buffer(size.div_ceil(LARGE) as u32, size, false)?;
            return Some((slot, 0, None));
        }
        let n = (len / UNIT) as u32;
        let mut found = None;
        for (&slot, b) in &mut self.buffers {
            let Some(free) = b.free.as_mut() else { continue };
            if let Some(first) = free.take(n) {
                found = Some((slot, first));
                break;
            }
        }
        let (slot, first) = match found {
            Some(found) => found,
            None => {
                let slot = self.new_buffer(1, LARGE, true)?;
                let free = self.buffers.get_mut(&slot)?.free.as_mut()?;
                (slot, free.take(n)?)
            }
        };
        let offset = u64::from(first) * UNIT;
        let b = self.buffers.get_mut(&slot)?;
        let span = match &b.sparse {
            Some(sparse) => match sparse.span(offset, len) {
                Some(span) => Some(span),
                None => {
                    if let Some(free) = b.free.as_mut() {
                        free.give(first, n);
                    }
                    add(NO_BUFFER, 1);
                    return None;
                }
            },
            None => None,
        };
        Some((slot, offset, span))
    }

    /// The piece at `address` is released: its space rests until the
    /// submissions started now have finished, and the staged views' entries
    /// of the views the title made of it end
    /// (`crate::descriptor::stage::left`).
    fn release(&mut self, address: u64) {
        let Some(p) = self.pieces.remove(&address) else { return };
        crate::descriptor::stage::left(address, address + p.len.max(1));
        if p.asked {
            crate::meshcuts::left(address, address + p.len.max(1));
        }
        if p.cut {
            self.cut_bytes = self.cut_bytes.saturating_sub(p.len);
        }
        moved(address, p.len);
        for part in p.system / REACH..=(p.system + p.used.max(1) - 1) / REACH {
            if let Some(there) = self.by_system.get_mut(&part) {
                there.retain(|&a| a != address);
                if there.is_empty() {
                    self.by_system.remove(&part);
                }
            }
        }
        if self.by_object.get(&p.object) == Some(&address) {
            self.by_object.remove(&p.object);
        }
        let started = crate::host::submissions().0;
        let own = self.buffers.get(&p.slot).is_some_and(|b| b.free.is_none());
        let rest = if own { Rest::Own(p.slot) } else { Rest::Units(p.slot, (p.offset / UNIT) as u32, (p.len / UNIT) as u32, p.span) };
        self.resting.push_back((started, rest));
        NEXT_REST.store(self.resting.front().map_or(u64::MAX, |r| r.0), Ordering::Release);
        // What was made of its bytes goes with it.
        for cut in p.cuts {
            self.release(cut);
        }
    }

    /// `len` bytes of upload memory, cut from the current upload buffer, or
    /// what must be made first. `made`, memory made for an earlier `Want`
    /// of the same `len`: a buffer of its own is taken; an upload buffer
    /// replaces the current one only if that still lacks room. What is not
    /// used any more (the made buffer, or the one it replaced) is handed
    /// back, to be let go after the lock.
    fn cut(&mut self, len: u64, made: Option<Made>) -> Result<(Cut, Option<Made>), Want> {
        if len > OWN_UPLOAD {
            return match made {
                Some(Made::Own(buffer, data)) => Ok(((buffer, 0, data), None)),
                _ => Err(Want::Own(len)),
            };
        }
        let len16 = len.next_multiple_of(16);
        let spare = if self.upload.as_ref().is_none_or(|a| a.used + len16 > UPLOAD) {
            match made {
                Some(Made::Upload(a)) => self.upload.replace(a).map(Made::Upload),
                _ => return Err(Want::Upload),
            }
        } else {
            made
        };
        let a = self.upload.as_mut().ok_or(Want::Upload)?;
        let at = a.used;
        a.used += len16;
        // SAFETY: inside the upload buffer's mapping (`UPLOAD` bytes).
        Ok(((a.buffer.clone(), at, unsafe { a.data.add(at as usize) }), spare))
    }
}

/// Upload memory a cut lacks ([`State::cut`]): a buffer of its own of that
/// many bytes, or a new upload buffer.
enum Want {
    Own(u64),
    Upload,
}

/// Upload memory made for a [`Want`], with no lock held ([`make_upload`]).
enum Made {
    Own(ID3D12Resource, *mut u8),
    Upload(Upload),
}

/// A cut of upload memory: the buffer, the offset in it, where the CPU
/// writes the bytes.
type Cut = (ID3D12Resource, u64, *mut u8);

/// The upload memory `want` asks for. Called with no lock held: a creation
/// is a driver call.
fn make_upload(want: Want) -> Option<Made> {
    let host = crate::host::host()?;
    Some(match want {
        Want::Own(len) => {
            let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, len)?;
            Made::Own(buffer, data)
        }
        Want::Upload => {
            let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, UPLOAD)?;
            crate::host::name(&buffer, || "the pieces' upload memory".into());
            Made::Upload(Upload { buffer, data, used: 0 })
        }
    })
}

/// `len` bytes of upload memory: the buffer, the offset in it, where the
/// CPU writes them. `STATE` protects the table only: memory to be made (a
/// new upload buffer, or a buffer of its own over [`OWN_UPLOAD`]) is made
/// with the lock let go ([`make_upload`]), so that a submission's [`take`]
/// is not held up by a creation; then the lock is taken again and the cut
/// made with the new memory, which replaces the current buffer only if that
/// still lacks room (another cut may have made one meanwhile; the spare is
/// let go after the lock).
fn upload(len: u64) -> Option<Cut> {
    let want = {
        let mut g = state();
        match g.get_or_insert_with(State::default).cut(len, None) {
            Ok((cut, _)) => return Some(cut),
            Err(want) => want,
        }
    };
    let made = make_upload(want)?;
    let mut g = state();
    let (cut, spare) = g.get_or_insert_with(State::default).cut(len, Some(made)).ok()?;
    drop(g);
    drop(spare);
    Some(cut)
}

/// Units a block of [`Free::longest`] covers.
const BLOCK: u32 = 4096;

/// A large buffer's free units: runs by their first unit (first unit →
/// units, apart), and, when `indexed` ([`index_on`]), of each [`BLOCK`] of
/// units the longest run that starts in it.
///
/// Port of skuza-oss/vodka #1294 by marquezinii, GPL-3.0. A piece takes
/// the first run that has its units, and the runs before that one are what
/// is left between older pieces: too short for most. Walking them all,
/// under the pieces' lock, was most of what the thread that makes a piece
/// did while a submission stood at that lock ([`take`]): sampled upstream
/// on a 6C/12T host driving through the city, the title's submit thread
/// stood there in 5% of the samples, and the thread holding the lock was
/// in this walk in 21 of 52 of them. With the longest run of each block
/// known, the blocks with none long enough are skipped and the first run
/// found is the same one. Not indexed (the default here), the runs are
/// walked from the first as before and `longest` stays empty.
#[derive(Debug, Default, PartialEq, Eq)]
struct Free {
    runs: BTreeMap<u32, u32>,
    longest: Vec<u32>,
    indexed: bool,
}

impl Free {
    /// `units` units, all free.
    fn whole(units: u32, indexed: bool) -> Free {
        let longest = if indexed { vec![0; units.div_ceil(BLOCK) as usize] } else { Vec::new() };
        let mut free = Free { runs: BTreeMap::new(), longest, indexed };
        free.insert(0, units);
        free
    }

    fn insert(&mut self, first: u32, len: u32) {
        self.runs.insert(first, len);
        if !self.indexed {
            return;
        }
        let block = (first / BLOCK) as usize;
        if block >= self.longest.len() {
            self.longest.resize(block + 1, 0);
        }
        self.longest[block] = self.longest[block].max(len);
    }

    fn remove(&mut self, first: u32) -> Option<u32> {
        let len = self.runs.remove(&first)?;
        if !self.indexed {
            return Some(len);
        }
        let block = first / BLOCK;
        if self.longest[block as usize] == len {
            let from = block * BLOCK;
            self.longest[block as usize] =
                self.runs.range(from..).take_while(|&(&at, _)| at - from < BLOCK).map(|(_, &len)| len).max().unwrap_or(0);
        }
        Some(len)
    }

    /// `n` units from the first free run that has them.
    fn take(&mut self, n: u32) -> Option<u32> {
        let from = if self.indexed { self.longest.iter().position(|&len| len >= n)? as u32 * BLOCK } else { 0 };
        let (&first, &len) = self.runs.range(from..).find(|&(_, &len)| len >= n)?;
        self.remove(first);
        if len > n {
            self.insert(first + n, len - n);
        }
        Some(first)
    }

    /// Units `[first, first + n)` free again, joined with their neighbours.
    fn give(&mut self, mut first: u32, mut n: u32) {
        if let Some((&a, &len)) = self.runs.range(..first).next_back()
            && a + len == first
        {
            self.remove(a);
            first = a;
            n += len;
        }
        if let Some(len) = self.remove(first + n) {
            n += len;
        }
        self.insert(first, n);
    }
}

static SAID_SLOTS: std::sync::Once = std::sync::Once::new();
static SAID_BUFFER: std::sync::Once = std::sync::Once::new();
static SAID_UPLOAD: std::sync::Once = std::sync::Once::new();

fn said_once(once: &'static std::sync::Once, text: &'static str) {
    once.call_once(|| tracing::warn!("{text}"));
}

/// The title creates buffer object `object` (its vtable `vtable`, bind
/// `bind`) over `len` bytes of memory at `system` (`gbuf_create_resource`,
/// replaced by the front end). Memory in the arena gets a piece: its
/// address, which the object's +0x38 holds from now on, its bytes as they
/// are now on their way up. None for memory outside the arena, and
/// (counted) when the card or the range has no room: the buffer is then
/// served from title memory as any other.
pub fn make(object: usize, vtable: usize, system: usize, len: usize, bind: u16) -> Option<u64> {
    if RANGE[1].load(Relaxed) == 0 {
        return None;
    }
    if !crate::pager::in_arena(system, len.max(1)) {
        // The object was made before, over memory in the arena, and not
        // ended since: that piece is not its any more.
        if let Some(s) = held().as_mut()
            && let Some(old) = s.by_object.get(&object).copied()
        {
            s.release(old);
            add(REMADE, 1);
        }
        return None;
    }
    let _zone = larp_tracy::zone!("pieces: made");
    #[cfg(feature = "diagnostics")]
    let began = std::time::Instant::now();
    let kind = kind_of(vtable);
    let plen = (len as u64).max(1).next_multiple_of(UNIT);
    let settled_drop;
    let (address, id) = {
        let mut g = held();
        let s = g.get_or_insert_with(State::default);
        settled_drop = s.settle();
        // The same object made again with no end between: its piece is
        // not the title's any more.
        if let Some(&old) = s.by_object.get(&object) {
            s.release(old);
            add(REMADE, 1);
        }
        let meeting = s.meeting(system, system + len.max(1));
        let over = !meeting.is_empty();
        if over {
            add(OVER_LIVE, 1);
            let twice: usize = meeting
                .iter()
                .filter_map(|a| s.pieces.get(a))
                .map(|p| (system + len).min(p.system + p.used).saturating_sub(system.max(p.system)))
                .max()
                .unwrap_or(0);
            add(OVER_BYTES, twice as u64);
            #[cfg(feature = "diagnostics")]
            for old in &meeting {
                if let Some(p) = s.pieces.get(old) {
                    made_over(*old, p, s.next_id, object, vtable, system, len, bind);
                }
            }
        }
        let Some((slot, offset, span)) = s.room(plen) else {
            add(REFUSED, 1);
            return None;
        };
        let address = slot_address(slot) + offset;
        s.next_id += 1;
        let id = s.next_id;
        s.pieces.insert(
            address,
            Piece {
                id,
                slot,
                offset,
                len: plen,
                system,
                used: len,
                object,
                bind,
                kind,
                written: false,
                asked: false,
                changes: 0,
                cuts: Vec::new(),
                cut: false,
                span,
                #[cfg(feature = "diagnostics")]
                bound: false,
            },
        );
        for part in system / REACH..=(system + len.max(1) - 1) / REACH {
            s.by_system.entry(part).or_default().push(address);
        }
        s.by_object.insert(object, address);
        moved(address, plen);
        (address, id)
    };
    if !settled_drop.is_empty() {
        crate::host::reap_now(0, settled_drop);
    }
    add(MADE + kind as usize, 1);
    #[cfg(feature = "diagnostics")]
    made_bind(bind, kind, vtable);
    go_up(address, id, system, len, 0);
    add(MADE_BYTES, len as u64);
    #[cfg(feature = "diagnostics")]
    add(MADE_US, began.elapsed().as_micros() as u64);
    Some(address)
}

/// The piece made at `address` was not used after all (the title's
/// creation failed after it): released at once.
pub fn unmade(address: u64) {
    let mut g = held();
    if let Some(s) = g.as_mut() {
        s.release(address);
    }
}

/// The title ends buffer object `object`, whose memory is at `system`
/// (`gbuf_release`, before it runs): its piece is released. An object in
/// the arena with no piece is counted (one refused a piece, or one over a
/// piece's address: the compute graph's).
pub fn ended(object: usize, system: usize) {
    if RANGE[1].load(Relaxed) == 0 {
        return;
    }
    crate::list::thin::released();
    let mut g = held();
    let Some(s) = g.as_mut() else { return };
    match s.by_object.get(&object).copied() {
        Some(address) => {
            s.release(address);
            add(ENDED, 1);
        }
        None if crate::pager::in_arena(system, 1) => add(ENDED_NO_PIECE, 1),
        None => {}
    }
}

/// The live piece a view of the title's lies in, for what is made of the
/// view's bytes ([`source`]): it stands while the piece is that one, with
/// those bytes.
pub(crate) struct Source {
    piece: u64,
    id: u64,
    changes: u32,
    /// The view's bytes in the system copy, those of them the piece's buffer
    /// uses.
    system: usize,
    len: usize,
    last: bool,
}

impl Source {
    /// Whether the bytes are the title's last there: of a buffer it does not
    /// fill again (a vertex copy) and no program was declared to write.
    pub(crate) fn last(&self) -> bool {
        self.last
    }

    /// The bytes, read from the system copy; none where they cannot be.
    pub(crate) fn bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = vec![0; self.len];
        crate::host::read_title(self.system as *const u8, &mut bytes).then_some(bytes)
    }

    fn stands(&self, s: &State) -> bool {
        s.pieces.get(&self.piece).is_some_and(|p| p.id == self.id && p.changes == self.changes)
    }
}

/// The live piece the title's view `[address, address + len)` begins in, if
/// there is one; from now on `crate::meshcuts` is told when it goes or its
/// bytes change.
pub(crate) fn source(address: u64, len: u64) -> Option<Source> {
    let mut g = held();
    let s = g.as_mut()?;
    let piece = *s.at(address)?.0;
    let p = s.pieces.get_mut(&piece)?;
    p.asked = true;
    let at = (address - piece) as usize;
    Some(Source {
        piece,
        id: p.id,
        changes: p.changes,
        system: p.system + at,
        len: p.used.saturating_sub(at).min(usize::try_from(len).unwrap_or(usize::MAX)),
        last: p.kind != Kind::VertexCopy && !p.written && !p.cut,
    })
}

/// Runs `note` with the pieces' state held, if `source` still stands: what
/// it notes is then taken back when the piece goes or its bytes change
/// (`crate::meshcuts::left`), and never after it.
pub(crate) fn while_standing(source: &Source, note: impl FnOnce()) -> bool {
    let g = held();
    let stands = g.as_ref().is_some_and(|s| source.stands(s));
    if stands {
        note();
    }
    stands
}

/// What became of bytes made of a piece's ([`add_cut`]).
pub(crate) enum Added {
    Made,
    /// The piece they were made of went, or its bytes changed.
    Gone,
    /// No room on the card, or none under the most.
    NoRoom,
}

/// A piece of the layer's own for `bytes`, made of the bytes of `source`:
/// they go up ahead of the next submission, and `note` is told their address
/// with the pieces' state held, while `source` stands. It is released with
/// the piece it was made of. The pieces of the layer's own take `most` bytes
/// together at the most.
pub(crate) fn add_cut(source: &Source, bytes: &[u8], most: u64, note: impl FnOnce(u64)) -> Added {
    let len = (bytes.len() as u64).max(1).next_multiple_of(UNIT);
    let settled_drop;
    let (address, id) = {
        let mut g = held();
        let Some(s) = g.as_mut() else { return Added::Gone };
        settled_drop = s.settle();
        if !source.stands(s) {
            return Added::Gone;
        }
        if s.cut_bytes + len > most {
            return Added::NoRoom;
        }
        let Some((slot, offset, span)) = s.room(len) else { return Added::NoRoom };
        let address = slot_address(slot) + offset;
        s.next_id += 1;
        let id = s.next_id;
        s.pieces.insert(
            address,
            Piece {
                id,
                slot,
                offset,
                len,
                // (of no buffer object, and with no system copy: found by its address alone)
                system: 0,
                used: 0,
                object: 0,
                bind: 0,
                kind: Kind::Other,
                written: false,
                asked: false,
                changes: 0,
                cuts: Vec::new(),
                cut: true,
                span,
                #[cfg(feature = "diagnostics")]
                bound: false,
            },
        );
        s.cut_bytes += len;
        if let Some(p) = s.pieces.get_mut(&source.piece) {
            p.cuts.push(address);
        }
        (address, id)
    };
    if !settled_drop.is_empty() {
        crate::host::reap_now(0, settled_drop);
    }
    // (memory of ours, read as the title's is)
    if !go_up(address, id, bytes.as_ptr() as usize, bytes.len(), 0) {
        return Added::NoRoom;
    }
    // Any list that takes the address from the note on goes after the copy: a submission takes
    // the copies queued before it ([`take`]).
    if while_standing(source, || note(address)) { Added::Made } else { Added::Gone }
}

/// `LARP_PIECES_ZERO_UNREAD` (off): a piece whose system copy could not be
/// read goes up as zeros. Read at the first such piece.
fn zero_unread() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_PIECES_ZERO_UNREAD");
        tracing::info!(
            target: "larp_gpu::host",
            "pieces: a system copy could not be read; its bytes go up {} (LARP_PIECES_ZERO_UNREAD)",
            if on { "as zeros" } else { "as the upload memory had them" }
        );
        on
    })
}

/// Upload memory `into` whose title bytes could not be read: zeros with
/// `zero`, or left with what an earlier copy of other bytes put there, and
/// what was read before the failure (skuza-oss/vodka a9ddea7).
fn unread(into: &mut [u8], zero: bool) {
    if zero {
        into.fill(0);
    }
}

#[cfg(test)]
mod unread_tests {
    #[test]
    fn an_unread_piece_goes_up_as_zeros_only_with_the_switch() {
        let mut upload = [7u8; 32];
        super::unread(&mut upload, false);
        assert_eq!(upload, [7; 32]);
        super::unread(&mut upload, true);
        assert_eq!(upload, [0; 32]);
    }
}

/// `len` bytes of the system copy at `system` go up to `at` bytes into the
/// piece `id` at `address`, queued for the next submission; dropped if the
/// piece is gone by then. Whether they were queued.
fn go_up(address: u64, id: u64, system: usize, len: usize, at: u64) -> bool {
    if len == 0 {
        return true;
    }
    wait_for_room(len as u64);
    let upload = upload(len as u64);
    let Some((buffer, offset, data)) = upload else {
        add(NO_UPLOAD, 1);
        said_once(&SAID_UPLOAD, "pieces: no upload memory; a piece's bytes did not go up (said once; counted)");
        release_room(state(), len as u64);
        return false;
    };
    // SAFETY: the upload memory cut for these `len` bytes.
    let into = unsafe { std::slice::from_raw_parts_mut(data, len) };
    if !crate::host::read_title(system as *const u8, into) {
        add(UNREADABLE, 1);
        unread(into, zero_unread());
    }
    let mut g = held();
    let s = g.get_or_insert_with(State::default);
    let Some(to) = s.pieces.get(&address).filter(|p| p.id == id).and_then(|p| Some((s.buffers.get(&p.slot)?.resource.clone(), p.offset)))
    else {
        release_room(g, len as u64);
        return false;
    };
    let (to, offset_in) = to;
    s.copies.push(crate::host::CopyUp {
        class: crate::host::CopyClass::Pieces,
        to,
        from: buffer,
        offset,
        at: offset_in + at,
        len: len as u64,
    });
    HAS_COPIES.store(true, Ordering::Release);
    true
}

/// Waits, if upload bytes over the bound wait for a submission, until one
/// took them or a making gave its room back (at most a second, counted);
/// then reserves `len` with them until its copy is taken ([`take`]) or the
/// making gives it back ([`release_room`]).
fn wait_for_room(len: u64) {
    let mut g = state();
    let busy = |g: &Option<State>| g.as_ref().is_some_and(|s| s.bytes > 0 && s.bytes + len > MOST);
    if busy(&g) {
        add(WAITS, 1);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while busy(&g) {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                add(WAIT_TIMEOUTS, 1);
                break;
            }
            g = DRAINED.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
    g.get_or_insert_with(State::default).bytes += len;
}

/// Gives back `len` reserved bytes whose copy was not queued, under the
/// state `g` holds, and wakes makings waiting for room once it is let go.
fn release_room<G: std::ops::DerefMut<Target = Option<State>>>(mut g: G, len: u64) {
    if let Some(s) = g.as_mut() {
        s.bytes = s.bytes.saturating_sub(len);
        drop(g);
        DRAINED.notify_all();
    }
}

/// The copies waiting for the submission about to start (`Host::pieces_send`,
/// ahead of its lists).
pub(crate) fn take() -> Vec<crate::host::CopyUp> {
    if !HAS_COPIES.load(Ordering::Acquire)
        && NEXT_REST.load(Ordering::Acquire) > crate::host::submissions().1
    {
        return Vec::new();
    }
    let mut g = state();
    let Some(s) = g.as_mut() else { return Vec::new() };
    let settled_drop = s.settle();
    let copies = std::mem::take(&mut s.copies);
    HAS_COPIES.store(false, Ordering::Release);
    // Only the queued copies' bytes: room reserved by makings still reading
    // their bytes stays counted until they queue or give it back.
    let queued: u64 = copies.iter().map(|c| c.len).sum();
    s.bytes = s.bytes.saturating_sub(queued);
    drop(g);
    if !settled_drop.is_empty() {
        crate::host::reap_now(0, settled_drop);
    }
    if !copies.is_empty() {
        DRAINED.notify_all();
    }
    copies
}

/// Port of larpcity/larp #6855's tests (ExzoTikStyle): the room reserved
/// by makings not yet queued survives a submission, and giving room back
/// wakes a making waiting for it.
#[cfg(test)]
mod room_tests {
    use super::*;

    /// The process-wide state swapped for an empty one for one test, and
    /// back after it.
    struct Own(Option<State>, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl Own {
        fn new() -> Own {
            static ONE: Mutex<()> = Mutex::new(());
            let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            Own(state().replace(State::default()), one)
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            let ours = std::mem::replace(&mut *state(), self.0.take());
            HAS_COPIES.store(state().as_ref().is_some_and(|s| !s.copies.is_empty()), Ordering::Release);
            drop(ours);
        }
    }

    fn bytes() -> u64 {
        state().as_ref().map_or(0, |s| s.bytes)
    }

    /// A piece of `used` bytes at `address`, put there by hand: no buffer on
    /// the card. `cut`: one of the layer's own.
    fn put(address: u64, id: u64, kind: Kind, used: usize, cut: bool) {
        let mut g = state();
        let s = g.get_or_insert_with(State::default);
        let len = (used as u64).next_multiple_of(UNIT);
        s.cut_bytes += if cut { len } else { 0 };
        s.pieces.insert(
            address,
            Piece {
                id,
                slot: 0,
                offset: 0,
                len,
                system: if cut { 0 } else { 0x10_0000 },
                used: if cut { 0 } else { used },
                object: 0,
                bind: 0,
                kind,
                written: false,
                asked: false,
                changes: 0,
                cuts: Vec::new(),
                cut,
                span: None,
                #[cfg(feature = "diagnostics")]
                bound: false,
            },
        );
    }

    /// What is made of a piece's bytes stands while the piece has them, and
    /// goes with it (`crate::meshcuts`).
    #[test]
    fn what_is_made_of_a_piece_goes_with_it() {
        let _own = Own::new();
        put(0x4000, 1, Kind::Placed, 1000, false);
        put(0x9000, 2, Kind::Other, 512, true);
        put(0xa000, 3, Kind::VertexCopy, 100, false);
        let view = source(0x4100, 600).unwrap();
        assert!(view.last() && view.len == 600 && view.system == 0x10_0100);
        assert_eq!(source(0x4300, 600).unwrap().len, 1000 - 0x300, "what the buffer uses of it");
        assert!(!source(0xa000, 100).unwrap().last(), "the title fills it again");
        assert!(!source(0x9000, 100).unwrap().last(), "one of ours");
        assert!(source(0x5000, 16).is_none(), "nothing there");
        let mut noted = 0;
        assert!(while_standing(&view, || noted += 1));
        // Cut, and then written by a program: twice said, once changed.
        state().as_mut().unwrap().pieces.get_mut(&0x4000).unwrap().cuts.push(0x9000);
        gpu_written(0x4000, 4);
        gpu_written(0x4000, 4);
        assert!(!while_standing(&view, || noted += 1));
        let written = source(0x4100, 600).unwrap();
        assert!(!written.last() && while_standing(&written, || noted += 1));
        assert_eq!(noted, 2);
        state().as_mut().unwrap().release(0x4000);
        assert!(!while_standing(&written, || noted += 1));
        let there = [0x4000u64, 0x9000, 0xa000].map(|a| state().as_ref().unwrap().pieces.contains_key(&a));
        assert_eq!(there, [false, false, true]);
        assert_eq!(state().as_ref().unwrap().cut_bytes, 0);
    }

    #[test]
    fn a_submission_keeps_room_reserved_by_makings_not_yet_queued() {
        let _own = Own::new();
        wait_for_room(37);
        wait_for_room(19);
        HAS_COPIES.store(true, Ordering::Release);
        assert!(take().is_empty());
        assert_eq!(bytes(), 56);
        release_room(state(), 19);
        assert_eq!(bytes(), 37);
        release_room(state(), 37);
        assert_eq!(bytes(), 0);
    }

    #[test]
    fn giving_room_back_wakes_a_making_waiting_for_it() {
        let _own = Own::new();
        wait_for_room(37);
        wait_for_room(MOST - 37);
        // Holding the state until the wait starts: no notification is lost.
        let mut g = state();
        let cancel = std::thread::spawn(|| release_room(state(), MOST - 37));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while g.as_ref().unwrap().bytes == MOST {
            let left = until.saturating_duration_since(std::time::Instant::now());
            let (next, result) = DRAINED.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner());
            g = next;
            assert!(!result.timed_out(), "giving room back did not signal DRAINED");
        }
        assert_eq!(g.as_ref().unwrap().bytes, 37);
        drop(g);
        cancel.join().unwrap();
        release_room(state(), 37);
        assert_eq!(bytes(), 0);
    }
}

/// The title finished writing a vertex copy whose vertex buffer uses `len`
/// bytes at `system` (`crate::streamed::filled`): those bytes of its pieces
/// go up again.
pub(crate) fn filled(system: usize, len: usize) {
    if RANGE[1].load(Relaxed) == 0 || len == 0 {
        return;
    }
    let found: Vec<(u64, u64, usize, usize, u64)> = {
        let mut g = held();
        let Some(s) = g.as_mut() else { return };
        let (a, b) = (system, system + len);
        let meeting = s.meeting(a, b);
        meeting
            .into_iter()
            .filter_map(|address| {
                let p = s.pieces.get_mut(&address)?;
                moved(address, p.len);
                #[cfg(feature = "diagnostics")]
                if p.bound {
                    add(FILLED_BOUND, 1);
                    p.bound = false;
                }
                let from = a.max(p.system);
                let to = b.min(p.system + p.used);
                p.changed(address);
                (to > from).then(|| (address, p.id, from, to - from, (from - p.system) as u64))
            })
            .collect()
    };
    if found.is_empty() {
        add(FILLS_NO_PIECE, 1);
    }
    for (address, id, from, n, at) in found {
        go_up(address, id, from, n, at);
        add(FILLS, 1);
        add(FILL_BYTES, n as u64);
    }
}

/// The streaming allocator takes the memory `[system, system + len)` back
/// (`crate::pager`): the pieces whose system copies meet it are released.
pub(crate) fn released(system: usize, len: usize) {
    if RANGE[1].load(Relaxed) == 0 {
        return;
    }
    let mut g = held();
    let Some(s) = g.as_mut() else { return };
    for address in s.meeting(system, system + len.max(1)) {
        s.release(address);
        add(RELEASED, 1);
    }
}

/// The host copy object of the buffer that holds `address`, a piece's
/// address (`crate::shadow` `found`, before anything else); None outside the
/// range or in a slot with no buffer.
#[track_caller]
pub(crate) fn answer(address: u64) -> Option<Arc<Shadow>> {
    if !holds(address, 1) {
        return None;
    }
    let shadow = read_slot(read_stripes(), slot_of(address) as usize);
    #[cfg(feature = "diagnostics")]
    {
        ANSWERED.note(std::panic::Location::caller(), 1);
        if let Some(s) = state().as_mut()
            && let Some(address) = s.at(address).map(|(a, _)| *a)
            && let Some(p) = s.pieces.get_mut(&address)
        {
            p.bound = true;
        }
    }
    shadow
}

/// Diagnostics: an address of the arena reached the card with no piece
/// behind it (`crate::shadow` `found`): answered as any title memory, and
/// counted with its asker.
#[cfg(feature = "diagnostics")]
pub(crate) fn arena_asked(address: u64, at: &'static std::panic::Location<'static>) {
    ARENA_ASKERS.note(at, 1);
    let mut first = FIRST_ARENA.lock().unwrap_or_else(|e| e.into_inner());
    if first.len() < 8 && !first.contains(&(address >> 16)) {
        first.push(address >> 16);
    }
}

/// The system copy of piece address `address`: where the CPU finds the
/// bytes the piece was made from. None for an address with no live piece.
pub fn system(address: u64) -> Option<u64> {
    if !holds(address, 1) {
        return None;
    }
    let g = state();
    let (a, p) = g.as_ref()?.at(address)?;
    Some(p.system as u64 + (address - a))
}

/// Who reads at an address it was given ([`readable`]).
#[derive(Clone, Copy)]
pub(crate) enum Reader {
    /// A fill of constants or of a list's scratch memory (`HostList::defer_fill`).
    Fill = 0,
    /// A table's constant view off 256 bytes inside a piece (`crate::draw`).
    Constants = 1,
    /// Rectangle expansion (`crate::draw`).
    Rects = 2,
    /// The ray-tracing input's vertex header (`crate::rt`).
    Header = 3,
    /// The packed indices of format 53 (`crate::bvh`).
    PackedIndices = 4,
    /// A `Map` of a resource object at a piece (`crate::resource`).
    Map = 5,
}

#[cfg(feature = "diagnostics")]
const READERS: [&str; 6] = ["fills", "constant views", "rectangles", "vertex headers", "packed indices", "maps"];

/// Where the layer reads `[at, at + len)` (an address it was given): a
/// piece's system copy for a piece's address (counted by reader, and apart
/// where a program was declared to write the piece: its bytes on the card
/// are not the system copy's), else `at`.
pub(crate) fn readable(at: u64, len: u64, reader: Reader) -> u64 {
    if !holds(at, len) {
        return at;
    }
    let g = state();
    let Some((a, p)) = g.as_ref().and_then(|s| s.at(at)) else {
        add(READ_NO_PIECE, 1);
        return at;
    };
    add(READS + reader as usize, 1);
    if p.written {
        add(READS_WRITTEN + reader as usize, 1);
    }
    p.system as u64 + (at - a)
}

/// [`readable`] for a piece no program was declared to write: None for
/// the address of one that was (its bytes on the card are not the system
/// copy's).
pub(crate) fn readable_unwritten(at: u64, len: u64, reader: Reader) -> Option<u64> {
    if !holds(at, len) {
        return Some(at);
    }
    let g = state();
    let Some((a, p)) = g.as_ref().and_then(|s| s.at(at)) else {
        add(READ_NO_PIECE, 1);
        return Some(at);
    };
    if p.written {
        return None;
    }
    add(READS + reader as usize, 1);
    Some(p.system as u64 + (at - a))
}

/// Shaders were declared to write `[address, address + len)`, piece
/// addresses (`Shadow::gpu_writes`): the piece is the GPU's from now on.
/// Counted by asker, kind and bind.
#[track_caller]
pub(crate) fn gpu_written(address: u64, len: u64) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    let Some(a) = s.at(address).map(|(a, _)| *a) else {
        add(WRITES_NO_PIECE, 1);
        return;
    };
    let Some(p) = s.pieces.get_mut(&a) else { return };
    if !p.written {
        p.changed(a);
    }
    p.written = true;
    moved(a, p.len);
    #[cfg(feature = "diagnostics")]
    {
        WRITERS.note(std::panic::Location::caller(), 1);
        add(WRITES + p.kind as usize, 1);
        add(WRITE_BYTES, len);
        let bind = p.bind;
        drop(g);
        let mut binds = WRITE_BINDS.lock().unwrap_or_else(|e| e.into_inner());
        *binds.entry(bind).or_default() += 1;
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = len;
}

/// A write the layer would make itself at a piece's address.
#[derive(Clone, Copy)]
pub(crate) enum Refused {
    /// The ray-tracing post-build size (`crate::rt`).
    PostBuild = 0,
    /// A list's write of a value (`crate::list` `defer_write_on`).
    ListWrite = 1,
    /// A title copy made in memory, to or from a piece (`crate::host`
    /// `copy_mapped`).
    TitleCopy = 2,
}

const REFUSALS: [&str; 3] = ["post-build sizes", "list writes", "title copies in memory"];

/// A write at a piece's address is refused: counted, the first of each
/// kind said.
pub(crate) fn refused(what: Refused, at: u64, len: u64) {
    add(REFUSED_WRITES + what as usize, 1);
    static SAID: [std::sync::Once; 3] = [const { std::sync::Once::new() }; 3];
    SAID[what as usize].call_once(|| {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            len,
            "pieces: a write of the layer's own at a piece's address is refused ({}; said once per kind, counted)",
            REFUSALS[what as usize]
        )
    });
}

/// A write of ours into title memory the layer makes for the card's work.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
pub(crate) enum Ours {
    /// A list's bottom-of-pipe write (`crate::queue`).
    BottomOfPipe = 0,
    /// A title copy carried out in memory (`crate::host` `copy_mapped`).
    TitleCopy = 1,
}

/// Diagnostics: a write of ours into `[at, at + len)` that meets a live
/// piece's system copy is counted (none expected: the piece does not see
/// it).
#[cfg(feature = "diagnostics")]
pub(crate) fn ours(at: usize, len: usize, kind: Ours) {
    if RANGE[1].load(Relaxed) == 0 || !crate::pager::in_arena(at, len.max(1)) {
        return;
    }
    let meets = state().as_ref().is_some_and(|s| !s.meeting(at, at + len.max(1)).is_empty());
    if meets {
        add(OURS + kind as usize, 1);
    }
}

/// The compute graph's source object `object` (`gbuf_uav_alias_slot_create_q`,
/// replaced by the front end) asks for `size` bytes over its buffer: its
/// piece's address, the memory the title's new buffer is made at. None
/// (counted) for a source with no piece; a size past the piece's end is
/// counted and the piece's address given.
pub fn alias_source(object: usize, size: u64) -> Option<u64> {
    if RANGE[1].load(Relaxed) == 0 {
        return None;
    }
    let g = state();
    let s = g.as_ref()?;
    let Some(&address) = s.by_object.get(&object) else {
        add(ALIAS_NO_PIECE, 1);
        return None;
    };
    if s.at(address).is_some_and(|(a, p)| address - a + size > p.len) {
        add(ALIAS_PAST_END, 1);
    }
    Some(address)
}

/// Diagnostics: the ray-tracing input reads the 32 bytes before the vertex
/// buffer at `vb` from `header` (`crate::rt`): counted when `vb` is a
/// piece's and the header lies outside that piece (the format's header is
/// shorter than the input reads).
pub(crate) fn header(header: u64, vb: u64) {
    if !holds(vb, 1) {
        return;
    }
    let g = state();
    let Some(s) = g.as_ref() else { return };
    let same = match (s.at(header), s.at(vb)) {
        (Some((a, _)), Some((b, _))) => a == b,
        _ => false,
    };
    if !same {
        add(HEADER_OUTSIDE, 1);
    }
}

// ---- counts (diagnostics) ----

mod at {
    pub(super) const MADE: usize = 0; // by kind, 3
    pub(super) const MADE_BYTES: usize = 3;
    #[cfg(feature = "diagnostics")]
    pub(super) const MADE_US: usize = 4;
    pub(super) const OVER_LIVE: usize = 5;
    pub(super) const REFUSED: usize = 6;
    pub(super) const NO_SLOT: usize = 7;
    pub(super) const NO_BUFFER: usize = 8;
    pub(super) const LARGE_MADE: usize = 9;
    pub(super) const OWN_MADE: usize = 10;
    pub(super) const RELEASED: usize = 11;
    pub(super) const SETTLED: usize = 12;
    pub(super) const FILLS: usize = 13;
    pub(super) const FILL_BYTES: usize = 14;
    pub(super) const FILLS_NO_PIECE: usize = 15;
    #[cfg(feature = "diagnostics")]
    pub(super) const FILLED_BOUND: usize = 16;
    pub(super) const NO_UPLOAD: usize = 17;
    pub(super) const UNREADABLE: usize = 18;
    pub(super) const WAITS: usize = 19;
    pub(super) const WAIT_TIMEOUTS: usize = 20;
    pub(super) const READS: usize = 21; // by reader, 6
    pub(super) const READS_WRITTEN: usize = 27; // by reader, 6
    pub(super) const READ_NO_PIECE: usize = 33;
    #[cfg(feature = "diagnostics")]
    pub(super) const WRITES: usize = 34; // by kind, 3
    #[cfg(feature = "diagnostics")]
    pub(super) const WRITE_BYTES: usize = 37;
    pub(super) const WRITES_NO_PIECE: usize = 38;
    pub(super) const REFUSED_WRITES: usize = 39; // by kind, 3
    #[cfg(feature = "diagnostics")]
    pub(super) const OURS: usize = 42; // by kind, 2
    pub(super) const ALIAS_NO_PIECE: usize = 44;
    pub(super) const ALIAS_PAST_END: usize = 45;
    pub(super) const HEADER_OUTSIDE: usize = 46;
    #[cfg(feature = "diagnostics")]
    pub(super) const VERTEX_CONSTANT: usize = 47;
    pub(super) const UPLOADED: usize = 48;
    pub(super) const UPLOADED_BYTES: usize = 49;
    pub(super) const REMADE: usize = 50;
    pub(super) const OVER_BYTES: usize = 51;
    pub(super) const ENDED: usize = 52;
    pub(super) const ENDED_NO_PIECE: usize = 53;
    pub(super) const COPY_WAITS: usize = 54;
    pub(super) const RECTS_GONE: usize = 55;
    pub(super) const COUNTS: usize = 56;
}
use at::*;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

#[inline]
fn add(i: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    FRAME[i].fetch_add(n, Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (i, n, &FRAME);
}

/// The copy queue was told to wait for tile mappings of the pieces'
/// buffers before a submission's copies (`Host::copies_behind_tiles`).
pub(crate) fn copies_waited() {
    add(COPY_WAITS, 1);
}

/// The rectangle expansion found a piece's system copy gone at submission
/// (`crate::draw`): its vertices were zeroed.
pub(crate) fn rects_gone() {
    add(RECTS_GONE, 1);
}

/// The copies a submission sent up (`Host::pieces_send`).
pub(crate) fn sent(copies: &[crate::host::CopyUp]) {
    add(UPLOADED, copies.len() as u64);
    add(UPLOADED_BYTES, copies.iter().map(|c| c.len).sum());
}

/// Counts by where in our code they were asked: the place (a `&'static
/// Location` as an address, 0 while free) and its count. No lock.
#[cfg(feature = "diagnostics")]
struct Askers([(AtomicUsize, AtomicU64); 32]);

#[cfg(feature = "diagnostics")]
impl Askers {
    const fn new() -> Askers {
        Askers([const { (AtomicUsize::new(0), AtomicU64::new(0)) }; 32])
    }

    fn note(&self, at: &'static std::panic::Location<'static>, n: u64) {
        let key = std::ptr::from_ref(at) as usize;
        for slot in &self.0 {
            let held = slot.0.load(Relaxed);
            let ours = held == key
                || (held == 0 && slot.0.compare_exchange(0, key, Relaxed, Relaxed).map_or_else(|now| now == key, |_| true));
            if ours {
                slot.1.fetch_add(n, Relaxed);
                return;
            }
        }
    }

    /// The counts since the last take, largest first, as "where n".
    fn take(&self, frames: f64) -> (f64, String) {
        let mut v: Vec<(String, u64)> = self
            .0
            .iter()
            .filter_map(|slot| {
                let (key, n) = (slot.0.load(Relaxed), slot.1.swap(0, Relaxed));
                // SAFETY: a key is the address of the `&'static Location` it was stored from.
                (key != 0 && n > 0).then(|| (unsafe { &*(key as *const std::panic::Location<'static>) }.to_string(), n))
            })
            .collect();
        v.sort_by(|x, y| y.1.cmp(&x.1));
        let all = v.iter().map(|a| a.1).sum::<u64>() as f64 / frames;
        let named = v.iter().take(8).map(|(at, n)| format!("{at} {:.1}", *n as f64 / frames)).collect::<Vec<_>>().join(", ");
        (all, named)
    }
}

#[cfg(feature = "diagnostics")]
static ANSWERED: Askers = Askers::new();
#[cfg(feature = "diagnostics")]
static ARENA_ASKERS: Askers = Askers::new();
#[cfg(feature = "diagnostics")]
static WRITERS: Askers = Askers::new();
/// The first 64 KiB blocks of the arena asked for with no piece since the
/// last line.
#[cfg(feature = "diagnostics")]
static FIRST_ARENA: Mutex<Vec<u64>> = Mutex::new(Vec::new());
/// Pieces made by bind bit, since the last line.
#[cfg(feature = "diagnostics")]
static BIND_BITS: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
/// Shader writes declared by the piece's bind, since the last line.
#[cfg(feature = "diagnostics")]
static WRITE_BINDS: Mutex<BTreeMap<u16, u64>> = Mutex::new(BTreeMap::new());
/// The classes of the pieces of kind "other" seen, each named once.
#[cfg(feature = "diagnostics")]
static OTHER_CLASSES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Diagnostics, since the start: buffer objects made over bytes of a live
/// piece, by whether the bytes are the first object's exactly or only meet
/// them, and by whether the first object's header is still as it was made.
#[cfg(feature = "diagnostics")]
static OVER: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The first of them, named.
#[cfg(feature = "diagnostics")]
static OVER_NAMED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Diagnostics: buffer object `object` is made over bytes of the live
/// piece `old` at `address`: counted by what the two are, the first 24
/// named with the title's chain at the second making. A live piece's
/// object was not ended by the title (`ended`); whether it is still there
/// is read from its header: its memory (+0x18) the piece's system copy
/// and, unless it is a constant buffer (whose +0x38 is a view record), its
/// +0x38 the piece's address. A header that changed is a placed object
/// whose chunk was used again with no end.
#[cfg(feature = "diagnostics")]
#[allow(clippy::too_many_arguments)]
fn made_over(address: u64, old: &Piece, made: u64, object: usize, vtable: usize, system: usize, len: usize, bind: u16) {
    let word = |at: usize| {
        let mut held = [0u8; 8];
        crate::host::read_title((old.object + at) as *const u8, &mut held).then(|| u64::from_le_bytes(held))
    };
    let as_made = word(0x18) == Some(old.system as u64) && (old.bind & 4 != 0 || word(0x38) == Some(address));
    let same_bytes = old.system == system && old.used == len;
    let case = usize::from(!same_bytes) * 2 + usize::from(!as_made);
    OVER[case].fetch_add(1, Relaxed);
    static NAMED: AtomicU64 = AtomicU64::new(0);
    if NAMED.fetch_add(1, Relaxed) < 24 {
        OVER_NAMED.lock().unwrap_or_else(|e| e.into_inner()).push(format!(
            "first: object {:#x} {:?} bind {:#x} memory {:#x}+{:#x} made {} makings ago, its header {}; second: \
             object {object:#x} {:?} bind {bind:#x} memory {system:#x}+{len:#x}; by {}",
            old.object,
            old.kind,
            old.bind,
            old.system,
            old.used,
            made.saturating_sub(old.id),
            if as_made { "as it was made" } else { "changed" },
            kind_of(vtable),
            crate::writers::chain_text(&crate::writers::title_chain()),
        ));
    }
}

/// Diagnostics: a piece made with bind `bind`: counted by bit; one with a
/// vertex or index bit and the constant-buffer bit (its +0x38 a record,
/// which the rewritten loads would bind as an address) is named once; a
/// class of kind "other" is named once.
#[cfg(feature = "diagnostics")]
fn made_bind(bind: u16, kind: Kind, vtable: usize) {
    for (bit, n) in BIND_BITS.iter().enumerate() {
        if bind >> bit & 1 != 0 {
            n.fetch_add(1, Relaxed);
        }
    }
    if bind & 3 != 0 && bind & 4 != 0 {
        add(VERTEX_CONSTANT, 1);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                bind = format_args!("{bind:#x}"),
                vtable = format_args!("{vtable:#x}"),
                "pieces: a buffer with a vertex or index bind and the constant-buffer bit has a piece; its +0x38 is a \
                 view record, which the root view loads take for an address (said once; counted)"
            )
        });
    }
    if kind == Kind::Other {
        let mut seen = OTHER_CLASSES.lock().unwrap_or_else(|e| e.into_inner());
        if !seen.contains(&vtable) {
            seen.push(vtable);
            tracing::debug!(
                vtable = format_args!("{vtable:#x}"),
                bind = format_args!("{bind:#x}"),
                "pieces: a piece of a buffer object of another class than placed buffers and vertex buffers (said once \
                 per class)"
            );
        }
    }
}

/// The frame lines (diagnostics), with the range open.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if RANGE[1].load(Relaxed) == 0 {
        return;
    }
    let c: [u64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed));
    let per = |i: usize| c[i] as f64 / frames;
    let mb = |i: usize| c[i] as f64 / 1e6 / frames;
    let (live, live_bytes, large, own, resting, waiting) = state().as_ref().map_or((0, 0, 0, 0, 0, 0), |s| {
        (
            s.pieces.len(),
            s.pieces.values().map(|p| p.len).sum::<u64>(),
            s.buffers.values().filter(|b| b.free.is_some()).count(),
            s.buffers.values().filter(|b| b.free.is_none()).count(),
            s.resting.len(),
            s.bytes,
        )
    });
    tracing::debug!(
        "  pieces per frame: made {:.2} placed, {:.2} vertex copies, {:.2} other ({:.2} MB, {:.2} ms on the making \
         threads); vertex copies' fills {:.2} ({:.3} MB), fills with no piece {:.2}; copies sent up {:.2} ({:.2} MB); \
         released by the allocator {:.2}, at their object's end {:.2} (ends of objects in the arena with no piece \
         {:.2}), at their object's making again {:.2}; spaces free again once the submissions started at their \
         release finished {:.2}; buffer objects made over bytes a live piece has {:.2} ({:.3} MB of such bytes); large \
         buffers made {:.3}, own buffers made {:.3}; now \
         {live} pieces ({} MB), {large} large buffers, {own} own buffers, {resting} spaces waiting, {:.1} MB up \
         waiting; refused (served from title memory) {}: no slot {}, no buffer {}; upload memory refused {}, reads \
         not all there {}, waits for upload memory {:.2} ({:.2} gave up after 1 s)",
        per(MADE),
        per(MADE + 1),
        per(MADE + 2),
        mb(MADE_BYTES),
        c[MADE_US] as f64 / 1e3 / frames,
        per(FILLS),
        mb(FILL_BYTES),
        per(FILLS_NO_PIECE),
        per(UPLOADED),
        mb(UPLOADED_BYTES),
        per(RELEASED),
        per(ENDED),
        per(ENDED_NO_PIECE),
        per(REMADE),
        per(SETTLED),
        per(OVER_LIVE),
        mb(OVER_BYTES),
        per(LARGE_MADE),
        per(OWN_MADE),
        live_bytes >> 20,
        waiting as f64 / 1e6,
        c[REFUSED],
        c[NO_SLOT],
        c[NO_BUFFER],
        c[NO_UPLOAD],
        c[UNREADABLE],
        per(WAITS),
        per(WAIT_TIMEOUTS),
    );
    let n = crate::sparse::counts(crate::sparse::Class::Geometry);
    let mib = |b: u64| b as f64 / (1 << 20) as f64;
    // What the live pieces would hold with memory in steps of each size:
    // the steps any piece lies on (the pieces are in address order).
    const STEPS: [u64; 4] = [64 << 10, 256 << 10, 1 << 20, 4 << 20];
    let on_steps: [u64; 4] = state().as_ref().map_or([0; 4], |s| {
        let mut held = [0u64; 4];
        let mut next = [0u64; 4];
        for (&address, p) in &s.pieces {
            for (i, step) in STEPS.iter().enumerate() {
                let first = (address / step).max(next[i]);
                let end = (address + p.len).div_ceil(*step);
                if end > first {
                    held[i] += (end - first) * step;
                    next[i] = end;
                }
            }
        }
        held
    });
    tracing::debug!(
        "  pieces, the large buffers as reserved buffers with memory where pieces lie (tiled resources tier {}; from \
         tier 2): {} alive ({:.0} MB reserved, {:.1} MB with memory in {} chunks mapped); per frame: chunks mapped \
         {:.2}, unmapped {:.2}, the copy queue told to wait for mappings {:.2}; since the start: pieces refused for \
         want of a chunk's memory {} (expected 0), large buffers made whole instead {}; the live pieces lie on {:.0} \
         MB in steps of 64 KiB, {:.0} of 256 KiB, {:.0} of 1 MiB, {:.0} of 4 MiB (own buffers with them)",
        n.tier,
        n.buffers,
        mib(n.reserved),
        mib(n.held),
        n.mapped,
        n.maps as f64 / frames,
        n.unmaps as f64 / frames,
        per(COPY_WAITS),
        n.refused,
        n.whole,
        mib(on_steps[0]),
        mib(on_steps[1]),
        mib(on_steps[2]),
        mib(on_steps[3]),
    );
    let (answered, answerers) = ANSWERED.take(frames);
    let (arena, arena_askers) = ARENA_ASKERS.take(frames);
    let first: Vec<u64> = std::mem::take(&mut *FIRST_ARENA.lock().unwrap_or_else(|e| e.into_inner()));
    tracing::debug!(
        "  pieces per frame, lookups answered from pieces {answered:.0} ({answerers}; a bind kept by a draw's memo or \
         a staged view asks once); arena addresses with no piece \
         answered as title memory {arena:.1} ({arena_askers}; the first blocks: {})",
        first.iter().map(|b| format!("{:#x}", b << 16)).collect::<Vec<_>>().join(", "),
    );
    let (writes, writers) = WRITERS.take(frames);
    let binds: BTreeMap<u16, u64> = std::mem::take(&mut *WRITE_BINDS.lock().unwrap_or_else(|e| e.into_inner()));
    tracing::debug!(
        "  pieces per frame, shader writes declared into pieces {writes:.2} ({writers}; {:.2} MB), by kind {}, by bind \
         {}; into the range with no piece {:.2}",
        mb(WRITE_BYTES),
        KINDS.iter().enumerate().map(|(i, k)| format!("{k} {:.2}", per(WRITES + i))).collect::<Vec<_>>().join(", "),
        binds.iter().map(|(b, n)| format!("{b:#x} {:.2}", *n as f64 / frames)).collect::<Vec<_>>().join(", "),
        per(WRITES_NO_PIECE),
    );
    tracing::debug!(
        "  pieces per frame, the layer's reads at a piece's address, from its system copy: {}; of pieces a program was \
         declared to write (the card's bytes differ): {}; at an address of the range with no piece {:.2}; rectangles \
         whose system copy was gone at submission (not drawn) {:.2}; writes of ours refused (expected 0): {}; \
         writes of ours into a live piece's system copy (expected 0): bottom-of-pipe \
         {:.2}, title copies {:.2}",
        READERS.iter().enumerate().map(|(i, r)| format!("{r} {:.2}", per(READS + i))).collect::<Vec<_>>().join(", "),
        READERS
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{r} {:.2}", per(READS_WRITTEN + i)))
            .collect::<Vec<_>>()
            .join(", "),
        per(READ_NO_PIECE),
        per(RECTS_GONE),
        REFUSALS.iter().enumerate().map(|(i, r)| format!("{r} {:.2}", per(REFUSED_WRITES + i))).collect::<Vec<_>>().join(", "),
        per(OURS),
        per(OURS + 1),
    );
    let bits: Vec<String> = BIND_BITS
        .iter()
        .enumerate()
        .filter_map(|(bit, n)| {
            let n = n.swap(0, Relaxed);
            (n > 0).then(|| format!("{:#x} {:.2}", 1u32 << bit, n as f64 / frames))
        })
        .collect();
    tracing::debug!(
        "  pieces per frame, the title's premises: pieces made by bind bit {}; with a vertex or index bit and the \
         constant-buffer bit {:.2} (expected 0); vertex copies filled again after a lookup answered from them {:.2} (expected 0); \
         ray-tracing vertex headers outside the vertex buffer's piece {:.2}; compute graph sources with no piece \
         {:.2}, asking past their piece's end {:.2}",
        if bits.is_empty() { "none".to_owned() } else { bits.join(", ") },
        per(VERTEX_CONSTANT),
        per(FILLED_BOUND),
        per(HEADER_OUTSIDE),
        per(ALIAS_NO_PIECE),
        per(ALIAS_PAST_END),
    );
    let over: Vec<u64> = OVER.iter().map(|n| n.load(Relaxed)).collect();
    if over.iter().any(|&n| n > 0) {
        tracing::debug!(
            "  pieces, buffer objects made over bytes of a live piece since the start: over the same bytes, the first \
             object's header as it was made {}, changed {}; over other bytes that meet them, as it was made {}, \
             changed {}",
            over[0],
            over[1],
            over[2],
            over[3],
        );
        for line in std::mem::take(&mut *OVER_NAMED.lock().unwrap_or_else(|e| e.into_inner())).iter() {
            tracing::debug!("  pieces, a buffer object made over bytes of a live piece: {line}");
        }
    }
}

/// Port of skuza-oss/vodka #1294's tests (marquezinii, GPL-3.0); the raise
/// is asked for here (`held_as(true)`), as it is opt-in.
#[cfg(test)]
mod raised_tests {
    use windows::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_BELOW_NORMAL,
        THREAD_PRIORITY_IDLE, THREAD_PRIORITY_TIME_CRITICAL,
    };

    use super::{ABOVE_NORMAL, HIGHEST, NO_PRIORITY, Raised, held_as, index_asked, raised_from};

    #[test]
    fn only_a_thread_under_the_frames_threads_is_raised() {
        for under in [THREAD_PRIORITY_IDLE.0, -2, THREAD_PRIORITY_BELOW_NORMAL.0, 0] {
            assert_eq!(raised_from(under), Some(HIGHEST));
        }
        for level in [ABOVE_NORMAL, HIGHEST, THREAD_PRIORITY_TIME_CRITICAL.0, NO_PRIORITY] {
            assert_eq!(raised_from(level), None);
        }
    }

    /// FAVELA: the index and the raise are opt-in.
    #[test]
    fn the_index_and_the_raise_are_only_on_when_asked_for() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("auto"), Some("yes")] {
            assert!(!index_asked(off), "{off:?}");
        }
        for on in ["1", "on", " ON "] {
            assert!(index_asked(Some(on)), "{on}");
        }
    }

    /// The title's thread below normal holds the state above the frame's
    /// threads and is back where it was once it lets go; a thread already
    /// level with them is left alone, and so is every thread when the
    /// raise is not asked for.
    #[test]
    fn a_thread_below_normal_holds_the_state_raised_and_goes_back() {
        std::thread::spawn(|| {
            let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
            let set = |p: THREAD_PRIORITY| unsafe { SetThreadPriority(GetCurrentThread(), p) }.expect("priority set");
            for low in [THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_IDLE] {
                set(low);
                {
                    let state = held_as(true);
                    assert_eq!(priority(), HIGHEST);
                    drop(state);
                }
                assert_eq!(priority(), low.0);
                {
                    let state = held_as(false);
                    assert_eq!(priority(), low.0);
                    drop(state);
                }
                assert_eq!(priority(), low.0);
            }
            set(THREAD_PRIORITY_ABOVE_NORMAL);
            let raised = Raised::now();
            assert_eq!(priority(), ABOVE_NORMAL);
            drop(raised);
            assert_eq!(priority(), ABOVE_NORMAL);
        })
        .join()
        .expect("the thread ran");
    }
}

/// Port of skuza-oss/vodka #1294's tests (marquezinii, GPL-3.0).
#[cfg(test)]
mod free_tests {
    use std::collections::BTreeMap;

    use super::{BLOCK, Free, UNITS};

    /// The search as it was: every run walked from the first.
    fn take_walking(free: &mut BTreeMap<u32, u32>, n: u32) -> Option<u32> {
        let (&first, &len) = free.iter().find(|&(_, &len)| len >= n)?;
        free.remove(&first);
        if len > n {
            free.insert(first + n, len - n);
        }
        Some(first)
    }

    fn give_walking(free: &mut BTreeMap<u32, u32>, mut first: u32, mut n: u32) {
        if let Some((&a, &len)) = free.range(..first).next_back()
            && a + len == first
        {
            free.remove(&a);
            first = a;
            n += len;
        }
        if let Some(&len) = free.get(&(first + n)) {
            free.remove(&(first + n));
            n += len;
        }
        free.insert(first, n);
    }

    fn check(free: &Free) {
        for (block, &longest) in free.longest.iter().enumerate() {
            let from = block as u32 * BLOCK;
            let real = free.runs.range(from..).take_while(|&(&at, _)| at - from < BLOCK).map(|(_, &len)| len).max().unwrap_or(0);
            assert_eq!(longest, real, "block {block}");
        }
    }

    /// Pieces made and released in a long random order take the same units
    /// as the walk took, and leave the same runs free: by blocks, and (the
    /// default here) not indexed.
    #[test]
    fn the_first_run_found_by_blocks_is_the_one_the_walk_found() {
        for (seed, indexed) in (1..=6u64).map(|s| (s, true)).chain([(7, false)]) {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut next = move || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let mut walked = BTreeMap::from([(0, UNITS)]);
            let mut free = Free::whole(UNITS, indexed);
            let mut held: Vec<(u32, u32)> = Vec::new();
            for step in 0..60_000 {
                let r = next();
                // Mostly small pieces, some large, a few huge; releases keep about as many held as made.
                let n = match r % 100 {
                    0 => 100_000 + (r >> 8) as u32 % 300_000,
                    1..=9 => 2_000 + (r >> 8) as u32 % 20_000,
                    _ => 1 + (r >> 8) as u32 % 400,
                };
                if held.len() < 200 || (r >> 40) % 2 == 0 {
                    let (a, b) = (take_walking(&mut walked, n), free.take(n));
                    assert_eq!(a, b, "seed {seed} step {step}: {n} units");
                    if let Some(first) = a {
                        held.push((first, n));
                    }
                } else {
                    let (first, n) = held.swap_remove((r >> 20) as usize % held.len());
                    give_walking(&mut walked, first, n);
                    free.give(first, n);
                }
                if step % 997 == 0 {
                    assert_eq!(free.runs, walked, "seed {seed} step {step}");
                    check(&free);
                }
            }
            for (first, n) in held.drain(..) {
                give_walking(&mut walked, first, n);
                free.give(first, n);
            }
            assert_eq!(free.runs, BTreeMap::from([(0, UNITS)]), "seed {seed}: everything given back is one run again");
            assert_eq!(free, Free::whole(UNITS, indexed));
            assert_eq!(free.longest.is_empty(), !indexed);
        }
    }

    #[test]
    fn a_run_is_found_whatever_lies_before_it() {
        for indexed in [true, false] {
            let mut free = Free::whole(10 * BLOCK, indexed);
            // Slivers at the start of every block but the last, then one run that fits.
            let mut held = Vec::new();
            while let Some(first) = free.take(3) {
                held.push(first);
                if first >= 9 * BLOCK {
                    break;
                }
            }
            // Every other one given back, the last kept: slivers of three with a held piece between.
            for &first in held[..held.len() - 1].iter().step_by(2) {
                free.give(first, 3);
            }
            check(&free);
            // Nothing of four units before the last block's rest.
            let rest = *held.last().unwrap() + 3;
            assert_eq!(free.take(4), Some(rest));
            assert_eq!(free.take(3), Some(0));
            assert_eq!(free.take(10 * BLOCK), None);
            assert_eq!(Free::whole(0, indexed).take(1), None);
        }
        assert_eq!(Free::default().take(1), None);
        assert_eq!(Free { indexed: true, ..Free::default() }.take(1), None);
    }

    /// How long the two searches take with the free units in slivers: said, not asserted on.
    #[test]
    fn the_search_does_not_walk_the_slivers() {
        let mut walked = BTreeMap::from([(0, UNITS)]);
        let mut free = Free::whole(UNITS, true);
        // Every other three-unit piece of the first 90% given back: 150,000 runs too short for a piece of four.
        let mut first = 0;
        while first + 3 <= UNITS / 10 * 9 {
            assert_eq!(take_walking(&mut walked, 3), free.take(3));
            first += 3;
        }
        let mut at = 0;
        while at + 3 <= UNITS / 10 * 9 {
            give_walking(&mut walked, at, 3);
            free.give(at, 3);
            at += 6;
        }
        let began = std::time::Instant::now();
        let mut a = Vec::new();
        for _ in 0..200 {
            a.push(take_walking(&mut walked, 4));
        }
        let walking = began.elapsed();
        let began = std::time::Instant::now();
        let mut b = Vec::new();
        for _ in 0..200 {
            b.push(free.take(4));
        }
        let by_blocks = began.elapsed();
        assert_eq!(a, b);
        println!("200 pieces of four units behind {} slivers: walking {walking:?}, by blocks {by_blocks:?}", free.runs.len());
    }
}
