//! The loop that walks a render list's objects, for one exact executable.
//! What is changed there and why is in `apps/larp` `list_prefetch.rs`
//! (`LARP_RT_LIST_PREFETCH`).
//!
//! The function (+0x3261fd0, rsi its list) goes through two arrays of
//! 24-byte entries as if they were one: r13d is the place, ebp the first
//! array's count, r15d both counts together. An entry's first field points
//! to the object; a null there ends the loop, and nothing else does before
//! r15d. Each turn loads the arrays' addresses again.
//!
//! An object is passed over unless its frame is the current one (r12d) and
//! its view index is set. For most kinds the title then follows, with no
//! test in between and no condition but the kind, the object's model to a
//! table, the table's first element and that one's first field.

use crate::subrender::Site;

/// In the list (rsi): the second array's address and count, then the
/// first's. The first array is the one at the higher offset.
pub const LATE_ENTRIES: usize = 0xA0;
pub const EARLY_ENTRIES: usize = 0xB0;
pub const ENTRY_SIZE: usize = 24;

/// In an object of any kind.
pub const MODEL: usize = 0x8;
pub const FRAME: usize = 0x10;
pub const VIEW: usize = 0xC0;
pub const BOUNDS: usize = 0xF0;
pub const KIND: usize = 0x138;
/// In an object of the kinds [`SKINNED`] only: where its own array of parts
/// is, the object that has the array where it has none of its own, and the
/// byte whose bit 0x10 says which.
pub const PARTS: usize = 0x298;
pub const SHARED: usize = 0x220;
pub const PARTS_FLAGS: usize = 0x33D;
pub const SKINNED: [u32; 2] = [6, 0x1B];
/// In the object [`SHARED`] points to: its array of parts.
pub const SHARED_PARTS: usize = 0x90;

/// In a model: what it holds first of all, and its table (may be null).
pub const MODEL_HEAD: usize = 0x10;
pub const MODEL_TABLE: usize = 0x50;
/// In what the table leads to: the byte the title tests.
pub const TABLE_FLAGS: usize = 0x31;

/// The kinds (a bit each, all below 32) whose model the title does not
/// always follow to its table: 0, 1, 8, 0x15 and 0x19 go elsewhere before
/// it, and 0xd and 0x10 (like 1) may be passed over by one more test.
pub const KINDS_ASIDE: u32 = 1 | 1 << 1 | 1 << 8 | 1 << 0xD | 1 << 0x10 | 1 << 0x15 | 1 << 0x19;

#[derive(Debug, Clone, Copy)]
pub struct ListPrefetch {
    /// `mov rcx, [rdi + 8*r14]` and `mov [rsp + 0xa0], rcx`: the entry's
    /// object. rax, rdx, r8, r9, r11 and the flags are written before they
    /// are read again on every path from here; r10d is not (it is the zero
    /// the next turn uses).
    pub load: Site,
    /// The code the reading above rests on, compared and left as it is: the
    /// counts, the choice of the array, the tests of an object, the step,
    /// the kinds that go elsewhere, and the walk from the model.
    pub checked: &'static [Site],
}

pub(crate) const LIST_PREFETCH: ListPrefetch = ListPrefetch {
    load: Site { rva: 0x326_26FF, old: &[0x4A, 0x8B, 0x0C, 0xF7, 0x48, 0x89, 0x8C, 0x24, 0xA0, 0x00, 0x00, 0x00] },
    checked: &[
        Site {
            rva: 0x326_25EB,
            old: &[
                0x8B, 0xAE, 0xAC, 0x00, 0x00, 0x00, // mov ebp, [rsi + 0xac]
                0x44, 0x8B, 0xBE, 0x9C, 0x00, 0x00, 0x00, // mov r15d, [rsi + 0x9c]
                0x41, 0x01, 0xEF, // add r15d, ebp
            ],
        },
        Site {
            rva: 0x326_26DD,
            old: &[
                0x31, 0xC0, // xor eax, eax
                0x41, 0x39, 0xED, // cmp r13d, ebp
                0x89, 0xE9, // mov ecx, ebp
                0x44, 0x89, 0xEA, // mov edx, r13d
                0x0F, 0x92, 0xC0, // setb al
                0x41, 0x0F, 0x42, 0xCA, // cmovb ecx, r10d
                0xC1, 0xE0, 0x04, // shl eax, 4
                0x29, 0xCA, // sub edx, ecx
                0x48, 0x8B, 0xBC, 0x06, 0xA0, 0x00, 0x00, 0x00, // mov rdi, [rsi + rax + 0xa0]
                0x4C, 0x8D, 0x34, 0x52, // lea r14, [rdx + 2*rdx]
            ],
        },
        Site {
            rva: 0x326_270B,
            old: &[
                0x48, 0x85, 0xC9, // test rcx, rcx
                0x0F, 0x84, 0x43, 0x37, 0x00, 0x00, // je: the end
                0x44, 0x39, 0x61, 0x10, // cmp [rcx + 0x10], r12d
                0x0F, 0x85, 0xDD, 0x01, 0x00, 0x00, // jne: the next
                0x83, 0xB9, 0xC0, 0x00, 0x00, 0x00, 0xFF, // cmp dword [rcx + 0xc0], -1
                0x0F, 0x84, 0xD0, 0x01, 0x00, 0x00, // je: the next
                0x0F, 0xB6, 0x99, 0x38, 0x01, 0x00, 0x00, // movzx ebx, byte [rcx + 0x138]
                0x83, 0xFB, 0x10, // cmp ebx, 0x10
                0x77, 0x17, // ja: go on
                0xB8, 0x02, 0x20, 0x01, 0x00, // mov eax, 0x12002
                0x0F, 0xA3, 0xD8, // bt eax, ebx
                0x73, 0x0D, // jae: go on
                0xF6, 0x81, 0x16, 0x0B, 0x00, 0x00, 0x08, // test byte [rcx + 0xb16], 8
                0x0F, 0x84, 0xAD, 0x01, 0x00, 0x00, // je: the next
            ],
        },
        Site {
            rva: 0x326_28CD,
            old: &[
                0x41, 0x0F, 0xB6, 0x8C, 0x24, 0x38, 0x01, 0x00, 0x00, // movzx ecx, byte [r12 + 0x138]
                0x83, 0xF9, 0x15, // cmp ecx, 0x15
                0x74, 0x04, // je: elsewhere
                0x85, 0xC9, // test ecx, ecx
                0x75, 0x2D, // jne: go on
            ],
        },
        Site {
            rva: 0x326_28FB,
            old: &[
                0x41, 0xFF, 0xC5, // inc r13d
                0x45, 0x39, 0xFD, // cmp r13d, r15d
                0x0F, 0x85, 0xD6, 0xFD, 0xFF, 0xFF, // jne: the next turn
            ],
        },
        // cmp bl, 0x19; jne: go on
        Site { rva: 0x326_2937, old: &[0x80, 0xFB, 0x19, 0x75, 0x53] },
        // cmp cl, 8
        Site { rva: 0x326_298F, old: &[0x80, 0xF9, 0x08] },
        Site {
            rva: 0x326_29A1,
            old: &[
                0x84, 0xC0, // test al, al (kind 1)
                0x0F, 0x85, 0x73, 0x01, 0x00, 0x00, // jne: past the walk
                0x49, 0x8B, 0x44, 0x24, 0x08, // mov rax, [r12 + 8]
                0x48, 0x8B, 0x40, 0x50, // mov rax, [rax + 0x50]
                0x48, 0x85, 0xC0, // test rax, rax
                0x0F, 0x84, 0x61, 0x01, 0x00, 0x00, // je: past the walk
                0x48, 0x8B, 0x00, // mov rax, [rax]
                0x48, 0x8B, 0x00, // mov rax, [rax]
                0x48, 0x85, 0xC0, // test rax, rax
                0x0F, 0x84, 0x52, 0x01, 0x00, 0x00, // je: past the walk
                0xF6, 0x40, 0x31, 0x01, // test byte [rax + 0x31], 1
                0x0F, 0x84, 0x48, 0x01, 0x00, 0x00, // je: past the walk
            ],
        },
        // test byte [rdx + 0x33d], 0x10
        Site { rva: 0x326_42BA, old: &[0xF6, 0x82, 0x3D, 0x03, 0x00, 0x00, 0x10] },
        // lea rax, [rdx + 0x298]; mov rbp, [rax]
        Site { rva: 0x326_44F4, old: &[0x48, 0x8D, 0x82, 0x98, 0x02, 0x00, 0x00, 0x48, 0x8B, 0x28] },
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The 32-bit displacement `at` bytes into the site at `rva`.
    fn disp(rva: usize, at: usize) -> i32 {
        let site = LIST_PREFETCH.checked.iter().find(|s| s.rva == rva).expect("in the table");
        i32::from_le_bytes(site.old[at..at + 4].try_into().unwrap())
    }

    /// The offsets are the ones the compared bytes name, and the sites
    /// around the load meet it.
    #[test]
    fn the_offsets_are_the_ones_the_code_names() {
        assert_eq!(disp(0x326_26DD, 26) as usize, LATE_ENTRIES);
        // One array's fields after the other's: 16 bytes.
        assert_eq!(EARLY_ENTRIES, LATE_ENTRIES + 0x10);
        assert_eq!(disp(0x326_270B, 21) as usize, VIEW);
        assert_eq!(disp(0x326_270B, 35) as usize, KIND);
        assert_eq!(disp(0x326_42BA, 2) as usize, PARTS_FLAGS);
        assert_eq!(disp(0x326_44F4, 3) as usize, PARTS);
        let load = &LIST_PREFETCH.load;
        let choice = LIST_PREFETCH.checked.iter().find(|s| s.rva == 0x326_26DD).unwrap();
        assert_eq!(choice.rva + choice.old.len(), load.rva);
        assert_eq!(load.rva + load.old.len(), 0x326_270B);
        // The loop's jump back goes to the choice of the array.
        let step = LIST_PREFETCH.checked.iter().find(|s| s.rva == 0x326_28FB).unwrap();
        assert_eq!((step.rva + step.old.len()).wrapping_add_signed(disp(0x326_28FB, 8) as isize), choice.rva);
    }

    #[test]
    fn the_kinds_with_a_test_of_their_own_stay_aside() {
        // The title's own set, `mov eax, 0x12002`.
        let tested = disp(0x326_270B, 45) as u32;
        assert_eq!(tested & KINDS_ASIDE, tested);
        for kind in [0, 1, 8, 0x15, 0x19] {
            assert_ne!(KINDS_ASIDE >> kind & 1, 0, "{kind:#x}");
        }
        for kind in SKINNED {
            assert_eq!(KINDS_ASIDE >> kind & 1, 0, "{kind:#x}");
        }
    }

    #[test]
    fn only_the_build_the_table_is_for_has_it() {
        let hooks = crate::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93");
        assert!(hooks.is_some_and(|h| h.list_prefetch.is_some()));
        assert!(crate::hooks::hooks("00").is_none());
    }
}
