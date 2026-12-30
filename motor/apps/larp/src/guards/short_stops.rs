//! Three more places where the title goes on with what is not there.
//!
//! `LARP_UPLOAD_LIST_END` (on): one of its jobs collects the queues that still have work of the
//! graphics card in them, 64 at most, on its own stack, and takes each out as it finishes
//! (+0x53FEB7B). It goes on by a count all threads share, not by its own list: where another thread
//! adds work as its last queue finishes, it goes on with an empty list and writes past its end.
//! Here an empty list ends the job, by the title's own way out.
//!
//! `LARP_EMPTY_REQUEST_GUARD` (on): the walk over the open requests looks whether a request still
//! holds something, tells whoever listens, and waits for a lock; in between another thread can
//! empty it, and the title reads at 0x28 of nothing (+0x1EC8C3D). Such a request is passed over
//! here; the next walk finds it empty at its beginning, for which the title has a way of its own.
//!
//! `LARP_ELEMENT_POOL_GUARD` (on): the function at +0xC32580 takes an element from a pool; with none
//! free it runs into an `int3` (+0xC32642). It answers "none" already where it is asked for nothing it
//! knows (+0xC3263B); with none free it gives the same answer here. Its four direct
//! callers (+0x665418, +0x6655F4, +0x1BD8CCD, +0x549D228) all look whether they got one.
//!
//! Where the list has a queue left, the request holds something and the pool has an element, all
//! three do what the title does. The first two are Darner's (7e3f2378) by way of LarpSandwich, the
//! third is QFV's by way of LarpCity (GPL-3.0-or-later); read again in the title.

use super::Image;

pub const UPLOADS_SWITCH: &str = "LARP_UPLOAD_LIST_END";
pub const REQUEST_SWITCH: &str = "LARP_EMPTY_REQUEST_GUARD";
pub const ELEMENTS_SWITCH: &str = "LARP_ELEMENT_POOL_GUARD";

/// `mov eax, [rsi+4]; dec eax; mov [rsi+4], eax; jmp` back.
pub const UPLOADS: (usize, [u8; 10]) = (0x53F_EB7B, [0x8B, 0x46, 0x04, 0xFF, 0xC8, 0x89, 0x46, 0x04, 0xEB, 0xAF]);
/// `dec dword [rsi+4]; mov eax, [rsi+4]; jnz` back; a no-op, and the job's end behind it.
const UPLOADS_NEW: [u8; 10] = [0xFF, 0x4E, 0x04, 0x8B, 0x46, 0x04, 0x75, 0xB1, 0x66, 0x90];
/// The job's end: `add rsp, 30h; pop rbx`.
const UPLOADS_END: (usize, &[u8]) = (0x53F_EB85, &[0x48, 0x83, 0xC4, 0x30, 0x5B]);

/// `mov rax, [rdi+10h]; mov r12, 0FFFFFFFF00000000h; cmp byte [rax+28h], 0; js` the next one.
pub const REQUEST: (usize, [u8; 24]) = (
    0x1EC_8C2F,
    [
        0x48, 0x8B, 0x47, 0x10, 0x49, 0xBC, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x80, 0x78, 0x28, 0x00, 0x0F, 0x88, 0x0C, 0x01,
        0x00, 0x00,
    ],
);
/// `mov rax, [rdi+10h]; imul r12, rbp, -1; dec rax; js` to the last jump; `cmp byte [rax+29h], 0; js`
/// the next one; `nop`. rbp is 100000000h on each of the three ways here.
const REQUEST_NEW: [u8; 24] = [
    0x48, 0x8B, 0x47, 0x10, 0x4C, 0x6B, 0xE5, 0xFF, 0x48, 0xFF, 0xC8, 0x78, 0x04, 0x80, 0x78, 0x29, 0x00, 0x0F, 0x88, 0x0D, 0x01, 0x00,
    0x00, 0x90,
];
/// `mov rbp, 100000000h` before each: right before the place, before the test and jump to it
/// (`mov r12, [rdi+10h]` in between), and before the comparison's jump to it.
const REQUEST_ENTERED: [(usize, &[u8]); 3] = [
    (0x1EC_8C25, &[0x48, 0xBD, 0, 0, 0, 0, 1, 0, 0, 0]),
    (
        0x1EC_85D0,
        &[
            0x48, 0xBD, 0, 0, 0, 0, 1, 0, 0, 0, 0x48, 0x85, 0xDB, 0x0F, 0x84, 0x64, 0x06, 0, 0, 0x4C, 0x8B, 0x67, 0x10, 0x4D, 0x85, 0xE4, 0x0F,
            0x84, 0x3F, 0x06, 0, 0,
        ],
    ),
    (0x1EC_8AE0, &[0x48, 0xBD, 0, 0, 0, 0, 1, 0, 0, 0, 0x0F, 0x83, 0x3F, 0x01, 0, 0]),
];

/// `mov rax, [rcx+20h]; cmp eax, 1FFFEh; je` to the `int3`.
pub const ELEMENTS: (usize, [u8; 11]) = (0xC3_25DA, [0x48, 0x8B, 0x41, 0x20, 0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x74, 0x5D]);
/// Where it answers "none" (`xor edi, edi; jmp` to the end), and the `int3` behind that.
const ELEMENTS_NONE: (usize, &[u8]) = (0xC3_263B, &[0x31, 0xFF, 0xE9, 0xA6, 0x00, 0x00, 0x00, 0xCC]);
const ELEMENTS_END: (usize, &[u8]) =
    (0xC3_26E8, &[0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);

/// # Safety
/// As [`super::install`].
pub unsafe fn uploads(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[UPLOADS_END]) {
        return Err(why);
    }
    // SAFETY: whole instructions for whole ones, entered at the first only.
    unsafe { image.patch_all(&[(UPLOADS.0, &UPLOADS.1, &UPLOADS_NEW)]) }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn request(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&REQUEST_ENTERED) {
        return Err(why);
    }
    // SAFETY: as in `uploads`; what it leaves in rax nobody reads on either way out.
    unsafe { image.patch_all(&[(REQUEST.0, &REQUEST.1, &REQUEST_NEW)]) }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn elements(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[ELEMENTS_NONE, ELEMENTS_END]) {
        return Err(why);
    }
    // SAFETY: the jump's distance alone changes, to an instruction of the same function that needs of
    // the registers what the `int3`'s place has.
    unsafe { image.patch_all(&[(ELEMENTS.0 + 9, &ELEMENTS.1[9..], &[0x74, 0x56])]) }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    /// Takes one queue out of a list of `count`: whether the job ends, and the list's count after it.
    fn taken(count: u32, patched: bool) -> (bool, u32) {
        let part = Part::new(0x53F_EA00, 0x300);
        part.put(UPLOADS.0, &UPLOADS.1);
        part.put(UPLOADS_END.0, UPLOADS_END.1);
        if patched {
            // SAFETY: nothing runs the part yet.
            assert_eq!(unsafe { uploads(part.image()) }, Ok(()));
        }
        // push rbx; push rsi; mov rsi, rcx; sub rsp, 30h; jmp
        part.put(0x53F_EA00, &[0x53, 0x56, 0x48, 0x89, 0xCE, 0x48, 0x83, 0xEC, 0x30]);
        part.jump(0x53F_EA09, UPLOADS.0);
        // On (the title's 0x53FEB34, eax the count): xor eax, eax; add rsp, 30h; pop rsi; pop rbx; ret.
        part.put(0x53F_EB34, &[0x31, 0xC0, 0x48, 0x83, 0xC4, 0x30, 0x5E, 0x5B, 0xC3]);
        // The end, after its own add, with our two pops for its own: pop rsi; pop rbx; mov eax, 1; ret.
        part.put(UPLOADS_END.0 + 4, &[0x5E, 0x5B, 0xB8, 1, 0, 0, 0, 0xC3]);
        let mut list = [7_u32, count];
        // SAFETY: a leaf that keeps rbx, rsi and the stack and writes the list alone.
        let f: extern "system" fn(*mut u32) -> u32 = unsafe { std::mem::transmute(part.at(0x53F_EA00)) };
        let ended = f(list.as_mut_ptr()) == 1;
        (ended, list[1])
    }

    #[test]
    fn the_job_ends_with_its_last_queue() {
        assert_eq!([taken(1, false), taken(2, false)], [(false, 0), (false, 1)], "the title's");
        assert_eq!([taken(1, true), taken(2, true), taken(64, true)], [(true, 0), (false, 1), (false, 63)]);
    }

    /// The request at `holds` (0: emptied): whether it is passed over, and r12 after it.
    fn passed(holds: usize) -> (bool, u64) {
        let part = Part::new(0x1EC_8500, 0x900);
        part.put(REQUEST.0, &REQUEST.1);
        REQUEST_ENTERED.iter().for_each(|(rva, code)| part.put(*rva, code));
        // SAFETY: nothing runs the part yet.
        assert_eq!(unsafe { request(part.image()) }, Ok(()));
        // push rdi; push rbp; push r12; mov rdi, rcx; mov r8, rdx; jmp.
        part.put(0x1EC_8600, &[0x57, 0x55, 0x41, 0x54, 0x48, 0x89, 0xCF, 0x49, 0x89, 0xD0]);
        part.jump(0x1EC_860A, 0x1EC_8C25);
        // mov [r8], r12; mov eax, 0 or 1; pop r12; pop rbp; pop rdi; ret
        let out = |then: u8| [0x4D, 0x89, 0x20, 0xB8, then, 0, 0, 0, 0x41, 0x5C, 0x5D, 0x5F, 0xC3];
        part.put(0x1EC_8C47, &out(0));
        part.put(0x1EC_8D53, &out(1));
        let request = [0, 0, holds];
        let mut mask = 0;
        // SAFETY: a leaf that keeps its registers, reads the request and writes `mask`.
        let f: extern "system" fn(*const usize, *mut u64) -> u32 = unsafe { std::mem::transmute(part.at(0x1EC_8600)) };
        let over = f(request.as_ptr(), &mut mask) == 1;
        (over, mask)
    }

    #[test]
    fn an_emptied_request_is_passed_over_as_a_marked_one_is() {
        const MASK: u64 = 0xFFFF_FFFF_0000_0000;
        let mut held = [0_u8; 0x30];
        assert_eq!(passed(held.as_ptr() as usize), (false, MASK));
        held[0x28] = 0x7F;
        assert_eq!(passed(held.as_ptr() as usize), (false, MASK));
        held[0x28] = 0x80;
        assert_eq!(passed(held.as_ptr() as usize), (true, MASK), "the title's own mark");
        assert_eq!(passed(0), (true, MASK));
    }

    #[test]
    fn a_full_depot_answers_none() {
        let part = Part::new(0xC3_2500, 0x300);
        part.put(ELEMENTS.0, &ELEMENTS.1);
        part.put(ELEMENTS_NONE.0, ELEMENTS_NONE.1);
        part.put(ELEMENTS_END.0, ELEMENTS_END.1);
        // SAFETY: nothing runs the part yet.
        assert_eq!(unsafe { elements(part.image()) }, Ok(()));
        // The function's own pushes, then the look.
        part.put(0xC3_2500, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28]);
        part.jump(0xC3_250C, ELEMENTS.0);
        // One is free: mov rdi, rax; jmp to the end.
        part.put(ELEMENTS.0 + 11, &[0x48, 0x89, 0xC7]);
        part.jump(ELEMENTS.0 + 14, ELEMENTS_END.0);
        // SAFETY: the title's own prologue and end around it: every register is kept.
        let f: extern "system" fn(*const u64) -> u64 = unsafe { std::mem::transmute(part.at(0xC3_2500)) };
        let first = |head: u64| f([0, 0, 0, 0, head].as_ptr());
        assert_eq!((first(0x5_0001_FFFE), first(0x5_0000_0007)), (0, 0x5_0000_0007));
    }
}
