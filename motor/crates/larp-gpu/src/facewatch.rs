//! FAVELA (22/12), measuring only: `LARP_FACE_WATCH=1` says what the one-time
//! draws that put a character's face together find when they are recorded.
//!
//! The title makes a decorated skin (makeup, tattoos, beard) once and keeps
//! it: `PS_BakeDecorations_*` and `PS_DecorationBlend_*` blend a record per
//! decoration over the skin's own textures. They name every texture by the
//! number of its slot, read from memory: a slot with no texture of the host's
//! yet reads gray or zeros (`crate::descriptor` `standin`), and what is made
//! of that stays on the face until the title makes it again. The frame's own
//! draws show such a hole for a frame; here it would last.
//!
//! What the programs read, the same in all of them (from their code): a
//! constant view with the skin's slots at bytes 0x20 (colour), 0x30, 0x40,
//! 0x50 and 0x60, and the first and end record at 0x78; and a buffer view of
//! 304 byte records with the decoration's slots at 0, 16, 32, 48 and 64. The
//! four digits in a program's name say which of the last four it has
//! (`_1000_`: 0x60 alone); none: all.
//!
//! A slot found empty at the recording is asked again by a later draw, two
//! frames on: a texture whose host copy is made at the submission is there
//! by then, and was when the draw ran. Only one still empty with the title's
//! record unchanged is a hole.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Bytes of a decoration's record.
const RECORD: u64 = 304;
/// Records of one draw looked at, at most (a slip in reading would not end).
const RECORDS: u32 = 64;
/// Lines said, at most.
const LINES: u64 = 400;

/// `LARP_FACE_WATCH=1`.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FACE_WATCH");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "face watch: the draws that make decorated skins say what they read (LARP_FACE_WATCH)"
            );
        }
        on
    })
}

/// Where a face program finds its views in the table of root parameter 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Program {
    /// Dwords into the table: the constant view, the records' view.
    pub(crate) constants: u32,
    pub(crate) records: u32,
    /// The textures it has after the colour: bit n is the one at 0x30 + 16 n.
    pub(crate) kinds: u8,
}

impl Program {
    /// Whether its render targets leave one out below another (its colour
    /// exports are then numbered over those it has: `LARP_MAKEUP`).
    pub(crate) fn leaves_one_out(self) -> bool {
        self.kinds & (self.kinds + 1) != 0
    }
}

/// The face program of the title's name `name` (`PS_..._<hash>_Wrapped`).
pub(crate) fn program(name: &str) -> Option<Program> {
    let (rest, constants) = if let Some(rest) = name.strip_prefix("PS_BakeDecorations_") {
        (rest, 24)
    } else {
        (name.strip_prefix("PS_DecorationBlend_")?, 8)
    };
    let digits = rest.split('_').next()?;
    let kinds = if digits.len() == 4 { u8::from_str_radix(digits, 2).ok()? } else { 0xF };
    Some(Program { constants, records: 0, kinds })
}

/// The slots a draw reads: `word` gives the dword at a title address,
/// `constants` and `records` are where the two views begin. Each with
/// whether it is the skin's own (not a decoration's) and its byte.
pub(crate) fn slots(p: Program, constants: u64, records: u64, word: impl Fn(u64) -> Option<u32>) -> Vec<(bool, u8, u32)> {
    let kinds = |base: u8| std::iter::once(base).chain((0..4u8).filter(move |n| p.kinds >> n & 1 != 0).map(move |n| base + 16 + 16 * n));
    let mut found = Vec::new();
    for at in kinds(0x20) {
        found.extend(word(constants + u64::from(at)).map(|slot| (true, at, slot)));
    }
    let (Some(first), Some(end)) = (word(constants + 0x78), word(constants + 0x7C)) else { return found };
    for record in first..end.min(first.saturating_add(RECORDS)) {
        for at in kinds(0) {
            found.extend(word(records + u64::from(record) * RECORD + u64::from(at)).map(|slot| (false, at, slot)));
        }
    }
    found
}

/// Since the start: draws, of them with a target left out, slots read,
/// empty at the recording, of those there later, still empty (a hole), the
/// title's record changed before the second look, not looked at again.
static DRAWS: AtomicU64 = AtomicU64::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
static READ: AtomicU64 = AtomicU64::new(0);
static EMPTY: AtomicU64 = AtomicU64::new(0);
static CAME: AtomicU64 = AtomicU64::new(0);
static HOLES: AtomicU64 = AtomicU64::new(0);
static CHANGED: AtomicU64 = AtomicU64::new(0);
static SAID: AtomicU64 = AtomicU64::new(0);

/// A slot found empty, to look at again.
struct Open {
    heap: usize,
    slot: u32,
    /// The title's record of it then.
    record: [u32; 3],
    frame: u64,
    program: String,
    skin: bool,
    byte: u8,
}

static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());
/// How many [`OPEN`] has, asked by every draw without its lock.
static OPENED: AtomicU64 = AtomicU64::new(0);
/// Slots kept for the second look, at most.
const KEPT: usize = 4096;

fn say() -> bool {
    SAID.fetch_add(1, Relaxed) < LINES
}

/// Looks again at the slots of `heap` (the bound view heap, at `at`) that
/// were empty two frames ago or more.
pub(crate) fn again(at: usize, heap: &crate::descriptor::Heap) {
    if OPENED.load(Relaxed) == 0 {
        return;
    }
    let frame = crate::frame::current();
    let due: Vec<Open> = {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let (due, left) = std::mem::take(&mut *open).into_iter().partition(|o| o.heap == at && frame >= o.frame + 2);
        *open = left;
        OPENED.store(open.len() as u64, Relaxed);
        due
    };
    let Some(host) = heap.host() else { return };
    for o in due {
        let record = heap.handle(o.slot).map(crate::descriptor::read_record::<3>);
        if host.keeps(o.slot) {
            CAME.fetch_add(1, Relaxed);
        } else if record != Some(o.record) {
            CHANGED.fetch_add(1, Relaxed);
        } else {
            HOLES.fetch_add(1, Relaxed);
            if say() {
                tracing::info!(
                    target: "larp_gpu::host",
                    program = %o.program,
                    frame = o.frame,
                    slot = o.slot,
                    of = if o.skin { "the skin" } else { "a decoration" },
                    byte = o.byte,
                    record = ?o.record,
                    view = ?heap.handle(o.slot).and_then(crate::descriptor::view),
                    "face watch: a texture this face was made from was not there"
                );
            }
        }
    }
}

/// A draw of `p` (the title's `name`) reads the slots `slots` of `heap`.
pub(crate) fn drew(p: Program, name: &str, at: usize, heap: &crate::descriptor::Heap, slots: &[(bool, u8, u32)]) {
    let Some(host) = heap.host() else { return };
    let frame = crate::frame::current();
    let mut empty = 0;
    for &(skin, byte, slot) in slots {
        if host.keeps(slot) {
            continue;
        }
        empty += 1;
        let Some(handle) = heap.handle(slot) else { continue };
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if open.len() < KEPT {
            let record = crate::descriptor::read_record::<3>(handle);
            open.push(Open { heap: at, slot, record, frame, program: name.to_owned(), skin, byte });
            OPENED.store(open.len() as u64, Relaxed);
        }
    }
    let draws = DRAWS.fetch_add(1, Relaxed) + 1;
    let left_out = LEFT_OUT.fetch_add(u64::from(p.leaves_one_out()), Relaxed) + u64::from(p.leaves_one_out());
    let read = READ.fetch_add(slots.len() as u64, Relaxed) + slots.len() as u64;
    let all_empty = EMPTY.fetch_add(empty, Relaxed) + empty;
    if (draws <= 64 || draws.is_power_of_two() || draws.is_multiple_of(256)) && say() {
        tracing::info!(
            target: "larp_gpu::host",
            program = name,
            frame,
            slots = slots.len(),
            empty,
            draws,
            left_out,
            read,
            all_empty,
            came = CAME.load(Relaxed),
            holes = HOLES.load(Relaxed),
            changed = CHANGED.load(Relaxed),
            "face watch: a decorated skin is made (then since the start: draws, those whose targets leave one out, \
             slots read, empty at the recording, there two frames on, still empty, changed by the title)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_that_make_a_face_are_known_by_name() {
        let bake = program("PS_BakeDecorations_1000_b1e4d949_Wrapped").unwrap();
        assert_eq!(bake, Program { constants: 24, records: 0, kinds: 0b1000 });
        assert!(bake.leaves_one_out());
        let all = program("PS_DecorationBlend_ff00f5de_Wrapped").unwrap();
        assert_eq!(all, Program { constants: 8, records: 0, kinds: 0xF });
        assert!(!all.leaves_one_out());
        for (digits, out) in [("0000", false), ("0001", false), ("0011", false), ("0111", false), ("0010", true), ("1011", true)] {
            assert_eq!(program(&format!("PS_DecorationBlend_{digits}_ff00f5de_Wrapped")).unwrap().leaves_one_out(), out);
        }
        assert_eq!(program("PS_GaussianSeparableVerticalRGBA_ef012854_Wrapped"), None);
        assert_eq!(program("PS_PedTextured_Eight_Alpha_0123abcd_Wrapped"), None);
    }

    /// The slots are read where the programs read them: the skin's from the
    /// constants, then each record's, only the kinds the program has.
    #[test]
    fn a_draws_slots_are_its_kinds_of_the_skin_and_of_each_record() {
        let (constants, records) = (0x1000u64, 0x9000u64);
        let word = |at: u64| match at {
            0x1078 => Some(1),
            0x107C => Some(3),
            _ => Some(at as u32),
        };
        let p = program("PS_DecorationBlend_1001_ff00f5de_Wrapped").unwrap();
        let second = 0x9000 + 304;
        let third = second + 304;
        assert_eq!(
            slots(p, constants, records, word),
            [
                (true, 0x20, 0x1020),
                (true, 0x30, 0x1030),
                (true, 0x60, 0x1060),
                (false, 0, second),
                (false, 16, second + 16),
                (false, 64, second + 64),
                (false, 0, third),
                (false, 16, third + 16),
                (false, 64, third + 64),
            ]
        );
        // Unreadable memory gives nothing, a wild count ends.
        assert!(slots(p, constants, records, |_| None).is_empty());
        let wild = |at: u64| Some(if at == 0x1078 { 0 } else { u32::MAX });
        assert_eq!(slots(p, constants, records, wild).len(), 3 + 3 * RECORDS as usize);
    }
}
