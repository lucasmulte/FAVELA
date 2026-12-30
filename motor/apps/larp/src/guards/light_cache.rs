//! `LARP_LIGHT_CACHE_CLEAR` (on): the title's light cache is cleared after a change of its graphics
//! settings.
//!
//! The change makes the cache's buffers and pictures anew, with what their memory held before, and
//! asks for them to be cleared: `mov byte [+0x6B4DED8], 1` (+0x57097D1). The preparation of each
//! frame writes that flag again before anything reads it (+0x22CCF2), and only from whether a loading
//! screen has just gone, so what was asked is lost and light keeps colours that were never there.
//!
//! What was asked goes where the preparation looks now: into the byte that says the last frame had a
//! loading screen (+0x6B4DED9, compared at +0x22CCDE). The next frame has none and sets the flag as
//! after a loading screen, for one frame. One byte of the code changes, and a run without such a
//! change of the settings differs in nothing after its first frame.
//!
//! From leonida's `light_cache.rs` (GPL-3.0-or-later); the three places read again in the title.

use super::{Image, other_code};

pub const SWITCH: &str = "LARP_LIGHT_CACHE_CLEAR";

/// `mov byte [flag], 1`, and the byte of it that changes.
pub const ASKED: (usize, [u8; 7]) = (0x570_97D1, [0xC6, 0x05, 0x00, 0x47, 0x44, 0x01, 0x01]);
const BY: usize = 2;
/// `cmp [last], bl`, and the flag's `mov [flag], dil` (between them only what makes dil).
const LOOKS: (usize, &[u8]) = (
    0x22_CCDE,
    &[
        0x38, 0x1D, 0xF5, 0x11, 0x92, 0x06, 0x89, 0xDF, 0x0F, 0x95, 0xC0, 0x40, 0x80, 0xF7, 0x01, 0x40, 0x20, 0xC7, 0x89, 0xF8, 0x40, 0x88,
        0x3D, 0xDF, 0x11, 0x92, 0x06,
    ],
);

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if !image.holds(ASKED.0, &ASKED.1) {
        return Err(other_code(ASKED.0));
    }
    if let Some(why) = image.other(&[LOOKS]) {
        return Err(why);
    }
    // SAFETY: the byte the instruction writes to becomes the one behind it, a byte of the same kind.
    unsafe { image.patch_all(&[(ASKED.0 + BY, &ASKED.1[BY..=BY], &[ASKED.1[BY] + 1])]) }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    #[test]
    fn what_was_asked_goes_to_the_byte_the_preparation_compares() {
        let part = Part::new(ASKED.0, 0x10);
        let to = |rva: usize, d: &[u8], end: usize| (rva + end).wrapping_add_signed(i32::from_le_bytes(d.try_into().unwrap()) as isize);
        assert_eq!(to(ASKED.0, &ASKED.1[2..6], 7), 0x6B4_DED8);
        assert_eq!(to(LOOKS.0, &LOOKS.1[2..6], 6), 0x6B4_DED9);
        assert_eq!(to(LOOKS.0, &LOOKS.1[23..27], 27), 0x6B4_DED8);
        let mut new = ASKED.1;
        new[BY] += 1;
        assert_eq!(to(ASKED.0, &new[2..6], 7), 0x6B4_DED9);
        // Other code there: refused.
        // SAFETY: nothing runs the part.
        assert!(unsafe { install(part.image()) }.is_err() && part.image().holds(ASKED.0, &[0xCC; 7]));
    }
}
