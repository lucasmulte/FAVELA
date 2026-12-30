//! `LARP_STALE_JOB_GUARD` (on): a job whose object is gone is left out.
//!
//! One of the title's job workers takes the lock of the object a job is about (+0x27EFAC), calls the
//! object's second function through its table (+0x27EFBE) and gives the lock back. An object destroyed
//! while its job waited has had its memory used again: its table is none any more, and the call ends
//! the game.
//!
//! The call that takes the lock goes through [`take_lock`]. An object whose table lies in the title's
//! image, where all its classes have theirs, has its lock taken as before. For any other the worker
//! goes on behind the place where it gives the lock back, as after a job that is done. An object
//! destroyed after that look, or whose memory happens to hold an address of the image, is not noticed.
//!
//! From LarpCity's `stale_job.rs` (GPL-3.0-or-later). There only the constant data counts as a place
//! for tables; here the whole image does, so that no object of the title's own can be taken for gone.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::{Image, other_code, worth_a_line};

pub const SWITCH: &str = "LARP_STALE_JOB_GUARD";

/// `mov rcx, r13` (the lock, +10h of the object in r15); the lock's call; `cmp dword [r15+0Ch], 3; je`
/// to the unlock; `mov rax, [r15]; mov rcx, r15; call [rax+8]; mov rcx, r13`; the unlock's call.
const WORKER: (usize, [u8; 32]) = (
    0x27_EFA9,
    [
        0x4C, 0x89, 0xE9, 0xE8, 0x8F, 0x5B, 0xD8, 0xFF, 0x41, 0x83, 0x7F, 0x0C, 0x03, 0x74, 0x09, 0x49, 0x8B, 0x07, 0x4C, 0x89, 0xF9, 0xFF,
        0x50, 0x08, 0x4C, 0x89, 0xE9, 0xE8, 0xE7, 0xEA, 0xB1, 0x04,
    ],
);
/// The lock's call, and its function: `(lock)`.
pub const CALL: (usize, [u8; 5]) = (WORKER.0 + 3, [0xE8, 0x8F, 0x5B, 0xD8, 0xFF]);
const LOCK: (usize, &[u8]) = (0x4B40, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]);

/// The image's address and bytes, and where the lock's function and what is behind the unlock are.
/// Written before the call is changed.
static IMAGE: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
static TAKES: AtomicUsize = AtomicUsize::new(0);
static BEHIND: AtomicUsize = AtomicUsize::new(0);

/// In place of the title's `lock(object + 10h)`. But for rax and the flags the lock's function finds
/// every register and the stack as from the title.
#[unsafe(naked)]
extern "system" fn take_lock(_lock: usize) {
    core::arch::naked_asm!(
        "mov rax, [rcx - 0x10]",
        "sub rax, [rip + {image}]",
        "cmp rax, [rip + {bytes}]",
        "jae 2f",
        "jmp [rip + {takes}]",
        "2:",
        "mov rdx, [rcx - 0x10]",
        "sub rsp, 0x28",
        "call {said}",
        // The frame above and the return address, which nothing returns to.
        "add rsp, 0x30",
        "jmp [rip + {behind}]",
        image = sym IMAGE,
        bytes = sym BYTES,
        takes = sym TAKES,
        said = sym left_out,
        behind = sym BEHIND,
    )
}

/// A job was left out: its object's lock is at `lock`, and `table` is where the object had its table.
extern "system" fn left_out(lock: usize, table: u64) {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
    if worth_a_line(times) {
        tracing::warn!(target: "larp_gpu::host", times, object = format_args!("{:#x}", lock.wrapping_sub(0x10)), table = format_args!("{table:#x}"), "title guard: a job whose object is gone is left out ({SWITCH})");
    }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if !image.holds(WORKER.0, &WORKER.1) {
        return Err(other_code(WORKER.0));
    }
    if let Some(why) = image.other(&[LOCK]) {
        return Err(why);
    }
    IMAGE.store(image.base, Ordering::Release);
    BYTES.store(image.size, Ordering::Release);
    TAKES.store(image.base + LOCK.0, Ordering::Release);
    BEHIND.store(image.base + WORKER.0 + WORKER.1.len(), Ordering::Release);
    // SAFETY: a direct call, compared above; `take_lock` makes it, or goes on where the worker holds no
    // lock and has the same stack.
    unsafe { larp_loader::call_site(image.base + CALL.0, &CALL.1, take_lock as *const () as usize) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_is_the_locks_and_the_code_ends_with_the_unlock() {
        assert_eq!(WORKER.1[3..8], CALL.1);
        assert_eq!((CALL.0 + 5).wrapping_add_signed(i32::from_le_bytes(CALL.1[1..].try_into().unwrap()) as isize), LOCK.0);
        // The skip of an object in state 3 goes to the unlock, the last of the code.
        assert_eq!((WORKER.1[13], 15 + usize::from(WORKER.1[14]) + 8), (0x74, WORKER.1.len()));
    }

    extern "system" fn lock(lock: *mut u64) {
        // SAFETY: the test's own object.
        unsafe { *lock += 1 };
    }

    /// The worker around the lock's call: 1 where it holds the lock.
    #[unsafe(naked)]
    extern "system" fn worker(_lock: *mut u64) -> u64 {
        core::arch::naked_asm!(
            "push rbx",
            "sub rsp, 0x20",
            "mov ebx, 7",
            "call {take}",
            "lea rax, [rbx - 6]",
            "add rsp, 0x20",
            "pop rbx",
            "ret",
            take = sym take_lock,
        )
    }

    /// Behind the unlock, on the same stack: 2, with the worker's own rbx.
    #[unsafe(naked)]
    extern "system" fn behind() {
        core::arch::naked_asm!("lea rax, [rbx - 5]", "add rsp, 0x20", "pop rbx", "ret")
    }

    #[test]
    fn only_an_object_with_a_table_has_its_lock_taken() {
        static TABLES: [u64; 4] = [0; 4];
        let start = TABLES.as_ptr() as usize;
        let end = start + size_of_val(&TABLES);
        IMAGE.store(start, Ordering::Release);
        BYTES.store(end - start, Ordering::Release);
        TAKES.store(lock as *const () as usize, Ordering::Release);
        BEHIND.store(behind as *const () as usize, Ordering::Release);
        // Table, state, lock.
        let run = |table: u64| {
            let mut object = [table, 0, 40];
            let result = worker(&mut object[2]);
            (result, object[2])
        };
        for live in [start, start + 8, end - 8] {
            assert_eq!(run(live as u64), (1, 41), "{live:#x}");
        }
        for gone in [0, 0xFFFF_FFFF_0000_0000, start as u64 - 8, end as u64] {
            assert_eq!(run(gone), (2, 40), "{gone:#x}");
        }
    }
}
