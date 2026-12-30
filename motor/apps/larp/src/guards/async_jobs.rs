//! The title's pool of asynchronous jobs (+0x764A8F0, 0x130 bytes each), which a crowded scene can
//! empty.
//!
//! A job's place comes back once a thread has run it. The jobs a thread of the title makes while
//! it runs another go to a queue the same threads serve; with the pool empty they all wait in the
//! allocation (+0x548C0), nobody is left to run what would free a place, and after 10,000 tries
//! (about 0.7 s) the title stops at its own `int3` (+0x54A19).
//!
//! `LARP_ASYNC_JOB_POOL` (on): the pool made with [`ROOM`] places where the title asks for fewer.
//! Only the start's lookup of this one pool's size is redirected.
//!
//! `LARP_ASYNC_JOB_SPARE` (on): with the pool empty all the same, a job goes to one of [`SPARE`]
//! places of ours, beside the pool. The title's own paths are its own as before: a stub where its
//! wait begins asks for a spare place first, and one where a place goes back asks whether it is
//! ours. A job whose caller wants its number in the pool (flag 0x10) never gets one, for it has
//! none.
//!
//! The two together stay under what the queues hold: each keeps 2048 jobs, and a push into a full
//! one (+0x4DA41C0) spins until there is room, which is the same freeze one step later.
//!
//! The defect and the idea of places beside the pool are PengVIn's (`async_job_pool.rs`,
//! GPL-3.0-or-later). There the title's wait and its return are replaced whole; the stubs here and
//! what they call are ours.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{Image, title_size};
use larp_loader::absolute_jump;

pub const SWITCH: &str = "LARP_ASYNC_JOB_POOL";
pub const SPARE_SWITCH: &str = "LARP_ASYNC_JOB_SPARE";

/// The pool's object, by its address here: the first place, then u32s: a place's bytes (+8), the
/// places (+0xC), those in use (+0x10); the list's head (+0x20, a free place's number in its low
/// half, [`EMPTY`] for none).
pub(super) const POOL: usize = 0x764_A8F0;
pub(super) const COUNT_AT: usize = 0xC;
pub(super) const USED_AT: usize = 0x10;
const HEAD_AT: usize = 0x20;
const EMPTY: u32 = 0x1_FFFE;

/// The call that looks the pool's size up as it is made (name 0xD984B168).
const SIZE_CALL: (usize, [u8; 5]) = (0x5B7_B100, [0xE8, 0x3B, 0x3E, 0x55, 0xFF]);

/// The places the pool is given at the least, the spare ones, and the jobs a queue holds.
const ROOM: u32 = 1024;
const SPARE: usize = 512;
const QUEUE: usize = 2048;
const _: () = assert!(ROOM as usize + SPARE + 512 <= QUEUE);

const JOB: usize = 0x130;

/// The allocation's test of the list, `mov rax, [r12+20h]; cmp eax, 1FFFEh; je` to the wait: r12
/// is the pool.
const TEST: (usize, &[u8]) = (0x5_4907, &[0x49, 0x8B, 0x44, 0x24, 0x20, 0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x74, 0x6F]);
/// The wait's first two instructions (two registers put on the stack), and what follows them.
const WAIT: (usize, &[u8]) = (0x5_4982, &[0x4C, 0x89, 0x74, 0x24, 0x28, 0x48, 0x89, 0x7C, 0x24, 0x30]);
const WAITING: (usize, &[u8]) = (0x5_498C, &[0x31, 0xFF, 0x44, 0x8D, 0x77, 0x01]);
/// Where the allocation goes on with the place in rbx (`mov rcx, rbx; mov rdx, rsi`): rsi is what
/// was asked, its flags at +8.
const GIVEN: (usize, &[u8]) = (0x5_4A45, &[0x48, 0x89, 0xD9, 0x48, 0x89, 0xF2]);
/// Where a finished job's place goes back: `mov rcx, [pool]; mov rax, rsi` (rsi the job), what
/// follows, and where the function goes on after it.
const BACK: (usize, &[u8]) = (0x256_FD63, &[0x48, 0x8B, 0x0D, 0x86, 0xAB, 0x0D, 0x05, 0x48, 0x89, 0xF0]);
const TO_POOL: (usize, &[u8]) = (0x256_FD6D, &[0x31, 0xD2, 0x41, 0xB9, 0x00, 0x00, 0xFE, 0xFF]);
const IS_BACK: (usize, &[u8]) = (0x256_FDF5, &[0x48, 0x8B, 0x4C, 0x24, 0x28, 0x48, 0x85, 0xC9]);

/// A place's number asked for with the job.
const WANTS_NUMBER: u32 = 0x10;

extern "system" fn size(table: usize, buckets: u32, name: u32, default: u32) -> u32 {
    let title = title_size(table, buckets, name, default);
    let made = room(title);
    tracing::info!(target: "larp_gpu::host", title, made, "title guard: places for asynchronous jobs ({SWITCH})");
    made
}

/// The places made where the title asks for `title`; none stays none (the lookup found no pool).
fn room(title: u32) -> u32 {
    if title == 0 { 0 } else { title.max(ROOM) }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn more(image: Image) -> Result<(), String> {
    // SAFETY: by this function's contract; `size` has the lookup's signature.
    unsafe { image.size_lookup(SIZE_CALL.0, &SIZE_CALL.1, size) }
}

/// One spare place, aligned as the pool's first is.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Line([u8; 64]);

/// The spare places free now.
static FREE: Mutex<Vec<u16>> = Mutex::new(Vec::new());
/// Where the first of them is.
static FIRST: AtomicUsize = AtomicUsize::new(0);
static GIVEN_OUT: AtomicU64 = AtomicU64::new(0);

/// The most spare places out at once beside a pool of `count`: with it they stay a quarter of a
/// queue under what one holds.
fn most_spare(count: u32) -> usize {
    (QUEUE - QUEUE / 4).saturating_sub(count as usize).min(SPARE)
}

/// In the title's allocation, its list empty a moment ago: a spare place, or null for the title's
/// own wait (the list has one again, the caller wants a number, or none is left here).
extern "system" fn spare_place(pool: usize, flags: u32) -> usize {
    if pool == 0 || flags & WANTS_NUMBER != 0 {
        return 0;
    }
    // SAFETY: the title's pool, which the caller holds; it changes these by locked instructions.
    let (head, count) = unsafe { (AtomicU64::from_ptr((pool + HEAD_AT) as *mut u64), *((pool + COUNT_AT) as *const u32)) };
    for _ in 0..16 {
        if head.load(Ordering::Acquire) as u32 != EMPTY {
            return 0;
        }
        std::hint::spin_loop();
    }
    let place = {
        let mut free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
        if SPARE - free.len() < most_spare(count) { free.pop() } else { None }
    };
    let Some(place) = place else { return 0 };
    let times = GIVEN_OUT.fetch_add(1, Ordering::Relaxed) + 1;
    if super::worth_a_line(times) {
        tracing::warn!(target: "larp_gpu::host", times, places = count, "title guard: the pool of asynchronous jobs is empty: a spare place given ({SPARE_SWITCH})");
    }
    FIRST.load(Ordering::Acquire) + usize::from(place) * JOB
}

/// A spare place is free again: `job` is one ([`back_stub`] asked).
extern "system" fn spare_back(job: usize) {
    static WRONG: AtomicU32 = AtomicU32::new(0);
    let at = job - FIRST.load(Ordering::Acquire);
    if !at.is_multiple_of(JOB) {
        if WRONG.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::error!(target: "larp_gpu::host", at, "title guard: no job's address among the spare places; left out ({SPARE_SWITCH})");
        }
        return;
    }
    // (The room for all of them is there from the start: nothing is allocated here.)
    FREE.lock().unwrap_or_else(PoisonError::into_inner).push((at / JOB) as u16);
}

/// At [`WAIT`]: asks `hook` (the pool, the flags) for a place; goes on behind the wait with it, or
/// into the wait without. The stack stands as at the title's own calls there, with the room a
/// callee may use below the two registers' places. Volatile registers are free: the wait begins
/// with a call.
fn wait_stub(base: usize, hook: usize) -> Vec<u8> {
    let mut code = vec![
        0x4C, 0x89, 0xE1, // mov rcx, r12
        0x8B, 0x56, 0x08, // mov edx, [rsi+8]
        0x48, 0xB8, // mov rax, hook
    ];
    code.extend((hook as u64).to_le_bytes());
    code.extend([0xFF, 0xD0, 0x48, 0x85, 0xC0, 0x74, 0]); // call rax; test rax, rax; je none
    let from = code.len() - 1;
    code.extend([0x48, 0x89, 0xC3]); // mov rbx, rax
    code.extend(absolute_jump(base.wrapping_add(GIVEN.0)));
    let none = code.len();
    super::entity_lookup::short_jump(&mut code, from, none);
    code.extend(WAIT.1);
    code.extend(absolute_jump(base.wrapping_add(WAITING.0)));
    code
}

/// At [`BACK`]: a job in the `len` bytes from `first` goes to `hook`, any other the title's way,
/// with rcx and rax as [`BACK`]'s two instructions leave them.
fn back_stub(base: usize, first: usize, len: u32, hook: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x89, 0xF0, 0x48, 0xB9]; // mov rax, rsi; mov rcx, first
    code.extend((first as u64).to_le_bytes());
    code.extend([0x48, 0x29, 0xC8, 0x48, 0x3D]); // sub rax, rcx; cmp rax, len
    code.extend(len.to_le_bytes());
    code.extend([0x73, 0]); // jae title
    let from = code.len() - 1;
    code.extend([0x48, 0x89, 0xF1, 0x48, 0xB8]); // mov rcx, rsi; mov rax, hook
    code.extend((hook as u64).to_le_bytes());
    code.extend([0xFF, 0xD0]); // call rax
    code.extend(absolute_jump(base.wrapping_add(IS_BACK.0)));
    let title = code.len();
    super::entity_lookup::short_jump(&mut code, from, title);
    code.extend([0x48, 0xB8]); // mov rax, &pool
    code.extend((base.wrapping_add(POOL) as u64).to_le_bytes());
    code.extend([0x48, 0x8B, 0x08, 0x48, 0x89, 0xF0]); // mov rcx, [rax]; mov rax, rsi
    code.extend(absolute_jump(base.wrapping_add(TO_POOL.0)));
    code
}

/// # Safety
/// As [`super::install`].
pub unsafe fn spare(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[TEST, WAIT, WAITING, GIVEN, BACK, TO_POOL, IS_BACK]) {
        return Err(why);
    }
    let bytes = SPARE * JOB;
    let first = vec![Line([0; 64]); bytes.div_ceil(64)].leak().as_ptr() as usize;
    // (The lowest is given first.)
    *FREE.lock().unwrap_or_else(PoisonError::into_inner) = (0..SPARE as u16).rev().collect();
    FIRST.store(first, Ordering::Release);
    let base = image.base;
    let back = back_stub(base, first, bytes as u32, spare_back as *const () as usize);
    let wait = wait_stub(base, spare_place as *const () as usize);
    // SAFETY: whole instructions, compared above, that no branch enters but at their first; the
    // stubs keep the registers a call keeps and go on where the title's code does. The return
    // first: alone it is the title's, for no job is ours until the other is in.
    unsafe {
        larp_loader::jump_stub(base.wrapping_add(BACK.0), BACK.1, &back).map_err(|e| e.to_string())?;
        larp_loader::jump_stub(base.wrapping_add(WAIT.0), WAIT.1, &wait).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    #[test]
    fn the_call_names_the_lookup_and_the_return_the_pool() {
        let to = |at: usize, d: &[u8]| (at + 4).wrapping_add_signed(i32::from_le_bytes(d.try_into().unwrap()) as isize);
        assert_eq!(SIZE_CALL.1[0], 0xE8);
        assert_eq!(to(SIZE_CALL.0 + 1, &SIZE_CALL.1[1..]), super::super::POOL_SIZE);
        assert_eq!(to(BACK.0 + 3, &BACK.1[3..7]), POOL);
        assert_eq!((WAIT.0 + WAIT.1.len(), BACK.0 + BACK.1.len()), (WAITING.0, TO_POOL.0));
        assert_eq!(TEST.0 + TEST.1.len() + TEST.1[11] as usize, WAIT.0);
    }

    #[test]
    fn the_pool_never_shrinks_or_appears() {
        assert_eq!([0, 1, 256, 1024, 1500].map(room), [0, 1024, 1024, 1024, 1500]);
        // With what the pool has, no queue is ever filled.
        assert_eq!([256, 1024, 1200, 1536, 5000].map(most_spare), [512, 512, 336, 0, 0]);
    }

    /// The title's allocation around the wait: pushes, r12 the pool, rsi what is asked; rax gives
    /// back rbx at [`GIVEN`] and 1 where the title's own wait is reached with the stack as it left it.
    fn allocation(hook: usize) -> Part {
        let part = Part::new(0x5_4800, 0x400);
        part.put(0x5_4800, &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38, // the pushes
            0x49, 0x89, 0xCC, 0x48, 0x89, 0xD6, // mov r12, rcx; mov rsi, rdx
            0x49, 0xC7, 0xC6, 0x07, 0x00, 0x00, 0x00, // mov r14, 7
            0x31, 0xDB, // xor ebx, ebx
        ]);
        part.jump(0x5_481F, WAIT.0);
        let end = [0x48, 0x83, 0xC4, 0x38, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3];
        // mov rax, rbx
        part.put(GIVEN.0, &[&[0x48, 0x89, 0xD8][..], &end].concat());
        // mov rax, [rsp+28h]; add rax, -6 (r14 is on the stack where the wait keeps it: 7 - 6 = 1)
        part.put(WAITING.0, &[&[0x48, 0x8B, 0x44, 0x24, 0x28, 0x48, 0x83, 0xC0, 0xFA][..], &end].concat());
        part.put(WAIT.0, WAIT.1);
        let base = part.image().base;
        // SAFETY: two whole instructions of code nothing runs yet.
        unsafe { larp_loader::jump_stub(part.at(WAIT.0), WAIT.1, &wait_stub(base, hook)) }.unwrap();
        part
    }

    #[repr(C)]
    struct Pool {
        first: usize,
        stride: u32,
        count: u32,
        used: u64,
        watched: usize,
        head: u64,
    }

    #[repr(C)]
    struct Asked {
        after: usize,
        flags: u32,
    }

    /// One test for all of it: the spare places are the process's.
    #[test]
    fn an_empty_pool_gives_spare_places_and_takes_them_back() {
        let first = vec![Line([0; 64]); (SPARE * JOB).div_ceil(64)].leak().as_ptr() as usize;
        *FREE.lock().unwrap() = (0..SPARE as u16).rev().collect();
        FIRST.store(first, Ordering::Release);

        let part = allocation(spare_place as *const () as usize);
        // SAFETY: the part keeps a function's registers and returns.
        let ask: extern "system" fn(*const Pool, *const Asked) -> usize = unsafe { std::mem::transmute(part.at(0x5_4800)) };
        let mut pool = Pool { first: 0x1000, stride: JOB as u32, count: ROOM, used: 0, watched: 0, head: 7 << 32 | u64::from(EMPTY) };
        let plain = Asked { after: 0, flags: 0x3 };
        let jobs: Vec<usize> = (0..SPARE).map(|_| ask(&pool, &plain)).collect();
        assert_eq!(jobs, (0..SPARE).map(|i| first + i * JOB).collect::<Vec<_>>());
        // None left, a number wanted, or the pool's list filled again: the title's own wait.
        assert_eq!(ask(&pool, &plain), 1);
        spare_back(jobs[3]);
        assert_eq!(ask(&pool, &Asked { after: 0, flags: 0x13 }), 1);
        pool.head = 9 << 32 | 5;
        assert_eq!(ask(&pool, &plain), 1);
        pool.head = u64::from(EMPTY);
        assert_eq!(ask(&pool, &plain), jobs[3]);

        // The return: rsi the job; [rsp+28h] is what the function reads after it.
        let back = Part::new(0x256_FC00, 0x400);
        let end = [0x48, 0x83, 0xC4, 0x58, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3];
        back.put(0x256_FC00, &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58, // the pushes
            0x48, 0x89, 0xCE, // mov rsi, rcx
        ]);
        back.jump(0x256_FC13, BACK.0);
        back.put(IS_BACK.0, &[&[0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00][..], &end].concat()); // mov rax, 2
        back.put(TO_POOL.0, &[&[0x48, 0x01, 0xC8][..], &end].concat()); // add rax, rcx
        back.put(BACK.0, BACK.1);
        let at = back.image().base;
        // The pool's address is read from the image: one of ours, at the same distance.
        let pool_at = Part::new(POOL, 8);
        pool_at.put(POOL, &0x5000_0000_usize.to_le_bytes());
        let mut stub = back_stub(at, first, (SPARE * JOB) as u32, spare_back as *const () as usize);
        let named = (at.wrapping_add(POOL) as u64).to_le_bytes();
        let i = stub.windows(8).position(|w| w == named).unwrap();
        stub[i..i + 8].copy_from_slice(&(pool_at.at(POOL) as u64).to_le_bytes());
        // SAFETY: as above.
        unsafe { larp_loader::jump_stub(back.at(BACK.0), BACK.1, &stub) }.unwrap();
        // SAFETY: as above.
        let give: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(back.at(0x256_FC00)) };
        for &job in &jobs {
            assert_eq!(give(job), 2);
        }
        assert_eq!(FREE.lock().unwrap().len(), SPARE);
        // Another's goes the title's way, with rcx the pool and rax the job.
        for job in [0x1000, first - JOB, first + SPARE * JOB] {
            assert_eq!(give(job), 0x5000_0000 + job);
        }
        assert_eq!(FREE.lock().unwrap().len(), SPARE);
    }
}
