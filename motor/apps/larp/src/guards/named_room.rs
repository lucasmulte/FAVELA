//! More places in two of the title's pools that end it when they are full.
//!
//! `LARP_NAMED_ROOM` (on): the pool of what the title keeps by its name (textures above all; elements
//! of 16 bytes, its pointer at +0x98D26A0) is made with 60,000 places where the title asks for fewer
//! (40,000 by the projects named below). The next one wanted past them ends the title: the take of a
//! place (+0x3E42545) reads the free list's first index, and 0xFFFE, the list's end, goes to the
//! `int3` at +0x3E425DA. Read in the title's instructions:
//! - The count comes from one lookup of a size by name (+0x5DC1020) and goes only into the pool's
//!   maker (+0x1D6F320), which lays out the free list and one bit per place by it. The making of its
//!   memory, the walk that lets all go and the table beside it go by the pool's own count.
//! - An index has 16 bits and 0xFFFE and 0xFFFF are taken, so 60,000 fits. The table beside the pool
//!   is made with 4,096 entries more than the pool has places (+0x1D4B84C), its indices of 16 bits too:
//!   64,096. Some 61,400 places would be the most; a larger number here breaks that table.
//! - The free list starts with the places in order whatever their number: up to the title's number in
//!   use at once each thing gets the place it got before. The cost is some
//!   0.6 MiB (16 bytes a place in the pool, 16 in the table).
//!
//! `LARP_OBJECT_ROOM` (off): the pool of the world's objects (0x730 bytes each, its pointer at
//! +0x98F1478) with 3,000 places for 1,500. Full, it ends the title at +0x515566B. Off, because the
//! title reads how many are free before that (+0x3E585D0, to choose how much it makes; +0x134EE5A,
//! which puts 20 bytes for each place on the stack): with more places it makes more of the world, not
//! only at the end.
//!
//! The finds are Tequila's and Darner's (68c3becd, bc59b57d; GPL-3.0-or-later), by way of LarpSandwich
//! and leonida; the code is ours.

use super::{Image, title_size};

pub const SWITCH: &str = "LARP_NAMED_ROOM";
pub const OBJECTS_SWITCH: &str = "LARP_OBJECT_ROOM";

/// The two pools' pointers in the image.
pub const NAMED: usize = 0x98D_26A0;
pub const OBJECTS: usize = 0x98F_1478;
/// In a pool: its places, and how many are in use (u32).
pub const COUNT_AT: usize = 0xC;
pub const USED_AT: usize = 0x10;

const NAMED_PLACES: u32 = 60_000;
const OBJECT_PLACES: u32 = 3_000;

/// The lookup's call, after what it is asked: the pool's name in r8d, 1 where there is none.
pub const NAMED_ASKS: (usize, [u8; 5]) = (0x5DC_1020, [0xE8, 0x1B, 0xDF, 0x30, 0xFF]);
pub const OBJECTS_ASKS: (usize, [u8; 5]) = (0x5BB_10E0, [0xE8, 0x5B, 0xDE, 0x51, 0xFF]);
const NAMED_NAME: [u8; 6] = [0x41, 0xB8, 0xEF, 0x01, 0x0C, 0xFD];
const OBJECTS_NAME: [u8; 6] = [0x41, 0xB8, 0xE1, 0x06, 0xF9, 0x3C];
/// From the name's `mov r8d` to the call.
const NAME_BEFORE: usize = 19;

/// The pool's pointer as its maker leaves it: `mov [NAMED], rdi`, `mov [OBJECTS], rdi`.
const NAMED_KEPT: (usize, &[u8]) = (0x5DC_106B, &[0x48, 0x89, 0x3D, 0x2E, 0x16, 0xB1, 0x03]);
const OBJECTS_KEPT: (usize, &[u8]) = (0x5BB_112C, &[0x48, 0x89, 0x3D, 0x45, 0x03, 0xD4, 0x03]);

extern "system" fn named(table: usize, buckets: u32, name: u32, default: u32) -> u32 {
    made("things by name", SWITCH, title_size(table, buckets, name, default), NAMED_PLACES)
}

extern "system" fn objects(table: usize, buckets: u32, name: u32, default: u32) -> u32 {
    made("the world's objects", OBJECTS_SWITCH, title_size(table, buckets, name, default), OBJECT_PLACES)
}

/// The places the pool gets: never fewer than the title's.
fn made(what: &str, switch: &str, title: u32, ours: u32) -> u32 {
    let made = title.max(ours);
    tracing::info!(target: "larp_gpu::host", title, made, "title guard: places for {what} ({switch})");
    made
}

/// Whether the code that names the two pools is this build's.
pub fn known(image: Image) -> Result<(), String> {
    match image.other(&[NAMED_KEPT, OBJECTS_KEPT]) {
        Some(why) => Err(why),
        None if OBJECTS + 8 > image.size => Err("the image ends before the pools".into()),
        None => Ok(()),
    }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[(NAMED_ASKS.0 - NAME_BEFORE, &NAMED_NAME), NAMED_KEPT]) {
        return Err(why);
    }
    // SAFETY: the lookup's one call for this pool; the rest by contract.
    unsafe { image.size_lookup(NAMED_ASKS.0, &NAMED_ASKS.1, named) }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn world(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[(OBJECTS_ASKS.0 - NAME_BEFORE, &OBJECTS_NAME), OBJECTS_KEPT]) {
        return Err(why);
    }
    // SAFETY: as in `install`.
    unsafe { image.size_lookup(OBJECTS_ASKS.0, &OBJECTS_ASKS.1, objects) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_are_the_lookups_and_the_moves_name_the_pools() {
        let to = |rva: usize, bytes: &[u8]| {
            let end = bytes.len();
            (rva + end).wrapping_add_signed(i32::from_le_bytes(bytes[end - 4..].try_into().unwrap()) as isize)
        };
        assert_eq!(to(NAMED_ASKS.0, &NAMED_ASKS.1), super::super::POOL_SIZE);
        assert_eq!(to(OBJECTS_ASKS.0, &OBJECTS_ASKS.1), super::super::POOL_SIZE);
        assert_eq!((to(NAMED_KEPT.0, NAMED_KEPT.1), to(OBJECTS_KEPT.0, OBJECTS_KEPT.1)), (NAMED, OBJECTS));
    }

    #[test]
    fn a_pool_never_gets_fewer_places_than_the_titles() {
        assert_eq!(made("", "", 40_000, NAMED_PLACES), 60_000);
        assert_eq!(made("", "", 64_000, NAMED_PLACES), 64_000);
        // The free list's last index, and the values it keeps for "none", stay apart.
        assert!(NAMED_PLACES < 0xFFFE);
        // The table beside the pool, made with so many entries more, has indices as wide.
        assert!(NAMED_PLACES + 0x1000 < 0xFFFE);
    }
}
