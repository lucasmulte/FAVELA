//! Host copies of memory the GPU owns outside the title's alias pool
//! (`crate::shadow`'s owned copies), placed in heaps shared by many.
//!
//! Each such copy was a committed buffer of its own. Making one is a call
//! into the kernel, 1 to 3 ms on an RTX 5060, on the title's render thread
//! that binds the view asking for it. A frame reset made about 210 of them
//! in one frame (190 to 370 ms of the reset's stall), and the world's entry
//! 2,320 (640 ms). Placing a buffer in a heap made already takes
//! microseconds.
//!
//! A copy is placed at the next free offset of the heap made last, and a
//! range is never placed twice: a heap is zeroed when it is made, so a copy
//! starts with zeroed bytes, as a committed buffer did. When a copy does not
//! fit, a new heap is made and the last one is let go here: each placed copy
//! holds its heap (`crate::poolheap::hold`), so a heap goes with the last
//! copy in it, after the card is done with that copy. A copy larger than
//! [`LARGEST`] is committed as before, and so is one whose heap or placement
//! the host refuses.
//!
//! **What heaps keep.** A copy that lives on keeps its whole heap, with the
//! ranges of copies gone before it. So the bytes of the copies alive
//! (`Counts::live`) and of the heaps they keep (`Counts::kept`) are
//! counted, and a heap is made only while the heaps kept, with it, stay
//! within twice the copies alive and [`SLACK`] ([`may_grow`]). Past that a
//! copy is committed on its own until copies are let go. So the heaps
//! kept never pass twice the most bytes of copies alive at once, the slack
//! and the heap being filled; a committed buffer each kept the bytes alive.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, ID3D12Heap,
};

/// The bytes of a heap.
const HEAP: u64 = 16 << 20;
/// The largest copy placed: one heap holds 16 of them at least.
const LARGEST: u64 = 1 << 20;
/// A buffer's placement alignment.
const ALIGN: u64 = 1 << 16;
/// What the heaps kept may hold past twice the copies alive.
const SLACK: u64 = 64 << 20;

/// The bytes of copies placed and alive, and of the heaps that hold them
/// (with the one placed in now).
#[derive(Default)]
struct Counts {
    live: AtomicU64,
    kept: AtomicU64,
}

static COUNTS: Counts = Counts {
    live: AtomicU64::new(0),
    kept: AtomicU64::new(0),
};

/// A heap's share of `Counts::kept`, given back when the last copy in it
/// and the heap's turn as the one placed in are over.
struct Book {
    counts: &'static Counts,
}

impl Drop for Book {
    fn drop(&mut self) {
        self.counts.kept.fetch_sub(HEAP, Relaxed);
    }
}

/// A copy's place: kept with the copy, it counts the copy's bytes as alive
/// and its heap as kept until the copy is let go.
pub(crate) struct Placed {
    book: Arc<Book>,
    bytes: u64,
}

impl Drop for Placed {
    fn drop(&mut self) {
        self.book.counts.live.fetch_sub(self.bytes, Relaxed);
    }
}

/// Where in a heap whose next free offset is `next` a buffer of `size`
/// bytes goes (the offset, and the next free one after it); `None` if it
/// does not fit.
fn fit(next: u64, size: u64) -> Option<(u64, u64)> {
    let at = next.checked_next_multiple_of(ALIGN)?;
    let end = at.checked_add(size.checked_next_multiple_of(ALIGN)?)?;
    (end <= HEAP).then_some((at, end))
}

/// Whether one more heap may be made for a copy of `size` bytes, with
/// `live` bytes of copies alive and `kept` bytes of heaps kept.
fn may_grow(live: u64, kept: u64, size: u64) -> bool {
    kept.saturating_add(HEAP)
        <= live
            .saturating_add(size)
            .saturating_mul(2)
            .saturating_add(SLACK)
}

/// The heap placed in now, and its next free offset.
struct Now<H> {
    heap: H,
    next: u64,
    book: Arc<Book>,
}

/// The heaps copies are placed in, of `H` (a host heap; a stand-in in the
/// tests).
struct Slabs<H> {
    counts: &'static Counts,
    now: Option<Now<H>>,
}

/// What a placement gave: the heap, the offset and the place to keep with
/// the copy (`None`: commit it on its own), and the heap placed in before,
/// if it was let go, to drop once the lock is let go: it may be the last
/// reference to the heap, and its release waits in the driver.
/// Port of larpcity/larp#6276 (Yahiake), GPL-3.0.
struct Placing<H> {
    placed: Option<(H, u64, Placed)>,
    gone: Option<H>,
}

impl<H: Clone> Slabs<H> {
    /// A heap and an offset in it, never placed before, for a buffer of
    /// `size` bytes, made by `make` if the last does not hold it; no
    /// placement for a copy to commit on its own.
    fn place(&mut self, size: u64, make: impl FnOnce() -> Option<H>) -> Placing<H> {
        let mut out = Placing { placed: None, gone: None };
        if size == 0 || size > LARGEST {
            return out;
        }
        let bytes = size.next_multiple_of(ALIGN);
        let counts = self.counts;
        if let Some(n) = self.now.as_mut()
            && let Some((at, end)) = fit(n.next, bytes)
        {
            n.next = end;
            counts.live.fetch_add(bytes, Relaxed);
            let placed = Placed {
                book: n.book.clone(),
                bytes,
            };
            out.placed = Some((n.heap.clone(), at, placed));
            return out;
        }
        // The last heap is let go here: the copies in it hold it. Its book
        // goes now (an atomic); the heap after the lock (larpcity/larp#6276).
        out.gone = self.now.take().map(|n| n.heap);
        if !may_grow(counts.live.load(Relaxed), counts.kept.load(Relaxed), bytes) {
            return out;
        }
        let Some(heap) = make() else { return out };
        let Some((at, end)) = fit(0, bytes) else { return out };
        counts.kept.fetch_add(HEAP, Relaxed);
        let book = Arc::new(Book { counts });
        counts.live.fetch_add(bytes, Relaxed);
        let placed = Placed {
            book: book.clone(),
            bytes,
        };
        self.now = Some(Now {
            heap: heap.clone(),
            next: end,
            book,
        });
        out.placed = Some((heap, at, placed));
        out
    }

    /// [`Slabs::place`]'s first half, for [`place_unlocked`]: a placement
    /// in the heap placed in now, or else that heap let go (`gone`) and
    /// leave to make one (`Ok(None)`), unless no heap may be made (`Err`).
    /// `bytes` is on [`ALIGN`] already.
    fn try_place(&mut self, bytes: u64) -> (Result<Option<(H, u64, Placed)>, ()>, Option<H>) {
        let counts = self.counts;
        if let Some(n) = self.now.as_mut()
            && let Some((at, end)) = fit(n.next, bytes)
        {
            n.next = end;
            counts.live.fetch_add(bytes, Relaxed);
            let placed = Placed { book: n.book.clone(), bytes };
            return (Ok(Some((n.heap.clone(), at, placed))), None);
        }
        // As in `place`: the last heap is let go, the copies in it hold it.
        let gone = self.now.take().map(|n| n.heap);
        if !may_grow(counts.live.load(Relaxed), counts.kept.load(Relaxed), bytes) {
            return (Err(()), gone);
        }
        (Ok(None), gone)
    }

    /// [`Slabs::place`]'s second half, for [`place_unlocked`], with `heap`
    /// made with no lock held: looked at again under the lock, as another
    /// placer may have installed a heap meanwhile (then the copy goes there
    /// and `heap` comes back unused) or the bound may have been reached
    /// (no placement, `heap` back). Else `heap` is installed, the heap
    /// placed in before handed back as let go. What comes back is dropped
    /// by the caller after the lock.
    fn install_and_place(&mut self, bytes: u64, heap: H) -> (Option<(H, u64, Placed)>, Option<H>, Option<H>) {
        let counts = self.counts;
        if let Some(n) = self.now.as_mut()
            && let Some((at, end)) = fit(n.next, bytes)
        {
            n.next = end;
            counts.live.fetch_add(bytes, Relaxed);
            let placed = Placed { book: n.book.clone(), bytes };
            return (Some((n.heap.clone(), at, placed)), Some(heap), None);
        }
        let gone = self.now.take().map(|n| n.heap);
        if !may_grow(counts.live.load(Relaxed), counts.kept.load(Relaxed), bytes) {
            return (None, Some(heap), gone);
        }
        let Some((at, end)) = fit(0, bytes) else { return (None, Some(heap), gone) };
        counts.kept.fetch_add(HEAP, Relaxed);
        let book = Arc::new(Book { counts });
        counts.live.fetch_add(bytes, Relaxed);
        let placed = Placed { book: book.clone(), bytes };
        self.now = Some(Now { heap: heap.clone(), next: end, book });
        (Some((heap, at, placed)), None, gone)
    }
}

/// [`Slabs::place`] with the heap made with no lock held: the 16 MiB
/// `CreateHeap` is a kernel call, and under `SLABS` every other placement
/// (each owned copy a recording thread binds) waited on it. Two placers
/// short of room at once may each make a heap; the one that comes second
/// places in the first one's and lets its own go, after the lock.
/// Adapted from larpcity/larp#5400 (qwe4559999), GPL-3.0: only its
/// unlocked heap creation; its placing of uploaded and mirrored copies in
/// these heaps is not taken (see `crate::shadow`: uploaded copies are cut
/// from the card heaps, #5119, and small mirrored copies from the shared
/// heaps of `crate::heaps` already).
fn place_unlocked<H: Clone>(slabs: &Mutex<Slabs<H>>, size: u64, make: impl FnOnce() -> Option<H>) -> Option<(H, u64, Placed)> {
    if size == 0 || size > LARGEST {
        return None;
    }
    let bytes = size.next_multiple_of(ALIGN);
    let (step, gone) = slabs.lock().unwrap_or_else(|e| e.into_inner()).try_place(bytes);
    drop(gone);
    match step {
        Ok(Some(hit)) => return Some(hit),
        Err(()) => return None,
        Ok(None) => {}
    }
    let heap = make()?;
    let (placed, unused, gone) = slabs.lock().unwrap_or_else(|e| e.into_inner()).install_and_place(bytes, heap);
    drop(unused);
    drop(gone);
    placed
}

/// Whether the owned copies' heaps are made with no lock held
/// ([`place_unlocked`], larpcity/larp#5400). `LARP_SLAB_HEAP_UNLOCKED=0`:
/// made under `SLABS`, as before.
fn unlocked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_SLAB_HEAP_UNLOCKED", "owned copies' heaps made outside the slab lock")
}

static SLABS: Mutex<Slabs<ID3D12Heap>> = Mutex::new(Slabs {
    counts: &COUNTS,
    now: None,
});

/// Whether owned copies are placed in slab heaps at all (`LARP_COPY_SLAB`,
/// default on; `0`/`off`: each is committed on its own, for A/B). From
/// skuza-oss/vodka#1634 (VGLALALA).
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_COPY_SLAB", "owned-copy slab heaps")
}

/// A heap and an offset in it, never placed before, for a buffer of
/// `size` bytes, and the place to keep with the copy; `None` for a copy to
/// commit on its own.
pub(crate) fn place(size: u64) -> Option<(ID3D12Heap, u64, Placed)> {
    if !enabled() {
        return None;
    }
    if unlocked() {
        return place_unlocked(&SLABS, size, make);
    }
    let p = SLABS.lock().unwrap_or_else(|e| e.into_inner()).place(size, make);
    // After the lock: the heap let go may be released here
    // (larpcity/larp#6276).
    drop(p.gone);
    p.placed
}

fn make() -> Option<ID3D12Heap> {
    let host = crate::host::host()?;
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: HEAP,
        Properties: D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
    let Some(heap) = made.as_ref().ok().and(heap) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(error = ?made.err(), "host copies: no heap to place them in: each is made on its own (said once)")
        });
        return None;
    };
    crate::hostmem::heap(crate::hostmem::Pool::Copies, &heap);
    crate::host::name(&heap, || "host copies of memory the GPU owns".to_owned());
    tracing::debug!(
        live_mb = COUNTS.live.load(Relaxed) >> 20,
        kept_mb = (COUNTS.kept.load(Relaxed) + HEAP) >> 20,
        "host copies: a heap made for copies of memory the GPU owns"
    );
    Some(heap)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts() -> &'static Counts {
        Box::leak(Box::default())
    }

    #[test]
    fn copies_are_placed_one_after_another_on_64_kib() {
        assert_eq!(fit(0, 1), Some((0, ALIGN)));
        assert_eq!(fit(ALIGN, 3 * ALIGN), Some((ALIGN, 4 * ALIGN)));
        assert_eq!(fit(ALIGN + 1, ALIGN), Some((2 * ALIGN, 3 * ALIGN)));
    }

    #[test]
    fn a_copy_that_does_not_fit_asks_for_a_new_heap() {
        assert_eq!(fit(HEAP - ALIGN, ALIGN), Some((HEAP - ALIGN, HEAP)));
        assert_eq!(fit(HEAP - ALIGN, ALIGN + 1), None);
        assert_eq!(fit(HEAP, 1), None);
        assert_eq!(fit(u64::MAX - 1, ALIGN), None);
    }

    #[test]
    fn the_largest_copy_fits_a_fresh_heap_many_times() {
        const { assert!(LARGEST <= HEAP / 16) };
        assert_eq!(fit(0, LARGEST), Some((0, LARGEST)));
    }

    #[test]
    fn copies_and_heaps_are_counted_until_let_go() {
        let c = counts();
        let mut slabs = Slabs::<u32> {
            counts: c,
            now: None,
        };
        let a = slabs.place(1, || Some(1)).placed.unwrap();
        let b = slabs.place(ALIGN + 1, || unreachable!()).placed.unwrap();
        assert_eq!((a.0, a.1, b.0, b.1), (1, 0, 1, ALIGN));
        assert_eq!(
            (c.live.load(Relaxed), c.kept.load(Relaxed)),
            (3 * ALIGN, HEAP)
        );
        assert!(slabs.place(LARGEST + 1, || unreachable!()).placed.is_none());
        drop((a, b));
        assert_eq!(c.live.load(Relaxed), 0);
        // The heap placed in now is still kept.
        assert_eq!(c.kept.load(Relaxed), HEAP);
        slabs.now = None;
        assert_eq!(c.kept.load(Relaxed), 0);
    }

    /// The heap let go for a new one comes back to the caller (to be
    /// dropped after the lock), also when no new heap may be made; its
    /// share of the heaps kept goes at once (larpcity/larp#6276).
    #[test]
    fn the_heap_let_go_is_handed_back() {
        let c = counts();
        let mut slabs = Slabs::<u32> { counts: c, now: None };
        let first = slabs.place(LARGEST, || Some(1));
        assert!(first.gone.is_none());
        let (_, _, keep) = first.placed.unwrap();
        // Fill heap 1, then one more: heap 2 is made and heap 1 handed back.
        let mut alive = vec![keep];
        while slabs.now.as_ref().is_some_and(|n| fit(n.next, LARGEST).is_some()) {
            alive.push(slabs.place(LARGEST, || unreachable!()).placed.unwrap().2);
        }
        let second = slabs.place(LARGEST, || Some(2));
        assert_eq!(second.gone, Some(1));
        assert_eq!(second.placed.as_ref().map(|p| (p.0, p.1)), Some((2, 0)));
        drop(alive);
        drop(second);
        // No new heap may be made (nothing alive, the bound reached): the
        // heap let go still comes back.
        c.kept.store(4 * HEAP + SLACK, Relaxed);
        while slabs.now.as_ref().is_some_and(|n| fit(n.next, LARGEST).is_some()) {
            drop(slabs.place(LARGEST, || unreachable!()));
        }
        let refused = slabs.place(LARGEST, || unreachable!());
        assert!(refused.placed.is_none());
        assert_eq!(refused.gone, Some(2));
    }

    /// Two placers short of room at once each make a heap with no lock
    /// held: the first installs its own, the second places in it and gets
    /// its own back to drop; with the bound reached meanwhile, a made heap
    /// comes back unused. Adapted from larpcity/larp#5400.
    #[test]
    fn heaps_made_unlocked_are_installed_once() {
        let c = counts();
        let slabs = Mutex::new(Slabs::<u32> { counts: c, now: None });
        // Both miss.
        assert!(matches!(slabs.lock().unwrap().try_place(ALIGN), (Ok(None), None)));
        assert!(matches!(slabs.lock().unwrap().try_place(ALIGN), (Ok(None), None)));
        let mut g = slabs.lock().unwrap();
        let (first, unused, gone) = g.install_and_place(ALIGN, 101);
        let first = first.unwrap();
        assert_eq!((first.0, first.1, unused, gone), (101, 0, None, None));
        let (second, unused, gone) = g.install_and_place(ALIGN, 202);
        let second = second.unwrap();
        assert_eq!((second.0, second.1, unused, gone), (101, ALIGN, Some(202), None));
        assert_eq!(c.kept.load(Relaxed), HEAP);
        assert_eq!(c.live.load(Relaxed), 2 * ALIGN);
        // Heap 101 full: the next miss lets it go; the bound reached while
        // the heap was made unlocked, it comes back unused.
        g.now.as_mut().unwrap().next = HEAP;
        drop(g);
        c.kept.store(2 * c.live.load(Relaxed) + SLACK, Relaxed);
        assert!(matches!(slabs.lock().unwrap().try_place(ALIGN), (Err(()), Some(101))));
        let (capped, unused, gone) = slabs.lock().unwrap().install_and_place(ALIGN, 303);
        assert!(capped.is_none());
        assert_eq!((unused, gone), (Some(303), None));
        assert!(slabs.lock().unwrap().now.is_none());
        drop((first, second));
    }

    /// The unlocked path places as [`Slabs::place`] does: one after another
    /// in a heap, a new heap when it is full, none past the largest copy.
    #[test]
    fn the_unlocked_path_places_one_after_another() {
        let c = counts();
        let slabs = Mutex::new(Slabs::<u32> { counts: c, now: None });
        let a = place_unlocked(&slabs, 1, || Some(1)).unwrap();
        let b = place_unlocked(&slabs, ALIGN + 1, || unreachable!()).unwrap();
        assert_eq!((a.0, a.1, b.0, b.1), (1, 0, 1, ALIGN));
        assert!(place_unlocked(&slabs, LARGEST + 1, || unreachable!()).is_none());
        assert!(place_unlocked(&slabs, 0, || unreachable!()).is_none());
        slabs.lock().unwrap().now.as_mut().unwrap().next = HEAP;
        let d = place_unlocked(&slabs, ALIGN, || Some(2)).unwrap();
        assert_eq!((d.0, d.1), (2, 0));
        assert_eq!(c.live.load(Relaxed), 4 * ALIGN);
        drop((a, b, d));
        assert_eq!(c.live.load(Relaxed), 0);
        // Heap 2 is still the one placed in.
        assert_eq!(c.kept.load(Relaxed), HEAP);
    }

    /// Places 200,000 copies of 64 KiB, the `n`th let go `life(n)` copies
    /// later (never for `None`), and checks after each that the heaps kept
    /// stay within twice the most copies alive so far, the slack and the
    /// heap being filled. Returns the copies placed, those left to commit,
    /// and the bytes of copies alive and of heaps kept at the end.
    fn churn(life: impl Fn(u32) -> Option<u32>) -> (u32, u32, u64, u64) {
        let c = counts();
        let mut slabs = Slabs::<u32> {
            counts: c,
            now: None,
        };
        let mut alive: std::collections::BTreeMap<u32, Vec<Placed>> = Default::default();
        let mut forever = Vec::new();
        let (mut placed, mut committed, mut most) = (0, 0, 0);
        for n in 0..200_000u32 {
            alive.remove(&n);
            match slabs.place(ALIGN, || Some(n)).placed {
                Some((_, _, p)) => {
                    placed += 1;
                    match life(n) {
                        Some(l) => alive.entry(n + l.max(1)).or_default().push(p),
                        None => forever.push(p),
                    }
                }
                None => committed += 1,
            }
            let (live, kept) = (c.live.load(Relaxed), c.kept.load(Relaxed));
            most = most.max(live);
            assert!(
                kept <= 2 * most + SLACK + HEAP,
                "kept {kept} most alive {most} at {n}"
            );
        }
        (
            placed,
            committed,
            c.live.load(Relaxed),
            c.kept.load(Relaxed),
        )
    }

    /// Copies let go after a few hundred others, as a frame's are: all are
    /// placed.
    #[test]
    fn short_lived_copies_are_all_placed() {
        let (placed, committed, _, kept) = churn(|n| Some(200 + n % 300));
        assert_eq!((placed, committed), (200_000, 0));
        // The copies of about two heaps alive at the end.
        assert!(kept <= 3 * HEAP, "kept {kept}");
    }

    /// Lifetimes from one copy to about 100,000, spread: the heaps kept stay
    /// within the bound, and every copy is placed or committed.
    #[test]
    fn staggered_lifetimes_stay_within_the_bound() {
        let (placed, committed, _, _) = churn(|n| Some(n.wrapping_mul(2_654_435_761) % 100_000));
        assert_eq!(placed + committed, 200_000);
    }

    /// One copy in seven kept for good pins every heap: past the bound the
    /// rest are committed on their own, and the heaps kept stay within it.
    #[test]
    fn copies_kept_for_good_fall_back_to_their_own_buffers() {
        let (placed, committed, _, _) = churn(|n| (n % 7 != 0).then_some(300));
        assert!(
            placed > 0 && committed > 0,
            "placed {placed} committed {committed}"
        );
    }
}
