//! A thread asks a frame pool for room before the pools are set up (`+0x31f50` and `+0x3202c`, build 1.0.2.1).
//!
//! The pools the game takes each frame's memory from keep what they have left in a word each. The start
//! writes the words on one thread while others begin already: one that asks first reads 0, no pool at all,
//! and the game stops itself with `int3`: at `+0x31f50` for memory from a pool's top, at `+0x3202c` from its
//! bottom. The pool is there moments later, so the thread waits here for it and asks again. A pool that is
//! set up and full is left to the game, and after ten seconds without one so is this.
//!
//! On by default; `LARP_FRAME_POOL_WAIT=0` leaves it off (the caller reads the switch). Port of Darner's
//! `native/crates/darner-loader/src/frame_pools.rs` (trustno1-coder, commit 94172d25), GPL-3.0-or-later.
//!
//! FAVELA, read in the game's own code and changed here:
//! - Right before either `int3` the game takes a lock ([`LOCK`]) that it gives back behind it. A thread sent
//!   on from the `int3` kept it for good, and the next one to come there waited for it without an end. It is
//!   given back here, by the game's own function.
//! - The set-up (`+0xcc8570`) writes all the words first and then, pool by pool, where each lies; pool 0's
//!   place comes later still, with the first turn of a frame (`+0x26784a0`). A thread that went on with the
//!   word alone could get an address counted from 0, and an alignment worked out from what was not there yet.
//!   It waits for the pool's place too, and goes on ahead of those reads ([`AGAIN`]).
//! - The stop at the bottom's end, which the original leaves.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{EXCEPTION_BREAKPOINT, GetLastError, SetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

use crate::frame_batch_take::read;

const POOLS: u64 = 6;
/// Per pool: the word (u64), the address it begins at (u64), a bias (u32), how many buffers it has (u32) and
/// where they are (three u64 a pool). The set-up writes them in the order count, word, address, bias, buffers;
/// pool 0's count, bias (0) and buffer first of all, and its address at the first turn of a frame.
const WORDS: usize = 0x77a_e340;
const BASES: usize = 0x77a_e310;
const BIASES: usize = 0x77a_e2a0;
const COUNTS: usize = 0x77a_e280;
const BUFFERS: usize = 0x77a_e1d0;
/// The lock both stops are under.
const LOCK: usize = 0x77a_e4a8;

/// `lea rcx,[biases]; lea rsi,[bases]; mov rax,rbx; div r8`, then from [`AGAIN`] on `mov ebx,[rcx+r12*4];
/// add rbx,[rsi+r12*8]; lea rcx,[buffers]; mov rdi,rax; lea rax,[r12+r12*2]; sub rbx,[rcx+rax*8];
/// lea rax,[words]; mov r14,[rax+r12*8]; test bpl,bpl; je` to the bottom's way.
const ASKS: (usize, &[u8]) = (
    0x3_1eb2,
    &[
        0x48, 0x8d, 0x0d, 0xe7, 0xc3, 0x77, 0x07, 0x48, 0x8d, 0x35, 0x50, 0xc4, 0x77, 0x07, 0x48, 0x89, 0xd8, 0x49, 0xf7, 0xf0, 0x42, 0x8b,
        0x1c, 0xa1, 0x4a, 0x03, 0x1c, 0xe6, 0x48, 0x8d, 0x0d, 0xfb, 0xc2, 0x77, 0x07, 0x48, 0x89, 0xc7, 0x4b, 0x8d, 0x04, 0x64, 0x48, 0x2b,
        0x1c, 0xc1, 0x48, 0x8d, 0x05, 0x59, 0xc4, 0x77, 0x07, 0x4e, 0x8b, 0x34, 0xe0, 0x40, 0x84, 0xed, 0x0f, 0x84, 0xe1, 0x00, 0x00, 0x00,
    ],
);
/// Where an answered thread goes on: rcx and rsi name the two tables, rax is the alignment (which rdi has kept),
/// r12 the pool, bpl whether it asks from the top; all else is read and worked out anew from there.
const AGAIN: usize = 0x3_1ec6;
/// `mov rcx,rbp; call` the lock's take; `int3; mov rcx,rbp; call` its return. (rbp is the lock.)
const TOP: (usize, &[u8]) =
    (0x3_1f48, &[0x48, 0x89, 0xe9, 0xe8, 0xf0, 0x2b, 0xfd, 0xff, 0xcc, 0x48, 0x89, 0xe9, 0xe8, 0x57, 0xbb, 0xd6, 0x04]);
const TOP_STOP: usize = 0x3_1f50;
/// `lea rcx,[lock]; call; int3; lea rcx,[lock]; call`, the same.
const BOTTOM: (usize, &[u8]) = (
    0x3_2020,
    &[
        0x48, 0x8d, 0x0d, 0x81, 0xc4, 0x77, 0x07, 0xe8, 0x14, 0x2b, 0xfd, 0xff, 0xcc, 0x48, 0x8d, 0x0d, 0x74, 0xc4, 0x77, 0x07, 0xe8, 0x77,
        0xba, 0xd6, 0x04,
    ],
);
const BOTTOM_STOP: usize = 0x3_202c;
/// The lock's return, whole: `(lock)`, no result.
const UNLOCK: (usize, &[u8]) = (
    0x4d9_dab0,
    &[
        0x48, 0x8b, 0x01, 0xff, 0x49, 0x10, 0x75, 0x2a, 0x49, 0xb8, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x44, 0x8d, 0x48, 0xff,
        0x48, 0x89, 0xc2, 0x4d, 0x09, 0xc1, 0xf0, 0x4c, 0x0f, 0xb1, 0x09, 0x48, 0x39, 0xc2, 0x75, 0xec, 0xf7, 0xc2, 0xfe, 0xff, 0xff, 0xff,
        0x0f, 0x85, 0x6e, 0xc1, 0x27, 0xfb, 0xc3,
    ],
);
/// In the set-up: `lea rdx,[bases]; sub r13,r14; lea rcx,[rbx+r13]; mov [rdx+r8*8],rcx`, and
/// `lea rcx,[counts]; mov eax,[rcx+r8*4]; test rax,rax; je` past the pool's buffers.
const SETS_BASE: (usize, &[u8]) =
    (0xcc_8608, &[0x48, 0x8d, 0x15, 0x01, 0x5d, 0xae, 0x06, 0x4d, 0x29, 0xf5, 0x4a, 0x8d, 0x0c, 0x2b, 0x4a, 0x89, 0x0c, 0xc2]);
const SETS_BUFFERS: (usize, &[u8]) =
    (0xcc_8635, &[0x48, 0x8d, 0x0d, 0x44, 0x5c, 0xae, 0x06, 0x42, 0x8b, 0x04, 0x81, 0x48, 0x85, 0xc0, 0x74, 0x18]);

/// All that is compared before anything is answered.
const CODE: [(usize, &[u8]); 6] = [ASKS, TOP, BOTTOM, UNLOCK, SETS_BASE, SETS_BUFFERS];

const MOST: Duration = Duration::from_secs(10);
/// The log names so many.
const TOLD: u32 = 8;

static GUARDED_BASE: AtomicUsize = AtomicUsize::new(0);
static COUNT: AtomicU32 = AtomicU32::new(0);

/// Has it answered in the program mapped at `base`, if its code is the known one; whether it does. Call
/// before any of its code runs.
pub fn enable_frame_pool_wait(base: usize) -> bool {
    let on = known(base);
    GUARDED_BASE.store(if on { base } else { 0 }, Relaxed);
    on
}

fn known(base: usize) -> bool {
    base != 0 && CODE.iter().all(|&(rva, code)| holds(base, rva, code))
}

/// Whether the image's code at `rva` is `code`.
fn holds(base: usize, rva: usize, code: &[u8]) -> bool {
    let at = |i: usize| base.checked_add(rva + i);
    let (words, rest) = code.as_chunks::<8>();
    words.iter().enumerate().all(|(i, w)| at(8 * i).and_then(read) == Some(*w))
        && rest.iter().enumerate().all(|(i, b)| at(8 * words.len() + i).and_then(read) == Some([*b]))
}

/// Whether `pool` is set up: its word, its address and, where it has any, its first buffer. None where the
/// tables cannot be read.
fn set_up(base: usize, pool: usize) -> Option<bool> {
    let long = |rva: usize| Some(u64::from_le_bytes(read(base.checked_add(rva)?)?));
    let buffers = u32::from_le_bytes(read(base.checked_add(COUNTS + 4 * pool)?)?);
    // (The buffer first: it is written last.)
    let placed = long(BUFFERS + 24 * pool)? != 0 || buffers == 0;
    Some(placed && long(BASES + 8 * pool)? != 0 && long(WORDS + 8 * pool)? != 0)
}

/// For the exception handler: `true` if `ctx` now asks the pool again. `false` leaves everything as it was.
pub(crate) fn recover(fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let base = GUARDED_BASE.load(Relaxed);
    if base == 0 {
        return false;
    }
    // SAFETY: this thread's last error, which the game's code may ask for next.
    let last = unsafe { GetLastError() };
    let pool = ctx.R12;
    let waited = recover_for(base, fault, ctx, MOST, || std::thread::sleep(Duration::from_millis(1)));
    if waited.is_some() {
        // SAFETY: the game's function of this signature, compared just now; this thread took the lock right
        // before the `int3` and holds it.
        unsafe { std::mem::transmute::<usize, extern "system" fn(usize)>(base + UNLOCK.0)(base + LOCK) };
    }
    if let Some(waited) = waited {
        let times = COUNT.fetch_add(1, Relaxed) + 1;
        if times <= TOLD {
            tracing::warn!(
                target: "larp_gpu::host",
                "a frame pool ({pool}) was asked before it was set up; waited {:.1} ms for it ({times} times) (LARP_FRAME_POOL_WAIT)",
                waited.as_secs_f64() * 1e3
            );
        }
    }
    // SAFETY: as above.
    unsafe { SetLastError(last) };
    waited.is_some()
}

/// How long it waited. `ctx` is changed only for an answer; the lock is then the caller's to give back.
fn recover_for(base: usize, fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT, most: Duration, mut pause: impl FnMut()) -> Option<Duration> {
    // (Windows says the `int3` or the byte behind it.)
    let stop = |at: usize| {
        let rva = at.checked_sub(base)?;
        [TOP_STOP, BOTTOM_STOP].into_iter().find(|&stop| rva == stop || rva == stop + 1)
    };
    let stopped = stop(ctx.Rip as usize)?;
    if fault.ExceptionCode != EXCEPTION_BREAKPOINT
        || fault.ExceptionFlags != 0
        || stop(fault.ExceptionAddress as usize) != Some(stopped)
        // A word that was there is a pool with no room.
        || ctx.R14 != 0
        || ctx.R12 >= POOLS
        || !known(base)
    {
        return None;
    }
    let began = Instant::now();
    while !set_up(base, ctx.R12 as usize)? {
        if began.elapsed() >= most {
            return None;
        }
        pause();
    }
    ctx.Rcx = (base + BIASES) as u64;
    ctx.Rsi = (base + BASES) as u64;
    ctx.Rax = ctx.Rdi;
    ctx.Rbp = u64::from(stopped == TOP_STOP);
    ctx.Rip = (base + AGAIN) as u64;
    Some(began.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    const PAGE: usize = 0x1000;
    const FREE: u64 = 0xffff_ffff_0000_0000;

    /// The game's code at its places, in an image of which only the pages used are there. Never freed.
    struct Image(usize);

    impl Image {
        fn new() -> Image {
            // SAFETY: a fresh reservation at an address of the host's choice, and pages inside it.
            let base = unsafe {
                let base = VirtualAlloc(std::ptr::null(), LOCK + 2 * PAGE, MEM_RESERVE, PAGE_EXECUTE_READWRITE);
                assert!(!base.is_null());
                for rva in [0x3_1000, 0x3_2000, UNLOCK.0, SETS_BASE.0, WORDS] {
                    let page = base.wrapping_byte_add(rva & !(PAGE - 1));
                    assert_eq!(VirtualAlloc(page, PAGE, MEM_COMMIT, PAGE_EXECUTE_READWRITE), page);
                }
                base as usize
            };
            let image = Image(base);
            for (rva, code) in CODE {
                image.put(rva, code);
            }
            image
        }

        fn put(&self, rva: usize, bytes: &[u8]) {
            // SAFETY: a page of the image that is there; nothing runs or reads it meanwhile.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.0 + rva) as *mut u8, bytes.len()) };
        }

        fn long(&self, rva: usize, value: u64) {
            self.put(rva, &value.to_le_bytes());
        }

        fn sets_up(&self, pool: usize) {
            self.long(WORDS + 8 * pool, word(pool));
            self.long(BASES + 8 * pool, 0x10_0000 * (pool as u64 + 1));
            self.put(BIASES + 4 * pool, &0x340_u32.to_le_bytes());
            self.put(COUNTS + 4 * pool, &2_u32.to_le_bytes());
            self.long(BUFFERS + 24 * pool, 0x10_0000 * (pool as u64 + 1) - 0x80);
        }

        fn lock(&self) -> [u64; 3] {
            // SAFETY: as in `put`.
            unsafe { ((self.0 + LOCK) as *const [u64; 3]).read_unaligned() }
        }
    }

    fn word(pool: usize) -> u64 {
        0x0040_0000_0000_0000 + pool as u64
    }

    /// The `int3` at `stop`, as the game comes to it for `pool`.
    fn stopped(image: &Image, stop: usize, pool: u64) -> (CONTEXT, EXCEPTION_RECORD) {
        // SAFETY: plain data.
        let (mut ctx, mut fault): (CONTEXT, EXCEPTION_RECORD) = unsafe { std::mem::zeroed() };
        ctx.Rip = (image.0 + stop) as u64;
        ctx.R12 = pool;
        ctx.Rdi = 256;
        ctx.Rbp = if stop == TOP_STOP { (image.0 + LOCK) as u64 } else { 0 };
        fault.ExceptionCode = EXCEPTION_BREAKPOINT;
        fault.ExceptionAddress = ctx.Rip as *mut _;
        (ctx, fault)
    }

    #[test]
    fn the_games_code_leads_to_these_places() {
        // The operand of 4 bytes at `i` of a piece of code.
        let to = |(rva, code): (usize, &[u8]), i: usize| (rva + i + 4).wrapping_add_signed(i32::from_le_bytes(code[i..i + 4].try_into().unwrap()) as isize);
        assert_eq!([3, 10, 31, 49].map(|i| to(ASKS, i)), [BIASES, BASES, BUFFERS, WORDS]);
        assert_eq!(ASKS.0 + 20, AGAIN);
        assert_eq!((TOP.0 + 8, TOP.1[8], BOTTOM.0 + 12, BOTTOM.1[12]), (TOP_STOP, 0xcc, BOTTOM_STOP, 0xcc));
        // Both stops: the same take, the same return, the same lock.
        assert_eq!((to(TOP, 4), to(TOP, 13)), (to(BOTTOM, 8), UNLOCK.0));
        assert_eq!((to(BOTTOM, 3), to(BOTTOM, 16), to(BOTTOM, 21)), (LOCK, LOCK, UNLOCK.0));
        assert_eq!((to(SETS_BASE, 3), to(SETS_BUFFERS, 3)), (BASES, COUNTS));
    }

    /// The places against the game's image, where one is at hand: `LARP_TITLE_IMAGE` names its file.
    #[test]
    #[ignore = "needs the title's image (LARP_TITLE_IMAGE)"]
    fn every_place_is_in_the_titles_image() {
        let file = std::fs::read(std::env::var_os("LARP_TITLE_IMAGE").expect("LARP_TITLE_IMAGE")).unwrap();
        let long = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let half = |at: usize| usize::from(u16::from_le_bytes(file[at..at + 2].try_into().unwrap()));
        let pe = long(0x3c);
        let sections = pe + 24 + half(pe + 20);
        for (rva, code) in CODE {
            let at = (0..half(pe + 6))
                .map(|i| sections + 40 * i)
                .find_map(|s| rva.checked_sub(long(s + 12)).filter(|&off| off < long(s + 16)).map(|off| long(s + 20) + off))
                .unwrap();
            assert_eq!(&file[at..at + code.len()], code, "{rva:#x}");
        }
    }

    #[test]
    fn a_thread_waits_until_its_pool_is_wholly_there() {
        let image = Image::new();
        for stop in [TOP_STOP, BOTTOM_STOP] {
            image.put(COUNTS, &[0; WORDS + 8 * POOLS as usize - COUNTS]);
            image.put(BUFFERS, &[0; 24 * POOLS as usize]);
            let (mut ctx, fault) = stopped(&image, stop, 1);
            // Nobody sets it up: the crash report's.
            assert!(recover_for(image.0, &fault, &mut ctx, Duration::ZERO, || panic!("no wait here")).is_none());
            assert_eq!((ctx.Rip, ctx.Rax, ctx.Rsi), ((image.0 + stop) as u64, 0, 0));

            image.put(COUNTS + 4, &2_u32.to_le_bytes());
            let mut pauses = 0;
            let waited = recover_for(image.0, &fault, &mut ctx, MOST, || {
                pauses += 1;
                match pauses {
                    1 => image.sets_up(2), // another pool
                    2 => image.long(WORDS + 8, word(1)),
                    3 => image.long(BASES + 8, 0x20_0000),
                    _ => image.long(BUFFERS + 24, 0x1f_ff80),
                }
            });
            assert!(waited.is_some());
            assert_eq!(pauses, 4);
            assert_eq!((ctx.Rip, ctx.Rax, ctx.Rbp), ((image.0 + AGAIN) as u64, 256, u64::from(stop == TOP_STOP)));
            assert_eq!((ctx.Rcx, ctx.Rsi), ((image.0 + BIASES) as u64, (image.0 + BASES) as u64));
            // One that has no buffers does not wait for any.
            image.sets_up(3);
            image.put(COUNTS + 12, &[0; 4]);
            image.long(BUFFERS + 24 * 3, 0);
            let (mut ctx, fault) = stopped(&image, stop, 3);
            assert!(recover_for(image.0, &fault, &mut ctx, MOST, || panic!("it is there")).is_some());
        }
    }

    #[test]
    fn any_other_stop_is_left() {
        let image = Image::new();
        image.sets_up(1);
        let left = |change: fn(&mut CONTEXT, &mut EXCEPTION_RECORD)| {
            let (mut ctx, mut fault) = stopped(&image, TOP_STOP, 1);
            change(&mut ctx, &mut fault);
            let before = (ctx.Rip, ctx.Rax, ctx.Rsi, ctx.Rbp);
            assert!(recover_for(image.0, &fault, &mut ctx, MOST, || panic!("no wait here")).is_none());
            assert_eq!((ctx.Rip, ctx.Rax, ctx.Rsi, ctx.Rbp), before);
        };
        // A pool that was there and is full, a number there is no pool of, another exception there, another place.
        left(|c, _| c.R14 = word(1));
        left(|c, _| c.R12 = POOLS);
        left(|_, f| f.ExceptionFlags = 1);
        left(|_, f| f.ExceptionCode = windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION);
        left(|_, f| f.ExceptionAddress = f.ExceptionAddress.wrapping_byte_sub(1));
        left(|_, f| f.ExceptionAddress = f.ExceptionAddress.wrapping_byte_add(BOTTOM_STOP - TOP_STOP));
        left(|c, _| c.Rip += 2);
        // Another byte in any of what is compared.
        for (rva, code) in CODE {
            for i in [0, code.len() - 1] {
                image.put(rva + i, &[code[i] ^ 1]);
                assert!(!known(image.0), "{rva:#x} + {i}");
                image.put(rva + i, &code[i..=i]);
            }
        }
        assert!(known(image.0) && !known(0));
    }

    /// From the exception to the game's own instructions behind it: the lock is free again, and the pool's word
    /// and the distance of its buffer are read as they are now.
    #[test]
    fn an_answered_thread_leaves_the_lock_and_reads_the_pool_anew() {
        let image = Image::new();
        // Where the reads end, for each way: mov [r15], rbx; mov [r15+8], r14; mov qword [r15+10h], way;
        // mov [r15+18h], rdi; the pops; ret.
        for (rva, way) in [(ASKS.0 + ASKS.1.len(), 1), (0x3_1fd5, 2)] {
            image.put(rva, &[0x49, 0x89, 0x1f, 0x4d, 0x89, 0x77, 0x08, 0x49, 0xc7, 0x47, 0x10, way, 0, 0, 0, 0x49, 0x89, 0x7f, 0x18]);
            image.put(rva + 19, &[0x41, 0x5f, 0x41, 0x5e, 0x41, 0x5c, 0x5f, 0x5e, 0x5d, 0x5b, 0xc3]);
        }
        // `(registers)`: the pushes; mov r15, rcx; rax, rsi, rdi, r12, rbp and rcx from there; jmp.
        let enter = 0x3_1000;
        image.put(enter, &[0x53, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x56, 0x41, 0x57, 0x49, 0x89, 0xcf, 0x49, 0x8b, 0x07]);
        image.put(enter + 16, &[0x49, 0x8b, 0x77, 0x10, 0x49, 0x8b, 0x7f, 0x18, 0x4d, 0x8b, 0x67, 0x20, 0x49, 0x8b, 0x6f, 0x28]);
        image.put(enter + 32, &[0x49, 0x8b, 0x4f, 0x08, 0xe9]);
        image.put(enter + 37, &(AGAIN as i32 - (enter as i32 + 41)).to_le_bytes());
        // SAFETY: a function of this signature that keeps the registers a function keeps.
        let go_on: extern "system" fn(*mut u64) = unsafe { std::mem::transmute(image.0 + enter) };

        assert!(enable_frame_pool_wait(image.0));
        for (stop, way) in [(TOP_STOP, 1), (BOTTOM_STOP, 2)] {
            for behind in [0, 1] {
                image.sets_up(4);
                // The lock as this thread (7) took it once.
                for (i, word) in [7 << 32 | 1, 0, 1].into_iter().enumerate() {
                    image.long(LOCK + 8 * i, word);
                }
                let (mut ctx, mut fault) = stopped(&image, stop, 4);
                ctx.Rip += behind;
                fault.ExceptionAddress = ctx.Rip as *mut _;
                let mut info = windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS { ExceptionRecord: &mut fault, ContextRecord: &mut ctx };
                // SAFETY: both records live here.
                assert_eq!(unsafe { crate::crash::handler(&mut info) }, -1);
                assert_eq!(image.lock(), [FREE, 0, 0], "the lock is free, by its count too");
                assert_eq!(ctx.Rip, (image.0 + AGAIN) as u64);
                let mut registers = [ctx.Rax, ctx.Rcx, ctx.Rsi, ctx.Rdi, ctx.R12, ctx.Rbp];
                go_on(registers.as_mut_ptr());
                // The bias, and the pool's address less its first buffer's.
                assert_eq!(registers[..4], [0x340 + 0x80, word(4), way, 256]);
            }
        }
        image.put(TOP_STOP, &[0x90]);
        assert!(!enable_frame_pool_wait(image.0));
        let (mut ctx, fault) = stopped(&image, TOP_STOP, 4);
        assert!(!recover(&fault, &mut ctx));
    }
}
