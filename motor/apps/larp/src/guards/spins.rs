//! `LARP_SPIN_FIXES` (off; `1`, or a list of `lock`, `pop`, `heap`): three waits of the title's
//! that keep a processor line busy while they wait, or work longer than they need. Not measured
//! here; they change no result, only how long a thread takes to get it.
//!
//! - `lock` (+0x4B8A, the spin before a lock's slow wait): it tries the exchange each time round,
//!   which takes the line from every other thread; here it reads first, and tries when it reads
//!   free. At most 1024 rounds (the title's locks have 1000).
//! - `pop` (+0x4D9DA60, the job queues' take): the same code with a `pause` before each retry.
//! - `heap` (+0x31E30, the frame heaps' allocation): the common multiple of two alignments without
//!   the loop of divisions; what it cannot place goes to the title's.
//!
//! From larp-more-better (GPL-3.0) as ported by PengVIn (`spin_fixes.rs`, GPL-3.0-or-later);
//! ported from there. Its pieces of a heap for each thread and its spare heap are left out.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::Image;
use super::entity_lookup::short_jump;
use larp_loader::absolute_jump;

pub const SWITCH: &str = "LARP_SPIN_FIXES";

/// Which are asked for: the lock, the take, the heap.
fn asked(value: &str) -> Result<[bool; 3], String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => Ok([false; 3]),
        "1" | "on" | "true" | "yes" | "all" => Ok([true; 3]),
        list => {
            let mut asked = [false; 3];
            for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                let at = ["lock", "pop", "heap"].iter().position(|n| *n == name).ok_or_else(|| name.to_owned())?;
                asked[at] = true;
            }
            Ok(asked)
        }
    }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) {
    let value = std::env::var(SWITCH).unwrap_or_default();
    let [spin, take, heap] = asked(&value).unwrap_or_else(|name| {
        tracing::warn!(target: "larp_gpu::host", "{SWITCH}: {name:?} is not 1, 0 or a list of lock, pop, heap: read as 0");
        [false; 3]
    });
    // SAFETY: by this function's contract.
    unsafe {
        if spin {
            super::said("the locks' spin", SWITCH, lock(image));
        }
        if take {
            super::said("the job queues' take", SWITCH, pop(image));
        }
        if heap {
            super::said("the frame heaps' allocation", SWITCH, frame_heap(image));
        }
    }
}

/// A free lock's owner word.
const FREE: u64 = 0xFFFF_FFFF_0000_0000;
const ROUNDS: u32 = 1024;

/// `test ebp, ebp; je slow; mov r14, FREE; spin: mov rax, r14; lock cmpxchg [rsi], r15; je taken;
/// call pause; dec ebp; jne spin`.
const SPIN: (usize, &[u8]) = (
    0x4B8A,
    &[
        0x85, 0xED, 0x74, 0x1D, 0x49, 0xBE, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x4C, 0x89, 0xF0, 0xF0, 0x4C, 0x0F, 0xB1, 0x3E,
        0x74, 0x3D, 0xE8, 0x79, 0x6A, 0xF4, 0x04, 0xFF, 0xCD, 0x75, 0xED,
    ],
);
/// The slow wait's start (`mov r14, FREE; cmp rbx, r14`), and where the lock's count is set.
const SLOW: (usize, &[u8]) = (0x4BAB, &[0x49, 0xBE, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x4C, 0x39, 0xF3]);
const TAKEN: (usize, &[u8]) = (0x4BDF, &[0xC7, 0x46, 0x10, 0x01, 0x00, 0x00, 0x00]);

/// rsi the lock, r15 the owner word wanted, ebp the rounds; rax and r14 are free on both ways out.
fn spin_stub(base: usize) -> Vec<u8> {
    let mut code = vec![0x85, 0xED, 0x74, 0]; // test ebp, ebp; je slow
    let none = code.len() - 1;
    code.push(0xB8); // mov eax, ROUNDS
    code.extend(ROUNDS.to_le_bytes());
    code.extend([0x39, 0xC5, 0x0F, 0x47, 0xE8]); // cmp ebp, eax; cmova ebp, eax
    code.extend([0x49, 0xBE]); // mov r14, FREE
    code.extend(FREE.to_le_bytes());
    let round = code.len();
    code.extend([0x48, 0x8B, 0x06]); // mov rax, [rsi]
    code.extend([0x4C, 0x39, 0xF0, 0x75, 0]); // cmp rax, r14; jne wait
    let held = code.len() - 1;
    code.extend([0xF0, 0x4C, 0x0F, 0xB1, 0x3E, 0x74, 0]); // lock cmpxchg [rsi], r15; je taken
    let got = code.len() - 1;
    let wait = code.len();
    code.extend([0xF3, 0x90, 0xFF, 0xCD, 0x75, 0]); // pause; dec ebp; jne round
    let again = code.len() - 1;
    let slow = code.len();
    code.extend(absolute_jump(base.wrapping_add(SLOW.0)));
    let taken = code.len();
    code.extend(absolute_jump(base.wrapping_add(TAKEN.0)));
    for (from, to) in [(none, slow), (held, wait), (got, taken), (again, round)] {
        short_jump(&mut code, from, to);
    }
    code
}

/// # Safety
/// As [`super::install`].
pub unsafe fn lock(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[SPIN, SLOW, TAKEN]) {
        return Err(why);
    }
    // SAFETY: whole instructions, compared above, that no branch from outside enters but at their
    // first; the stub keeps what both ways out read.
    unsafe { larp_loader::jump_stub(image.base.wrapping_add(SPIN.0), SPIN.1, &spin_stub(image.base)) }.map_err(|e| e.to_string())
}

/// The take (rcx a queue: its position at +4, 2048 turns at +8, 2048 jobs at +0x2008) with what
/// fills it up to the next function.
const POP: (usize, [u8; 80]) = (
    0x4D9_DA60,
    [
        0x8B, 0x41, 0x04, 0x41, 0x89, 0xC0, 0x89, 0xC2, 0x41, 0x81, 0xE0, 0xFF, 0x07, 0x00, 0x00, 0x8D, 0x42, 0x01, 0x46, 0x8B, 0x4C, 0x81,
        0x08, 0x41, 0x39, 0xC1, 0x75, 0x20, 0x89, 0xD0, 0xF0, 0x44, 0x0F, 0xB1, 0x49, 0x04, 0x39, 0xC2, 0x75, 0xDB, 0x4A, 0x8B, 0x84, 0xC1,
        0x08, 0x20, 0x00, 0x00, 0x81, 0xC2, 0x00, 0x08, 0x00, 0x00, 0x42, 0x89, 0x54, 0x81, 0x08, 0xC3, 0x79, 0xC2, 0x31, 0xC0, 0xC3, 0xCC,
        0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
    ],
);

/// The same up to its two ways round, which go through a `pause` each: a place not filled yet
/// (`js none; pause; jmp` to the start) and an exchange lost (`pause; jmp` behind the first load,
/// eax holding what the exchange found); then `none: xor eax, eax; ret`.
fn pop_code() -> [u8; 80] {
    let mut code = POP.1;
    code[0x27] = 0x1A;
    code[0x3C..0x49].copy_from_slice(&[0x78, 0x08, 0xF3, 0x90, 0xEB, 0xBE, 0xF3, 0x90, 0xEB, 0xBD, 0x31, 0xC0, 0xC3]);
    code
}

/// # Safety
/// As [`super::install`].
pub unsafe fn pop(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[(POP.0, &POP.1)]) {
        return Err(why);
    }
    // SAFETY: a whole function and what fills it up, compared above, entered at its first only.
    unsafe { larp_loader::patch(image.base.wrapping_add(POP.0), &POP.1, &pop_code()) }.map_err(|e| e.to_string())
}

/// The allocation's start: eight pushes, `sub rsp, 38h`.
const HEAP: (usize, &[u8]) =
    (0x3_1E30, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38]);
/// Its tables, each by the `lea` that names it: the kinds' alignments (u64), then per heap a bias
/// (u32), the base (u64), the first buffer (24 bytes apart) and the two cursors (u64).
const TABLES: [(usize, [u8; 7], usize); 5] = [
    (0x3_1E45, [0x48, 0x8D, 0x15, 0x74, 0x67, 0x1D, 0x06], 0x620_85C0),
    (0x3_1EB2, [0x48, 0x8D, 0x0D, 0xE7, 0xC3, 0x77, 0x07], 0x77A_E2A0),
    (0x3_1EB9, [0x48, 0x8D, 0x35, 0x50, 0xC4, 0x77, 0x07], 0x77A_E310),
    (0x3_1ECE, [0x48, 0x8D, 0x0D, 0xFB, 0xC2, 0x77, 0x07], 0x77A_E1D0),
    (0x3_1EE0, [0x48, 0x8D, 0x05, 0x59, 0xC4, 0x77, 0x07], 0x77A_E340),
];
const HEAPS: u32 = 6;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ALLOCATE: AtomicUsize = AtomicUsize::new(0);

/// `(bytes, from the top, kind, alignment, heap) -> address`.
type Allocate = extern "system" fn(u64, u64, u64, u64, u64) -> u64;

/// The least common multiple of a kind's alignment and the caller's; none for what the title's
/// own must answer (a zero, or one that does not fit).
fn common(kind: u64, caller: u64) -> Option<u64> {
    if kind == 0 || caller == 0 {
        return None;
    }
    if kind.is_power_of_two() && caller.is_power_of_two() {
        return Some(kind.max(caller));
    }
    let (mut a, mut b) = (kind, caller);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    (kind / a).checked_mul(caller)
}

fn rest(x: u64, align: u64) -> u64 {
    if align.is_power_of_two() { x & (align - 1) } else { x % align }
}

/// Takes `size` bytes from the heap whose cursors are `cursors`, at an offset that `delta` away is
/// on `align`, as the title does: from the bottom the first one up, from the top the last one down
/// from a multiple of 128. None where it does not fit or the numbers are out of what fits in 31
/// bits: the title's own then.
fn bump(cursors: &AtomicU64, size: u32, from_top: bool, delta: u64, align: u64) -> Option<u32> {
    const MOST: u32 = i32::MAX as u32;
    // (An address below the first buffer's makes `delta` wrap, which a power of two is right with.)
    if size > MOST || align == 0 || align > MOST.into() || (delta > u64::MAX >> 1 && !align.is_power_of_two()) {
        return None;
    }
    let mut now = cursors.load(Ordering::Relaxed);
    loop {
        let (bottom, top) = (now as u32, (now >> 32) as u32);
        if bottom > top || top > MOST {
            return None;
        }
        let (at, next) = if from_top {
            let down = u64::from(top.checked_sub(size)? & !127);
            let at = u32::try_from(down.checked_sub(rest(delta.wrapping_add(down), align))?).ok()?;
            if at < bottom {
                return None;
            }
            (at, u64::from(at) << 32 | u64::from(bottom))
        } else {
            let over = rest(delta.wrapping_add(bottom.into()), align);
            let at = u32::try_from(u64::from(bottom) + if over == 0 { 0 } else { align - over }).ok()?;
            let end = at.checked_add(size).filter(|&end| end <= top)?;
            (at, u64::from(top) << 32 | u64::from(end))
        };
        match cursors.compare_exchange_weak(now, next, Ordering::AcqRel, Ordering::Relaxed) {
            Ok(_) => return Some(at),
            Err(found) => {
                std::hint::spin_loop();
                now = found;
            }
        }
    }
}

extern "system" fn allocate(size: u64, from_top: u64, kind: u64, align: u64, heap: u64) -> u64 {
    // (The title reads the size, the kind and the heap as 32 bits, the end as eight.)
    place(size as u32, from_top as u8 != 0, kind as u32, align, heap as u32).unwrap_or_else(|| {
        // SAFETY: stored before the detour was, the function as it was.
        let title: Allocate = unsafe { std::mem::transmute(ALLOCATE.load(Ordering::Acquire)) };
        title(size, from_top, kind, align, heap)
    })
}

fn place(size: u32, from_top: bool, kind: u32, align: u64, heap: u32) -> Option<u64> {
    if heap >= HEAPS {
        return None;
    }
    let image = BASE.load(Ordering::Relaxed);
    let at = |table: usize, stride: usize, i: u32| image + TABLES[table].2 + stride * i as usize;
    // SAFETY: the title's own tables, compared at the start with the code that names them, by the
    // numbers it passes, as its own body reads them.
    let (kind, bias, base, buffer, cursors) = unsafe {
        (
            *(at(0, 8, kind) as *const u64),
            u64::from(*(at(1, 4, heap) as *const u32)),
            *(at(2, 8, heap) as *const u64),
            *(at(3, 24, heap) as *const u64),
            AtomicU64::from_ptr(at(4, 8, heap) as *mut u64),
        )
    };
    let delta = bias.wrapping_add(base).wrapping_sub(buffer);
    Some(base + u64::from(bump(cursors, size, from_top, delta, common(kind, align)?)?))
}

/// # Safety
/// As [`super::install`].
pub unsafe fn frame_heap(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[HEAP]) {
        return Err(why);
    }
    if let Some(why) = TABLES.iter().find_map(|(at, lea, _)| image.other(&[(*at, lea)])) {
        return Err(why);
    }
    BASE.store(image.base, Ordering::Relaxed);
    // SAFETY: the function's first instructions, compared above, none of them relative; the hook
    // has its signature.
    unsafe { larp_loader::detour(image.base + HEAP.0, HEAP.1, &[], allocate as *const () as usize, &ALLOCATE) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    #[test]
    fn a_word_a_list_or_nothing() {
        assert_eq!([asked(""), asked("0"), asked("off")], [Ok([false; 3]), Ok([false; 3]), Ok([false; 3])]);
        assert_eq!(asked(" 1 "), Ok([true; 3]));
        assert_eq!((asked("lock"), asked("Pop, heap,")), (Ok([true, false, false]), Ok([false, true, true])));
        assert_eq!(asked("lock,door"), Err("door".into()));
    }

    /// The lock's spin with the stub, over a function of ours: 1 where the lock is taken, 2 where
    /// the slow wait is reached.
    #[test]
    fn the_spin_takes_a_free_lock_and_gives_up_on_a_held_one() {
        let part = Part::new(0x4B00, 0x200);
        for (at, bytes) in [SPIN, SLOW, TAKEN] {
            part.put(at, bytes);
        }
        // SAFETY: nothing runs the part yet.
        assert_eq!(unsafe { lock(part.image()) }, Ok(()));
        // push rsi; push rbp; push r14; push r15; mov rsi, rcx; mov r15, rdx; mov ebp, r8d
        part.put(0x4B00, &[0x56, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x89, 0xCE, 0x49, 0x89, 0xD7, 0x44, 0x89, 0xC5]);
        part.jump(0x4B0F, SPIN.0);
        for (at, answer) in [(SLOW.0, 2), (TAKEN.0, 1)] {
            part.put(at, &[0xB8, answer, 0, 0, 0, 0x41, 0x5F, 0x41, 0x5E, 0x5D, 0x5E, 0xC3]);
        }
        // SAFETY: a leaf that keeps the registers a function keeps.
        let f: extern "system" fn(*const AtomicU64, u64, u32) -> u32 = unsafe { std::mem::transmute(part.at(0x4B00)) };
        let word = AtomicU64::new(FREE);
        let mine = 7 << 32 | 1;
        assert_eq!((f(&word, mine, 1000), word.load(Ordering::Relaxed)), (1, mine));
        // Held: every round, none, and more than the most.
        for rounds in [1000, 0, u32::MAX] {
            assert_eq!((f(&word, 9 << 32 | 1, rounds), word.load(Ordering::Relaxed)), (2, mine));
        }
        // Threads that take turns lose no count.
        let (word, count) = (AtomicU64::new(FREE), AtomicU64::new(0));
        std::thread::scope(|s| {
            for thread in 1..=6_u64 {
                let (word, count) = (&word, &count);
                s.spawn(move || {
                    for _ in 0..2000 {
                        while f(word, thread << 32 | 1, 1000) != 1 {
                            std::thread::yield_now();
                        }
                        count.store(count.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
                        word.store(FREE, Ordering::Release);
                    }
                });
            }
        });
        assert_eq!(count.load(Ordering::Relaxed), 12_000);
    }

    #[repr(C)]
    struct Queue {
        pushed: u32,
        taken: std::sync::atomic::AtomicU32,
        turns: [std::sync::atomic::AtomicU32; 2048],
        jobs: [AtomicU64; 2048],
    }

    #[test]
    fn the_take_gives_each_job_once_and_none_from_an_empty_queue() {
        use std::sync::atomic::AtomicU32;
        const JOBS: u32 = 2000;
        let part = Part::new(POP.0, 0x100);
        part.put(POP.0, &POP.1);
        // SAFETY: nothing runs the part yet.
        assert_eq!(unsafe { pop(part.image()) }, Ok(()));
        // SAFETY: a leaf of this signature.
        let take: extern "system" fn(*const Queue) -> u64 = unsafe { std::mem::transmute(part.at(POP.0)) };
        let queue = Box::new(Queue {
            pushed: JOBS,
            taken: AtomicU32::new(0),
            // A filled place holds its position + 1, an empty one its position.
            turns: std::array::from_fn(|i| AtomicU32::new(i as u32 + u32::from(i < JOBS as usize))),
            jobs: std::array::from_fn(|i| AtomicU64::new(i as u64 + 1)),
        });
        assert_eq!((std::mem::offset_of!(Queue, turns), std::mem::offset_of!(Queue, jobs)), (8, 0x2008));
        let sum = AtomicU64::new(0);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    loop {
                        match take(&*queue) {
                            0 => break,
                            job => sum.fetch_add(job, Ordering::Relaxed),
                        };
                    }
                });
            }
        });
        let jobs = u64::from(JOBS);
        assert_eq!(sum.load(Ordering::Relaxed), jobs * (jobs + 1) / 2);
        assert_eq!((queue.pushed, queue.taken.load(Ordering::Relaxed)), (JOBS, JOBS));
        // The turn of a taken place is the next round's.
        assert_eq!(queue.turns[5].load(Ordering::Relaxed), 5 + 2048);
    }

    /// The title's own arithmetic, written plainly: the first offset up, or the last one down.
    fn title(now: u64, size: u32, from_top: bool, delta: u64, align: u64) -> Option<(u32, u64)> {
        let (bottom, top) = (now & 0xFFFF_FFFF, now >> 32);
        if from_top {
            let mut at = top.checked_sub(size.into())? & !127;
            while (delta + at) % align != 0 {
                at = at.checked_sub(1)?;
            }
            (at >= bottom).then_some((at as u32, at << 32 | bottom))
        } else {
            let mut at = bottom;
            while (delta + at) % align != 0 {
                at += 1;
            }
            let end = at + u64::from(size);
            (end <= top).then_some((at as u32, top << 32 | end))
        }
    }

    #[test]
    fn the_heap_gives_what_the_titles_would() {
        for align in [1, 16, 48, 128, 192, 256, 768] {
            for delta in [0, 0x40, 0x1_0010, 0x7FFF_0000] {
                for from_top in [false, true] {
                    let cursors = AtomicU64::new(0x4000 << 32 | 0x11);
                    let mut taken = 0;
                    loop {
                        let now = cursors.load(Ordering::Relaxed);
                        let expected = title(now, 0x130, from_top, delta, align);
                        let at = bump(&cursors, 0x130, from_top, delta, align);
                        assert_eq!(at, expected.map(|(at, _)| at));
                        let Some((_, next)) = expected else { break };
                        assert_eq!(cursors.load(Ordering::Relaxed), next);
                        taken += 1;
                    }
                    assert!(taken > 10, "{align} {delta} {from_top}");
                }
            }
        }
        // What does not fit leaves the cursors alone, for the title's own answer.
        let cursors = AtomicU64::new(0x100 << 32);
        assert_eq!((bump(&cursors, 0x101, false, 0, 16), bump(&cursors, 0x101, true, 0, 16)), (None, None));
        assert_eq!(cursors.load(Ordering::Relaxed), 0x100 << 32);
    }

    #[test]
    fn the_alignments_common_multiple() {
        assert_eq!((common(16, 256), common(256, 16), common(48, 16), common(48, 64)), (Some(256), Some(256), Some(48), Some(192)));
        assert_eq!((common(12, 18), common(0, 16), common(16, 0), common(3, u64::MAX - 1)), (Some(36), None, None, None));
    }

    #[test]
    fn the_leas_name_the_tables() {
        for (at, lea, table) in TABLES {
            let d = i32::from_le_bytes(lea[3..].try_into().unwrap());
            assert_eq!((at + 7).wrapping_add_signed(d as isize), table);
        }
    }
}
