//! `LARP_RETURN_LISTS` (on): room for 262,144 entries in the title's two lists of what is given back
//! in a frame.
//!
//! The title gives a pool's element back only at the turn of a frame (+0x5244D50). Until then its
//! index waits in one of two lists: one for several pools (+0xB44B0, a pool's number with it), one
//! for the records of 48 bytes (+0xB4480, [`super::draw_records`]). Each list has two halves of
//! 40,000 entries, one that fills while the other is emptied, in the image's own data one right
//! behind the other. Neither function looks whether there is room: the 40,001st entry of a frame goes
//! into the next half and from there into whatever lies behind, and the turn then gives elements back
//! that are in use.
//!
//! Here the two lists lie in memory of ours, with halves of 262,144 entries. Only the eight
//! instructions change that name a list or multiply by a half's size, all of them or none. How many
//! entries there are, which half fills and the order of all stay the title's; the counts lie apart
//! from the lists. Read in the title's code: each half's first two words are written (none, here) or
//! read by nobody else, no other instruction names the lists. It costs 4 MiB of address space, of
//! which only what is used is touched.
//!
//! From leonida's `lists_of_returns.rs` (GPL-3.0-or-later); its bytes read again in the title, the
//! code is ours.

use super::Image;

pub const SWITCH: &str = "LARP_RETURN_LISTS";

/// The lists in the title, their entries (u32) from +8 of each half.
const POOLS_LIST: usize = 0x8F2_3D30;
const RECORDS_LIST: usize = 0x8F7_1F50;
/// A half's bytes: the title's, and ours.
const HALF: u32 = 40_000 * 4 + 8;
const OURS: u32 = 262_144 * 4 + 8;
const LIST: usize = 2 * OURS as usize + 8;

/// The four `lea r64, [list]`, by whether it is the list of records.
pub const NAMED: [(usize, [u8; 7], bool); 4] = [
    (0xB_44B5, [0x4C, 0x8D, 0x0D, 0x74, 0xF8, 0xE6, 0x08], false),
    (0x524_4DC6, [0x48, 0x8D, 0x3D, 0x63, 0xEF, 0xCD, 0x03], false),
    (0xB_4485, [0x4C, 0x8D, 0x05, 0xC4, 0xDA, 0xEB, 0x08], true),
    (0x524_4EA3, [0x48, 0x8D, 0x35, 0xA6, 0xD0, 0xD2, 0x03], true),
];
/// The four `imul r64, r64, HALF`.
pub const HALVES: [(usize, [u8; 7]); 4] = [
    (0xB_44D3, [0x4D, 0x69, 0xC0, 0x08, 0x71, 0x02, 0x00]),
    (0x524_4DE6, [0x48, 0x69, 0xC0, 0x08, 0x71, 0x02, 0x00]),
    (0xB_449A, [0x48, 0x69, 0xD2, 0x08, 0x71, 0x02, 0x00]),
    (0x524_4EBD, [0x48, 0x69, 0xC0, 0x08, 0x71, 0x02, 0x00]),
];

/// The instruction `old` with its last four bytes `last`.
fn with(old: &[u8; 7], last: i32) -> [u8; 7] {
    let mut new = *old;
    new[3..].copy_from_slice(&last.to_le_bytes());
    new
}

/// # Safety
/// As [`super::install`]; [`super::draw_records`] compares one of these places, so it goes first.
pub unsafe fn install(image: Image) -> Result<(), String> {
    let lists = larp_loader::near_data(image.base + NAMED[0].0, 2 * LIST).map_err(|e| e.to_string())?;
    let mut new = Vec::with_capacity(8);
    for (rva, old, records) in &NAMED {
        let to = lists + if *records { LIST } else { 0 };
        let by = to.wrapping_sub(image.base + rva + 7) as isize;
        let by = i32::try_from(by).map_err(|_| format!("the lists are out of reach of +{rva:#x}"))?;
        new.push((*rva, old, with(old, by)));
    }
    new.extend(HALVES.iter().map(|(rva, old)| (*rva, old, with(old, OURS as i32))));
    let sites: Vec<_> = new.iter().map(|(rva, old, new)| (*rva, &old[..], &new[..])).collect();
    // SAFETY: each a whole instruction for one of the same kind and length; nothing of the title runs
    // yet, so no entry is in the old lists. (Where it fails, the memory stays and is nobody's.)
    unsafe { image.patch_all(&sites) }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    #[test]
    fn the_instructions_name_the_two_lists_and_their_halves() {
        for (rva, code, records) in NAMED {
            let to = (rva + 7).wrapping_add_signed(i32::from_le_bytes(code[3..].try_into().unwrap()) as isize);
            assert_eq!(to, if records { RECORDS_LIST } else { POOLS_LIST });
        }
        assert!(HALVES.iter().all(|(_, code)| code[3..] == HALF.to_le_bytes()));
        // The second list begins behind the first one's two halves; so do ours.
        assert!(RECORDS_LIST >= POOLS_LIST + 2 * HALF as usize && LIST >= 2 * OURS as usize);
    }

    #[test]
    fn with_one_place_of_the_eight_missing_none_is_written() {
        let part = Part::new(0xB_4000, 0x1000);
        for (rva, code, _) in NAMED.iter().filter(|n| n.0 < 0xB_5000) {
            part.put(*rva, code);
        }
        for (rva, code) in HALVES.iter().filter(|n| n.0 < 0xB_5000) {
            part.put(*rva, code);
        }
        // The turn's side is out of the part: nothing is written at all.
        let before: Vec<u8> = part.image().bytes(0xB_4000, 0x1000).unwrap().to_vec();
        // SAFETY: nothing runs the part.
        assert!(unsafe { install(part.image()) }.is_err());
        assert_eq!(part.image().bytes(0xB_4000, 0x1000).unwrap(), before);
        assert_eq!(with(&HALVES[0].1, OURS as i32), [0x4D, 0x69, 0xC0, 0x08, 0x00, 0x10, 0x00]);
    }
}
