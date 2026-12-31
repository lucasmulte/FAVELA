//! Where the title's script functions are, found by their own hashes: each one's code loads its hash, and lies in a function of the program's own table
//! (`.pdata`). A hash found in no function, or in more than one, or a function that does not begin as a script function does, is none: whoever needs it
//! is off. So nothing here depends on a place somebody wrote down.
//!
//! From the FAVELA engine's `larp-hle` `natives.rs` (GPL-3.0-or-later). Names and hashes are from the GTA VI NativeDB of ScriptHook VI
//! (<https://github.com/modpapi/scripthook-vi>, `nativedb/db/1794606036`), CC BY 4.0; only the entries below are taken, unchanged.
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::scripthook;

/// A script function: its name and its hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Native {
    name: &'static str,
    hash: u64,
}

const NATIVES: &[Native] = &[
    Native { name: "PAUSE_CLOCK", hash: 0x6D40_C881_B2E5_A6F3 },
    Native { name: "CANCEL_ALL_POLICE_REPORTS", hash: 0x898F_4E90_4B06_F050 },
    Native { name: "STOP_GAMEPLAY_CAM_SHAKING", hash: 0x6F04_9A06_1F21_BC2D },
    Native { name: "SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE", hash: 0x3B5B_B7C7_A8F1_CA0A },
    Native { name: "SET_RANDOM_TRAINS", hash: 0x817D_5675_EEA9_3911 },
    Native { name: "FORCE_LIGHTNING_FLASH", hash: 0xAEF0_5F7F_C962_4A4D },
    Native { name: "ADD_TO_CLOCK_TIME", hash: 0x88FE_2CC9_5483_DAE3 },
];

/// How a handler begins: `cmp dword [rcx+10h], 0` (its count of arguments).
const HANDLER_START: [u8; 4] = [0x83, 0x79, 0x10, 0x00];
/// How far into a handler that test may be (after its pushes).
const START_WITHIN: usize = 0x20;
/// `mov rcx, imm64`.
const MOV_RCX: [u8; 2] = [0x48, 0xB9];
/// How much of the code is read at a time.
const CHUNK: usize = 1 << 20;

/// Reads memory: false where it is not readable.
type Read<'a> = &'a dyn Fn(usize, &mut [u8]) -> bool;

fn number(read: Read, at: usize, n: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    read(at, &mut b[..n]).then(|| u64::from_le_bytes(b))
}

/// What of a PE image the search needs: its code (place and size, from
/// the image's base) and its table of functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    code: (usize, usize),
    pdata: (usize, usize),
}

fn layout(read: Read, base: usize) -> Option<Layout> {
    if number(read, base, 2)? != 0x5A4D {
        return None;
    }
    let pe = base + number(read, base + 0x3C, 4)? as usize;
    if number(read, pe, 4)? != 0x4550 {
        return None;
    }
    let sections = number(read, pe + 6, 2)? as usize;
    let optional = pe + 24;
    let optional_len = number(read, pe + 20, 2)? as usize;
    // PE32+ only, with an exception directory (the fourth).
    if number(read, optional, 2)? != 0x20B || number(read, optional + 108, 4)? < 4 {
        return None;
    }
    let pdata = (number(read, optional + 112 + 3 * 8, 4)? as usize, number(read, optional + 112 + 3 * 8 + 4, 4)? as usize);
    let mut code = None;
    for i in 0..sections.min(96) {
        let s = optional + optional_len + 40 * i;
        let mut name = [0u8; 8];
        if !read(s, &mut name) {
            return None;
        }
        if &name[..5] == b".text" {
            code = Some((number(read, s + 12, 4)? as usize, number(read, s + 8, 4)? as usize));
            break;
        }
    }
    let code = code?;
    (pdata.0 != 0 && pdata.1 >= 12 && code.1 != 0).then_some(Layout { code, pdata })
}

/// Every place in `code` (at `code_at` in the image) where `mov rcx, imm64`
/// loads one of `wanted`: the hash, and where (from the image's base).
fn loads(read: Read, base: usize, code: (usize, usize), wanted: &[u64]) -> Vec<(u64, usize)> {
    let mut found = Vec::new();
    let (start, len) = code;
    let mut buf = vec![0u8; CHUNK + 9];
    let mut at = 0;
    while at < len {
        let n = (len - at).min(CHUNK + 9);
        if read(base + start + at, &mut buf[..n]) {
            let b = &buf[..n];
            let mut i = 0;
            while i + 10 <= n {
                match b[i..n - 9].iter().position(|&x| x == MOV_RCX[0]) {
                    None => break,
                    Some(k) => i += k,
                }
                if b[i + 1] == MOV_RCX[1] {
                    let h = u64::from_le_bytes(std::array::from_fn(|k| b[i + 2 + k]));
                    if wanted.contains(&h) {
                        found.push((h, start + at + i));
                    }
                }
                i += 1;
            }
        }
        at += CHUNK;
    }
    found
}

/// The function that place `rva` lies in, by the image's table of functions
/// (a chained entry followed to its first): where it begins.
fn function_of(read: Read, base: usize, pdata: (usize, usize), rva: usize) -> Option<usize> {
    let entry = |i: usize| -> Option<(usize, usize, usize)> {
        let at = base + pdata.0 + 12 * i;
        Some((number(read, at, 4)? as usize, number(read, at + 4, 4)? as usize, number(read, at + 8, 4)? as usize))
    };
    let count = pdata.1 / 12;
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if entry(mid)?.0 <= rva {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let (mut begin, end, mut unwind) = entry(lo.checked_sub(1)?)?;
    if rva >= end {
        return None;
    }
    // UNW_FLAG_CHAININFO: the entry continues another; its first is the function.
    for _ in 0..8 {
        let flags = number(read, base + unwind, 1)? as u8 >> 3;
        if flags & 4 == 0 {
            break;
        }
        let codes = number(read, base + unwind + 2, 1)? as usize;
        let chained = base + unwind + 4 + 2 * ((codes + 1) & !1);
        begin = number(read, chained, 4)? as usize;
        unwind = number(read, chained + 8, 4)? as usize;
    }
    Some(begin)
}

/// Whether the function at `rva` begins as a handler does.
fn begins_as_handler(read: Read, base: usize, rva: usize) -> bool {
    let mut b = [0u8; START_WITHIN + 4];
    read(base + rva, &mut b) && b.windows(4).any(|w| w == HANDLER_START)
}

/// The handlers of `natives` in the image at `base`, by name, as places from
/// the base: only those found once, in a function that begins as a handler.
fn find(read: Read, base: usize, natives: &[Native]) -> HashMap<&'static str, usize> {
    let Some(l) = layout(read, base) else { return HashMap::new() };
    let wanted: Vec<u64> = natives.iter().map(|n| n.hash).collect();
    let mut functions: HashMap<u64, Vec<usize>> = HashMap::new();
    for (hash, at) in loads(read, base, l.code, &wanted) {
        let f = function_of(read, base, l.pdata, at);
        let list = functions.entry(hash).or_default();
        // (None counts as a function of its own: a load in no function is no handler.)
        let f = f.unwrap_or(usize::MAX);
        if !list.contains(&f) {
            list.push(f);
        }
    }
    natives
        .iter()
        .filter_map(|n| match functions.get(&n.hash).map(Vec::as_slice) {
            Some(&[f]) if f != usize::MAX && begins_as_handler(read, base, f) => Some((n.name, f)),
            _ => None,
        })
        .collect()
}

static FOUND: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();

/// Reads our own memory; false where it is not readable.
fn here(at: usize, into: &mut [u8]) -> bool {
    let mut got = 0usize;
    // SAFETY: a read of our own process into a slice of this length; a bad address only fails.
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            at as *const _,
            into.as_mut_ptr().cast(),
            into.len(),
            &mut got,
        )
    };
    ok != 0 && got == into.len()
}

/// Looks for all of them once, on a thread of its own: the whole of the code is read, and nobody waits for that.
pub(crate) fn procura() {
    let base = scripthook::base();
    if base == 0 || FOUND.get().is_some() {
        return;
    }
    let looks = std::thread::Builder::new().name("favela-nativas".into()).spawn(move || {
        let started = std::time::Instant::now();
        let found = find(&here, base, NATIVES);
        let missing: Vec<&str> = NATIVES.iter().filter(|n| !found.contains_key(n.name)).map(|n| n.name).collect();
        let ms = started.elapsed().as_millis() as u64;
        if missing.is_empty() {
            tracing::info!(functions = NATIVES.len(), ms, "world mods: their script functions are there");
        } else {
            tracing::warn!(ms, "world mods: these script functions are not in this copy, and what needs them stays off: {}", missing.join(", "));
        }
        let _ = FOUND.set(found);
    });
    if let Err(e) = looks {
        tracing::warn!("world mods: no thread to look for their script functions: {e}");
    }
}

/// Calls the script function `name`; `None`: it is not there (or not looked for yet).
///
/// Only on the title's script thread, in a turn after its update ([`scripthook::each_update`]).
pub(crate) fn chama(name: &str, args: &[u64]) -> Option<[u64; 4]> {
    let rva = *FOUND.get()?.get(name)?;
    let hash = NATIVES.iter().find(|n| n.name == name)?.hash;
    // SAFETY: found by its own hash in a function that begins as a script function; the caller is on the script thread.
    Some(unsafe { scripthook::call(scripthook::Native { rva, hash }, args) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small PE32+ image: a `.text` with three handlers and a function
    /// that is none, and its table of functions.
    struct Image {
        bytes: Vec<u8>,
    }

    const TEXT: usize = 0x1000;
    const PDATA: usize = 0x3000;
    const UNWIND: usize = 0x3800;

    fn put(b: &mut [u8], at: usize, v: &[u8]) {
        b[at..at + v.len()].copy_from_slice(v);
    }

    fn image(functions: &[(usize, usize, Vec<u8>)], chained: Option<(usize, usize, usize)>) -> Image {
        let mut b = vec![0xCCu8; 0x4000];
        put(&mut b, 0, b"MZ");
        put(&mut b, 0x3C, &0x80u32.to_le_bytes());
        put(&mut b, 0x80, b"PE\0\0");
        put(&mut b, 0x86, &1u16.to_le_bytes());
        put(&mut b, 0x80 + 20, &0xF0u16.to_le_bytes());
        let opt = 0x80 + 24;
        put(&mut b, opt, &0x20Bu16.to_le_bytes());
        put(&mut b, opt + 108, &16u32.to_le_bytes());
        let mut entries: Vec<(usize, usize, usize)> = functions.iter().map(|(at, len, _)| (*at, at + len, UNWIND)).collect();
        if let Some(c) = chained {
            entries.push(c);
        }
        entries.sort();
        put(&mut b, opt + 112 + 24, &(PDATA as u32).to_le_bytes());
        put(&mut b, opt + 112 + 28, &((entries.len() * 12) as u32).to_le_bytes());
        let s = opt + 0xF0;
        put(&mut b, s, b".text\0\0\0");
        put(&mut b, s + 8, &0x1000u32.to_le_bytes());
        put(&mut b, s + 12, &(TEXT as u32).to_le_bytes());
        for (at, _, code) in functions {
            put(&mut b, *at, code);
        }
        for (i, (begin, end, unwind)) in entries.iter().enumerate() {
            put(&mut b, PDATA + 12 * i, &(*begin as u32).to_le_bytes());
            put(&mut b, PDATA + 12 * i + 4, &(*end as u32).to_le_bytes());
            put(&mut b, PDATA + 12 * i + 8, &(*unwind as u32).to_le_bytes());
        }
        // A plain unwind record (version 1, no flags) and a chained one.
        put(&mut b, UNWIND, &[1, 0, 0, 0]);
        put(&mut b, UNWIND + 0x40, &[1 | (4 << 3), 0, 0, 0]);
        Image { bytes: b }
    }

    fn reader(img: &Image) -> impl Fn(usize, &mut [u8]) -> bool + '_ {
        move |at, into| {
            let at = at.wrapping_sub(BASE);
            match img.bytes.get(at..at + into.len()) {
                Some(src) => {
                    into.copy_from_slice(src);
                    true
                }
                None => false,
            }
        }
    }

    const BASE: usize = 0x7000_0000;

    fn handler_code(hash: u64) -> Vec<u8> {
        let mut c = vec![0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x79, 0x10, 0x00, 0x78, 0x10];
        c.extend_from_slice(&[0x90; 0x10]);
        c.extend_from_slice(&MOV_RCX);
        c.extend_from_slice(&hash.to_le_bytes());
        c.extend_from_slice(&[0xC3]);
        c
    }

    fn natives() -> [Native; 4] {
        [
            Native { name: "A", hash: 0x1111_2222_3333_4444 },
            Native { name: "B", hash: 0x5555_6666_7777_8888 },
            Native { name: "C", hash: 0x9999_AAAA_BBBB_CCCC },
            Native { name: "D", hash: 0xDDDD_EEEE_FFFF_0000 },
        ]
    }

    #[test]
    fn a_handler_is_found_by_its_hash_in_the_function_it_lies_in() {
        let n = natives();
        let mut not_handler = vec![0x90; 0x10];
        not_handler.extend_from_slice(&MOV_RCX);
        not_handler.extend_from_slice(&n[2].hash.to_le_bytes());
        let img = image(
            &[
                (0x1000, 0x40, handler_code(n[0].hash)),
                (0x1100, 0x40, handler_code(n[1].hash)),
                (0x1200, 0x40, not_handler),
                // D twice, in two functions: no handler.
                (0x1300, 0x40, handler_code(n[3].hash)),
                (0x1400, 0x40, handler_code(n[3].hash)),
            ],
            None,
        );
        let found = find(&reader(&img), BASE, &n);
        assert_eq!(found.get("A"), Some(&0x1000));
        assert_eq!(found.get("B"), Some(&0x1100));
        // C lies in a function that does not begin as a handler; D in two.
        assert_eq!(found.get("C"), None);
        assert_eq!(found.get("D"), None);
    }

    #[test]
    fn a_chained_entry_is_followed_to_its_function() {
        let n = natives();
        // The hash in a cold block of its own (0x1800..0x1840), whose entry chains to 0x1000.
        let mut cold = vec![0x90; 4];
        cold.extend_from_slice(&MOV_RCX);
        cold.extend_from_slice(&n[0].hash.to_le_bytes());
        let mut img = image(&[(0x1000, 0x40, handler_code(n[1].hash)), (0x1800, 0x40, cold)], None);
        // Make 0x1800's entry chained: its unwind record says so, and names 0x1000.
        let pd = PDATA + 12; // second entry (sorted: 0x1000, 0x1800)
        put(&mut img.bytes, pd + 8, &((UNWIND + 0x40) as u32).to_le_bytes());
        put(&mut img.bytes, UNWIND + 0x44, &0x1000u32.to_le_bytes());
        put(&mut img.bytes, UNWIND + 0x48, &0x1040u32.to_le_bytes());
        put(&mut img.bytes, UNWIND + 0x4C, &(UNWIND as u32).to_le_bytes());
        let found = find(&reader(&img), BASE, &n);
        assert_eq!(found.get("A"), Some(&0x1000));
    }

    #[test]
    fn what_is_no_pe_image_has_no_handlers() {
        let n = natives();
        let mut img = image(&[(0x1000, 0x40, handler_code(n[0].hash))], None);
        img.bytes[0] = b'X';
        assert!(find(&reader(&img), BASE, &n).is_empty());
        assert!(find(&|_, _| false, BASE, &n).is_empty());
    }

    #[test]
    fn every_function_is_in_the_list_once() {
        for (i, n) in NATIVES.iter().enumerate() {
            assert!(!NATIVES[..i].iter().any(|o| o.name == n.name || o.hash == n.hash), "{}", n.name);
        }
    }

    /// Against the game's program itself, which is only read: none of its code runs.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_has_what_the_worlds_mods_and_the_field_of_view_need() {
        let base = crate::engine::program_tests::lay_out().base;
        let found = find(&here, base, NATIVES);
        let missing: Vec<&str> = NATIVES.iter().filter(|n| !found.contains_key(n.name)).map(|n| n.name).collect();
        assert!(missing.is_empty(), "{missing:?}");
        super::super::mods_mundo::the_program_is_the_known_one(base);
        super::super::campo_visao::the_program_is_the_known_one(base);
    }
}
