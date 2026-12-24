//! Whole rows of the title's memory (FAVELA 23/12, s28-linha; `LARP_ROW_VIEWS`, off by default).
//!
//! The lowering reads every buffer through raw views, and NVIDIA's compiler makes of a raw read
//! one fetch for each dword of it that is used (1.03, fitted over 1,654 of the title's programs),
//! whatever the read says it begins on. Through a view of 16-byte structures over the same bytes
//! one fetch gives a whole row, and the card does 1.9 to 3.8 times as many reads of four dwords in
//! the same time (`align_bench`: the reads by themselves, without the test below and the code it
//! adds; what is left with them is for `rows_bench` to say).
//!
//! Most of what the title's programs read lies in one place, its graphics heap, which the card has
//! whole. The word of a table's list then names no view: its top bit says so, and the rest is the
//! row at which the bytes begin in the one raw view of that heap (`CONSTANTS_IN_HEAP`,
//! [`heap_view_slot`]). Beside that view the host makes one of the same bytes in structures of a
//! row ([`row_view_slot`]). So:
//!
//! - where in its row a read begins is worked out from the program's own arithmetic, the word
//!   taken to name such a place (`Module::low_bits`, of [`super::aligned`]);
//! - the reads of a block through one word that take several dwords of a row, or share one, go
//!   behind one test of the word: on one side each row is read once, through the view of rows; on
//!   the other they are as they were, for a word that names a view of its own;
//! - the other reads from memory around them that wait for nothing go before the test, whose word
//!   may be on its way itself; the rest comes after it, and runs while they are waited for, as it
//!   did. No read waits for one it did not wait for.
//!
//! The values are the same. Two reads are of one row where the sums their offsets are made of say
//! so; the row is found from the offset, bound and all, of a read that begins in it. So an offset
//! the program makes outside the view (a record before the first, which the lowering keeps out
//! there: `Lower::shifted`) is outside of both views, and both give zeros there. They end at the
//! same byte, which is the end of a row. Reads of memory that a store may change do not pass one.
//!
//! Late among the passes: none of the others knows one read in two forms.

use std::collections::{HashMap, HashSet};

use super::aligned::{Low, ROW};
use super::opt::Effect;
use super::{Bin, Cast, Module, Op, Term, V, for_each_operand, map_operands, pred, successors};
use crate::emit::shader::{heap_view_slot, row_view_slot};

/// The first word of the properties of a view of rows: a structured one that begins on a row
/// (`BaseAlignLog2`, bits 8 to 11). The second is the bytes of a structure.
const VIEW_OF_ROWS: u32 = 12 | ROW.trailing_zeros() << 8;
/// The bound the translation puts on the offset of every raw read (`Shader::op_inner`): on a row,
/// and past the end of every view.
const BOUND: u32 = 0x7FFF_FFC0;
/// How far apart, in instructions of one block, the reads behind one test may stand.
const REACH: usize = 96;
/// The most reads behind one test.
const MOST: usize = 16;
/// The fewest fetches a test must spare, unless `LARP_ROW_VIEWS` says another number.
pub(crate) const WORTH: u32 = 2;
/// The most terms of a sum, and how many instructions deep one is looked into.
const TERMS: usize = 8;
const DEPTH: u32 = 40;

/// A number as the program makes it: `at`, and each instruction of `terms` (in order) so many
/// times, modulo 2^32.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Sum {
    terms: Vec<(u32, u32)>,
    at: u32,
}

impl Sum {
    fn number(at: u32) -> Sum {
        Sum { terms: Vec::new(), at }
    }

    /// The value of instruction `i`, whatever it is.
    fn value(i: u32) -> Sum {
        Sum { terms: vec![(i, 1)], at: 0 }
    }

    /// This and `other`, that so many `times`.
    fn and(mut self, other: &Sum, times: u32) -> Sum {
        for &(i, n) in &other.terms {
            let n = n.wrapping_mul(times);
            match self.terms.binary_search_by_key(&i, |t| t.0) {
                Ok(k) => self.terms[k].1 = self.terms[k].1.wrapping_add(n),
                Err(k) => self.terms.insert(k, (i, n)),
            }
        }
        self.terms.retain(|t| t.1 != 0);
        self.at = self.at.wrapping_add(other.at.wrapping_mul(times));
        self
    }
}

/// A raw read that rows can stand for where its view's word names a place in the title's heap.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    /// Whether the word names one: the condition the heap's own view is picked under.
    place: V,
    /// The byte of a row it begins at then: 0, 4, 8 or 12.
    from: u32,
    /// The byte that row begins at in the view.
    row: Sum,
    /// Whether that sum may pass 2^32; and what it is then held against, if anything, to stay
    /// outside the view (the shift of `Lower::shifted`).
    strays: bool,
    against: Option<V>,
}

/// A row that some reads take dwords out of.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    row: Sum,
    against: Option<V>,
    /// The one after that, of reads that begin in it: known by them alone ([`Module::rows_of`]).
    after: bool,
    /// The read it is found from, and whether it is the row after the one that read begins in.
    by: u32,
    next: bool,
    /// The dwords taken out of it, a bit each, and how many times one is.
    lanes: u32,
    taken: u32,
}

/// Who takes which dword out of each read.
type Takers = HashMap<u32, Vec<(u32, u32)>>;
/// Of each dword of a read (the read, and which): the row it is in, and which dword of that.
type Dwords = HashMap<(u32, u32), (usize, u32)>;

/// Reads of one block to go behind one test.
struct Group {
    place: V,
    reads: Vec<u32>,
    rows: Vec<Row>,
    dwords: Dwords,
    /// The place in the block of the first of the reads.
    first: usize,
    /// The other reads from memory near them that need nothing read there: they go before the test.
    ahead: Vec<u32>,
}

/// What [`Module::read_whole_rows`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Rowed {
    /// The reads made of rows, and the dwords taken out of them: the fetches they were.
    pub reads: u32,
    pub dwords: u32,
    /// The rows: the fetches they are.
    pub rows: u32,
    pub tests: u32,
}

impl Module {
    /// Has the raw reads of the title's heap take whole rows, behind tests that spare `worth`
    /// fetches or more: see the top of the file. The module is left as it was, to the byte, where
    /// there is none.
    pub(crate) fn read_whole_rows(&mut self, worth: u32) -> Rowed {
        let mut done = Rowed::default();
        let reached = self.reached();
        let blocks = || self.blocks.iter().zip(&reached).filter(|x| *x.1).map(|x| x.0);
        let any = blocks().flat_map(|blk| &blk.body).any(|&i| self.place_read(i).is_some());
        let Some(known) = any.then(|| self.low_bits()).flatten() else {
            return done;
        };
        let mut held: Vec<Option<Held>> = vec![None; self.insts.len()];
        let (mut sums, mut takers) = (HashMap::new(), Takers::new());
        for &i in blocks().flat_map(|blk| &blk.body) {
            if let Some(read) = self.held_read(i, &known, &mut sums) {
                held[i as usize] = Some(read);
                takers.insert(i, Vec::new());
            }
        }
        // (a read whose result goes anywhere but to the takers of its dwords stays)
        for &i in blocks().flat_map(|blk| blk.phis.iter().chain(&blk.body)) {
            match &self.insts[i as usize].op {
                Op::Extract(V::Inst(read), lane @ 0..=3) => {
                    if let Some(all) = takers.get_mut(read) {
                        all.push((i, *lane));
                    }
                }
                op => for_each_operand(op, |v| {
                    if let V::Inst(x) = v {
                        takers.remove(&x);
                    }
                }),
            }
        }
        for (i, read) in held.iter_mut().enumerate() {
            if takers.get(&(i as u32)).is_none_or(|all| all.is_empty()) {
                *read = None;
            }
        }
        let effects = self.effects();
        let mut moved: HashMap<u32, V> = HashMap::new();
        for b in (0..self.blocks.len()).filter(|&b| reached[b]) {
            if !self.blocks[b].body.iter().any(|&i| held[i as usize].is_some()) {
                continue;
            }
            let rounds = self.rounds(b, &effects);
            let mut parts = vec![b];
            while let Some(part) = parts.pop() {
                let Some(group) = self.next_rows(part, &held, &takers, &effects, &rounds, worth.max(1)) else {
                    continue;
                };
                done.reads += group.reads.len() as u32;
                done.dwords += group.rows.iter().map(|r| r.taken).sum::<u32>();
                done.rows += group.rows.len() as u32;
                done.tests += 1;
                let rest = self.read_rows(part, &group, &takers, &mut moved);
                // (what went before the test may hold others, through another word)
                parts.extend([rest, part]);
            }
        }
        if done.tests == 0 {
            return done;
        }
        let now = |v: V| match v {
            V::Inst(i) => moved.get(&i).copied().unwrap_or(v),
            _ => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, |v| *v = now(*v));
        }
        for blk in &mut self.blocks {
            blk.body.retain(|i| !moved.contains_key(i));
            if let Some(Term::CondBr(c, ..)) = &mut blk.term {
                *c = now(*c);
            }
        }
        done
    }

    /// If instruction `i` is a raw read through a view that a table list's word picks
    /// (`Lower::in_heap`): the condition under which that is the heap's own view, and the read's
    /// byte offset.
    fn place_read(&self, i: u32) -> Option<(V, V)> {
        let (name, &[_, view, offset, element, _, _]) = self.call_of(V::Inst(i))? else {
            return None;
        };
        if !matches!(name, "dx.op.rawBufferLoad.i32" | "dx.op.rawBufferLoad.f32")
            || !self.is_undef(element)
            || !self.raw_heap_view(view)
        {
            return None;
        }
        let (_, &[_, made, _]) = self.call_of(view)? else {
            return None;
        };
        let (_, &[_, slot, _, _]) = self.call_of(made)? else {
            return None;
        };
        let own = u64::from(heap_view_slot());
        // (the bound on every slot is above the heap's own ones)
        let V::Inst(slot) = self.under_a_bound(slot, |most| most >= own) else {
            return None;
        };
        match self.insts[slot as usize].op {
            Op::Select(place @ V::Inst(_), x, _) if self.int_k(x) == Some((32, own)) => Some((place, offset)),
            _ => None,
        }
    }

    /// `v`, or `x` where it is the lesser of `x` and a constant that `most` takes.
    fn under_a_bound(&self, v: V, most: impl Fn(u64) -> bool) -> V {
        let bound = |v: V| self.int_k(v).is_some_and(|(_, k)| most(k));
        match self.call_of(v) {
            Some(("dx.op.binary.i32", &[op, x, y])) if self.int_value(op) == Some(40) => {
                if bound(y) {
                    x
                } else if bound(x) {
                    y
                } else {
                    v
                }
            }
            _ => v,
        }
    }

    /// Instruction `i` as a read that rows can stand for, if it is one.
    fn held_read(&self, i: u32, known: &[Option<Low>], sums: &mut HashMap<u32, Sum>) -> Option<Held> {
        let (place, offset) = self.place_read(i)?;
        let offset = self.under_a_bound(offset, |most| most == u64::from(BOUND));
        let low = self.low_of(offset, known)?;
        let from = low.low % ROW;
        if low.bits < ROW.trailing_zeros()
            || from % 4 != 0
            || low.when.is_some_and(|shift| !self.on_a_row_where(shift, place, known))
        {
            return None;
        }
        let (against, sum) = self.held_against(offset);
        let mut row = self.sum_of(sum, known, sums, DEPTH)?;
        // At a fixed place of the view, or in a record not too far on, the sum stays below 2^32: a
        // place in the heap is below 2^31 (`CONSTANTS_REACH`). Of a shift that is no such place
        // nothing is known, whatever row it is on.
        let begins = |x: V| matches!(x, V::Inst(x) if self.on_a_row_where(x, place, known));
        let fixed = row.at <= BOUND && matches!(row.terms[..], [(x, 1)] if begins(V::Inst(x)));
        let strays =
            !fixed && against.is_none_or(|(shift, at)| !begins(shift) || self.known_u32_max(at, 8) > BOUND);
        row.at = row.at.wrapping_sub(from);
        let against = against.map(|(shift, _)| shift).filter(|_| strays);
        Some(Held { place, from, row, strays, against })
    }

    /// Whether the low bits of a row are 0 in the value of instruction `x` where `place` holds: a
    /// view's shift, which is then where its bytes begin in the heap (`Lower::listed_shift`).
    fn on_a_row_where(&self, x: u32, place: V, known: &[Option<Low>]) -> bool {
        match self.insts[x as usize].op {
            Op::Select(test, begins, _) if self.same_test(test, place) => {
                self.low_of(begins, known).is_some_and(|k| k.always().zeros() >= ROW.trailing_zeros())
            }
            _ => false,
        }
    }

    /// Whether `a` and `b` are one condition: the same value, or both the top bit of one word.
    fn same_test(&self, a: V, b: V) -> bool {
        a == b || self.top_bit_of(a).is_some_and(|word| self.top_bit_of(b) == Some(word))
    }

    /// The word whose top bit condition `c` is.
    fn top_bit_of(&self, c: V) -> Option<V> {
        let op = |v: V| match v {
            V::Inst(i) => Some(&self.insts[i as usize].op),
            _ => None,
        };
        let is = |v: V, k: u64| self.int_k(v) == Some((32, k));
        match *op(c)? {
            Op::Cmp(pred::SLT, word, zero) if is(zero, 0) => Some(word),
            Op::Cmp(pred::NE, top, zero) if is(zero, 0) => match *op(top)? {
                Op::Bin(Bin::LShr, word, by) if is(by, 31) => Some(word),
                _ => None,
            },
            _ => None,
        }
    }

    /// Where `v` is a sum kept outside the view when it passes 2^32 (`Lower::shifted`: `at`, or
    /// `at + shift` where that is not below `shift`): the shift and `at`; and the sum. Else `v`.
    fn held_against(&self, v: V) -> (Option<(V, V)>, V) {
        let op = |v: V| match v {
            V::Inst(i) => Some(&self.insts[i as usize].op),
            _ => None,
        };
        let Some(&Op::Select(past, at, sum)) = op(v) else {
            return (None, v);
        };
        let shift = match op(sum) {
            Some(&Op::Bin(Bin::Add, x, shift)) if x == at => shift,
            Some(&Op::Bin(Bin::Add, shift, x)) if x == at => shift,
            _ => return (None, v),
        };
        match op(past) {
            Some(&Op::Cmp(pred::IULT, x, y)) if (x, y) == (sum, shift) => (Some((shift, at)), sum),
            _ => (None, v),
        }
    }

    /// `v` as a sum; `None` for what is no number of 32 bits.
    fn sum_of(&self, v: V, known: &[Option<Low>], sums: &mut HashMap<u32, Sum>, depth: u32) -> Option<Sum> {
        let i = match (v, self.int_k(v)) {
            (_, Some((32, k))) => return Some(Sum::number(k as u32)),
            (V::Inst(i), _) if self.int_bits(self.insts[i as usize].ty) == Some(32) => i,
            _ => return None,
        };
        if let Some(found) = sums.get(&i) {
            return Some(found.clone());
        }
        let number = |v: V| self.int_k(v).map(|k| k.1 as u32);
        // Whether all the bits of `n` are 0 in `x`: `x | n` is then their sum.
        let apart = |x: V, n: u32| {
            let zeros = self.low_of(x, known).map_or(0, |k| k.always().zeros());
            u32::BITS - n.leading_zeros() <= zeros
        };
        let mut of = |v: V| if depth == 0 { None } else { self.sum_of(v, known, sums, depth - 1) };
        let mut times = |x: V, n: u32| of(x).map(|x| Sum::default().and(&x, n));
        let made = match self.insts[i as usize].op {
            Op::Bin(Bin::Add, x, y) => times(x, 1).and_then(|x| times(y, 1).map(|y| x.and(&y, 1))),
            Op::Bin(Bin::Sub, x, y) => times(x, 1).and_then(|x| times(y, u32::MAX).map(|y| x.and(&y, 1))),
            Op::Bin(Bin::Mul, x, y) => match (number(x), number(y)) {
                (_, Some(n)) => times(x, n),
                (Some(n), _) => times(y, n),
                _ => None,
            },
            Op::Bin(Bin::Shl, x, y) => number(y).filter(|&n| n < 32).and_then(|n| times(x, 1 << n)),
            Op::Bin(Bin::Or, x, y) => match (number(x), number(y)) {
                (_, Some(n)) if apart(x, n) => times(x, 1).map(|x| x.and(&Sum::number(n), 1)),
                (Some(n), _) if apart(y, n) => times(y, 1).map(|y| y.and(&Sum::number(n), 1)),
                _ => None,
            },
            // IMad, UMad
            Op::Call(f, ref args) if self.funcs[f as usize].name == "dx.op.tertiary.i32" => match args[..] {
                [op, x, y, z] if matches!(self.int_value(op), Some(48 | 49)) => match (number(x), number(y)) {
                    (_, Some(n)) => times(x, n).and_then(|x| times(z, 1).map(|z| x.and(&z, 1))),
                    (Some(n), _) => times(y, n).and_then(|y| times(z, 1).map(|z| y.and(&z, 1))),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let sum = made.filter(|s| s.terms.len() <= TERMS).unwrap_or_else(|| Sum::value(i));
        sums.insert(i, sum.clone());
        Some(sum)
    }

    /// The rows `reads` take their dwords out of; and of each dword, which row and which dword of it.
    ///
    /// Where a read begins in one row and goes on into the next, that is the row of whoever begins
    /// there only if its offset cannot pass 2^32. Where it can, one that begins in the row before
    /// the view's first is outside the view whole, and gives zeros for the dwords in it too: those
    /// have a row of their own, found from such a read alone.
    fn rows_of(&self, reads: &[u32], held: &[Option<Held>], takers: &Takers) -> (Vec<Row>, Dwords) {
        let (mut rows, mut dwords) = (Vec::<Row>::new(), Dwords::new());
        for &read in reads {
            let Some(Held { from, row, strays, against, .. }) = &held[read as usize] else {
                continue;
            };
            for lane in (0..4).filter(|&lane| takers[&read].iter().any(|t| t.1 == lane)) {
                let byte = from + 4 * lane;
                let next = byte >= ROW;
                let after = next && *strays;
                let mut row = row.clone();
                if next && !after {
                    row.at = row.at.wrapping_add(ROW);
                }
                let same = |r: &Row| r.row == row && r.against == *against && r.after == after;
                let n = rows.iter().position(same).unwrap_or_else(|| {
                    rows.push(Row { row, against: *against, after, by: read, next, lanes: 0, taken: 0 });
                    rows.len() - 1
                });
                if rows[n].next && !next {
                    (rows[n].by, rows[n].next) = (read, false);
                }
                rows[n].lanes |= 1 << (byte % ROW / 4);
                rows[n].taken += 1;
                dwords.insert((read, lane), (n, byte % ROW / 4));
            }
        }
        (rows, dwords)
    }

    /// Of each instruction of block `b`, how many answers of memory asked for in it have to be there
    /// first, each asked for with the one before: with none it can go at once.
    fn rounds(&self, b: usize, effects: &[Effect]) -> HashMap<u32, u32> {
        let mut rounds: HashMap<u32, u32> = HashMap::new();
        for &i in &self.blocks[b].body {
            let mut n = 0;
            for_each_operand(&self.insts[i as usize].op, |v| {
                if let V::Inst(x) = v
                    && let Some(&before) = rounds.get(&x)
                {
                    n = n.max(before + u32::from(self.class(effects, x) == Effect::Reads));
                }
            });
            rounds.insert(i, n);
        }
        rounds
    }

    /// The first reads of `b`, a part of a block, for which a test of their word spares `worth`
    /// fetches: reads that wait for as many answers as each other (`rounds`, of that block), so that
    /// none waits for another's.
    fn next_rows(
        &self,
        b: usize,
        held: &[Option<Held>],
        takers: &Takers,
        effects: &[Effect],
        rounds: &HashMap<u32, u32>,
        worth: u32,
    ) -> Option<Group> {
        let body = &self.blocks[b].body;
        // (the reads a test made are past the end of `held`)
        let held_at = |i: u32| held.get(i as usize).and_then(Option::as_ref);
        for (first, &read) in body.iter().enumerate() {
            let Some(&Held { place, .. }) = held_at(read) else {
                continue;
            };
            let (mut reads, mut ahead) = (Vec::new(), Vec::new());
            let mut fenced = false;
            for &i in body.iter().skip(first).take(REACH) {
                // (nothing goes past a store, a barrier or a question to the other lanes)
                let class = self.class(effects, i);
                if matches!(class, Effect::Writes | Effect::Lanes) {
                    fenced = true;
                    break;
                }
                let same = || held_at(i).is_some_and(|h| self.same_test(h.place, place));
                if rounds[&i] == rounds[&read] && reads.len() < MOST && same() {
                    reads.push(i);
                } else if rounds[&i] <= rounds[&read] && class == Effect::Reads {
                    ahead.push(i);
                }
            }
            // (one dword of a row that no other read wants is as good where it is)
            let (rows, dwords) = self.rows_of(&reads, held, takers);
            let shares = |i: u32| (0..4).any(|lane| dwords.get(&(i, lane)).is_some_and(|d| rows[d.0].taken > 1));
            let (reads, alone): (Vec<u32>, Vec<u32>) = reads.into_iter().partition(|&i| shares(i));
            ahead.extend(alone);
            let (rows, dwords) = self.rows_of(&reads, held, takers);
            let spared: u32 = rows.iter().map(|r| r.taken - 1).sum();
            if spared < worth {
                continue;
            }
            // (one that goes ahead takes the reads of its row past the reach along: they get a test
            // of their own there, and each would be alone with its row otherwise)
            for &i in body.iter().skip(first + REACH).take(if fenced { 0 } else { REACH }) {
                if matches!(self.class(effects, i), Effect::Writes | Effect::Lanes) {
                    break;
                }
                let Some(h) = held_at(i).filter(|_| rounds[&i] <= rounds[&read]) else {
                    continue;
                };
                let mate = |o: &Held| o.row == h.row && o.against == h.against && self.same_test(o.place, h.place);
                if ahead.iter().any(|&a| held_at(a).is_some_and(mate)) {
                    ahead.push(i);
                }
            }
            let first = body.iter().position(|i| Some(i) == reads.first())?;
            return Some(Group { place, reads, rows, dwords, first, ahead });
        }
        None
    }

    /// Ends block `b` at the first read of `group` with the test of their word, and gives the
    /// block where its two sides meet again: the rest of `b`, but for the reads that go ahead and
    /// what those and the later ones of the group need. Each of the reads' `takers` is then
    /// `moved` to a phi there.
    fn read_rows(&mut self, b: usize, group: &Group, takers: &Takers, moved: &mut HashMap<u32, V>) -> usize {
        let body = std::mem::take(&mut self.blocks[b].body);
        let end = self.blocks[b].term.take();
        let after: HashSet<u32> = body[group.first..].iter().copied().collect();
        let mut needed: HashSet<u32> = group.ahead.iter().copied().collect();
        let mut ask: Vec<u32> = group.reads.iter().chain(&group.ahead).copied().collect();
        while let Some(i) = ask.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                if let V::Inst(x) = v
                    && after.contains(&x)
                    && needed.insert(x)
                {
                    ask.push(x);
                }
            });
        }
        debug_assert!(group.reads.iter().all(|i| !needed.contains(i)), "none of the reads needs another");
        let (mut before, mut rest) = (Vec::new(), Vec::new());
        for (k, i) in body.into_iter().enumerate() {
            if group.reads.contains(&i) {
                continue;
            }
            if k < group.first || needed.contains(&i) {
                before.push(i);
            } else {
                rest.push(i);
            }
        }
        let (whole, as_were, join) = (self.new_block(), self.new_block(), self.new_block());
        self.blocks[b].body = before;
        self.terminate(b, Term::CondBr(group.place, whole, as_were));

        let view = self.view_of_rows(whole, group.reads[0]);
        let (zero, one, four, on_a_row) = (self.i32(0), self.i32(1), self.i32(4), self.i32(ROW));
        let (mut begins, mut got): (HashMap<u32, V>, Vec<V>) = (HashMap::new(), Vec::new());
        for row in &group.rows {
            let (load, args) = self.a_call(V::Inst(row.by));
            let mut n = match begins.get(&row.by) {
                Some(&n) => n,
                None => {
                    let n = self.bin(whole, Bin::LShr, args[2], four);
                    begins.insert(row.by, n);
                    n
                }
            };
            if row.next {
                n = self.bin(whole, Bin::Add, n, one);
            }
            // (the dwords up to the last one taken: a mask has no gaps)
            let mask = self.i8((1u8 << (u32::BITS - row.lanes.leading_zeros())) - 1);
            got.push(self.call(whole, load, vec![args[0], view, n, zero, mask, on_a_row]));
        }
        for &read in &group.reads {
            let (load, args) = self.a_call(V::Inst(read));
            let here = self.call(as_were, load, args);
            let mut lanes: [Option<V>; 4] = [None; 4];
            for &(taker, lane) in &takers[&read] {
                let v = match lanes[lane as usize] {
                    Some(v) => v,
                    None => {
                        let (row, dword) = group.dwords[&(read, lane)];
                        let (x, y) = (self.extract(whole, got[row], dword), self.extract(as_were, here, lane));
                        // (one read takes its dwords as floats, another as integers)
                        let ty = self.type_of(y);
                        let x = if self.type_of(x) == ty { x } else { self.cast(whole, Cast::Bitcast, x, ty) };
                        let v = self.phi(join, ty);
                        self.set_phi(v, vec![(x, whole), (y, as_were)]);
                        lanes[lane as usize] = Some(v);
                        v
                    }
                };
                moved.insert(taker, v);
            }
        }
        self.terminate(whole, Term::Br(join));
        self.terminate(as_were, Term::Br(join));
        self.blocks[join].body = rest;
        self.blocks[join].term = end;
        // What came next is now reached from the join (`b` itself, if it goes round to its top).
        for &next in successors(end).iter() {
            for n in 0..self.blocks[next].phis.len() {
                let p = self.blocks[next].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    for (_, from) in incoming {
                        if *from == b {
                            *from = join;
                        }
                    }
                }
            }
        }
        join
    }

    /// The function and the arguments of the call `v` is the result of: a read, or a handle.
    fn a_call(&self, v: V) -> (V, Vec<V>) {
        if let V::Inst(i) = v
            && let Op::Call(f, args) = &self.insts[i as usize].op
        {
            return (V::Func(*f), args.clone());
        }
        unreachable!("reads and handles are made by calls")
    }

    /// The handle of the heap's view of rows, made in block `b` the way read `i`'s was.
    fn view_of_rows(&mut self, b: usize, i: u32) -> V {
        let (_, read) = self.a_call(V::Inst(i));
        let (annotate, said) = self.a_call(read[1]);
        let (of_heap, made) = self.a_call(said[1]);
        let (slot, no) = (self.i32(row_view_slot()), self.bool(false));
        let view = self.call(b, of_heap, vec![made[0], slot, no, no]);
        let (kind, stride, ty) = (self.i32(VIEW_OF_ROWS), self.i32(ROW), self.type_of(said[2]));
        let props = self.aggregate(ty, &[kind, stride]);
        self.call(b, annotate, vec![said[0], view, props])
    }
}

#[cfg(test)]
mod rows_tests;
