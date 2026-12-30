//! `LARP_ENTITY_LOOKUP_END` (on): the search of the draw list's entities ends.
//!
//! +0x50EB750 looks an entity up in the frame's table (groups of 16 names, +0x876FC50) by a handle
//! it makes from the pool's marks as they are now. The job it runs in goes on into the next frame,
//! where the entity may have been deleted and its place given to another: its handle is then a
//! newer one than the table holds. Every other search of that table stops at an empty place or at
//! an empty table; this one asks for neither, and one thread searches for ever while the next
//! frame waits for it.
//!
//! Two stubs add what the others have: no search in an empty table, and an end at the first group
//! with an empty place. A third count ends it after as many groups as the table has, for a table
//! with no empty place left. Not found, the function returns as it does for an entity it has
//! nothing to do for (it gives nothing back).
//!
//! Found by PengVIn, from which the stubs are ported (`entity_lookup.rs`, GPL-3.0-or-later); the
//! count of groups is ours.

use super::Image;
use larp_loader::absolute_jump;

pub const SWITCH: &str = "LARP_ENTITY_LOOKUP_END";

/// `mov r10d, [groups]`, `dec r10d` and `mov rdx, [table]`: what the entry finds in r10d and rdx.
const GROUPS: (usize, &[u8]) = (0x50E_B7B1, &[0x44, 0x8B, 0x15, 0x90, 0x44, 0x68, 0x03]);
const LAST_GROUP: (usize, &[u8]) = (0x50E_B7DD, &[0x41, 0xFF, 0xCA]);
const TABLE: (usize, &[u8]) = (0x50E_B7F4, &[0x48, 0x8B, 0x15, 0x55, 0x44, 0x68, 0x03]);
/// `vmovd xmm0, r11d; vpbroadcastb xmm0, xmm0`, right before the search.
const ENTRY: (usize, &[u8]) = (0x50E_B805, &[0xC4, 0xC1, 0x79, 0x6E, 0xC3, 0xC4, 0xE2, 0x79, 0x78, 0xC0]);
/// The search's head: the group (`and eax, r10d`), its names against the one wanted, and the jump
/// to [`NEXT`] where none is it.
const HEAD: (usize, &[u8]) = (
    0x50E_B80F,
    &[
        0x44, 0x21, 0xD0, 0x48, 0x8D, 0x1C, 0xC0, 0x48, 0xC1, 0xE3, 0x04, 0xC5, 0xF9, 0x74, 0x0C, 0x1A, 0xC5, 0x79, 0xD7, 0xD9, 0x45,
        0x85, 0xDB, 0x0F, 0x84, 0xA5, 0x01, 0x00, 0x00,
    ],
);
/// One that is: the handle itself compared.
const MATCH: (usize, &[u8]) = (
    0x50E_B82C,
    &[
        0x48, 0x01, 0xD3, 0x45, 0x0F, 0xB7, 0xF3, 0xF3, 0x45, 0x0F, 0xBC, 0xDE, 0x42, 0x39, 0x4C, 0xDB, 0x10, 0x0F, 0x85, 0x83, 0x01,
        0x00, 0x00,
    ],
);
/// The function's end: `add rsp, 28h`, eight pops, `ret`.
const END: (usize, &[u8]) = (
    0x50E_B910,
    &[0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3],
);
/// `blsr r14d, r14d; jne` to the group's next name.
const NEXT_NAME: (usize, &[u8]) = (0x50E_B9C6, &[0xC4, 0xC2, 0x08, 0xF3, 0xCE, 0x0F, 0x85, 0x62, 0xFE, 0xFF, 0xFF]);
/// `inc eax; jmp` to the head, with no question asked.
const NEXT: (usize, &[u8]) = (0x50E_B9D1, &[0xFF, 0xC0, 0xE9, 0x37, 0xFE, 0xFF, 0xFF]);

/// Sets the byte at `from` of `code` to the jump from behind it to `to`.
pub(super) fn short_jump(code: &mut [u8], from: usize, to: usize) {
    code[from] = i8::try_from(to as isize - (from as isize + 1)).expect("a short jump") as u8;
}

/// Before the search: out where there is no table (rdx) or no group in it (r10d, the last group's
/// number), else the groups counted into r13d and [`ENTRY`]'s own. r13 is the function's to use: it
/// is pushed at its start and first written after a name is found (+0x50EB8A7).
fn entry_stub(base: usize) -> Vec<u8> {
    let mut code = vec![
        0x48, 0x85, 0xD2, 0x74, 0, // test rdx, rdx; je out
        0x41, 0x83, 0xFA, 0xFF, 0x74, 0, // cmp r10d, -1; je out
        0x45, 0x8D, 0x6A, 0x01, // lea r13d, [r10+1]
    ];
    code.extend(ENTRY.1);
    code.extend(absolute_jump(base.wrapping_add(HEAD.0)));
    let out = code.len();
    code.extend(absolute_jump(base.wrapping_add(END.0)));
    short_jump(&mut code, 4, out);
    short_jump(&mut code, 10, out);
    code
}

/// After a group without the handle: out where one of its places is empty (0x80; a deleted one is
/// 0xFF and does not end a search) or where it was the last, else on to the next. rbx holds one of
/// two things here, so it is made again from the group's number; rbx, r11 and xmm1 are written
/// again before they are read, on both ways.
fn next_stub(base: usize) -> Vec<u8> {
    let mut code = vec![
        0x48, 0x8D, 0x1C, 0xC0, // lea rbx, [rax+rax*8]
        0x48, 0xC1, 0xE3, 0x04, // shl rbx, 4
        0xC5, 0xFA, 0x6F, 0x0C, 0x1A, // vmovdqu xmm1, [rdx+rbx]
        0xC4, 0xE2, 0x71, 0x08, 0xC9, // vpsignb xmm1, xmm1, xmm1 (only 0x80 stays negative)
        0xC5, 0x79, 0xD7, 0xD9, // vpmovmskb r11d, xmm1
        0x45, 0x85, 0xDB, 0x75, 0, // test r11d, r11d; jne out
        0x41, 0xFF, 0xCD, 0x74, 0, // dec r13d; je out
        0xFF, 0xC0, // inc eax
    ];
    let (empty, last) = (26, 31);
    code.extend(absolute_jump(base.wrapping_add(HEAD.0)));
    let out = code.len();
    code.extend(absolute_jump(base.wrapping_add(END.0)));
    short_jump(&mut code, empty, out);
    short_jump(&mut code, last, out);
    code
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[GROUPS, LAST_GROUP, TABLE, ENTRY, HEAD, MATCH, END, NEXT_NAME, NEXT]) {
        return Err(why);
    }
    let base = image.base;
    // SAFETY: whole instructions, compared above, that no branch of the function enters but at
    // their first; the stubs keep what is read behind them and go on at the search's head or the
    // function's end. The first alone changes nothing but the empty table's answer, so a second
    // that cannot be placed leaves working code; the second needs the first's count.
    unsafe {
        larp_loader::jump_stub(base.wrapping_add(ENTRY.0), ENTRY.1, &entry_stub(base)).map_err(|e| e.to_string())?;
        larp_loader::jump_stub(base.wrapping_add(NEXT.0), NEXT.1, &next_stub(base)).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    const START: usize = 0x50E_B700;

    #[repr(C, align(16))]
    #[derive(Clone, Copy)]
    struct Group {
        names: [u8; 16],
        entries: [[u32; 2]; 16],
    }

    const EMPTY: Group = Group { names: [0x80; 16], entries: [[0; 2]; 16] };

    /// The group a handle's search begins at (before the mask) and its name in it, as the title
    /// makes them.
    fn hash(handle: u32) -> (u32, u8) {
        let h = ((handle >> 16) ^ handle).wrapping_mul(0x85EB_CA6B);
        let h = ((h >> 13) ^ h).wrapping_mul(0xC2B2_AE35);
        let h = (h >> 16) ^ h;
        (h >> 7, (h & 0x7F) as u8)
    }

    /// The search as the title has it, with the guard placed; found, it writes group * 16 + place
    /// to `[r8]`.
    fn search() -> Part {
        let part = Part::new(START, 0x400);
        for (rva, bytes) in [GROUPS, LAST_GROUP, TABLE, ENTRY, HEAD, MATCH, END, NEXT_NAME, NEXT] {
            part.put(rva, bytes);
        }
        let found = MATCH.0 + MATCH.1.len();
        // shl eax, 4; or eax, r11d; mov [r8], rax
        part.put(found, &[0xC1, 0xE0, 0x04, 0x44, 0x09, 0xD8, 0x49, 0x89, 0x00]);
        part.jump(found + 9, END.0);
        // The function's own pushes, and in.
        part.put(START, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28]);
        part.jump(START + 16, ENTRY.0);
        // SAFETY: nothing runs the part yet.
        assert_eq!(unsafe { install(part.image()) }, Ok(()));
        part
    }

    fn find(part: &Part, table: *const Group, groups: u32, handle: u32) -> Option<u64> {
        let (group, name) = hash(handle);
        let mut found = u64::MAX;
        // SAFETY: the part keeps the registers a function keeps and returns with the stack as it
        // was; it reads the table's groups and writes `found`.
        unsafe {
            std::arch::asm!(
                "call {at}",
                at = in(reg) part.at(START),
                inout("rcx") u64::from(handle) => _,
                inout("rdx") table => _,
                inout("r10") u64::from(groups.wrapping_sub(1)) => _,
                inout("rax") u64::from(group) => _,
                inout("r11") u64::from(name) => _,
                inout("r8") &raw mut found => _,
                out("xmm0") _,
                out("xmm1") _,
            );
        }
        (found != u64::MAX).then_some(found)
    }

    #[test]
    fn an_empty_table_has_nothing() {
        let part = search();
        assert_eq!(find(&part, std::ptr::null(), 0, 0x1234_5678), None);
        assert_eq!(find(&part, std::ptr::null(), 4, 0x1234_5678), None);
        assert_eq!(find(&part, [EMPTY; 4].as_ptr(), 0, 0x1234_5678), None);
    }

    #[test]
    fn a_handle_is_found_as_before_and_a_newer_one_ends_the_search() {
        let part = search();
        let (old, newer) = (0x0400_1234, 0x0440_1234);
        let mut table = [EMPTY; 4];
        let (group, name) = hash(old);
        let at = (group & 3) as usize;
        table[at].names[5] = name;
        table[at].entries[5] = [old, 0xCAFE];
        assert_eq!(find(&part, table.as_ptr(), 4, old), Some(at as u64 * 16 + 5));
        assert_eq!(find(&part, table.as_ptr(), 4, newer), None);
        // The same name with other handles: the search comes to the next group the other way.
        let (group, name) = hash(newer);
        let at = (group & 3) as usize;
        for (place, other) in [(2, 0x1000), (9, 0x2000)] {
            table[at].names[place] = name;
            table[at].entries[place] = [newer ^ other, 0];
        }
        assert_eq!(find(&part, table.as_ptr(), 4, newer), None);
    }

    #[test]
    fn a_full_group_and_a_deleted_place_do_not_end_it() {
        let part = search();
        let handle = 0x0400_1234;
        let (group, name) = hash(handle);
        let (first, second) = ((group & 3) as usize, (group as usize + 1) & 3);
        let mut table = [EMPTY; 4];
        table[first].names = [name; 16];
        table[first].names[15] = 0xFF;
        table[second].names[13] = name;
        table[second].entries[13] = [handle, 0];
        assert_eq!(find(&part, table.as_ptr(), 4, handle), Some(second as u64 * 16 + 13));
        table[second] = EMPTY;
        assert_eq!(find(&part, table.as_ptr(), 4, handle), None);
    }

    #[test]
    fn a_table_with_no_empty_place_is_searched_once() {
        let part = search();
        let handle = 0x0400_1234;
        let (group, name) = hash(handle);
        let mut table = [Group { names: [name ^ 1; 16], entries: [[0; 2]; 16] }; 4];
        assert_eq!(find(&part, table.as_ptr(), 4, handle), None);
        // The last group of the round is still looked at.
        let last = (group as usize + 3) & 3;
        table[last].names[0] = name;
        table[last].entries[0] = [handle, 0];
        assert_eq!(find(&part, table.as_ptr(), 4, handle), Some(last as u64 * 16));
        let one = [Group { names: [name ^ 1; 16], entries: [[0; 2]; 16] }];
        assert_eq!(find(&part, one.as_ptr(), 1, handle), None);
    }
}
