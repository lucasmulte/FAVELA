//! `LARP_TWIN_HOLD=1` (off unless given): the copy of a depth texture into its
//! colour twin waits for the first work that may name the twin, and is not
//! made where that work fills the whole twin.
//!
//! The host gives a depth texture no unordered access, so shaders write a
//! colour twin (`crate::resource::Twin`), given what the texture holds at the
//! title's barrier into UNORDERED_ACCESS (`HostList::twin_in`) and copied back
//! at the barrier out of it. The title makes its lights' shadow maps anew
//! each frame out of kept ones (`CS_DepthCopy`): a barrier takes some maps
//! into UNORDERED_ACCESS, the programs that cull the lights' casters run, then
//! one dispatch a map stores every texel of every slice and reads none. What
//! the twins were given at that barrier is written over unseen. It took the
//! card's graphics queue 0.12 ms a frame in a view with many such maps (a
//! motel's lamps) and 0.02 ms in views with one or two (22/12, 4K, the card's
//! times by phase).
//!
//! **Held.** With the switch a graphics list keeps the copies of such a
//! barrier ([`hold`]) in place of recording them, for depth textures of one
//! level and no stencil plane. They wait past the calls that only set state,
//! the title's waits, and the dispatches of the programs [`program`] knows.
//! Every other call on the list, its close, and any barrier that names the
//! texture again record them first, in their order ([`flush`]), at the places
//! where the title's waits held by `crate::barriers::merge` are recorded.
//!
//! **Not made.** The copy goes ([`filled`]) once a dispatch of the title's
//! depth copy that fills the whole twin ([`covers`]) has been recorded. A
//! dispatch the layer does not run (its pipeline still being made) leaves it.
//!
//! **Why no texel differs.** A twin is seen through unordered access alone,
//! and no work that could see it runs with its copy held:
//!
//! - the programs let past are few and told by their code's hash, and their
//!   code was read: [`Program::Buffers`] name no image to store into (nor to
//!   load from through unordered access), and [`Program::DepthCopy`] names one,
//!   by its table, which it stores into with no condition, four texels a
//!   thread, and never loads. Any other program, known or not, a replaced one
//!   among them, gets the copies first: some of the title's programs pick the
//!   image they store into by an index no table shows, so what a dispatch
//!   binds does not say enough;
//! - a copy recorded later in its list reads what it would have read at the
//!   barrier: the depth texture stays in the layout that barrier gave it (any
//!   other names it again and records the copy first) and nothing writes it
//!   there, for shaders write the twin. The barrier waits for what wrote the
//!   texture before every copy after it. The twin's own transitions stand
//!   around the copy wherever it is;
//! - the twin rests ready for shaders to write, copy or none.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::host::HostList;
use crate::resource::{HostTexture, Twin};

/// What `LARP_TWIN_HOLD` says (read once): `Some(true)`, copies are held;
/// `Some(false)`, recorded at the barrier as without the switch, counted for
/// the frame line; `None`, not set: neither.
fn asked() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = larp_core::switch::asked("LARP_TWIN_HOLD");
        if let Some(on) = asked {
            tracing::info!(
                target: "larp_gpu::host",
                on,
                "depth twins: a depth texture's copy into its twin held for the first work that may see it, and not \
                 made where the title's depth copy fills the whole twin (LARP_TWIN_HOLD; 0 counts them only)"
            );
        }
        asked
    })
}

/// Whether copies are held (`LARP_TWIN_HOLD=1`).
pub(crate) fn on() -> bool {
    asked() == Some(true)
}

/// What a compute program can do to a twin whose copy is held, by its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Program {
    /// Nothing: it stores into buffers alone and has no unordered view of an
    /// image.
    Buffers,
    /// The title's depth copy (`CS_DepthCopy`): it writes the one image its
    /// table names.
    DepthCopy,
    /// Any other: not known here.
    Other,
}

/// What is known of the title's compute program of hash `hash`. Each was read
/// (22/12): what it stores into, and what it has unordered views of.
pub(crate) fn program(hash: &str) -> Program {
    match hash {
        // BatchCullInitArgs; BatchCullMeshlets_ParaboloidShadows and the
        // program dispatched behind it: a typed buffer and a raw one each.
        "9146291b38ea9ce1" | "764ca63daec9c616" | "87bf9e3f2bf2f052" => Program::Buffers,
        "ec982aaadc623a49" => Program::DepthCopy,
        _ => Program::Other,
    }
}

/// What a dispatch does to the twins whose copies the list holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meets {
    /// Nothing: they wait on.
    Nothing,
    /// It fills this twin whole (its address) and names no other.
    Fills(usize),
    /// Not known: they are recorded first.
    Unknown,
}

/// Whether a dispatch of the depth copy ([`Program::DepthCopy`]) of `groups`
/// thread groups writes every texel of a twin of `size` texels and `slices`
/// slices. `view` is what its view shows of the twin: the level, the first
/// slice and how many (`None`: all of it); `first` the slice its constants
/// have it begin at. A group is 16 by 16 threads of four texels each and
/// writes one slice, the one of its number behind `first`.
pub(crate) fn covers(groups: [u32; 3], size: [u64; 2], slices: u32, view: Option<[u32; 3]>, first: u32) -> bool {
    const TEXELS: u64 = 32;
    let whole = view.is_none_or(|[level, from, count]| level == 0 && from == 0 && count >= slices);
    whole
        && first == 0
        && u64::from(groups[0]) * TEXELS >= size[0]
        && u64::from(groups[1]) * TEXELS >= size[1]
        && groups[2] >= slices
}

/// A copy held: its depth texture, its twin and the barrier's range.
type Waiting = (Arc<HostTexture>, Arc<Twin>, [u32; 6]);

/// A copy held, and whose: the addresses of its depth texture and its twin.
struct Entry<T> {
    depth: usize,
    twin: usize,
    copy: T,
}

/// The copies a host list holds, in the title's order
/// (`crate::barriers::merge::Waits` keeps them). What a copy is matters to
/// [`flush`] alone: the tests' are numbers.
pub(crate) struct Held<T = Waiting> {
    /// Some are held: read at every call on the list without the lock.
    any: AtomicBool,
    copies: Mutex<Vec<Entry<T>>>,
}

impl<T> Default for Held<T> {
    fn default() -> Self {
        Held { any: AtomicBool::new(false), copies: Mutex::new(Vec::new()) }
    }
}

impl<T> Held<T> {
    fn copies(&self) -> MutexGuard<'_, Vec<Entry<T>>> {
        self.copies.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn any(&self) -> bool {
        self.any.load(Relaxed)
    }

    /// As a list opens: nothing held.
    pub(crate) fn opened(&self) {
        if self.any.swap(false, Relaxed) {
            self.copies().clear();
        }
    }

    fn push(&self, depth: usize, twin: usize, copy: T) {
        self.copies().push(Entry { depth, twin, copy });
        self.any.store(true, Relaxed);
    }

    /// Whether a copy of the depth texture at `depth` is held.
    fn of_depth(&self, depth: usize) -> bool {
        self.any() && self.copies().iter().any(|e| e.depth == depth)
    }

    /// Whether a copy into the twin at `twin` is held.
    pub(crate) fn of_twin(&self, twin: usize) -> bool {
        self.any() && self.copies().iter().any(|e| e.twin == twin)
    }

    /// All of them, held no more.
    fn take(&self) -> Vec<T> {
        if !self.any.swap(false, Relaxed) {
            return Vec::new();
        }
        std::mem::take(&mut *self.copies()).into_iter().map(|e| e.copy).collect()
    }

    /// Those into the twin at `twin`, held no more; the others stay.
    fn let_go(&self, twin: usize) -> Vec<T> {
        let mut copies = self.copies();
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut *copies).into_iter().partition(|e| e.twin == twin);
        self.any.store(!kept.is_empty(), Relaxed);
        *copies = kept;
        gone.into_iter().map(|e| e.copy).collect()
    }
}

/// Copies and their bytes since the last frame line: asked for by the title's
/// barriers, of those held the ones never made, and the ones made later.
static COUNTS: [[AtomicU64; 2]; 3] = [const { [const { AtomicU64::new(0) }; 2] }; 3];
const ASKED: usize = 0;
const NOT_MADE: usize = 1;
const LATER: usize = 2;

fn count(what: usize, bytes: u64) {
    COUNTS[what][0].fetch_add(1, Relaxed);
    COUNTS[what][1].fetch_add(bytes, Relaxed);
}

/// How many slices the subresources `sub` (a barrier's range) of a texture of
/// one level and `slices` slices are.
fn slices_in(sub: [u32; 6], slices: u32) -> u32 {
    match sub {
        crate::barriers::WHOLE => slices,
        // One subresource by its number.
        [_, 0, ..] => 1,
        [_, _, _, count, ..] => count,
    }
}

/// The bytes a copy of the subresources `sub` into `twin` moves: of one level,
/// 16 or 32 bits a texel (`crate::resource`, `twin_texture`).
fn bytes(twin: &Twin, sub: [u32; 6]) -> u64 {
    const R16_TYPELESS: i32 = 53;
    // SAFETY: a live texture.
    let of = unsafe { twin.colour.texture.GetDesc() };
    let texel: u64 = if of.Format.0 == R16_TYPELESS { 2 } else { 4 };
    of.Width * u64::from(of.Height) * u64::from(slices_in(sub, u32::from(of.DepthOrArraySize))) * texel
}

/// Behind a barrier of the title's on `list`, a graphics queue's, that took
/// the subresources `sub` of `depth` into UNORDERED_ACCESS: whether the copy
/// into its twin is held. Otherwise the caller records it.
pub(crate) fn hold(list: &HostList, depth: &Arc<HostTexture>, twin: &Arc<Twin>, sub: [u32; 6]) -> bool {
    let Some(on) = asked() else { return false };
    // A stencil plane's twins go through a buffer and a pass; of several
    // levels the title's depth copy fills one.
    if twin.through.is_some() || twin.plane.is_some() || depth.shape()[0] != 1 {
        return false;
    }
    count(ASKED, bytes(twin, sub));
    if on {
        let (at, of) = (Arc::as_ptr(depth) as usize, Arc::as_ptr(twin) as usize);
        list.waits().twins.push(at, of, (depth.clone(), twin.clone(), sub));
    }
    on
}

/// Whether `list` holds copies: read before each dispatch.
#[inline]
pub(crate) fn waiting(list: &HostList) -> bool {
    list.waits().twins.any()
}

/// Before work on `list` that may see a twin: the copies held are recorded.
#[inline]
pub(crate) fn flush(list: &HostList) {
    if !waiting(list) {
        return;
    }
    for (depth, twin, sub) in list.waits().twins.take() {
        count(LATER, bytes(&twin, sub));
        list.twin_in(&depth, &twin, sub);
    }
}

/// Before a barrier call of the title's on `list` that names `textures`: if a
/// copy of one of them is held, all are recorded.
pub(crate) fn named(list: &HostList, textures: &[Arc<HostTexture>]) {
    if waiting(list) && textures.iter().any(|t| list.waits().twins.of_depth(Arc::as_ptr(t) as usize)) {
        flush(list);
    }
}

/// The dispatch that fills the whole twin at `twin` ([`Meets::Fills`]) was
/// recorded on `list`: what was held for that twin is not made.
pub(crate) fn filled(list: &HostList, twin: usize) {
    for (_, twin, sub) in list.waits().twins.let_go(twin) {
        count(NOT_MADE, bytes(&twin, sub));
    }
}

/// The copies' line, with each frame line.
pub(crate) fn line(frames: f64) {
    let Some(on) = asked() else { return };
    let [all, not_made, later] = COUNTS.each_ref().map(|c| c.each_ref().map(|n| n.swap(0, Relaxed) as f64 / frames));
    tracing::info!(
        target: "larp_gpu::host",
        "depth textures' copies into their twins per frame (LARP_TWIN_HOLD={}): {:.2} asked for ({:.2} MB); not made, \
         the title's depth copy filled the twin: {:.2} ({:.2} MB); held and made later: {:.2} ({:.2} MB)",
        u8::from(on),
        all[0],
        all[1] / 1e6,
        not_made[0],
        not_made[1] / 1e6,
        later[0],
        later[1] / 1e6,
    );
}

#[cfg(test)]
mod tests {
    use super::{Held, Program, covers, program, slices_in};

    #[test]
    fn only_the_programs_read_are_let_past() {
        for hash in ["9146291b38ea9ce1", "764ca63daec9c616", "87bf9e3f2bf2f052"] {
            assert_eq!(program(hash), Program::Buffers);
        }
        assert_eq!(program("ec982aaadc623a49"), Program::DepthCopy);
        // One that stores into an image by an index of its own, the tiled
        // lighting's, a cut hash, nothing.
        for hash in ["15830160012e9dc8", "f0c91b4d2578f5bf", "ec982aaadc623a4", ""] {
            assert_eq!(program(hash), Program::Other, "{hash}");
        }
    }

    #[test]
    fn a_dispatch_fills_a_twin_only_when_it_reaches_every_texel() {
        // The title's own (22/12): a map of one slice, one of three, a cube.
        assert!(covers([128, 128, 1], [4096, 4096], 1, None, 0));
        assert!(covers([32, 32, 3], [1024, 1024], 3, Some([0, 0, 3]), 0));
        assert!(covers([24, 24, 6], [768, 768], 6, Some([0, 0, u32::MAX]), 0));
        // A size that no whole number of groups makes.
        assert!(covers([4, 4, 1], [100, 100], 1, None, 0));
        assert!(!covers([3, 4, 1], [100, 100], 1, None, 0));
        assert!(!covers([4, 3, 1], [100, 100], 1, None, 0));
        // A slice short, or begun behind the first.
        assert!(!covers([32, 32, 2], [1024, 1024], 3, None, 0));
        assert!(!covers([32, 32, 3], [1024, 1024], 3, None, 1));
        // A view of another level, from another slice, of fewer slices.
        assert!(!covers([32, 32, 3], [1024, 1024], 3, Some([1, 0, 3]), 0));
        assert!(!covers([32, 32, 3], [1024, 1024], 3, Some([0, 1, 3]), 0));
        assert!(!covers([32, 32, 3], [1024, 1024], 3, Some([0, 0, 2]), 0));
        // No group, and no overflow.
        assert!(!covers([0, 128, 1], [4096, 4096], 1, None, 0));
        assert!(covers([u32::MAX; 3], [1 << 14, 1 << 14], 2048, None, 0));
    }

    #[test]
    fn a_barriers_range_is_counted_by_its_slices() {
        assert_eq!(slices_in(crate::barriers::WHOLE, 3), 3);
        // The fifth subresource by its number; the third slice; two from the second.
        assert_eq!(slices_in([4, 0, 0, 0, 0, 0], 6), 1);
        assert_eq!(slices_in([0, 1, 2, 1, 0, 1], 3), 1);
        assert_eq!(slices_in([0, 1, 1, 2, 0, 1], 3), 2);
    }

    #[test]
    fn copies_leave_in_the_order_they_came() {
        let held = Held::default();
        assert!(!held.any());
        assert!(held.take().is_empty());
        for (depth, twin, copy) in [(1, 11, 'a'), (2, 12, 'b'), (3, 13, 'c')] {
            held.push(depth, twin, copy);
        }
        assert!(held.any());
        assert!(held.of_depth(2) && held.of_twin(12));
        assert!(!held.of_depth(12) && !held.of_twin(2));
        assert_eq!(held.take(), ['a', 'b', 'c']);
        assert!(!held.any() && !held.of_depth(1));
        assert!(held.take().is_empty());
    }

    #[test]
    fn a_twin_filled_takes_its_own_copies_and_no_other() {
        let held = Held::default();
        // One slice at a time, another map's copy between two of them.
        for (depth, twin, copy) in [(1, 11, 10), (1, 11, 11), (2, 12, 20), (1, 11, 12)] {
            held.push(depth, twin, copy);
        }
        assert!(held.let_go(99).is_empty());
        assert_eq!(held.let_go(11), [10, 11, 12]);
        assert!(!held.of_twin(11) && !held.of_depth(1));
        assert!(held.any() && held.of_twin(12));
        assert_eq!(held.let_go(12), [20]);
        assert!(!held.any());
        assert!(held.take().is_empty());
    }

    #[test]
    fn a_list_opens_with_nothing_held() {
        let held = Held::default();
        held.push(1, 11, 'a');
        held.opened();
        assert!(!held.any() && !held.of_depth(1) && !held.of_twin(11));
        assert!(held.take().is_empty());
        held.push(2, 12, 'b');
        assert_eq!(held.take(), ['b']);
    }
}
