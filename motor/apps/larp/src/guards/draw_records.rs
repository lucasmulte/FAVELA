//! The depot of draw records: a guard for the moment it is empty, and more room in it.
//!
//! Every set of textures a draw names has a record of 48 bytes. The title keeps them in one depot,
//! made at the start (+0xCC12B1): a free list whose head holds an index of 17 bits. A changed set
//! gives its record back and takes another; the one given back is free again only after a frame's
//! turn (+0x5244D50). With the list empty, the take (+0x4F3FAD0) looks once more under a lock and
//! then writes the record all the same, at null: an access violation writing 0x10 at +0x4F3FC13.
//!
//! `LARP_RECORD_GUARD` (on): in that case the set gets the title's record for "none" (made first of
//! all, never given back), the 48 bytes go to memory of the thread's own, and the set is marked as
//! changed again, so that it asks for a record at the title's next visit. Until then what it draws
//! lacks its textures.
//!
//! `LARP_RECORD_POOL` (40000; `0`: the title's number): the records the depot is made for. Read in
//! the title's instructions:
//! - The depot is the last thing the title puts in one memory region (+0xCC8170), which it reserves,
//!   backs with memory and gives to the card whole before that (+0x1E86440). Its size in bytes is one
//!   word (+0x77AE300), read by what makes the free list and by the two places that give the card its
//!   view of it (+0x472B40, +0x50CEDF0), all after the layout. Raised right after the layout and
//!   never past the region's end, all of them go by the new size, and no memory is added.
//! - The list of records given back in a frame has 40,000 places and no check (+0xB4480). A record is
//!   in it at most once, so a depot of 40,000 cannot overflow it; one of more could. The index's 17
//!   bits and the title's own check (0x5FFFFF bytes) allow 131,071.
//! - Records are taken in the same order whatever the size: up to the title's number of them in use at
//!   once, each set gets the very record it got before.
//!
//! The room and the stub are ported from skuza-oss/vodka 1.0 (`record_room.rs`, by sanleesam, PR
//! #3802; GPL-3.0-or-later), which Darner has too; every place was read again in the title. That the
//! set asks again, and the count of how full the depot gets ([`super::pool_watch`]), are ours.

use std::cell::UnsafeCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::{Image, other_code, worth_a_line};

pub const SWITCH: &str = "LARP_RECORD_GUARD";
pub const ROOM_SWITCH: &str = "LARP_RECORD_POOL";

/// The depot's descriptor (a pointer), as its makers and the take know it.
pub const POOL: usize = 0x8F2_37C8;
/// In it: a pointer to a byte per record (bit 0: in use, until it is back in the free list), and
/// the number of records (u32).
pub const FLAGS_AT: usize = 0;
pub const COUNT_AT: usize = 0x24;

const RECORD: usize = 48;
/// The places of a frame's list of records given back.
const MOST: usize = 40_000;

/// The layout's one call; right behind it nothing has read the size yet.
const LAID_OUT: (usize, [u8; 5]) = (0xCB_A720, [0xE8, 0x4B, 0xDA, 0x00, 0x00]);
/// The records' address (u64) and their size in bytes (u32); the region's address and size (u64).
const RECORDS: usize = 0x77A_E2F8;
const BYTES: usize = 0x77A_E300;
const REGION: usize = 0x77A_EB08;
const REGION_SIZE: usize = 0x77A_EB18;

/// The take's end, after the lock is let go: `mov [rsi], eax; mov rax, rdi`. rsi is the caller's
/// index, rdi the record or null.
const TAKEN: (usize, [u8; 5]) = (0x4F3_FC06, [0x89, 0x06, 0x48, 0x89, 0xF8]);
/// The index (u32) of the record for none.
const NONE: usize = 0x6BA_7C30;
/// The one call of a set's renewal (`gpupool_record48_rebuild_q(set) -> index`).
const RENEW: (usize, [u8; 5]) = (0x8_FC48, [0xE8, 0xF3, 0xF9, 0xEA, 0x04]);
/// In a set: its index (the low 22 bits), and in the top bit whether it is to be renewed.
const SET_AT: usize = 0x10;
const INDEX: u64 = 0x3F_FFFF;
const CHANGED: u64 = 1 << 63;

/// The code that says what the constants above say.
const NAMES: [(usize, &[u8]); 10] = [
    // The layout: mov [bytes], ebx; the check against the region (cmp rcx, [region size]);
    // mov [records], r15.
    (0xCC_83F5, &[0x89, 0x1D, 0x05, 0x5F, 0xAE, 0x06]),
    (0xCC_84F6, &[0x48, 0x3B, 0x0D, 0x1B, 0x66, 0xAE, 0x06]),
    (0xCC_83A8, &[0x4C, 0x8B, 0x3D, 0x59, 0x67, 0xAE, 0x06]),
    (0xCC_88AA, &[0x4C, 0x89, 0x3D, 0x47, 0x5A, 0xAE, 0x06]),
    // The size and the address as every reader gets them.
    (0x50C_EE40, &[0x8B, 0x05, 0xBA, 0xF4, 0x6D, 0x02, 0xC3]),
    (0x50C_EE50, &[0x48, 0x8B, 0x05, 0xA1, 0xF4, 0x6D, 0x02, 0xC3]),
    // The maker: the count into the descriptor, and the descriptor into its global.
    (0xCC_1354, &[0x44, 0x89, 0x76, 0x24]),
    (0xCC_1385, &[0x48, 0x89, 0x35, 0x3C, 0x24, 0x26, 0x08]),
    // The renewal's cmp eax, [none]; the turn's list, 0x27108 bytes for each of its two.
    (0x4F3_F669, &[0x3B, 0x05, 0xC1, 0x85, 0xC6, 0x01]),
    (0xB_449A, &[0x48, 0x69, 0xD2, 0x08, 0x71, 0x02, 0x00]),
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static ROOM: OnceLock<(usize, usize)> = OnceLock::new();

/// Whether the code is this build's, for both parts and the watch.
pub fn known(image: Image) -> Result<(), String> {
    match image.other(&NAMES) {
        Some(why) => Err(why),
        None if POOL + 8 > image.size => Err("the image ends before the depot".into()),
        None => Ok(()),
    }
}

/// `LARP_RECORD_POOL`'s records; none for the title's own number. The second is whether the value
/// was no number (then as unset).
fn asked(value: Option<&str>) -> (Option<usize>, bool) {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => (Some(MOST), false),
        Some(v) if ["off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w)) => (None, false),
        Some(v) => match v.parse::<usize>() {
            Ok(0) => (None, false),
            Ok(n) => (Some(n), false),
            Err(_) => (Some(MOST), true),
        },
    }
}

/// The records asked for, if any.
pub fn records() -> Option<usize> {
    let value = std::env::var(ROOM_SWITCH).ok();
    let (records, odd) = asked(value.as_deref());
    if odd {
        tracing::warn!(target: "larp_gpu::host", "title guard: {ROOM_SWITCH}={} is no number: read as {MOST}", value.unwrap_or_default());
    }
    records
}

/// The depot's bytes for `records`, by where the title laid it out and the region it lies in
/// (address, bytes): never past the region's end nor [`MOST`]; none where that is no more than the
/// title's, or where the extents are not what its code makes.
fn bytes(records: usize, depot: (usize, usize), region: (usize, usize)) -> Option<u32> {
    let end = region.0.checked_add(region.1)?;
    if region.0 == 0 || depot.0 < region.0 || depot.1 == 0 || depot.1 % RECORD != 0 || depot.0.checked_add(depot.1)? > end {
        return None;
    }
    let wanted = (records.min(MOST) * RECORD).min((end - depot.0) / RECORD * RECORD);
    u32::try_from(wanted).ok().filter(|_| wanted > depot.1)
}

/// Right after the layout, on its thread, before the depot is made.
fn laid_out(_: usize, _: usize) {
    let Some(&(base, records)) = ROOM.get() else { return };
    // SAFETY: globals of the image compared at the start, which this thread has just written and
    // reads next.
    unsafe {
        let long = |rva: usize| ((base + rva) as *const usize).read_volatile();
        let size = (base + BYTES) as *mut u32;
        let title = size.read_volatile() as usize;
        let region = (long(REGION), long(REGION_SIZE));
        let made = bytes(records, (long(RECORDS), title), region);
        if let Some(bytes) = made {
            size.write_volatile(bytes);
        }
        tracing::info!(
            target: "larp_gpu::host",
            title = title / RECORD,
            made = made.map_or(title, |b| b as usize) / RECORD,
            "title guard: places for draw records ({ROOM_SWITCH})"
        );
    }
}

/// # Safety
/// As [`super::install`].
pub unsafe fn room(image: Image, records: usize) -> Result<(), String> {
    known(image)?;
    if !image.holds(LAID_OUT.0, &LAID_OUT.1) {
        return Err(other_code(LAID_OUT.0));
    }
    ROOM.set((image.base, records)).map_err(|_| "asked for twice".to_string())?;
    // SAFETY: a direct call of the mapped image, compared just now, of a function that returns.
    unsafe { larp_loader::call_after(image.base + LAID_OUT.0, &LAID_OUT.1, laid_out, 0) }.map_err(|e| e.to_string())
}

/// Where a record goes that has no place. The take has let its lock go by then, so each thread
/// needs one of its own; nothing reads it.
#[repr(align(64))]
struct Aside(UnsafeCell<[u8; 64]>);

thread_local! {
    static ASIDE: Aside = const { Aside(UnsafeCell::new([0; 64])) };
}

extern "system" fn empty() -> *mut u8 {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
    if worth_a_line(times) {
        tracing::warn!(target: "larp_gpu::host", times, "title guard: the depot of draw records is empty: a set goes without its textures until it is visited again ({SWITCH})");
    }
    ASIDE.with(|a| a.0.get().cast())
}

/// What [`TAKEN`] did, after a null record is made [`empty`]'s and its index the one at `none`.
fn taken_code(empty: usize, none: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x85, 0xFF, 0x75, 0]; // test rdi, rdi; jnz to the title's two
    code.extend([0x48, 0x83, 0xEC, 0x28, 0x48, 0xB8]); // sub rsp, 28h; mov rax, empty
    code.extend((empty as u64).to_le_bytes());
    code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28]); // call rax; add rsp, 28h
    code.extend([0x48, 0x89, 0xC7, 0x48, 0xB9]); // mov rdi, rax; mov rcx, none
    code.extend((none as u64).to_le_bytes());
    code.extend([0x8B, 0x01]); // mov eax, [rcx]
    code[4] = (code.len() - 5) as u8;
    code.extend(TAKEN.1);
    code.push(0xC3);
    code
}

/// `set` was renewed (it was marked `before`) and has the index `after`: whether it got none and is
/// to ask again.
fn refused(before: u64, after: u64, none: u32) -> bool {
    before & CHANGED != 0 && after & INDEX == u64::from(none) & INDEX
}

extern "system" fn renewed(set: usize) -> u64 {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the function the call named, by its place in the image compared at the start.
    let title: extern "system" fn(usize) -> u64 =
        unsafe { std::mem::transmute(base.wrapping_add_signed(target(&RENEW) as isize)) };
    // SAFETY: the set the title passed, alive for this call; the word is 8-aligned (the title reads
    // and writes it whole), and others may mark it meanwhile.
    let word = unsafe { AtomicU64::from_ptr((set + SET_AT) as *mut u64) };
    let before = word.load(Ordering::Relaxed);
    let index = title(set);
    if before & CHANGED != 0 {
        // SAFETY: the title's global, written before the first set was made.
        let none = unsafe { ((base + NONE) as *const u32).read_volatile() };
        if refused(before, index, none) {
            word.fetch_or(CHANGED, Ordering::Relaxed);
        }
    }
    index
}

/// Where a direct call of the image goes.
const fn target(call: &(usize, [u8; 5])) -> i64 {
    let (rva, c) = call;
    *rva as i64 + 5 + i32::from_le_bytes([c[1], c[2], c[3], c[4]]) as i64
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    known(image)?;
    if let Some(why) = image.other(&[(TAKEN.0, &TAKEN.1), (RENEW.0, &RENEW.1)]) {
        return Err(why);
    }
    BASE.store(image.base, Ordering::Release);
    let code = taken_code(empty as *const () as usize, image.base + NONE);
    // SAFETY: two whole instructions, compared above, entered at the first only. The code does the
    // same and keeps rsi; what follows sets ymm0 and reads rdi and rsi alone, returning rax. The stack is
    // aligned there (four pushes and 28h under the return address).
    unsafe { larp_loader::call_stub(image.base + TAKEN.0, &TAKEN.1, &code) }.map_err(|e| e.to_string())?;
    // SAFETY: a direct call compared above; the hook has its signature and lives as long as the process.
    unsafe { larp_loader::call_site(image.base + RENEW.0, &RENEW.1, renewed as *const () as usize) }
        .map_err(|e| format!("a set without a record does not ask again: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::testing::Part;
    use super::*;

    // As the title lays them out: the region, and 20,000 records in it.
    const REGION: (usize, usize) = (0x4EBD_0000, 49_283_072);
    const DEPOT: (usize, usize) = (0x50FD_0000, 20_000 * RECORD);

    #[test]
    fn the_code_names_the_places() {
        let to = |i: usize| {
            let (at, code) = NAMES[i];
            let (d, end) = match code.last() {
                Some(0xC3) => (code.len() - 5, code.len() - 1),
                _ => (code.len() - 4, code.len()),
            };
            (at + end).wrapping_add_signed(i32::from_le_bytes(code[d..d + 4].try_into().unwrap()) as isize)
        };
        assert_eq!([to(0), to(1), to(2), to(3)], [BYTES, super::REGION_SIZE, super::REGION, RECORDS]);
        assert_eq!([to(4), to(5), to(7), to(8)], [BYTES, RECORDS, POOL, NONE]);
        // The list's two counts (8 bytes) and its places.
        assert_eq!(u32::from_le_bytes(NAMES[9].1[3..].try_into().unwrap()) as usize, 8 + 4 * MOST);
        assert_eq!((target(&LAID_OUT), target(&RENEW)), (0xCC_8170, 0x4F3_F640));
    }

    #[test]
    fn the_depot_grows_into_the_rest_of_its_region_only() {
        let of = |n| bytes(n, DEPOT, REGION).map(|b| b as usize / RECORD);
        assert_eq!((of(MOST), of(25_000)), (Some(40_000), Some(25_000)));
        // Not past the list of those given back, whatever is asked.
        assert_eq!((of(40_001), of(usize::MAX)), (Some(40_000), Some(40_000)));
        // Never fewer than the title's.
        assert_eq!((of(20_000), of(1), of(0)), (None, None, None));
        let ends = |room: usize| (REGION.0, DEPOT.0 - REGION.0 + room);
        assert_eq!(bytes(MOST, DEPOT, ends(30_000 * RECORD + 47)), Some(30_000 * RECORD as u32));
        assert_eq!(bytes(MOST, DEPOT, ends(DEPOT.1)), None);
    }

    #[test]
    fn extents_that_are_none_of_the_titles_are_left() {
        for depot in [(0, 0), (DEPOT.0, 0), (DEPOT.0, 100), (REGION.0 - 48, DEPOT.1), (REGION.0 + REGION.1, 48), (usize::MAX - 8, 48)] {
            assert_eq!(bytes(MOST, depot, REGION), None, "{depot:x?}");
        }
        assert_eq!((bytes(MOST, DEPOT, (0, 0)), bytes(MOST, DEPOT, (usize::MAX - 5, 10))), (None, None));
    }

    #[test]
    fn the_key_is_a_number_or_off() {
        for v in [None, Some(""), Some(" ")] {
            assert_eq!(asked(v), (Some(MOST), false));
        }
        for v in ["0", " 0 ", "off", "No"] {
            assert_eq!(asked(Some(v)), (None, false), "{v}");
        }
        assert_eq!((asked(Some(" 30000 ")), asked(Some("many"))), ((Some(30_000), false), (Some(MOST), true)));
    }

    /// The take's end with the guard in it, as a function `(index out, record or null, index) ->
    /// record`, and the image it is in.
    fn end_of_a_take(none: u32) -> (Part, extern "system" fn(&mut u32, *mut u8, u32) -> *mut u8) {
        let part = Part::new(TAKEN.0 - 0x100, 0x200);
        part.put(TAKEN.0, &TAKEN.1);
        // For the title's writes at the record: vxorps ymm0; vmovups [rdi], ymm0. Then the end:
        // add rsp, 28h; pop rdi; pop rsi; vzeroupper; ret.
        part.put(TAKEN.0 + 5, &[0xC5, 0xFC, 0x57, 0xC0, 0xC5, 0xFC, 0x11, 0x07, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC5, 0xF8, 0x77, 0xC3]);
        // push rsi; push rdi; sub rsp, 28h; mov rsi, rcx; mov rdi, rdx; mov eax, r8d; jmp
        part.put(TAKEN.0 - 0x100, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC0]);
        part.jump(TAKEN.0 - 0x100 + 15, TAKEN.0);
        let none: &'static u32 = Box::leak(Box::new(none));
        let code = taken_code(empty as *const () as usize, std::ptr::from_ref(none) as usize);
        // SAFETY: nothing runs the part yet; then a function of this signature.
        let run = unsafe {
            larp_loader::call_stub(part.at(TAKEN.0), &TAKEN.1, &code).unwrap();
            std::mem::transmute::<usize, extern "system" fn(&mut u32, *mut u8, u32) -> *mut u8>(part.at(TAKEN.0 - 0x100))
        };
        (part, run)
    }

    #[test]
    fn an_empty_depot_gives_the_record_for_none_and_memory_of_the_threads_own() {
        let (_part, run) = end_of_a_take(77);
        let (mut index, mut record) = (0, [1u8; 48]);
        assert_eq!(run(&mut index, record.as_mut_ptr(), 5), record.as_mut_ptr());
        assert_eq!((index, record[0]), (5, 0), "a record there is goes as it went");
        let aside = run(&mut index, std::ptr::null_mut(), 0xDEAD);
        assert_eq!((index, aside), (77, ASIDE.with(|a| a.0.get().cast())));
        assert_eq!(aside as usize % 64, 0);
        // Threads at the same moment: none shares another's.
        let together = std::sync::Barrier::new(6);
        let places: std::collections::HashSet<usize> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..6)
                .map(|_| {
                    s.spawn(|| {
                        let at = run(&mut 0, std::ptr::null_mut(), 0) as usize;
                        together.wait();
                        at
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(places.len(), 6);
    }

    #[test]
    fn only_a_set_that_asked_and_got_none_asks_again() {
        assert!(refused(CHANGED | 7, 77, 77) && refused(CHANGED | 77, 77, 77));
        // One that got its record, and one that asked for none (its textures never change).
        assert!(!refused(CHANGED | 7, 8, 77) && !refused(77, 77, 77));
    }
}
