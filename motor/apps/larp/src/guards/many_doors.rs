//! `LARP_MANY_DOORS` (on): more than 256 doors in one area.
//!
//! The title goes through an area's doors with a counter of one byte (+0x4DB4E2 reads it,
//! +0x4DBD4E adds one) and compares it with their whole number: with 256 or more the counter starts
//! again at 0 and the walk never ends. Here the counter has the register's 32 bits. It starts at zero
//! as a whole (+0x4DB448), and what else reads it on the way takes all 32 (+0x4DB549). Up to 255 doors
//! nothing differs. The table the walk reads has 350 places (+0x7531DC8), and each of its writers looks
//! whether one is left, so the walk stays in it.
//!
//! From leonida's `many_doors.rs` (GPL-3.0-or-later); read again in the title, the code is ours.

use super::Image;

pub const SWITCH: &str = "LARP_MANY_DOORS";

/// `movzx eax, r14b`; `inc r14b; movzx eax, r14b`.
pub const READS: (usize, [u8; 4]) = (0x4D_B4E2, [0x41, 0x0F, 0xB6, 0xC6]);
pub const ADDS: (usize, [u8; 7]) = (0x4D_BD4E, [0x41, 0xFE, 0xC6, 0x41, 0x0F, 0xB6, 0xC6]);
/// `mov eax, r14d; nop`; `inc r14d; mov eax, r14d; nop`.
const READS_NEW: [u8; 4] = [0x44, 0x89, 0xF0, 0x90];
const ADDS_NEW: [u8; 7] = [0x41, 0xFF, 0xC6, 0x44, 0x89, 0xF0, 0x90];
/// The counter's start (`xor r14d, r14d`), its other reader (`mov [rsp+58h], r14d`), and the
/// comparison behind the addition (`cmp [rsp+0ACh], eax; jg`).
const AROUND: [(usize, &[u8]); 3] = [
    (0x4D_B448, &[0x45, 0x31, 0xF6]),
    (0x4D_B549, &[0x44, 0x89, 0x74, 0x24, 0x58]),
    (0x4D_BD55, &[0x39, 0x84, 0x24, 0xAC, 0x00, 0x00, 0x00, 0x0F, 0x8F, 0x6C, 0xF7, 0xFF, 0xFF]),
];

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&AROUND) {
        return Err(why);
    }
    // SAFETY: whole instructions for whole ones; the branches to the second place enter it at its first.
    unsafe { image.patch_all(&[(READS.0, &READS.1, &READS_NEW), (ADDS.0, &ADDS.1, &ADDS_NEW)]) }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    /// The title's walk over `doors` doors, `patched` or not, at most 1,000 rounds: the rounds.
    fn rounds(doors: u32, patched: bool) -> u32 {
        let part = Part::new(0x4D_B400, 0xA00);
        for (rva, code) in AROUND {
            part.put(rva, code);
        }
        part.put(READS.0, &READS.1);
        part.put(ADDS.0, &ADDS.1);
        if patched {
            // SAFETY: nothing runs the part yet.
            assert_eq!(unsafe { install(part.image()) }, Ok(()));
        }
        // push r14; sub rsp, 0C0h; mov [rsp+0ACh], ecx; xor r11d, r11d; jmp to the start.
        part.put(0x4D_B400, &[0x41, 0x56, 0x48, 0x81, 0xEC, 0xC0, 0, 0, 0, 0x89, 0x8C, 0x24, 0xAC, 0, 0, 0, 0x45, 0x31, 0xDB]);
        part.jump(0x4D_B413, 0x4D_B448);
        part.jump(0x4D_B44B, 0x4D_B4CE);
        // The walk's head: inc r11d; cmp r11d, 1000; jae out.
        part.put(0x4D_B4CE, &[0x41, 0xFF, 0xC3, 0x41, 0x81, 0xFB, 0xE8, 0x03, 0, 0, 0x0F, 0x83]);
        part.put(0x4D_B4DA, &(0x4D_BD62_i32 - 0x4D_B4DE).to_le_bytes());
        part.put(0x4D_B4DE, &[0x90; 4]);
        // (The reading side is stood in for: its result is eax alone.)
        part.jump(0x4D_B4E6, 0x4D_B549);
        part.jump(0x4D_B54E, ADDS.0);
        // Out: mov eax, r11d; add rsp, 0C0h; pop r14; ret.
        part.put(0x4D_BD62, &[0x44, 0x89, 0xD8, 0x48, 0x81, 0xC4, 0xC0, 0, 0, 0, 0x41, 0x5E, 0xC3]);
        // SAFETY: a leaf that keeps r14 and the stack.
        let walk: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(part.at(0x4D_B400)) };
        walk(doors)
    }

    #[test]
    fn the_walk_over_the_doors_ends() {
        assert_eq!([1, 2, 255].map(|doors| rounds(doors, false)), [1, 2, 255]);
        assert_eq!(rounds(256, false), 1000, "the title's never ends");
        assert_eq!([1, 2, 255, 256, 300].map(|doors| rounds(doors, true)), [1, 2, 255, 256, 300]);
    }
}
