//! `LARP_JOB_WAKE` (off): a worker of the title's no longer goes to sleep past a job of the pool it
//! helps.
//!
//! A worker with nothing to do looks into the pool it helps, marks itself asleep, looks into its own
//! pool once more and waits (+0x221C381). Who brings a job wakes only workers marked asleep. A job
//! given to the helped pool between the first look and the mark wakes nobody for it, and waits until a
//! worker of its own pool is free or the next one wakes somebody.
//!
//! Here the mark comes before both looks, in the same 51 bytes. A job found in the helped pool then
//! goes the way of one found by the second look: the mark says awake again and it runs. A call of the
//! worker's event that comes in between ends one later wait at once, as it does today for its own
//! pool.
//!
//! Off, because it changes when the title's threads run and was not measured.
//!
//! PengVIn's `job_workers.rs` as LarpCity has it (`job_wake.rs`; GPL-3.0-or-later); both orders read
//! again in the title.

use super::{Image, other_code};

pub const SWITCH: &str = "LARP_JOB_WAKE";

/// `mov rcx, [rdi+30h]; test rcx, rcx; je; call take; test rax, rax; jne +0x221C26A` (the look into the
/// helped pool), `xor eax, eax; xchg [rsi+10h], eax` (the mark), `mov rcx, rdi; call take; test rax,
/// rax; je` (the look into its own), `mov rbx, rax; mov dword [rsi+10h], 1`.
pub const LOOKS: (usize, [u8; 51]) = (
    0x221_C381,
    [
        0x48, 0x8B, 0x4F, 0x30, 0x48, 0x85, 0xC9, 0x74, 0x0E, 0xE8, 0x61, 0x16, 0xB8, 0x02, 0x48, 0x85, 0xC0, 0x0F, 0x85, 0xD2, 0xFE, 0xFF,
        0xFF, 0x31, 0xC0, 0x87, 0x46, 0x10, 0x48, 0x89, 0xF9, 0xE8, 0x4B, 0x16, 0xB8, 0x02, 0x48, 0x85, 0xC0, 0x74, 0x0F, 0x48, 0x89, 0xC3,
        0xC7, 0x46, 0x10, 0x01, 0x00, 0x00, 0x00,
    ],
);
/// The first look's bytes and the mark's.
const HELPED: usize = 23;
const MARK: usize = 5;
/// `mov rbx, rax`.
const FOUND: usize = 41;

/// The mark, the look into the helped pool with its two branches to where they lead from there, and the
/// rest as it was.
fn swapped() -> [u8; 51] {
    let old = LOOKS.1;
    let mut new = old;
    new[..MARK].copy_from_slice(&old[HELPED..HELPED + MARK]);
    new[MARK..MARK + HELPED].copy_from_slice(&old[..HELPED]);
    // The call's distance goes from five bytes later.
    let take = i32::from_le_bytes([old[10], old[11], old[12], old[13]]) - MARK as i32;
    new[MARK + 10..MARK + 14].copy_from_slice(&take.to_le_bytes());
    new[MARK + 19..MARK + 23].copy_from_slice(&((FOUND - MARK - HELPED) as i32).to_le_bytes());
    new
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if !image.holds(LOOKS.0, &LOOKS.1) {
        return Err(other_code(LOOKS.0));
    }
    // SAFETY: whole instructions in place of whole ones; what branches here branches to the first byte.
    unsafe { image.patch_all(&[(LOOKS.0, &LOOKS.1, &swapped())]) }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    #[test]
    fn the_mark_comes_first_and_every_branch_leads_where_it_led() {
        let new = swapped();
        assert_eq!(new[..5], [0x31, 0xC0, 0x87, 0x46, 0x10]);
        assert_eq!(new[5..14], LOOKS.1[..9], "with the branch past the call and what tests it");
        let to = |code: &[u8], at: usize| (LOOKS.0 + at + 4).wrapping_add_signed(i32::from_le_bytes(code[at..at + 4].try_into().unwrap()) as isize);
        assert_eq!(to(&new, 15), 0x4D9_D9F0);
        assert_eq!(to(&LOOKS.1, 10), 0x4D9_D9F0);
        assert_eq!(to(&LOOKS.1, 32), 0x4D9_D9F0);
        assert_eq!(to(&new, 24), LOOKS.0 + FOUND);
        assert_eq!(new[28..], LOOKS.1[28..], "the look into its own pool");
    }

    #[test]
    fn other_code_is_left_alone() {
        let part = Part::new(LOOKS.0, 0x40);
        // SAFETY: the pretended part of the image is ours.
        unsafe {
            assert!(install(part.image()).is_err());
            part.put(LOOKS.0, &LOOKS.1);
            assert_eq!(install(part.image()), Ok(()));
            assert!(part.image().holds(LOOKS.0, &swapped()));
        }
    }
}
