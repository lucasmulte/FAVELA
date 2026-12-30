//! Two pools of the title's for what a place is made of, which moving between places can empty.
//! Both off by default: read in the title's code, never needed in a run of ours.
//!
//! `LARP_MAP_TYPES_LIMIT`: a map file brings types, each of which takes a place in a pool
//! (+0x98F14D0) that stops the title when it is empty (+0x1CC7FF7). Before a file is let in,
//! +0x962D70 asks whether its types fit, but only while files are being kept (+0xDC of the store);
//! otherwise it says yes to anything. With this on it counts then too, the types that are not
//! there yet against the pool's places, and says no where they do not fit, as it does while files
//! are kept (the file waits). Ported from PengVIn (`title/map_types.rs`, GPL-3.0-or-later).
//!
//! `LARP_INTERIOR_POOL`: the pool of interiors (+0x98F14D8, 0x220 bytes each) made with 256 places
//! where the title asks for fewer, at both places that look its size up: where it is made, and
//! where the title adds up the sizes of four such pools. The idea is PengVIn's, the code ours.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use super::{Image, other_code, title_size};

pub const SWITCH: &str = "LARP_MAP_TYPES_LIMIT";
pub const INTERIORS_SWITCH: &str = "LARP_INTERIOR_POOL";

/// `fits(store, file) -> bool`: its length and the hash of its code; the bytes a detour moves.
const FITS: usize = 0x96_2D70;
const FITS_LEN: usize = 117;
const FITS_CODE: u64 = 0x8BCC_7743_E9FC_4CFB;
const FITS_ENTRY: [u8; 15] = [0x56, 0x57, 0x48, 0x81, 0xEC, 0xC8, 0x00, 0x00, 0x00, 0x8B, 0x81, 0xDC, 0x00, 0x00, 0x00];
/// What it calls, and the search of a type by its name (`(name, number out, any) -> type or null`).
const INDEX: (usize, &[u8]) = (0x4D9_EDB0, &[0x41, 0x81, 0xE0, 0xFF, 0xFF, 0x3F, 0x00, 0x41, 0x81, 0xF8, 0xFF, 0xFF, 0x3F, 0x00, 0x74, 0x0E]);
const FILE: (usize, &[u8]) = (0x540_67B0, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89]);
const FIND: (usize, &[u8]) = (0xB_F810, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x85, 0xC9, 0x74, 0x4B, 0x44, 0x8B, 0x15, 0xB4, 0x64, 0x61, 0x07]);
const TYPES_POOL: usize = 0x98F_14D0;

/// In the pool: its places and those in use.
const PLACES: usize = 0xC;
const USED: usize = 0x10;
/// In the store: the first file's number; the files kept; the types let in; that something was
/// turned away.
const FIRST_FILE: usize = 0x8;
const KEPT: usize = 0xDC;
const LET_IN: usize = 0xE0;
const TURNED_AWAY: usize = 0xE4;
/// In a file's contents: its types' addresses and their count (u16). In a type: its name.
const TYPES: usize = 0x18;
const TYPE_COUNT: usize = 0x20;
const NAME: usize = 0x8;

static BASE: AtomicUsize = AtomicUsize::new(0);
static TITLES: AtomicUsize = AtomicUsize::new(0);

type Fits = extern "system" fn(usize, u32) -> u8;

/// The types of `file` that are not in the pool yet; none where the file is not in memory.
///
/// # Safety
/// `store` is the store the title asks about, `file` a file of it, and the image is at `base`.
unsafe fn missing(base: usize, store: usize, file: u32) -> Option<u32> {
    type Index = extern "system" fn(u32, *mut u32, u32) -> *mut u32;
    type File = extern "system" fn(*mut [usize; 19], u32) -> usize;
    type Find = extern "system" fn(u64, *mut u32, u8) -> usize;
    // SAFETY: the title's functions, compared at the start, called as `fits` calls them; the
    // file's contents are read as it reads them.
    unsafe {
        let index: Index = std::mem::transmute(base + INDEX.0);
        let file_of: File = std::mem::transmute(base + FILE.0);
        let find: Find = std::mem::transmute(base + FIND.0);
        let mut number = 0;
        index(((store + FIRST_FILE) as *const u32).read(), &mut number, file);
        let mut found = [0; 19];
        file_of(&mut found, number);
        let contents = found[2];
        if contents == 0 {
            return None;
        }
        let types = ((contents + TYPES) as *const *const usize).read();
        let count = usize::from(((contents + TYPE_COUNT) as *const u16).read());
        let there = |i: usize| find(((types.add(i).read() + NAME) as *const u64).read(), std::ptr::null_mut(), 1) != 0;
        Some((0..count).filter(|&i| !there(i)).count() as u32)
    }
}

/// Whether `new` types fit beside the `used` and the `let_in` in `places`.
fn have_room(used: u32, let_in: u32, new: u32, places: u32) -> bool {
    u64::from(used) + u64::from(let_in) + u64::from(new) <= u64::from(places)
}

extern "system" fn fits(store: usize, file: u32) -> u8 {
    // SAFETY: stored before the detour was, the function as it was.
    let title: Fits = unsafe { std::mem::transmute(TITLES.load(Ordering::Acquire)) };
    // SAFETY: the store the title passes, whose fields it changes by locked instructions.
    let (kept, let_in, turned_away) = unsafe {
        (
            AtomicU32::from_ptr((store + KEPT) as *mut u32),
            AtomicU32::from_ptr((store + LET_IN) as *mut u32),
            AtomicU8::from_ptr((store + TURNED_AWAY) as *mut u8),
        )
    };
    let counted = kept.load(Ordering::Acquire) != 0;
    if title(store, file) == 0 {
        return 0;
    }
    if counted && kept.load(Ordering::Acquire) != 0 {
        return 1;
    }
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the title's pool, made before any file is asked about (none yet: its answer stands).
    let pool = unsafe { ((base + TYPES_POOL) as *const usize).read_volatile() };
    if pool == 0 {
        return 1;
    }
    // SAFETY: what the title just asked its own function.
    let Some(new) = (unsafe { missing(base, store, file) }) else { return 1 };
    // SAFETY: the pool's fields, as above.
    let (places, used) = unsafe { (((pool + PLACES) as *const u32).read(), AtomicU32::from_ptr((pool + USED) as *mut u32)) };
    let before = let_in.fetch_add(new, Ordering::AcqRel);
    let used = used.load(Ordering::Acquire);
    if have_room(used, before, new, places) {
        return 1;
    }
    let_in.fetch_sub(new, Ordering::AcqRel);
    turned_away.store(1, Ordering::Release);
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
    if super::worth_a_line(times) {
        tracing::warn!(target: "larp_gpu::host", times, used, let_in = before, new, places, "title guard: a map file waits: its types do not fit ({SWITCH})");
    }
    0
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if !image.hashes_to(FITS, FITS_LEN, FITS_CODE) {
        return Err(other_code(FITS));
    }
    if let Some(why) = image.other(&[INDEX, FILE, FIND]) {
        return Err(why);
    }
    if TYPES_POOL + 8 > image.size {
        return Err("the image ends before the pool".into());
    }
    BASE.store(image.base, Ordering::Release);
    // SAFETY: the function's first four instructions, compared above, none of them relative; the
    // hook has its signature.
    unsafe { larp_loader::detour(image.base + FITS, &FITS_ENTRY, &[], fits as *const () as usize, &TITLES) }.map_err(|e| e.to_string())
}

/// The calls that look the interiors' size up (name 0xDA793F18).
const MADE_CALL: (usize, [u8; 5]) = (0x5AB_BA40, [0xE8, 0xFB, 0x34, 0x61, 0xFF]);
const SUM_CALL: (usize, [u8; 5]) = (0x5CA_7F08, [0xE8, 0x33, 0x70, 0x42, 0xFF]);
const INTERIORS: u32 = 256;

extern "system" fn interiors_size(table: usize, buckets: u32, name: u32, default: u32) -> u32 {
    let title = title_size(table, buckets, name, default);
    let made = more_interiors(title);
    tracing::info!(target: "larp_gpu::host", title, made, "title guard: places for interiors ({INTERIORS_SWITCH})");
    made
}

fn more_interiors(title: u32) -> u32 {
    if title == 0 { 0 } else { title.max(INTERIORS) }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn interiors(image: Image) -> Result<(), String> {
    // Both or none: the sum must count what is made.
    for (at, old) in [&SUM_CALL, &MADE_CALL] {
        if !image.holds(*at, old) {
            return Err(other_code(*at));
        }
    }
    // SAFETY: by this function's contract; the hook has the lookup's signature. (The sum first:
    // one that counts more than is made is only room to spare.)
    unsafe {
        image.size_lookup(SUM_CALL.0, &SUM_CALL.1, interiors_size)?;
        image.size_lookup(MADE_CALL.0, &MADE_CALL.1, interiors_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_name_the_lookup() {
        for (at, code) in [MADE_CALL, SUM_CALL] {
            let d = i32::from_le_bytes(code[1..].try_into().unwrap());
            assert_eq!((code[0], (at + 5).wrapping_add_signed(d as isize)), (0xE8, super::super::POOL_SIZE));
        }
    }

    #[test]
    fn the_interiors_never_shrink_or_appear() {
        assert_eq!([0, 64, 256, 400].map(more_interiors), [0, 256, 256, 400]);
    }

    #[test]
    fn types_fit_up_to_the_last_place() {
        assert!(have_room(90, 5, 5, 100) && !have_room(90, 5, 6, 100));
        assert!(!have_room(u32::MAX, u32::MAX, 1, 100));
    }
}
