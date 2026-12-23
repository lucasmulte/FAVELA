// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente reuso exato (22/12/2026). Desenho e codigo nossos.
//
//! `LARP_FEED_REPEATS=1` (off unless given), measuring only: how much of what goes up to the fed
//! graphics heap's card buffer (`crate::heapfeed`) is, byte by byte, what already went up to the
//! same place.
//!
//! A copy of the heap is kept as the sends laid it ([`Model`]). At each send every run about to be
//! copied is compared with it (what a send could leave out), then every announcement in the order
//! taken (what an announcement could leave out, and how many copies the rest would still join
//! into), and the copy is brought up to date. Nothing is left out: the card gets what it gets
//! without the switch.
//!
//! What a skip would also have to know is whether the card wrote there since. The writes shaders
//! declare over the heap are noted ([`card_wrote`]); an equal run on a 64 KiB page with one in the
//! last [`CARD_FRAMES`] frames is counted apart. A declaration with no size covers the rest of the
//! heap and says nothing of where: only its first page is noted, and those are counted.
//!
//! The comparisons run on the submitting thread: a run with the switch does not measure
//! milliseconds. The time of the runs' own comparison is said, as the price a skip would pay.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// `LARP_FEED_REPEATS=1`, with the feed's plain path alone (`crate::heapfeed::plain`: the other
/// ones lay their writes by ticket, by rounds or in place).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_FEED_REPEATS");
        let on = asked && crate::heapfeed::plain();
        if asked {
            tracing::info!(
                target: "larp_gpu::host",
                on,
                asked,
                "LARP_FEED_REPEATS=1: what goes up to the fed graphics heap is compared with what went up to the same place before \
                 (measurement only)"
            );
        }
        on
    })
}

/// The kinds of announcement, as `crate::heapfeed::Event` numbers them.
const KINDS: [&str; 9] = [
    "cache write-backs",
    "the frame heaps' flip",
    "transient releases",
    "transient kicks",
    "retired transient pages",
    "the material constants",
    "the record pool",
    "instance lists",
    "writes of ours",
];

/// Frames after which a write of the card's no longer puts a page in doubt.
const CARD_FRAMES: u64 = 120;
/// A page of [`Model::card`].
const PAGE: usize = 64 << 10;
/// The pieces an announcement's equal bytes are counted in.
const LINE: usize = 64;
/// A declared write longer than this has no size of its own.
const UNSIZED: u64 = 16 << 20;

/// What the feed was told since the last send, in the order it took it: noted under the feed's lock.
#[derive(Default)]
pub(crate) struct Told {
    /// The kind of each small write staged, by its sequence.
    small: Vec<u8>,
    /// The larger copies: offset in the heap, bytes, kind (none: the first fill).
    large: Vec<(u64, Vec<u8>, Option<u8>)>,
}

static TOLD: Mutex<Told> = Mutex::new(Told { small: Vec::new(), large: Vec::new() });

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A larger copy of `bytes` to offset `at` was queued.
pub(crate) fn large(at: u64, bytes: Vec<u8>) {
    locked(&TOLD).large.push((at, bytes, None));
}

/// The range just taken was announced as `kind`; `small`: it was staged with the small writes.
pub(crate) fn said(kind: u8, small: bool) {
    let mut told = locked(&TOLD);
    if small {
        told.small.push(kind);
    } else if let Some(last) = told.large.last_mut() {
        last.2 = Some(kind);
    }
}

/// What was told since the last send. Called with the feed's lock held, as the send takes the writes.
pub(crate) fn taken() -> Option<Told> {
    on().then(|| std::mem::take(&mut *locked(&TOLD)))
}

/// Writes of the card's over the heap not yet put in the model: offset, length.
static CARD: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// The declared writes with no size of their own.
static CARD_UNSIZED: AtomicU64 = AtomicU64::new(0);

/// Shaders may write `len` bytes from offset `at` of the heap on.
pub(crate) fn card_wrote(at: u64, len: u64) {
    let len = if len > UNSIZED {
        CARD_UNSIZED.fetch_add(1, Ordering::Relaxed);
        1
    } else {
        len
    };
    locked(&CARD).push((at, len));
}

/// The heap's bytes as the sends laid them, and when the card last wrote each page.
#[derive(Default)]
struct Model {
    bytes: Vec<u8>,
    card: Vec<u64>,
}

/// What a write has in common with what lies there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Found {
    equal: bool,
    /// The bytes of it in whole or cut 64-byte lines of the heap that are equal.
    lines: u64,
}

impl Model {
    fn room(&mut self, end: usize) {
        if self.bytes.len() < end {
            self.bytes.resize(end, 0);
            self.card.resize(end.div_ceil(PAGE), 0);
        }
    }

    /// Whether `now` already lies at `at`.
    fn holds(&self, at: usize, now: &[u8]) -> bool {
        self.bytes.get(at..at + now.len()).is_some_and(|there| there == now)
    }

    fn found(&self, at: usize, now: &[u8]) -> Found {
        let Some(there) = self.bytes.get(at..at + now.len()) else { return Found::default() };
        if there == now {
            return Found { equal: true, lines: now.len() as u64 };
        }
        let mut lines = 0;
        let mut i = 0;
        while i < now.len() {
            let end = (i + LINE - (at + i) % LINE).min(now.len());
            if there[i..end] == now[i..end] {
                lines += (end - i) as u64;
            }
            i = end;
        }
        Found { equal: false, lines }
    }

    fn lay(&mut self, at: usize, now: &[u8]) {
        self.room(at + now.len());
        self.bytes[at..at + now.len()].copy_from_slice(now);
    }

    fn card_wrote(&mut self, at: usize, len: usize, frame: u64) {
        let pages = at / PAGE..(at + len.max(1)).div_ceil(PAGE);
        if let Some(pages) = self.card.get_mut(pages) {
            // (Frame 0 is "never".)
            pages.fill(frame.max(1));
        }
    }

    /// Whether the card wrote on a page of `[at, at + len)` in the last [`CARD_FRAMES`] frames.
    fn in_doubt(&self, at: usize, len: usize, frame: u64) -> bool {
        self.card
            .get(at / PAGE..(at + len.max(1)).div_ceil(PAGE))
            .is_some_and(|pages| pages.iter().any(|&f| f != 0 && f + CARD_FRAMES >= frame))
    }
}

/// How many copies `spans` (offset, length) join into where they touch or overlap.
fn joined(spans: &mut [(u64, u64)]) -> u64 {
    spans.sort_unstable();
    let mut runs = 0;
    let mut end: Option<u64> = None;
    for &(at, len) in spans.iter() {
        if end.is_none_or(|end| at > end) {
            runs += 1;
        }
        end = Some(end.map_or(at + len, |end| end.max(at + len)));
    }
    runs
}

#[derive(Default)]
struct Counts {
    sends: u64,
    /// The runs of small writes: how many, their bytes; equal ones, their bytes; of those in doubt.
    runs: [u64; 5],
    /// The runs left if the equal announcements were not taken.
    left: u64,
    /// By kind: announcements, bytes; equal ones, bytes; bytes in equal lines.
    kinds: [[u64; 5]; KINDS.len()],
    /// The larger copies, of all kinds: how many, bytes; equal ones, bytes.
    large: [u64; 4],
    compare_ns: u64,
}

#[derive(Default)]
struct State {
    model: Model,
    n: Counts,
    last: Option<(Instant, u64)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

impl State {
    fn announced(&mut self, kind: usize, at: u64, now: &[u8]) -> bool {
        let found = self.model.found(at as usize, now);
        self.model.lay(at as usize, now);
        let len = now.len() as u64;
        if let Some(k) = self.n.kinds.get_mut(kind) {
            k[0] += 1;
            k[1] += len;
            k[2] += u64::from(found.equal);
            k[3] += if found.equal { len } else { 0 };
            k[4] += found.lines;
        }
        found.equal
    }

    /// The runs (offset, bytes) a send copies, against what lies there.
    fn runs<'a>(&mut self, runs: impl Iterator<Item = (u64, &'a [u8])>, frame: u64) {
        for (at, now) in runs {
            let len = now.len() as u64;
            let equal = self.model.holds(at as usize, now);
            self.n.runs[0] += 1;
            self.n.runs[1] += len;
            if equal {
                self.n.runs[2] += 1;
                self.n.runs[3] += len;
                self.n.runs[4] += u64::from(self.model.in_doubt(at as usize, now.len(), frame));
            }
        }
    }

    /// The small writes (offset, bytes, kind), those that overlap in the order taken.
    fn small<'a>(&mut self, spans: impl Iterator<Item = (u64, &'a [u8], u8)>) {
        let mut rest = Vec::new();
        for (at, now, kind) in spans {
            if !self.announced(usize::from(kind), at, now) {
                rest.push((at, now.len() as u64));
            }
        }
        self.n.left += joined(&mut rest);
    }

    fn large(&mut self, copies: Vec<(u64, Vec<u8>, Option<u8>)>) {
        for (at, now, kind) in copies {
            let Some(kind) = kind else {
                // The first fill: what the rest is compared with.
                self.model.lay(at as usize, &now);
                continue;
            };
            let equal = self.announced(usize::from(kind), at, &now);
            let len = now.len() as u64;
            self.n.large[0] += 1;
            self.n.large[1] += len;
            self.n.large[2] += u64::from(equal);
            self.n.large[3] += if equal { len } else { 0 };
        }
    }
}

/// One send: `told` since the last one, the small writes as staged (`spans`: offset, where in
/// `bytes`, length, sequence) and the runs they became (offset, whether in `merged`, where, length).
/// The larger copies come behind them, as the send lays them.
pub(crate) fn sent(
    told: Told,
    spans: &[(u64, usize, usize, u64)],
    bytes: &[u8],
    runs: &[(u64, bool, usize, usize)],
    merged: &[u8],
) {
    let frame = crate::frame::current();
    let mut state = locked(&STATE);
    let state = state.get_or_insert_with(State::default);
    for (at, len) in std::mem::take(&mut *locked(&CARD)) {
        state.model.card_wrote(at as usize, len as usize, frame);
    }
    state.n.sends += 1;
    let from = Instant::now();
    state.runs(
        runs.iter().map(|&(at, m, off, len)| (at, if m { &merged[off..off + len] } else { &bytes[off..off + len] })),
        frame,
    );
    state.n.compare_ns += from.elapsed().as_nanos() as u64;
    let kind = |seq: u64| told.small.get(seq as usize).copied().unwrap_or(u8::MAX);
    state.small(spans.iter().map(|&(at, off, len, seq)| (at, &bytes[off..off + len], kind(seq))));
    state.large(told.large);
    due(state, frame);
}

/// How long between two reports.
const EVERY: std::time::Duration = std::time::Duration::from_secs(5);

fn due(state: &mut State, frame: u64) {
    let Some((at, from)) = state.last else {
        state.last = Some((Instant::now(), frame));
        state.n = Counts::default();
        return;
    };
    if frame == from || at.elapsed() < EVERY {
        return;
    }
    state.last = Some((Instant::now(), frame));
    let n = std::mem::take(&mut state.n);
    let line = line(&n, (frame - from) as f64, CARD_UNSIZED.swap(0, Ordering::Relaxed));
    tracing::info!(target: "larp_gpu::host", "{line}");
}

fn line(n: &Counts, frames: f64, unsized_writes: u64) -> String {
    let per = |v: u64| v as f64 / frames;
    let kb = |v: u64| v as f64 / 1e3 / frames;
    let share = |a: u64, b: u64| if b == 0 { 0.0 } else { 100.0 * a as f64 / b as f64 };
    let kinds: Vec<String> = KINDS
        .iter()
        .zip(&n.kinds)
        .filter(|(_, k)| k[0] > 0)
        .map(|(name, k)| {
            format!(
                "{name} {:.1} ({:.1} KB), equal {:.1}% of them and {:.1}% of the bytes, {:.1}% by 64-byte lines",
                per(k[0]),
                kb(k[1]),
                share(k[2], k[0]),
                share(k[3], k[1]),
                share(k[4], k[1])
            )
        })
        .collect();
    format!(
        "the fed graphics heap against what went up before (LARP_FEED_REPEATS), per frame over {frames:.0} frames: {:.1} sends; runs \
         of small writes {:.1} ({:.1} KB), equal to what lay there {:.1} ({:.1}%, {:.1} KB), of them on pages the card wrote in the \
         last {CARD_FRAMES} frames {:.1}; runs left with the equal announcements not taken {:.1}; larger copies {:.1} ({:.1} KB), \
         equal {:.1} ({:.1} KB); the runs' comparison {:.3} ms; card writes declared with no size {:.1}; the announcements by kind: {}",
        per(n.sends),
        per(n.runs[0]),
        kb(n.runs[1]),
        per(n.runs[2]),
        share(n.runs[2], n.runs[0]),
        kb(n.runs[3]),
        per(n.runs[4]),
        per(n.left),
        per(n.large[0]),
        kb(n.large[1]),
        per(n.large[2]),
        kb(n.large[3]),
        n.compare_ns as f64 / 1e6 / frames,
        per(unsized_writes),
        kinds.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_the_events() {
        use crate::heapfeed::Event;
        assert_eq!(KINDS[Event::WriteBack as usize], "cache write-backs");
        assert_eq!(KINDS[Event::Material as usize], "the material constants");
        assert_eq!(KINDS[Event::Layer as usize], "writes of ours");
        assert_eq!(Event::Layer as usize + 1, KINDS.len());
    }

    #[test]
    fn equal_bytes_are_told_whole_and_by_line() {
        let mut m = Model::default();
        m.lay(0, &[7; 256]);
        assert_eq!(m.found(10, &[7; 200]), Found { equal: true, lines: 200 });
        // One byte of the second line (64..128) differs: the rest of the lines are equal.
        let mut now = [7u8; 200];
        now[70 - 10] = 8;
        assert_eq!(m.found(10, &now), Found { equal: false, lines: 200 - 64 });
        // Past what was laid: nothing to compare with.
        assert_eq!(m.found(250, &[7; 20]), Found::default());
        assert!(!m.holds(250, &[7; 20]));
    }

    #[test]
    fn what_is_left_joins_where_it_touches() {
        assert_eq!(joined(&mut []), 0);
        assert_eq!(joined(&mut [(20, 10), (0, 10), (10, 5)]), 2);
        assert_eq!(joined(&mut [(0, 100), (10, 5), (100, 1), (102, 1)]), 2);
    }

    #[test]
    fn a_send_is_compared_before_it_is_laid() {
        let mut s = State::default();
        s.large(vec![(0, vec![1; 1024], None)]);
        assert_eq!(s.n.large, [0; 4], "the first fill is not counted");
        // The same bytes, then others at the same place, in one send: the run holds the later ones.
        s.runs([(0, &[2u8; 16][..]), (64, &[1u8; 16][..])].into_iter(), 1);
        assert_eq!(s.n.runs, [2, 32, 1, 16, 0]);
        s.small([(0, &[1u8; 16][..], 5), (0, &[2u8; 16][..], 5), (64, &[1u8; 16][..], 6)].into_iter());
        assert_eq!(s.n.kinds[5], [2, 32, 1, 16, 16]);
        assert_eq!(s.n.kinds[6], [1, 16, 1, 16, 16]);
        assert_eq!(s.n.left, 1);
        // The next send finds what this one laid.
        s.runs([(0, &[2u8; 16][..])].into_iter(), 2);
        assert_eq!(s.n.runs[2], 2);
        // A larger copy behind the small ones.
        s.large(vec![(0, vec![2; 16], Some(0)), (0, vec![3; 16], Some(0))]);
        assert_eq!(s.n.large, [2, 32, 1, 16]);
        assert!(s.model.holds(0, &[3; 16]));
    }

    #[test]
    fn a_page_the_card_wrote_is_in_doubt_for_a_while() {
        let mut m = Model::default();
        m.lay(0, &vec![0; 4 * PAGE]);
        m.card_wrote(PAGE + 5, PAGE, 10);
        assert!(!m.in_doubt(0, PAGE, 10));
        assert!(m.in_doubt(PAGE - 1, 2, 10) && m.in_doubt(2 * PAGE, 1, 10));
        assert!(!m.in_doubt(3 * PAGE, 8, 10));
        assert!(m.in_doubt(PAGE, 1, 10 + CARD_FRAMES) && !m.in_doubt(PAGE, 1, 11 + CARD_FRAMES));
    }

    #[test]
    fn the_line_says_shares_and_skips_silent_kinds() {
        let mut n = Counts::default();
        n.runs = [10, 1000, 4, 400, 1];
        n.kinds[5] = [10, 1000, 5, 500, 750];
        let l = line(&n, 2.0, 0);
        assert!(l.contains("equal to what lay there 2.0 (40.0%"), "{l}");
        assert!(l.contains("the material constants 5.0 (0.5 KB), equal 50.0% of them and 50.0% of the bytes, 75.0%"), "{l}");
        assert!(!l.contains("transient kicks"), "{l}");
    }
}
