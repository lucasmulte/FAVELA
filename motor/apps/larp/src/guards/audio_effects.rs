//! `LARP_MIXER_EFFECT_GUARD` (on): an effect of a mix group's that is gone counts as an empty slot.
//!
//! A group of the audio mixer's holds up to 36 effects (pointers from +0x508 on). Two walks over
//! them ask whether a slot is empty and then go by the effect's table of functions: the question
//! whether the group is silent (+0x4E597A0) and the mix itself (+0x4E59A10). Where the effect is
//! there and its table is null, the first reads 0x40: seen once by PengVIn's author, at +0x4E5984B,
//! half a second after the map was closed in a vehicle. What leaves an effect so is not known: this
//! is a guard and no cure.
//!
//! An effect with its table goes through the very instructions it went through; one without it
//! stopped the title in both walks. So nothing that is heard changes.
//!
//! Ported from PengVIn (`mixer_effects.rs`, patch b7e737a by bloodbanner; GPL-3.0-or-later).

use larp_loader::absolute_jump;

use super::Image;

pub const SWITCH: &str = "LARP_MIXER_EFFECT_GUARD";

/// `mov rax, [rcx]; mov rax, [rax+40h]`, and that walk's next slot: `inc rdi; cmp rdi, 24h`.
const SILENT: (usize, [u8; 7]) = (0x4E5_9848, [0x48, 0x8B, 0x01, 0x48, 0x8B, 0x40, 0x40]);
const SILENT_NEXT: (usize, [u8; 7]) = (0x4E5_983D, [0x48, 0xFF, 0xC7, 0x48, 0x83, 0xFF, 0x24]);
/// `mov edx, [rbx+14h]; cmp edx, [rsp+18Ch]`, and that walk's next slot: `inc r14; cmp r14, 24h`.
const MIX: (usize, [u8; 10]) = (0x4E5_9AB6, [0x8B, 0x53, 0x14, 0x3B, 0x94, 0x24, 0x8C, 0x01, 0x00, 0x00]);
const MIX_NEXT: (usize, [u8; 7]) = (0x4E5_9AA0, [0x49, 0xFF, 0xC6, 0x49, 0x83, 0xFE, 0x24]);

/// `test`, which sets the zero flag for an effect that is gone; `rest` and the way back behind the
/// site for one that is there; the way to the next slot.
fn code(test: &[u8], rest: &[u8], back: usize, next: usize) -> Vec<u8> {
    let back = absolute_jump(back);
    let mut code = test.to_vec();
    code.extend([0x74, (rest.len() + back.len()) as u8]); // je to the last jump
    code.extend(rest);
    code.extend(back);
    code.extend(absolute_jump(next));
    code
}

fn silent_code(base: usize) -> Vec<u8> {
    // mov rax, [rcx]; test rax, rax
    code(&[0x48, 0x8B, 0x01, 0x48, 0x85, 0xC0], &SILENT.1[3..], base + SILENT.0 + SILENT.1.len(), base + SILENT_NEXT.0)
}

fn mix_code(base: usize) -> Vec<u8> {
    // cmp qword ptr [rbx], 0
    code(&[0x48, 0x83, 0x3B, 0x00], &MIX.1, base + MIX.0 + MIX.1.len(), base + MIX_NEXT.0)
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    let sites: [(usize, &[u8]); 4] = [(SILENT.0, &SILENT.1), (SILENT_NEXT.0, &SILENT_NEXT.1), (MIX.0, &MIX.1), (MIX_NEXT.0, &MIX_NEXT.1)];
    if let Some(why) = image.other(&sites) {
        return Err(why);
    }
    // SAFETY: whole instructions, compared above, that each walk enters at the first; the code does
    // the same with the same registers, and goes on behind them or at the walk's next slot, on the
    // function's stack as it stands. The flags it changes are set again before they are read.
    unsafe {
        larp_loader::jump_stub(image.base + SILENT.0, &SILENT.1, &silent_code(image.base)).map_err(|e| e.to_string())?;
        larp_loader::jump_stub(image.base + MIX.0, &MIX.1, &mix_code(image.base)).map_err(|e| format!("in the silence alone: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    #[test]
    fn an_effect_that_is_gone_is_passed_over() {
        let part = Part::new(0x4E5_9700, 0x500);
        // The first walk as it is in the title, from its slot on, but for what it does with an
        // effect: rsi the group, rdi the slot. Here it adds up what the tables hold at +40h (rbx).
        // push rsi; push rdi; push rbx; mov rsi, rcx; xor edi, edi; xor ebx, ebx; jmp
        part.put(0x4E5_9700, &[0x56, 0x57, 0x53, 0x48, 0x89, 0xCE, 0x31, 0xFF, 0x31, 0xDB]);
        part.jump(0x4E5_970A, 0x4E5_9830);
        // mov rcx, [rsi+8*rdi+508h]; test rcx, rcx; jne to the site
        part.put(0x4E5_9830, &[0x48, 0x8B, 0x8C, 0xFE, 0x08, 0x05, 0, 0, 0x48, 0x85, 0xC9, 0x75, 0x0B]);
        part.put(SILENT_NEXT.0, &SILENT_NEXT.1);
        // jne back; jmp to the end
        part.put(0x4E5_9844, &[0x75, 0xEA, 0xEB, 0x1E]);
        part.put(SILENT.0, &SILENT.1);
        // add ebx, eax; jmp to the next slot
        part.put(0x4E5_984F, &[0x01, 0xC3, 0xEB, 0xEA]);
        // mov eax, ebx; pop rbx; pop rdi; pop rsi; ret
        part.put(0x4E5_9866, &[0x89, 0xD8, 0x5B, 0x5F, 0x5E, 0xC3]);

        // The second likewise: rsi the group, r14 the slot, [rsp+18Ch] what the site compares; edi
        // counts the effects for which that is equal.
        // push rsi; push rdi; push rbx; push r14; sub rsp, 200h; mov rsi, rcx
        part.put(0x4E5_9900, &[0x56, 0x57, 0x53, 0x41, 0x56, 0x48, 0x81, 0xEC, 0, 2, 0, 0, 0x48, 0x89, 0xCE]);
        // mov [rsp+18Ch], edx; xor r14d, r14d; xor edi, edi; jmp
        part.put(0x4E5_990F, &[0x89, 0x94, 0x24, 0x8C, 1, 0, 0, 0x45, 0x31, 0xF6, 0x31, 0xFF]);
        part.jump(0x4E5_991B, 0x4E5_9AA9);
        part.put(MIX_NEXT.0, &MIX_NEXT.1);
        // je to the end; mov rbx, [rsi+8*r14+508h]; test rbx, rbx; je to the next slot
        part.put(0x4E5_9AA7, &[0x74, 0x61, 0x4A, 0x8B, 0x9C, 0xF6, 0x08, 0x05, 0, 0, 0x48, 0x85, 0xDB, 0x74, 0xEA]);
        part.put(MIX.0, &MIX.1);
        // jne to the next slot; inc edi; jmp to it
        part.put(0x4E5_9AC0, &[0x75, 0xDE, 0xFF, 0xC7, 0xEB, 0xDA]);
        // mov eax, edi; add rsp, 200h; pop r14; pop rbx; pop rdi; pop rsi; ret
        part.put(0x4E5_9B0A, &[0x89, 0xF8, 0x48, 0x81, 0xC4, 0, 2, 0, 0, 0x41, 0x5E, 0x5B, 0x5F, 0x5E, 0xC3]);
        // SAFETY: nothing runs the part yet.
        assert_eq!(unsafe { install(part.image()) }, Ok(()));

        // A table with 1 at +40h, and effects with 7 at +14h.
        let table = [1_u64; 9];
        let there = [table.as_ptr() as u64, 0, 7 << 32];
        let gone = [0_u64, 0, 7 << 32];
        let mut group = [0_usize; 0x508 / 8 + 36];
        for (slot, effect) in [(0, &there), (1, &gone), (3, &there), (34, &gone), (35, &there)] {
            group[0x508 / 8 + slot] = effect.as_ptr() as usize;
        }
        // SAFETY: functions of these signatures that keep what they must and read the group.
        let (silent, mix) = unsafe {
            (
                std::mem::transmute::<usize, extern "system" fn(*const usize) -> u32>(part.at(0x4E5_9700)),
                std::mem::transmute::<usize, extern "system" fn(*const usize, u32) -> u32>(part.at(0x4E5_9900)),
            )
        };
        assert_eq!((silent(group.as_ptr()), mix(group.as_ptr(), 7), mix(group.as_ptr(), 8)), (3, 3, 0));
    }

    #[test]
    fn a_walk_that_is_not_the_titles_is_left() {
        let part = Part::new(0x4E5_9700, 0x500);
        part.put(SILENT.0, &SILENT.1);
        // SAFETY: refused before anything is written.
        assert!(unsafe { install(part.image()) }.unwrap_err().contains("+0x4e5983d"));
        assert!(part.image().holds(SILENT.0, &SILENT.1));
    }
}
