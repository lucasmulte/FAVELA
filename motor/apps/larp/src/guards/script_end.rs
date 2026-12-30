//! `LARP_SCRIPT_END` (on): the scripts' objects are collected until none is left as a session ends.
//!
//! As a session ends (another save, the way out) the title takes its scripts down, has their objects
//! collected (+0x29DFB69 calls +0x4046C20), then takes down the pools the objects were in, and stops
//! itself where a pool still has one. An object with something to do at its end keeps all it names
//! until that is done, which is after the collection. The collection answers whether any had
//! something to do, and elsewhere the title repeats it until none has (+0x29DFF17, +0x29E7B9F,
//! +0x29E7BD1, +0x2BC13A1); here it does it once.
//!
//! It is repeated here in the same way, [`MOST`] times at the most. The first is the title's: where
//! that finds nothing left to do, nothing differs.
//!
//! From leonida's `script_end.rs` (GPL-3.0-or-later); the call, what is around it and four of the
//! others were read again in the title.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::Image;

pub const SWITCH: &str = "LARP_SCRIPT_END";

/// Objects that make new ones at their end could go on for ever.
const MOST: u32 = 64;

/// The title's one collection and what it calls: no arguments, al its answer, which is not looked at.
pub const CALL: (usize, [u8; 5]) = (0x29D_FB69, [0xE8, 0xB2, 0x70, 0x66, 0x01]);
const COLLECTION: usize = 0x404_6C20;
/// The 36 bytes around the call and the 31 of the collection, by [`super::fnv`].
const AROUND: (usize, usize, u64) = (0x29D_FB5A, 36, 0x6640_FA8F_53D3_B460);
const COLLECTS: (usize, usize, u64) = (COLLECTION, 31, 0x4A2B_6165_6A37_3EBE);

static COLLECT: AtomicUsize = AtomicUsize::new(0);

/// Repeats `collect` until nothing had to be done; how many times it ran.
fn until_none(mut collect: impl FnMut() -> bool) -> u32 {
    (1..=MOST).find(|_| !collect()).unwrap_or(MOST)
}

extern "system" fn collected() -> u8 {
    // SAFETY: the title's function, set before the call was aimed here, on the thread that made the call.
    let collect = unsafe { std::mem::transmute::<usize, extern "system" fn() -> u8>(COLLECT.load(Ordering::Acquire)) };
    let times = until_none(|| collect() != 0);
    tracing::info!(target: "larp_gpu::host", times, "title guard: the scripts' objects were collected as the session ended ({SWITCH})");
    0
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if let Some((rva, ..)) = [AROUND, COLLECTS].iter().find(|&&(rva, len, sum)| !image.hashes_to(rva, len, sum)) {
        return Err(super::other_code(*rva));
    }
    COLLECT.store(image.base + COLLECTION, Ordering::Release);
    // SAFETY: a direct call of the mapped image (compared with what is around it), of a function
    // without arguments whose answer the title does not look at.
    unsafe { larp_loader::call_site(image.base + CALL.0, &CALL.1, collected as *const () as usize) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_collection_is_repeated_while_an_object_had_something_to_do() {
        let times = |mut left: u32| {
            let mut times = 0;
            let said = until_none(|| {
                times += 1;
                let some = left != 0;
                left = left.saturating_sub(1);
                some
            });
            assert_eq!(said, times);
            times
        };
        assert_eq!([0, 1, 3].map(times), [1, 2, 4]);
        assert_eq!(times(1000), MOST, "and not for ever");
        assert_eq!((CALL.0 + 5).wrapping_add_signed(i32::from_le_bytes(CALL.1[1..].try_into().unwrap()) as isize), COLLECTION);
    }
}
