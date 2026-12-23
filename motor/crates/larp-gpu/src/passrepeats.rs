// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente reuso exato (22/12/2026). Desenho e codigo nossos.
//
//! `LARP_PASS_REPEATS=1` (off unless given), measuring only: how many of a compute program's
//! executions could at all be the one of a frame before again.
//!
//! At each dispatch the inputs the CPU can see are read in three steps, each with the one before:
//! the group counts and every byte of the constant buffers the program names; the root constants;
//! the views (resources and addresses, not what lies in them). An execution counts as seen when the
//! same program had the same inputs in one of the last [`BEFORE`] frames.
//!
//! The first step is a **ceiling**: an execution whose constants changed cannot be left out, and
//! one whose constants are the same still can only if nothing wrote what it reads or what it wrote,
//! which is not told here. An indirect dispatch's group counts come from the card and are not seen;
//! neither is what a program reads by an index it computes. Milliseconds are not measured here
//! either: they are the program's in `LARP_CARD_TIMES_ALL`, times the share said here.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::descriptor::View;

/// `LARP_PASS_REPEATS=1`.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_PASS_REPEATS");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_PASS_REPEATS=1: the compute dispatches' constants and views are compared with the frames' before (measurement only)"
            );
        }
        on
    })
}

/// A dispatch is recorded on any thread, a few frames' starts apart at most.
const BEFORE: u64 = 2;
/// The most bytes read of one constant buffer, and those read of a root view with no size.
const MOST: usize = 64 << 10;
const NO_SIZE: usize = 256;

/// A running mix of words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mix(u64);

impl Mix {
    fn word(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(23) ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 ^= self.0 >> 29;
    }

    fn bytes(&mut self, b: &[u8]) {
        self.word(b.len() as u64);
        let mut chunks = b.chunks_exact(8);
        for c in &mut chunks {
            self.word(u64::from_le_bytes(c.try_into().unwrap_or_default()));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.word(u64::from_le_bytes(last));
        }
    }
}

/// What one dispatch reads, as far as the CPU sees it.
pub(crate) struct Inputs {
    constants: Mix,
    roots: Mix,
    views: Mix,
    bytes: u64,
    unread: u64,
    indirect: bool,
}

impl Inputs {
    /// A dispatch of `groups` groups; none: an indirect one.
    pub(crate) fn new(groups: Option<[u32; 3]>) -> Self {
        let mut constants = Mix(0x51_7C_C1_B7);
        for g in groups.unwrap_or_default() {
            constants.word(u64::from(g));
        }
        Self { constants, roots: Mix(1), views: Mix(2), bytes: 0, unread: 0, indirect: groups.is_none() }
    }

    /// The constant buffer of `size` bytes (0: not known) at title address `address`.
    pub(crate) fn buffer(&mut self, address: u64, size: u64) {
        let len = if size == 0 { NO_SIZE } else { (size as usize).min(MOST) };
        let mut b = vec![0u8; len];
        if crate::host::read_title(address as *const u8, &mut b) {
            self.bytes += len as u64;
            self.constants.bytes(&b);
        } else {
            self.unread += 1;
            self.constants.word(u64::MAX);
        }
    }

    pub(crate) fn root(&mut self, words: &[u32]) {
        self.roots.word(words.len() as u64);
        for &w in words {
            self.roots.word(u64::from(w));
        }
    }

    pub(crate) fn address(&mut self, address: u64) {
        self.views.word(address);
    }

    /// A view a table names: a constant buffer's bytes, any other's description.
    pub(crate) fn view(&mut self, view: &View) {
        let mut words = |tag: u64, w: &[u32]| {
            self.views.word(tag);
            w.iter().for_each(|&w| self.views.word(u64::from(w)));
        };
        match view {
            View::Constant(address, size) => {
                if *address != 0 && *size != 0 {
                    self.buffer(*address, u64::from(*size));
                }
            }
            View::Shader(r, d) => words(*r as u64, d.as_ref().map_or(&[], |d| d)),
            View::Unordered(r, counter, d) => {
                words(*r as u64, d.as_ref().map_or(&[], |d| d));
                self.views.word(*counter as u64);
            }
            View::Sampler(d) => words(3, d),
            View::ConsoleSampler(d) => words(4, d),
            View::Placed(unordered, r, d) => {
                words(5 + u64::from(*unordered), r);
                d.iter().for_each(|&w| self.views.word(u64::from(w)));
            }
        }
    }

    /// The three steps, each with the one before.
    fn steps(&self) -> [u64; 3] {
        let mut m = self.constants;
        let first = m.0;
        m.word(self.roots.0);
        let second = m.0;
        m.word(self.views.0);
        [first, second, m.0]
    }
}

/// The inputs one program had, by step: when last, and whether that was a repeat itself (what a
/// second execution with the same inputs in the same frame is then told).
#[derive(Default)]
struct Program {
    seen: [HashMap<u64, (u64, bool)>; 3],
    executions: u64,
    indirect: u64,
    same: [u64; 3],
}

impl Program {
    fn note(&mut self, steps: [u64; 3], indirect: bool, frame: u64) {
        self.executions += 1;
        self.indirect += u64::from(indirect);
        for ((seen, same), step) in self.seen.iter_mut().zip(&mut self.same).zip(steps) {
            let again = match seen.get(&step) {
                Some(&(last, again)) if last >= frame => again,
                Some(&(last, _)) => last + BEFORE >= frame,
                None => false,
            };
            seen.insert(step, (frame, again));
            *same += u64::from(again);
        }
    }

    /// The counts since the last report; what is too old to match is let go.
    fn turn(&mut self, frame: u64) -> [u64; 5] {
        for seen in &mut self.seen {
            seen.retain(|_, (last, _)| *last + BEFORE >= frame);
        }
        let [a, b, c] = std::mem::take(&mut self.same);
        [std::mem::take(&mut self.executions), std::mem::take(&mut self.indirect), a, b, c]
    }
}

#[derive(Default)]
struct State {
    programs: HashMap<String, Program>,
    last: Option<(Instant, u64)>,
    bytes: u64,
    unread: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// How long between two reports.
const EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// The compute program `hash` was dispatched with `inputs`.
pub(crate) fn note(hash: &str, inputs: &Inputs) {
    let frame = crate::frame::current();
    let line = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(State::default);
        if !state.programs.contains_key(hash) {
            state.programs.insert(hash.to_owned(), Program::default());
        }
        if let Some(p) = state.programs.get_mut(hash) {
            p.note(inputs.steps(), inputs.indirect, frame);
        }
        state.bytes += inputs.bytes;
        state.unread += inputs.unread;
        due(state, frame)
    };
    if let Some(line) = line {
        tracing::info!(target: "larp_gpu::host", "{line}");
    }
}

fn due(state: &mut State, frame: u64) -> Option<String> {
    let Some((at, from)) = state.last else {
        state.last = Some((Instant::now(), frame));
        return None;
    };
    if frame == from || at.elapsed() < EVERY {
        return None;
    }
    state.last = Some((Instant::now(), frame));
    let mut all: Vec<(String, [u64; 5])> =
        state.programs.iter_mut().map(|(h, p)| (h.clone(), p.turn(frame))).filter(|(_, n)| n[0] > 0).collect();
    all.sort_unstable();
    let (bytes, unread) = (std::mem::take(&mut state.bytes), std::mem::take(&mut state.unread));
    Some(line(&all, (frame - from) as f64, bytes, unread))
}

/// Executions a frame, of them indirect; then in % those seen before by constants, with the root
/// constants, with the views.
fn line(all: &[(String, [u64; 5])], frames: f64, bytes: u64, unread: u64) -> String {
    let said = |n: &[u64; 5]| {
        let part = |k: usize| 100.0 * n[k] as f64 / n[0].max(1) as f64;
        format!("{:.2} {:.2} {:.1} {:.1} {:.1}", n[0] as f64 / frames, n[1] as f64 / frames, part(2), part(3), part(4))
    };
    let mut sum = [0u64; 5];
    for (_, n) in all {
        sum.iter_mut().zip(n).for_each(|(s, n)| *s += n);
    }
    let each: Vec<String> = all.iter().map(|(h, n)| format!("{h} {}", said(n))).collect();
    format!(
        "the compute dispatches against the frames before (LARP_PASS_REPEATS), per frame over {frames:.0} frames, {} programs, {:.1} KB \
         of constants read, {:.2} buffers not readable; executions, indirect ones, then % seen by constants, with root constants, with \
         views: all {}; by program: {}",
        all.len(),
        bytes as f64 / 1e3 / frames,
        unread as f64 / frames,
        said(&sum),
        each.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(groups: u32, constant: u32, root: u32, resource: usize) -> [u64; 3] {
        let bytes = [constant; 5];
        let mut i = Inputs::new(Some([groups, 1, 1]));
        i.buffer(bytes.as_ptr() as u64, 20);
        i.root(&[root]);
        i.view(&View::Shader(resource, None));
        assert_eq!((i.bytes, i.unread), (20, 0));
        i.steps()
    }

    #[test]
    fn each_step_holds_the_ones_before() {
        let a = steps(8, 1, 2, 3);
        assert_eq!(a, steps(8, 1, 2, 3), "the bytes count, not where they lie");
        let b = steps(8, 1, 2, 4);
        assert!(a[0] == b[0] && a[1] == b[1] && a[2] != b[2]);
        let c = steps(8, 1, 9, 3);
        assert!(a[0] == c[0] && a[1] != c[1] && a[2] != c[2]);
        for other in [steps(8, 9, 2, 3), steps(9, 1, 2, 3)] {
            assert!(a.iter().zip(other).all(|(a, b)| *a != b));
        }
    }

    #[test]
    fn a_tail_and_its_zeros_are_told_apart() {
        let of = |b: &[u8]| {
            let mut m = Mix(0);
            m.bytes(b);
            m
        };
        assert_ne!(of(&[1, 2, 3]), of(&[1, 2, 3, 0]));
        assert_ne!(of(&[0; 8]), of(&[0; 16]));
        assert_eq!(of(&[5; 21]), of(&[5; 21]));
    }

    #[test]
    fn an_execution_is_seen_from_the_frames_before_and_not_from_its_own() {
        let mut p = Program::default();
        // Twice in the first frame: neither is a repeat.
        p.note([1, 1, 1], false, 10);
        p.note([1, 1, 1], false, 10);
        assert_eq!(p.same, [0; 3]);
        // Twice in the next: both are, by the first two steps.
        p.note([1, 1, 2], false, 11);
        p.note([1, 1, 2], true, 11);
        assert_eq!(p.same, [2, 2, 0]);
        // Three frames on: too long ago.
        p.note([1, 1, 2], false, 14);
        assert_eq!(p.same, [2, 2, 0]);
        assert_eq!(p.turn(14), [5, 1, 2, 2, 0]);
        assert_eq!(p.turn(17), [0; 5]);
        assert!(p.seen.iter().all(HashMap::is_empty));
    }

    #[test]
    fn the_line_says_every_program() {
        let l = line(&[("aa".to_owned(), [4, 0, 2, 1, 0]), ("bb".to_owned(), [4, 4, 4, 4, 4])], 2.0, 4000, 0);
        assert!(l.contains("all 4.00 2.00 75.0 62.5 50.0; by program: aa 2.00 0.00 50.0 25.0 0.0; bb 2.00 2.00 100.0 100.0 100.0"), "{l}");
    }
}
