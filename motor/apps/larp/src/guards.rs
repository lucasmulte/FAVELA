//! Guards against stops and freezes of the title's own in crowded scenes (build 1.0.2.1).
//!
//! Each guard is a place where the title's code goes wrong once a scene holds more than its
//! authors made room for: a search with no end, a pool that hands out what is not free, an
//! `int3` where it could have gone on. Each has a switch of its own and compares the title's
//! bytes before it writes; where they differ it writes nothing. The log has one line for each:
//! on, off, or not installed and why.
//!
//! Most of the places were found by PengVIn (GPL-3.0-or-later, 0.3.3 at 868b0c82), some of them
//! from larp-more-better (GPL-3.0); every one was read again in the title's own instructions, and
//! what is ported says so where it stands (CREDITOS.md). The depot of draw records is VODKA's.

mod async_jobs;
mod audio_effects;
mod draw_records;
mod entity_lookup;
mod event_slots;
mod job_wake;
mod light_cache;
mod many_doors;
mod map_types;
mod more_pools;
mod named_room;
#[cfg(test)]
mod places;
mod pool_watch;
mod ray_room;
mod return_lists;
mod script_end;
mod shared_pages;
mod short_stops;
mod spins;
mod stale_job;
mod title_stops;
mod visible_list;

use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) use pool_watch::frame_ends;

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// The lookup of a pool's size by its name.
const POOL_SIZE: usize = 0x50C_EF40;
static LOOKUP: AtomicUsize = AtomicUsize::new(0);

/// The title's image where it is mapped.
#[derive(Clone, Copy)]
struct Image {
    base: usize,
    size: usize,
}

impl Image {
    /// The image's bytes `[rva, rva + len)`, none past its end.
    fn bytes(&self, rva: usize, len: usize) -> Option<&'static [u8]> {
        // SAFETY: inside the image, mapped for as long as the process runs ([`install`]'s
        // contract); nothing writes code but the guards, on this one thread.
        (rva.checked_add(len)? <= self.size).then(|| unsafe { std::slice::from_raw_parts((self.base + rva) as *const u8, len) })
    }

    /// Whether the code at `rva` is `expected`.
    fn holds(&self, rva: usize, expected: &[u8]) -> bool {
        self.bytes(rva, expected.len()) == Some(expected)
    }

    /// Whether the `len` bytes at `rva` are the ones whose [`fnv`] is `expected`.
    fn hashes_to(&self, rva: usize, len: usize, expected: u64) -> bool {
        self.bytes(rva, len).is_some_and(|b| fnv(b) == expected)
    }

    /// Where the instructions differ, none if all are as expected.
    fn other(&self, sites: &[(usize, &[u8])]) -> Option<String> {
        sites.iter().find(|&&(rva, bytes)| !self.holds(rva, bytes)).map(|(rva, _)| other_code(*rva))
    }

    /// Makes the call at `rva` (`old`), a lookup of a pool's size, call `hook` instead.
    ///
    /// # Safety
    /// `hook` has the lookup's signature; no thread runs the title's code yet.
    unsafe fn size_lookup(&self, rva: usize, old: &[u8; 5], hook: Lookup) -> Result<(), String> {
        if !self.holds(rva, old) {
            return Err(other_code(rva));
        }
        LOOKUP.store(self.base + POOL_SIZE, Ordering::Release);
        // SAFETY: a direct call of the mapped image, compared just now; the rest by contract.
        unsafe { larp_loader::call_site(self.base + rva, old, hook as usize) }.map_err(|e| e.to_string())
    }

    /// Writes each place's new code over its old, all of them or none: nothing where one differs,
    /// and what was written is taken back where one cannot be.
    ///
    /// # Safety
    /// Whole instructions for whole instructions that may stand there together; no thread runs the
    /// title's code yet.
    unsafe fn patch_all(&self, sites: &[Site]) -> Result<(), String> {
        if let Some(&(rva, ..)) = sites.iter().find(|(rva, old, _)| !self.holds(*rva, old)) {
            return Err(other_code(rva));
        }
        for (done, (rva, old, new)) in sites.iter().enumerate() {
            // SAFETY: code of the mapped image, compared just now; the rest by contract.
            if let Err(e) = unsafe { larp_loader::patch(self.base + rva, old, new) } {
                for (rva, old, new) in &sites[..done] {
                    // SAFETY: the same places, back to what they were.
                    let _ = unsafe { larp_loader::patch(self.base + rva, new, old) };
                }
                return Err(e.to_string());
            }
        }
        Ok(())
    }
}

/// A place's code as it is and as it is to be: `(rva, old, new)`, of one length.
type Site<'a> = (usize, &'a [u8], &'a [u8]);

fn other_code(rva: usize) -> String {
    format!("the code at +{rva:#x} is not this build's")
}

/// `(table, buckets, name, default) -> size`.
type Lookup = extern "system" fn(usize, u32, u32, u32) -> u32;

/// The pool's size as the title looks it up.
fn title_size(table: usize, buckets: u32, name: u32, default: u32) -> u32 {
    // SAFETY: stored before any call was aimed at a hook, the title's function of this signature.
    let lookup: Lookup = unsafe { std::mem::transmute(LOOKUP.load(Ordering::Acquire)) };
    lookup(table, buckets, name, default)
}

/// FNV-1a, for code too long to be written down here.
const fn fnv(bytes: &[u8]) -> u64 {
    let (mut hash, mut i) = (0xCBF2_9CE4_8422_2325_u64, 0);
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x100_0000_01B3);
        i += 1;
    }
    hash
}

/// The guard's one line. `on` places it.
fn guard(what: &str, switch: &str, default: bool, on: impl FnOnce() -> Result<(), String>) {
    if !larp_core::switch::asked(switch).unwrap_or(default) {
        // (One that is off unless asked for says nothing.)
        if default {
            tracing::info!(target: "larp_gpu::host", "title guard: {what}: off ({switch}=0)");
        }
        return;
    }
    said(what, switch, on());
}

fn said(what: &str, switch: &str, placed: Result<(), impl Display>) {
    match placed {
        Ok(()) => tracing::info!(target: "larp_gpu::host", "title guard: {what}: on ({switch})"),
        Err(why) => tracing::warn!(target: "larp_gpu::host", "title guard: {what}: not installed: {why} ({switch})"),
    }
}

/// Whether the `n`th time of something is worth a line: the first, and each power of two.
fn worth_a_line(n: u64) -> bool {
    n.is_power_of_two()
}

/// Places the guards.
///
/// # Safety
/// The image of `hash` is mapped at `base` for `size` bytes, for as long as the process runs, and
/// none of its code has run.
pub unsafe fn install(hash: &str, base: usize, size: usize) {
    if !hash.eq_ignore_ascii_case(BUILD) {
        tracing::warn!(target: "larp_gpu::host", "title guards: not for this title image: none installed");
        return;
    }
    let image = Image { base, size };
    // SAFETY: this function's contract, for each.
    unsafe {
        guard("the entity search that never ends", entity_lookup::SWITCH, true, || entity_lookup::install(image));
        guard("the wait events past the 32nd", event_slots::SWITCH, true, || event_slots::install(image));
        guard("more room for asynchronous jobs", async_jobs::SWITCH, true, || async_jobs::more(image));
        guard("spare places for asynchronous jobs", async_jobs::SPARE_SWITCH, true, || async_jobs::spare(image));
        guard("the empty depot of draw records", draw_records::SWITCH, true, || draw_records::install(image));
        // (A number, not a switch word: `0` is the title's.)
        if let Some(records) = draw_records::records() {
            said("more room for draw records", draw_records::ROOM_SWITCH, draw_records::room(image, records));
        } else {
            tracing::info!(target: "larp_gpu::host", "title guard: more room for draw records: off ({}=0)", draw_records::ROOM_SWITCH);
        }
        guard("the most used of the title's pools (read only)", pool_watch::SWITCH, true, || pool_watch::install(image));
        guard("more room for things by name", named_room::SWITCH, true, || named_room::install(image));
        guard("more room for the world's objects", named_room::OBJECTS_SWITCH, false, || named_room::world(image));
        // (After the depot of draw records and the watch, which compare one of its places.)
        guard("more room for what a frame gives back", return_lists::SWITCH, true, || return_lists::install(image));
        guard("more than 256 doors in one area", many_doors::SWITCH, true, || many_doors::install(image));
        guard("the queue of uploads that became empty", short_stops::UPLOADS_SWITCH, true, || short_stops::uploads(image));
        guard("the request with nothing in it", short_stops::REQUEST_SWITCH, true, || short_stops::request(image));
        guard("the full depot of world elements", short_stops::ELEMENTS_SWITCH, true, || short_stops::elements(image));
        guard("the ray tracing's room for what moves", ray_room::SWITCH, true, || ray_room::install(image));
        guard("which pictures share memory, found out quickly", shared_pages::SWITCH, false, || shared_pages::install(image));
        guard("the job whose object is gone", stale_job::SWITCH, true, || stale_job::install(image));
        guard("a worker marked asleep before it looks", job_wake::SWITCH, false, || job_wake::install(image));
        guard("the light cache cleared after a change of the settings", light_cache::SWITCH, true, || light_cache::install(image));
        guard("the scripts' objects collected as a session ends", script_end::SWITCH, true, || script_end::install(image));
        guard("the list of what a frame sees", visible_list::SWITCH, true, || visible_list::install(image));
        guard("the break on a slow loading", title_stops::LOADING_SWITCH, true, || title_stops::loading(image));
        guard("the set of 27 names", title_stops::NAMES_SWITCH, true, || title_stops::names(image));
        guard("map types counted against their pool", map_types::SWITCH, false, || map_types::install(image));
        guard("more room for interiors", map_types::INTERIORS_SWITCH, false, || map_types::interiors(image));
        guard("the mixer's effect that is gone", audio_effects::SWITCH, true, || audio_effects::install(image));
        spins::install(image);
    }
}

#[cfg(test)]
mod testing {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    /// Part of an image that may be written and run: `[first, first + len)`, traps but for what is
    /// put there. Never freed.
    pub struct Part {
        at: usize,
        first: usize,
        len: usize,
    }

    impl Part {
        pub fn new(first: usize, len: usize) -> Self {
            // SAFETY: a fresh allocation at an address of the host's choice, filled within its size.
            let at = unsafe {
                let at = VirtualAlloc(std::ptr::null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
                assert!(!at.is_null());
                at.cast::<u8>().write_bytes(0xCC, len);
                at as usize
            };
            Self { at, first, len }
        }

        /// Where `rva` is.
        pub fn at(&self, rva: usize) -> usize {
            assert!((self.first..self.first + self.len).contains(&rva));
            self.at + (rva - self.first)
        }

        pub fn put(&self, rva: usize, bytes: &[u8]) {
            assert!(rva >= self.first && rva + bytes.len() <= self.first + self.len);
            // SAFETY: inside the allocation; nothing runs it while a test writes.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.at(rva) as *mut u8, bytes.len()) };
        }

        /// `E9` at `rva` to `to`, both in the part.
        pub fn jump(&self, rva: usize, to: usize) {
            let mut code = [0xE9; 5];
            code[1..].copy_from_slice(&(to as i32 - (rva as i32 + 5)).to_le_bytes());
            self.put(rva, &code);
        }

        /// The image it is part of.
        pub fn image(&self) -> super::Image {
            super::Image { base: self.at.wrapping_sub(self.first), size: self.first + self.len }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_fnv_1a() {
        assert_eq!(fnv(b""), 0xCBF2_9CE4_8422_2325);
        assert_eq!(fnv(b"a"), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(fnv(b"foobar"), 0x8594_4171_F739_67E8);
    }

    #[test]
    fn code_past_the_images_end_is_no_code_of_it() {
        let part = testing::Part::new(0x1000, 0x1000);
        part.put(0x1FFC, &[1, 2, 3, 4]);
        let image = part.image();
        assert!(image.holds(0x1FFC, &[1, 2, 3, 4]) && !image.holds(0x1FFC, &[1, 2, 3, 5]));
        assert!(!image.holds(0x1FFD, &[2, 3, 4, 5]) && !image.holds(usize::MAX, &[0]));
        assert_eq!(image.other(&[(0x1FFC, &[1, 2]), (0x1FFE, &[3, 4])]), None);
        assert!(image.other(&[(0x1FFC, &[1, 2]), (0x1FFE, &[3, 5])]).unwrap().contains("+0x1ffe"));
    }

    #[test]
    fn places_that_go_together_are_all_written_or_none() {
        let part = testing::Part::new(0x1000, 0x1000);
        part.put(0x1100, &[1, 2, 3, 4]);
        let image = part.image();
        // SAFETY: bytes nothing runs.
        unsafe {
            assert!(image.patch_all(&[(0x1100, &[1, 2], &[7, 8]), (0x1102, &[3, 9], &[7, 8])]).unwrap_err().contains("+0x1102"));
            assert!(image.holds(0x1100, &[1, 2, 3, 4]));
            // (A new code of another length is refused, after the first was written.)
            assert!(image.patch_all(&[(0x1100, &[1, 2], &[7, 8]), (0x1102, &[3, 4], &[7])]).is_err());
            assert!(image.holds(0x1100, &[1, 2, 3, 4]));
            assert_eq!(image.patch_all(&[(0x1100, &[1, 2], &[7, 8]), (0x1102, &[3, 4], &[5, 6])]), Ok(()));
        }
        assert!(image.holds(0x1100, &[7, 8, 5, 6]));
    }

    /// The places against the title's image, where one is at hand: `LARP_TITLE_IMAGE` names it as
    /// it is mapped or as its file (`cargo test -- --ignored`).
    #[test]
    #[ignore = "needs the title's image (LARP_TITLE_IMAGE)"]
    fn every_place_is_in_the_titles_image() {
        let file = std::fs::read(std::env::var_os("LARP_TITLE_IMAGE").expect("LARP_TITLE_IMAGE")).unwrap();
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let half = |at: usize| usize::from(u16::from_le_bytes(file[at..at + 2].try_into().unwrap()));
        let pe = word(0x3C);
        // Only the code is needed; it is written and run nowhere but in this copy.
        let sections = pe + 24 + half(pe + 20);
        let mut image = vec![0u8; word(pe + 80)];
        for s in (0..half(pe + 6)).map(|i| sections + 40 * i) {
            let (len, rva, raw) = (word(s + 16).min(word(s + 8)), word(s + 12), word(s + 20));
            image[rva..rva + len].copy_from_slice(&file[raw..raw + len]);
        }
        let (as_it_was, size) = (image.clone(), word(pe + 80));
        let image = Image { base: image.leak().as_ptr() as usize, size };
        // SAFETY: a copy no code of which is ever run.
        unsafe {
            assert_eq!(entity_lookup::install(image), Ok(()));
            assert_eq!(event_slots::install(image), Ok(()));
            assert_eq!(async_jobs::more(image), Ok(()));
            assert_eq!(async_jobs::spare(image), Ok(()));
            assert_eq!(draw_records::install(image), Ok(()));
            assert_eq!(draw_records::room(image, 40_000), Ok(()));
            assert_eq!(audio_effects::install(image), Ok(()));
            assert_eq!(pool_watch::known(image), Ok(()));
            assert_eq!(named_room::known(image), Ok(()));
            assert_eq!(more_pools::known(image), Ok(()));
            assert_eq!(named_room::install(image), Ok(()));
            assert_eq!(named_room::world(image), Ok(()));
            assert_eq!(return_lists::install(image), Ok(()));
            assert_eq!(many_doors::install(image), Ok(()));
            assert_eq!(short_stops::uploads(image), Ok(()));
            assert_eq!(short_stops::request(image), Ok(()));
            assert_eq!(short_stops::elements(image), Ok(()));
            assert_eq!(ray_room::install(image), Ok(()));
            assert_eq!(shared_pages::install(image), Ok(()));
            assert_eq!(stale_job::install(image), Ok(()));
            assert_eq!(job_wake::install(image), Ok(()));
            assert_eq!(light_cache::install(image), Ok(()));
            assert_eq!(script_end::install(image), Ok(()));
            assert_eq!(visible_list::install(image), Ok(()));
            assert_eq!(title_stops::loading(image), Ok(()));
            assert_eq!(title_stops::names(image), Ok(()));
            assert_eq!(map_types::install(image), Ok(()));
            assert_eq!(map_types::interiors(image), Ok(()));
            assert_eq!(spins::lock(image), Ok(()));
            assert_eq!(spins::pop(image), Ok(()));
            assert_eq!(spins::frame_heap(image), Ok(()));
        }
        // What they wrote is in the places the table names, and each of those was written to.
        let now = image.bytes(0, size).unwrap();
        let written = |rva: usize| now[rva] != as_it_was[rva];
        assert_eq!((0..size).find(|&rva| written(rva) && !places::has(rva)), None);
        assert_eq!(places::PLACES.iter().find(|&&(_, at, len)| !(at..at + len).any(written)), None);
    }
}
