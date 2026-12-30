//! `LARP_SHARED_PAGES` (off, not measured): which of the title's pictures share memory, found out quickly.
//!
//! After a change of the resolution, of the upscaler's mode and the like the title makes all its
//! pictures anew and lays them over one another in a pool of pages of 64 KiB (+0x2473E20). At the
//! end it writes down for each picture which others lie on some of its pages, for its barriers. For
//! that it compares every page of the one with every page of the other, picture by picture: with 4 GB
//! of pictures that are 65,000 pages and some two thousand million comparisons, and the game stands
//! still for a second or more (the times are the author's, not ours).
//!
//! Here only the question is answered in another way, whether two pictures share a page: the pages of
//! the one are marked, those of the other looked up. The answers are the same, and all else is the
//! title's: what it waits for before it gives the old pictures up, where the new ones lie, its lists.
//!
//! Ported from champagne's `engine/shared_pages.rs` (LarpSandwich; GPL-3.0-or-later). The registers
//! and the stack around the place were read again in the title's instructions.

use std::sync::Mutex;

use super::{Image, other_code};

pub const SWITCH: &str = "LARP_SHARED_PAGES";

/// Where the title has both pictures and how many pages each has (`rax`, `r9`: their numbers; `r8d`,
/// `r11d`: their pages), and where `r15b` says whether they share one. Between the two are its
/// loops, which nothing enters elsewhere.
const ASKS: usize = 0x247_423D;
const ANSWERED: usize = 0x247_4288;
const LOOPS: usize = ANSWERED - ASKS;
pub const PLACE: (usize, usize) = (ASKS, LOOPS);
/// All that is relied on, from where the title takes the numbers of pages to where it goes on with
/// the next picture (rva, bytes), and its [`super::fnv`].
const RELIED_ON: (usize, usize, u64) = (0x247_4223, 0x92, 0x98B9_A0D7_6002_1338);

/// The code in the loops' place: [`share`] is asked. What the title goes on with is kept (`rax`,
/// `rdx`, `r8`, `r9`, `r10`); what its loops changed (`rbx`, `rcx`, `rdi`, `r11`, `r12`, `r13`) it sets
/// anew behind them. (The stack is as a call wants it there, and the function finds its frame by
/// `rbp`.)
fn asks(share: usize) -> [u8; LOOPS] {
    let mut code = vec![
        0x50, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x52, // push rax, rdx, r8, r9, r10, r10
        0x48, 0x8B, 0x4D, 0x10, // mov rcx, [rbp+10h]: each picture's list of pages
        0x44, 0x89, 0xC2, // mov edx, r8d
        0x4E, 0x8B, 0x04, 0xC9, // mov r8, [rcx+r9*8]
        0x48, 0x8B, 0x0C, 0xC1, // mov rcx, [rcx+rax*8]
        0x45, 0x89, 0xD9, // mov r9d, r11d
        0x48, 0x83, 0xEC, 0x20, // sub rsp, 20h
        0x48, 0xB8, // mov rax, share
    ];
    code.extend((share as u64).to_le_bytes());
    code.extend([
        0xFF, 0xD0, // call rax
        0x48, 0x83, 0xC4, 0x20, // add rsp, 20h
        0x41, 0x89, 0xC7, // mov r15d, eax
        0x41, 0x5A, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x58, // pop r10, r10, r9, r8, rdx, rax
    ]);
    // jmp to where the loops end; nobody comes to what is left.
    code.extend([0xEB, (LOOPS - code.len() - 2) as u8]);
    code.resize(LOOPS, 0xCC);
    code.try_into().expect("as many bytes")
}

/// Pages that can be marked: twice as many as the pool has at the most.
const PAGES: usize = 1 << 16;

/// The pages of one picture, marked.
struct Marks {
    of: Vec<u64>,
    set: [u64; PAGES / 64],
}

static MARKS: Mutex<Marks> = Mutex::new(Marks { of: Vec::new(), set: [0; PAGES / 64] });

impl Marks {
    /// Marks these and no others. `false`: one of them has a number there is no room for.
    fn are(&mut self, pages: &[u64]) -> bool {
        // (The title asks for one picture and each of the others in turn. That it is the same one is seen by its pages: those of the last change may have
        // lain at the same address.)
        if self.of == pages {
            return true;
        }
        if pages.iter().any(|&p| p >= PAGES as u64) {
            return false;
        }
        self.of.iter().for_each(|&p| self.set[p as usize / 64] = 0);
        self.of.clear();
        self.of.extend_from_slice(pages);
        pages.iter().for_each(|&p| self.set[p as usize / 64] |= 1 << (p % 64));
        true
    }

    fn has(&self, page: u64) -> bool {
        self.set.get(page as usize / 64).is_some_and(|w| w >> (page % 64) & 1 != 0)
    }
}

fn shares(a: &[u64], b: &[u64]) -> bool {
    if a.len() * b.len() > 64 {
        let mut marks = MARKS.lock().unwrap_or_else(|e| e.into_inner());
        if marks.are(a) {
            return b.iter().any(|&p| marks.has(p));
        }
    }
    a.iter().any(|p| b.contains(p))
}

/// Whether two pictures share a page.
///
/// # Safety
/// Both are lists of so many pages.
unsafe extern "system" fn share(a: *const u64, pages: u32, b: *const u64, others: u32) -> u32 {
    // SAFETY: by contract.
    let (a, b) = unsafe { (std::slice::from_raw_parts(a, pages as usize), std::slice::from_raw_parts(b, others as usize)) };
    shares(a, b).into()
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if !image.hashes_to(RELIED_ON.0, RELIED_ON.1, RELIED_ON.2) {
        return Err(other_code(RELIED_ON.0));
    }
    let loops = image.bytes(ASKS, LOOPS).expect("inside what was compared").to_vec();
    // SAFETY: the loops are entered at their first byte only, and end where the new code goes; what is
    // left of them behind its jump nothing reaches.
    unsafe { image.patch_all(&[(ASKS, &loops, &asks(share as *const () as usize))]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_code_ends_where_the_loops_did() {
        let code = asks(0x1122_3344_5566_7788);
        let jump = code.iter().rposition(|&b| b != 0xCC).expect("some code") - 1;
        assert_eq!((code[jump], ASKS + jump + 2 + code[jump + 1] as usize), (0xEB, ANSWERED));
        assert!(code[jump + 2..].iter().all(|&b| b == 0xCC));
        // As much is pushed as is popped, in the opposite order.
        assert_eq!(
            (&code[..10], &code[jump - 10..jump]),
            (
                &[0x50, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x52][..],
                &[0x41, 0x5A, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x58][..],
            )
        );
    }

    /// Numbers that are always the same.
    struct Dice(u64);
    impl Dice {
        fn next(&mut self, below: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % below
        }
    }

    #[test]
    fn two_lists_share_a_page_or_they_do_not() {
        let mut dice = Dice(7);
        let mut yes = 0;
        for round in 0..4000 {
            // (Some numbers are beyond what can be marked.)
            let most = if round % 10 == 0 { PAGES + 400 } else { 3000 };
            let mut list = |n: usize| -> Vec<u64> { (0..n).map(|_| (most - 1 - dice.next(most.min(3000))) as u64).collect() };
            let (a, b) = (list(1 + round % 90), list(1 + round % 37));
            let want = a.iter().any(|p| b.contains(p));
            yes += u32::from(want);
            assert_eq!((shares(&a, &b), shares(&b, &a), shares(&a, &b)), (want, want, want), "{a:?} {b:?}");
        }
        assert!((400..3600).contains(&yes), "{yes}");
    }

    /// The place in a function of ours that sets what the title has there: whether the two lists
    /// share a page, and that what it goes on with is kept.
    #[test]
    fn the_code_in_the_loops_place_asks_and_keeps_the_rest() {
        let part = super::super::testing::Part::new(0x247_4000, 0x400);
        part.put(ASKS, &asks(share as *const () as usize));
        // push rbp, rbx, rdi, r12, r13, r15; sub rsp, 20h; mov rbp, rcx. (Aligned: a return address and
        // six pushes, 20h, and 8 more.)
        part.put(0x247_4000, &[0x55, 0x53, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCD]);
        // mov eax, 1; mov r9d, 2; mov r8d, [rbp+20h]; mov r11d, [rbp+24h]; mov edx, 5; mov r10d, 6
        part.put(0x247_4010, &[0xB8, 1, 0, 0, 0, 0x41, 0xB9, 2, 0, 0, 0, 0x44, 0x8B, 0x45, 0x20, 0x44, 0x8B, 0x5D, 0x24]);
        part.put(0x247_4023, &[0xBA, 5, 0, 0, 0, 0x41, 0xBA, 6, 0, 0, 0]);
        part.jump(0x247_402E, ASKS);
        // add eax, r9d; add eax, r8d; add eax, edx; add eax, r10d; shl eax, 1; or eax, r15d
        part.put(ANSWERED, &[0x44, 0x01, 0xC8, 0x44, 0x01, 0xC0, 0x01, 0xD0, 0x44, 0x01, 0xD0, 0xD1, 0xE0, 0x44, 0x09, 0xF8]);
        // add rsp, 28h; pop r15, r13, r12, rdi, rbx, rbp; ret
        part.put(ANSWERED + 16, &[0x48, 0x83, 0xC4, 0x28, 0x41, 0x5F, 0x41, 0x5D, 0x41, 0x5C, 0x5F, 0x5B, 0x5D, 0xC3]);
        // SAFETY: a function that keeps its registers and reads the frame below.
        let f: extern "system" fn(*const usize) -> u32 = unsafe { std::mem::transmute(part.at(0x247_4000)) };
        let share = |a: &[u64], b: &[u64]| {
            let lists = [0, a.as_ptr() as usize, b.as_ptr() as usize];
            let frame = [0, 0, lists.as_ptr() as usize, 0, a.len() | b.len() << 32];
            let kept = (1 + 2 + a.len() as u32 + 5 + 6) << 1;
            let got = f(frame.as_ptr());
            assert_eq!(got & !1, kept);
            got & 1 != 0
        };
        let long: Vec<u64> = (0..200).map(|n| n * 3).collect();
        assert!(share(&[1, 2, 3], &[9, 3]) && !share(&[1, 2, 3], &[9, 4]));
        assert!(share(&long, &[1, 2, 597]) && !share(&long, &[1, 2, 598]));
    }
}
