//! Two precautions around 16-bit fields of the title's, both off by default
//! and for build 1.0.2.1 only (`larp_game::hooks`).
//!
//! `LARP_ALLOC16_RACE_FIX=1`: the title's range allocator tests a slot's size
//! outside its lock, then frees and allocates in two lock sections. Two
//! threads on one slot can both pass the test, and the second allocation then
//! takes a node that is already in the list: the node becomes its own
//! neighbour, and a later free that walks to it never ends. The whole function
//! runs under the allocator's own lock instead, which is recursive, and
//! everything the function calls already ran under it or only reads.
//!
//! `LARP_ALLOC16_WATCH=1`: the title's record sets keep their used bytes and
//! capacity in 16 bits. The growth computes in 32 and stores 16. This only
//! reads a set after the title grew it and logs.
//!
//! The race is read in the code and shown in the model below; neither fault
//! was seen in a run of ours. The idea of both came from other forks' notes;
//! the code here is written from the title's own instructions.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use larp_game::hooks::{RangeAllocator, RecordSets, Site};

const RACE_FIX: &str = "LARP_ALLOC16_RACE_FIX";
const WATCH: &str = "LARP_ALLOC16_WATCH";

/// Places what the two switches ask for in the image at `base`. With both off
/// nothing of the title is read or written. Call before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    let hooks = larp_game::hooks::hooks(blake3_hex);
    // SAFETY: the tables are for this exact image (its hash), mapped at `base`; no title code runs yet.
    unsafe {
        race_fix(larp_core::switch::on(RACE_FIX), hooks.and_then(|h| h.range_allocator.as_ref()), base);
        watch(larp_core::switch::on(WATCH), hooks.and_then(|h| h.record_sets.as_ref()), base);
    }
}

/// The first of `sites` whose bytes in the image at `base` are others.
///
/// # Safety
/// Every site lies in the image mapped at `base`.
unsafe fn other_bytes(base: usize, sites: &[Site]) -> Option<usize> {
    let same = |s: &Site| {
        // SAFETY: by the contract.
        unsafe { std::slice::from_raw_parts((base + s.rva) as *const u8, s.bytes.len()) == s.bytes }
    };
    sites.iter().find(|s| !same(s)).map(|s| s.rva)
}

static LOCK_OBJECT: AtomicUsize = AtomicUsize::new(0);
static LOCK: AtomicUsize = AtomicUsize::new(0);
static UNLOCK: AtomicUsize = AtomicUsize::new(0);
/// `slot_ensure` as it was.
static SLOT_ENSURE: AtomicUsize = AtomicUsize::new(0);

/// In place of `slot_ensure(object, size, slot)`: the function as it was,
/// under the allocator's lock from its size test to its end.
extern "system" fn slot_ensure_locked(object: usize, size: u32, slot: usize) -> usize {
    let at = LOCK_OBJECT.load(Ordering::Acquire);
    // SAFETY: the title's functions, compared before the detour went in, and the function as it was,
    // with their own arguments.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(LOCK.load(Ordering::Acquire));
        let unlock: extern "system" fn(usize) = std::mem::transmute(UNLOCK.load(Ordering::Acquire));
        let original: extern "system" fn(usize, u32, usize) -> usize =
            std::mem::transmute(SLOT_ENSURE.load(Ordering::Acquire));
        lock(at);
        let entry = original(object, size, slot);
        unlock(at);
        entry
    }
}

/// Whether the detour was placed.
///
/// # Safety
/// `table` is for the image mapped at `base`, none of whose code runs yet.
unsafe fn race_fix(on: bool, table: Option<&RangeAllocator>, base: usize) -> bool {
    if !on {
        return false;
    }
    let Some(t) = table else {
        tracing::warn!(target: "larp_gpu::host", "alloc16: {RACE_FIX}: no table for this build; nothing changed");
        return false;
    };
    // SAFETY: by the contract.
    if let Some(rva) = unsafe { other_bytes(base, t.sites) } {
        tracing::warn!(target: "larp_gpu::host", "alloc16: {RACE_FIX}: other bytes at title+{rva:#x}; nothing changed");
        return false;
    }
    LOCK_OBJECT.store(base + t.lock_object, Ordering::Release);
    LOCK.store(base + t.lock, Ordering::Release);
    UNLOCK.store(base + t.unlock, Ordering::Release);
    let f = &t.slot_ensure;
    // SAFETY: by the contract; the entry is whole instructions no branch enters, compared by the call.
    match unsafe {
        larp_loader::detour(base + f.rva, f.entry, f.rip_relative, slot_ensure_locked as *const () as usize, &SLOT_ENSURE)
    } {
        Ok(()) => {
            tracing::info!(
                target: "larp_gpu::host",
                "alloc16: {RACE_FIX}=1: the range allocator's slot test at title+{:#x} runs under its lock", f.rva
            );
            true
        }
        Err(e) => {
            tracing::warn!(target: "larp_gpu::host", "alloc16: {RACE_FIX}: not placed: {e}; nothing changed");
            false
        }
    }
}

/// Used bytes from which a set is reported: under the first capacity whose
/// growth no longer fits ([`WRAPS_FROM`]).
const NEAR: u32 = 0x7000;
/// The least capacity whose growth, `2 * (capacity + 0x100)`, passes 16 bits.
const WRAPS_FROM: u32 = 0x7F00;
/// The least bytes a record takes (the title adds its header to each).
const RECORD_LEAST: u32 = 0x10;
/// Lines logged at most for each kind of report.
const LINES: u32 = 16;

/// A record set's three 16-bit fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Set {
    records: u16,
    used: u16,
    capacity: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Fine,
    Near,
    /// The fields cannot all be true: one has wrapped.
    Wrapped,
}

/// What a set is right after the title made room for `bytes` in it. The used
/// bytes count those already, so fewer than them is a sum that wrapped: the
/// one sign left when a whole set is appended to a small one, whose count
/// the title raises only later.
fn state(s: Set, bytes: u32) -> State {
    if u32::from(s.used) < bytes
        || s.used > s.capacity
        || u32::from(s.used) < u32::from(s.records) * RECORD_LEAST
    {
        State::Wrapped
    } else if u32::from(s.used) >= NEAR {
        State::Near
    } else {
        State::Fine
    }
}

/// Whether the report numbered `n` (from 1) is logged: the 1st, 2nd, 4th,
/// 8th and so on, [`LINES`] in all.
fn logged(n: u32) -> bool {
    n.is_power_of_two() && n.trailing_zeros() < LINES
}

/// Counts a report; its number when it is to be logged. Stops at the top
/// instead of starting over.
fn report(count: &AtomicU32) -> Option<u32> {
    let before = count
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .ok()?;
    Some(before + 1).filter(|&n| logged(n))
}

static NEARS: AtomicU32 = AtomicU32::new(0);
static WRAPS: AtomicU32 = AtomicU32::new(0);
/// `grow` as it was.
static GROW: AtomicUsize = AtomicUsize::new(0);

/// In place of `grow(set, bytes)`: the function as it was, then a look at the set.
extern "system" fn set_grown(set: *const u8, bytes: u32) -> u64 {
    // SAFETY: the function as it was, with its own arguments; `rax` passed back.
    let original: extern "system" fn(*const u8, u32) -> u64 =
        unsafe { std::mem::transmute(GROW.load(Ordering::Acquire)) };
    let result = original(set, bytes);
    // SAFETY: the set the title has just written on this thread; reads only.
    let s = unsafe {
        let field = |at: usize| set.add(at).cast::<u16>().read_unaligned();
        Set { records: field(0x24), used: field(0x26), capacity: field(0x28) }
    };
    match state(s, bytes) {
        State::Fine => {}
        State::Near => near(s),
        State::Wrapped => wrapped(s, bytes),
    }
    result
}

#[cold]
fn near(s: Set) {
    if let Some(n) = report(&NEARS) {
        tracing::warn!(
            target: "larp_gpu::host",
            records = s.records, used = s.used, capacity = s.capacity,
            next_growth_wraps = u32::from(s.capacity) >= WRAPS_FROM,
            "alloc16: a record set nears what 16 bits hold (time {n}); nothing changed"
        );
    }
}

#[cold]
fn wrapped(s: Set, bytes: u32) {
    if let Some(n) = report(&WRAPS) {
        tracing::error!(
            target: "larp_gpu::host",
            records = s.records, used = s.used, capacity = s.capacity, bytes,
            "alloc16: a record set's 16-bit size has wrapped (time {n}); nothing changed"
        );
    }
}

/// Whether the detour was placed.
///
/// # Safety
/// As [`race_fix`].
unsafe fn watch(on: bool, table: Option<&RecordSets>, base: usize) -> bool {
    if !on {
        return false;
    }
    let Some(t) = table else {
        tracing::warn!(target: "larp_gpu::host", "alloc16: {WATCH}: no table for this build; nothing watched");
        return false;
    };
    // SAFETY: by the contract.
    if let Some(rva) = unsafe { other_bytes(base, t.sites) } {
        tracing::warn!(target: "larp_gpu::host", "alloc16: {WATCH}: other bytes at title+{rva:#x}; nothing watched");
        return false;
    }
    let f = &t.grow;
    // SAFETY: as in `race_fix`.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, set_grown as *const () as usize, &GROW) } {
        Ok(()) => {
            tracing::info!(
                target: "larp_gpu::host",
                "alloc16: {WATCH}=1: record sets are read after each growth (title+{:#x}); warnings only", f.rva
            );
            true
        }
        Err(e) => {
            tracing::warn!(target: "larp_gpu::host", "alloc16: {WATCH}: not placed: {e}; nothing watched");
            false
        }
    }
}

#[cfg(test)]
mod tests;
