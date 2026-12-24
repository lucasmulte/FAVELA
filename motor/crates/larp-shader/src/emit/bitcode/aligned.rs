//! What the raw reads begin on (FAVELA 22/12, s28-dicas; `LARP_RAW_ALIGN`, off by default).
//!
//! `dx.op.rawBufferLoad` says what its byte offset is a multiple of, and a view's handle what its
//! first byte is. The lowering says 4 and nothing: the least D3D asks for, and all that HLSL lets
//! a native game say. With no more than that a compiler cannot tell that four dwords lie in one
//! row of 16 bytes, and in the title's programs a read of four became some 3.3 fetches (2.9 to 3.5,
//! fitted over 436 programs: this DXIL beside the code NVIDIA's driver made of it), where buffers
//! are most of what the texture units are asked for. Whether fewer fetches are also a shorter wait
//! is another question, and `align_bench` asks it.
//!
//! Most of those reads do begin on a row, and the program's own arithmetic says so (a record of 64
//! bytes, a field at 16). What is not known before it runs is the shift the host adds to every
//! read of a view that begins between two rows (0, 4, 8 or 12 bytes: `SLOT_SHIFTS`). So:
//!
//! - what is known of the low bits of every 32-bit value is worked out over the whole program,
//!   outright or while a shift is 0 ([`Low`]);
//! - a read that begins on 8 or 16 bytes whatever the shifts are says so;
//! - where only a shift stands in the way, the reads it holds back go behind one test of it
//!   (`guards`): on one side they say what they begin on, on the other they are as they were.
//!
//! What a read returns does not depend on what it says: the views and the offsets are the same on
//! both sides, and each claim holds wherever it is made. This is the last pass over the module:
//! none of the others knows one read in two forms.

use std::collections::HashMap;

use super::opt::Effect;
use super::{Bin, Cast, Const, Module, Op, Term, V, for_each_operand, map_operands, pred, successors};
use crate::emit::shader::{SHIFT_IN_WORD_AT, SLOT_SHIFTS};

/// The bytes of a row: the most worth saying of an offset, and what D3D12 has a raw view begin on
/// (`D3D12_RAW_UAV_SRV_BYTE_ALIGNMENT`).
pub(super) const ROW: u32 = 16;
/// The first word of the properties of a raw read-only view.
const RAW_VIEW: i64 = 11;
/// The same, with what the view begins on: `BaseAlignLog2`, bits 8 to 11.
const RAW_VIEW_ON_A_ROW: u32 = 11 | ROW.trailing_zeros() << 8;
/// How far apart, in instructions of one block, the reads behind one test may stand.
const REACH: usize = 96;
/// The most reads behind one test.
const MOST: usize = 8;
/// The fewest fetches a test must spare while the shift is 0.
const WORTH: u32 = 3;
/// The rounds in which what is known of the values has to settle (the title's programs take two or
/// three).
const ROUNDS: usize = 48;

/// What is known of the low bits of a 32-bit value: the low `bits` of them are those of `low`
/// (whose other bits are 0). Always, or with `when` only while the low 4 bits of that
/// instruction's value are 0.
///
/// `when` names a value of now. A fact is made of its operands' where it is computed, below the
/// instruction it hangs on; and since every way to a use of a value goes through the value, no way
/// can read the shift again after it and not the value too. A phi is the exception: it takes a
/// value from before (a loop's last pass), and keeps a condition only on what is above its block
/// ([`Module::low_of_inst`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Low {
    pub(super) bits: u32,
    pub(super) low: u32,
    pub(super) when: Option<u32>,
}

impl Low {
    const NOTHING: Low = Low { bits: 0, low: 0, when: None };

    fn new(bits: u32, low: u32, when: Option<u32>) -> Low {
        match bits {
            0 => Low::NOTHING,
            1..32 => Low { bits, low: low & ((1 << bits) - 1), when },
            _ => Low { bits: 32, low, when },
        }
    }

    fn exact(x: u32) -> Low {
        Low { bits: 32, low: x, when: None }
    }

    /// The value of instruction `i`, taken for a shift: on a row while its own low bits are 0.
    fn shift(i: u32) -> Low {
        Low { bits: 4, low: 0, when: Some(i) }
    }

    /// How many of its low bits are known to be 0.
    pub(super) fn zeros(self) -> u32 {
        self.low.trailing_zeros().min(self.bits)
    }

    /// What of it holds whatever the shifts are.
    pub(super) fn always(self) -> Low {
        if self.when.is_none() { self } else { Low::NOTHING }
    }
}

/// What `rule` (the known low bits of a result out of its operands') says of a result, from what
/// always holds of `a` and `b`; or, where that leaves the place in a row open and says less, from
/// all that is known of them.
fn from_two(a: Low, b: Low, rule: impl Fn(Low, Low) -> (u32, u32)) -> Low {
    let (bits, low) = rule(a.always(), b.always());
    let always = Low::new(bits, low, None);
    let when = match (a.when, b.when) {
        (None, None) => return always,
        // (two shifts: nothing is known while only one of them is 0)
        (Some(x), Some(y)) if x != y => return always,
        (x, y) => x.or(y),
    };
    if always.bits >= ROW.trailing_zeros() {
        return always;
    }
    let (bits, low) = rule(a, b);
    let all = Low::new(bits, low, when);
    if all.bits > always.bits { all } else { always }
}

fn from_one(a: Low, rule: impl Fn(Low) -> (u32, u32)) -> Low {
    from_two(a, Low::NOTHING, |a, _| rule(a))
}

fn sum(a: Low, b: Low) -> (u32, u32) {
    (a.bits.min(b.bits), a.low.wrapping_add(b.low))
}

fn difference(a: Low, b: Low) -> (u32, u32) {
    (a.bits.min(b.bits), a.low.wrapping_sub(b.low))
}

/// `a * b`, where what is not known of either begins at its bit `bits`.
fn product(a: Low, b: Low) -> (u32, u32) {
    let mut bits = a.bits + b.bits;
    if a.low != 0 {
        bits = bits.min(b.bits + a.low.trailing_zeros());
    }
    if b.low != 0 {
        bits = bits.min(a.bits + b.low.trailing_zeros());
    }
    (bits, a.low.wrapping_mul(b.low))
}

/// `a & b`: a bit is known where both are, and where either is known to be 0.
fn masked(a: Low, b: Low) -> (u32, u32) {
    let known = |x: Low| if x.bits >= 32 { u32::MAX } else { (1 << x.bits) - 1 };
    let (ka, kb) = (known(a), known(b));
    let k = (ka & kb) | (ka & !a.low) | (kb & !b.low);
    (k.trailing_ones(), a.low & b.low)
}

/// Either of the two.
fn either(a: Low, b: Low) -> (u32, u32) {
    (a.bits.min(b.bits).min((a.low ^ b.low).trailing_zeros()), a.low)
}

/// A read that only a shift keeps from saying more.
#[derive(Debug, Clone, Copy)]
struct Behind {
    /// The instruction the shift is the value of.
    shift: u32,
    /// What the read begins on while the shift is 0.
    align: u32,
    /// The fetches spared then.
    spares: u32,
}

/// Reads of one block to go behind one test of `shift`.
struct Group {
    shift: u32,
    /// Each with what it begins on while the shift is 0.
    reads: Vec<(u32, u32)>,
    /// The places in the block of the first and the last.
    first: usize,
    last: usize,
}

/// What [`Module::say_alignments`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Said {
    /// The reads that say more than before, always.
    pub always: u32,
    /// The reads that say more on one side of a test, and the tests.
    pub guarded: u32,
    pub tests: u32,
}

impl Module {
    /// Has the raw reads through the view heap say what they begin on: see the top of the file.
    /// With `guards`, the ones only a view's shift holds back too. The module is left as it was,
    /// to the byte, where no read has more to say.
    pub(crate) fn say_alignments(&mut self, guards: bool) -> Said {
        let mut said = Said::default();
        let Some(known) = self.low_bits() else {
            return said;
        };
        let reached = self.reached();
        let (mut views, mut always) = (Vec::new(), Vec::new());
        let mut behind: Vec<Option<Behind>> = vec![None; self.insts.len()];
        for blk in self.blocks.iter().zip(&reached).filter(|x| *x.1).map(|x| x.0) {
            for &i in &blk.body {
                if self.raw_heap_view(V::Inst(i)) {
                    views.push(i);
                }
                let Some((offset, dwords, says)) = self.wide_read(i) else {
                    continue;
                };
                let low = self.low_of(offset, &known).unwrap_or(Low::NOTHING);
                let align = 1 << low.zeros().min(ROW.trailing_zeros());
                if align < 8 || align <= says {
                    continue;
                }
                match low.when {
                    None => always.push((i, align)),
                    Some(shift) => {
                        let spares = dwords - dwords.div_ceil(align / 4);
                        behind[i as usize] = Some(Behind { shift, align, spares });
                    }
                }
            }
        }
        for &(i, align) in &always {
            let align = self.i32(align);
            if let Op::Call(_, args) = &mut self.insts[i as usize].op {
                args[5] = align;
            }
        }
        said.always = always.len() as u32;
        if guards {
            (said.guarded, said.tests) = self.guard_reads(behind, &reached);
        }
        if said.always + said.guarded > 0 {
            let (word, zero) = (self.i32(RAW_VIEW_ON_A_ROW), self.i32(0));
            for i in views {
                let Op::Call(_, args) = &self.insts[i as usize].op else {
                    continue;
                };
                let ty = self.type_of(args[2]);
                let props = self.aggregate(ty, &[word, zero]);
                if let Op::Call(_, args) = &mut self.insts[i as usize].op {
                    args[2] = props;
                }
            }
        }
        said
    }

    /// Whether `h` is the handle of a raw read-only view picked from the view heap
    /// (`Shader::heap_handle`), with nothing said yet of what it begins on.
    pub(super) fn raw_heap_view(&self, h: V) -> bool {
        let Some(("dx.op.annotateHandle", &[_, made, V::Const(props)])) = self.call_of(h) else {
            return false;
        };
        let Const::Aggregate(words) = &self.consts[props as usize].1 else {
            return false;
        };
        let word = |n: usize| words.get(n).map(|&w| &self.consts[w as usize].1);
        matches!(self.call_of(made), Some(("dx.op.createHandleFromHeap", _)))
            && matches!(word(0), Some(&Const::Int(RAW_VIEW)))
            && matches!(word(1), Some(&Const::Int(0)))
    }

    /// If instruction `i` reads several dwords through such a view: its byte offset, how many
    /// dwords, and what it says the offset is a multiple of.
    fn wide_read(&self, i: u32) -> Option<(V, u32, u32)> {
        let (name, &[_, view, offset, element, mask, says]) = self.call_of(V::Inst(i))? else {
            return None;
        };
        if !matches!(name, "dx.op.rawBufferLoad.i32" | "dx.op.rawBufferLoad.f32")
            || !self.is_undef(element)
            || !self.raw_heap_view(view)
        {
            return None;
        }
        let dwords = match self.int_k(mask)?.1 {
            0b11 => 2,
            0b111 => 3,
            0b1111 => 4,
            _ => return None,
        };
        Some((offset, dwords, self.int_k(says)?.1 as u32))
    }

    /// Whether instruction `i` is a view's shift as the lowering reads it: from the host's table
    /// of them, or out of the view's word in a list ([`SHIFT_IN_WORD_AT`], in bytes).
    fn reads_a_shift(&self, i: u32) -> bool {
        let entry = |v: V| {
            matches!(v, V::Inst(x) if matches!(self.insts[x as usize].op,
                Op::Extract(V::Inst(load), 0..=3) if self.host_slot_read(load, &[SLOT_SHIFTS])))
        };
        let above_the_slot = |v: V| {
            matches!(v, V::Inst(x) if matches!(self.insts[x as usize].op,
                Op::Bin(Bin::LShr, _, by) if self.int_k(by) == Some((32, u64::from(SHIFT_IN_WORD_AT - 2)))))
        };
        match self.insts[i as usize].op {
            Op::Extract(..) => entry(V::Inst(i)),
            Op::Cast(Cast::Bitcast, x) => entry(x),
            Op::Bin(Bin::And, x, y) => {
                let twelve = |v: V| self.int_k(v) == Some((32, 12));
                (above_the_slot(x) && twelve(y)) || (above_the_slot(y) && twelve(x))
            }
            _ => false,
        }
    }

    /// What is known of the low bits of `v`; `None`: not worked out yet.
    pub(super) fn low_of(&self, v: V, known: &[Option<Low>]) -> Option<Low> {
        match (v, self.int_k(v)) {
            (V::Inst(i), _) => known[i as usize],
            (_, Some((32, k))) => Some(Low::exact(k as u32)),
            _ => Some(Low::NOTHING),
        }
    }

    /// What is known of the low bits of instruction `i`'s value, from what is known of its
    /// operands'. `above`: whether an instruction stands in another block than this one, that
    /// every way to this one goes through.
    fn low_of_inst(&self, i: u32, known: &[Option<Low>], above: impl Fn(u32) -> bool) -> Low {
        let inst = &self.insts[i as usize];
        if self.int_bits(inst.ty) != Some(32) {
            return Low::NOTHING;
        }
        if self.reads_a_shift(i) {
            return Low::shift(i);
        }
        let of = |v: V| self.low_of(v, known).unwrap_or(Low::NOTHING);
        let is_shift = |v: V| matches!(v, V::Inst(x) if of(v) == Low::shift(x));
        // A value that is one of several, each of them a shift or on a row, is a shift itself (its
        // own test is then the nearest one: not that of a shift another way would have taken).
        let picks_a_shift = |all: &[V]| {
            all.iter().any(|&v| is_shift(v))
                && all.iter().all(|&v| is_shift(v) || of(v).always().zeros() >= ROW.trailing_zeros())
        };
        match &inst.op {
            Op::Bin(op, x, y) => {
                let (a, b) = (of(*x), of(*y));
                let by = self.int_k(*y).filter(|k| k.1 < 32).map(|k| k.1 as u32);
                match (op, by) {
                    (Bin::Add, _) => from_two(a, b, sum),
                    (Bin::Sub, _) => from_two(a, b, difference),
                    (Bin::Or, _) => from_two(a, b, |a, b| (a.bits.min(b.bits), a.low | b.low)),
                    (Bin::Xor, _) => from_two(a, b, |a, b| (a.bits.min(b.bits), a.low ^ b.low)),
                    (Bin::And, _) => from_two(a, b, masked),
                    (Bin::Mul, _) => from_two(a, b, product),
                    (Bin::Shl, Some(by)) => from_one(a, |a| (a.bits + by, a.low << by)),
                    // (whatever it is shifted by, it keeps the zeros it had)
                    (Bin::Shl, None) => from_one(a, |a| (a.zeros(), 0)),
                    (Bin::LShr | Bin::AShr, Some(by)) => from_one(a, |a| (a.bits.saturating_sub(by), a.low >> by)),
                    _ => Low::NOTHING,
                }
            }
            Op::Select(_, x, y) if picks_a_shift(&[*x, *y]) => Low::shift(i),
            Op::Select(_, x, y) => from_two(of(*x), of(*y), either),
            Op::Phi(incoming) => {
                // (a value not worked out yet comes round a loop: it is asked again the next round)
                let values: Vec<V> = incoming.iter().map(|x| x.0).filter(|&v| self.low_of(v, known).is_some()).collect();
                if picks_a_shift(&values) {
                    return Low::shift(i);
                }
                let any = |part: fn(Low) -> Low| {
                    values.iter().map(|&v| part(of(v))).reduce(|a, b| from_two(a, b, either)).unwrap_or(Low::NOTHING)
                };
                let all = any(std::convert::identity);
                match all.when {
                    Some(shift) if !above(shift) => any(Low::always),
                    _ => all,
                }
            }
            Op::Call(f, args) => match (self.funcs[*f as usize].name.as_str(), &args[..]) {
                // IMax, IMin, UMax, UMin
                ("dx.op.binary.i32", &[op, x, y]) if matches!(self.int_value(op), Some(37..=40)) => {
                    from_two(of(x), of(y), either)
                }
                // IMad, UMad
                ("dx.op.tertiary.i32", &[op, x, y, z]) if matches!(self.int_value(op), Some(48 | 49)) => {
                    from_two(from_two(of(x), of(y), product), of(z), sum)
                }
                // (another lane's value: its shift need not be this lane's)
                ("dx.op.waveReadLaneFirst.i32", &[_, x]) if is_shift(x) => Low::shift(i),
                ("dx.op.waveReadLaneFirst.i32", &[_, x]) => of(x).always(),
                _ => Low::NOTHING,
            },
            _ => Low::NOTHING,
        }
    }

    /// What is known of the low bits of every value the program computes; `None` if that does not
    /// settle. What it settles on holds: it follows for every instruction from the same facts of
    /// its operands, so whatever has been computed so far bears it out. (And nothing follows from
    /// anything.)
    pub(super) fn low_bits(&self) -> Option<Vec<Option<Low>>> {
        if self.blocks.is_empty() {
            return None;
        }
        let (order, _, idom) = self.analyze();
        let mut home = vec![usize::MAX; self.insts.len()];
        for &b in &order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                home[i as usize] = b;
            }
        }
        let above = |i: u32, mut b: usize| {
            while b != 0 {
                b = idom[b];
                if b == home[i as usize] {
                    return true;
                }
            }
            false
        };
        let mut known: Vec<Option<Low>> = vec![None; self.insts.len()];
        // The phis that still change halfway (two of one loop can go on trading what they are):
        // nothing is known of them.
        let mut restless = vec![false; self.insts.len()];
        for round in 0..ROUNDS {
            let mut settled = true;
            for &b in &order {
                let blk = &self.blocks[b];
                for (n, &i) in blk.phis.iter().chain(&blk.body).enumerate() {
                    let is_phi = n < blk.phis.len();
                    let mut now = match restless[i as usize] {
                        true => Low::NOTHING,
                        false => self.low_of_inst(i, &known, |shift| above(shift, b)),
                    };
                    if known[i as usize] == Some(now) {
                        continue;
                    }
                    if is_phi && round >= ROUNDS / 2 {
                        restless[i as usize] = true;
                        now = Low::NOTHING;
                    }
                    known[i as usize] = Some(now);
                    settled = false;
                }
            }
            if settled {
                return Some(known);
            }
        }
        None
    }

    /// Puts the reads of `behind` that are worth it behind tests of their shifts: how many reads,
    /// and how many tests.
    fn guard_reads(&mut self, mut behind: Vec<Option<Behind>>, reached: &[bool]) -> (u32, u32) {
        // Who takes which dword out of each: a read whose result goes anywhere else stays.
        let mut takers: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
        for (i, read) in behind.iter().enumerate() {
            if read.is_some() {
                takers.insert(i as u32, Vec::new());
            }
        }
        if takers.is_empty() {
            return (0, 0);
        }
        for blk in self.blocks.iter().zip(reached).filter(|x| *x.1).map(|x| x.0) {
            for &i in blk.phis.iter().chain(&blk.body) {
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
        }
        for (i, read) in behind.iter_mut().enumerate() {
            if takers.get(&(i as u32)).is_none_or(|all| all.is_empty()) {
                *read = None;
            }
        }
        let effects = self.effects();
        let mut moved: HashMap<u32, V> = HashMap::new();
        let (mut guarded, mut tests) = (0, 0);
        let mut todo: Vec<usize> = (0..self.blocks.len()).rev().filter(|&b| reached[b]).collect();
        while let Some(b) = todo.pop() {
            let Some(group) = self.next_group(b, &behind, &effects) else {
                continue;
            };
            guarded += group.reads.len() as u32;
            tests += 1;
            let join = self.split_on(b, &group, &takers, &mut moved);
            // (what stood between those reads may hold others, before the test or after it)
            todo.extend([join, b]);
        }
        if tests == 0 {
            return (0, 0);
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
        (guarded, tests)
    }

    /// The first reads of block `b` that are worth one test of their shift.
    fn next_group(&self, b: usize, behind: &[Option<Behind>], effects: &[Effect]) -> Option<Group> {
        let body = &self.blocks[b].body;
        // (the reads a split made are past the end of `behind`: they have said it)
        let held_back = |i: u32| behind.get(i as usize).copied().flatten();
        for (first, &read) in body.iter().enumerate() {
            let Some(Behind { shift, .. }) = held_back(read) else {
                continue;
            };
            let mut group = Group { shift, reads: Vec::new(), first, last: first };
            let mut spared = 0;
            // What needs one of the reads: it cannot stand before the test.
            let mut waiting = Vec::new();
            for (k, &i) in body.iter().enumerate().skip(first).take(REACH) {
                // (nothing goes past a store, a barrier or a question to the other lanes)
                if matches!(self.class(effects, i), Effect::Writes | Effect::Lanes) {
                    break;
                }
                let waits = self.reads_any(i, &waiting);
                match held_back(i) {
                    Some(read) if read.shift == shift && !waits && group.reads.len() < MOST => {
                        group.reads.push((i, read.align));
                        group.last = k;
                        spared += read.spares;
                        waiting.push(i);
                    }
                    _ if waits => waiting.push(i),
                    _ => {}
                }
            }
            if spared >= WORTH {
                return Some(group);
            }
        }
        None
    }

    /// Whether instruction `i` reads a value of one of `of`.
    fn reads_any(&self, i: u32, of: &[u32]) -> bool {
        let mut any = false;
        for_each_operand(&self.insts[i as usize].op, |v| any |= matches!(v, V::Inst(x) if of.contains(&x)));
        any
    }

    /// Ends block `b` at the reads of `group` with the test of their shift, and gives the block
    /// where its two sides meet again: the rest of `b`, after what stood between the reads and
    /// needs them. Each of the reads' `takers` is then `moved` to a phi there.
    fn split_on(
        &mut self,
        b: usize,
        group: &Group,
        takers: &HashMap<u32, Vec<(u32, u32)>>,
        moved: &mut HashMap<u32, V>,
    ) -> usize {
        let body = std::mem::take(&mut self.blocks[b].body);
        let end = self.blocks[b].term.take();
        let (mut before, mut after, mut waiting) = (Vec::new(), Vec::new(), Vec::new());
        for (k, i) in body.into_iter().enumerate() {
            if k > group.last {
                after.push(i);
            } else if group.reads.iter().any(|read| read.0 == i) {
                waiting.push(i);
            } else if self.reads_any(i, &waiting) {
                waiting.push(i);
                after.push(i);
            } else {
                before.push(i);
            }
        }
        debug_assert!(before.len() >= group.first, "nothing before the first read needs one of them");
        let (wide, narrow, join) = (self.new_block(), self.new_block(), self.new_block());
        self.blocks[b].body = before;
        let (in_a_row, zero) = (self.i32(ROW - 1), self.i32(0));
        let low = self.bin(b, Bin::And, V::Inst(group.shift), in_a_row);
        let on_a_row = self.cmp(b, pred::EQ, low, zero);
        self.terminate(b, Term::CondBr(on_a_row, wide, narrow));
        for &(read, align) in &group.reads {
            let Op::Call(f, args) = self.insts[read as usize].op.clone() else {
                unreachable!("a read is a call");
            };
            let mut says_more = args.clone();
            says_more[5] = self.i32(align);
            let there = self.call(wide, V::Func(f), says_more);
            let here = self.call(narrow, V::Func(f), args);
            let mut lanes: [Option<V>; 4] = [None; 4];
            for &(taker, lane) in &takers[&read] {
                let v = match lanes[lane as usize] {
                    Some(v) => v,
                    None => {
                        let (x, y) = (self.extract(wide, there, lane), self.extract(narrow, here, lane));
                        let ty = self.type_of(x);
                        let v = self.phi(join, ty);
                        self.set_phi(v, vec![(x, wide), (y, narrow)]);
                        lanes[lane as usize] = Some(v);
                        v
                    }
                };
                moved.insert(taker, v);
            }
        }
        self.terminate(wide, Term::Br(join));
        self.terminate(narrow, Term::Br(join));
        self.blocks[join].body = after;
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
}

#[cfg(test)]
mod aligned_tests;
