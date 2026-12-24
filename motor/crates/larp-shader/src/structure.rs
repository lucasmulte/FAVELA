//! Control-flow structurisation (decision 0003): the program as one lane
//! runs it, without EXEC.
//!
//! Lane masks (EXEC, compare and carry results, the SGPRs they are saved
//! in) become per-lane booleans ([`Bools`]). A branch on a wave-wide test of
//! a mask (`s_cbranch_execz`, `vccz`, SCC of a mask operation) becomes a
//! branch on the lane's own bit: compiled code only skips work that lanes
//! outside the mask would not change, or tests a value that is the same in
//! every lane, so either way each lane can decide alone. A path-sensitive
//! pass then proves, for each vector instruction, that EXEC holds in every
//! lane that reaches it; what it cannot prove stays as the instruction's
//! guard, a per-lane `if` around it.
//!
//! The control-flow graph keeps its shape and must be reducible (DXIL's
//! only requirement). Helper lanes of a pixel shader count as live: on PC
//! their side effects are dropped too, and what they compute is only read
//! through derivatives and quad reads.
//!
//! A pixel program's kill is the exception to "each lane can decide alone"
//! ([`live_quad_sources`]): the console clears the killed lanes from its live
//! mask, leaves when no lane of the wave is live, and otherwise goes on in
//! whole-quad mode (`s_wqm` of the live mask into EXEC), so a killed lane of a
//! quad that still has a live lane runs on and its quad reads its values. The
//! lane's condition for leaving is that no lane of its quad is live
//! ([`Atom::QuadLive`]), not that its own bit is clear.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

use crate::ShaderError;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{EXEC, Exit, Inst, Program, Reg, VCC, Value};

/// A per-lane boolean: a node of [`Bools`]. Equal functions are equal nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bool(u32);

impl Bool {
    pub const FALSE: Bool = Bool(0);
    pub const TRUE: Bool = Bool(1);
}

/// What a variable of [`Bools`] stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Atom {
    /// The lane's bit of the compare or carry result in this VALU-written
    /// value, before EXEC masking.
    Lane(Value),
    /// An SCC value, the same in every lane.
    Uniform(Value),
    /// A lane mask joined at a block entry, by its low dword's phi.
    Phi(Value),
    /// `s_wqm` result: some lane of the quad is in the source mask.
    Quad(Value),
    /// Some lane of the quad has its bit of this mask value set: a pixel program's live
    /// mask after a kill, which `s_wqm` widens into EXEC ([`live_quad_sources`]). The
    /// branch that leaves where SCC of the kill says no lane is live is taken by the
    /// lanes of the quads without a live lane.
    QuadLive(Value),
    /// A mask the pass cannot see into (loaded, built from scalars, an
    /// EXEC write it does not follow): the lane's bit of the register pair
    /// as it is read where the mask is used, (low dword, high dword); in
    /// wave32 both are the one dword. Lanes 32-63 take theirs from the high
    /// dword, whichever instruction wrote it: the halves of a mask moved
    /// apart (two `s_mov_b32`, a parked pair restored as two scalars) are
    /// still the pair the use reads.
    Opaque(Value, Value),
    /// A constant mask other than all lanes or none.
    Constant(u64),
}

impl Atom {
    /// The values the atom's lane bit is read from: one, both dwords of an
    /// opaque mask, none for a constant.
    pub fn values(self) -> impl Iterator<Item = Value> {
        let (a, b) = match self {
            Atom::Lane(v) | Atom::Uniform(v) | Atom::Phi(v) | Atom::Quad(v) | Atom::QuadLive(v) => (Some(v), None),
            Atom::Opaque(lo, hi) => (Some(lo), (hi != lo).then_some(hi)),
            Atom::Constant(_) => (None, None),
        };
        a.into_iter().chain(b)
    }
}

/// Reduced ordered binary decision diagrams over [`Atom`]s.
#[derive(Debug, Clone)]
pub struct Bools {
    /// (variable, low, high); nodes 0 and 1 are the constants.
    nodes: Vec<(u32, Bool, Bool)>,
    unique: Map<(u32, Bool, Bool), Bool>,
    memo: Map<(Bool, Bool, Bool), Bool>,
    atoms: Vec<Atom>,
    /// Reverse-postorder index of the block that defines each atom.
    born: Vec<usize>,
    ids: Map<Atom, u32>,
//~ ray tracing
    overflow: bool,
    /// The nodes it may hold.
    limit: usize,
    /// When it stops taking nodes once it holds as many as the second, if ever
    /// ([`Self::until`]).
    deadline: Option<(Deadline, usize)>,
    /// Whether it overflowed for its deadline ([`Self::late`]).
    late: bool,
    /// The results its memo keeps at most ([`Self::remember`]).
    results: usize,
}
//~ was
//    overflow: bool,
//}
//~ end

/// The tables below have small integer keys; SipHash dominated run time.
type Map<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;
type Set<K> = HashSet<K, BuildHasherDefault<Fx>>;

/// FxHash's multiply-rotate step.
#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

const TERMINAL: u32 = u32::MAX;
const MAX_NODES: usize = 1 << 21;
//~ ray tracing
/// Nodes made between two looks at a table's deadline ([`Bools::until`]).
const DEADLINE_EVERY: usize = 1 << 16;

/// When a table's deadline passes ([`Bools::until`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Deadline {
    /// At an instant of the clock, whatever the thread got of the processor until then.
    Clock(std::time::Instant),
    /// Once the thread that makes the table has itself run for this long ([`thread_time`]):
    /// what the other threads take of the processor meanwhile does not count (FAVELA 23/12:
    /// the lane conditions of a program of many walks are made while every other program is
    /// translated beside them, and by the clock they ran out of time in some preparations and
    /// not in others, on the same machine). A thread whose time cannot be read is never late
    /// by it.
    Thread(std::time::Duration),
}

impl Deadline {
    fn past(self) -> bool {
        match self {
            Deadline::Clock(at) => std::time::Instant::now() >= at,
            Deadline::Thread(at) => thread_time().is_some_and(|ran| ran >= at),
        }
    }
}

impl From<std::time::Instant> for Deadline {
    fn from(at: std::time::Instant) -> Self {
        Deadline::Clock(at)
    }
}

/// For how long the calling thread has run, in its own code or the system's (the two times
/// `GetThreadTimes` gives, summed); `None` where it cannot be asked.
#[cfg(windows)]
pub(crate) fn thread_time() -> Option<std::time::Duration> {
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut core::ffi::c_void;
        fn GetThreadTimes(
            thread: *mut core::ffi::c_void,
            created: *mut FileTime,
            ended: *mut FileTime,
            system: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let (mut created, mut ended, mut system, mut user) =
        (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
    // SAFETY: the calling thread's pseudo-handle, and four times of the size the call writes.
    let ok = unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut ended, &mut system, &mut user) };
    if ok == 0 {
        return None;
    }
    // (in units of 100 ns)
    let ticks = |t: &FileTime| (u64::from(t.high) << 32) | u64::from(t.low);
    Some(std::time::Duration::from_nanos(ticks(&system).saturating_add(ticks(&user)).saturating_mul(100)))
}

#[cfg(not(windows))]
pub(crate) fn thread_time() -> Option<std::time::Duration> {
    None
}
//~ end
/// Case splits [`Bools::meet`] makes before it gives up.
const MAX_MEET: usize = 1 << 16;
/// Conditions [`Meets`] keeps; past that, they are searched anew.
const MAX_MEETS: usize = 1 << 18;

/// What [`Bools::meet`] found out about one [`Bools`], for its later calls:
/// the conditions no lane satisfies.
#[derive(Debug, Default)]
pub struct Meets {
    none: Set<Box<[u32]>>,
}

impl Bools {
    fn new() -> Self {
        Bools {
            nodes: vec![
                (TERMINAL, Bool::FALSE, Bool::FALSE),
                (TERMINAL, Bool::TRUE, Bool::TRUE),
            ],
            unique: Map::default(),
            memo: Map::default(),
            atoms: Vec::new(),
            born: Vec::new(),
            ids: Map::default(),
//~ ray tracing
            overflow: false,
            limit: MAX_NODES,
            deadline: None,
            late: false,
            results: usize::MAX,
//~ was
//            overflow: false,
//~ end
        }
    }

    /// An empty table that has a variable for each atom of `self`, a later atom nearer
    /// the root (here, it is the other way round).
    fn reversed(&self) -> Self {
        let mut b = Bools::new();
        b.atoms = self.atoms.iter().rev().copied().collect();
        b.born = self.born.iter().rev().copied().collect();
        b.ids = b.atoms.iter().enumerate().map(|(v, &a)| (a, v as u32)).collect();
        b
    }

    /// A table with the nodes and variables of `self`, without its memo of results.
    fn same_nodes(&self) -> Self {
        Bools {
            nodes: self.nodes.clone(),
            unique: self.unique.clone(),
            memo: Map::default(),
            atoms: self.atoms.clone(),
            born: self.born.clone(),
            ids: self.ids.clone(),
//~ ray tracing
            overflow: self.overflow,
            limit: self.limit,
            deadline: self.deadline,
            late: self.late,
            results: self.results,
//~ was
//            overflow: self.overflow,
//~ end
        }
    }

    /// `x`, a node of `other`, as a node here: its Shannon expansion rebuilt in this
    /// table's order, so the same function. `memo` holds the nodes of `other` this
    /// made before. Every atom of `other` has a variable here.
    fn import(&mut self, other: &Bools, x: Bool, memo: &mut Map<Bool, Bool>) -> Bool {
        self.import_bounded(other, x, memo, usize::MAX).unwrap_or(Bool::FALSE)
    }

    // Ported from larpcity/larp PR #5478 (GPL-3.0-or-later): per-call node budgets for
    // the reordered table, and lookups that make no node. Adapted for FAVELA to this
    // table's maps and its own limit and deadline.

    /// Bounded [`Self::import`]: `None` if building `x` would grow the nodes past `limit`,
    /// without setting `overflow` (unless the table's own limit is reached) or putting
    /// partial results in `memo`.
    fn import_bounded(&mut self, other: &Bools, x: Bool, memo: &mut Map<Bool, Bool>, limit: usize) -> Option<Bool> {
        if x == Bool::TRUE || x == Bool::FALSE {
            return Some(x);
        }
        if let Some(&r) = memo.get(&x) {
            return Some(r);
        }
        let (v, lo, hi) = other.nodes[x.0 as usize];
        let lo = self.import_bounded(other, lo, memo, limit)?;
        let hi = self.import_bounded(other, hi, memo, limit)?;
        let var = self.ids[&other.atoms[v as usize]];
        let var = self.mk_bounded(var, Bool::FALSE, Bool::TRUE, limit)?;
        let r = self.ite_bounded(var, hi, lo, limit)?;
        memo.insert(x, r);
        Some(r)
    }

    /// The number of nodes reachable from `b` but the constants (stopping at nodes where
    /// `is_cached` holds), at most `cap`.
    pub(crate) fn uncached_ops(&self, b: Bool, cap: usize, mut is_cached: impl FnMut(Bool) -> bool) -> usize {
        if cap == 0 || b == Bool::FALSE || b == Bool::TRUE || is_cached(b) {
            return 0;
        }
        let mut seen: Set<Bool> = Set::default();
        let mut stack = vec![b];
        let mut count = 0usize;
        while let Some(cur) = stack.pop() {
            if cur == Bool::FALSE || cur == Bool::TRUE || is_cached(cur) || !seen.insert(cur) {
                continue;
            }
            count += 1;
            if count >= cap {
                return cap;
            }
            let (v, lo, hi) = self.nodes[cur.0 as usize];
            if v != TERMINAL {
                stack.push(lo);
                stack.push(hi);
            }
        }
        count
    }

    /// The node `(v, lo, hi)` if the table has it, making none.
    fn lookup_mk(&self, v: u32, lo: Bool, hi: Bool) -> Option<Bool> {
        if lo == hi {
            return Some(lo);
        }
        self.unique.get(&(v, lo, hi)).copied()
    }

    /// The node of `!b` if the table already has it (looked for within 256 nodes),
    /// making none.
    pub(crate) fn lookup_not(&self, b: Bool) -> Option<Bool> {
        fn go(s: &Bools, b: Bool, memo: &mut Map<Bool, Bool>, budget: &mut usize) -> Option<Bool> {
            if b == Bool::FALSE {
                return Some(Bool::TRUE);
            }
            if b == Bool::TRUE {
                return Some(Bool::FALSE);
            }
            if let Some(&r) = memo.get(&b) {
                return Some(r);
            }
            if *budget == 0 {
                return None;
            }
            *budget -= 1;
            let (v, lo, hi) = s.nodes[b.0 as usize];
            let nlo = go(s, lo, memo, budget)?;
            let nhi = go(s, hi, memo, budget)?;
            let r = s.lookup_mk(v, nlo, nhi)?;
            memo.insert(b, r);
            Some(r)
        }
        let mut budget = 256usize;
        go(self, b, &mut Map::default(), &mut budget)
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn test_new() -> Self {
        Bools::new()
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn test_atom(&mut self, atom: Atom, born: usize) -> Bool {
        self.atom(atom, born)
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn test_ite(&mut self, f: Bool, g: Bool, h: Bool) -> Bool {
        self.ite(f, g, h)
    }

    /// The atom tested at the top of `b` and the results when it is false
    /// and true; `None` for the constants.
    pub fn node(&self, b: Bool) -> Option<(Atom, Bool, Bool)> {
        let (v, lo, hi) = self.nodes[b.0 as usize];
        (v != TERMINAL).then(|| (self.atoms[v as usize], lo, hi))
    }

    /// The atoms `b` depends on, in variable order.
    pub fn support(&self, b: Bool) -> Vec<Atom> {
        let mut vars = self.vars(b);
        vars.sort_unstable();
        vars.into_iter().map(|v| self.atoms[v as usize]).collect()
    }

    fn vars(&self, b: Bool) -> Vec<u32> {
        let (mut seen, mut vars, mut stack) = (Vec::new(), Vec::new(), vec![b]);
        while let Some(b) = stack.pop() {
            let (v, lo, hi) = self.nodes[b.0 as usize];
            if v == TERMINAL || seen.contains(&b) {
                continue;
            }
            seen.push(b);
            if !vars.contains(&v) {
                vars.push(v);
            }
            stack.extend([lo, hi]);
        }
        vars
    }

    fn atom(&mut self, atom: Atom, born: usize) -> Bool {
        let v = *self.ids.entry(atom).or_insert_with(|| {
            self.atoms.push(atom);
            self.born.push(born);
            (self.atoms.len() - 1) as u32
        });
        self.mk(v, Bool::FALSE, Bool::TRUE)
    }

    fn mk(&mut self, v: u32, lo: Bool, hi: Bool) -> Bool {
        self.mk_bounded(v, lo, hi, usize::MAX).unwrap_or(Bool::FALSE)
    }

    fn mk_bounded(&mut self, v: u32, lo: Bool, hi: Bool, budget: usize) -> Option<Bool> {
        if lo == hi {
            return Some(lo);
        }
        if let Some(&b) = self.unique.get(&(v, lo, hi)) {
            return Some(b);
        }
//~ ray tracing
        if self.nodes.len() >= self.limit || self.past_deadline(self.nodes.len()) {
//~ was
//        if self.nodes.len() >= MAX_NODES {
//~ end
            // The caller fails once it sees `overflow`.
            self.overflow = true;
            return None;
        }
        if self.nodes.len() >= budget {
            // (the call's own budget, larpcity/larp #5478: no `overflow`)
            return None;
        }
        let b = Bool(self.nodes.len() as u32);
        self.nodes.push((v, lo, hi));
        self.unique.insert((v, lo, hi), b);
        Some(b)
    }

    /// Cofactors of `b` for `v`, which is `b`'s top variable or above it.
    fn split(&self, b: Bool, v: u32) -> (Bool, Bool) {
        match self.nodes[b.0 as usize] {
            (bv, lo, hi) if bv == v => (lo, hi),
            _ => (b, b),
        }
    }

    fn ite(&mut self, f: Bool, g: Bool, h: Bool) -> Bool {
        self.ite_bounded(f, g, h, usize::MAX).unwrap_or(Bool::FALSE)
    }

    fn ite_bounded(&mut self, f: Bool, g: Bool, h: Bool, budget: usize) -> Option<Bool> {
        if f == Bool::TRUE || g == h {
            return Some(g);
        }
        if f == Bool::FALSE {
            return Some(h);
        }
        if (g, h) == (Bool::TRUE, Bool::FALSE) {
            return Some(f);
        }
        if let Some(&r) = self.memo.get(&(f, g, h)) {
            return Some(r);
        }
        let top = |b: Bool| self.nodes[b.0 as usize].0;
        let v = top(f).min(top(g)).min(top(h));
        let ((f0, f1), (g0, g1), (h0, h1)) = (self.split(f, v), self.split(g, v), self.split(h, v));
        let lo = self.ite_bounded(f0, g0, h0, budget)?;
        let hi = self.ite_bounded(f1, g1, h1, budget)?;
        let r = self.mk_bounded(v, lo, hi, budget)?;
//~ ray tracing
        // (a memo of more results than it may keep starts anew: it only saves work, the nodes
        // are the same; and work that makes no node still looks at the deadline)
        if self.memo.len() >= self.results {
            self.memo.clear();
        }
        if self.past_deadline(self.memo.len()) {
            self.overflow = true;
        }
        self.memo.insert((f, g, h), r);
//~ was
//        self.memo.insert((f, g, h), r);
//~ end
        Some(r)
    }

    pub(crate) fn and(&mut self, a: Bool, b: Bool) -> Bool {
        self.ite(a, b, Bool::FALSE)
    }

    pub(crate) fn or(&mut self, a: Bool, b: Bool) -> Bool {
        self.ite(a, Bool::TRUE, b)
    }

    pub(crate) fn not(&mut self, a: Bool) -> Bool {
        self.ite(a, Bool::FALSE, Bool::TRUE)
    }

    pub(crate) fn xor(&mut self, a: Bool, b: Bool) -> Bool {
        let nb = self.not(b);
        self.ite(a, nb, b)
    }

    /// Whether some lane can satisfy every `(b, holds)` of `all` at once:
    /// `b` where `holds`, its negation where not. Yes when the search grows
    /// too large to finish.
    pub fn meet(&self, all: &[(Bool, bool)]) -> bool {
        self.meet_seen(all, &mut Meets::default())
    }

    /// [`Self::meet`], which looks up in `seen` what earlier calls on these
    /// `Bools` found out and adds what it finds. Where `meet` answers that no
    /// lane satisfies them, so does this; it can also answer so where `meet`
    /// gives up.
    pub fn meet_seen(&self, all: &[(Bool, bool)], seen: &mut Meets) -> bool {
        self.meet_within(all, MAX_MEET, seen)
    }

    /// [`Self::meet_seen`] with `budget` case splits.
    fn meet_within(&self, all: &[(Bool, bool)], mut budget: usize, seen: &mut Meets) -> bool {
        let mut work = all
            .iter()
            .map(|&(b, holds)| b.0 << 1 | u32::from(holds))
            .collect();
        self.meet_in(0, &mut work, &mut budget, seen)
    }

    /// The search of [`Self::meet`] for the conditions `work[at..]` (a node
    /// doubled, plus one where it must hold), which it takes off `work`.
    ///
    /// The search is a case split on the top variable, and the cofactors of
    /// a few large functions come down to the same conditions over and over
    /// (a block's reach under a mask and under its negation share most of
    /// their nodes), so splitting each anew is exponential where the
    /// distinct conditions are few. `seen` keeps the conditions that no lane
    /// satisfies, and meeting one of them again costs nothing: the budget
    /// counts the splits this search makes, and it gives up only when the
    /// distinct conditions are that many. A search that splitting everything
    /// anew gives up for the paths through one large condition (a block's
    /// reach beside two small masks that exclude each other) finishes; and
    /// where splitting anew finds that no lane satisfies the conditions,
    /// this one finds the same.
    fn meet_in(
        &self,
        at: usize,
        work: &mut Vec<u32>,
        budget: &mut usize,
        seen: &mut Meets,
    ) -> bool {
        // Constants either fail or say nothing.
        let mut kept = at;
        for i in at..work.len() {
            let (b, holds) = (work[i] >> 1, work[i] & 1 != 0);
            if b > Bool::TRUE.0 {
                work[kept] = work[i];
                kept += 1;
            } else if (b == Bool::TRUE.0) != holds {
                work.truncate(at);
                return false;
            }
        }
        work.truncate(kept);
        if kept == at || *budget == 0 {
            work.truncate(at);
            return true;
        }
        // As a set: neither order nor repeats change the search.
        work[at..].sort_unstable();
        let mut end = at + 1;
        for i in at + 1..kept {
            if work[i] != work[end - 1] {
                work[end] = work[i];
                end += 1;
            }
        }
        work.truncate(end);
        if seen.none.contains(&work[at..]) {
            work.truncate(at);
            return false;
        }
        *budget -= 1;
        let top = |code: u32| self.nodes[(code >> 1) as usize].0;
        let v = work[at..].iter().map(|&c| top(c)).min().expect("not empty");
        let mut found = false;
        for value in [false, true] {
            for i in at..end {
                let (lo, hi) = self.split(Bool(work[i] >> 1), v);
                work.push((if value { hi } else { lo }).0 << 1 | work[i] & 1);
            }
            if self.meet_in(end, work, budget, seen) {
                found = true;
                break;
            }
        }
        if !found && seen.none.len() < MAX_MEETS {
            seen.none.insert(work[at..end].into());
        }
        work.truncate(at);
        found
    }

    pub(crate) fn implies(&mut self, a: Bool, b: Bool) -> bool {
        let nb = self.not(b);
        self.and(a, nb) == Bool::FALSE
    }

    /// `b` with every atom born at reverse-postorder index `from` or later
    /// existentially quantified: what still holds once those are redefined.
    fn forget(&mut self, b: Bool, from: usize, memo: &mut Map<Bool, Bool>) -> Bool {
        let (v, lo, hi) = self.nodes[b.0 as usize];
        if v == TERMINAL {
            return b;
        }
        if let Some(&r) = memo.get(&b) {
            return r;
        }
        let lo = self.forget(lo, from, memo);
        let hi = self.forget(hi, from, memo);
        let r = if self.born[v as usize] >= from {
            self.or(lo, hi)
        } else {
            self.mk(v, lo, hi)
        };
        memo.insert(b, r);
        r
    }

    fn restrict(&mut self, b: Bool, v: u32, value: bool, memo: &mut Map<Bool, Bool>) -> Bool {
        let (bv, lo, hi) = self.nodes[b.0 as usize];
        if bv == TERMINAL || bv > v {
            return b;
        }
        if bv == v {
            return if value { hi } else { lo };
        }
        if let Some(&r) = memo.get(&b) {
            return r;
        }
        let l = self.restrict(lo, v, value, memo);
        let h = self.restrict(hi, v, value, memo);
        let r = self.mk(bv, l, h);
        memo.insert(b, r);
        r
    }

    /// Whether more nodes were asked for than the table holds: every result since is wrong.
//~ ray tracing
    pub(crate) fn overflowed(&self) -> bool {
        self.overflow
    }

    /// Lets it hold `limit` nodes.
    pub(crate) fn allow(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// Has it, once it holds `from` nodes, take no more work from `at` on (an instant, or a
    /// [`Deadline`]): it overflows ([`Self::overflowed`]) at the first [`DEADLINE_EVERY`]th
    /// node or memo result made past both. Below `from` nodes it is as without a deadline.
    pub(crate) fn until(&mut self, at: impl Into<Deadline>, from: usize) {
        self.deadline = Some((at.into(), from));
    }

    /// Has its memo of results keep at most `results` of them (more: it starts anew).
    pub(crate) fn remember(&mut self, results: usize) {
        self.results = results;
    }

    /// Whether it overflowed because its deadline passed ([`Self::until`]), not for its nodes.
    pub(crate) fn late(&self) -> bool {
        self.late
    }

    /// The nodes it holds.
    pub(crate) fn size(&self) -> usize {
        self.nodes.len()
    }

    /// Whether a table with a deadline is past it, `n` the count of what is being made (nodes
    /// or memo results): looked at once every [`DEADLINE_EVERY`] of them, only once it holds
    /// the nodes the deadline starts from and has not overflowed for its nodes; for good once
    /// it was.
    fn past_deadline(&mut self, n: usize) -> bool {
        let Some((at, from)) = self.deadline else {
            return false;
        };
        if !self.late
            && !self.overflow
            && self.nodes.len() >= from
            && n % DEADLINE_EVERY == 0
            && at.past()
        {
            self.late = true;
        }
        self.late
    }
//~ was
//    pub(crate) fn overflowed(&self) -> bool {
//        self.overflow
//    }
//~ end

    /// The variable of `atom` as a boolean, if any function so far depends on it.
    pub(crate) fn var(&mut self, atom: Atom) -> Option<Bool> {
        let v = *self.ids.get(&atom)?;
        Some(self.mk(v, Bool::FALSE, Bool::TRUE))
    }

    /// `b` with the variable `var` (a [`Self::var`]) replaced by the function `f`.
    pub(crate) fn compose(&mut self, b: Bool, var: Bool, f: Bool) -> Bool {
        let v = self.nodes[var.0 as usize].0;
        if v == TERMINAL {
            return b;
        }
        let hi = self.restrict(b, v, true, &mut Map::default());
        let lo = self.restrict(b, v, false, &mut Map::default());
        self.ite(f, hi, lo)
    }

    /// `b` with every atom born at a reverse-postorder index for which `gone` holds
    /// existentially quantified: what still holds for some value of those atoms.
    pub(crate) fn forget_where(&mut self, b: Bool, gone: &dyn Fn(usize) -> bool) -> Bool {
        fn go(s: &mut Bools, b: Bool, gone: &dyn Fn(usize) -> bool, memo: &mut Map<Bool, Bool>) -> Bool {
            let (v, lo, hi) = s.nodes[b.0 as usize];
            if v == TERMINAL {
                return b;
            }
            if let Some(&r) = memo.get(&b) {
                return r;
            }
            let lo = go(s, lo, gone, memo);
            let hi = go(s, hi, gone, memo);
            let r = if gone(s.born[v as usize]) { s.or(lo, hi) } else { s.mk(v, lo, hi) };
            memo.insert(b, r);
            r
        }
        go(self, b, gone, &mut Map::default())
    }

    /// `f` in the lanes where `care` holds and whatever takes fewer nodes in the others (Coudert
    /// and Madre's restrict): over no atom `f` does not ask, and a constant where `care` decides
    /// `f` ([`Reordered::known`]). `memo` holds the results of one `limit`. `None` if it would
    /// grow the nodes past `limit` ([`Self::mk_bounded`]).
    fn within(&mut self, f: Bool, care: Bool, memo: &mut Map<(Bool, Bool), Bool>, limit: usize) -> Option<Bool> {
        let constant = |b: Bool| b == Bool::TRUE || b == Bool::FALSE;
        // (no lane at all: any function will do, `f` too)
        if constant(f) || constant(care) {
            return Some(f);
        }
        if f == care {
            return Some(Bool::TRUE);
        }
        if let Some(&r) = memo.get(&(f, care)) {
            return Some(r);
        }
        let ((v, f0, f1), (w, c0, c1)) = (self.nodes[f.0 as usize], self.nodes[care.0 as usize]);
        let r = if w < v {
            // an atom `f` does not ask above its first (a lane may have it either way)
            let either = self.ite_bounded(c0, Bool::TRUE, c1, limit)?;
            self.within(f, either, memo, limit)?
        } else {
            let (c0, c1) = if w == v { (c0, c1) } else { (care, care) };
            match (c0, c1) {
                // no lane has this atom clear (set): it is not asked
                (Bool::FALSE, _) => self.within(f1, c1, memo, limit)?,
                (_, Bool::FALSE) => self.within(f0, c0, memo, limit)?,
                _ => {
                    let lo = self.within(f0, c0, memo, limit)?;
                    let hi = self.within(f1, c1, memo, limit)?;
                    self.mk_bounded(v, lo, hi, limit)?
                }
            }
        };
        memo.insert((f, care), r);
        Some(r)
    }

    /// `b` with each atom that `known` decides replaced by its value.
    fn given(&mut self, mut b: Bool, known: Bool) -> Bool {
        for v in self.vars(b) {
            let x = self.mk(v, Bool::FALSE, Bool::TRUE);
            let nx = self.not(x);
            if self.implies(known, x) {
                b = self.restrict(b, v, true, &mut Map::default());
            } else if self.implies(known, nx) {
                b = self.restrict(b, v, false, &mut Map::default());
            }
        }
        b
    }
}

/// The lane booleans of a [`Bools`] in the opposite variable order, the latest atom at
/// the root: the form they are lowered to code from.
///
/// The structurisation creates a branch's condition after the conditions it is nested
/// in, and its table puts a later atom further from the root. A nested guard (its
/// parent's and one atom more) then tests that atom at the bottom of every path: it
/// shares no node with its parent's guard, and code made node by node repeats the whole
/// parent for each nested guard and each test of one. In this order the nested guard is
/// a node on the new atom whose other branch is the parent's guard itself, and its code
/// is the parent's and one instruction. A reduced ordered decision diagram is the
/// function under any variable order, so a guard imported here holds in the same lanes
/// (in diagnostics builds, [`Self::import`] imports each result back and checks that it
/// is the node it came from).
pub(crate) struct Reordered {
    b: Bools,
    /// The nodes of the structurisation's table imported so far, and theirs here.
    from: Map<Bool, Bool>,
    /// Nodes of `of` whose reordered BDD went past the call's node budget, by the budget
    /// tried: a call again with no larger budget gives up at once, making no node and
    /// setting no `overflow` (larpcity/larp #5478).
    rejected: Map<Bool, usize>,
    /// Diagnostics builds: a table with the structurisation's nodes, and the nodes of
    /// this one imported back into it.
    back: Option<(Bools, Map<Bool, Bool>)>,
    /// What [`Bools::within`] found, by function and care set.
    within: Map<(Bool, Bool), Bool>,
}

impl Reordered {
    /// An empty table over the atoms of `of`.
    pub(crate) fn new(of: &Bools) -> Self {
        Reordered {
            b: of.reversed(),
            from: Map::default(),
            rejected: Map::default(),
            back: None,
            within: Map::default(),
        }
    }

    /// `x`, a node of `of` (the table this was made for), as a node here; `None` if
    /// importing `x` goes past its node budget (four times its nodes in `of`, at least 64)
    /// or once this table is full.
    pub(crate) fn import(&mut self, of: &Bools, x: Bool) -> Option<Bool> {
        if x == Bool::TRUE || x == Bool::FALSE {
            return Some(x);
        }
        if let Some(&r) = self.from.get(&x) {
            return Some(r);
        }
        if self.b.overflowed() {
            return None;
        }
        let orig_nodes = of.uncached_ops(x, 512, |_| false);
        let budget = 64usize.max(orig_nodes.saturating_mul(4));
        if self.rejected.get(&x).is_some_and(|&tried| budget <= tried) {
            return None;
        }
        let limit = self.b.nodes.len().saturating_add(budget);
        let Some(r) = self.b.import_bounded(of, x, &mut self.from, limit) else {
            if !self.b.overflowed() {
                self.rejected.insert(x, budget);
            }
            return None;
        };
        if self.b.overflowed() {
            return None;
        }
        if cfg!(feature = "diagnostics") {
            let (back, memo) = self.back.get_or_insert_with(|| (of.same_nodes(), Map::default()));
            let again = back.import(&self.b, r, memo);
            // (a copy too full to finish proves nothing either way)
            assert!(
                back.overflowed() || again == x,
                "a lane boolean reordered for lowering is another function"
            );
        }
        Some(r)
    }

    /// What is left to ask of `x`, a node of this table, in the lanes where every one of `known`
    /// holds (nodes of `of`, the table this was made for; the second of a pair says whether the
    /// node or its opposite does): a function that is `x` in all of those lanes, over atoms `x`
    /// asks, of no more nodes than `x` that are not `made` already. `x` itself where that finds
    /// nothing smaller, or takes too many nodes to find. And how many of the nodes of each, `x`
    /// and what is given back, are still to make.
    ///
    /// The lane reached this code by a way of branches on the very atoms the mask is made of: at
    /// the end of a ladder of `s_andn2 exec, saved, exec` arms EXEC is "none of the tests before",
    /// a function of all of them, where the branches that led there have already said as much of
    /// the lane ([`Structured::reach`]). [`Bools::given`] drops an atom only where that settles it
    /// by itself.
    pub(crate) fn known(
        &mut self,
        of: &Bools,
        x: Bool,
        known: &[(Bool, bool)],
        made: impl Fn(Bool) -> bool,
    ) -> (Bool, [usize; 2]) {
        /// Nodes one call may add, nodes it counts to compare the two forms, and results kept.
        const ROOM: usize = 1 << 12;
        const COUNTED: usize = 1 << 10;
        const KEPT: usize = 1 << 18;
        if x == Bool::TRUE || x == Bool::FALSE || made(x) {
            return (x, [0, 0]);
        }
        let mut care = Bool::TRUE;
        for &(k, holds) in known {
            let Some(k) = self.import(of, k) else { continue };
            let limit = self.b.nodes.len().saturating_add(ROOM);
            let k = if holds { Some(k) } else { self.b.ite_bounded(k, Bool::FALSE, Bool::TRUE, limit) };
            let both = k.and_then(|k| self.b.ite_bounded(care, k, Bool::FALSE, limit));
            // (one that is too large to join is left out: fewer things known is weaker, not wrong)
            care = both.unwrap_or(care);
        }
        let whole = self.b.uncached_ops(x, COUNTED, &made);
        if self.within.len() > KEPT {
            self.within.clear();
        }
        let limit = self.b.nodes.len().saturating_add(ROOM);
        let Some(left) = self.b.within(x, care, &mut self.within, limit) else { return (x, [whole, whole]) };
        let few = self.b.uncached_ops(left, COUNTED, &made);
        if few <= whole { (left, [whole, few]) } else { (x, [whole, whole]) }
    }

    /// [`Bools::node`] of a node of this table.
    pub(crate) fn node(&self, b: Bool) -> Option<(Atom, Bool, Bool)> {
        self.b.node(b)
    }

    /// [`Bools::uncached_ops`] of a node of this table.
    pub(crate) fn uncached_ops(&self, b: Bool, cap: usize, is_cached: impl FnMut(Bool) -> bool) -> usize {
        self.b.uncached_ops(b, cap, is_cached)
    }
}

/// How a lane leaves a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneExit {
    Jump(usize),
    /// To `taken` in lanes where `when` holds. A condition over
    /// [`Atom::Uniform`]s only is a uniform branch.
    Branch {
        when: Bool,
        taken: usize,
        not_taken: usize,
    },
    End,
    Indirect,
}

/// A [`Program`] as one lane runs it: same blocks, per-lane branches.
#[derive(Debug, Clone)]
pub struct Structured {
    pub bools: Bools,
    /// Per block.
    pub exits: Vec<LaneExit>,
    /// Per block and instruction: the condition, beyond reaching it, under
    /// which a lane runs a vector instruction; `None` when reaching it is
    /// enough (lanes outside EXEC then never get there, so a VGPR write
    /// needs no old value). Always `None` for scalar instructions.
    pub guards: Vec<Vec<Option<Bool>>>,
    /// Per block: what holds in every lane that enters it (over forward
    /// edges; a loop header forgets what its loop redefines).
    pub reach: Vec<Bool>,
    /// The lane's bit of each lane-mask value, by its low dword's value.
    pub masks: HashMap<Value, Bool>,
    /// Exact Wave64 pairs for checking masks at their uses.
    paired_masks: Map<Key, Bool>,
    /// Wave64 masks: low dword's value by the high dword's.
    pub highs: HashMap<Value, Value>,
    /// Masks (low dwords) set only in lanes whose EXEC bit is set where
    /// they are written: every such lane reaches the writing block, so a
    /// ballot there gives the mask as data. No split low dword, as in
    /// `masks`.
    pub active: HashSet<Value>,
    /// Incoming lane boolean per predecessor edge (in block predecessor order)
    /// for each [`Atom::Phi`] id.
    pub phi_masks: HashMap<Value, Vec<Bool>>,
    /// Blocks whose closing branch the whole wave takes together ([`structure_wide`]): its
    /// `when` is still the lane's own bit; the wave goes by all of them.
    pub wide: HashSet<usize>,
    /// Per block closed by a branch on a lane mask: whether the console takes it when some
    /// lane's `when` holds (`true`) or when every lane's does (`false`).
    pub wave_any: Vec<Option<bool>>,
    /// SCC values a mask operation sets when some lane's bit of its result is set, with that
    /// lane bit: as data such an SCC is "some lane of the wave has it".
    pub scc_some: HashMap<Value, Bool>,
    /// Per block closed by an `s_cbranch_execz` a stripped form left out
    /// ([`crate::ir::left`]): the lane's own condition for it (its EXEC bit is clear there).
    /// The console's wave takes the branch when that holds in every lane.
    pub left: HashMap<usize, Bool>,
    /// Instructions (block, index) inside the region of such a branch whose EXEC is not
    /// known to hold only lanes that were in EXEC at the branch: a wave the console takes
    /// past the region must be kept from them by more than their guard.
    pub revived: HashSet<(usize, usize)>,
    /// Such branches (by block) whose region may hand on an EXEC with lanes that were not
    /// in EXEC at the branch: after the region a wave the console took past it would have
    /// lanes it does not have on the console.
    pub leaks: HashSet<usize>,
}

impl Structured {
    pub(crate) fn mask_bits(&self, low: Value, high: Option<Value>) -> Option<Bool> {
        match high {
            Some(high) => self.paired_masks.get(&(low, high)),
            None => self.masks.get(&low),
        }
        .copied()
    }
}

/// The mask values an `s_wqm` reads (low and high dwords): a pixel program's live mask,
/// whose quads go on in whole-quad mode. SCC of the mask operation that writes such a value
/// (`s_andn2 live, live, exec`, the kill) is "some lane is live", and the branch on it that
/// leaves when none is ([`Atom::QuadLive`]) is not the lane's own bit's to take: past it
/// the console's EXEC is `wqm(live)`, which holds the killed lanes of every quad with a
/// live lane. The quad reads (`ds_swizzle` and DPP quad permutations, derivatives) after
/// it take those lanes' values.
pub fn live_quad_sources(program: &Program) -> HashSet<Value> {
    let mut sources = HashSet::new();
    for inst in program.blocks.iter().flat_map(|b| &b.insts) {
        if inst.name().starts_with("s_wqm_b") {
            sources.extend(inst.reads.iter().filter(|r| matches!(r.0, Reg::S(_))).map(|r| r.1));
        }
    }
    sources
}

thread_local! {
    /// Off inside [`without_live_quads`].
    static LIVE_QUADS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// `f` with a pixel program's killed lanes leaving at the kill on their own bit, as every
/// lane-mask branch is taken ([`Atom::QuadLive`] not made): for a program whose form with
/// them going on with their quad does not translate.
pub fn without_live_quads<T>(f: impl FnOnce() -> T) -> T {
    crate::with_translation_setting(&LIVE_QUADS, false, f)
}

/// Builds the per-lane form of `program`.
pub fn structure(program: &Program) -> Result<Structured, ShaderError> {
    structure_wide(program, &HashSet::new())
}

/// [`structure`], with the branches that close the blocks of `wide` kept as the console has
/// them: one decision for the whole wave (`s_cbranch_execz` and `vccz`: taken when no lane's
/// bit is set; `execnz` and `vccnz`: when some lane's is; SCC of a mask operation likewise,
/// [`Structured::wave_any`]), which every lane follows. A lane
/// then learns nothing about its own bit from the way it went, so past such a branch EXEC
/// stays a guard on every vector instruction, as it is on the console. For a console wave
/// run as two host waves, which exchange that decision and can then meet (a group barrier)
/// inside the branch.
pub fn structure_wide(program: &Program, wide: &HashSet<usize>) -> Result<Structured, ShaderError> {
    let _zone = larp_tracy::zone!("shader: structurise");
    let mut l = Lanes::new(program)?;
    l.wide = wide.clone();
    loop {
        let execs = l.masks_in_order();
        let cond = l.paths()?;
        let (wrong, new_derived) = l.check_joins(&cond);
        if l.b.overflow {
            return Err(TOO_LARGE);
        }
        if wrong.is_empty() && new_derived.is_empty() {
            return l.finish(&execs, &cond);
        }
        l.unresolved.extend(wrong);
        l.derived_phis.extend(new_derived);
        l.reset();
    }
}

/// A lane mask by the values of its low and high dword (both the low one in
/// wave32).
type Key = (Value, Value);

struct Lanes<'a> {
    p: &'a Program,
    order: Vec<usize>,
    /// Reverse-postorder index per block.
    index: Vec<usize>,
    /// Per block, in predecessor order: (block, over its taken edge).
    incoming: Vec<Vec<(usize, bool)>>,
    /// Block and instruction index writing each value.
    defs: Map<Value, (usize, usize)>,
    /// Block and index of each phi value.
    phis: Map<Value, (usize, usize)>,
    /// Mask joins found wrong when resolved to a constant: atoms instead.
    unresolved: HashSet<Value>,
    /// Phi ids whose joins depend on EXEC or VALU results (including along
    /// back edges), carried across resets so their joins stay in `masks`.
    derived_phis: HashSet<Value>,
    b: Bools,
    /// Masks derived from EXEC and VALU results.
    masks: Map<Key, Bool>,
    /// Other values read as masks: constants, uniform selects, opaque ones.
    other: Map<Key, Bool>,
    /// Pairs read as masks that `mask` does not see: carry-ins, and pairs
    /// joins take over back edges.
    seen: Vec<Key>,
    /// For branches: SCC of a mask operation ("some lane is set") as the
    /// lane's own bit.
    scc_lane: Map<Value, Bool>,
    /// Joins resolved to a constant, to check once all edges are known.
    joins: Vec<Join>,
    /// [`Atom::Phi`] joins created in the current pass, resolved in
    /// `check_joins` and exported in `finish`.
    phi_joins: Vec<PhiJoin>,
    phi_join_ids: HashSet<Value>,
    /// Per block: what a lane knows on entry, over forward edges only.
    first: Vec<Bool>,
    /// Per block ending in a branch: when a lane takes it.
    when: Vec<Option<Bool>>,
    /// See [`Structured::active`].
    active: HashSet<Value>,
    /// See [`Structured::wide`].
    wide: HashSet<usize>,
    /// SCC values of [`Self::scc_lane`] that are set when EVERY lane's bit is (`s_cmp_eq` of
    /// two masks: "no lane differs"); the others are set when some lane's is.
    scc_every: HashSet<Value>,
    /// See [`Structured::wave_any`].
    wave_any: Vec<Option<bool>>,
    /// See [`Structured::left`].
    left: Vec<Option<Bool>>,
    /// [`live_quad_sources`]; empty inside [`without_live_quads`].
    quad_sources: HashSet<Value>,
    /// For branches: SCC of a kill ([`Atom::QuadLive`]), in place of [`Self::scc_lane`]'s.
    scc_quad: Map<Value, Bool>,
}

/// A mask join taken as `value` in every lane that reaches `block`: each
/// incoming mask held (or failed) on its edge.
struct Join {
    block: usize,
    /// The phi value naming the join.
    id: Value,
    value: bool,
    derived: bool,
    args: Vec<Key>,
}

/// A mask join represented as [`Atom::Phi`], whose incoming edge masks are
/// resolved once every block (including loop back edges) has been visited.
struct PhiJoin {
    block: usize,
    id: Value,
    derived: bool,
    args: Vec<Key>,
}

struct SopMasks {
    dst: Option<(Key, Bool)>,
    exec: Option<(Key, Bool)>,
    /// Some operand derives from EXEC or a VALU result.
    derived: bool,
    /// For branches: SCC ("result is not zero") per lane.
    scc: Option<Bool>,
}

const MAX_ROUNDS: usize = 256;

impl<'a> Lanes<'a> {
    fn new(p: &'a Program) -> Result<Self, ShaderError> {
        let blocks = &p.blocks;
        let order = crate::ir::reverse_postorder(blocks);
        let mut index = vec![usize::MAX; blocks.len()];
        for (i, &b) in order.iter().enumerate() {
            index[b] = i;
        }
        check_reducible(p, &order, &index)?;
        let mut incoming = vec![Vec::new(); blocks.len()];
        let (mut defs, mut phis) = (Map::default(), Map::default());
        for (b, block) in blocks.iter().enumerate() {
            for (k, s) in block.exit.successors().into_iter().enumerate() {
                incoming[s].push((b, k == 0));
            }
            for (i, phi) in block.phis.iter().enumerate() {
                phis.insert(phi.value, (b, i));
            }
            for (i, inst) in block.insts.iter().enumerate() {
                for &(_, v) in &inst.writes {
                    defs.insert(v, (b, i));
                }
            }
        }
        Ok(Lanes {
            p,
            order,
            index,
            incoming,
            defs,
            phis,
            unresolved: HashSet::new(),
            derived_phis: HashSet::new(),
            b: Bools::new(),
            masks: Map::default(),
            other: Map::default(),
            seen: Vec::new(),
            scc_lane: Map::default(),
            joins: Vec::new(),
            phi_joins: Vec::new(),
            phi_join_ids: HashSet::new(),
            first: vec![Bool::FALSE; blocks.len()],
            when: vec![None; blocks.len()],
            active: HashSet::new(),
            wide: HashSet::new(),
            scc_every: HashSet::new(),
            wave_any: vec![None; blocks.len()],
            left: vec![None; blocks.len()],
            quad_sources: if LIVE_QUADS.get() { live_quad_sources(p) } else { HashSet::new() },
            scc_quad: Map::default(),
        })
    }

    fn reset(&mut self) {
        self.b = Bools::new();
        self.masks.clear();
        self.other.clear();
        self.seen.clear();
        self.scc_lane.clear();
        self.scc_quad.clear();
        self.scc_every.clear();
        self.wave_any.fill(None);
        self.joins.clear();
        self.phi_joins.clear();
        self.phi_join_ids.clear();
        self.first.fill(Bool::FALSE);
        self.when.fill(None);
        self.left.fill(None);
        self.active.clear();
    }

    /// Lane masks, branch conditions and forward-edge knowledge, block by
    /// block in reverse postorder; returns EXEC at each instruction reading it.
    fn masks_in_order(&mut self) -> Vec<Vec<Option<Bool>>> {
        let p = self.p;
        let input = |reg| p.inputs.iter().find(|i| i.0 == reg).map(|i| i.1);
        if let Some(lo) = input(Reg::S(EXEC)) {
            let hi = if p.wave64 {
                input(Reg::S(EXEC + 1)).unwrap_or(lo)
            } else {
                lo
            };
            self.masks.insert((lo, hi), Bool::TRUE);
            self.active.insert(lo);
        }
        let mut execs: Vec<Vec<Option<Bool>>> =
            p.blocks.iter().map(|b| vec![None; b.insts.len()]).collect();
        for n in 0..self.order.len() {
            let b = self.order[n];
            let mut c = if n == 0 { Bool::TRUE } else { Bool::FALSE };
            for k in 0..self.incoming[b].len() {
                let (q, taken) = self.incoming[b][k];
                if self.index[q] < n {
                    let e = self.edge(self.first[q], q, taken);
                    c = self.b.or(c, e);
                }
            }
            self.first[b] = c;
            // EXEC joined at the block's entry holds the lanes that arrive.
            for phi in &p.blocks[b].phis {
                if phi.reg == Reg::S(EXEC) {
                    self.active.insert(phi.value);
                }
            }
            // EXEC where known in this block (read or written so far).
            let mut now = None;
            for (i, inst) in p.blocks[b].insts.iter().enumerate() {
                if inst.read(Reg::S(EXEC)).is_some() {
                    let e = self.exec(inst);
                    execs[b][i] = Some(e);
                    now = Some(e);
                }
                self.step(inst, now);
                if let Some(k) = self.key(|r| inst.write(r), EXEC) {
                    now = self.masks.get(&k).or(self.other.get(&k)).copied();
                }
            }
            if let Exit::Branch { .. } = p.blocks[b].exit
                && let Some(last) = p.blocks[b].insts.last()
            {
                self.when[b] = Some(self.branch(last));
                self.wave_any[b] = self.wave_kind(last);
            }
            // A branch a stripped form left out: the block only goes on, and the lane's
            // condition for it is kept beside the path conditions (it narrows no edge).
            if let Exit::Jump(_) = p.blocks[b].exit
                && let Some(last) = p.blocks[b].insts.last()
                && last.name() == "s_cbranch_execz"
            {
                self.left[b] = Some(self.branch(last));
            }
        }
        execs
    }

    /// `c` narrowed by the branch at the end of `q` towards one successor.
    fn edge(&mut self, c: Bool, q: usize, taken: bool) -> Bool {
        if self.wide.contains(&q) {
            // the wave's decision: it says nothing about this lane's own bit
            return c;
        }
        match self.when[q] {
            Some(w) if taken => self.b.and(c, w),
            Some(w) => {
                let nw = self.b.not(w);
                self.b.and(c, nw)
            }
            None => c,
        }
    }

    /// Joins whose constant fails on some edge, and joins that need another
    /// pass because a later edge turned out to derive from EXEC or VALU.
    fn check_joins(&mut self, cond: &[Bool]) -> (Vec<Value>, Vec<Value>) {
        let mut wrong = Vec::new();
        let mut new_derived = Vec::new();
        let mut seen_derived = HashSet::new();
        let mut j = 0;
        let mut p = 0;
        // Checking an argument can resolve another join; it is checked too.
        while j < self.joins.len() || p < self.phi_joins.len() {
            while j < self.joins.len() {
                let (block, id, value, was_derived) = (
                    self.joins[j].block,
                    self.joins[j].id,
                    self.joins[j].value,
                    self.joins[j].derived,
                );
                let mut failed = false;
                for (n, a) in self.joins[j].args.clone().into_iter().enumerate() {
                    let (q, taken) = self.incoming[block][n];
                    let e = self.edge(cond[q], q, taken);
                    let (mut m, d) = self.mask(a);
                    if !was_derived
                        && d
                        && !self.derived_phis.contains(&id)
                        && seen_derived.insert(id)
                    {
                        new_derived.push(id);
                    }
                    if !value {
                        m = self.b.not(m);
                    }
                    if !failed && !self.b.implies(e, m) {
                        wrong.push(id);
                        failed = true;
                    }
                }
                j += 1;
            }
            while p < self.phi_joins.len() {
                let (id, was_derived) = (self.phi_joins[p].id, self.phi_joins[p].derived);
                for a in self.phi_joins[p].args.clone() {
                    let (_, d) = self.mask(a);
                    if !was_derived
                        && d
                        && !self.derived_phis.contains(&id)
                        && seen_derived.insert(id)
                    {
                        new_derived.push(id);
                    }
                }
                p += 1;
            }
        }
        (wrong, new_derived)
    }

    fn finish(
        mut self,
        execs: &[Vec<Option<Bool>>],
        cond: &[Bool],
    ) -> Result<Structured, ShaderError> {
        let phi_joins = std::mem::take(&mut self.phi_joins);
        let mut phi_masks = HashMap::with_capacity(phi_joins.len());
        // (per joined mask: its block, and what each edge brings where the edge is taken;
        // only where a stripped form left a branch out)
        let sites = crate::ir::left(self.p);
        let mut joined: Vec<(Value, usize, Vec<Bool>)> = Vec::new();
        for pj in phi_joins {
            let mut brought = Vec::new();
            let incoming: Vec<Bool> = pj
                .args
                .into_iter()
                .enumerate()
                .map(|(n, a)| {
                    let (q, taken) = self.incoming[pj.block][n];
                    let e = self.edge(cond[q], q, taken);
                    let m = self.mask(a).0;
                    if !sites.is_empty() {
                        brought.push(self.b.and(m, e));
                    }
                    self.b.given(m, e)
                })
                .collect();
            if !sites.is_empty() {
                joined.push((pj.id, pj.block, brought));
            }
            phi_masks.insert(pj.id, incoming);
        }
        let blocks = &self.p.blocks;
        let b = &mut self.b;
        let guards = blocks
            .iter()
            .enumerate()
            .map(|(n, block)| {
                block
                    .insts
                    .iter()
                    .zip(&execs[n])
                    .map(|(inst, exec)| match (exec, &inst.fields) {
                        (None, _)
                        | (_, Fields::Sop { .. } | Fields::Sopp { .. } | Fields::Smem { .. }) => {
                            None
                        }
                        (&Some(e), _) if b.implies(cond[n], e) => None,
                        (&Some(e), _) => Some(b.given(e, cond[n])),
                    })
                    .collect()
            })
            .collect();
        let exits = blocks
            .iter()
            .enumerate()
            .map(|(n, block)| match block.exit {
                Exit::Jump(t) => LaneExit::Jump(t),
                Exit::End => LaneExit::End,
                Exit::Indirect => LaneExit::Indirect,
                Exit::Branch { taken, not_taken } => LaneExit::Branch {
                    when: b.given(self.when[n].unwrap_or(Bool::FALSE), cond[n]),
                    taken,
                    not_taken,
                },
            })
            .collect();
        if self.b.overflow {
            return Err(TOO_LARGE);
        }
        // Exports go by low dword. A low dword read with two high dwords
        // (one rewritten alone) names no one mask: it is left out, so
        // lowering refuses what reads it instead of taking the other
        // pair's lanes 32-63. Not where the low dword holds a number: see
        // the shortcut in `mask`.
        let (mut high, mut split) = (Map::default(), HashSet::new());
        let keys = self.masks.keys().chain(self.other.keys());
        for &(lo, hi) in keys.chain(&self.seen) {
            if *high.entry(lo).or_insert(hi) != hi {
                split.insert(lo);
            }
        }
        self.masks.retain(|k, _| !split.contains(&k.0));
        self.active.retain(|lo| !split.contains(lo));
        let mut left = HashMap::new();
        let mut revived = HashSet::new();
        let mut leaks = HashSet::new();
        for site in &sites {
            let Some(gone) = self.left[site.block] else { continue };
            let stayed = self.b.not(gone);
            // Masks joined inside the region (the lanes still in a loop, the lanes of
            // either arm of a branch) hold only lanes that stayed if every edge brings
            // only such lanes, taking the same of the other joins: the largest set of
            // joins for which that holds, found by dropping the ones that fail.
            let mut tame: Vec<usize> =
                (0..joined.len()).filter(|&j| site.region[joined[j].1]).collect();
            let mut known;
            loop {
                known = Bool::TRUE;
                for &j in &tame {
                    let born = self.index[joined[j].1];
                    let phi = self.b.atom(Atom::Phi(joined[j].0), born);
                    let not = self.b.not(phi);
                    let within = self.b.or(not, stayed);
                    known = self.b.and(known, within);
                }
                let before = tame.len();
                tame.retain(|&j| {
                    joined[j].2.iter().all(|&m| {
                        let m = self.b.and(m, known);
                        self.b.implies(m, stayed)
                    })
                });
                if tame.len() == before {
                    break;
                }
            }
            for x in (0..blocks.len()).filter(|&x| site.region[x]) {
                for (i, e) in execs[x].iter().enumerate() {
                    let &Some(e) = e else { continue };
                    let e = self.b.and(e, cond[x]);
                    let e = self.b.and(e, known);
                    if !self.b.implies(e, stayed) {
                        revived.insert((x, i));
                    }
                }
            }
            // EXEC as the region leaves it: joined after the region from one of its blocks, or
            // written in it and read after it. (A pair no instruction reads as a mask is no
            // one's EXEC.)
            let wave64 = self.p.wave64;
            let mut handed: Vec<(Key, Bool)> = Vec::new();
            for (t, block) in blocks.iter().enumerate().filter(|(t, _)| !site.region[*t]) {
                let arg = |reg: Reg, n: usize| block.phis.iter().find(|f| f.reg == reg).map(|f| f.args[n]);
                for n in 0..self.incoming[t].len() {
                    let (q, taken) = self.incoming[t][n];
                    if !site.region[q] {
                        continue;
                    }
                    let Some(lo) = arg(Reg::S(EXEC), n) else { continue };
                    let hi = if wave64 { arg(Reg::S(EXEC + 1), n).unwrap_or(lo) } else { lo };
                    let e = self.edge(cond[q], q, taken);
                    handed.push(((lo, hi), e));
                }
                for inst in &block.insts {
                    let Some(k) = self.key(|r| inst.read(r), EXEC) else { continue };
                    let made = self.defs.get(&k.0).or(self.phis.get(&k.0)).map(|d| d.0);
                    if made.is_some_and(|x| site.region[x]) {
                        handed.push((k, Bool::TRUE));
                    }
                }
            }
            for (k, e) in handed {
                let Some(&m) = self.masks.get(&k).or(self.other.get(&k)) else { continue };
                let m = self.b.and(m, e);
                let m = self.b.and(m, known);
                if !self.b.implies(m, stayed) {
                    leaks.insert(site.block);
                }
            }
            left.insert(site.block, self.b.given(gone, cond[site.block]));
        }
        if !sites.is_empty() && self.b.overflow {
            return Err(TOO_LARGE);
        }
        Ok(Structured {
            masks: self.masks.iter().map(|(&(lo, _), &m)| (lo, m)).collect(),
            highs: self
                .masks
                .keys()
                .filter(|(lo, hi)| lo != hi)
                .map(|&(lo, hi)| (hi, lo))
                .collect(),
            paired_masks: if self.p.wave64 { self.masks } else { Map::default() },
            active: self.active,
            wide: self.wide,
            wave_any: self.wave_any,
            scc_some: self
                .scc_lane
                .iter()
                .filter(|(scc, _)| !self.scc_every.contains(scc))
                .map(|(&scc, &m)| (scc, m))
                .collect(),
            phi_masks,
            left,
            revived,
            leaks,
            bools: self.b,
            exits,
            guards,
            reach: cond.to_vec(),
        })
    }

    fn key(&self, value: impl Fn(Reg) -> Option<Value>, code: u8) -> Option<Key> {
        let lo = value(Reg::S(code))?;
        let hi = if self.p.wave64 {
            value(Reg::S(code + 1))?
        } else {
            lo
        };
        Some((lo, hi))
    }

    fn born(&self, v: Value) -> usize {
        match (self.defs.get(&v), self.phis.get(&v)) {
            (Some(&(b, _)), _) | (_, Some(&(b, _))) => self.index[b],
            _ => 0,
        }
    }

    fn exec(&mut self, inst: &Inst) -> Bool {
        match self.key(|r| inst.read(r), EXEC) {
            Some(k) => self.mask(k).0,
            None => Bool::TRUE,
        }
    }

    /// The mask a value pair holds, and whether it derives from EXEC or a
    /// VALU result.
    fn mask(&mut self, k: Key) -> (Bool, bool) {
        if let Some(&m) = self.masks.get(&k) {
            return (m, true);
        }
        if let Some(&m) = self.other.get(&k) {
            return (m, false);
        }
        let p = self.p;
        let (m, derived) = match self.join(k) {
            Some(join) => join,
            None => {
                let (lo, hi) = (self.defs.get(&k.0).copied(), self.defs.get(&k.1).copied());
                let def = |d: Option<(usize, usize)>| d.map(|(b, i)| &p.blocks[b].insts[i]);
                let m = match (lo, hi) {
                    (Some(at), Some(hi)) if at == hi => def(lo)
                        .and_then(|i| self.sop(i))
                        .and_then(|r| r.dst)
                        .map(|d| d.1),
                    _ => None,
                };
                // What an EXEC write the pass does not follow leaves there.
                let exec_write = |d: Option<(usize, usize)>, v: Value| {
                    def(d).is_some_and(|i| {
                        i.write(Reg::S(EXEC)) == Some(v) || i.write(Reg::S(EXEC + 1)) == Some(v)
                    })
                };
                let derived = exec_write(lo, k.0) || exec_write(hi, k.1);
                // The atom holds both dwords as read here, so each lane
                // tests its own half however the two were written.
                let m = m.unwrap_or_else(|| {
                    let born = self.born(k.0).max(self.born(k.1));
                    self.b.atom(Atom::Opaque(k.0, k.1), born)
                });
                (m, derived)
            }
        };
        let cache = if derived {
            &mut self.masks
        } else {
            &mut self.other
        };
        cache.insert(k, m);
        (m, derived)
    }

    /// A mask joined by phis at a block entry, and whether a mask coming in
    /// on a forward edge derives from EXEC or a VALU result. Where every
    /// lane arriving so far has the incoming mask set (or clear), the join
    /// is that constant, for a lane can only read it after arriving.
    fn join(&mut self, k: Key) -> Option<(Bool, bool)> {
        let p = self.p;
        let (lo, hi) = (self.phis.get(&k.0).copied(), self.phis.get(&k.1).copied());
        let block = match (lo, hi) {
            (Some((a, _)), Some((b, _))) if a != b => return None,
            (Some((b, _)), _) | (_, Some((b, _))) => b,
            _ => return None,
        };
        let target = &p.blocks[block];
        let arg = |phi: Option<(usize, usize)>, own: Value, n: usize| {
            phi.map_or(own, |(_, i)| target.phis[i].args[n])
        };
        let args: Vec<Key> = (0..target.preds.len())
            .map(|n| (arg(lo, k.0, n), arg(hi, k.1, n)))
            .collect();
        let id = lo.map_or(k.1, |_| k.0);
        let mut derived = self.derived_phis.contains(&id);
        // (edge condition, mask) per forward edge; back edges come later.
        let mut forward = Vec::new();
        for (n, &a) in args.iter().enumerate() {
            let (q, taken) = self.incoming[block][n];
            if self.index[q] < self.index[block] {
                let (m, d) = self.mask(a);
                derived |= d;
                let e = self.edge(self.first[q], q, taken);
                forward.push((e, m));
            } else {
                self.seen.push(a);
            }
        }
        if forward.len() == args.len()
            && let Some(&(_, m)) = forward.first()
            && forward.iter().all(|f| f.1 == m)
        {
            return Some((m, derived));
        }
        if !self.unresolved.contains(&id) {
            for value in [true, false] {
                let b = &mut self.b;
                let holds = forward.iter().all(|&(e, m)| {
                    let m = if value { m } else { b.not(m) };
                    b.implies(e, m)
                });
                if holds {
                    self.joins.push(Join {
                        block,
                        id,
                        value,
                        derived,
                        args,
                    });
                    let m = if value { Bool::TRUE } else { Bool::FALSE };
                    return Some((m, derived));
                }
            }
        }
        if self.phi_join_ids.insert(id) {
            self.phi_joins.push(PhiJoin {
                block,
                id,
                derived,
                args,
            });
        }
        let born = self.index[block];
        Some((self.b.atom(Atom::Phi(id), born), derived))
    }

    fn operand(&mut self, inst: &Inst, op: &Operand) -> Option<(Bool, bool)> {
        let wave64 = self.p.wave64;
        let constant = |b: &mut Bools, v: u64| {
            let v = if wave64 { v } else { v & 0xFFFF_FFFF };
            match v {
                0 => Bool::FALSE,
                _ if v == u64::MAX >> (32 * u8::from(!wave64)) => Bool::TRUE,
                _ => b.atom(Atom::Constant(v), 0),
            }
        };
        Some(match *op {
            Operand::Scalar { code, .. } if code != NULL => {
                let k = self.key(|r| inst.read(r), code)?;
                self.mask(k)
            }
            Operand::Const(c @ 128..=208) => {
                let v = if c <= 192 {
                    i64::from(c) - 128
                } else {
                    192 - i64::from(c)
                };
                (constant(&mut self.b, v as u64), false)
            }
            Operand::Literal(x) => (constant(&mut self.b, u64::from(x)), false),
            _ => return None,
        })
    }

    /// Lane-mask meaning of a lane-width scalar operation.
    fn sop(&mut self, inst: &Inst) -> Option<SopMasks> {
        let Fields::Sop { dst, src, .. } = &inst.fields else {
            return None;
        };
        let width = if self.p.wave64 { "_b64" } else { "_b32" };
        let op = inst.name().strip_prefix("s_")?.strip_suffix(width)?;
        let dst = match dst {
            Some(Operand::Scalar { code, .. }) if *code != NULL => {
                self.key(|r| inst.write(r), *code)
            }
            _ => None,
        };
        let exec_out = self.key(|r| inst.write(r), EXEC);
        let (save, f) = match (op.strip_suffix("_saveexec"), op.strip_suffix("_wrexec")) {
            (Some(f), _) => (Some(true), f),
            (_, Some(f)) => (Some(false), f),
            _ => (None, op),
        };
        let mut derived = exec_out.is_some() || save.is_some();
        let mut arg = |n: usize, l: &mut Self| {
            let (m, d) = l.operand(inst, src.get(n)?)?;
            derived |= d;
            Some(m)
        };
        if let Some(saveexec) = save {
            let s = arg(0, self)?;
            let exec = self.exec(inst);
            let new = self.combine(f, s, exec)?;
            let saved = if saveexec { exec } else { new };
            return Some(SopMasks {
                dst: dst.map(|d| (d, saved)),
                exec: exec_out.map(|e| (e, new)),
                derived,
                scc: Some(new),
            });
        }
        let (result, scc) = match op {
            "mov" => (arg(0, self)?, None),
            "not" => {
                let a = arg(0, self)?;
                let r = self.b.not(a);
                (r, Some(r))
            }
            "wqm" => {
                let a = arg(0, self)?;
                let lo = dst.or(exec_out)?.0;
                let born = self.born(lo);
                let q = self.b.atom(Atom::Quad(lo), born);
                let r = self.b.or(a, q);
                (r, Some(r))
            }
            "cselect" => {
                let (a, c) = (arg(0, self)?, arg(1, self)?);
                let scc = inst.read(Reg::Scc)?;
                if self.clear_after_loop(scc) {
                    (c, None)
                } else {
                    let born = self.born(scc);
                    let u = self.b.atom(Atom::Uniform(scc), born);
                    (self.b.ite(u, a, c), None)
                }
            }
            _ => {
                let (a, c) = (arg(0, self)?, arg(1, self)?);
                let r = self.combine(op, a, c)?;
                (r, Some(r))
            }
        };
        Some(SopMasks {
            dst: dst.map(|d| (d, result)),
            exec: exec_out.map(|e| (e, result)),
            derived,
            scc,
        })
    }

    /// Whether SCC value `scc` is clear wherever it is read: the instruction before an
    /// `s_cbranch_execnz` that closes a loop wrote it as "the EXEC it leaves is not
    /// empty" (`s_andn2_wrexec`, say), and the wave leaves `do { .. } while (EXEC)`
    /// with EXEC empty. A read inside the loop or behind another way out of it sees a
    /// join of this value, not the value itself.
    fn clear_after_loop(&self, scc: Value) -> bool {
        let Some(&(b, i)) = self.defs.get(&scc) else {
            return false;
        };
        let block = &self.p.blocks[b];
        let (Some(writer), Some(last)) = (block.insts.get(i), block.insts.last()) else {
            return false;
        };
        let exec = writer.write(Reg::S(EXEC));
        let back = match block.exit {
            Exit::Branch { taken, .. } => self.index[taken] <= self.index[b],
            _ => false,
        };
        back && i + 2 == block.insts.len()
            && exec.is_some()
            && last.name() == "s_cbranch_execnz"
            && last.read(Reg::S(EXEC)) == exec
            && (!self.p.wave64 || last.read(Reg::S(EXEC + 1)) == writer.write(Reg::S(EXEC + 1)))
    }

    fn combine(&mut self, f: &str, a: Bool, c: Bool) -> Option<Bool> {
        let b = &mut self.b;
        Some(match f {
            "and" => b.and(a, c),
            "or" => b.or(a, c),
            "xor" => b.xor(a, c),
            "andn2" => {
                let nc = b.not(c);
                b.and(a, nc)
            }
            "orn2" => {
                let nc = b.not(c);
                b.or(a, nc)
            }
            "andn1" => {
                let na = b.not(a);
                b.and(na, c)
            }
            "orn1" => {
                let na = b.not(a);
                b.or(na, c)
            }
            "nand" => {
                let r = b.and(a, c);
                b.not(r)
            }
            "nor" => {
                let r = b.or(a, c);
                b.not(r)
            }
            "xnor" => {
                let r = b.xor(a, c);
                b.not(r)
            }
            _ => return None,
        })
    }

    /// Records the masks `inst` defines; `exec` is EXEC there, if known.
    fn step(&mut self, inst: &Inst, exec: Option<Bool>) {
        let name = inst.name();
        match &inst.fields {
            Fields::Sop { src, .. } => {
                let mut takes_mask = false;
                for s in src {
                    if let Operand::Scalar { code, .. } = *s
                        && code != NULL
                        && let Some(k) = self.key(|r| inst.read(r), code)
                    {
                        let phi = self.phis.contains_key(&k.0) || self.phis.contains_key(&k.1);
                        takes_mask |= self.masks.contains_key(&k) || phi && self.mask(k).1;
                    }
                }
                let touches_exec =
                    inst.write(Reg::S(EXEC)).is_some() || inst.read(Reg::S(EXEC)).is_some();
                if (takes_mask || touches_exec)
                    && let Some(r) = self.sop(inst).filter(|r| r.derived)
                {
                    for (k, m) in r.dst.into_iter().chain(r.exec) {
                        self.masks.insert(k, m);
                        // EXEC itself holds the lanes that run here.
                        if r.exec.is_some_and(|e| e.0 == k)
                            || exec.is_some_and(|e| self.b.implies(m, e))
                        {
                            self.active.insert(k.0);
                        }
                    }
                    if let (Some(scc), Some(m)) = (inst.write(Reg::Scc), r.scc) {
                        self.scc_lane.insert(scc, m);
                        // A kill: SCC is "the result is not zero", and `s_wqm` widens the
                        // result into EXEC past the branch on it.
                        if let (Some((k, d)), None) = (r.dst, r.exec)
                            && d == m
                            && self.quad_sources.contains(&k.0)
                        {
                            let born = self.born(k.0);
                            let q = self.b.atom(Atom::QuadLive(k.0), born);
                            self.scc_quad.insert(scc, q);
                        }
                    }
                }
                // `s_cmp_eq/lg` of a mask: "no lane differs" per lane.
                let width = if self.p.wave64 { "64" } else { "32" };
                if takes_mask
                    && let (Some(rest), Some(scc)) =
                        (name.strip_prefix("s_cmp_"), inst.write(Reg::Scc))
                    && rest
                        .strip_suffix(width)
                        .is_some_and(|r| r == "eq_u" || r == "lg_u")
                    && let [a, c] = &src[..]
                    && let (Some((a, _)), Some((c, _))) =
                        (self.operand(inst, a), self.operand(inst, c))
                {
                    let ne = self.b.xor(a, c);
                    let m = if rest.starts_with("eq") {
                        self.b.not(ne)
                    } else {
                        ne
                    };
                    self.scc_lane.insert(scc, m);
                    if rest.starts_with("eq") {
                        self.scc_every.insert(scc);
                    }
                }
                // `s_bcnt1` of a mask every running lane sees alike (EXEC under a scalar
                // condition, or EXEC itself): its SCC, "some lane is set", is each lane's own
                // bit. A branch on it then reads no ballot.
                if takes_mask
                    && name.starts_with("s_bcnt1_i32_b")
                    && let Some(scc) = inst.write(Reg::Scc)
                    && let [a] = &src[..]
                    && let Some((m, true)) = self.operand(inst, a)
                {
                    let e = exec.unwrap_or(Bool::TRUE);
                    let own = self.b.given(m, e);
                    if self.b.implies(m, e)
                        && self.b.support(own).iter().all(|a| matches!(a, Atom::Uniform(_)))
                    {
                        self.scc_lane.insert(scc, own);
                    }
                }
            }
            Fields::Valu(v) => {
                let exec = self.exec(inst);
                let lane = |l: &mut Self, k: Key| {
                    let born = l.born(k.0);
                    let a = l.b.atom(Atom::Lane(k.0), born);
                    let m = l.b.and(exec, a);
                    l.masks.insert(k, m);
                    l.active.insert(k.0);
                };
                // A select reads a mask nothing else may: a join of compare
                // results is resolved here, as for EXEC. A carry-in is only
                // recorded for `finish`: resolving its join would turn a
                // refusal into a per-lane phi, wrong after a divergent branch.
                if (name == "v_cndmask_b32" || name.contains("_co_ci_"))
                    && let Some(&Operand::Scalar { code, .. }) = v.src.get(2)
                    && code != NULL
                    && let Some(k) = self.key(|r| inst.read(r), code)
                {
                    if name == "v_cndmask_b32" {
                        self.mask(k);
                    } else {
                        self.seen.push(k);
                    }
                }
                if matches!(name, "v_div_fmas_f32" | "v_div_fmas_f64")
                    && let Some(k) = self.key(|r| inst.read(r), VCC)
                {
                    self.mask(k);
                }
                if name.starts_with("v_cmpx") {
                    if let Some(k) = self.key(|r| inst.write(r), EXEC) {
                        lane(self, k);
                    }
                } else {
                    let compare = v.dst.filter(|_| name.starts_with("v_cmp"));
                    for op in compare.iter().chain(&v.carry) {
                        if let Operand::Scalar { code, .. } = *op
                            && let Some(k) = self.key(|r| inst.write(r), code)
                        {
                            lane(self, k);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The per-lane condition under which a block's closing branch is taken.
    /// How the console decides the branch `inst` on a lane mask, in terms of the lanes' own
    /// `when` ([`Self::branch`]): taken when some lane's holds (`true`) or when every lane's
    /// does (`false`). `execnz`/`vccnz` ask for some set bit, `execz`/`vccz` for none; SCC
    /// of a mask operation is "some lane's bit is set", SCC of `s_cmp_eq` of two masks is
    /// "every lane's is" ([`Self::scc_every`]), and `scc0` branches on the opposite. None
    /// for a branch on a scalar condition.
    fn wave_kind(&self, inst: &Inst) -> Option<bool> {
        match inst.name() {
            "s_cbranch_execnz" | "s_cbranch_vccnz" => Some(true),
            "s_cbranch_execz" | "s_cbranch_vccz" => Some(false),
            n @ ("s_cbranch_scc0" | "s_cbranch_scc1") => {
                let scc = inst.read(Reg::Scc)?;
                self.scc_lane.get(&scc)?;
                // set: SCC is 1 when some lane's bit is set (every lane's, for a compare)
                let every = self.scc_every.contains(&scc);
                Some((n == "s_cbranch_scc1") != every)
            }
            _ => None,
        }
    }

    fn branch(&mut self, inst: &Inst) -> Bool {
        let exec = self.exec(inst);
        match inst.name() {
            "s_cbranch_execz" => self.b.not(exec),
            "s_cbranch_execnz" => exec,
            n @ ("s_cbranch_vccz" | "s_cbranch_vccnz") => {
                let vcc = match self.key(|r| inst.read(r), VCC) {
                    Some(k) => self.mask(k).0,
                    None => Bool::FALSE,
                };
                let any = self.b.and(vcc, exec);
                if n.ends_with("nz") {
                    any
                } else {
                    self.b.not(any)
                }
            }
            n => {
                let Some(scc) = inst.read(Reg::Scc) else {
                    return Bool::FALSE;
                };
                let set = match self.scc_quad.get(&scc).or(self.scc_lane.get(&scc)) {
                    Some(&m) => m,
                    None => {
                        let born = self.born(scc);
                        self.b.atom(Atom::Uniform(scc), born)
                    }
                };
                if n == "s_cbranch_scc1" {
                    set
                } else {
                    self.b.not(set)
                }
            }
        }
    }

    /// What a lane knows on entering each block, to a fixpoint. A loop
    /// header forgets what the back edge says about atoms the loop redefines.
    fn paths(&mut self) -> Result<Vec<Bool>, ShaderError> {
        let n = self.p.blocks.len();
        let mut cond = vec![Bool::FALSE; n];
        if let Some(&entry) = self.order.first() {
            cond[entry] = Bool::TRUE;
        }
        for _ in 0..MAX_ROUNDS {
            let mut changed = false;
            for i in 1..self.order.len() {
                let s = self.order[i];
                let mut c = Bool::FALSE;
                for k in 0..self.incoming[s].len() {
                    let (q, taken) = self.incoming[s][k];
                    let mut e = self.edge(cond[q], q, taken);
                    if i <= self.index[q] {
                        e = self.b.forget(e, i, &mut Map::default());
                    }
                    c = self.b.or(c, e);
                }
                if c != cond[s] {
                    cond[s] = c;
                    changed = true;
                }
            }
            if self.b.overflow {
                return Err(TOO_LARGE);
            }
            if !changed {
                return Ok(cond);
            }
        }
        Err(ShaderError::Isa {
            offset: 0,
            reason: "lane conditions do not settle",
        })
    }
}

const TOO_LARGE: ShaderError = ShaderError::Isa {
    offset: 0,
    reason: "lane conditions too large",
};

/// `ir::build` splits irreducible loops; checked again because everything
/// here assumes a reducible graph.
fn check_reducible(p: &Program, order: &[usize], index: &[usize]) -> Result<(), ShaderError> {
    match crate::ir::irreducible_edge(&p.blocks, order, index) {
        Some((from, _)) => Err(ShaderError::Unsupported {
            offset: p.blocks[from].offset,
            what: "irreducible control flow",
        }),
        None => Ok(()),
    }
}
//~ ray tracing

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// `n` distinct nodes, each its own variable.
    fn fill(b: &mut Bools, n: u32) {
        for v in 0..n {
            b.mk(v, Bool::FALSE, Bool::TRUE);
        }
    }

    /// A table past its deadline overflows at the next [`DEADLINE_EVERY`]th node, and for good;
    /// one without a deadline, or before it, does not.
    #[test]
    fn a_deadline_overflows_the_table() {
        let mut b = Bools::new();
        b.allow(1 << 24);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(!b.overflowed() && !b.late(), "no deadline");

        let mut b = Bools::new();
        b.allow(1 << 24);
        b.until(Instant::now() + Duration::from_secs(3600), 0);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(!b.overflowed(), "before the deadline");

        let mut b = Bools::new();
        b.allow(1 << 24);
        b.until(Instant::now(), 0);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(b.overflowed() && b.late(), "past the deadline");
        // (it stops at the first look, and takes no node after)
        assert_eq!(b.size(), DEADLINE_EVERY);
        assert_eq!(b.mk(u32::MAX - 1, Bool::FALSE, Bool::TRUE), Bool::FALSE);
        assert_eq!(b.size(), DEADLINE_EVERY);
        // (a copy keeps it)
        assert!(b.same_nodes().late());
    }

    /// A deadline of the thread's own time (FAVELA 23/12) passes once the thread has run that
    /// long, and not before; where the thread's time cannot be asked, never.
    #[test]
    fn a_deadline_of_the_threads_own_time() {
        let Some(ran) = thread_time() else {
            let mut b = Bools::new();
            b.allow(1 << 24);
            b.until(Deadline::Thread(Duration::ZERO), 0);
            fill(&mut b, 3 * DEADLINE_EVERY as u32);
            assert!(!b.overflowed() && !b.late(), "no thread time: never late");
            return;
        };
        // (the time goes forward as the thread works)
        let mut spin = 0u64;
        while thread_time().is_some_and(|t| t == ran) {
            spin = spin.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            std::hint::black_box(spin);
        }
        assert!(thread_time().unwrap() > ran);

        let mut b = Bools::new();
        b.allow(1 << 24);
        b.until(Deadline::Thread(ran + Duration::from_secs(3600)), 0);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(!b.overflowed(), "before the deadline");

        let mut b = Bools::new();
        b.allow(1 << 24);
        b.until(Deadline::Thread(ran), 0);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(b.overflowed() && b.late(), "past the deadline");
        assert_eq!(b.size(), DEADLINE_EVERY);
        // (an instant is still taken, as the clock's)
        let now = Instant::now();
        assert_eq!(Deadline::from(now), Deadline::Clock(now));
    }

    /// A deadline counts only once the table holds the nodes it starts from: below them a table
    /// past it is as one without (so a program that fits the old room is as before).
    #[test]
    fn a_deadline_waits_for_its_nodes() {
        let mut b = Bools::new();
        b.allow(1 << 24);
        b.until(Instant::now(), 1 << 24);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(!b.overflowed() && !b.late(), "below the nodes it starts from");
        assert_eq!(b.size(), 2 + 3 * DEADLINE_EVERY);

        let mut b = Bools::new();
        b.allow(1 << 24);
        b.until(Instant::now(), 2 * DEADLINE_EVERY);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(b.overflowed() && b.late(), "past them");
        assert_eq!(b.size(), 2 * DEADLINE_EVERY);
    }

    /// Work that makes no node (results already in the table) looks at the deadline too, at
    /// every [`DEADLINE_EVERY`]th result its memo keeps.
    #[test]
    fn a_deadline_stops_work_without_new_nodes() {
        let mut b = Bools::new();
        b.allow(1 << 24);
        let n = DEADLINE_EVERY as u32;
        let not: Vec<Bool> = (0..n)
            .map(|v| {
                let x = b.mk(v, Bool::FALSE, Bool::TRUE);
                b.not(x)
            })
            .collect();
        let size = b.size();
        b.until(Instant::now(), 0);
        for (v, &x) in not.iter().enumerate() {
            // (not not x: x, a node it has)
            let r = b.not(x);
            if b.overflowed() {
                break;
            }
            assert_eq!(r, b.mk(v as u32, Bool::FALSE, Bool::TRUE));
        }
        assert!(b.overflowed() && b.late());
        assert_eq!(b.size(), size);
    }

    /// A table that fills up overflows as before, and is not late, even once past its deadline.
    #[test]
    fn a_full_table_is_not_late() {
        let mut b = Bools::new();
        b.allow(1000);
        b.until(Instant::now() + Duration::from_secs(3600), 0);
        fill(&mut b, 2000);
        assert!(b.overflowed() && !b.late());
        assert_eq!(b.size(), 1000);

        let mut b = Bools::new();
        b.allow(1000);
        fill(&mut b, 2000);
        b.until(Instant::now(), 0);
        fill(&mut b, 3 * DEADLINE_EVERY as u32);
        assert!(b.overflowed() && !b.late());
    }

    /// A memo that may keep few results makes the same nodes, and keeps no more than it may.
    #[test]
    fn a_small_memo_makes_the_same_nodes() {
        let build = |b: &mut Bools| {
            let x: Vec<Bool> = (0..48).map(|v| b.mk(v, Bool::FALSE, Bool::TRUE)).collect();
            let mut out = Vec::new();
            for round in 0..3 {
                let mut acc = Bool::FALSE;
                for w in x.windows(3) {
                    let t = b.and(w[0], w[(round + 1) % 3]);
                    let t = b.or(t, w[2]);
                    let nw = b.not(w[round % 3]);
                    let u = b.and(acc, nw);
                    acc = b.or(u, t);
                    out.push(acc);
                }
            }
            out
        };
        let mut all = Bools::new();
        all.allow(1 << 24);
        let mut few = Bools::new();
        few.allow(1 << 24);
        few.remember(8);
        assert_eq!(build(&mut all), build(&mut few));
        assert_eq!(all.nodes, few.nodes);
        assert!(few.memo.len() <= 8 && all.memo.len() > 8, "{} {}", few.memo.len(), all.memo.len());
        assert!(!few.overflowed() && !all.overflowed());
    }
}
//~ end

/// `LARP_MASK_BY_PATH`: what is left to ask of a lane boolean ([`Reordered::known`]).
#[cfg(test)]
mod known_tests {
    use super::*;

    /// Functions of five atoms, made at random, against each other as care sets: `within` is `f`
    /// where `care` holds, asks no atom `f` does not, and is the constant where `care` decides.
    #[test]
    fn what_is_left_of_a_function_is_the_function_where_it_is_asked() {
        const N: u32 = 5;
        let mut b = Bools::new();
        let vars: Vec<Bool> = (0..N).map(|n| b.atom(Atom::Lane(Value(n)), n as usize)).collect();
        // the value of `x` for the lane whose atoms are the bits of `bits`
        fn value(b: &Bools, x: Bool, bits: u32) -> bool {
            match b.node(x) {
                None => x == Bool::TRUE,
                Some((Atom::Lane(v), lo, hi)) => value(b, if bits >> v.0 & 1 != 0 { hi } else { lo }, bits),
                Some(_) => unreachable!(),
            }
        }
        // functions made at random of the atoms
        let mut seed = 0x9E37_79B9u32;
        let mut next = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % n
        };
        let mut all = vars.clone();
        for _ in 0..400 {
            let (x, y) = (all[next(all.len() as u32) as usize], all[next(all.len() as u32) as usize]);
            let r = match next(4) {
                0 => b.and(x, y),
                1 => b.or(x, y),
                2 => b.xor(x, y),
                _ => b.not(x),
            };
            all.push(r);
        }
        let (mut smaller, mut constants) = (0, 0);
        for _ in 0..4000 {
            let (f, care) = (all[next(all.len() as u32) as usize], all[next(all.len() as u32) as usize]);
            let r = b.within(f, care, &mut Map::default(), usize::MAX).expect("no limit");
            for bits in 0..1 << N {
                if value(&b, care, bits) {
                    assert_eq!(value(&b, r, bits), value(&b, f, bits), "f {f:?} care {care:?} lane {bits:#x}");
                }
            }
            let asked = b.support(f);
            assert!(b.support(r).iter().all(|a| asked.contains(a)), "another atom asked");
            if care != Bool::FALSE {
                let nf = b.not(f);
                if b.implies(care, f) {
                    assert_eq!(r, Bool::TRUE);
                    constants += 1;
                } else if b.implies(care, nf) {
                    assert_eq!(r, Bool::FALSE);
                    constants += 1;
                }
            }
            smaller += usize::from(b.uncached_ops(r, 99, |_| false) < b.uncached_ops(f, 99, |_| false));
        }
        assert!(smaller > 200 && constants > 200, "{smaller} smaller, {constants} settled: the test says little");
    }

    /// The end of a ladder of arms: EXEC there asks one thing, the last test, and nothing of the
    /// ones the lane already failed on its way. (A ladder of `n` arms takes some `2 * n * n` nodes on
    /// its way into the other order, and past four of them that is more than one mask may take: a
    /// longer one is lowered as the structurisation has it, with `LARP_MASK_BY_PATH` too.)
    #[test]
    fn a_ladders_last_arm_asks_only_its_own_test() {
        const ARMS: u32 = 4;
        let ladder = |arms: u32| {
            let mut of = Bools::new();
            // each arm is taken where two compares hold; past it a lane has failed the test
            let mut out = Bool::TRUE;
            for n in 0..arms {
                let (x, y) = (of.atom(Atom::Lane(Value(2 * n)), n as usize), of.atom(Atom::Lane(Value(2 * n + 1)), n as usize));
                let test = of.and(x, y);
                let fails = of.not(test);
                out = of.and(out, fails);
            }
            let last = of.atom(Atom::Lane(Value(99)), 99);
            let exec = of.and(out, last);
            (of, out, exec)
        };
        let (long, _, exec) = ladder(12);
        assert_eq!(Reordered::new(&long).import(&long, exec), None, "a long ladder takes more nodes than a mask may");
        let (mut of, out, exec) = ladder(ARMS);
        let mut r = Reordered::new(&of);
        let x = r.import(&of, exec).expect("small");
        assert!(r.uncached_ops(x, 999, |_| false) > 2 * ARMS as usize - 2);
        let (left, steps) = r.known(&of, x, &[(out, true)], |_| false);
        assert_eq!(r.node(left), Some((Atom::Lane(Value(99)), Bool::FALSE, Bool::TRUE)));
        assert!(steps[0] > 2 * ARMS as usize - 2 && steps[1] == 1, "{steps:?}");
        // known by its opposite, and with nothing known
        let not_out = of.not(out);
        assert_eq!(r.known(&of, x, &[(not_out, false)], |_| false).0, left);
        assert_eq!(r.known(&of, x, &[], |_| false).0, x);
        // already made in this block: no other form of it is made
        assert_eq!(r.known(&of, x, &[(out, true)], |b| b == x).0, x);
        // the mask itself, where the lane is known to be in it or out of it
        assert_eq!(r.known(&of, x, &[(exec, true)], |_| false).0, Bool::TRUE);
        let y = r.import(&of, out).expect("small");
        assert_eq!(r.known(&of, y, &[(out, false)], |_| false).0, Bool::FALSE);
    }
}

// Adapted from hodenbaer's VODKA #1505 at bbc4959765855a2c1938f800e5d4c37eae6aa3af.
#[cfg(all(test, panic = "unwind"))]
mod worker_unwind {
    use super::{LIVE_QUADS, without_live_quads};
    use std::panic::{catch_unwind, panic_any};

    #[test]
    fn live_quads_return_only_after_the_outer_scope_exits() {
        let fail_translation = || {
            let failed =
                catch_unwind(|| without_live_quads(|| panic_any(LIVE_QUADS.get()))).unwrap_err();
            assert_eq!(failed.downcast_ref(), Some(&false));
        };
        assert!(LIVE_QUADS.get());
        without_live_quads(|| {
            fail_translation();
            assert!(!LIVE_QUADS.get());
        });
        assert!(LIVE_QUADS.get());

        fail_translation();
        assert!(LIVE_QUADS.get());
    }
}
