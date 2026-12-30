//! `LARP_VISIBLE_GUARD` (on): the title's list of all that a frame sees, kept within its room.
//!
//! The list is an array of 47,500 records of 32 bytes in the image's own data, with one of 5,500
//! batches they came in beside it. Two functions add to them from many threads at once: +0x25E6310 one
//! record, +0x4F2AAD0 what a job found (up to 320). Neither looks whether there is room; the setup
//! writes both sizes down (+0x80D62A, +0x80D648). Right behind the last record lies the address the
//! next one goes to, so the 47,501st is written over that address, and what comes after it goes
//! wherever the record's first word points. [`crate::scene_queue`] tells how full the records get.
//!
//! Here both are asked first. A single thing that finds no room is left out, a job's batch is cut to
//! the room there is: that is not drawn in this frame. With room the title's function runs with the
//! same arguments, so nothing differs; each call costs two locked additions more.
//!
//! Ported from LarpSandwich's `engine/visible.rs` (after Darner's `instance_list.rs` and VODKA PR 96 by
//! grosterr and sanleesam; GPL-3.0-or-later).

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use super::{Image, other_code, worth_a_line};

pub const SWITCH: &str = "LARP_VISIBLE_GUARD";

/// `(thing) -> its record`: adds one; neither of its two callers looks at what it gives back. `push
/// rsi, rdi, rbx; mov eax, 20h`.
pub const ONE: (usize, [u8; 8]) = (0x25E_6310, [0x56, 0x57, 0x53, 0xB8, 0x20, 0, 0, 0]);
/// `(job, batch)`: the batch's number of records is at +4 and they are from +10h on. `push rsi, rdi,
/// rbx; sub rsp, 20h`.
pub const MANY: (usize, [u8; 7]) = (0x4F2_AAD0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20]);
/// The rest of the two that is relied on: `mov esi, [rdx+4]; test rsi, rsi; je`, and `mov rax,
/// [rax+28578h]; lock xadd [rax], rsi`; the one's `lock xadd [NEXT], rax`.
const SEEN: [(usize, &[u8]); 3] = [
    (0x4F2_AAD7, &[0x8B, 0x72, 0x04, 0x48, 0x85, 0xF6, 0x74, 0x6D, 0x48, 0x8B, 0x01]),
    (0x4F2_AAF0, &[0x48, 0x8B, 0x80, 0x78, 0x85, 0x02, 0x00, 0xF0, 0x48, 0x0F, 0xC1, 0x30]),
    (0x25E_6326, &[0xF0, 0x48, 0x0F, 0xC1, 0x05, 0x41, 0x8E, 0xF9, 0x06]),
];
/// Where what the job's first word names has the address of the list's [`NEXT`]: there are jobs for
/// other lists.
const LIST_OF_JOB: usize = 0x2_8578;
/// The batches (16 bytes each), their count, the records, the address of the next one.
const BATCHES: usize = 0x93F_6820;
const BATCHES_USED: usize = 0x940_BFE0;
const RECORDS: usize = 0x940_BFF0;
const NEXT: usize = 0x957_F170;
const RECORD: usize = 32;
const MOST_RECORDS: usize = (NEXT - RECORDS) / RECORD;
const MOST_BATCHES: usize = (BATCHES_USED - BATCHES) / 16;

static BASE: AtomicUsize = AtomicUsize::new(0);
static TITLES_ONE: AtomicUsize = AtomicUsize::new(0);
static TITLES_MANY: AtomicUsize = AtomicUsize::new(0);
/// The room that calls under way have taken: records, and batches above 32 bits.
static UNDER_WAY: AtomicU64 = AtomicU64::new(0);
const BATCH: u64 = 1 << 32;

/// Room for one call, until that is through. Each takes it before it looks how full the list is, so
/// whichever of several looks last counts all the others: those that are through are in the list,
/// the rest are here. (Or in both, and then something is left out a little early.)
struct Room<'a> {
    all: &'a AtomicU64,
    taken: u64,
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        self.all.fetch_sub(self.taken, Ordering::SeqCst);
    }
}

impl<'a> Room<'a> {
    /// For up to `wanted` records and `batches` (0 or [`BATCH`]), `used` being the records and batches
    /// there are.
    fn take(all: &'a AtomicU64, wanted: u32, batches: u64, used: impl Fn() -> [usize; 2]) -> Option<Room<'a>> {
        let mut records = wanted;
        while records != 0 {
            let taken = u64::from(records) + batches;
            let others = all.fetch_add(taken, Ordering::SeqCst);
            let room = Room { all, taken };
            let [r, b] = used();
            if batches != 0 && b + (others >> 32) as usize >= MOST_BATCHES {
                return None;
            }
            let free = MOST_RECORDS.saturating_sub(r + others as u32 as usize);
            if free >= records as usize {
                return Some(room);
            }
            // (Less than was asked for just now.)
            records = free as u32;
        }
        None
    }

    fn records(&self) -> u32 {
        self.taken as u32
    }
}

/// How many records there are if the next one goes to `next`. What is no place of the list's was
/// written over: then it is full.
fn records(base: usize, next: usize) -> usize {
    match next.checked_sub(base + RECORDS) {
        Some(bytes) if bytes.is_multiple_of(RECORD) => (bytes / RECORD).min(MOST_RECORDS),
        _ => MOST_RECORDS,
    }
}

/// Records and batches there are.
fn used(base: usize) -> [usize; 2] {
    // SAFETY: the title's variables, aligned; it changes them whole and by locked steps.
    let (next, batches) = unsafe { (AtomicUsize::from_ptr((base + NEXT) as *mut usize), AtomicU32::from_ptr((base + BATCHES_USED) as *mut u32)) };
    [records(base, next.load(Ordering::SeqCst)), batches.load(Ordering::SeqCst) as usize]
}

fn left_out(things: u32) {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
    if worth_a_line(times) {
        tracing::warn!(target: "larp_gpu::host", things, times, room = MOST_RECORDS, "title guard: a frame sees more than its list has room for: some is not drawn in it ({SWITCH})");
    }
}

extern "system" fn one(thing: usize) -> usize {
    let base = BASE.load(Ordering::Relaxed);
    let Some(_room) = Room::take(&UNDER_WAY, 1, 0, || used(base)) else {
        left_out(1);
        return 0;
    };
    // SAFETY: the function whose place this took, with its own argument.
    let title: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(TITLES_ONE.load(Ordering::Acquire)) };
    title(thing)
}

extern "system" fn many(job: *const usize, batch: *mut u32) -> usize {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: as in `one`.
    let title: extern "system" fn(*const usize, *mut u32) -> usize = unsafe { std::mem::transmute(TITLES_MANY.load(Ordering::Acquire)) };
    // SAFETY: the title's job and what it found; the function reads the same words, the first of them
    // only where something was found.
    let found = unsafe { batch.add(1).read() };
    // SAFETY: as above.
    if found == 0 || unsafe { ((*job + LIST_OF_JOB) as *const usize).read() } != base + NEXT {
        return title(job, batch);
    }
    let room = Room::take(&UNDER_WAY, found, BATCH, || used(base));
    let fit = room.as_ref().map_or(0, Room::records);
    if fit < found {
        left_out(found - fit);
        // SAFETY: as above, on the job's own stack. (With none the function does nothing.)
        unsafe { batch.add(1).write(fit) };
    }
    title(job, batch)
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if let Some(why) = image.other(&[(ONE.0, &ONE.1), (MANY.0, &MANY.1)]) {
        return Err(why);
    }
    if let Some(why) = image.other(&SEEN) {
        return Err(why);
    }
    if NEXT + 8 > image.size {
        return Err(other_code(NEXT));
    }
    BASE.store(image.base, Ordering::Release);
    // SAFETY: whole instructions of both functions' beginnings, compared above, entered at the first
    // only, none of them a branch or relative; hooks of their signatures. Each does without the other.
    unsafe {
        larp_loader::detour(image.base + ONE.0, &ONE.1, &[], one as *const () as usize, &TITLES_ONE).map_err(|e| e.to_string())?;
        larp_loader::detour(image.base + MANY.0, &MANY.1, &[], many as *const () as usize, &TITLES_MANY)
            .map_err(|e| format!("for single things alone: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_that_is_none_of_the_lists_means_it_is_full() {
        const BASE: usize = 0x1_4000_0000;
        let first = BASE + RECORDS;
        assert_eq!((MOST_RECORDS, MOST_BATCHES), (47_500, 5_500));
        assert_eq!([first, first + 96, BASE + NEXT].map(|next| records(BASE, next)), [0, 3, 47_500]);
        // (A thing's address, as the record after the last leaves it.)
        assert_eq!(
            [0, 0x2_6728_2200, first - 32, first + 1, BASE + NEXT + 32, usize::MAX].map(|next| records(BASE, next)),
            [47_500; 6]
        );
    }

    #[test]
    fn a_call_gets_what_is_left_and_gives_it_back() {
        let all = AtomicU64::new(0);
        let take = |wanted, batches, r, b| Room::take(&all, wanted, batches, move || [r, b]);
        let fits = |wanted, r, b| take(wanted, BATCH, r, b).map(|room| room.records());
        assert_eq!([fits(320, 47_180, 0), fits(320, 47_181, 0), fits(320, 47_500, 0)], [Some(320), Some(319), None]);
        // The batches have an end of their own, which a single thing does not come near.
        assert_eq!([fits(1, 0, 5_499), fits(1, 0, 5_500)], [Some(1), None]);
        assert!(take(1, 0, 0, 5_500).is_some());
        // Whoever is not through yet counts.
        let (first, second) = (take(320, BATCH, 47_000, 5_498).unwrap(), take(320, BATCH, 47_000, 5_498).unwrap());
        assert_eq!((first.records(), second.records()), (320, 180));
        assert!(take(1, 0, 47_000, 0).is_none() && take(1, BATCH, 0, 5_498).is_none());
        drop((first, second));
        assert_eq!(all.load(Ordering::SeqCst), 0);
    }
}
