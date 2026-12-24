// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente linha do tempo (23/12/2026). Desenho e codigo nossos.
//
//! The title's waits and wakes as `LARP_FRAME_TIMELINE` keeps them (`larp_gpu::timeline`): what a
//! thread waited for and where in the title's image, who let it go on, and where.
//!
//! These stand in the title's imports only with that switch ([`super::module`]); without it none
//! of this runs. Each asks the host what the title asked, once, with what the title gave.
//!
//! Not seen: a wait that needed none (the title counts its semaphores itself and calls the system
//! only to sleep or to wake), and its slim locks.
#![allow(non_snake_case)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

use larp_gpu::timeline::{self, MUTEX, SEMAPHORE, TIMED_OUT, What};
use windows_sys::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading as host;

use super::{wait_ex_with_spin, wait_spin_us, wait_with_spin};
use crate::{HleExport, hle_export, runtime};

// (By hand: the bindings have them behind a feature this crate does not use.)
#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "EnterCriticalSection"]
    fn host_enter(section: *mut c_void);
    #[link_name = "TryEnterCriticalSection"]
    fn host_try_enter(section: *mut c_void) -> i32;
    #[link_name = "LeaveCriticalSection"]
    fn host_leave(section: *mut c_void);
}

pub(super) fn exports() -> Vec<HleExport> {
    vec![
        hle_export!(WaitForSingleObject),
        hle_export!(WaitForSingleObjectEx),
        hle_export!(WaitForMultipleObjects),
        hle_export!(ReleaseSemaphore),
        hle_export!(ReleaseMutex),
        hle_export!(SetEvent),
        hle_export!(EnterCriticalSection),
        hle_export!(LeaveCriticalSection),
    ]
}

/// Where the title's semaphore wait (`+0x569f0`, called with the semaphore and how often to take
/// it) comes back to: every wait of its threads for each other goes through it, so the place is
/// its caller's.
const SEMAPHORE_WAIT: usize = 0x5_6A0D;

/// `address` as an offset in the title's image; 0 for one below it or far above (a caller that is
/// not the title).
fn offset(address: usize) -> usize {
    image()
        .and_then(|base| address.checked_sub(base))
        .filter(|&at| at <= u32::MAX as usize)
        .unwrap_or(0)
}

/// Where the title's image is.
fn image() -> Option<usize> {
    #[cfg(test)]
    {
        let stood_in = tests::IMAGE.get();
        if stood_in != 0 {
            return Some(stood_in);
        }
    }
    runtime::main_image()
}

/// The place of a wait that returns to `caller`, with `outer` the word where
/// [`SEMAPHORE_WAIT`]'s function keeps its own return address.
fn wait_place(caller: usize, outer: usize) -> usize {
    if caller == SEMAPHORE_WAIT && outer != 0 { outer } else { caller }
}

/// Keeps a wait for `handle` at `place`, begun at `began` and over with `result`. A look that
/// found nothing (no time given) is no wait.
fn waited(began: u64, handle: HANDLE, place: usize, timeout_ms: u32, result: u32) {
    let ran_out = result == WAIT_TIMEOUT;
    if ran_out && timeout_ms == 0 {
        return;
    }
    let b = place as u64 | if ran_out { TIMED_OUT } else { 0 };
    timeline::until_now(What::Wait, began, handle as usize as u64, b);
}

/// The title's `WaitForSingleObject`.
///
/// The return address and the word 0x40 above it are on the stack only here: behind the return
/// address [`SEMAPHORE_WAIT`]'s function has 0x20 bytes of shadow space and three saved registers,
/// then its own return address.
#[unsafe(naked)]
extern "system" fn WaitForSingleObject(_handle: HANDLE, _timeout_ms: u32) -> u32 {
    core::arch::naked_asm!("mov r8, [rsp]", "mov r9, [rsp + 0x40]", "jmp {from}", from = sym wait_from)
}

extern "system" fn wait_from(handle: HANDLE, timeout_ms: u32, caller: usize, outer: usize) -> u32 {
    let began = timeline::begins();
    // SAFETY: the title's own call.
    let result = wait_with_spin(timeout_ms, wait_spin_us(), |timeout| unsafe {
        host::WaitForSingleObject(handle, timeout)
    });
    waited(began, handle, wait_place(offset(caller), offset(outer)), timeout_ms, result);
    result
}

/// The title's `WaitForSingleObjectEx`.
#[unsafe(naked)]
extern "system" fn WaitForSingleObjectEx(_handle: HANDLE, _timeout_ms: u32, _alertable: i32) -> u32 {
    core::arch::naked_asm!("mov r9, [rsp]", "jmp {from}", from = sym wait_ex_from)
}

extern "system" fn wait_ex_from(handle: HANDLE, timeout_ms: u32, alertable: i32, caller: usize) -> u32 {
    let began = timeline::begins();
    // SAFETY: the title's own call.
    let result = wait_ex_with_spin(timeout_ms, wait_spin_us(), alertable, |timeout, alertable| unsafe {
        host::WaitForSingleObjectEx(handle, timeout, alertable)
    });
    waited(began, handle, offset(caller), timeout_ms, result);
    result
}

/// The title's `WaitForMultipleObjects`, kept for the handle that ended it (where all were asked
/// for, or none came, for the last). Its place is not told: its arguments fill the registers.
extern "system" fn WaitForMultipleObjects(count: u32, handles: *const HANDLE, all: i32, timeout_ms: u32) -> u32 {
    let began = timeline::begins();
    // SAFETY: the title's own call.
    let result = unsafe { host::WaitForMultipleObjects(count, handles, all, timeout_ms) };
    if began != 0 && count != 0 && result != WAIT_FAILED {
        let which = if all == 0 && result < count { result } else { count - 1 };
        // SAFETY: one of the `count` handles the host has just read.
        let handle = unsafe { handles.add(which as usize).read() };
        waited(began, handle, 0, timeout_ms, result);
    }
    result
}

/// The title's `ReleaseSemaphore`. (A wake is kept before it is made: who it wakes comes after.)
#[unsafe(naked)]
extern "system" fn ReleaseSemaphore(_handle: HANDLE, _count: i32, _before: *mut i32) -> i32 {
    core::arch::naked_asm!("mov r9, [rsp]", "jmp {from}", from = sym release_from)
}

extern "system" fn release_from(handle: HANDLE, count: i32, before: *mut i32, caller: usize) -> i32 {
    let told = SEMAPHORE | (count as u64 & 0xFF) << 32 | offset(caller) as u64;
    timeline::mark(What::Wake, handle as usize as u64, told);
    // SAFETY: the title's own call.
    unsafe { host::ReleaseSemaphore(handle, count, before) }
}

/// The title's `ReleaseMutex`.
#[unsafe(naked)]
extern "system" fn ReleaseMutex(_handle: HANDLE) -> i32 {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym release_mutex_from)
}

extern "system" fn release_mutex_from(handle: HANDLE, caller: usize) -> i32 {
    timeline::mark(What::Wake, handle as usize as u64, MUTEX | offset(caller) as u64);
    // SAFETY: the title's own call.
    unsafe { host::ReleaseMutex(handle) }
}

/// The title's `SetEvent`.
#[unsafe(naked)]
extern "system" fn SetEvent(_handle: HANDLE) -> i32 {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym set_from)
}

extern "system" fn set_from(handle: HANDLE, caller: usize) -> i32 {
    timeline::mark(What::Wake, handle as usize as u64, offset(caller) as u64);
    // SAFETY: the title's own call.
    unsafe { host::SetEvent(handle) }
}

/// The title's `EnterCriticalSection`: a wait only where another thread is in it.
#[unsafe(naked)]
extern "system" fn EnterCriticalSection(_section: *mut c_void) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym enter_from)
}

extern "system" fn enter_from(section: *mut c_void, caller: usize) {
    // SAFETY: the title's own call, asked for in two steps.
    unsafe {
        if host_try_enter(section) == 0 {
            let began = timeline::begins();
            host_enter(section);
            timeline::until_now(What::Wait, began, section as usize as u64, offset(caller) as u64);
        }
    }
}

/// The title's `LeaveCriticalSection`: a wake where a thread waits for it.
extern "system" fn LeaveCriticalSection(section: *mut c_void) {
    // SAFETY: the title's own call: a critical section this thread is in.
    unsafe {
        if timeline::keeps() && waiting(section) > 0 {
            timeline::mark(What::Wake, section as usize as u64, MUTEX);
        }
        host_leave(section);
    }
}

/// The threads that wait for the critical section at `section`: its `LockCount`, behind a pointer,
/// has them from the third bit on, with every bit turned over.
///
/// # Safety
/// `section` is a critical section that has been made.
unsafe fn waiting(section: *const c_void) -> i32 {
    // SAFETY: by contract; the system's own threads change the word as we read it.
    let count = unsafe { &*section.cast::<AtomicI32>().add(2) };
    !count.load(Relaxed) >> 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn InitializeCriticalSection(section: *mut c_void);
        fn DeleteCriticalSection(section: *mut c_void);
    }

    thread_local! {
        /// The title's image as this thread's calls see it ([`image`]); 0: as it is.
        pub(super) static IMAGE: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn the_place_of_a_semaphore_wait_is_its_callers() {
        assert_eq!(wait_place(SEMAPHORE_WAIT, 0x248_24C7), 0x248_24C7);
        assert_eq!(wait_place(SEMAPHORE_WAIT, 0), SEMAPHORE_WAIT);
        assert_eq!(wait_place(0x1234, 0x248_24C7), 0x1234);
    }

    #[test]
    fn what_stands_in_passes_every_argument_on() {
        // SAFETY: handles owned by this test.
        unsafe {
            let semaphore = host::CreateSemaphoreW(null(), 0, 8, null());
            assert!(!semaphore.is_null());
            assert_eq!(WaitForSingleObject(semaphore, 0), WAIT_TIMEOUT);
            let mut before = -1;
            assert_ne!(ReleaseSemaphore(semaphore, 3, &mut before), 0);
            assert_eq!(before, 0);
            assert_eq!(WaitForSingleObject(semaphore, 1_000), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObjectEx(semaphore, 1_000, 0), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObjectEx(semaphore, 1_000, 1), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObject(semaphore, 5), WAIT_TIMEOUT);

            let event = host::CreateEventW(null(), 0, 0, null());
            assert_ne!(SetEvent(event), 0);
            // Of the two, only the event came.
            let both = [semaphore, event];
            assert_eq!(WaitForMultipleObjects(2, both.as_ptr(), 0, 1_000), WAIT_OBJECT_0 + 1);
            assert_eq!(WaitForMultipleObjects(2, both.as_ptr(), 1, 0), WAIT_TIMEOUT);
            assert_ne!(SetEvent(event), 0);
            assert_ne!(ReleaseSemaphore(semaphore, 1, null_mut()), 0);
            assert_eq!(WaitForMultipleObjects(2, both.as_ptr(), 1, 1_000), WAIT_OBJECT_0);

            let mutex = host::CreateMutexW(null(), 1, null());
            assert_ne!(ReleaseMutex(mutex), 0);
            assert_eq!(ReleaseMutex(mutex), 0, "it was let go of already");
            for handle in [semaphore, event, mutex] {
                assert_ne!(CloseHandle(handle), 0);
            }
        }
    }

    /// Calls `import` with `args` as the title's code does: what it returns, and the address the
    /// call comes back to, one for every call through here. `outer` lies where the caller of the
    /// title's semaphore wait has its own return address: 0x38 above the stack of the call.
    ///
    /// # Safety
    /// `import` is a function of the system's convention, and `args` are good for it.
    #[inline(never)]
    unsafe fn title_calls(import: *const (), args: [usize; 4], outer: usize) -> (u32, usize) {
        let (result, back): (usize, usize);
        // SAFETY: by contract; the stack stays aligned, and holds the callee's shadow space.
        unsafe {
            core::arch::asm!(
                "sub rsp, 0x40",
                "mov [rsp + 0x38], {outer}",
                "lea r12, [rip + 2f]",
                "call {import}",
                "2:",
                "add rsp, 0x40",
                outer = in(reg) outer,
                import = in(reg) import,
                in("rcx") args[0],
                in("rdx") args[1],
                in("r8") args[2],
                in("r9") args[3],
                out("r12") back,
                lateout("rax") result,
                clobber_abi("system"),
            );
        }
        (result as u32, back)
    }

    #[test]
    fn what_is_kept_says_where_how_many_and_what_ran_out() {
        const OUTER: usize = 0x248_24C7;
        // The events as `kept_while` has them, but for how long they took.
        let is = |what: What, a: usize, b: u64| (what as u64, a as u64, b);
        let here = SEMAPHORE_WAIT as u64;
        // SAFETY: handles owned by this test, and the imports' own arguments.
        unsafe {
            let semaphore = host::CreateSemaphoreW(null(), 0, 8, null()) as usize;
            let event = host::CreateEventW(null(), 0, 0, null()) as usize;
            let mutex = host::CreateMutexW(null(), 1, null()) as usize;
            let both = [semaphore, event];

            // The image is put where the calls come back to the title's semaphore wait.
            let (_, back) = title_calls(SetEvent as *const (), [event, 0, 0, 0], 0);
            IMAGE.set(back - SEMAPHORE_WAIT);
            let outer = IMAGE.get() + OUTER;
            let title = |import: *const (), args: [usize; 4], outer: usize| title_calls(import, args, outer).0;
            let kept = timeline::kept_while(|| {
                let one = WaitForSingleObject as *const ();
                assert_ne!(title(ReleaseSemaphore as *const (), [semaphore, 3, 0, 0], 0), 0);
                assert_eq!(title(one, [semaphore, 1_000, 0, 0], outer), WAIT_OBJECT_0);
                assert_eq!(title(one, [semaphore, 1_000, 0, 0], 0), WAIT_OBJECT_0);
                assert_eq!(title(WaitForSingleObjectEx as *const (), [semaphore, 1_000, 0, 0], outer), WAIT_OBJECT_0);
                // A look that finds nothing is no wait; one that ran out is, and says so.
                assert_eq!(title(one, [semaphore, 0, 0, 0], outer), WAIT_TIMEOUT);
                assert_eq!(title(one, [semaphore, 5, 0, 0], outer), WAIT_TIMEOUT);
                // (The event was set above, and is again.)
                let many = WaitForMultipleObjects as *const ();
                assert_ne!(title(SetEvent as *const (), [event, 0, 0, 0], 0), 0);
                assert_eq!(title(many, [2, both.as_ptr() as usize, 0, 1_000], 0), WAIT_OBJECT_0 + 1);
                assert_eq!(title(many, [2, both.as_ptr() as usize, 1, 5], 0), WAIT_TIMEOUT);
                assert_ne!(title(ReleaseMutex as *const (), [mutex, 0, 0, 0], 0), 0);
            });
            let told: Vec<_> = kept.iter().map(|&[what, a, b, _]| (what, a, b)).collect();
            let want = [
                is(What::Wake, semaphore, SEMAPHORE | 3 << 32 | here),
                is(What::Wait, semaphore, OUTER as u64),
                is(What::Wait, semaphore, here),
                is(What::Wait, semaphore, here),
                is(What::Wait, semaphore, TIMED_OUT | OUTER as u64),
                is(What::Wake, event, here),
                is(What::Wait, event, 0),
                is(What::Wait, event, TIMED_OUT),
                is(What::Wake, mutex, MUTEX | here),
            ];
            assert_eq!(told, want);
            // The one that ran out took its time; a wake takes none.
            assert!(kept[4][3] > 1_000_000 && kept[0][3] == 0, "{kept:?}");
            for handle in [semaphore, event, mutex] {
                assert_ne!(CloseHandle(handle as HANDLE), 0);
            }
        }
        IMAGE.set(0);
    }

    #[test]
    fn a_critical_section_is_kept_only_where_one_thread_waits_for_another() {
        let mut section = Box::new(Section([0; 64]));
        let at = &raw mut section.0 as usize;
        let section = move || at as *mut c_void;
        // Until a thread waits for it, or for too long.
        let one_waits = move || {
            let since = std::time::Instant::now();
            // SAFETY: made before anybody asks.
            while unsafe { waiting(section()) } != 1 && since.elapsed().as_secs() < 20 {
                std::thread::yield_now();
            }
        };
        // SAFETY: made here, gone when both threads are through with it.
        unsafe {
            InitializeCriticalSection(section());
            let enter = EnterCriticalSection as *const ();
            let (_, back) = title_calls(enter, [at, 0, 0, 0], 0);
            IMAGE.set(back - 0x1234);
            let kept = timeline::kept_while(|| {
                // It is this thread's: again, and out, with nobody there.
                title_calls(enter, [at, 0, 0, 0], 0);
                LeaveCriticalSection(section());
                let (inside, is_inside) = std::sync::mpsc::channel();
                let other = std::thread::spawn(move || {
                    EnterCriticalSection(section());
                    inside.send(()).unwrap();
                    one_waits();
                    LeaveCriticalSection(section());
                });
                one_waits();
                LeaveCriticalSection(section());
                is_inside.recv().unwrap();
                title_calls(enter, [at, 0, 0, 0], 0);
                LeaveCriticalSection(section());
                other.join().unwrap();
            });
            DeleteCriticalSection(section());
            let told: Vec<_> = kept.iter().map(|&[what, a, b, _]| (what, a, b)).collect();
            assert_eq!(told, [(What::Wake as u64, at as u64, MUTEX), (What::Wait as u64, at as u64, 0x1234)]);
        }
        IMAGE.set(0);
    }

    /// Room for a critical section (40 bytes).
    #[repr(align(16))]
    struct Section([u8; 64]);

    #[test]
    fn a_critical_section_keeps_threads_out_and_says_how_many_wait() {
        let mut section = Box::new(Section([0; 64]));
        let at = &raw mut section.0 as usize;
        let section = move || at as *mut c_void;
        let mut inside = 0u32;
        let count = &raw mut inside as usize;
        // SAFETY: made here, gone when every thread is through with it.
        unsafe {
            InitializeCriticalSection(section());
            assert_eq!(waiting(section()), 0);
            EnterCriticalSection(section());
            // Again, by the thread that is in it.
            EnterCriticalSection(section());
            assert_eq!(waiting(section()), 0);
            LeaveCriticalSection(section());
            let others: Vec<_> = (0..3)
                .map(|_| {
                    std::thread::spawn(move || {
                        for _ in 0..1_000 {
                            EnterCriticalSection(section());
                            let count = count as *mut u32;
                            count.write(count.read() + 1);
                            LeaveCriticalSection(section());
                        }
                    })
                })
                .collect();
            let since = std::time::Instant::now();
            while waiting(section()) < 3 && since.elapsed().as_secs() < 20 {
                std::thread::yield_now();
            }
            assert_eq!(waiting(section()), 3);
            assert_eq!((count as *const u32).read(), 0, "a thread came in");
            LeaveCriticalSection(section());
            for other in others {
                other.join().unwrap();
            }
            assert_eq!(waiting(section()), 0);
            DeleteCriticalSection(section());
        }
        assert_eq!(inside, 3_000);
    }

    #[test]
    fn each_name_is_the_titles_import() {
        let names: Vec<_> = exports().iter().map(|export| export.name).collect();
        assert_eq!(names.len(), 8);
        assert!(names.contains(&"EnterCriticalSection") && names.contains(&"WaitForSingleObject"));
        // (No switch is set in the tests: only the sleep stands in.)
        assert_eq!(super::super::module().exports.len(), 1);
    }
}
