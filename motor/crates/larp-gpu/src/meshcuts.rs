//! The title's meshlets drawn in pieces of 32 (`LARP_MESHLET_CUT`, off unless set; FAVELA
//! s28-malha32, 23/12).
//!
//! **What it is for.** The title's mesh programs draw a meshlet of up to 128 vertices and 128
//! triangles in a group of 128 lanes, which a host of 32-lane waves runs as one wave that makes
//! four rounds one after another. Cut into pieces of 32, the rounds are groups of their own, which
//! the card runs side by side (`larp_shader::emit::meshcut` has the programs and what a bench of
//! ours measured).
//!
//! **What is cut.** The buffer a mesh draw's program reads its meshlets from: a view in the
//! title's table (`MeshletCut::table`, `MeshletCut::entry`) of a buffer of streamed memory, a
//! piece of `crate::pieces`, whose bytes are final from the place to the release. The first draw
//! with one asks for it ([`of`]) and is drawn whole, as those after it, until a thread of ours has
//! read the system copy, cut it (`larp_shader::emit::meshlets::cut`) and put what came of it in a
//! piece of the layer's own (`crate::pieces::add_cut`), its bytes on their way up ahead of the
//! next submission. That piece goes with the one it was made from, and what is noted here with
//! them ([`left`]): a buffer is cut once in its life, and nothing outlives the title's bytes. One
//! whose bytes can change, one with a meshlet of more pieces than [`most`] and one with no room
//! under [`MOST_BYTES`] are drawn whole.
//!
//! **What a draw does** (`crate::draw`, `State::in_pieces`). A draw of one instance a group, whose
//! order of triangles does not show (`GraphicsState::order_shows`, no program that stores), with
//! its buffer cut and its pipeline's variant made (`crate::pipeline::meshlet_cut_pipeline`), is
//! launched once for each buffer of the cut, with the root view of the pieces moved to the next
//! one in between. Any other is drawn as without the switch, and nothing waits for any of it.
//!
//! The locks: the pieces' state is taken before the table here, never after it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard};

use larp_shader::emit::meshlets::{self, MOST_PIECES, REFUSALS};

use crate::host::FastMap;
use crate::pieces::{Added, Source};

/// The most bytes of the card's memory the cut buffers take at a time.
const MOST_BYTES: u64 = 192 << 20;

/// The most pieces of a meshlet a buffer is cut into, and so the most launches of a draw
/// (`LARP_MESHLET_CUT`); 0: nothing is cut. Read once, at the first mesh draw.
pub(crate) fn most() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| {
        let text = std::env::var("LARP_MESHLET_CUT").ok();
        let Some(most) = most_from(text.as_deref()) else {
            tracing::warn!(
                target: "larp_gpu::host",
                "LARP_MESHLET_CUT: not a word it knows (1, on, or max1 to max{MOST_PIECES}); the title's meshlets are drawn whole"
            );
            return 0;
        };
        if most == 0 {
            return 0;
        }
        if !larp_shader::emit::host_uses_wave32() {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_MESHLET_CUT: nothing to do on this card, whose waves hold a group of the title's meshes"
            );
            return 0;
        }
        tracing::info!(
            target: "larp_gpu::host",
            "the title's meshlets are drawn in pieces of {} vertices and triangles, {most} at most of each \
             (LARP_MESHLET_CUT)",
            meshlets::PIECE
        );
        most
    })
}

/// Whether anything is cut ([`most`]).
#[inline]
pub(crate) fn on() -> bool {
    most() != 0
}

/// [`most`] for a value of `LARP_MESHLET_CUT`; none for a word it does not know.
fn most_from(text: Option<&str>) -> Option<usize> {
    let text = text.unwrap_or_default().trim().to_ascii_lowercase();
    match text.as_str() {
        "" | "0" | "off" | "false" | "no" => Some(0),
        "1" | "on" | "true" | "yes" => Some(MOST_PIECES),
        other => other.strip_prefix("max")?.parse::<usize>().ok().filter(|n| (1..=MOST_PIECES).contains(n)),
    }
}

/// The pieces made of one of the title's meshlet buffers.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pieces {
    /// Where they are, an address of `crate::pieces`, and their bytes.
    pub(crate) address: u64,
    pub(crate) bytes: u64,
    /// The byte each of their buffers begins at: buffer `k` holds piece `k` of every meshlet.
    /// One at least.
    pub(crate) at: Vec<u32>,
}

/// What a mesh draw came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drawn {
    /// Drawn in pieces.
    Cut = 0,
    /// Whole: its program or its state takes none.
    Program = 1,
    /// Whole: more than one instance a group.
    Instances = 2,
    /// Whole: its meshlets are not in the streamed buffers.
    Elsewhere = 3,
    /// Whole: its buffer is not cut yet.
    Asked = 4,
    /// Whole: its buffer cannot be cut.
    Never = 5,
    /// Whole: its pipeline's variant is not made (yet).
    Pipeline = 6,
}

const DRAWN: usize = 7;

/// What is known of a buffer a draw asked for.
#[derive(Debug, PartialEq, Eq)]
enum Known {
    /// Our thread has it, or will.
    Asked,
    /// Drawn whole.
    Whole,
    Cut(Arc<Pieces>),
}

/// The title's view of a meshlet buffer: its address and its bytes.
type View = (u64, u64);

/// What is known, by view, and the views at each address, by which they go ([`left`]).
#[derive(Default)]
struct Table {
    known: FastMap<View, Known>,
    views: BTreeMap<u64, Vec<u64>>,
}

impl Table {
    fn set(&mut self, view: View, known: Known) {
        if self.known.insert(view, known).is_none() {
            self.views.entry(view.0).or_default().push(view.1);
        }
    }

    /// Nothing is known any more of the views that begin in `[start, end)`.
    fn left(&mut self, start: u64, end: u64) {
        while let Some((&address, _)) = self.views.range(start..end).next() {
            for bytes in self.views.remove(&address).unwrap_or_default() {
                self.known.remove(&(address, bytes));
            }
        }
    }
}

static TABLE: RwLock<Option<Table>> = RwLock::new(None);

fn table() -> RwLockReadGuard<'static, Option<Table>> {
    TABLE.read().unwrap_or_else(|e| e.into_inner())
}

fn table_mut() -> RwLockWriteGuard<'static, Option<Table>> {
    TABLE.write().unwrap_or_else(|e| e.into_inner())
}

/// The pieces of the meshlet buffer the title's view `[address, address + bytes)` shows, or why
/// the draw is whole. The first ask has our thread cut it.
pub(crate) fn of(address: u64, bytes: u64) -> Result<Arc<Pieces>, Drawn> {
    if bytes == 0 || !crate::pieces::holds(address, bytes) {
        return Err(Drawn::Elsewhere);
    }
    let view = (address, bytes);
    let known = |t: &Option<Table>| {
        t.as_ref()?.known.get(&view).map(|known| match known {
            Known::Cut(pieces) => Ok(pieces.clone()),
            Known::Asked => Err(Drawn::Asked),
            Known::Whole => Err(Drawn::Never),
        })
    };
    let seen = known(&table());
    if let Some(answer) = seen {
        return answer;
    }
    {
        let mut table = table_mut();
        // (another thread may have asked meanwhile)
        if let Some(answer) = known(&table) {
            return answer;
        }
        table.get_or_insert_with(Table::default).set(view, Known::Asked);
    }
    ask(view);
    Err(Drawn::Asked)
}

/// The title's pieces of streamed memory at `[start, end)` are gone, or their bytes changed
/// (`crate::pieces`, with its state held): nothing is known of their meshlets any more.
pub(crate) fn left(start: u64, end: u64) {
    if let Some(table) = table_mut().as_mut() {
        table.left(start, end);
    }
}

/// The views waiting for our thread.
static WAITING: Mutex<VecDeque<View>> = Mutex::new(VecDeque::new());
static ASKED: Condvar = Condvar::new();

/// Has our thread cut the buffer `view` shows; it starts with the first.
fn ask(view: View) {
    static STARTED: OnceLock<bool> = OnceLock::new();
    let started = *STARTED.get_or_init(|| {
        let thread = std::thread::Builder::new().name("larp-meshlets".into()).spawn(work);
        if let Err(e) = &thread {
            tracing::warn!(
                target: "larp_gpu::host",
                error = %e,
                "LARP_MESHLET_CUT: no thread to cut the title's meshlets on; they are drawn whole"
            );
        }
        thread.is_ok()
    });
    if started {
        WAITING.lock().unwrap_or_else(|e| e.into_inner()).push_back(view);
        ASKED.notify_one();
    }
}

/// Our thread: cuts what the draws ask for, below the threads that make the frame.
fn work() {
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        // SAFETY: the calling thread's pseudo-handle.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
    loop {
        let view = {
            let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(view) = waiting.pop_front() {
                    break view;
                }
                waiting = ASKED.wait(waiting).unwrap_or_else(|e| e.into_inner());
            }
        };
        settle(view);
    }
}

/// Whether a draw's ask for `view` still stands: neither answered nor gone with its buffer.
fn stands(view: View) -> bool {
    table().as_ref().is_some_and(|t| t.known.get(&view) == Some(&Known::Asked))
}

/// Answers a draw's ask for the buffer `view` shows.
fn settle(view: View) {
    if !stands(view) {
        return;
    }
    let Some(source) = crate::pieces::source(view.0, view.1) else {
        // (the buffer went before our thread came to it: the next draw with one there asks anew)
        left(view.0, view.0 + 1);
        return;
    };
    let began = std::time::Instant::now();
    if let Err(why) = cut(view, &source) {
        NOT_CUT[why].fetch_add(1, Relaxed);
        crate::pieces::while_standing(&source, || note(view, Known::Whole));
    }
    CUT_US.fetch_add(u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX), Relaxed);
}

/// Why a buffer is not cut, past the cutter's own reasons (`meshlets::Refusal`, the first
/// [`REFUSALS`]).
const CHANGES: usize = REFUSALS;
const UNREAD: usize = REFUSALS + 1;
const NO_ROOM: usize = REFUSALS + 2;
const REASONS: [&str; REFUSALS + 3] = [
    "not a meshlet buffer",
    "shorter than it says",
    "a corner past its meshlet's vertices",
    "more pieces than asked for",
    "too long for the form",
    "bytes that can change",
    "bytes that could not be read",
    "no room",
];

/// Cuts the buffer `view` shows, whose piece is `source`, and notes what came of it for the
/// draws. The reason ([`REASONS`]) where it is to be drawn whole. (Where the buffer went
/// meanwhile, there is nothing to note.)
fn cut(view: View, source: &Source) -> Result<(), usize> {
    if !source.last() {
        return Err(CHANGES);
    }
    let bytes = source.bytes().ok_or(UNREAD)?;
    let cut = meshlets::cut(&bytes, most()).map_err(|why| why as usize)?;
    let (len, at) = (cut.bytes.len() as u64, cut.at);
    let added = crate::pieces::add_cut(source, &cut.bytes, MOST_BYTES, |address| {
        note(view, Known::Cut(Arc::new(Pieces { address, bytes: len, at })));
    });
    match added {
        Added::Made => {
            for (count, n) in CUT.iter().zip([1, len, u64::from(cut.meshlets), u64::from(cut.pieces)]) {
                count.fetch_add(n, Relaxed);
            }
            Ok(())
        }
        Added::Gone => Ok(()),
        Added::NoRoom => Err(NO_ROOM),
    }
}

fn note(view: View, known: Known) {
    table_mut().get_or_insert_with(Table::default).set(view, known);
}

// ---- counts, since the start ----

/// Mesh draws by what they came to ([`Drawn`]), and the launches of those in pieces.
static DREW: [AtomicU64; DRAWN] = [const { AtomicU64::new(0) }; DRAWN];
static LAUNCHES: AtomicU64 = AtomicU64::new(0);
/// Buffers cut, the bytes of their pieces, their meshlets and the pieces those made.
static CUT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Buffers drawn whole, by reason ([`REASONS`]).
static NOT_CUT: [AtomicU64; REASONS.len()] = [const { AtomicU64::new(0) }; REASONS.len()];
/// The microseconds our thread took.
static CUT_US: AtomicU64 = AtomicU64::new(0);

/// A mesh draw came to `what`, and was launched `launches` times.
pub(crate) fn drew(what: Drawn, launches: usize) {
    /// The draws between two lines ([`say`]): some 300 frames of a dense scene.
    const EVERY: u64 = 1 << 21;
    static ALL: AtomicU64 = AtomicU64::new(0);
    DREW[what as usize].fetch_add(1, Relaxed);
    if what == Drawn::Cut {
        LAUNCHES.fetch_add(launches as u64, Relaxed);
    }
    if (ALL.fetch_add(1, Relaxed) + 1).is_multiple_of(EVERY) {
        say();
    }
}

/// The proof line: what the draws since the last one came to, a frame, and what is cut so far.
pub(crate) fn say() {
    static LAST: Mutex<([u64; DRAWN], u64, u64)> = Mutex::new(([0; DRAWN], 0, 0));
    let now = (DREW.each_ref().map(|n| n.load(Relaxed)), LAUNCHES.load(Relaxed), crate::frame::current());
    let last = std::mem::replace(&mut *LAST.lock().unwrap_or_else(|e| e.into_inner()), now);
    let frames = now.2.saturating_sub(last.2).max(1) as f64;
    let drew: [f64; DRAWN] = std::array::from_fn(|i| now.0[i].saturating_sub(last.0[i]) as f64 / frames);
    let [buffers, bytes, meshlets, pieces] = CUT.each_ref().map(|n| n.load(Relaxed));
    let whole: Vec<String> = REASONS
        .iter()
        .zip(&NOT_CUT)
        .filter_map(|(why, n)| Some(n.load(Relaxed)).filter(|&n| n != 0).map(|n| format!("{why} {n}")))
        .collect();
    tracing::info!(
        target: "larp_gpu::host",
        "meshlets in pieces (LARP_MESHLET_CUT), a frame since the last line: {:.0} mesh draws in pieces, with {:.0} \
         launches; whole: {:.0} of a program or state that takes none, {:.0} of more than one instance, {:.0} with \
         meshlets elsewhere, {:.0} with a buffer not cut yet, {:.0} with one that cannot be, {:.0} without their \
         pipeline's variant. Since the start: {buffers} buffers cut, {meshlets} meshlets in {pieces} pieces, {:.1} MB, \
         {:.0} ms of a thread of ours; drawn whole: [{}]",
        drew[Drawn::Cut as usize],
        now.1.saturating_sub(last.1) as f64 / frames,
        drew[Drawn::Program as usize],
        drew[Drawn::Instances as usize],
        drew[Drawn::Elsewhere as usize],
        drew[Drawn::Asked as usize],
        drew[Drawn::Never as usize],
        drew[Drawn::Pipeline as usize],
        bytes as f64 / 1e6,
        CUT_US.load(Relaxed) as f64 / 1e3,
        whole.join(", ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_cut_unless_asked() {
        for off in [None, Some(""), Some("0"), Some(" off "), Some("False"), Some("no")] {
            assert_eq!(most_from(off), Some(0), "{off:?}");
        }
        for on in ["1", "on", " True ", "YES"] {
            assert_eq!(most_from(Some(on)), Some(MOST_PIECES), "{on:?}");
        }
        assert_eq!(most_from(Some("max1")), Some(1));
        assert_eq!(most_from(Some("MAX4")), Some(4));
        for unknown in ["max0", "max9", "max", "2", "todos"] {
            assert_eq!(most_from(Some(unknown)), None, "{unknown:?}");
        }
    }

    fn pieces(address: u64) -> Known {
        Known::Cut(Arc::new(Pieces { address, bytes: 256, at: vec![0, 128] }))
    }

    /// What is known of a view goes with the memory it begins in, and nothing else does.
    #[test]
    fn views_go_with_their_buffer() {
        let mut t = Table::default();
        t.set((0x1000, 64), Known::Asked);
        t.set((0x1000, 128), pieces(0x9000));
        t.set((0x1100, 64), Known::Whole);
        t.set((0x1200, 64), pieces(0xa000));
        // (answered: the same view, noted once)
        t.set((0x1000, 64), Known::Whole);
        assert_eq!(t.known.get(&(0x1000, 64)), Some(&Known::Whole));
        assert_eq!(t.views[&0x1000], [64, 128]);
        t.left(0x1000, 0x1200);
        assert_eq!(t.known.len(), 1);
        assert_eq!(t.known.get(&(0x1200, 64)), Some(&pieces(0xa000)));
        assert_eq!(t.views.len(), 1);
        t.left(0, 0x1200);
        assert_eq!(t.known.len(), 1);
        t.left(0x1200, 0x1201);
        assert!(t.known.is_empty() && t.views.is_empty());
    }

    /// Memory that is no piece of `crate::pieces` is not asked for.
    #[test]
    fn a_buffer_outside_the_pieces_is_drawn_whole() {
        assert_eq!(of(0x1000, 64), Err(Drawn::Elsewhere));
        assert_eq!(of(0x1000, 0), Err(Drawn::Elsewhere));
        assert!(!stands((0x1000, 64)));
    }

    /// Every way the cutter refuses a buffer has its words.
    #[test]
    fn a_reason_for_each_refusal() {
        use meshlets::Refusal;
        let last = [Refusal::Meshlets, Refusal::Short, Refusal::Vertex, Refusal::Pieces, Refusal::Far].map(|why| why as usize);
        assert_eq!(last, [0, 1, 2, 3, 4]);
        assert_eq!(last.len(), REFUSALS);
        assert_eq!(REASONS.len(), NO_ROOM + 1);
    }
}
