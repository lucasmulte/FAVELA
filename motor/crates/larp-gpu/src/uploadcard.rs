//! `LARP_TEX_UPLOAD_CARD`: the upload memory of the title's texture objects
//! (`crate::texevents` `ObjectUpload`: a video's planes at the player's
//! write-back, textures the title unmapped or wrote under a lock) in the
//! card's own memory, mapped for the CPU (a GPU upload heap, the large BAR).
//!
//! Those textures go up at the title's events: their bytes are detiled into
//! upload memory there, and one list ahead of the next submission's copies
//! them into the host textures (`Host::object_send`). Without the switch that
//! upload memory is the PC's, so the card reads every byte over the bus on
//! the graphics queue, and every list of the frame stands behind it: 0.18 to
//! 0.44 ms of the queue a frame in three 4K scenes, 0.7 ms with the menu's 4K
//! video alone (12.7 MB a frame, some 18 GB/s; 22/12). With it the bytes
//! cross the bus as the CPU's writes, on the thread that had the event, while
//! the card works on something else, and the copies read them where they lie.
//!
//! Nothing else moves: the same texels, detiled at the same event, copied by
//! the same commands in the same list at the same place of the queue.
//!
//! What must hold, and what keeps it:
//!
//! - **The bytes are in before a copy of them is submitted.** The mapping is
//!   write-combined: a store fence stands behind the last byte, before the
//!   upload is queued ([`written`]).
//! - **A piece is not written again under a copy.** Pieces are cut front to
//!   back from arenas of [`ARENA`] bytes, and an arena is started again only
//!   once no piece of it waits for a submission and the last submission that
//!   took one has finished ([`Arenas::cut`]).
//! - **No byte of an earlier upload is shown.** The PC's arenas are new
//!   memory each time; these come round again with their last bytes in them.
//!   The detiler writes every element of every level it is given, at the
//!   sizes the copies' footprints have (`larp_formats::texture`, `dim`), and
//!   a copy takes nothing of what lies between the rows.
//! - **The CPU never reads it back.** The detiler only writes its rows, and
//!   nobody asks for an object upload's bytes again. The mip handles' uploads
//!   are not here for that reason (`crate::mips`, `level_image`).
//!
//! Where the host has no such heap or refuses its memory, where every arena
//! is in use, and for an upload larger than one, the upload goes through the
//! PC's memory as without the switch.
//!
//! What it costs is on the line too: the title's threads write over the bus
//! instead of into their caches, so their time for each MB ([`line`], with the
//! switch and without) says whether the card's gain is paid for on them. The
//! first arena is made as the title begins its frames ([`frame`]), not at the
//! first video's picture.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// Bytes of an arena: more than two frames of the largest uploads seen (a
/// 4K video's three planes, 12.7 MB; five videos at once, 13.6 MB).
const ARENA: u64 = 32 << 20;
/// The most arenas made: what the submissions in the air hold of such
/// frames, with room. One is made only where none can be started again.
const MOST: usize = 4;
/// `D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT`: where a piece begins.
const PLACEMENT: u64 = 512;

/// What `LARP_TEX_UPLOAD_CARD` says (read once): `Some(true)`, the uploads'
/// bytes in the card's memory; `Some(false)`, the uploads as without the
/// switch, counted for the frame line; `None`, not set: neither.
fn asked() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = larp_core::switch::asked("LARP_TEX_UPLOAD_CARD");
        if let Some(on) = asked {
            tracing::info!(
                target: "larp_gpu::host",
                on,
                "texture objects' uploads: written straight into the card's memory where the host maps it for the CPU \
                 (LARP_TEX_UPLOAD_CARD; 0 counts them only)"
            );
        }
        asked
    })
}

/// One arena: what of it is cut, and until when.
struct Arena<M> {
    memory: M,
    /// Bytes cut since it was last started.
    used: u64,
    /// Pieces cut that no submission took and nobody gave back.
    waiting: u32,
    /// The last submission that took a piece of it.
    sent_in: u64,
}

/// Why no piece was cut.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Lack {
    /// An arena is to be made first.
    Arena,
    /// None can be: the upload goes through the PC's memory.
    Room,
}

/// The arenas. They know nothing of what their memory is: the tests' is
/// none. (`crate::copyback::hop` cuts from some of its own.)
pub(crate) struct Arenas<M> {
    /// Bytes of an arena, and the most arenas made.
    size: u64,
    most: usize,
    arenas: Vec<Arena<M>>,
    /// The arena pieces are cut from now.
    current: usize,
    /// The host refused an arena's memory: none is asked for again.
    refused: bool,
}

impl<M> Arenas<M> {
    pub(crate) const fn new(size: u64, most: usize) -> Self {
        Arenas { size, most, arenas: Vec::new(), current: 0, refused: false }
    }

    /// A piece of `len` bytes: its arena, and where it begins there, on
    /// [`PLACEMENT`]. It waits until [`Arenas::taken`] or
    /// [`Arenas::given_back`]. `finished`: the last submission the card has
    /// finished.
    pub(crate) fn cut(&mut self, len: u64, finished: u64) -> Result<(usize, u64), Lack> {
        let len = len.max(1).next_multiple_of(PLACEMENT);
        if len > self.size {
            return Err(Lack::Room);
        }
        if self.arenas.get(self.current).is_none_or(|a| a.used + len > self.size) {
            let idle = self.arenas.iter().position(|a| a.waiting == 0 && a.sent_in <= finished);
            let Some(idle) = idle else {
                return Err(if self.refused || self.arenas.len() >= self.most { Lack::Room } else { Lack::Arena });
            };
            self.arenas[idle].used = 0;
            self.current = idle;
        }
        let a = &mut self.arenas[self.current];
        let at = a.used;
        a.used += len;
        a.waiting += 1;
        Ok((self.current, at))
    }

    /// An arena of `memory`, from which pieces are cut from now on.
    pub(crate) fn add(&mut self, memory: M) {
        self.arenas.push(Arena { memory, used: 0, waiting: 0, sent_in: 0 });
        self.current = self.arenas.len() - 1;
    }

    /// The host refused an arena's memory: none is asked for again.
    pub(crate) fn refuse(&mut self) {
        self.refused = true;
    }

    /// The arenas made so far.
    pub(crate) fn made(&self) -> usize {
        self.arenas.len()
    }

    /// The memory of arena `arena`.
    pub(crate) fn memory(&self, arena: usize) -> &M {
        &self.arenas[arena].memory
    }

    /// Submission `number` took a piece of arena `arena`.
    pub(crate) fn taken(&mut self, arena: usize, number: u64) {
        let a = &mut self.arenas[arena];
        a.waiting = a.waiting.saturating_sub(1);
        a.sent_in = a.sent_in.max(number);
    }

    /// A piece of arena `arena` goes to no submission.
    fn given_back(&mut self, arena: usize) {
        self.taken(arena, 0);
    }
}

/// An arena's buffer in the card's memory, and its mapping.
struct Memory(ID3D12Resource, *mut u8);
// SAFETY: a D3D12 resource (free-threaded) and its persistent mapping, of
// which each piece is written only by the thread that cut it.
unsafe impl Send for Memory {}

static ARENAS: Mutex<Arenas<Memory>> = Mutex::new(Arenas::new(ARENA, MOST));

fn arenas() -> MutexGuard<'static, Arenas<Memory>> {
    ARENAS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Upload memory in the card's memory for one texture's upload.
pub(crate) struct Piece {
    pub(crate) buffer: ID3D12Resource,
    /// Where it begins in `buffer`, on [`PLACEMENT`].
    pub(crate) offset: u64,
    /// Where the CPU writes it.
    pub(crate) data: *mut u8,
    /// The arena it was cut from, for [`written`] and [`taken`].
    pub(crate) arena: usize,
}

/// The memory of an arena. Called with no lock held: a creation is a driver
/// call, and a submission takes the arenas' lock.
fn make() -> Option<Memory> {
    let (buffer, data) = crate::host::host()?.card_mapped_buffer(crate::hostmem::Pool::Upload, ARENA)?;
    crate::host::name(&buffer, || "texture objects' upload memory in the card's memory".into());
    Some(Memory(buffer, data))
}

/// With each frame the title begins (`crate::frame`): the first arena, once,
/// as soon as the host's device is there.
pub(crate) fn frame() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.load(Ordering::Relaxed) || asked() != Some(true) || crate::host::host_if_made().is_none() {
        return;
    }
    DONE.store(true, Ordering::Relaxed);
    // (Made with the arenas' lock free. If an upload made one meanwhile there
    // are two, of the most there may be.)
    let none = arenas().made() == 0;
    if none {
        match make() {
            Some(memory) => arenas().add(memory),
            None => arenas().refuse(),
        }
    }
}

/// `len` bytes of upload memory in the card's memory, or none: the switch is
/// off, or the upload goes through the PC's memory (the module's text).
pub(crate) fn cut(len: u64) -> Option<Piece> {
    if asked() != Some(true) {
        return None;
    }
    let mut made: Option<Memory> = None;
    loop {
        {
            let mut arenas = arenas();
            if let Some(memory) = made.take() {
                arenas.add(memory);
            }
            match arenas.cut(len, crate::host::finished()) {
                Ok((arena, offset)) => {
                    let Memory(buffer, data) = arenas.memory(arena);
                    // SAFETY: inside the arena's mapping ([`ARENA`] bytes).
                    let data = unsafe { data.add(offset as usize) };
                    return Some(Piece { buffer: buffer.clone(), offset, data, arena });
                }
                Err(Lack::Room) => return None,
                Err(Lack::Arena) => {}
            }
        }
        made = make();
        if made.is_none() {
            arenas().refuse();
            return None;
        }
    }
}

/// Since the last frame line, of the uploads written into the card's memory
/// and of those that went through the PC's: how many, their bytes, and the
/// nanoseconds the title's threads took to detile them.
static WRITTEN: [[AtomicU64; 3]; 2] = [const { [const { AtomicU64::new(0) }; 3] }; 2];

/// The time a detiling begins, where the uploads are counted.
pub(crate) fn began() -> Option<Instant> {
    asked().map(|_| Instant::now())
}

/// An upload of `bytes` bytes was detiled into a piece of arena `arena`, or
/// into the PC's memory (`None`): before it is queued. `whole`: whether it
/// could be; if not it goes to no submission. `began`: [`began`]'s answer.
pub(crate) fn written(arena: Option<usize>, bytes: u64, began: Option<Instant>, whole: bool) {
    if let Some(arena) = arena {
        // SAFETY: a store fence: the bytes are out of the write-combining
        // buffers before a submission can take the upload.
        unsafe { std::arch::x86_64::_mm_sfence() };
        if !whole {
            arenas().given_back(arena);
        }
    }
    if let Some(began) = began
        && whole
    {
        let [uploads, sum, ns] = &WRITTEN[usize::from(arena.is_none())];
        uploads.fetch_add(1, Ordering::Relaxed);
        sum.fetch_add(bytes, Ordering::Relaxed);
        ns.fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// The upload of a piece of arena `arena` went out ahead of submission
/// `number`: the arena is started again no sooner than that one has finished.
pub(crate) fn taken(arena: usize, number: u64) {
    arenas().taken(arena, number);
}

/// The uploads' line, with each frame line.
pub(crate) fn line(frames: f64) {
    let Some(on) = asked() else { return };
    let [card, pc] = WRITTEN.each_ref().map(|w| w.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames));
    let made = arenas().made();
    tracing::info!(
        target: "larp_gpu::host",
        "texture objects' uploads per frame (LARP_TEX_UPLOAD_CARD={}): written into the card's memory {:.1} ({:.2} MB, \
         {:.3} ms of the title's threads; {} arenas of {} MB), through the PC's memory {:.1} ({:.2} MB, {:.3} ms)",
        u8::from(on),
        card[0],
        card[1] / 1e6,
        card[2] / 1e6,
        made,
        ARENA >> 20,
        pc[0],
        pc[1] / 1e6,
        pc[2] / 1e6,
    );
}

#[cfg(test)]
mod tests {
    use super::{ARENA, Arenas, Lack, MOST, PLACEMENT};

    fn uploads() -> Arenas<()> {
        Arenas::new(ARENA, MOST)
    }

    #[test]
    fn pieces_are_cut_front_to_back_on_the_placement() {
        let mut a = uploads();
        assert_eq!(a.cut(1000, 0), Err(Lack::Arena));
        a.add(());
        assert_eq!(a.cut(1000, 0), Ok((0, 0)));
        assert_eq!(a.cut(PLACEMENT, 0), Ok((0, 1024)));
        assert_eq!(a.cut(0, 0), Ok((0, 1536)));
        assert_eq!(a.cut(1, 0), Ok((0, 2048)));
    }

    #[test]
    fn an_upload_larger_than_an_arena_has_no_room() {
        let mut a = uploads();
        assert_eq!(a.cut(ARENA + 1, 0), Err(Lack::Room));
        a.add(());
        assert_eq!(a.cut(ARENA + 1, 0), Err(Lack::Room));
        assert_eq!(a.cut(ARENA, 0), Ok((0, 0)));
    }

    #[test]
    fn an_arena_starts_again_once_nothing_waits_and_its_last_submission_has_finished() {
        let mut a = uploads();
        a.add(());
        let half = ARENA / 2;
        assert_eq!(a.cut(half, 0), Ok((0, 0)));
        assert_eq!(a.cut(half, 0), Ok((0, half)));
        // Full, and both pieces wait.
        assert_eq!(a.cut(half, u64::MAX), Err(Lack::Arena));
        a.taken(0, 7);
        assert_eq!(a.cut(half, u64::MAX), Err(Lack::Arena));
        a.taken(0, 9);
        assert_eq!(a.cut(half, 8), Err(Lack::Arena));
        assert_eq!(a.cut(half, 9), Ok((0, 0)));
        // Started again, it is cut on from where it was.
        assert_eq!(a.cut(half, 9), Ok((0, half)));
    }

    #[test]
    fn a_piece_given_back_holds_nothing() {
        let mut a = uploads();
        a.add(());
        assert_eq!(a.cut(ARENA, 0), Ok((0, 0)));
        assert_eq!(a.cut(1, 0), Err(Lack::Arena));
        a.given_back(0);
        assert_eq!(a.cut(1, 0), Ok((0, 0)));
        // An older submission's number does not go back.
        a.taken(0, 5);
        assert_eq!(a.cut(ARENA, 4), Err(Lack::Arena));
        a.arenas[0].waiting = 1;
        a.given_back(0);
        assert_eq!(a.arenas[0].sent_in, 5);
    }

    #[test]
    fn no_arena_is_asked_for_past_the_most_nor_once_refused() {
        let mut a = uploads();
        for _ in 0..MOST {
            assert_eq!(a.cut(ARENA, 0), Err(Lack::Arena));
            a.add(());
            assert!(a.cut(ARENA, 0).is_ok());
        }
        assert_eq!(a.cut(1, 0), Err(Lack::Room));
        a.taken(2, 3);
        assert_eq!(a.cut(1, 3), Ok((2, 0)));
        let mut refused = uploads();
        refused.refuse();
        assert_eq!(refused.cut(1, 0), Err(Lack::Room));
    }

    /// Frames of uploads of any size over a card that finishes submissions
    /// some frames late: no piece shares a byte with one whose copy may not
    /// have run.
    #[test]
    fn no_piece_is_cut_over_one_still_in_the_air() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let mut a = uploads();
        // Arena, first byte, end, and the submission that took it.
        let mut air: Vec<(usize, u64, u64, u64)> = Vec::new();
        let (mut finished, mut through_the_pc) = (0, 0);
        for number in 1..=4000u64 {
            let mut frame = Vec::new();
            for _ in 0..next(12) {
                let most = if next(4) == 0 { 9 << 20 } else { 64 << 10 };
                let len = 1 + next(most);
                let cut = match a.cut(len, finished) {
                    Err(Lack::Arena) => {
                        a.add(());
                        a.cut(len, finished)
                    }
                    cut => cut,
                };
                let Ok((arena, at)) = cut else {
                    through_the_pc += 1;
                    continue;
                };
                assert!(at.is_multiple_of(PLACEMENT) && at + len <= ARENA);
                assert!(
                    air.iter().all(|&(i, from, to, _)| i != arena || at + len <= from || to <= at),
                    "submission {number}: a piece over another's bytes"
                );
                if next(20) == 0 {
                    a.given_back(arena);
                } else {
                    air.push((arena, at, at + len, u64::MAX));
                    frame.push(arena);
                }
            }
            for arena in frame {
                a.taken(arena, number);
            }
            for piece in air.iter_mut().filter(|p| p.3 == u64::MAX) {
                piece.3 = number;
            }
            // The card is up to three submissions behind.
            finished = finished.max(number.saturating_sub(next(4)));
            air.retain(|p| p.3 > finished);
        }
        assert!(a.arenas.len() <= MOST);
        assert!(through_the_pc < 400, "{through_the_pc} uploads found no room");
    }

    /// The arenas come round with old bytes in them, so what a copy takes of
    /// a level must all be written: every element, at the sizes D3D12 gives
    /// the level's footprint.
    #[test]
    fn the_detiler_writes_every_element_a_copy_takes() {
        use larp_formats::texture::{Desc, Dimension, Layout, Swizzle};
        const OLD: u8 = 0xa5;
        const NEW: u8 = 0x3c;
        for swizzle in [Swizzle::LINEAR, Swizzle::SW_4KB_S, Swizzle::SW_64KB_S, Swizzle::SW_64KB_D] {
            for (width, height, block, element_bytes, mips) in
                [(960, 544, 1, 1, 1), (257, 131, 1, 4, 8), (250, 130, 4, 8, 7), (64, 64, 4, 16, 7), (3, 1, 1, 2, 2)]
            {
                let desc = Desc {
                    dimension: Dimension::Tex2d,
                    width,
                    height,
                    depth: 1,
                    mips,
                    element_bytes,
                    block,
                    samples: 1,
                    swizzle,
                };
                let layout = Layout::new(&desc).expect("a layout of the console's");
                let tiled = vec![NEW; layout.size as usize];
                for mip in 0..mips {
                    let row = ((width >> mip).max(1).div_ceil(block) * element_bytes) as usize;
                    let rows = (height >> mip).max(1).div_ceil(block) as usize;
                    let pitch = row.next_multiple_of(256);
                    let mut linear = vec![OLD; pitch * rows];
                    layout.detile(&tiled, mip, 0, &mut linear, pitch, pitch * rows).expect("detiled");
                    for (y, line) in linear.chunks(pitch).enumerate() {
                        assert!(
                            line[..row].iter().all(|&b| b == NEW),
                            "{desc:?}: level {mip}, row {y}: a byte of an earlier upload is left"
                        );
                    }
                }
            }
        }
    }
}
