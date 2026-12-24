//! What every pass of the fold computes alike, computed once ahead of the passes (FAVELA 23/12,
//! s28-malha15; `LARP_MESH_FOLD_ONCE`, off by default).
//!
//! The fold to one wave of 32 ([`Module::fold_mesh_wave32`]) goes round a mesh program's whole body
//! up to four times, and each time it reads again what no lane has of its own: the lists of view
//! slots, the views' shifts, the draw's constants and matrices, the meshlet's header. The console
//! read those once, into scalar registers. They come one behind the other, and the lanes' own
//! reads behind them, so a group waits for the same chain in every pass. Here the chain is
//! followed once, in code put between the group's start and its first pass, and the passes find
//! what it gives in registers.
//!
//! - A value is *own* when it may differ between lanes or between passes: what is computed from
//!   the thread's index or the pass, and a join of ways that an own condition chooses between.
//!   Any other value is the same for every lane that computes it, on every pass.
//! - Nearly all of those stand behind the test `index < vertices`. No pass is certain to go that
//!   way, so nothing may be taken out from behind it blindly (`LARP_MESH_FOLD_HOIST` and a
//!   driver leave it there). But thread 0 has the lowest index, and on its first pass it goes that
//!   way if any lane of any pass does ([`Study::says`]). The code put ahead goes thread 0's way
//!   through the *sure* blocks, those it runs whenever anyone does: nothing is read there that the
//!   program as it was would not have read, in no group.
//! - What is kept stays in its registers through all of the passes, so what to keep is chosen: the
//!   fewest registers that part the reads made ahead from the code that uses them (a minimum cut,
//!   [`Net`]), the rest being computed again from those. Where that is still more than a wave can
//!   hold, the reads that give the most registers (matrices, as a rule) are left to the passes, at
//!   places that are kept.
//!
//! Exact: the same operations on the same values, and the program the fold took stores nothing
//! that a read could see. A product may come to stand ahead of the passes and the sum it goes into
//! in them; that changes no bit, since a driver may fuse the two only where they say `fast`, and
//! the translation's do not (`LARP_FAST_MATH=3` alone says it; `LARP_FMA_SPLIT` rests on the same).
//! What cannot be written so is refused with its reason, the program left as it was, byte for byte.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{Bin, Module, Op, Term, Ty, TypeDef, V, for_each_operand, map_operands, opt, pairs, pred, successors};

type Why = &'static str;

// `dx.op` codes.
const UMAX: i64 = 39;
const UMIN: i64 = 40;
const THREAD_ID_IN_GROUP: i64 = 95;
const FLAT_THREAD_ID: i64 = 96;
const FIRST_LANE: i64 = 118;

const NO_PASSES: Why = "fold once: no loop of passes";
const TANGLED: Why = "fold once: control flow with no plain shape";
const LITTLE: Why = "fold once: few reads that every pass makes alike, for the registers there are";
const MALFORMED: Why = "fold once: the rewritten program is not well formed";

/// The registers of 32 bits a pass may come to hold, by the text of the program ([`Module::held`]),
/// unless the program holds more as it is. A guess: the card has 255 for a thread and the compiler
/// needs some of them, but from which count of the text on it spills has not been measured
/// (`regs150` in `LARP_MESH_FOLD_ONCE` is the careful one to measure next to it).
pub(crate) const REGISTERS: u32 = 200;
/// The fewest reads a pass must lose.
const LEAST: u32 = 4;
/// The last lane a pass can hold: four passes of 32.
const LAST_LANE: u32 = 127;
/// How deep a condition's making is followed.
const DEPTH: u32 = 12;

/// What the rewrite did (for the counters and the tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Once {
    /// The memory reads in the text of a pass, before and after, and those of the code put ahead.
    pub reads: u32,
    pub left: u32,
    pub ahead: u32,
    /// The registers kept through the passes.
    pub kept: u32,
    /// The most registers a pass holds, before and after ([`Module::held`]).
    pub held: [u32; 2],
    /// The blocks of the code put ahead.
    pub blocks: u32,
}

/// The loop the fold made.
#[derive(Debug, Clone, Copy)]
struct Passes {
    /// The block that leads into it, its header, the first block of a pass and the latch.
    before: usize,
    head: usize,
    entry: usize,
    latch: usize,
    /// The number of the pass, and the thread's index on it (instructions of the header).
    turn: u32,
    flat: u32,
}

/// A condition as thread 0 has it on its first pass, made of what every lane has.
#[derive(Debug, Clone)]
enum Say {
    Known(bool),
    Same(V),
    /// The comparison of thread 0's number, known beforehand, with one that every lane has.
    Than(u8, u32, V),
    Both(Bin, Box<[Say; 2]>),
    Not(Box<Say>),
}

impl Say {
    /// Calls `f` with every value of the program it is made of.
    fn made_of(&self, f: &mut impl FnMut(V)) {
        match self {
            Say::Known(_) => {}
            Say::Same(v) | Say::Than(_, _, v) => f(*v),
            Say::Both(_, x) => x.iter().for_each(|x| x.made_of(f)),
            Say::Not(x) => x.made_of(f),
        }
    }
}

/// What is known of the folded program.
struct Study {
    p: Passes,
    /// The blocks in reverse postorder.
    order: Vec<usize>,
    /// Per block: where all its ways out meet again (the blocks' number for none).
    meet: Vec<usize>,
    /// Per block: whether it is one of a pass (from `entry` to before the latch).
    body: Vec<bool>,
    /// Per instruction: its block (`usize::MAX` for none), and whether its value is own.
    home: Vec<usize>,
    own: Vec<bool>,
    /// Per block of a pass: the branches that decide whether it is run, each with the outcome that
    /// leads to it.
    hangs: Vec<Vec<(usize, bool)>>,
    /// Per block: thread 0 runs it on its first pass if any lane runs it on any.
    sure: Vec<bool>,
    /// Per sure block that branches: the condition ([`Study::says`]).
    ways: Vec<Option<(Say, [bool; 2])>>,
    /// Per instruction of a pass: it can be made ahead of the passes.
    ahead: Vec<bool>,
    effects: Vec<opt::Effect>,
}

/// What of the instructions made ahead the passes find in registers.
struct Choice {
    kept: Vec<u32>,
    /// Per instruction: made ahead, and not in the passes as well.
    gone: Vec<bool>,
    registers: u32,
    held: [u32; 2],
}

/// Pipes between places: how much gets through from one end to the other, and where it is narrowest.
struct Net {
    to: Vec<usize>,
    room: Vec<u32>,
    at: Vec<Vec<usize>>,
}

/// Room without an end.
const ENDLESS: u32 = 1 << 20;

impl Net {
    fn new(places: usize) -> Self {
        Self { to: Vec::new(), room: Vec::new(), at: vec![Vec::new(); places] }
    }

    /// A pipe from `a` to `b`; what comes back through the next number is what went through it.
    fn link(&mut self, a: usize, b: usize, room: u32) -> usize {
        let e = self.to.len();
        self.to.extend([b, a]);
        self.room.extend([room, 0]);
        self.at[a].push(e);
        self.at[b].push(e + 1);
        e
    }

    /// Lets through as much as there is room for from `from` to `to`; none when there is no end to it.
    fn fill(&mut self, from: usize, to: usize) -> Option<u32> {
        let mut through = 0;
        loop {
            let mut by = vec![usize::MAX; self.at.len()];
            let mut next = VecDeque::from([from]);
            while let Some(a) = next.pop_front() {
                for &e in &self.at[a] {
                    let b = self.to[e];
                    if self.room[e] > 0 && by[b] == usize::MAX && b != from {
                        by[b] = e;
                        next.push_back(b);
                    }
                }
            }
            if by[to] == usize::MAX {
                return Some(through);
            }
            let mut way = Vec::new();
            let mut x = to;
            while x != from {
                way.push(by[x]);
                x = self.to[by[x] ^ 1];
            }
            let more = way.iter().map(|&e| self.room[e]).min().unwrap_or(0);
            for e in way {
                self.room[e] -= more;
                self.room[e ^ 1] += more;
            }
            through += more;
            if through >= ENDLESS {
                return None;
            }
        }
    }

    /// The places something could still get from to `to`.
    fn before(&self, to: usize) -> Vec<bool> {
        let mut seen = vec![false; self.at.len()];
        seen[to] = true;
        let mut stack = vec![to];
        while let Some(b) = stack.pop() {
            for &e in &self.at[b] {
                let a = self.to[e];
                if self.room[e ^ 1] > 0 && !seen[a] {
                    seen[a] = true;
                    stack.push(a);
                }
            }
        }
        seen
    }
}

/// The comparison that says of `b` and `a` what `p` says of `a` and `b`.
fn turned(p: u8) -> Option<u8> {
    Some(match p {
        pred::IUGT => pred::IULT,
        pred::IUGE => pred::IULE,
        pred::IULT => pred::IUGT,
        pred::IULE => pred::IUGE,
        _ => return None,
    })
}

impl Study {
    /// Whether `v` is there for code put ahead of the passes: the same for every lane, and made
    /// before the loop or able to be.
    fn there(&self, v: V) -> bool {
        let V::Inst(i) = v else { return true };
        match self.home[i as usize] {
            usize::MAX => false,
            b if self.body[b] => self.ahead[i as usize],
            _ => !self.own[i as usize],
        }
    }

    /// `c` as thread 0 has it on its first pass; and per outcome (no, yes) whether thread 0 has it
    /// whenever any lane has it on any pass.
    fn says(&self, m: &Module, c: V, depth: u32) -> Option<(Say, [bool; 2])> {
        let said = self.says_so(m, c, depth);
        #[cfg(test)]
        let said = said.map(|(say, when)| (say, if BROKEN.get() == 1 { [true; 2] } else { when }));
        said
    }

    fn says_so(&self, m: &Module, c: V, depth: u32) -> Option<(Say, [bool; 2])> {
        let known = |k: bool| Some((Say::Known(k), [!k, k]));
        if let Some((_, k)) = m.int_k(c) {
            return known(k != 0);
        }
        if self.there(c) {
            return Some((Say::Same(c), [true; 2]));
        }
        if let Some(k) = self.first(m, c, DEPTH) {
            return known(k != 0);
        }
        let V::Inst(i) = c else { return None };
        if depth == 0 {
            return None;
        }
        match m.insts[i as usize].op {
            Op::Cmp(p, x, y) => {
                let (p, x, y) = if self.there(y) {
                    (p, x, y)
                } else if self.there(x) {
                    (turned(p)?, y, x)
                } else {
                    return None;
                };
                // (no lane has less than thread 0, so what is below holds of it first)
                let k = self.first(m, x, DEPTH)?;
                if self.least(m, x, DEPTH) < k {
                    return None;
                }
                let when = match p {
                    pred::IULT | pred::IULE => [false, true],
                    pred::IUGT | pred::IUGE => [true, false],
                    _ => return None,
                };
                Some((Say::Than(p, k, y), when))
            }
            Op::Bin(op @ (Bin::And | Bin::Or), x, y) => {
                let ((x, a), (y, b)) = (self.says(m, x, depth - 1)?, self.says(m, y, depth - 1)?);
                Some((Say::Both(op, Box::new([x, y])), [a[0] && b[0], a[1] && b[1]]))
            }
            Op::Bin(Bin::Xor, x, y) => {
                let ((x, a), (_, k)) = (self.says(m, x, depth - 1)?, m.int_k(y)?);
                Some(if k & 1 != 0 { (Say::Not(Box::new(x)), [a[1], a[0]]) } else { (x, a) })
            }
            _ => None,
        }
    }

    /// The number that thread 0 has for the own value `v` on its first pass, where that is known
    /// beforehand: its index and the pass are 0, and where it runs it is the first lane.
    fn first(&self, m: &Module, v: V, depth: u32) -> Option<u32> {
        if let Some((bits, k)) = m.int_k(v) {
            return (bits <= 32).then_some(k as u32);
        }
        let V::Inst(i) = v else { return None };
        if i == self.p.turn || i == self.p.flat || matches!(m.dx_code(i), Some(THREAD_ID_IN_GROUP | FLAT_THREAD_ID)) {
            return Some(0);
        }
        if depth == 0 || !self.own[i as usize] {
            return None;
        }
        let inst = &m.insts[i as usize];
        let bits = m.int_bits(inst.ty).filter(|&b| b == 1 || b == 32)?;
        let of = |v: V| self.first(m, v, depth - 1);
        let r = match &inst.op {
            Op::Bin(op, x, y) => match (op, of(*x), of(*y)) {
                (Bin::And | Bin::Mul, Some(0), _) | (Bin::And | Bin::Mul, _, Some(0)) => 0,
                (Bin::Shl | Bin::LShr, Some(0), _) => 0,
                (op, Some(a), Some(b)) => match op {
                    Bin::Add => a.wrapping_add(b),
                    Bin::Sub => a.wrapping_sub(b),
                    Bin::Mul => a.wrapping_mul(b),
                    Bin::And => a & b,
                    Bin::Or => a | b,
                    Bin::Xor => a ^ b,
                    Bin::Shl if b < 32 => a << b,
                    Bin::LShr if b < 32 => a >> b,
                    _ => return None,
                },
                _ => return None,
            },
            Op::Cmp(p, x, y) if m.int_bits(m.type_of(*x)) == Some(32) => {
                let (a, b) = (of(*x)?, of(*y)?);
                let (sa, sb) = (a as i32, b as i32);
                u32::from(match *p {
                    pred::EQ => a == b,
                    pred::NE => a != b,
                    pred::IUGT => a > b,
                    pred::IUGE => a >= b,
                    pred::IULT => a < b,
                    pred::IULE => a <= b,
                    pred::SGT => sa > sb,
                    pred::SGE => sa >= sb,
                    pred::SLT => sa < sb,
                    pred::SLE => sa <= sb,
                    _ => return None,
                })
            }
            Op::Select(c, x, y) => of(if of(*c)? & 1 != 0 { *x } else { *y })?,
            Op::Call(_, args) => match (m.dx_code(i)?, &args[1..]) {
                (FIRST_LANE, [x]) => of(*x)?,
                (UMIN, [x, y]) => match (of(*x), of(*y)) {
                    (Some(0), _) | (_, Some(0)) => 0,
                    (x, y) => x?.min(y?),
                },
                (UMAX, [x, y]) => of(*x)?.max(of(*y)?),
                _ => return None,
            },
            _ => return None,
        };
        Some(if bits == 1 { r & 1 } else { r })
    }

    /// A number that no lane has less than for `v` on any pass.
    fn least(&self, m: &Module, v: V, depth: u32) -> u32 {
        if let Some((bits, k)) = m.int_k(v) {
            return if bits <= 32 { k as u32 } else { 0 };
        }
        let V::Inst(i) = v else { return 0 };
        match m.insts[i as usize].op {
            Op::Bin(Bin::Add, x, y)
                if depth > 0 && self.most(m, x, depth - 1).checked_add(self.most(m, y, depth - 1)).is_some() =>
            {
                self.least(m, x, depth - 1) + self.least(m, y, depth - 1)
            }
            _ => 0,
        }
    }

    /// A number that no lane has more than for `v` on any pass.
    fn most(&self, m: &Module, v: V, depth: u32) -> u32 {
        let V::Inst(i) = v else { return m.known_u32_max(v, 1) };
        if i == self.p.flat {
            return LAST_LANE;
        }
        match m.insts[i as usize].op {
            Op::Bin(Bin::Add, x, y) if depth > 0 => {
                self.most(m, x, depth - 1).saturating_add(self.most(m, y, depth - 1))
            }
            Op::Bin(Bin::And, x, y) if depth > 0 => self.most(m, x, depth - 1).min(self.most(m, y, depth - 1)),
            _ => m.known_u32_max(v, 8),
        }
    }

    /// The first of the blocks `at` that thread 0 comes to from the start of block `b`
    /// (`usize::MAX`: the passes). Every block `at` has all it hangs on `at` too, so a way that
    /// leaves them comes back in where its ways meet.
    fn next(&self, mut b: usize, at: &[bool]) -> usize {
        while b < self.body.len() && self.body[b] {
            if at[b] {
                return b;
            }
            b = self.meet[b];
        }
        usize::MAX
    }

    /// Block `b` among the blocks `at`, with all it hangs on.
    fn place(&self, b: usize, at: &mut [bool]) {
        let mut stack = vec![b];
        while let Some(b) = stack.pop() {
            if !std::mem::replace(&mut at[b], true) {
                stack.extend(self.hangs[b].iter().map(|x| x.0));
            }
        }
    }
}

impl Module {
    /// Takes what every pass of the folded program computes alike out of the passes (see the module
    /// notes), a pass coming to hold at most `most` registers by [`Self::held`]. Run right after
    /// [`Module::fold_mesh_wave32_how`]. Refused, the module is what it was.
    pub(crate) fn fold_once(&mut self, most: u32) -> Result<Once, Why> {
        let was = self.clone();
        let done = self.once(most);
        if done.is_err() {
            *self = was;
        }
        done
    }

    fn once(&mut self, most: u32) -> Result<Once, Why> {
        self.extracts_by_their_call();
        let s = self.once_study()?;
        let choice = self.once_choice(&s, most)?;
        let in_a_pass = |i: &&u32| self.memory_read(&s.effects, **i);
        let bodies = || s.order.iter().filter(|&&b| s.body[b]).flat_map(|&b| &self.blocks[b].body);
        let reads = bodies().filter(in_a_pass).count() as u32;
        let left = bodies().filter(in_a_pass).filter(|&&i| !choice.gone[i as usize]).count() as u32;
        if reads - left < LEAST {
            return Err(LITTLE);
        }
        let (blocks, ahead) = self.once_write(&s, &choice.kept)?;
        self.optimise(opt::DEAD);
        if self.well_formed().is_err() {
            return Err(MALFORMED);
        }
        Ok(Once { reads, left, ahead, kept: choice.registers, held: choice.held, blocks })
    }

    /// Whether instruction `i` reads memory that a program could store to (not a constant buffer).
    fn memory_read(&self, effects: &[opt::Effect], i: u32) -> bool {
        matches!(self.insts[i as usize].op, Op::Call(..)) && self.class(effects, i) == opt::Effect::Reads
    }

    /// The loop of [`Module::fold_mesh_wave32`], by its header: one join, the pass, from 0, and the
    /// host thread's index added to 32 times that.
    fn the_passes(&self) -> Option<Passes> {
        let reached = self.reached();
        (0..self.blocks.len()).filter(|&b| reached[b]).find_map(|head| {
            let blk = &self.blocks[head];
            let ([turn], Some(Term::Br(entry))) = (&blk.phis[..], blk.term) else { return None };
            let Op::Phi(inc) = &self.insts[*turn as usize].op else { return None };
            let [x, y] = inc[..] else { return None };
            let (before, latch) = match (self.int_value(x.0), self.int_value(y.0)) {
                (Some(0), None) => (x.1, y.1),
                (None, Some(0)) => (y.1, x.1),
                _ => return None,
            };
            let flat = blk.body.iter().copied().find(|&i| match self.insts[i as usize].op {
                Op::Bin(Bin::Add, V::Inst(a), _) => self.dx_code(a) == Some(FLAT_THREAD_ID),
                _ => false,
            })?;
            matches!(self.blocks[latch].term, Some(Term::CondBr(_, h, _)) if h == head)
                .then_some(Passes { before, head, entry, latch, turn: *turn, flat })
        })
    }

    fn once_study(&self) -> Result<Study, Why> {
        let p = self.the_passes().ok_or(NO_PASSES)?;
        let (order, preds, idom) = self.analyze();
        let n = self.blocks.len();
        let term = |b: usize| self.blocks[b].term;
        let mut pos = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            pos[b] = k;
        }
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        // (post-dominators: the reversed graph from an exit node behind the returns)
        let mut back: Vec<Vec<usize>> = vec![Vec::new(); n + 1];
        for &b in &order {
            let to = successors(term(b));
            if to.is_empty() {
                back[n].push(b);
            }
            for &t in to.iter() {
                back[t].push(b);
            }
        }
        let meet = pairs::idoms(&back, n);

        let mut body = vec![false; n];
        let mut stack = vec![p.entry];
        while let Some(b) = stack.pop() {
            if b != p.latch && b != p.head && !std::mem::replace(&mut body[b], true) {
                stack.extend(successors(term(b)).iter().copied());
            }
        }
        // (a pass is entered by the header alone and comes to the latch whichever way it goes)
        if order.iter().any(|&b| body[b] && (!dominates(p.head, b) || meet[b] == usize::MAX || successors(term(b)).is_empty())) {
            return Err(TANGLED);
        }

        // the loops inside a pass: what is in them is left there
        let mut inner = vec![false; n];
        let mut apart = vec![false; n];
        for &b in order.iter().filter(|&&b| body[b]) {
            for &h in successors(term(b)).iter() {
                if h == p.latch || pos[h] > pos[b] {
                    continue;
                }
                if !dominates(h, b) {
                    return Err(TANGLED);
                }
                apart[h] = true;
                let mut seen = HashSet::from([h]);
                let mut stack = vec![b];
                while let Some(x) = stack.pop() {
                    if seen.insert(x) {
                        stack.extend(preds[x].iter().copied());
                    }
                }
                seen.into_iter().for_each(|x| inner[x] = true);
            }
        }

        let mut home = vec![usize::MAX; self.insts.len()];
        for &b in &order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                home[i as usize] = b;
            }
        }

        // What is own, to a fixpoint: values, then the joins where lanes or passes that went
        // different ways meet (`apart`; and a loop's header, whatever goes round), then values.
        let reach = |from: usize, stop: usize| {
            let mut seen: HashSet<usize> = HashSet::new();
            let mut stack = vec![from];
            while let Some(x) = stack.pop() {
                if x != stop && seen.insert(x) {
                    stack.extend(successors(term(x)).iter().copied());
                }
            }
            seen
        };
        let mut own = vec![false; self.insts.len()];
        let mut split = vec![false; n];
        loop {
            let mut more = false;
            for &b in &order {
                let blk = &self.blocks[b];
                for (k, &i) in blk.phis.iter().chain(&blk.body).enumerate() {
                    if own[i as usize] {
                        continue;
                    }
                    let mut is = i == p.turn
                        || k < blk.phis.len() && apart[b]
                        || matches!(self.dx_code(i), Some(THREAD_ID_IN_GROUP | FLAT_THREAD_ID));
                    for_each_operand(&self.insts[i as usize].op, |v| is |= matches!(v, V::Inst(x) if own[x as usize]));
                    own[i as usize] = is;
                    more |= is;
                }
                if let Some(Term::CondBr(V::Inst(c), t, f)) = blk.term
                    && t != f
                    && b != p.latch
                    && own[c as usize]
                    && !split[b]
                {
                    split[b] = true;
                    more = true;
                    #[cfg(test)]
                    if BROKEN.get() == 2 {
                        continue;
                    }
                    let (one, other) = (reach(t, meet[b]), reach(f, meet[b]));
                    one.intersection(&other).for_each(|&x| apart[x] = true);
                    if meet[b] < n {
                        apart[meet[b]] = true;
                    }
                }
            }
            if !more {
                break;
            }
        }

        let mut hangs = vec![Vec::new(); n];
        for &b in order.iter().filter(|&&b| body[b]) {
            let Some(Term::CondBr(_, t, f)) = term(b) else { continue };
            if t == f {
                continue;
            }
            for (to, side) in [(t, true), (f, false)] {
                let mut x = to;
                while x != meet[b] && x < n {
                    hangs[x].push((b, side));
                    x = meet[x];
                }
            }
        }

        // The sure blocks, and what in them is made of nothing own: each after the branches it
        // hangs on and after what it is made of.
        let mut s = Study {
            p,
            meet,
            body,
            home,
            own,
            hangs,
            sure: vec![false; n],
            ways: vec![None; n],
            ahead: vec![false; self.insts.len()],
            effects: self.effects(),
            order,
        };
        for k in 0..s.order.len() {
            let b = s.order[k];
            if !s.body[b] || inner[b] {
                continue;
            }
            let goes = |&(d, side): &(usize, bool)| s.sure[d] && s.ways[d].as_ref().is_some_and(|w| w.1[usize::from(side)]);
            if !s.hangs[b].iter().all(goes) {
                continue;
            }
            s.sure[b] = true;
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                if s.own[i as usize] {
                    continue;
                }
                let op = &self.insts[i as usize].op;
                let mut can = match (self.class(&s.effects, i), op) {
                    (_, Op::Phi(inc)) => inc.iter().all(|x| pos[x.1] == usize::MAX || s.sure[x.1]),
                    (opt::Effect::Lanes, _) => self.dx_code(i) == Some(FIRST_LANE),
                    (opt::Effect::Reads, op) => matches!(op, Op::Call(..)),
                    (class, _) => class == opt::Effect::Pure,
                };
                for_each_operand(op, |v| can &= s.there(v));
                s.ahead[i as usize] = can;
            }
            if let Some(Term::CondBr(c, t, f)) = term(b)
                && t != f
            {
                s.ways[b] = s.says(self, c, DEPTH);
            }
        }
        Ok(s)
    }

    /// The registers of 32 bits a value of type `ty` holds, if a register can hold it (a
    /// descriptor, an address or a call's whole result is made again where it is used).
    fn registers(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(64) | TypeDef::Double => Some(2),
            TypeDef::Int(_) | TypeDef::Half | TypeDef::Float => Some(1),
            _ => None,
        }
    }

    /// The most registers a pass holds at one place by its text, the values made before the loop
    /// among them: with `kept` (per instruction) held all the way, and what is `gone` not made in it.
    /// A guide, not what the driver's compiler comes to: it orders the code anew.
    fn held(&self, s: &Study, gone: &[bool], kept: &[bool]) -> u32 {
        let of_the_loop = |b: usize| s.body.get(b).is_some_and(|&x| x) || b == s.p.head || b == s.p.latch;
        let blocks: Vec<usize> = s.order.iter().copied().filter(|&b| of_the_loop(b)).collect();
        // (a condition lives in a register of another kind)
        let holds = |i: u32| if self.int_bits(self.insts[i as usize].ty) == Some(1) { 0 } else { self.registers(self.insts[i as usize].ty).unwrap_or(0) };
        let mut number = vec![u32::MAX; self.insts.len()];
        let mut width: Vec<u32> = Vec::new();
        let (mut all_the_way, mut counted) = (0, HashSet::new());
        for &b in &blocks {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                if gone[i as usize] {
                    if kept[i as usize] {
                        all_the_way += self.registers(self.insts[i as usize].ty).unwrap_or(0);
                    }
                    continue;
                }
                if holds(i) > 0 {
                    number[i as usize] = width.len() as u32;
                    width.push(holds(i));
                }
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(x) = v
                        && !of_the_loop(s.home[x as usize])
                        && s.home[x as usize] != usize::MAX
                        && counted.insert(x)
                    {
                        all_the_way += holds(x);
                    }
                });
            }
        }
        // What is live where each block starts, to a fixpoint from the last block up.
        let words = width.len().div_ceil(64);
        let mut start: Vec<Vec<u64>> = vec![Vec::new(); self.blocks.len()];
        for &b in &blocks {
            start[b] = vec![0; words];
        }
        let put = |live: &mut [u64], v: V, on: bool| {
            if let V::Inst(i) = v
                && number[i as usize] != u32::MAX
            {
                let (w, bit) = (number[i as usize] as usize / 64, 1u64 << (number[i as usize] % 64));
                if on { live[w] |= bit } else { live[w] &= !bit }
            }
        };
        let end = |b: usize, start: &[Vec<u64>]| {
            let mut live = vec![0u64; words];
            for &t in successors(self.blocks[b].term).iter().filter(|&&t| of_the_loop(t)) {
                live.iter_mut().zip(&start[t]).for_each(|(a, b)| *a |= b);
                for &p in self.blocks[t].phis.iter().filter(|&&p| !gone[p as usize]) {
                    if let Op::Phi(inc) = &self.insts[p as usize].op {
                        inc.iter().filter(|x| x.1 == b).for_each(|x| put(&mut live, x.0, true));
                    }
                }
            }
            if let Some(Term::CondBr(c, ..)) = self.blocks[b].term {
                put(&mut live, c, true);
            }
            live
        };
        let sum = |live: &[u64]| {
            let mut n = 0;
            for (w, &bits) in live.iter().enumerate() {
                let mut bits = bits;
                while bits != 0 {
                    n += width[w * 64 + bits.trailing_zeros() as usize];
                    bits &= bits - 1;
                }
            }
            n
        };
        let mut most = 0;
        let mut settled = false;
        loop {
            let mut more = false;
            for &b in blocks.iter().rev() {
                let mut live = end(b, &start);
                let mut now = if settled { sum(&live) } else { 0 };
                most = most.max(now);
                for &i in self.blocks[b].body.iter().rev().filter(|&&i| !gone[i as usize]) {
                    let has = |live: &[u64], i: u32| {
                        let k = number[i as usize];
                        k != u32::MAX && live[k as usize / 64] >> (k % 64) & 1 != 0
                    };
                    if has(&live, i) {
                        put(&mut live, V::Inst(i), false);
                        now = now.saturating_sub(holds(i));
                    }
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        if let V::Inst(x) = v
                            && number[x as usize] != u32::MAX
                            && !has(&live, x)
                        {
                            put(&mut live, v, true);
                            now += holds(x);
                        }
                    });
                    if settled {
                        most = most.max(now);
                    }
                }
                for &p in &self.blocks[b].phis {
                    put(&mut live, V::Inst(p), false);
                }
                if live != start[b] {
                    start[b] = live;
                    more = true;
                }
            }
            if settled {
                return most + all_the_way;
            }
            settled = !more;
        }
    }

    /// What to keep: the fewest registers between the reads made ahead and the code of the passes;
    /// and while a pass would hold more than `most` with them, more of the reads left to the passes.
    fn once_choice(&self, s: &Study, most: u32) -> Result<Choice, Why> {
        let ahead: Vec<u32> = s
            .order
            .iter()
            .flat_map(|&b| self.blocks[b].phis.iter().chain(&self.blocks[b].body).copied())
            .filter(|&i| s.ahead[i as usize])
            .collect();
        let n = ahead.len();
        let mut number = vec![usize::MAX; self.insts.len()];
        for (k, &i) in ahead.iter().enumerate() {
            number[i as usize] = k;
        }
        // who uses each: others made ahead, or the code that stays
        let mut users: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut wanted = vec![false; n];
        for &b in s.order.iter().filter(|&&b| s.body[b]) {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(x) = v
                        && number[x as usize] != usize::MAX
                    {
                        match number[i as usize] {
                            usize::MAX => wanted[number[x as usize]] = true,
                            u => users[number[x as usize]].push(u),
                        }
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term
                && number[c as usize] != usize::MAX
            {
                wanted[number[c as usize]] = true;
            }
        }
        let read: Vec<bool> = ahead.iter().map(|&i| self.memory_read(&s.effects, i)).collect();
        // (a division takes as long as many plain instructions)
        let long = |k: usize| {
            let inst = &self.insts[ahead[k] as usize];
            read[k] || matches!(inst.op, Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, ..)) && self.int_bits(inst.ty).is_some()
        };
        let mut free = vec![false; n];
        let before = self.held(s, &vec![false; self.insts.len()], &vec![false; self.insts.len()]);
        let most = most.max(before);
        // what a pass holds besides what is kept, as last counted
        let mut rest: Option<u32> = None;
        loop {
            // In and out of each value a pipe as wide as its registers; from every read (and
            // division) that is made ahead, and to all that stays.
            let once: Vec<bool> = (0..n).map(|k| !free[k] && long(k)).collect();
            let (from, to) = (2 * n, 2 * n + 1);
            let mut net = Net::new(2 * n + 2);
            let mut springs: Vec<(usize, usize)> = Vec::new();
            for (k, &i) in ahead.iter().enumerate() {
                net.link(2 * k, 2 * k + 1, self.registers(self.insts[i as usize].ty).unwrap_or(ENDLESS));
                if wanted[k] {
                    net.link(2 * k + 1, to, ENDLESS);
                }
                for &u in users[k].iter().filter(|&&u| !once[u]) {
                    net.link(2 * k + 1, 2 * u, ENDLESS);
                }
                if once[k] {
                    springs.push((k, net.link(from, 2 * k, ENDLESS)));
                }
            }
            let registers = net.fill(from, to).ok_or(TANGLED)?;
            if rest.is_none_or(|r| r + registers <= most) {
                // (the cut nearest to who uses the values: the least made again)
                let near = net.before(to);
                let mut kept = vec![false; self.insts.len()];
                let mut again = vec![false; n];
                let mut stack: Vec<usize> = Vec::new();
                for (k, &i) in ahead.iter().enumerate() {
                    if near[2 * k + 1] && !near[2 * k] {
                        kept[i as usize] = true;
                    } else if wanted[k] {
                        stack.push(k);
                    }
                }
                while let Some(k) = stack.pop() {
                    if !std::mem::replace(&mut again[k], true) {
                        for_each_operand(&self.insts[ahead[k] as usize].op, |v| {
                            if let V::Inst(x) = v
                                && number[x as usize] != usize::MAX
                                && !kept[x as usize]
                            {
                                stack.push(number[x as usize]);
                            }
                        });
                    }
                }
                let mut gone = vec![false; self.insts.len()];
                for (k, &i) in ahead.iter().enumerate() {
                    gone[i as usize] = !again[k];
                }
                let held = self.held(s, &gone, &kept);
                if held <= most {
                    let kept = ahead.iter().copied().filter(|&i| kept[i as usize]).collect();
                    return Ok(Choice { kept, gone, registers, held: [before, held] });
                }
                rest = Some(held.saturating_sub(registers));
            }
            // More reads left to the passes: of those the fewest other such reads wait for, the
            // ones that give the most of the registers, as many as it takes at the least.
            let mut behind = vec![0u32; n];
            for k in (0..n).rev() {
                behind[k] = users[k].iter().filter(|&&u| !once[u]).map(|&u| behind[u] + u32::from(read[u])).max().unwrap_or(0);
            }
            let mut next: Vec<(u32, std::cmp::Reverse<u32>, usize)> = springs
                .iter()
                .filter(|&&(_, e)| net.room[e ^ 1] > 0)
                .map(|&(k, e)| (behind[k], std::cmp::Reverse(net.room[e ^ 1]), k))
                .collect();
            next.sort_unstable();
            // (with nothing kept a pass holds no more than it did, and that is allowed)
            let Some(&(fewest, ..)) = next.first() else { return Err(LITTLE) };
            let mut over = rest.map_or(1, |r| (r + registers).saturating_sub(most)).max(1);
            for (_, std::cmp::Reverse(gives), k) in next.into_iter().take_while(|x| x.0 == fewest) {
                free[k] = true;
                over = over.saturating_sub(gives);
                if over == 0 {
                    break;
                }
            }
        }
    }

    /// `say` at the end of `block`, with what `copy` names in place of the program's instructions.
    fn once_say(&mut self, say: &Say, block: usize, copy: &HashMap<u32, V>) -> V {
        let now = |v: V| match v {
            V::Inst(i) => copy.get(&i).copied().unwrap_or(v),
            _ => v,
        };
        match say {
            Say::Known(k) => self.bool(*k),
            Say::Same(v) => now(*v),
            Say::Than(p, k, v) => {
                let k = self.i32(*k);
                self.cmp(block, *p, k, now(*v))
            }
            Say::Both(op, x) => {
                let (a, b) = (self.once_say(&x[0], block, copy), self.once_say(&x[1], block, copy));
                self.bin(block, *op, a, b)
            }
            Say::Not(x) => {
                let (a, yes) = (self.once_say(x, block, copy), self.bool(true));
                self.bin(block, Bin::Xor, a, yes)
            }
        }
    }

    /// Writes the code that goes ahead of the passes and gives what it keeps to them; returns its
    /// blocks and its memory reads.
    fn once_write(&mut self, s: &Study, kept: &[u32]) -> Result<(u32, u32), Why> {
        // Everything the kept values are made of, the blocks it stands in with the branches those
        // hang on, and what the branches that still choose between two of them are made of.
        let mut need: HashSet<u32> = HashSet::new();
        let mut at = vec![false; self.blocks.len()];
        s.place(s.p.entry, &mut at);
        let mut work = kept.to_vec();
        loop {
            while let Some(i) = work.pop() {
                if !need.insert(i) {
                    continue;
                }
                s.place(s.home[i as usize], &mut at);
                if let Op::Phi(inc) = &self.insts[i as usize].op {
                    inc.iter().filter(|x| s.sure[x.1]).for_each(|x| s.place(x.1, &mut at));
                }
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(x) = v
                        && s.ahead[x as usize]
                    {
                        work.push(x);
                    }
                });
            }
            for &b in s.order.iter().filter(|&&b| at[b]) {
                let Some(Term::CondBr(_, t, f)) = self.blocks[b].term else { continue };
                if s.next(t, &at) != s.next(f, &at) {
                    let Some((say, _)) = &s.ways[b] else { return Err(TANGLED) };
                    say.made_of(&mut |v| {
                        if let V::Inst(x) = v
                            && s.ahead[x as usize]
                            && !need.contains(&x)
                        {
                            work.push(x);
                        }
                    });
                }
            }
            if work.is_empty() {
                break;
            }
        }

        let blocks: Vec<usize> = s.order.iter().copied().filter(|&b| at[b]).collect();
        let made: HashMap<usize, usize> = blocks.iter().map(|&b| (b, self.new_block())).collect();
        let land = self.new_block();
        let to = |b: usize| made.get(&s.next(b, &at)).copied().unwrap_or(land);
        let mut copy: HashMap<u32, V> = HashMap::new();
        let mut joins: Vec<(u32, V)> = Vec::new();
        for &b in &blocks {
            let new = made[&b];
            for i in self.blocks[b].phis.clone() {
                if need.contains(&i) {
                    let ty = self.insts[i as usize].ty;
                    let v = self.phi(new, ty);
                    copy.insert(i, v);
                    joins.push((i, v));
                }
            }
            for i in self.blocks[b].body.clone() {
                if !need.contains(&i) {
                    continue;
                }
                let v = match &self.insts[i as usize].op {
                    // (what the first lane has, every lane has here)
                    Op::Call(_, args) if self.dx_code(i) == Some(FIRST_LANE) => match args[1] {
                        V::Inst(x) => copy.get(&x).copied().unwrap_or(args[1]),
                        v => v,
                    },
                    _ => self.counted_copy(i, new, &copy),
                };
                copy.insert(i, v);
            }
            let term = match self.blocks[b].term {
                Some(Term::Br(t)) => Term::Br(to(t)),
                #[cfg(test)]
                Some(Term::CondBr(_, t, _)) if BROKEN.get() == 3 => Term::Br(to(t)),
                Some(Term::CondBr(_, t, f)) => match (&s.ways[b], to(t), to(f)) {
                    (_, t, f) if t == f => Term::Br(t),
                    (Some((Say::Known(k), _)), t, f) => Term::Br(if *k { t } else { f }),
                    (Some((say, _)), t, f) => Term::CondBr(self.once_say(say, new, &copy), t, f),
                    _ => return Err(TANGLED),
                },
                _ => return Err(TANGLED),
            };
            self.terminate(new, term);
        }
        self.terminate(land, Term::Br(s.p.head));
        let mut ways_in: HashMap<usize, Vec<usize>> = HashMap::new();
        for &b in &blocks {
            for &t in successors(self.blocks[made[&b]].term).iter() {
                let from = ways_in.entry(t).or_default();
                if !from.contains(&made[&b]) {
                    from.push(made[&b]);
                }
            }
        }
        for (i, v) in joins {
            let Op::Phi(inc) = &self.insts[i as usize].op else { continue };
            // (a way that thread 0 is known not to take is not written)
            let ways = ways_in.get(&made[&s.home[i as usize]]);
            let taken = |b: usize| s.sure[b] && ways.is_some_and(|w| w.contains(&made[&b]));
            let inc = inc
                .iter()
                .filter(|x| taken(x.1))
                .map(|&(v, from)| {
                    let v = match v {
                        V::Inst(x) => copy.get(&x).copied().unwrap_or(v),
                        _ => v,
                    };
                    (v, made[&from])
                })
                .collect();
            self.set_phi(v, inc);
        }

        // Each kept value where the passes start: on a way that did not come by its block, none (no
        // lane of any pass comes by it then).
        let mut now: HashMap<u32, V> = HashMap::new();
        for &i in kept {
            let (ty, home) = (self.insts[i as usize].ty, made[&s.home[i as usize]]);
            let mut has: HashMap<usize, V> = HashMap::new();
            for b in blocks.iter().map(|b| made[b]).chain([land]) {
                let v = if b == home {
                    copy[&i]
                } else {
                    let from = ways_in.get(&b).cloned().unwrap_or_default();
                    match from.first().map(|x| has[x]) {
                        None => self.undef(ty),
                        Some(v) if from.iter().all(|x| has[x] == v) => v,
                        Some(_) => {
                            let v = self.phi(b, ty);
                            let inc = from.iter().map(|x| (has[x], *x)).collect();
                            self.set_phi(v, inc);
                            v
                        }
                    }
                };
                has.insert(b, v);
            }
            now.insert(i, has[&land]);
        }

        // The passes: the kept values are those, and they start behind the code put ahead.
        let swap = |v: &mut V| {
            if let V::Inst(i) = *v
                && let Some(&n) = now.get(&i)
            {
                *v = n;
            }
        };
        for &b in s.order.iter().filter(|&&b| s.body[b]) {
            for i in self.blocks[b].phis.iter().chain(&self.blocks[b].body).copied().collect::<Vec<_>>() {
                map_operands(&mut self.insts[i as usize].op, swap);
            }
            if let Some(Term::CondBr(c, ..)) = &mut self.blocks[b].term {
                swap(c);
            }
        }
        let first = made[&s.p.entry];
        let to = |b: usize| if b == s.p.head { first } else { b };
        self.blocks[s.p.before].term = match self.blocks[s.p.before].term {
            Some(Term::Br(t)) => Some(Term::Br(to(t))),
            Some(Term::CondBr(c, t, f)) => Some(Term::CondBr(c, to(t), to(f))),
            other => other,
        };
        if let Op::Phi(inc) = &mut self.insts[s.p.turn as usize].op {
            inc.iter_mut().filter(|x| x.1 == s.p.before).for_each(|x| x.1 = land);
        }
        let reads = need.iter().filter(|&&i| self.memory_read(&s.effects, i)).count() as u32;
        Ok((blocks.len() as u32 + 1, reads))
    }
}

#[cfg(test)]
thread_local! {
    /// What a test breaks on purpose, to see that the comparison notices: 1, thread 0 is said to go
    /// wherever a lane goes; 2, a join of ways that lanes go apart on is taken for alike; 3, the
    /// code put ahead goes one way whatever the condition.
    static BROKEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod once_tests;
