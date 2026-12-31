//! FAVELA: what the online session's own package of the mod (sixm, protocol 11) needs from the native engine, on top of the adapter in `fmp.rs`.
//!
//! That client looks the game up as `larp-image-b99f876b74d4a77f.dll`, the name an emulator maps it under. Here the game is the process's own program,
//! so the client's guards against the game's faults and its order of locks would stay off, and it would walk all of memory for the game. Its one
//! import `GetModuleHandleA` answers that name with where the game is; every guard still goes only over the exact bytes it expects.
//!
//! While a menu or the chat of the client's is open, `capture_input` also tells the native engine, which reads keys, mouse and pads by itself.
//! Nothing here runs unless `mods/favela_online.rs` has named the client for this start. Licence: GPL-3.0-or-later.
use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::*};

/// The client of this session, in the folder the launcher installed it in.
const CLIENT: &str = "FAVELA_FMP_CLIENTE";
/// `extern "C" fn(bool)` of the native engine's, as a number: the client holds the input, or no longer.
const INPUT: &str = "FAVELA_FMP_ENTRADA";
/// Where the game is (the name newer hosts of the mod use too).
const TITLE: &str = "SIXM_TITLE_BASE";
const TITLE_NAME: &[u8] = b"larp-image-b99f876b74d4a77f.dll";
const READWRITE: u32 = 4;

type Capture = extern "C" fn(bool);
type ByName = unsafe extern "system" fn(*const c_char) -> *mut c_void;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> *mut c_void;
    fn VirtualProtect(at: *const c_void, len: usize, protect: u32, old: *mut u32) -> i32;
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static HOSTS: AtomicUsize = AtomicUsize::new(0);
static ENGINES: AtomicUsize = AtomicUsize::new(0);

/// The session's client, if this start has one.
pub fn client() -> Option<PathBuf> {
    std::env::var_os(CLIENT).map(PathBuf::from).filter(|path| path.is_absolute())
}

fn number(name: &str) -> usize {
    let text = std::env::var(name).unwrap_or_default();
    usize::from_str_radix(text.trim().trim_start_matches("0x"), 16).unwrap_or(0)
}

unsafe extern "system" fn by_name(name: *const c_char) -> *mut c_void {
    // SAFETY: the caller's own arguments.
    let there = unsafe { GetModuleHandleA(name) };
    // SAFETY: a name that is not null ends in a zero, by the function's contract.
    if there.is_null() && !name.is_null() && unsafe { CStr::from_ptr(name) }.to_bytes().eq_ignore_ascii_case(TITLE_NAME) {
        return BASE.load(Relaxed) as *mut c_void;
    }
    there
}

extern "C" fn capture(on: bool) {
    // SAFETY: both numbers are functions of this kind, or 0.
    let [host, engine] = [&HOSTS, &ENGINES].map(|of| unsafe { std::mem::transmute::<usize, Option<Capture>>(of.load(Acquire)) });
    host.into_iter().chain(engine).for_each(|tell| tell(on));
}

/// Makes the client at `module` ready for the native engine. `held` is the host's `capture_input`; the answer is the one to hand to the client,
/// and how many of its imports were turned.
///
/// # Safety
/// `module` is a library Windows has loaded and that stays; `held` is the host's function, which outlives it.
pub unsafe fn prepare(module: *mut c_void, held: usize) -> (usize, usize) {
    BASE.store(number(TITLE), Relaxed);
    // SAFETY: as the caller says.
    let turned = if BASE.load(Relaxed) == 0 { 0 } else { unsafe { turn(module as usize, b"GetModuleHandleA", by_name as ByName as usize) } };
    ENGINES.store(number(INPUT), Release);
    if ENGINES.load(Relaxed) == 0 || held == 0 {
        return (held, turned);
    }
    HOSTS.store(held, Release);
    (capture as Capture as usize, turned)
}

/// Puts `ours` into the import table of the image at `base`, wherever it has the function `name`. How often.
unsafe fn turn(base: usize, name: &[u8], ours: usize) -> usize {
    let mut turned = 0;
    // SAFETY: Windows has checked the headers and tables of a library it has loaded.
    unsafe {
        let word = |rva: usize| ((base + rva) as *const u32).read_unaligned() as usize;
        let head = word(0x3c);
        // (The directory of imports in the optional header of a 64-bit image.)
        let mut table = word(head + 24 + 120);
        if table == 0 {
            return 0;
        }
        while word(table + 12) != 0 {
            let (names, slots) = (word(table), word(table + 16));
            let mut i = 0;
            while names != 0 {
                let entry = ((base + names + 8 * i) as *const u64).read_unaligned();
                if entry == 0 {
                    break;
                }
                // (The top bit: by number, without a name.)
                if entry >> 63 == 0 && CStr::from_ptr((base + entry as usize + 2) as *const c_char).to_bytes() == name {
                    let slot = (base + slots + 8 * i) as *mut usize;
                    let mut old = 0;
                    if VirtualProtect(slot.cast(), 8, READWRITE, &mut old) != 0 {
                        slot.write(ours);
                        VirtualProtect(slot.cast(), 8, old, &mut old);
                        turned += 1;
                    }
                }
                i += 1;
            }
            table += 20;
        }
    }
    turned
}
