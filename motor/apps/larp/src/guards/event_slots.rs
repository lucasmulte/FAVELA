//! `LARP_EVENT_SLOTS_FIX` (on): the title's wait events and small locks are each one thread's.
//!
//! The title keeps 40 events for its waits, and a mask with a bit for each that is free
//! (+0x9FE5F00). The take (+0x55D43A0) finds the lowest and clears its bit with a mask it rotates
//! in 32 bits: from the 33rd on it clears another bit, one that is clear already, so the same event
//! goes to every thread that asks (a signal wakes the wrong one); and the 32nd clears the eight
//! above it with its own, which are then lost until they are given back. With none free it hands
//! out a 65th, an address in another table.
//!
//! The take of the 16 small locks after them (+0xAD5DB0, mask +0x9FE5F08) is the same code; it has
//! too few for the first fault and has the last.
//!
//! Both are replaced by the same take in 64 bits. Where none is free it hands out a spare place of
//! ours ([`Spares`]), so the returns (+0x5030CD0, +0x448320), which make a bit of any address, are
//! replaced too. To wait there instead could be for ever: a hash container holds its small lock from
//! its making to its end (+0xAD5CF0, +0x527DFD8), so with 16 of them alive nothing would come back
//! to a 17th, and a batch of jobs holds its event as long. Only with the spares gone as well does a
//! take wait. The fault in the events was found by PengVIn (GPL-3.0-or-later); this is written from
//! the title's instructions.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{Image, other_code};

pub const SWITCH: &str = "LARP_EVENT_SLOTS_FIX";

/// A whole function of the title's: where, its length, and the hash of its code.
struct Code {
    at: usize,
    len: usize,
    hash: u64,
}

struct Slots {
    what: &'static str,
    /// The take, and its first instruction (`mov rax, [mask]`).
    take: Code,
    take_entry: [u8; 7],
    /// The return, and its first instruction (`lea rax, [the events]`).
    back: Code,
    back_entry: [u8; 7],
    mask: usize,
    first: usize,
    /// The places are `1 << shift` bytes apart.
    shift: u32,
    count: u32,
    /// The places of ours, and how often one was handed out.
    spares: Spares,
    lent: AtomicU64,
}

static EVENTS: Slots = Slots {
    what: "wait events",
    take: Code { at: 0x55D_43A0, len: 48, hash: 0xEF36_C9A9_4FD7_0874 },
    take_entry: [0x48, 0x8B, 0x05, 0x59, 0x1B, 0xA1, 0x04],
    back: Code { at: 0x503_0CD0, len: 31, hash: 0x1D0F_8259_0675_A75F },
    back_entry: [0x48, 0x8D, 0x05, 0xE9, 0x4E, 0xFB, 0x04],
    mask: 0x9FE_5F00,
    first: 0x9FE_5BC0,
    shift: 3,
    count: 40,
    spares: Spares::new(),
    lent: AtomicU64::new(0),
};
static LOCKS: Slots = Slots {
    what: "small locks",
    take: Code { at: 0xAD_5DB0, len: 55, hash: 0xCCFD_5ED6_4F72_9824 },
    take_entry: [0x48, 0x8B, 0x05, 0x51, 0x01, 0x51, 0x09],
    back: Code { at: 0x44_8320, len: 37, hash: 0x72F6_2CAC_8B61_B570 },
    back_entry: [0x48, 0x8D, 0x05, 0x99, 0xD8, 0xB9, 0x09],
    mask: 0x9FE_5F08,
    first: 0x9FE_5D00,
    shift: 5,
    count: 16,
    spares: Spares::new(),
    lent: AtomicU64::new(0),
};

/// The title's maker of a wait event, nothing asked and the handle answered (`CreateEvent` through
/// its own import: one waiter woken by a signal, not signalled).
const NEW_EVENT: Code = Code { at: 0x19E_CD00, len: 17, hash: 0xCD29_A29F_454B_CA4F };

const SPARES: usize = 256;

/// Which of our places are free, a bit for each.
struct Spares([AtomicU64; SPARES / 64]);

impl Spares {
    const fn new() -> Spares {
        Spares([const { AtomicU64::new(!0) }; SPARES / 64])
    }

    fn take(&self) -> Option<usize> {
        self.0.iter().enumerate().find_map(|(i, mask)| Some(64 * i + lowest(mask, 64)? as usize))
    }

    fn give(&self, place: usize) {
        self.0[place / 64].fetch_or(1 << (place % 64), Ordering::AcqRel);
    }

    fn out(&self) -> u32 {
        self.0.iter().map(|mask| mask.load(Ordering::Relaxed).count_zeros()).sum()
    }
}

/// Our wait events: as the title's, a handle each, made when the place is first handed out and kept.
static SPARE_EVENTS: [AtomicUsize; SPARES] = [const { AtomicUsize::new(0) }; SPARES];

/// A small lock of ours, as the title makes its own free (+0x1CD7940): 0x20 bytes, on a line alone.
#[repr(C, align(64))]
struct SpareLock([AtomicU64; 4]);

const FREE_LOCK: [u64; 4] = [0xFFFF_FFFF_0000_0000, 0x7F, 0, 1000 << 32];
static SPARE_LOCKS: [SpareLock; SPARES] = [const {
    SpareLock([
        AtomicU64::new(FREE_LOCK[0]),
        AtomicU64::new(FREE_LOCK[1]),
        AtomicU64::new(FREE_LOCK[2]),
        AtomicU64::new(FREE_LOCK[3]),
    ])
}; SPARES];

static BASE: AtomicUsize = AtomicUsize::new(0);

/// Takes the lowest free of `count` places out of `mask`; none where none is free.
fn lowest(mask: &AtomicU64, count: u32) -> Option<u32> {
    let places = u64::MAX >> (u64::BITS - count);
    let mut free = mask.load(Ordering::Acquire);
    loop {
        let place = (free & places).trailing_zeros();
        if place == u64::BITS {
            return None;
        }
        match mask.compare_exchange_weak(free, free & !(1 << place), Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Some(place),
            Err(now) => free = now,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Place {
    Titles(u32),
    Ours(usize),
}

/// One of the title's `count` places, or with none free one of ours that `ready` could fit out.
fn claim(mask: &AtomicU64, count: u32, spares: &Spares, ready: impl Fn(usize) -> bool) -> Option<Place> {
    if let Some(place) = lowest(mask, count) {
        return Some(Place::Titles(place));
    }
    let ours = spares.take()?;
    if ready(ours) {
        return Some(Place::Ours(ours));
    }
    spares.give(ours);
    None
}

/// [`claim`], waiting where our places are gone too.
fn take(mask: &AtomicU64, slots: &Slots, ready: impl Fn(usize) -> bool) -> Place {
    match claim(mask, slots.count, &slots.spares, &ready) {
        Some(place @ Place::Titles(_)) => place,
        Some(place) => {
            lent(slots);
            place
        }
        None => all_out(mask, slots, ready),
    }
}

#[cold]
fn lent(slots: &Slots) {
    let times = slots.lent.fetch_add(1, Ordering::Relaxed) + 1;
    if super::worth_a_line(times) {
        tracing::info!(
            target: "larp_gpu::host",
            times,
            ours_out = slots.spares.out(),
            "title guard: all {} {} are out: one of ours handed out ({SWITCH})",
            slots.count,
            slots.what
        );
    }
}

#[cold]
fn all_out(mask: &AtomicU64, slots: &Slots, ready: impl Fn(usize) -> bool) -> Place {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Ordering::Relaxed) + 1;
    if super::worth_a_line(times) {
        tracing::warn!(target: "larp_gpu::host", times, "title guard: all {} {} are out, and ours: waiting for one ({SWITCH})", slots.count, slots.what);
    }
    let since = Instant::now();
    let mut long = false;
    for round in 0_u32.. {
        match round {
            0..64 => std::hint::spin_loop(),
            64..256 => std::thread::yield_now(),
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
        if let Some(place) = claim(mask, slots.count, &slots.spares, &ready) {
            return place;
        }
        if !long && round >= 256 && since.elapsed() >= Duration::from_secs(5) {
            long = true;
            tracing::error!(target: "larp_gpu::host", "title guard: none of the {} {} came back in 5 s; still waiting ({SWITCH})", slots.count, slots.what);
        }
    }
    unreachable!("the rounds do not end")
}

/// `place`, an address a take answered, is free again: ours, of `size` bytes each from `ours` on, or
/// the title's by the bit its own return makes of it (from the low half of the address).
fn give(mask: &AtomicU64, slots: &Slots, first: usize, (ours, size): (usize, usize), place: usize) {
    match place.checked_sub(ours).map(|at| at / size) {
        Some(at) if at < SPARES => slots.spares.give(at),
        _ => {
            let at = (place as u32).wrapping_sub(first as u32) >> slots.shift;
            mask.fetch_or(1 << (at % u64::BITS), Ordering::AcqRel);
        }
    }
}

/// The title's mask of `slots`.
fn mask(slots: &Slots) -> &'static AtomicU64 {
    // SAFETY: eight aligned bytes of the title's image, mapped for good, that it changes only by
    // locked instructions once its threads run.
    unsafe { AtomicU64::from_ptr((BASE.load(Ordering::Acquire) + slots.mask) as *mut u64) }
}

fn titles(slots: &Slots, place: u32) -> usize {
    BASE.load(Ordering::Acquire) + slots.first + ((place as usize) << slots.shift)
}

/// Whether our event `place`, which the caller alone holds, has its handle.
fn has_event(place: usize) -> bool {
    let handle = &SPARE_EVENTS[place];
    if handle.load(Ordering::Acquire) == 0 {
        // SAFETY: the title's function, compared in [`install`]: no arguments, a handle or null.
        let new: extern "system" fn() -> usize = unsafe { std::mem::transmute(BASE.load(Ordering::Acquire) + NEW_EVENT.at) };
        handle.store(new(), Ordering::Release);
    }
    handle.load(Ordering::Acquire) != 0
}

extern "system" fn event() -> usize {
    match take(mask(&EVENTS), &EVENTS, has_event) {
        Place::Titles(place) => titles(&EVENTS, place),
        Place::Ours(place) => &raw const SPARE_EVENTS[place] as usize,
    }
}

extern "system" fn event_back(place: usize) {
    let ours = (SPARE_EVENTS.as_ptr() as usize, size_of::<AtomicUsize>());
    give(mask(&EVENTS), &EVENTS, titles(&EVENTS, 0), ours, place);
}

extern "system" fn lock() -> usize {
    match take(mask(&LOCKS), &LOCKS, |_| true) {
        Place::Titles(place) => titles(&LOCKS, place),
        Place::Ours(place) => &raw const SPARE_LOCKS[place] as usize,
    }
}

extern "system" fn lock_back(place: usize) {
    let ours = (SPARE_LOCKS.as_ptr() as usize, size_of::<SpareLock>());
    give(mask(&LOCKS), &LOCKS, titles(&LOCKS, 0), ours, place);
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    let codes = [&EVENTS.take, &EVENTS.back, &LOCKS.take, &LOCKS.back, &NEW_EVENT];
    if let Some(code) = codes.into_iter().find(|c| !image.hashes_to(c.at, c.len, c.hash)) {
        return Err(other_code(code.at));
    }
    if [&EVENTS, &LOCKS].iter().any(|s| s.mask + 8 > image.size) {
        return Err("the image ends before the masks".into());
    }
    BASE.store(image.base, Ordering::Release);
    // (The returns first: they do with the title's places what its own do, so a take that could not
    // be replaced after them is as it was.)
    let backs = [(&EVENTS, event_back as extern "system" fn(usize)), (&LOCKS, lock_back)];
    for (slots, hook) in backs {
        // SAFETY: a whole function, compared above; the hook has its one argument and no result,
        // and lives as long as the process.
        unsafe { larp_loader::replace(image.base + slots.back.at, &slots.back_entry, hook as usize) }
            .map_err(|e| format!("the return of the {}: {e}", slots.what))?;
    }
    let takes = [(&EVENTS, event as extern "system" fn() -> usize), (&LOCKS, lock)];
    for (slots, hook) in takes {
        // SAFETY: a whole function, compared above; the hook takes nothing and returns the
        // place's address as it does, and lives as long as the process.
        unsafe { larp_loader::replace(image.base + slots.take.at, &slots.take_entry, hook as usize) }
            .map_err(|e| format!("{}: {e}", slots.what))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// Slots of a test's own, with the title's places as `of` has them.
    fn slots(of: &Slots) -> Slots {
        let code = |c: &Code| Code { at: c.at, len: c.len, hash: c.hash };
        Slots {
            what: of.what,
            take: code(&of.take),
            take_entry: of.take_entry,
            back: code(&of.back),
            back_entry: of.back_entry,
            mask: of.mask,
            first: of.first,
            shift: of.shift,
            count: of.count,
            spares: Spares::new(),
            lent: AtomicU64::new(0),
        }
    }

    #[test]
    fn the_first_instructions_name_the_masks_and_the_table() {
        let names = |at: usize, entry: &[u8; 7]| (at + 7).wrapping_add_signed(i32::from_le_bytes(entry[3..].try_into().unwrap()) as isize);
        for s in [&EVENTS, &LOCKS] {
            assert_eq!(names(s.take.at, &s.take_entry), s.mask);
            // (The locks' return counts from the events on too, and takes the way to the locks off.)
            assert_eq!(names(s.back.at, &s.back_entry), EVENTS.first);
        }
        assert_eq!(EVENTS.first + (40 << EVENTS.shift), LOCKS.first);
    }

    #[test]
    fn each_of_the_forty_is_given_once_and_then_ours() {
        let (mask, s) = (AtomicU64::new((1 << 40) - 1), slots(&EVENTS));
        for place in 0..40 {
            assert_eq!(take(&mask, &s, |_| true), Place::Titles(place));
        }
        assert_eq!((mask.load(Ordering::Relaxed), lowest(&mask, 40)), (0, None));
        for place in 0..SPARES {
            assert_eq!(take(&mask, &s, |_| true), Place::Ours(place));
        }
        assert_eq!((claim(&mask, 40, &s.spares, |_| true), s.spares.out()), (None, SPARES as u32));
        // The title's come first again as they come back.
        mask.fetch_or(1 << 35, Ordering::Relaxed);
        assert_eq!(take(&mask, &s, |_| true), Place::Titles(35));
        // Bits that are no place of the pool's are none, and stay.
        mask.store(1 << 50, Ordering::Relaxed);
        assert_eq!((lowest(&mask, 40), mask.load(Ordering::Relaxed)), (None, 1 << 50));
    }

    #[test]
    fn one_of_ours_that_could_not_be_made_is_free_again() {
        let (mask, spares) = (AtomicU64::new(0), Spares::new());
        assert_eq!(claim(&mask, 40, &spares, |_| false), None);
        assert_eq!(spares.out(), 0);
        assert_eq!(claim(&mask, 40, &spares, |_| true), Some(Place::Ours(0)));
    }

    #[test]
    fn what_comes_back_frees_the_place_it_is() {
        // (The table's address past 4 GB, as the image's is.)
        for s in [slots(&EVENTS), slots(&LOCKS)] {
            let (first, ours, size) = (0x1_4000_0000 + s.first, 0x7FF6_1234_0040_usize, 64);
            let mask = AtomicU64::new(0);
            for place in 0..s.count {
                give(&mask, &s, first, (ours, size), first + ((place as usize) << s.shift));
                assert_eq!(mask.load(Ordering::Relaxed), u64::MAX >> (63 - place));
            }
            while s.spares.take().is_some() {}
            for place in [0, 63, 64, SPARES - 1] {
                give(&mask, &s, first, (ours, size), ours + place * size);
                assert_eq!(s.spares.take(), Some(place));
            }
            assert_eq!(mask.load(Ordering::Relaxed).count_ones(), s.count);
        }
    }

    #[test]
    fn our_locks_are_made_as_the_titles_are() {
        assert_eq!((size_of::<SpareLock>(), SPARE_LOCKS.as_ptr() as usize % 64), (64, 0));
        // SAFETY: a static of plain words.
        let words = unsafe { std::slice::from_raw_parts((&raw const SPARE_LOCKS[SPARES - 1]).cast::<u32>(), 8) };
        assert_eq!(words, [0, 0xFFFF_FFFF, 0x7F, 0, 0, 0, 0, 1000]);
    }

    /// More threads than the title has places, each holding one until all have one: with a wait in
    /// place of our spares this never ends.
    #[test]
    fn holders_that_never_give_back_do_not_stop_the_others() {
        let (mask, s) = (AtomicU64::new(0xFFFF), slots(&LOCKS));
        let all = std::sync::Barrier::new(24);
        std::thread::scope(|t| {
            for _ in 0..24 {
                t.spawn(|| {
                    take(&mask, &s, |_| true);
                    all.wait();
                });
            }
        });
        assert_eq!((mask.load(Ordering::Relaxed), s.spares.out()), (0, 8));
    }

    #[test]
    fn many_threads_never_hold_the_same_one() {
        let (mask, s) = (AtomicU64::new(0xFFFF), slots(&LOCKS));
        // (Most of ours held for good, so that some threads wait.)
        for _ in 0..SPARES - 4 {
            s.spares.take().unwrap();
        }
        let held = [const { AtomicBool::new(false) }; 16 + SPARES];
        std::thread::scope(|t| {
            for _ in 0..24 {
                t.spawn(|| {
                    for _ in 0..500 {
                        let place = take(&mask, &s, |_| true);
                        let at = match place {
                            Place::Titles(place) => place as usize,
                            Place::Ours(place) => 16 + place,
                        };
                        assert!(!held[at].swap(true, Ordering::AcqRel));
                        std::hint::spin_loop();
                        assert!(held[at].swap(false, Ordering::AcqRel));
                        match place {
                            Place::Titles(place) => drop(mask.fetch_or(1 << place, Ordering::AcqRel)),
                            Place::Ours(place) => s.spares.give(place),
                        }
                    }
                });
            }
        });
        assert_eq!((mask.load(Ordering::Relaxed), s.spares.out()), (0xFFFF, SPARES as u32 - 4));
    }
}
