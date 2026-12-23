//! Host textures for the textures the title places, cut from heaps that
//! stay.
//!
//! A committed texture is an allocation of the graphics kernel's on
//! Microsoft's runtime, and the title places textures by the thousand a
//! second while it streams: a capture of a drive had 171,774 of them in
//! 150 s at 0.31 ms each on the title's render thread, 72% of the time of
//! its long frames. A texture placed in a heap that
//! is there already asks the kernel for nothing.
//!
//! The heaps and their pieces are D3D12 Memory Allocator's (`d3d12ma/`,
//! built by `build.rs`), behind the functions here: heaps of [`block`]
//! bytes in two pools of the layer's, by what they may hold
//! (`d3d12ma/shim.cpp` has why the pools are the layer's and their heaps of
//! one size), and a piece taken back when the host destroys the texture
//! placed in it (the piece is the texture's private data).
//!
//! Whether a heap may be made for a texture is the budget's word
//! (`crate::cardmem::may_grow`): while the card's use with one more heap is
//! at or under the target, it may; from there a texture takes free space of
//! the heaps there are, which `crate::mips` holds free by dropping kept
//! textures. A texture that finds no room there has a heap made all the
//! same, counted: it is one the title shows. A texture larger than a heap
//! has a heap of its own, counted.
//!
//! A texture that takes 128 KiB or less at the default 64 KiB is placed
//! on 4 KiB instead where the host allows it and it then takes less
//! (`d3d12ma/shim.cpp` `on_4k`): the title streams tens of thousands of
//! textures smaller than 64 KiB, and at the default each takes that. They
//! have heaps of their own, so that their coming and going leaves the
//! larger textures' heaps whole spaces.
//! Counted with the budget's line (`crate::cardmem`).
//!
//! The layer lets a texture go only once the submissions that name
//! it have finished, so a piece is not taken again while the card may use
//! it. A piece holds what the texture before it held: the levels a
//! placement shows are uploaded before they are read
//! (`crate::texevents`).
//!
//! On a card of 6 GiB or less the heaps are of [`SMALL_CARD_BLOCK`] bytes
//! ([`block`]): port of larpcity/larp PR #4574 (iguessrob, GPL-3.0), with
//! the size larpcity/larp issue #5887 (Aduh17) measured on a 4 GB card.
//! A heap goes back only when it is empty, so the free space stranded in
//! heaps with a few textures left grows with the heap's size: on a 6 GB
//! card the heaps' free space went from 447 to 266 MB with 16 MiB heaps
//! (#4574), and on a 4 GB card the mean frame went from about 196 to about
//! 146 ms against 32 MiB heaps, in alternating pairs on an unmodified tree
//! (#5887). (Not 4 MiB: 2.6 times worse on a 4 GB card, #5256.)
//! `LARP_TEXHEAP_BLOCK_MB` sets the size for any card (see [`block_of`]).

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn larp_d3d12ma_create(device: *mut c_void, adapter: *mut c_void, block: u64, heaps: *mut *mut c_void) -> HRESULT;
    fn larp_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
    ) -> HRESULT;
    fn larp_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn larp_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
}

/// The size of a heap of the pools' on a card of more than
/// [`SMALL_CARD`]: textures of up to this are cut from such heaps (the
/// allocator's own default size for its heaps).
pub(crate) const BLOCK: u64 = 64 << 20;
/// The size of a heap on a card of [`SMALL_CARD`] or less (module comment).
pub(crate) const SMALL_CARD_BLOCK: u64 = 16 << 20;
/// Cards of this much of their own memory or less have heaps of
/// [`SMALL_CARD_BLOCK`] (larpcity/larp PR #4574: 6 GiB and under). A card
/// that says 0 (unknown) has the default.
pub(crate) const SMALL_CARD: u64 = 6 << 30;
/// What `LARP_TEXHEAP_BLOCK_MB` may ask for, in MiB: a size outside is not
/// taken (said once).
pub(crate) const ASKED_MB: std::ops::RangeInclusive<u64> = 8..=256;

/// The heap size for a card of `dedicated` bytes of its own memory (0:
/// unknown) when `LARP_TEXHEAP_BLOCK_MB` says `asked` (its text, if set): a
/// whole number of MiB in [`ASKED_MB`] wins for any card; else
/// [`SMALL_CARD_BLOCK`] on a card of [`SMALL_CARD`] or less, [`BLOCK`] on
/// any other. The second value: the text was set and is no such number.
pub(crate) fn block_of(dedicated: u64, asked: Option<&str>) -> (u64, bool) {
    let by_card = if dedicated != 0 && dedicated <= SMALL_CARD { SMALL_CARD_BLOCK } else { BLOCK };
    match asked.map(str::trim).filter(|t| !t.is_empty()) {
        None => (by_card, false),
        Some(text) => match text.parse::<u64>() {
            Ok(mb) if ASKED_MB.contains(&mb) => (mb << 20, false),
            _ => (by_card, true),
        },
    }
}

/// The heap size chosen when the allocator was made ([`block_of`]);
/// [`BLOCK`] until then.
static CHOSEN: AtomicU64 = AtomicU64::new(BLOCK);

/// The heap size of the pools in this run.
pub(crate) fn block() -> u64 {
    CHOSEN.load(Ordering::Relaxed)
}

/// The memory of the adapter `device` was made on that the rules by the
/// card's size go by (`crate::cardmem::own_memory`: its own, on a dedicated
/// card), in bytes; 0 where it cannot be asked (as an unknown card). A plain
/// query of DXGI's.
pub(crate) fn dedicated_of(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) -> u64 {
    // SAFETY: plain queries of live objects.
    unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter>(device.GetAdapterLuid()))
            .and_then(|a| a.GetDesc())
            .map_or(0, |d| crate::cardmem::own_memory(device, d.DedicatedVideoMemory as u64, d.SharedSystemMemory as u64))
    }
}

/// The allocator and its pools (the shim's `Heaps`), kept for the run.
struct Allocator(*mut c_void);
// SAFETY: D3D12 Memory Allocator's allocator is made for use from any
// thread (its own locks).
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

/// The rest after a failed make of the allocator, doubled at each failure
/// in a row up to [`MAX_RETRY_AFTER_MS`]: a lasting failure costs a try a
/// minute, not one at every placement.
const RETRY_AFTER_MS: u64 = 1000;
const MAX_RETRY_AFTER_MS: u64 = 60_000;

/// The rest after `failures` failed makes in a row.
fn retry_delay_ms(failures: u32) -> u64 {
    RETRY_AFTER_MS.saturating_mul(1u64 << failures.saturating_sub(1).min(6)).min(MAX_RETRY_AFTER_MS)
}

/// Whether a make may be tried at `now_ms`, the last failure at
/// `last_fail_ms` (0: none).
fn retry_due(last_fail_ms: u64, failures: u32, now_ms: u64) -> bool {
    last_fail_ms == 0 || now_ms.saturating_sub(last_fail_ms) >= retry_delay_ms(failures)
}

/// Lets the reservation of a make go, also if the make unwinds.
struct MakingGuard<'a>(&'a std::sync::Mutex<bool>);

impl Drop for MakingGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
    }
}

/// The allocator, kept for the run once made. A failed make is not kept:
/// it is tried again after a rest ([`retry_due`]), one make at a time, and
/// a placement that finds a make in progress or the rest running gets
/// `None` at once instead of waiting. Ported from larpcity/larp #4950
/// (saurabhbhoir456); before, the first failure held for the run.
struct AllocatorCell {
    allocator: OnceLock<Allocator>,
    making: std::sync::Mutex<bool>,
    last_fail_ms: AtomicU64,
    failures: std::sync::atomic::AtomicU32,
}

impl AllocatorCell {
    const fn new() -> Self {
        Self {
            allocator: OnceLock::new(),
            making: std::sync::Mutex::new(false),
            last_fail_ms: AtomicU64::new(0),
            failures: std::sync::atomic::AtomicU32::new(0),
        }
    }

    fn get(&self) -> Option<&Allocator> {
        self.allocator.get()
    }

    fn get_or_make(&self, now: impl Fn() -> u64, make: impl FnOnce() -> Option<Allocator>) -> Option<&Allocator> {
        if let Some(a) = self.get() {
            return Some(a);
        }
        let due = || retry_due(self.last_fail_ms.load(Ordering::Acquire), self.failures.load(Ordering::Relaxed), now());
        if !due() {
            return None;
        }
        let mut making = match self.making.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::WouldBlock) => return None,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        };
        if *making {
            return None;
        }
        *making = true;
        drop(making);
        let _making = MakingGuard(&self.making);
        if let Some(a) = self.get() {
            return Some(a);
        }
        if !due() {
            return None;
        }
        match make() {
            Some(a) => {
                self.failures.store(0, Ordering::Relaxed);
                self.last_fail_ms.store(0, Ordering::Release);
                let _ = self.allocator.set(a);
                self.get()
            }
            None => {
                let _ = self.failures.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| Some(n.saturating_add(1)));
                // Sampled after the make: the rest starts when it failed.
                self.last_fail_ms.store(now().max(1), Ordering::Release);
                None
            }
        }
    }
}

static ALLOCATOR: AllocatorCell = AllocatorCell::new();

/// The current run of failed makes was said at error level: the next are
/// said at debug, until one succeeds.
static MAKE_FAILURE_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The allocator is made (not in a make, not resting after a failure).
pub(crate) fn allocator_ready() -> bool {
    ALLOCATOR.get().is_some()
}

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    ALLOCATOR.get_or_make(crate::host::now_ms, || make_allocator(host))
}

fn make_allocator(host: &crate::host::Host) -> Option<Allocator> {
    // SAFETY: plain queries and object creation; the allocator
    // holds the device and the adapter it is given.
    let made = unsafe {
        (|| -> windows::core::Result<(Allocator, u64, bool)> {
            let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
            let dedicated = dedicated_of(&host.device);
            let asked = std::env::var("LARP_TEXHEAP_BLOCK_MB").ok();
            let (block, refused) = block_of(dedicated, asked.as_deref());
            if refused {
                tracing::warn!(
                    asked = asked.as_deref().unwrap_or(""),
                    "placed textures: LARP_TEXHEAP_BLOCK_MB is no whole number of MiB from {} to {}: the card's own size is used",
                    ASKED_MB.start(),
                    ASKED_MB.end()
                );
            }
            CHOSEN.store(block, Ordering::Relaxed);
            let mut allocator = std::ptr::null_mut();
            larp_d3d12ma_create(host.device.as_raw(), adapter.as_raw(), block, &mut allocator).ok()?;
            let by_env = asked.as_deref().is_some_and(|t| !t.trim().is_empty()) && !refused;
            Ok((Allocator(allocator), dedicated, by_env))
        })()
    };
    match made {
        Ok((allocator, dedicated, by_env)) => {
            MAKE_FAILURE_SAID.store(false, Ordering::Relaxed);
            tracing::info!(
                target: "larp_gpu::host",
                card_mb = dedicated >> 20,
                small_card = dedicated != 0 && dedicated <= SMALL_CARD,
                by_env,
                "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the \
                 layer's pools, a heap made while the card's budget allows",
                block() >> 20
            );
            Some(allocator)
        }
        Err(e) => {
            if MAKE_FAILURE_SAID.swap(true, Ordering::Relaxed) {
                tracing::debug!(error = %e, "placed textures: no allocator for their host textures: none is made");
            } else {
                tracing::error!(
                    error = %e,
                    "placed textures: no allocator for their host textures: none is made (tried again after a rest of \
                     1 s, doubled at each failure up to a minute)"
                );
            }
            None
        }
    }
}

/// A host texture of `desc` (the host's layout) in `state`, placed in a
/// piece of a heap of the allocator's (module comment: whether one may be
/// made for it). `None`, said once, if the allocator or the host refuses
/// it.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved) = (0u64, 0u32, 0u64);
    let grow = crate::cardmem::may_grow(block());
    // SAFETY: the allocator and the device are live; `desc` is a whole
    // description the caller holds; the out pointers are ours.
    let made = unsafe {
        larp_d3d12ma_texture(
            allocator.0,
            host.device.as_raw(),
            desc,
            state.0,
            grow.into(),
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
        )
    };
    if made.is_err() || texture.is_null() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(made),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    match how & 3 {
        1 => crate::cardmem::add(crate::cardmem::PAST_TARGET, 1),
        2 => crate::cardmem::add(crate::cardmem::OWN_HEAP, 1),
        _ => {}
    }
    crate::cardmem::add(crate::cardmem::PLACED, 1);
    if how & 4 != 0 {
        crate::cardmem::add(crate::cardmem::PLACED_SMALL, 1);
        crate::cardmem::add(crate::cardmem::PLACED_SMALL_SAVED, saved);
    }
    crate::made::at("texture placed in a heap", bytes);
    // SAFETY: a reference the call gave us.
    Some(unsafe { ID3D12Resource::from_raw(texture) })
}

/// The bytes of the heaps on the card and, of them, those in pieces taken
/// (the allocator's own counts); `None` before the first texture. A piece
/// given back is free space of its heap, for the next texture: the heap
/// itself goes back to the system only when it is empty, so letting
/// textures go lowers the second figure and, as a rule, not the card's
/// memory in use.
pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe { larp_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

/// The pools' heaps, their count and bytes, and the bytes of all the
/// allocator's heaps (the rest are heaps of one texture); `None` before
/// the first texture. A pass over the heaps: for a line, not a frame.
pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe {
        larp_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        larp_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}

#[cfg(test)]
mod block_tests {
    use super::*;

    // The retry tests: ported from larpcity/larp #4950 (saurabhbhoir456).
    #[test]
    fn a_failed_make_rests_before_the_next_try() {
        assert!(retry_due(0, 0, 0));
        assert!(!retry_due(100, 1, 1099));
        assert!(retry_due(100, 1, 1100));
        assert!(!retry_due(1100, 2, 3099));
        assert!(retry_due(1100, 2, 3100));
        assert_eq!(retry_delay_ms(1), 1000);
        assert_eq!(retry_delay_ms(2), 2000);
        assert_eq!(retry_delay_ms(3), 4000);
        assert_eq!(retry_delay_ms(7), MAX_RETRY_AFTER_MS);
        assert_eq!(retry_delay_ms(u32::MAX), MAX_RETRY_AFTER_MS);
    }

    #[test]
    fn a_failed_make_is_tried_again_after_the_rest_and_a_made_one_is_kept() {
        use std::cell::Cell;
        let cell = AllocatorCell::new();
        let tries = Cell::new(0);
        let now = Cell::new(10);
        let fail = || {
            tries.set(tries.get() + 1);
            None
        };
        assert!(cell.get_or_make(|| now.get(), fail).is_none());
        assert_eq!(tries.get(), 1);
        // Resting: no try.
        now.set(500);
        assert!(cell.get_or_make(|| now.get(), fail).is_none());
        assert_eq!(tries.get(), 1);
        // Rested: tried, and kept once made (a dangling pointer nothing reads).
        now.set(1010);
        let made = || {
            tries.set(tries.get() + 1);
            Some(Allocator(std::ptr::dangling_mut()))
        };
        assert!(cell.get_or_make(|| now.get(), made).is_some());
        assert_eq!(tries.get(), 2);
        assert!(cell.get_or_make(|| now.get(), || panic!("made again")).is_some());
        // The rest starts when the make failed, not when it began.
        let slow = AllocatorCell::new();
        let clock = Cell::new(0);
        assert!(slow.get_or_make(|| clock.get(), || { clock.set(5000); None }).is_none());
        clock.set(5999);
        assert!(slow.get_or_make(|| clock.get(), || panic!("tried while resting")).is_none());
    }

    #[test]
    fn a_make_in_progress_turns_others_away_and_an_unwound_one_lets_go() {
        let cell = AllocatorCell::new();
        let inner = cell.get_or_make(|| 1, || {
            assert!(cell.get_or_make(|| 1, || panic!("a second make")).is_none());
            None
        });
        assert!(inner.is_none());
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cell.get_or_make(|| 5000, || panic!("injected"));
        }));
        assert!(unwound.is_err());
        assert!(!*cell.making.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// larpcity/larp PR #4574's thresholds: 6 GiB and under, 16 MiB heaps;
    /// above, and a card that says nothing, the allocator's default.
    #[test]
    fn small_cards_get_16_mib_heaps_and_others_keep_64() {
        const GIB: u64 = 1 << 30;
        assert_eq!(block_of(0, None), (BLOCK, false));
        assert_eq!(block_of(512 << 20, None), (SMALL_CARD_BLOCK, false), "an integrated card's carve-out");
        assert_eq!(block_of(4 * GIB, None), (SMALL_CARD_BLOCK, false));
        assert_eq!(block_of(5_966 << 20, None), (SMALL_CARD_BLOCK, false), "#4574's GTX 1660 SUPER");
        assert_eq!(block_of(6 * GIB, None), (SMALL_CARD_BLOCK, false));
        assert_eq!(block_of(6 * GIB + 1, None), (BLOCK, false));
        assert_eq!(block_of(8 * GIB, None), (BLOCK, false));
        assert_eq!(block_of(16 * GIB, None), (BLOCK, false));
        assert_eq!(SMALL_CARD_BLOCK, 16 << 20);
        // Whole 64 KiB pieces (the placement alignment) fit a heap exactly.
        assert_eq!(SMALL_CARD_BLOCK % (64 << 10), 0);
    }

    #[test]
    fn the_variable_sets_any_card_s_heaps_within_its_range_and_else_is_refused() {
        const GIB: u64 = 1 << 30;
        assert_eq!(block_of(16 * GIB, Some("16")), (16 << 20, false));
        assert_eq!(block_of(4 * GIB, Some(" 32 ")), (32 << 20, false));
        assert_eq!(block_of(4 * GIB, Some("64")), (64 << 20, false), "back to the default on a small card");
        assert_eq!(block_of(0, Some("8")), (8 << 20, false));
        assert_eq!(block_of(0, Some("256")), (256 << 20, false));
        // Empty is not set.
        assert_eq!(block_of(4 * GIB, Some("")), (SMALL_CARD_BLOCK, false));
        // Outside the range, or no number: the card's own size, said.
        for text in ["4", "7", "257", "0", "-16", "16.5", "16MB", "big"] {
            assert_eq!(block_of(4 * GIB, Some(text)), (SMALL_CARD_BLOCK, true), "{text}");
            assert_eq!(block_of(16 * GIB, Some(text)), (BLOCK, true), "{text}");
        }
    }

    #[test]
    fn the_block_is_the_default_until_the_allocator_is_made() {
        if ALLOCATOR.get().is_none() {
            assert_eq!(block(), BLOCK);
        }
    }
}

#[cfg(test)]
mod search_tests {
    //! The allocator's search of one heap (`BlockMetadata_TLSF::
    //! CreateAllocationRequest`), on virtual blocks: no device.
    //! Port of larpcity/larp#3700 (popgirl993), GPL-3.0.
    use std::ffi::c_void;
    use std::time::{Duration, Instant};

    unsafe extern "C" {
        fn larp_d3d12ma_test_heap(pieces: u32, piece: u64) -> *mut c_void;
        fn larp_d3d12ma_test_ask(heap: *mut c_void, bytes: u64, align: u64, rounds: u32) -> u32;
        fn larp_d3d12ma_test_heap_of(sizes: *const u64, count: u32, holes: u32) -> *mut c_void;
        fn larp_d3d12ma_test_place(heap: *mut c_void, bytes: u64, align: u64, flags: u32) -> u64;
        fn larp_d3d12ma_test_heap_free(heap: *mut c_void);
    }

    /// `ALLOCATION_FLAG_STRATEGY_MIN_MEMORY` and `_MIN_TIME`.
    const MIN_MEMORY: u32 = 0x0001_0000;
    const MIN_TIME: u32 = 0x0002_0000;

    const PIECE: u64 = 64 << 10;

    /// A heap of `pieces` 64 KiB pieces with every other one free.
    struct Fragmented(*mut c_void);

    impl Fragmented {
        fn new(pieces: u32) -> Self {
            // SAFETY: a plain function of the shim's; no device is used.
            let heap = unsafe { larp_d3d12ma_test_heap(pieces, PIECE) };
            assert!(!heap.is_null());
            Self(heap)
        }

        /// How many of `rounds` requests for `bytes` the heap refuses.
        fn refused(&self, bytes: u64, rounds: u32) -> u32 {
            // SAFETY: the heap is live until drop.
            unsafe { larp_d3d12ma_test_ask(self.0, bytes, PIECE, rounds) }
        }

        /// What one refusal of two pieces' bytes takes: the least of
        /// several timed runs.
        fn refusal(&self, rounds: u32) -> Duration {
            let run = || {
                let from = Instant::now();
                assert_eq!(self.refused(2 * PIECE, rounds), rounds);
                from.elapsed() / rounds
            };
            (0..7).map(|_| run()).min().unwrap()
        }
    }

    impl Drop for Fragmented {
        fn drop(&mut self) {
            // SAFETY: made by `new`, freed once.
            unsafe { larp_d3d12ma_test_heap_free(self.0) }
        }
    }

    #[test]
    fn a_fragmented_heap_places_what_fits_and_refuses_what_does_not() {
        let heap = Fragmented::new(1024);
        assert_eq!(heap.refused(PIECE / 4, 64), 0);
        assert_eq!(heap.refused(PIECE, 64), 0);
        assert_eq!(heap.refused(PIECE + 1, 64), 64);
        assert_eq!(heap.refused(2 * PIECE, 64), 64);
        assert_eq!(heap.refused(PIECE, 64), 0, "a refusal leaves the heap as it was");
    }

    /// The search still goes on to the lists of larger pieces when the
    /// first one it finds does not fit: a 96 KiB hole at 64 KiB cannot
    /// hold 64 KiB on 256 KiB, the 128 KiB hole at 256 KiB can, and it is
    /// in a later list.
    #[test]
    fn a_piece_in_a_later_list_is_found_when_the_first_fails_alignment() {
        const K: u64 = 1 << 10;
        let sizes = [64 * K, 96 * K, 96 * K, 128 * K, 128 * K];
        // SAFETY: plain functions of the shim's; no device is used.
        let heap = Fragmented(unsafe { larp_d3d12ma_test_heap_of(sizes.as_ptr(), 5, 0b01010) });
        assert!(!heap.0.is_null());
        // SAFETY: the heap is live until drop.
        let place = |bytes, align, flags| unsafe { larp_d3d12ma_test_place(heap.0, bytes, align, flags) };
        assert_eq!(place(96 * K, 1, MIN_MEMORY), 64 * K, "the first hole is where the test means it to be");
        assert_eq!(place(128 * K, 1, MIN_MEMORY), 256 * K, "and the second");
        for (flags, name) in [(0, "default"), (MIN_TIME, "MIN_TIME"), (MIN_MEMORY, "MIN_MEMORY")] {
            assert_eq!(place(64 * K, 256 * K, flags), 256 * K, "{name}");
        }
        assert_eq!(place(64 * K, 512 * K, 0), u64::MAX, "no hole starts on 512 KiB");
    }

    /// The search gives the same answers as the released file's, so
    /// only its cost can be told apart: it must not walk every free
    /// piece of a heap to refuse. The assertion is on the ratio of two
    /// times measured here, each the least of seven runs: about 1 now,
    /// about 300 with the released file (113 us against 0.36 us upstream).
    #[test]
    fn a_refusal_does_not_walk_the_free_pieces() {
        let (few, many) = (Fragmented::new(16), Fragmented::new(64 << 10));
        let (few, many) = (few.refusal(20_000), many.refusal(200));
        println!("a refusal by a heap of 8 free pieces {few:?}, of 32,768 free pieces {many:?}");
        assert!(many < few * 32, "8 free pieces {few:?}, 32,768 free pieces {many:?}");
    }
}
