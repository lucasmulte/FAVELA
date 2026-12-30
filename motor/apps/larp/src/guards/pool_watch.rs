//! `LARP_POOL_WATCH` (on; it only reads): how full four of the title's pools get.
//!
//! - The six frame heaps (+0x31E30 allocates, from both ends). One that is full stops the title at
//!   +0x31F50 or +0x3202C. Read at each turn, before the heaps are emptied: exact.
//! - The constant heap (+0xF9F00, blocks of 16 bytes by a bitmap, a set bit free). Full, it gives
//!   out a block before its own first byte. Counted four times a second.
//! - The pool of asynchronous jobs ([`super::async_jobs`]). Read a hundred times a second, so a
//!   shorter peak is not seen.
//! - The depot of draw records ([`super::draw_records`]). Full, the title stopped at +0x4F3FC13.
//!   Counted four times a second by its byte per record, those given back in the frame included,
//!   as the title cannot take them yet.
//! - And what [`super::more_pools`] reads: things by name, the world's objects, the ray tracing's room.
//!
//! A line is written where the most used goes past the last one said by a twentieth of the pool,
//! from half of it on; in a run that comes near none of them there is none. The depot of draw
//! records speaks from a quarter on: that is half of the title's own number, which it was made
//! larger than, and says whether a run would have emptied it.
//!
//! The heaps' ends were read by PengVIn (`constant_heap.rs`, `spin_fixes_spare.rs`,
//! GPL-3.0-or-later), which gives both a spare one. That part is not here: the spare is address
//! space behind the title's reservation for its graphics regions, which our copy of them on the
//! card covers whole.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

use super::Image;
use super::async_jobs::{COUNT_AT, POOL, USED_AT};
use super::draw_records;
use super::more_pools;

pub const SWITCH: &str = "LARP_POOL_WATCH";

/// Per frame heap: its two cursors (the low half from the bottom, the high half from the top, both
/// from the base), and its bytes (u32).
const HEAPS: usize = 6;
const CURSORS: usize = 0x77A_E340;
const SIZES: usize = 0x77A_E260;
/// The allocator's `lea rax, [cursors]`, and the turn's `vpmovzxdq ymm0, [sizes]` that sets the
/// cursors by them.
const CURSORS_AT: (usize, &[u8]) = (0x3_1EE0, &[0x48, 0x8D, 0x05, 0x59, 0xC4, 0x77, 0x07]);
const SIZES_AT: (usize, &[u8]) = (0x267_8519, &[0xC4, 0xE2, 0x7D, 0x35, 0x05, 0x3E, 0x5D, 0x13, 0x05]);

/// The constant heap's bitmap (its address, its u32s) and the blocks it stands for.
const BITMAP: usize = 0x760_E170;
const WORDS: usize = 0x760_E178;
const BLOCKS: usize = 0x760_E17C;
/// `mov r9d, [blocks]`, and `mov r11d, [words]; mov r10, [bitmap]`.
const BLOCKS_AT: (usize, &[u8]) = (0xF_9F0A, &[0x44, 0x8B, 0x0D, 0x6B, 0x42, 0x51, 0x07]);
const WORDS_AT: (usize, &[u8]) = (0xF_9F21, &[0x44, 0x8B, 0x1D, 0x50, 0x42, 0x51, 0x07, 0x4C, 0x8B, 0x15, 0x41, 0x42, 0x51, 0x07]);
/// More u32s than this are no bitmap (the title's has some 37,000).
const MOST_WORDS: u32 = 1 << 20;

/// The image, once the frame heaps are watched (0: they are not).
static BASE: AtomicUsize = AtomicUsize::new(0);

/// From which part of a pool on it is spoken of: one in so many.
pub(super) const HALF: u64 = 2;
const QUARTER: u64 = 4;

/// Whether `used` of `room` is worth a line after `said`: from one in `part` on, by twentieths, and
/// full.
fn worth_saying(used: u64, said: u64, room: u64, part: u64) -> bool {
    room > 0 && used * part >= room && (used >= said + (room / 20).max(1) || (used >= room && said < room))
}

/// The bytes given out of a heap of `size` by its cursors; none where they are not one's.
fn heap_used(cursors: u64, size: u32) -> Option<u32> {
    let (bottom, top) = (cursors as u32, (cursors >> 32) as u32);
    (top <= size && bottom <= top).then(|| bottom + (size - top))
}

/// The frame heaps' turn is about to empty them (`crate::heap_events`, on the update thread).
pub(crate) fn frame_ends() {
    static SAID: [AtomicU32; HEAPS] = [const { AtomicU32::new(0) }; HEAPS];
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    for (heap, said) in SAID.iter().enumerate() {
        // SAFETY: the title's globals, compared at the start with the code that names them, mapped
        // for good; aligned, and written whole.
        let (cursors, size) = unsafe {
            (
                ((base + CURSORS + heap * 8) as *const u64).read_volatile(),
                ((base + SIZES + heap * 4) as *const u32).read_volatile(),
            )
        };
        let Some(used) = heap_used(cursors, size) else { continue };
        if worth_saying(used.into(), said.load(Ordering::Relaxed).into(), size.into(), HALF) {
            said.store(used, Ordering::Relaxed);
            tracing::info!(target: "larp_gpu::host", heap, used, size, percent = u64::from(used) * 100 / u64::from(size), "title guard: a frame heap's new most ({SWITCH})");
        }
    }
}

/// Reads `into.len()` bytes of ours at `at`; false where they are not there (the title may have
/// let them go as it ends).
fn read(at: usize, into: &mut [u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut got = 0;
    // SAFETY: our own process; an address that cannot be read is answered with false, and `into`
    // has the room asked for.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, into.as_mut_ptr().cast(), into.len(), &mut got) };
    ok != 0 && got == into.len()
}

pub(super) fn word(at: usize) -> Option<u32> {
    let mut b = [0; 4];
    read(at, &mut b).then(|| u32::from_le_bytes(b))
}

pub(super) fn address(at: usize) -> Option<usize> {
    let mut b = [0; 8];
    read(at, &mut b).then(|| u64::from_le_bytes(b) as usize).filter(|&a| a != 0)
}

/// The jobs in use and the pool's places.
fn jobs(base: usize) -> Option<(u64, u64)> {
    let pool = address(base + POOL)?;
    Some((word(pool + USED_AT)?.into(), word(pool + COUNT_AT)?.into()))
}

/// The constant heap's blocks in use and all of them, `bitmap` being room to read it into.
fn constants(base: usize, bitmap: &mut Vec<u8>) -> Option<(u64, u64)> {
    let (at, words, blocks) = (address(base + BITMAP)?, word(base + WORDS)?, word(base + BLOCKS)?);
    if words == 0 || words > MOST_WORDS || u64::from(blocks) > u64::from(words) * 32 {
        return None;
    }
    bitmap.resize(words as usize * 4, 0);
    read(at, bitmap).then(|| (u64::from(blocks) - free(bitmap, blocks), blocks.into()))
}

/// More records than this are no depot (its index has 17 bits).
const MOST_RECORDS: u32 = 1 << 17;

/// The draw records in use and the depot's places, `flags` being room to read its bytes into.
fn records(base: usize, flags: &mut Vec<u8>) -> Option<(u64, u64)> {
    let pool = address(base + draw_records::POOL)?;
    let (at, count) = (address(pool + draw_records::FLAGS_AT)?, word(pool + draw_records::COUNT_AT)?);
    if count == 0 || count > MOST_RECORDS {
        return None;
    }
    flags.resize(count as usize, 0);
    read(at, flags).then(|| (flags.iter().map(|f| u64::from(f & 1)).sum(), count.into()))
}

/// The set bits among the first `blocks` of `bitmap`.
fn free(bitmap: &[u8], blocks: u32) -> u64 {
    let (whole, rest) = bitmap.split_at(blocks as usize / 8);
    let last = rest.first().map_or(0, |b| b & ((1_u16 << (blocks % 8)) - 1) as u8);
    whole.iter().map(|b| u64::from(b.count_ones())).sum::<u64>() + u64::from(last.count_ones())
}

/// Says a new most of `what`, from one in `part` of it on.
pub(super) fn say(what: &str, now: Option<(u64, u64)>, said: &mut u64, part: u64) {
    let Some((used, room)) = now else { return };
    // (More in use than there are places: the two were read apart, or it is being made.)
    if used <= room && worth_saying(used, *said, room, part) {
        *said = used;
        tracing::info!(target: "larp_gpu::host", used, room, free = room - used, percent = used * 100 / room, "title guard: {what}: a new most ({SWITCH})");
    }
}

fn watch(base: usize, depot: bool, mut more: more_pools::Watch) {
    let (mut most_jobs, mut most_constants, mut most_records) = (0, 0, 0);
    let (mut bitmap, mut flags) = (Vec::new(), Vec::new());
    for round in 0_u32.. {
        more.look(round);
        say("asynchronous jobs", jobs(base), &mut most_jobs, HALF);
        if round % 25 == 0 {
            say("the constant heap's blocks", constants(base, &mut bitmap), &mut most_constants, HALF);
            if depot {
                say("draw records", records(base, &mut flags), &mut most_records, QUARTER);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether the code that names the pools is this build's.
pub fn known(image: Image) -> Result<(), String> {
    match image.other(&[CURSORS_AT, SIZES_AT, BLOCKS_AT, WORDS_AT]) {
        Some(why) => Err(why),
        None if [CURSORS + 8 * HEAPS, BLOCKS + 4, POOL + 8].iter().any(|&end| end > image.size) => Err("the image ends before the pools".into()),
        None => Ok(()),
    }
}

pub fn install(image: Image) -> Result<(), String> {
    known(image)?;
    let base = image.base;
    let (depot, more) = (draw_records::known(image).is_ok(), more_pools::Watch::new(image));
    std::thread::Builder::new().name("title pool watch".into()).spawn(move || watch(base, depot, more)).map_err(|e| e.to_string())?;
    BASE.store(base, Ordering::Release);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_names_the_places() {
        let to = |(at, bytes): (usize, &[u8]), end: usize| {
            let d = i32::from_le_bytes(bytes[end - 4..end].try_into().unwrap());
            (at + end).wrapping_add_signed(d as isize)
        };
        assert_eq!((to(CURSORS_AT, 7), to(SIZES_AT, 9)), (CURSORS, SIZES));
        assert_eq!((to(BLOCKS_AT, 7), to(WORDS_AT, 7), to(WORDS_AT, 14)), (BLOCKS, WORDS, BITMAP));
    }

    #[test]
    fn a_heap_is_used_from_both_ends() {
        let size = 0x100_0000;
        assert_eq!(heap_used(u64::from(size) << 32, size), Some(0));
        assert_eq!(heap_used(u64::from(size - 0x80) << 32 | 0x40, size), Some(0xC0));
        assert_eq!(heap_used(0x800 << 32 | 0x800, size), Some(size));
        // Not laid out yet, or no cursors at all.
        assert_eq!(heap_used(0, 0), Some(0));
        assert_eq!((heap_used(u64::MAX, size), heap_used(0x700 << 32 | 0x800, size)), (None, None));
    }

    #[test]
    fn a_new_most_is_said_from_half_on_by_twentieths() {
        let half = |used, said, room| worth_saying(used, said, room, HALF);
        assert!(!half(499, 0, 1000) && half(500, 0, 1000));
        assert!(!half(549, 500, 1000) && half(550, 500, 1000));
        assert!(half(1000, 990, 1000) && !half(1000, 1000, 1000));
        assert!(!half(0, 0, 0));
        // The depot of draw records: from half of the title's own 20,000 on.
        let depot = |used, said| worth_saying(used, said, 40_000, QUARTER);
        assert!(!depot(9_999, 0) && depot(10_000, 0) && !depot(11_999, 10_000) && depot(12_000, 10_000));
    }

    #[test]
    fn free_blocks_are_the_bits_of_the_heaps_own() {
        assert_eq!(free(&[0xFF, 0x0F, 0, 0], 32), 12);
        // Bits past the last block are none.
        assert_eq!((free(&[0xFF, 0xFF, 0xFF, 0xFF], 20), free(&[0xFF; 4], 3)), (20, 3));
    }

    #[test]
    fn the_records_in_use_are_the_flags_first_bits() {
        let flags = [1_u8, 0, 3, 2, 1];
        // The depot's descriptor, by a stand-in for the global that points at it.
        let depot = |count: u32| {
            let mut words = [0_u64; 6];
            words[0] = flags.as_ptr() as u64;
            words[4] = u64::from(count) << 32 | 48;
            words
        };
        let count = |depot: &[u64; 6]| {
            let global = depot.as_ptr() as u64;
            records((&raw const global as usize) - draw_records::POOL, &mut Vec::new())
        };
        assert_eq!(count(&depot(5)), Some((3, 5)));
        assert_eq!((count(&depot(0)), count(&depot(u32::MAX))), (None, None));
    }

    #[test]
    fn what_cannot_be_read_is_none() {
        let words = [7_u32, 0];
        assert_eq!(word(words.as_ptr() as usize), Some(7));
        assert_eq!((word(8), address(8), address(0)), (None, None, None));
    }
}
