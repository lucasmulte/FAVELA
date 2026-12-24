//! `LARP_FEED_COPY_ASIDE_CHECK`: what the title writes in a written-back
//! range between its announcement and its copy (`crate::feedaside`).
//! Diagnostics: it costs what the switch saves and more, never for times.
//!
//! The bytes are read at the announcement too, and each piece is held
//! against them as it is made. No copier runs with the check: a piece is
//! made by the send that takes it (or at the flip), the latest a copy can
//! be. So what the copier's read could meet in use is met here nearly always,
//! although reading the bytes at the announcement ends the title's job later.
//!
//! What the title says of a changed byte before the frame heaps' flip tells
//! two kinds apart:
//!
//! - **Announced again.** Its last value goes up behind this copy, whichever
//!   value the copy read, as without the switch. This is the title's own
//!   way: the jobs that finish a view (+0x25d8000) change a word in rows of a
//!   table in frame heap 1 where it lies (+0x51fc269) and write the table
//!   back once more (+0x51fc12d); in the processor traces of 20/12 some of
//!   them run within a millisecond or so behind the write-back job, on other
//!   threads. A check that sees none of this may well be blind.
//! - **Not announced again.** Without the switch the card has the value of
//!   the announcement, with it either: 0 is right.
//!
//! A byte that changed and changed back before the copy is not seen, nor is
//! what another run does. The bytes are kept right by the order of the
//! copies; this looks for a title that breaks its word.

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use super::CHUNK;
use crate::heapfeed::Region;
use crate::uploadaside::Job;

/// `LARP_FEED_COPY_ASIDE_CHECK=1` (off unless asked for, read once).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_FEED_COPY_ASIDE_CHECK"))
}

/// A piece left since the last flip. Ranges are title memory, `[from, to)`.
struct Piece {
    of: (usize, usize),
    /// Where it goes (upload memory is cut for one copy at a time).
    to: usize,
    /// Its bytes at the announcement, until it is made.
    was: Option<Vec<u8>>,
    /// What had changed when it was made, in order and apart.
    changed: Vec<(usize, usize)>,
    /// What of it was announced again since it was left.
    again: Vec<(usize, usize)>,
}

/// The bytes that changed in one part of the heap.
#[derive(Debug, PartialEq, Eq)]
struct Part {
    name: &'static str,
    /// Those announced again before the flip.
    again: u64,
    /// The others, and where in the part's buffer the first of them lies.
    silent: u64,
    first: Option<usize>,
}

struct Held {
    pieces: Vec<Piece>,
    /// The heap's named parts ([`parts`]).
    named: Vec<Region>,
    /// Since the last line: how many pieces were held against their
    /// announcement, and what had changed.
    checked: u64,
    by_part: Vec<Part>,
}

impl Held {
    const fn new() -> Held {
        Held { pieces: Vec::new(), named: Vec::new(), checked: 0, by_part: Vec::new() }
    }

    /// The piece of title memory from `from` on, `was` at its announcement,
    /// is left to go to `to`.
    fn left(&mut self, from: usize, to: usize, was: Vec<u8>) {
        let of = (from, from + was.len());
        self.pieces.push(Piece { of, to, was: Some(was), changed: Vec::new(), again: Vec::new() });
    }

    /// Title memory `[from, from + len)` is announced, behind every piece
    /// left so far.
    fn told(&mut self, from: usize, len: usize) {
        for piece in &mut self.pieces {
            let (a, b) = (from.max(piece.of.0), (from + len).min(piece.of.1));
            if a < b {
                piece.again.push((a, b));
            }
        }
    }

    /// The piece that goes to `to` is made, with the bytes `now`.
    fn made(&mut self, to: usize, now: &[u8]) {
        let Some(piece) = self.pieces.iter_mut().find(|p| p.to == to && p.was.is_some()) else { return };
        let from = piece.of.0;
        if let Some(was) = piece.was.take() {
            piece.changed = differing(&was, now).into_iter().map(|(a, b)| (from + a, from + b)).collect();
            self.checked += 1;
        }
    }

    /// The frame heaps flip, every piece made: what changed is counted by
    /// the heap's parts, and the pieces are forgotten.
    fn flips(&mut self) {
        for piece in std::mem::take(&mut self.pieces) {
            if piece.changed.is_empty() {
                continue;
            }
            let again = joined(piece.again);
            let silent: Vec<(usize, usize)> =
                piece.changed.iter().flat_map(|&(a, b)| crate::heapfeed::outside(a, b, &again)).collect();
            let bytes = |ranges: &[(usize, usize)]| ranges.iter().map(|&(a, b)| (b - a) as u64).sum::<u64>();
            // Of "frame heap 1, buffer 2" the heap: its buffers take turns.
            let (name, base) = match self.named.iter().find(|r| (r.from..r.to).contains(&piece.of.0)) {
                Some(r) => (r.name.split(',').next().unwrap_or(r.name), r.from),
                None => ("no named part", 0),
            };
            let place = self.by_part.iter().position(|p| p.name == name).unwrap_or(self.by_part.len());
            if place == self.by_part.len() {
                self.by_part.push(Part { name, again: 0, silent: 0, first: None });
            }
            let part = &mut self.by_part[place];
            part.again += bytes(&piece.changed) - bytes(&silent);
            part.silent += bytes(&silent);
            part.first = part.first.or(silent.first().map(|&(a, _)| a - base));
        }
    }
}

/// `ranges` in order, those that touch as one.
fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Where the two differ, `[from, to)` from their start, in order and apart.
fn differing(was: &[u8], now: &[u8]) -> Vec<(usize, usize)> {
    const LINE: usize = 64;
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, (was, now)) in was.chunks(LINE).zip(now.chunks(LINE)).enumerate() {
        if was == now {
            continue;
        }
        for (j, _) in was.iter().zip(now).enumerate().filter(|(_, (a, b))| a != b) {
            let at = i * LINE + j;
            match out.last_mut() {
                Some(last) if last.1 == at => last.1 += 1,
                _ => out.push((at, at + 1)),
            }
        }
    }
    out
}

static HELD: Mutex<Held> = Mutex::new(Held::new());

/// (Held for a look alone, with no other lock taken under it.)
fn held() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `[from, from + len)` is announced and about to be left, in the pieces of
/// `super::leave`, to go to `to`.
pub(super) fn leaves(from: usize, to: usize, len: usize) {
    // Before its own pieces: it covers only those left ahead of it.
    told(from, len);
    for at in (0..len).step_by(CHUNK) {
        let mut was = vec![0u8; CHUNK.min(len - at)];
        crate::heapfeed::take(from + at, was.as_mut_ptr(), was.len());
        held().left(from + at, to + at, was);
    }
}

/// See [`Held::told`].
pub(super) fn told(from: usize, len: usize) {
    held().told(from, len);
}

/// Makes a piece: its bytes are read into memory of ours, held against those
/// of the announcement, and go up from there.
pub(super) fn makes(job: &Job) {
    let mut now = vec![0u8; job.len];
    crate::heapfeed::take(job.from, now.as_mut_ptr(), job.len);
    held().made(job.to, &now);
    // SAFETY: the job's piece of upload memory, mapped and `len` bytes at
    // least; nothing else touches it until the copy is over (`super::push`).
    unsafe { std::ptr::copy_nonoverlapping(now.as_ptr(), job.to as *mut u8, job.len) };
}

/// See [`Held::flips`].
pub(super) fn flips() {
    held().flips();
}

/// The heap's named parts, told ahead of each flip.
pub(super) fn parts(named: &[Region]) {
    let ends = |r: &Region| (r.from, r.to);
    let mut held = held();
    if !held.named.iter().map(ends).eq(named.iter().map(ends)) {
        held.named = named.to_vec();
    }
}

/// The check's line, with each frame line.
pub(super) fn line() {
    let (checked, by_part) = {
        let mut held = held();
        (std::mem::take(&mut held.checked), std::mem::take(&mut held.by_part))
    };
    tracing::info!(target: "larp_gpu::host", "{}", words(checked, &by_part));
}

fn words(checked: u64, by_part: &[Part]) -> String {
    use std::fmt::Write as _;
    let (again, silent) = by_part.iter().fold((0, 0), |(a, s), p| (a + p.again, s + p.silent));
    let mut text = format!(
        "the fed heap's write-backs held against their announcement (LARP_FEED_COPY_ASIDE_CHECK): {checked} pieces; bytes \
         changed before the copy: {again} announced again, {silent} not"
    );
    for p in by_part {
        let _ = write!(text, " | {}: {} announced again, {} not", p.name, p.again, p.silent);
        if let Some(first) = p.first {
            let _ = write!(text, ", the first at +{first:#x}");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAP: usize = 0x10_0000;
    const POOL: usize = 0x90_0000;

    /// Two parts of the heap, with a piece of 256 zeros left of each.
    fn two_pieces() -> Held {
        let mut held = Held::new();
        held.named = vec![
            Region { name: "frame heap 1, buffer 2", from: HEAP, to: HEAP + 0x1000 },
            Region { name: "the gpupool region", from: POOL, to: POOL + 0x1000 },
        ];
        held.left(HEAP + 0x100, 1, vec![0; 256]);
        held.left(POOL, 2, vec![0; 256]);
        held
    }

    /// 256 zeros but for ones at `at`.
    fn ones(at: &[usize]) -> Vec<u8> {
        let mut bytes = vec![0; 256];
        at.iter().for_each(|&i| bytes[i] = 1);
        bytes
    }

    #[test]
    fn what_differs_is_found_whole_and_in_order() {
        assert!(differing(&[], &[]).is_empty());
        assert!(differing(&ones(&[7]), &ones(&[7])).is_empty());
        // Over the end of a line of the comparison, and the last byte.
        assert_eq!(differing(&ones(&[]), &ones(&[3, 63, 64, 65, 255])), [(3, 4), (63, 66), (255, 256)]);
    }

    #[test]
    fn a_table_changed_and_written_back_again_is_not_silent() {
        let mut held = two_pieces();
        // The title changes a word in two rows and writes the table back,
        // one time before the piece is made and one time behind it.
        held.told(HEAP + 0x100 + 16, 32);
        held.made(1, &ones(&[16, 17, 40, 100]));
        held.told(HEAP + 0x100 + 100, 1);
        held.made(2, &ones(&[]));
        held.flips();
        assert_eq!(held.checked, 2);
        assert_eq!(held.by_part, [Part { name: "frame heap 1", again: 4, silent: 0, first: None }]);
        assert!(held.pieces.is_empty());
    }

    #[test]
    fn what_nobody_announced_again_is_told_by_part() {
        let mut held = two_pieces();
        held.told(HEAP + 0x100 + 8, 4);
        // The announcement covers the end of one run and the start of another.
        held.made(1, &ones(&[6, 7, 8, 9, 11, 12, 13]));
        held.made(2, &ones(&[200]));
        held.flips();
        assert_eq!(
            held.by_part,
            [
                Part { name: "frame heap 1", again: 3, silent: 4, first: Some(0x106) },
                Part { name: "the gpupool region", again: 0, silent: 1, first: Some(200) },
            ]
        );
        // The next frame's are added; the first place stays.
        held.left(HEAP, 1, vec![0; 256]);
        held.made(1, &ones(&[2]));
        held.flips();
        assert_eq!(held.by_part[0], Part { name: "frame heap 1", again: 3, silent: 5, first: Some(0x106) });
    }

    #[test]
    fn an_announcement_covers_only_what_was_left_before_it() {
        let mut held = Held::new();
        held.told(HEAP, 256);
        held.left(HEAP, 1, vec![0; 256]);
        // Written back whole once more: the first piece's bytes go up again,
        // the second's own announcement does not count for it.
        held.told(HEAP, 256);
        held.left(HEAP, 2, vec![0; 256]);
        held.made(1, &ones(&[5]));
        held.made(2, &ones(&[5, 6]));
        held.flips();
        assert_eq!(held.by_part, [Part { name: "no named part", again: 1, silent: 2, first: Some(HEAP + 5) }]);
    }

    #[test]
    fn announcements_over_each_other_count_a_byte_once() {
        assert_eq!(joined(vec![(30, 40), (0, 10), (5, 20), (20, 22), (32, 34)]), [(0, 22), (30, 40)]);
        assert!(joined(Vec::new()).is_empty());
    }

    #[test]
    fn the_line_names_every_part_that_changed() {
        assert_eq!(
            words(2100, &[]),
            "the fed heap's write-backs held against their announcement (LARP_FEED_COPY_ASIDE_CHECK): 2100 pieces; bytes \
             changed before the copy: 0 announced again, 0 not"
        );
        let parts = [
            Part { name: "frame heap 1", again: 812, silent: 0, first: None },
            Part { name: "the gpupool region", again: 0, silent: 8, first: Some(0x40) },
        ];
        assert!(words(14, &parts).ends_with(
            "14 pieces; bytes changed before the copy: 812 announced again, 8 not | frame heap 1: 812 announced again, 0 not \
             | the gpupool region: 0 announced again, 8 not, the first at +0x40"
        ));
    }
}
