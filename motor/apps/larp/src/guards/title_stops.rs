//! Two of the title's own `int3`s, where it can go on.
//!
//! `LARP_LOADING_BREAK_SKIP` (on): the watch over loading (+0x2279A30) breaks into a debugger when
//! it finds nothing moving (+0x2279DAA), and the next instruction jumps to the function's end.
//! With no debugger the break ends the title; a no-op in its place is what "continue" does.
//!
//! `LARP_NAME_SET_ROOM` (on): the insertion into a set of names of a fixed 32 places (+0x2B224D0)
//! stops at its 27th name (+0x2B2258F), the fill at which a set that can grow would. All of its
//! five callers keep the set inside another object, two groups of 16 places, so growing it (what
//! follows the break) writes over what lies behind. The places are there: here it takes names until
//! one place is left empty, which the searches need to end. A set that is really full still stops
//! there. Every caller goes through the set by its places, not by a count of 27.
//!
//! Both are written from the title's instructions.

use super::{Image, other_code};

pub const LOADING_SWITCH: &str = "LARP_LOADING_BREAK_SKIP";
pub const NAMES_SWITCH: &str = "LARP_NAME_SET_ROOM";

/// `cmp al, 1; ja` to the break; `test bl, 1; je` to the end; the break; `jmp` to the end.
const LOADING: (usize, [u8; 12]) = (0x227_9DA1, [0x3C, 0x01, 0x77, 0x05, 0xF6, 0xC3, 0x01, 0x74, 0x97, 0xCC, 0xEB, 0x94]);
/// The break in it.
const BREAK: usize = 9;

/// # Safety
/// As [`super::install`].
pub unsafe fn loading(image: Image) -> Result<(), String> {
    if !image.holds(LOADING.0, &LOADING.1) {
        return Err(other_code(LOADING.0));
    }
    // SAFETY: one instruction of one byte for another, compared above.
    unsafe { larp_loader::patch(image.base + LOADING.0 + BREAK, &[0xCC], &[0x90]) }.map_err(|e| e.to_string())
}

/// From the names' most (`imul r15d, edx, 1392; ...`: 87 in 100 of the places, edx the groups) to
/// the insertion where the count (`[rcx+4]`) is not that; then the break.
const NAMES: (usize, [u8; 31]) = (
    0x2B2_2571,
    [
        0x44, 0x69, 0xFA, 0x70, 0x05, 0x00, 0x00, 0x8B, 0x69, 0x04, 0x4D, 0x69, 0xFF, 0x1F, 0x85, 0xEB, 0x51, 0x49, 0xC1, 0xEF, 0x25, 0x44,
        0x39, 0xFD, 0x0F, 0x85, 0x74, 0x01, 0x00, 0x00, 0xCC,
    ],
);
/// The insertion: ebp the count, r12d the group's empty places, edi and edx as they were.
const INSERT: usize = 0x2B2_2703;

/// The same length: to the insertion while the count is under 16 * groups - 1. It writes ebp and
/// r15 as the title's does, and the insertion does not read r15.
fn names_code() -> [u8; 30] {
    let mut code = [0x90; 30];
    code[..16].copy_from_slice(&[
        0x8B, 0x69, 0x04, // mov ebp, [rcx+4]
        0x41, 0x89, 0xD7, // mov r15d, edx
        0x41, 0xC1, 0xE7, 0x04, // shl r15d, 4
        0x41, 0xFF, 0xCF, // dec r15d
        0x44, 0x39, 0xFD, // cmp ebp, r15d
    ]);
    code[16..18].copy_from_slice(&[0x0F, 0x82]); // jb insert
    code[18..22].copy_from_slice(&(INSERT as i32 - (NAMES.0 as i32 + 22)).to_le_bytes());
    code
}

/// # Safety
/// As [`super::install`].
pub unsafe fn names(image: Image) -> Result<(), String> {
    if !image.holds(NAMES.0, &NAMES.1) {
        return Err(other_code(NAMES.0));
    }
    // SAFETY: whole instructions for whole instructions, compared above; the function's branches
    // enter them at the first only.
    unsafe { larp_loader::patch(image.base + NAMES.0, &NAMES.1[..30], &names_code()) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    #[test]
    fn the_break_goes_on_to_the_functions_end() {
        let part = Part::new(0x227_9D00, 0x100);
        // The end, where both jumps go: mov eax, 5; ret.
        part.put(0x227_9D41, &[0xB8, 5, 0, 0, 0, 0x5B, 0xC3]);
        part.put(LOADING.0, &LOADING.1);
        // push rbx; mov ebx, ecx; mov eax, edx; jmp
        part.put(0x227_9D00, &[0x53, 0x89, 0xCB, 0x89, 0xD0]);
        part.jump(0x227_9D05, LOADING.0);
        // SAFETY: nothing runs the part yet; then a leaf of this signature.
        let f: extern "system" fn(u32, u32) -> u32 = unsafe {
            assert_eq!(loading(part.image()), Ok(()));
            std::mem::transmute(part.at(0x227_9D00))
        };
        // Nothing wrong, too long, and the flag: the last two came to the break.
        assert_eq!([f(0, 0), f(0, 2), f(1, 0)], [5; 3]);
        // SAFETY: refused, the code is another now.
        assert!(unsafe { loading(part.image()) }.is_err());
    }

    /// Runs the fill's test over a set of `groups` groups with `names` names: whether it inserts.
    fn inserts(groups: u32, names_in: u32) -> bool {
        let part = Part::new(0x2B2_2500, 0x300);
        part.put(NAMES.0, &NAMES.1);
        // SAFETY: nothing runs the part yet.
        assert_eq!(unsafe { names(part.image()) }, Ok(()));
        let end = [0x5D, 0x41, 0x5F, 0xC3]; // pop rbp; pop r15; ret
        // The break, for this test: xor eax, eax; and the insertion: mov eax, ebp; inc eax.
        part.put(NAMES.0 + 30, &[&[0x31, 0xC0][..], &end].concat());
        part.put(INSERT, &[&[0x89, 0xE8, 0xFF, 0xC0][..], &end].concat());
        part.put(0x2B2_2500, &[0x41, 0x57, 0x55]); // push r15; push rbp
        part.jump(0x2B2_2503, NAMES.0);
        let set = [groups, names_in];
        // SAFETY: a leaf that keeps rbp and r15 and reads the set.
        let f: extern "system" fn(*const u32, u32) -> u32 = unsafe { std::mem::transmute(part.at(0x2B2_2500)) };
        let count = f(set.as_ptr(), groups);
        assert!(count == 0 || count == names_in + 1);
        count != 0
    }

    #[test]
    fn a_set_takes_names_until_one_place_is_left() {
        assert!([0, 26, 27, 28, 30].into_iter().all(|n| inserts(2, n)));
        assert!(!inserts(2, 31) && !inserts(2, 32));
        assert!(inserts(1, 14) && !inserts(1, 15));
        assert_eq!(NAMES.0 + 30 + 0x174, INSERT, "where the title's own jump goes");
    }
}
