//! How full more of the title's rooms get (part of `LARP_POOL_WATCH`, which calls it; reads only):
//! the things it keeps by name and the world's objects ([`super::named_room`]), and what the ray
//! tracing keeps of objects that move ([`super::ray_room`]).
//!
//! The two pools count what is in use themselves and are read four times a second. The ray
//! tracing's counters start again at each frame (+0x16EF608) and are read a hundred times a second,
//! so a frame's last value can be missed: they say about how full it got.
//!
//! What each counter is was read where the title adds to it and compares it: for the ray tracing
//! +0x751C0 (one object more; refused where its corners, the objects or their parts have no room)
//! and +0x515FA6C (the objects it knows, compared with the same room wherever one more is taken in).

use super::Image;
use super::named_room::{COUNT_AT, NAMED, OBJECTS, USED_AT};
use super::pool_watch::{HALF, address, say, word};
use super::ray_room::{CORNERS, MANY};

/// The ray tracing's counters (u32): the frame's objects, their parts and the room for parts, the
/// frame's corners, the objects it knows.
const FRAME_OBJECTS: usize = 0x840_DC50;
const PARTS: usize = 0x840_DC54;
const PARTS_ROOM: usize = 0x840_DC6C;
const FRAME_CORNERS: usize = 0x840_D90C;
const KNOWN: usize = 0x840_D8EC;

/// `add ecx, [FRAME_CORNERS]; mov eax, [CORNERS]`; `cmp byte [MANY], 0; mov eax, [FRAME_OBJECTS];
/// mov ecx, 400h; mov r8d, 180h`; `add edx, [PARTS]; cmp edx, [PARTS_ROOM]`; `cmp [KNOWN], eax`.
const NAMES: [(usize, &[u8]); 4] = [
    (0x7_51C0, &[0x03, 0x0D, 0x46, 0x87, 0x39, 0x08, 0x8B, 0x05, 0x10, 0xB6, 0x3A, 0x08]),
    (
        0x7_51D8,
        &[
            0x80, 0x3D, 0xF9, 0xB5, 0x3A, 0x08, 0x00, 0x8B, 0x05, 0x6B, 0x8A, 0x39, 0x08, 0xB9, 0x00, 0x04, 0x00, 0x00, 0x41, 0xB8, 0x80,
            0x01, 0x00, 0x00,
        ],
    ),
    (0x7_51F9, &[0x03, 0x15, 0x55, 0x8A, 0x39, 0x08, 0x3B, 0x15, 0x67, 0x8A, 0x39, 0x08]),
    (0x515_FA80, &[0x39, 0x05, 0x66, 0xDE, 0x2A, 0x03]),
];

/// The most of each so far, and which of them this build has where they are read.
pub struct Watch {
    base: usize,
    pools: bool,
    rays: bool,
    most: [u64; 6],
}

/// Whether the code that names the ray tracing's counters is this build's.
pub fn known(image: Image) -> Result<(), String> {
    match image.other(&NAMES) {
        Some(why) => Err(why),
        None if MANY + 1 > image.size => Err("the image ends before the counters".into()),
        None => Ok(()),
    }
}

impl Watch {
    pub fn new(image: Image) -> Self {
        Self { base: image.base, pools: super::named_room::known(image).is_ok(), rays: known(image).is_ok(), most: [0; 6] }
    }

    /// One round of the watch, a hundred a second.
    pub fn look(&mut self, round: u32) {
        let base = self.base;
        let [named, objects, frame, corners, parts, kept] = &mut self.most;
        if self.pools && round.is_multiple_of(25) {
            say("things by name", pool(base + NAMED), named, HALF);
            say("the world's objects", pool(base + OBJECTS), objects, HALF);
        }
        if self.rays {
            let Some(rays) = rays(base) else { return };
            say("ray tracing: moving objects in a frame", Some(rays.frame), frame, HALF);
            say("ray tracing: their corners in a frame", Some(rays.corners), corners, HALF);
            say("ray tracing: their parts in a frame", Some(rays.parts), parts, HALF);
            say("ray tracing: moving objects it knows", Some(rays.kept), kept, HALF);
        }
    }
}

/// In use and places of the pool whose pointer is at `global`.
fn pool(global: usize) -> Option<(u64, u64)> {
    let pool = address(global)?;
    Some((word(pool + USED_AT)?.into(), word(pool + COUNT_AT)?.into()))
}

struct Rays {
    frame: (u64, u64),
    corners: (u64, u64),
    parts: (u64, u64),
    kept: (u64, u64),
}

fn rays(base: usize) -> Option<Rays> {
    let w = |rva: usize| word(base + rva).map(u64::from);
    let objects = if w(MANY)? & 0xFF != 0 { 0x400 } else { 0x180 };
    Some(Rays {
        frame: (w(FRAME_OBJECTS)?, objects),
        corners: (w(FRAME_CORNERS)?, w(CORNERS)?),
        parts: (w(PARTS)?, w(PARTS_ROOM)?),
        kept: (w(KNOWN)?, objects),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_names_the_counters() {
        // The displacement's place in its bytes and the instruction's end.
        let to = |site: usize, at: usize, end: usize| {
            let (rva, bytes) = NAMES[site];
            (rva + end).wrapping_add_signed(i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as isize)
        };
        assert_eq!((to(0, 2, 6), to(0, 8, 12)), (FRAME_CORNERS, CORNERS));
        assert_eq!((to(1, 2, 7), to(1, 9, 13)), (MANY, FRAME_OBJECTS));
        assert_eq!((to(2, 2, 6), to(2, 8, 12)), (PARTS, PARTS_ROOM));
        assert_eq!(to(3, 2, 6), KNOWN);
    }

    #[test]
    fn a_pool_says_what_it_uses_and_has() {
        let object = [0_u32, 0, 16, 60_000, 31_000];
        let global = object.as_ptr() as usize;
        assert_eq!(pool(&raw const global as usize), Some((31_000, 60_000)));
        // Not made yet.
        let none = 0_usize;
        assert_eq!(pool(&raw const none as usize), None);
    }
}
