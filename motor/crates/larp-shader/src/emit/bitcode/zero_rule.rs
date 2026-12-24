//! The console's zero rule asked once (FAVELA 22/12 and 23/12: s28-zero, s28-idiomas, s28-solto and
//! s28-guardas; `LARP_ZERO_RULE_ONCE`, off by default). Licensed under GPL-3.0-or-later (see
//! LICENSE).
//!
//! The console's legacy product is +0 where a factor is 0, whatever the other one is. The
//! lowering writes that out (`legacy_mul`): `select (a == 0 || b == 0), +0, a * b`, two compares
//! and a select behind every product. But a zero times any number is a zero by itself: all the
//! rule changes is the sign of that zero, and the products of a zero and an infinity or a NaN,
//! which by themselves are a NaN. Two rewrites come of it:
//!
//! - A product that cannot be one of those is written plainly: a factor proven finite and never 0,
//!   two proven finite, a square, or a product whose every reader makes the same of a NaN and of
//!   +0 (`saturate`, `max(x, 0)`, `x > 0`). There is nothing left to ask.
//! - The other products of a straight stretch of code are written plainly too. One taken wrongly
//!   is a NaN, and arithmetic hands a NaN on: what is computed from it is what the rule gives, or
//!   a NaN. So the values where a NaN would be lost, and those read behind the stretch, are asked
//!   once whether one of them is a NaN ([`Asking::questions`]), and only the lanes where one is
//!   run the stretch again, as it was written, in a block of their own. What is read behind the
//!   stretch is chosen where the two ways meet; what hangs on the products and leads to no
//!   question waits until behind it, and is computed once.
//!
//! What stands behind a question sees the values the rule gives, to the bit, but for the sign of
//! two zeros: one whose sign nothing asks for ([`Module::zero_sign_asked`]), and one that is no
//! zero but a result too small for the card's floats, which the rule leaves with its sign.
//!
//! Where something can tell the sign of a zero, the plain product is `FMad(a, b, z)` with `z` a +0
//! the host's compiler cannot know (`HiddenZero` in `shader.rs`): one operation, a product rounded
//! once with a zero of it made +0. Without one it is `a * b + 0`, two. A literal +0 will not do:
//! NVIDIA's compiler leaves it out. Nor may a chain of plain products be written so where a depth
//! pass and the colour pass behind it must agree: given `k * (x * y)`, `precise` or not, that
//! compiler takes `(k * x) * y`, a unit in the last place away in a third of 7,997 tried on the
//! card (22/12), and in none given the multiply-add. So every product of a program of vertices is
//! one ([`Limits::fused`]). The multiply and an add behind it stay two instructions, as written.
//!
//! With [`Limits::after`], the products that keep a rule of their own (the copies', and those of
//! no stretch) have the zero asked of the product and not of the two factors: `a * b` where it is
//! a number other than 0, else +0 (the idea of s28-solto): two instructions for four, however many
//! lanes hold an infinity. A NaN that the console would carry on (a factor that is one, the other
//! not 0) is +0 then.
//!
//! What a stretch may hold: arithmetic, and texture reads that name their level. It ends before
//! anything else that hangs on its products (a store, an output, a discard, a derivative, a
//! read across lanes, a buffer read), before a write behind a read of its own (the copy would
//! read what was written), and once it holds enough products or its copy would keep too many
//! values alive that the program was done with ([`Limits`]). A stretch whose question costs more
//! than its rules did is left as it was.
//!
//! Nothing the card issues crosses a branch, so a question would hold back the memory reads
//! behind it until the products in front of it are known, which may have waited for memory
//! themselves. The reads further down the block that hang on nothing of the stretch go ahead of
//! its question ([`Asking::reads_ahead`]); those of the stretch itself run before it, on whatever
//! place its values give (a texture read outside its texture gives zeros).

use std::collections::{HashMap, HashSet};

use super::opt::{self, Effect};
use super::{
    Attr, Bin, Cast, Func, Inst, Module, Op, Term, Ty, TypeDef, V, for_each_operand, map_operands, pred, successors,
};

type Why = &'static str;

const MALFORMED: Why = "zero rule: the rewritten program is not well formed";

/// The reader that stands for a branch on a value.
const BRANCH: u32 = u32::MAX;
/// The fast-math flags that let a compiler write a NaN or an infinity off.
const LOOSE: u8 = 1 | 2 | 4;
/// The fewest products worth a question.
const FEWEST: usize = 4;
/// The most instructions of a copy: for each product, and besides.
const COPY: usize = 16;
const COPY_BESIDES: usize = 64;
/// The most readers followed to learn whether the sign of a zero is asked for.
const FOLLOWED: u32 = 96;
/// How far down the block reads are looked for that can go ahead of a question, and the most
/// products under the rule one of them may take along (as they were written).
const AHEAD: usize = 512;
const AHEAD_PRODUCTS: usize = 4;

// What a stretch saves and what its question costs, in hundredths of an instruction (after the
// times of the forms on an RTX 5090, 23/12: a question costs what the rule of three to six
// products does, and a rule asked of the product half of one asked of the factors).
const SAVED_SELECT: usize = 100;
const SAVED_TEST: usize = 60;
const SAVED_AFTER: usize = 100;
const COST_QUESTION: usize = 600;
const COST_ASKED: usize = 45;
const COST_SIGN: usize = 60;

// `dx.op` codes.
const FABS: i64 = 6;
const EXP: i64 = 21;
const SQRT: i64 = 24;
const RSQRT: i64 = 25;
const FMAD: i64 = 46;

/// How large a stretch may get, and how the products are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// The values the program is done with that a copy may keep alive.
    pub live: usize,
    /// The products asked about together; 0: no stretch is made.
    pub products: usize,
    /// The memory reads brought ahead of one question.
    pub reads: usize,
    /// What a stretch must save for each hundred its question costs.
    pub margin: usize,
    /// Whether the products that keep a rule have the zero asked of the product.
    pub after: bool,
    /// Whether the products with a quotient, a logarithm, an exponential or a reciprocal root for
    /// a factor keep their rule: what an ordinary 0 makes infinite is where the rule was wanted.
    pub wary: bool,
    /// Whether every plain product is a multiply-add. Without a zero for it none is plain.
    pub fused: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self { live: 24, products: 32, reads: 16, margin: 150, after: false, wary: false, fused: false }
    }
}

impl Limits {
    /// These on a card of AMD's (`amd`) or not. AMD's driver runs the comparison of a product with
    /// 0 as unordered ([`pred::ONE`]), which would give back the NaN the rule is there for.
    pub(crate) fn on(self, amd: bool) -> Self {
        Self { after: self.after && !amd, ..self }
    }
}

/// What the pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Once {
    /// Products with nothing to ask, and products asked about together.
    pub plain: u32,
    pub asked: u32,
    /// Those of both whose zero is made +0.
    pub signed: u32,
    /// The stretches, each with its question, and the values the questions ask.
    pub stretches: u32,
    pub values: u32,
    /// The instructions of the copies.
    pub again: u32,
    /// The memory reads brought ahead of a question.
    pub ahead: u32,
    /// Products that keep a rule of their own.
    pub left: u32,
    /// Those of them with the zero asked of the product.
    pub after: u32,
}

impl Once {
    /// Whether the program is written another way than it was.
    pub(crate) fn changed(&self) -> bool {
        self.plain + self.stretches + self.after > 0
    }
}

/// A product under the rule, as the lowering writes it.
#[derive(Debug, Clone, Copy)]
struct Product {
    /// `a * b` as it is, its fast-math flags, its factors.
    m: V,
    flags: u8,
    a: V,
    b: V,
    /// Whether `a`, whether `b` is asked to be zero.
    asks: [bool; 2],
    /// Whether `a * b` can be a NaN where the rule says zero, and something can tell.
    doubt: bool,
}

/// What an instruction makes of the sign of a zero it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// Nothing: both zeros give the same.
    Lost,
    /// At most a zero of its own, with one sign or the other.
    Kept,
    /// Anything.
    Told,
}

/// What an instruction makes of a NaN it reads in place of another value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Through {
    /// A NaN.
    Keeps,
    /// One of two values, as its condition says.
    Picks,
    /// Something a NaN need not show in.
    Hides,
}

/// Who reads each instruction, and where each stands.
struct Readers {
    /// Its readers, each once ([`BRANCH`] among them). A product under the rule reads its
    /// factors too.
    of: Vec<Vec<u32>>,
    /// Its block, and its number in the program's order.
    home: Vec<usize>,
    seq: Vec<u32>,
    /// The block all its readers stand in and the number of the last, if they stand in one.
    last: Vec<Option<(usize, u32)>>,
}

/// `v`, or what `stands` has for it.
fn behind(stands: &HashMap<u32, V>, v: V) -> V {
    match v {
        V::Inst(i) => stands.get(&i).copied().unwrap_or(v),
        _ => v,
    }
}

/// The name of a `dx.op` function without its prefix and overload.
fn base_name(f: &Func) -> &str {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    name.split('.').next().unwrap_or(name)
}

impl Module {
    /// How many instructions the body of `block` holds (for [`Self::raise_to_top`]).
    pub(crate) fn body_len(&self, block: usize) -> usize {
        self.blocks[block].body.len()
    }

    /// Puts the instructions added to the end of `block` since its body held `before` of them
    /// ahead of the others.
    pub(crate) fn raise_to_top(&mut self, block: usize, before: usize) {
        let body = &mut self.blocks[block].body;
        let added = body.len() - before;
        body.rotate_right(added);
    }

    /// Whether the program holds a product under the zero rule.
    pub(crate) fn holds_zero_rule(&self) -> bool {
        self.blocks.iter().flat_map(|b| &b.body).any(|&i| self.under_zero_rule(i).is_some())
    }

    /// Rewrites the products under the zero rule (see the module notes). `zero`: a +0 the host's
    /// compiler cannot know, defined above all of them. Refused, the module is what it was.
    pub(crate) fn zero_rule_once(&mut self, limits: Limits, zero: Option<V>) -> Result<Once, Why> {
        let (order, _, _) = self.analyze();
        let mut ruled: HashMap<u32, Product> = HashMap::new();
        for &b in &order {
            for &i in &self.blocks[b].body {
                if let Some(p) = self.under_zero_rule(i) {
                    ruled.insert(i, p);
                }
            }
        }
        if ruled.is_empty() {
            return Ok(Once::default());
        }
        let was = self.clone();
        let mut done = if limits.fused && zero.is_none() {
            Once { left: ruled.len() as u32, ..Once::default() }
        } else {
            self.ask_once(&order, ruled, limits, zero)
        };
        if limits.after {
            done.after = self.ask_the_products();
        }
        if !done.changed() {
            *self = was;
            return Ok(done);
        }
        self.optimise(opt::DEAD);
        if self.well_formed().is_err() {
            *self = was;
            return Err(MALFORMED);
        }
        Ok(done)
    }

    fn ask_once(
        &mut self,
        order: &[usize],
        mut ruled: HashMap<u32, Product>,
        limits: Limits,
        zero: Option<V>,
    ) -> Once {
        let mut done = Once::default();
        let mut signed = vec![false; self.insts.len()];
        let readers = self.readers(order, &ruled);
        let blind = |(i, p): &(&u32, &Product)| p.doubt && self.read_blindly(**i, &readers, &ruled, 4);
        let blind: Vec<u32> = ruled.iter().filter(blind).map(|(&i, _)| i).collect();
        for i in blind {
            ruled.get_mut(&i).expect("one of them").doubt = false;
        }
        // (from the last to the first: what reads a product has its own sign settled)
        for &b in order.iter().rev() {
            for i in self.blocks[b].body.clone().into_iter().rev() {
                let Some(p) = ruled.get(&i).copied().filter(|p| !p.doubt) else { continue };
                let asked = limits.fused || (p.a != p.b && self.zero_sign_asked(i, &readers, &ruled, &signed));
                signed[i as usize] = asked;
                self.write_plain(i, &p, asked, zero);
                done.plain += 1;
                done.signed += u32::from(asked);
            }
        }
        ruled.retain(|_, p| p.doubt);
        let mut wary: HashSet<u32> = HashSet::new();
        if limits.wary {
            let often = |(_, p): &(&u32, &Product)| self.often_infinite(p.a) || self.often_infinite(p.b);
            wary = ruled.iter().filter(often).map(|(&i, _)| i).collect();
            done.left = wary.len() as u32;
            ruled.retain(|i, _| !wary.contains(i));
        }
        if ruled.is_empty() || limits.products == 0 {
            done.left += ruled.len() as u32;
            return done;
        }
        if done.plain > 0 {
            // (the tests of those products read nothing any more; nor may anything read the zero,
            // which the products asked about take yet)
            self.drop_dead_but(zero);
        }
        let readers = self.readers(order, &ruled);
        // (all of them before the first is rewritten: what reads a product may stand above it,
        // around a loop, and would then read what stands for it)
        for &b in order.iter().rev() {
            for &i in self.blocks[b].body.iter().rev() {
                if ruled.contains_key(&i) {
                    signed[i as usize] = limits.fused || self.zero_sign_asked(i, &readers, &ruled, &signed);
                }
            }
        }
        let mut tests: HashSet<u32> = HashSet::new();
        for &i in &wary {
            // (its condition, what that is made of, and the product as a number)
            let mut parts = Vec::new();
            for_each_operand(&self.insts[i as usize].op, |v| parts.push(v));
            while let Some(v) = parts.pop() {
                if let V::Inst(x) = v
                    && self.part_of_a_rule(x, &readers, &|r| wary.contains(&r))
                    && tests.insert(x)
                    && matches!(self.insts[x as usize].op, Op::Bin(Bin::Or, ..))
                {
                    for_each_operand(&self.insts[x as usize].op, |v| parts.push(v));
                }
            }
        }
        let effects = self.effects();
        let (blocks, insts) = (self.blocks.len(), self.insts.len());
        let mut asking = Asking {
            m: self,
            effects,
            readers,
            ruled,
            wary,
            tests,
            signed,
            zero,
            hangs: vec![0; insts],
            now: 1,
            stands: HashMap::new(),
            open: Stretch::default(),
            ahead: HashSet::new(),
            limits,
            done,
        };
        for &b in order {
            asking.block(b);
        }
        asking.settle(blocks);
        asking.done
    }

    /// Asks the zero of each product left under the rule with two factors asked of the product
    /// itself (see the module notes). How many.
    fn ask_the_products(&mut self) -> u32 {
        let (zero, bit) = (self.f32(0), self.int(1));
        let mut done = 0;
        for b in 0..self.blocks.len() {
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut out = Vec::with_capacity(body.len());
            for i in body {
                if let Some(p) = self.under_zero_rule(i).filter(|p| p.asks == [true; 2]) {
                    let kept = self.insts.len() as u32;
                    self.insts.push(Inst { ty: bit, op: Op::Cmp(pred::ONE, p.m, zero), flags: 0 });
                    out.push(kept);
                    self.insts[i as usize].op = Op::Select(V::Inst(kept), p.m, zero);
                    done += 1;
                }
                out.push(i);
            }
            self.blocks[b].body = out;
        }
        done
    }

    fn is_f32(&self, ty: Ty) -> bool {
        self.types[ty.0 as usize] == TypeDef::Float
    }

    /// Whether `ty` is a number (what a join can choose between).
    fn joins(&self, ty: Ty) -> bool {
        matches!(self.types[ty.0 as usize], TypeDef::Int(_) | TypeDef::Half | TypeDef::Float | TypeDef::Double)
    }

    /// The product instruction `i` gives, if it is one under the rule:
    /// `select (a == 0 || b == 0), +0, a * b`, or with one of the two asked. (A factor may be
    /// asked with another sign: the clean-up takes signs off what is compared with 0.)
    fn under_zero_rule(&self, i: u32) -> Option<Product> {
        let inst = &self.insts[i as usize];
        let Op::Select(V::Inst(c), t, V::Inst(m)) = inst.op else { return None };
        if !self.is_f32(inst.ty) || self.float_k(t).is_none_or(|k| k.to_bits() != 0) {
            return None;
        }
        let product = &self.insts[m as usize];
        let Op::Bin(Bin::Mul, a, b) = product.op else { return None };
        if product.flags & LOOSE != 0 {
            return None;
        }
        let zero = |v: V| self.float_k(v).is_some_and(|k| k == 0.0);
        let asked = |v: V| -> Option<V> {
            let V::Inst(t) = v else { return None };
            match self.insts[t as usize].op {
                Op::Cmp(pred::OEQ, x, y) if zero(y) => Some(self.unsigned(x)),
                Op::Cmp(pred::OEQ, x, y) if zero(x) => Some(self.unsigned(y)),
                _ => None,
            }
        };
        let tests = match self.insts[c as usize].op {
            Op::Bin(Bin::Or, x, y) => [asked(x)?, asked(y)?],
            _ => [asked(V::Inst(c))?; 2],
        };
        let sizes = [self.unsigned(a), self.unsigned(b)];
        if tests.iter().any(|x| !sizes.contains(x)) {
            return None;
        }
        let asks = sizes.map(|x| tests.contains(&x));
        let never_zero = |v: V| self.bounded_nonzero(v, 12) || self.is_provably_nonzero_finite_f32(v);
        let finite = |v: V| self.is_provably_finite_f32(v, 6) || self.bounded(v, 12).is_some();
        // (a zero times itself is a zero by itself, and so is one times a number)
        let doubt = sizes[0] != sizes[1]
            && ((asks[0] && !finite(b)) || (asks[1] && !finite(a)))
            && !never_zero(a)
            && !never_zero(b);
        Some(Product { m: V::Inst(m), flags: product.flags, a, b, asks, doubt })
    }

    /// `v` without its signs and a register's round trip: two floats with the same one differ in
    /// their sign alone.
    fn unsigned(&self, mut v: V) -> V {
        for _ in 0..8 {
            let V::Inst(i) = v else { break };
            let inst = &self.insts[i as usize];
            v = match &inst.op {
                Op::Cast(Cast::Bitcast, V::Inst(j)) => match self.insts[*j as usize].op {
                    Op::Cast(Cast::Bitcast, x) if self.type_of(x) == inst.ty => x,
                    _ => break,
                },
                Op::Bin(Bin::Sub, zero, x) if inst.flags == 0 && self.float_k(*zero) == Some(0.0) => *x,
                Op::Call(f, args) if self.is_abs(*f, args) => args[1],
                _ => break,
            };
        }
        v
    }

    /// Whether a call of function `f` with `args` is a float's magnitude.
    fn is_abs(&self, f: u32, args: &[V]) -> bool {
        args.len() == 2 && base_name(&self.funcs[f as usize]) == "unary" && self.int_value(args[0]) == Some(FABS)
    }

    /// Whether `v` is a quotient, a logarithm, an exponential or a reciprocal root, but for its
    /// sign.
    fn often_infinite(&self, v: V) -> bool {
        let V::Inst(i) = self.unsigned(v) else { return false };
        match &self.insts[i as usize].op {
            Op::Bin(Bin::SDiv, ..) => true,
            Op::Call(f, args) => {
                base_name(&self.funcs[*f as usize]) == "unary"
                    && matches!(args.first().and_then(|&a| self.int_value(a)), Some(EXP | 23 | RSQRT))
            }
            _ => false,
        }
    }

    /// Whether instruction `i` is there for products that `ruled` holds and nothing else: a test
    /// of a factor, two of them, or the product as a number.
    fn part_of_a_rule(&self, i: u32, readers: &Readers, ruled: &dyn Fn(u32) -> bool) -> bool {
        matches!(self.insts[i as usize].op, Op::Bin(Bin::Mul | Bin::Or, ..) | Op::Cmp(pred::OEQ, ..))
            && readers.of[i as usize].iter().all(|&r| {
                r != BRANCH
                    && (ruled(r)
                        || (matches!(self.insts[r as usize].op, Op::Bin(Bin::Or, ..))
                            && self.part_of_a_rule(r, readers, ruled)))
            })
    }

    /// Whether whatever reads product `i` of `ruled` makes the same of a NaN and of the +0 the
    /// rule gives, itself or through what hands both on.
    fn read_blindly(&self, i: u32, readers: &Readers, ruled: &HashMap<u32, Product>, depth: u32) -> bool {
        readers.of[i as usize].iter().all(|&r| {
            if r == BRANCH {
                return false;
            }
            // (what is there for another product: that one is a reader itself)
            if self.blind_to_nan(r, V::Inst(i)) || self.part_of_a_rule(r, readers, &|x| ruled.contains_key(&x)) {
                return true;
            }
            // (+0 gives +0 there, and a NaN a NaN or, where the other factor is 0, +0)
            let hands_both_on = ruled.contains_key(&r)
                || matches!(&self.insts[r as usize].op, Op::Call(f, args)
                    if self.funcs[*f as usize].name == "dx.op.unary.f32"
                        && matches!(self.int_value(args[0]), Some(FABS | SQRT)));
            hands_both_on && depth > 0 && self.read_blindly(r, readers, ruled, depth - 1)
        })
    }

    /// Whether instruction `i` gives the same for `v`, which it reads, a +0 and a NaN.
    fn blind_to_nan(&self, i: u32, v: V) -> bool {
        // (No denormal: the host may take one for 0.)
        let known = |x: V| self.float_k(x).filter(|k| !k.is_nan() && !k.is_subnormal());
        match &self.insts[i as usize].op {
            Op::Call(f, args) => {
                let code = args.first().and_then(|&a| self.int_value(a));
                match (self.funcs[*f as usize].name.as_str(), code) {
                    // Saturate: a NaN gives 0.
                    ("dx.op.unary.f32", Some(7)) => true,
                    // FMax and FMin: a NaN gives the other value. (Of two zeros of different
                    // signs either may come out: only +0 with +0.)
                    ("dx.op.binary.f32", Some(code @ (35 | 36))) if args.len() == 3 => {
                        let other = if args[1] == v { args[2] } else { args[1] };
                        known(other).is_some_and(|k| k.to_bits() == 0 || if code == 35 { k > 0.0 } else { k < 0.0 })
                    }
                    _ => false,
                }
            }
            // The bits of a float predicate: equal, greater, less, and what a NaN gives.
            Op::Cmp(p, x, y) if *p < 16 => {
                let (k, left) = if *x == v { (known(*y), true) } else { (known(*x), false) };
                k.is_some_and(|k| {
                    let (greater, less) = if left { (k < 0.0, k > 0.0) } else { (k > 0.0, k < 0.0) };
                    let zero = (p & 1 != 0 && k == 0.0) || (p & 2 != 0 && greater) || (p & 4 != 0 && less);
                    zero == (p & 8 != 0)
                })
            }
            _ => false,
        }
    }

    /// See [`Through`].
    fn through(&self, i: u32) -> Through {
        let inst = &self.insts[i as usize];
        let ty = &self.types[inst.ty.0 as usize];
        let float = matches!(ty, TypeDef::Float | TypeDef::Half);
        let keeps = match &inst.op {
            Op::Select(..) => return Through::Picks,
            Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::SDiv, ..) => float && inst.flags & LOOSE == 0,
            Op::Cast(Cast::FpExt | Cast::FpTrunc, _) => float,
            Op::Cast(Cast::Bitcast, x) => matches!(
                (&self.types[self.type_of(*x).0 as usize], ty),
                (TypeDef::Float, TypeDef::Int(32))
                    | (TypeDef::Int(32), TypeDef::Float)
                    | (TypeDef::Half, TypeDef::Int(16))
                    | (TypeDef::Int(16), TypeDef::Half)
            ),
            Op::Call(f, args) if float && inst.flags & LOOSE == 0 => {
                // the magnitude; cosine, sine; exponential, fraction, logarithm, the two roots and
                // the four roundings; the multiply-add; the dot products
                matches!(
                    (base_name(&self.funcs[*f as usize]), args.first().and_then(|&a| self.int_value(a))),
                    ("unary", Some(FABS | 12 | 13 | 21..=29)) | ("tertiary", Some(FMAD)) | ("dot2" | "dot3" | "dot4", _)
                )
            }
            _ => false,
        };
        if keeps { Through::Keeps } else { Through::Hides }
    }

    /// The value whose NaN `v` holds: `v` without the moves, signs and widths that keep one.
    fn nan_source(&self, mut v: V) -> V {
        while let V::Inst(i) = v {
            v = match &self.insts[i as usize].op {
                Op::Cast(Cast::Bitcast | Cast::FpExt | Cast::FpTrunc, x) => *x,
                Op::Bin(Bin::Sub, zero, x) if self.float_k(*zero) == Some(0.0) => *x,
                Op::Call(f, args) if self.is_abs(*f, args) => args[1],
                _ => break,
            };
        }
        v
    }

    /// Whether, in block `at`, one of `values` is a NaN: two to a comparison.
    fn any_nan(&mut self, at: usize, values: &[V]) -> V {
        let mut tests = Vec::new();
        let mut alone: Vec<V> = Vec::new();
        for &v in values {
            // (a float's bits held as a whole number)
            let float = match self.types[self.type_of(v).0 as usize] {
                TypeDef::Int(32) => Some(self.float()),
                TypeDef::Int(16) => Some(self.half()),
                _ => None,
            };
            let v = float.map_or(v, |t| self.cast(at, Cast::Bitcast, v, t));
            match alone.iter().position(|&w| self.type_of(w) == self.type_of(v)) {
                Some(k) => {
                    let w = alone.remove(k);
                    tests.push(self.cmp(at, pred::UNO, w, v));
                }
                None => alone.push(v),
            }
        }
        for v in alone {
            tests.push(self.cmp(at, pred::UNO, v, v));
        }
        let mut any = tests[0];
        for &t in &tests[1..] {
            any = self.bin(at, Bin::Or, any, t);
        }
        any
    }

    /// Makes instruction `at` the product as a number; `signed`, with a zero of it made +0.
    fn write_plain(&mut self, at: u32, p: &Product, signed: bool, zero: Option<V>) {
        let (op, flags) = match zero {
            Some(zero) if signed => {
                let (f32t, i32t) = (self.float(), self.int(32));
                let ty = self.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
                self.ptr(ty);
                let V::Func(fmad) = self.function("dx.op.tertiary.f32", ty, Some(Attr::ReadNone), false) else {
                    unreachable!("a function")
                };
                (Op::Call(fmad, vec![self.i32(FMAD as u32), p.a, p.b, zero]), 0)
            }
            None if signed => (Op::Bin(Bin::Add, p.m, self.f32(0)), 0),
            _ => (Op::Bin(Bin::Mul, p.a, p.b), p.flags),
        };
        let inst = &mut self.insts[at as usize];
        (inst.op, inst.flags) = (op, flags);
    }

    fn readers(&self, order: &[usize], ruled: &HashMap<u32, Product>) -> Readers {
        fn read(of: &mut [Vec<u32>], v: V, by: u32) {
            if let V::Inst(x) = v
                && of[x as usize].last() != Some(&by)
            {
                of[x as usize].push(by);
            }
        }
        let n = self.insts.len();
        let mut r = Readers {
            of: vec![Vec::new(); n],
            home: vec![usize::MAX; n],
            seq: vec![0; n],
            last: vec![None; n],
        };
        let mut seq = 0;
        for &b in order {
            let blk = &self.blocks[b];
            for &i in blk.phis.iter().chain(&blk.body) {
                r.home[i as usize] = b;
                r.seq[i as usize] = seq;
                seq += 1;
                for_each_operand(&self.insts[i as usize].op, |v| read(&mut r.of, v, i));
                if let Some(p) = ruled.get(&i) {
                    read(&mut r.of, p.a, i);
                    read(&mut r.of, p.b, i);
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                read(&mut r.of, c, BRANCH);
            }
        }
        for x in 0..n {
            let last = r.of[x].iter().try_fold((usize::MAX, 0), |(home, seq), &by| {
                // (a join reads at the end of the block before it)
                if by == BRANCH || matches!(self.insts[by as usize].op, Op::Phi(_)) {
                    return None;
                }
                let at = r.home[by as usize];
                (home == usize::MAX || home == at).then_some((at, r.seq[by as usize].max(seq)))
            });
            r.last[x] = last;
        }
        r
    }

    /// Whether anything behind product `g` can tell +0 from -0 in it. `ruled`: the products
    /// whose form is open yet, which hand a zero of either sign on unless `signed`.
    fn zero_sign_asked(&self, g: u32, readers: &Readers, ruled: &HashMap<u32, Product>, signed: &[bool]) -> bool {
        let mut seen: HashSet<u32> = HashSet::new();
        let mut work = vec![g];
        let mut followed = 0;
        while let Some(v) = work.pop() {
            if !seen.insert(v) {
                continue;
            }
            for &r in &readers.of[v as usize] {
                followed += 1;
                if followed > FOLLOWED || r == BRANCH {
                    return true;
                }
                let sign = if ruled.contains_key(&r) {
                    if signed[r as usize] { Sign::Lost } else { Sign::Kept }
                } else {
                    self.sign_in(r, V::Inst(v), signed)
                };
                match sign {
                    Sign::Lost => {}
                    Sign::Kept => work.push(r),
                    Sign::Told => return true,
                }
            }
        }
        false
    }

    /// What instruction `r` makes of the sign of the zero `v`, which it reads.
    fn sign_in(&self, r: u32, v: V, signed: &[bool]) -> Sign {
        let never = |x: V| self.never_minus_zero(x, signed, 4);
        let a_float = |ty: Ty| matches!(self.types[ty.0 as usize], TypeDef::Half | TypeDef::Float | TypeDef::Double);
        let inst = &self.insts[r as usize];
        match &inst.op {
            Op::Bin(op, x, y) if a_float(inst.ty) => match op {
                Bin::Add if x == y => Sign::Kept,
                Bin::Add if never(if *x == v { *y } else { *x }) => Sign::Lost,
                // `x - v`: only -0 shows which zero is taken from it
                Bin::Sub if *x != v && never(*x) => Sign::Lost,
                Bin::Mul if x == y => Sign::Lost,
                Bin::SDiv if *y == v => Sign::Told,
                Bin::Add | Bin::Sub | Bin::Mul | Bin::SDiv => Sign::Kept,
                _ => Sign::Told,
            },
            Op::Cast(Cast::Bitcast | Cast::FpTrunc | Cast::FpExt, _) => Sign::Kept,
            Op::Cast(Cast::FpToUi | Cast::FpToSi, _) => Sign::Lost,
            Op::Cmp(p, ..) if *p <= pred::TRUE => Sign::Lost,
            Op::Select(c, ..) if *c != v => Sign::Kept,
            Op::Phi(_) => Sign::Kept,
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or("");
                let code = args.first().and_then(|&a| self.int_value(a)).unwrap_or(-1);
                match code {
                    // absolute value, cosine, exponential, logarithm
                    FABS | 12 | EXP | 23 if name.starts_with("unary.f") => Sign::Lost,
                    // saturate, sine, fraction, square root, the four roundings, derivatives
                    7 | 13 | 22 | SQRT | 26..=29 | 83..=86 if name.starts_with("unary.f") => Sign::Kept,
                    35 | 36 if name.starts_with("binary.f") => Sign::Kept,
                    FMAD if name.starts_with("tertiary.f") && args.len() == 4 => {
                        if args[3] != v && never(args[3]) {
                            Sign::Lost
                        } else {
                            Sign::Kept
                        }
                    }
                    54..=56 if name.starts_with("dot") => Sign::Kept,
                    130 if name.starts_with("legacyF32ToF16") => Sign::Kept,
                    // is it a NaN, an infinity, finite, normal
                    8..=11 if name.starts_with("isSpecialFloat") => Sign::Lost,
                    // where a texture is read, at which level, and what it is compared with
                    // (as a number: a zero's bits taken for a whole one tell its sign)
                    60..=66 | 73 | 74 | 81 if a_float(self.type_of(v)) => Sign::Lost,
                    _ => Sign::Told,
                }
            }
            _ => Sign::Told,
        }
    }

    /// Whether `v` is never -0 (as far as the rule goes: see the module notes on products too
    /// small).
    fn never_minus_zero(&self, v: V, signed: &[bool], depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return k.to_bits() != 0x8000_0000;
        }
        let V::Inst(i) = v else { return false };
        if signed.get(i as usize).copied().unwrap_or(false) {
            return true;
        }
        let Some(depth) = depth.checked_sub(1) else { return false };
        let inst = &self.insts[i as usize];
        let float = matches!(self.types[inst.ty.0 as usize], TypeDef::Half | TypeDef::Float | TypeDef::Double);
        if !float {
            return false;
        }
        let never = |x: V| self.never_minus_zero(x, signed, depth);
        match &inst.op {
            // (rounding to nearest, only -0 + -0 is -0, and `x - x` is +0)
            Op::Bin(Bin::Add, x, y) => never(*x) || never(*y),
            Op::Bin(Bin::Sub, x, _) => never(*x),
            Op::Bin(Bin::Mul, x, y) => x == y,
            Op::Select(_, x, y) => never(*x) && never(*y),
            Op::Phi(inc) => inc.len() <= 4 && inc.iter().all(|x| never(x.0)),
            Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => true,
            Op::Cast(Cast::Bitcast, V::Inst(j)) => match self.insts[*j as usize].op {
                Op::Cast(Cast::Bitcast, y) => self.is_f32(self.type_of(y)) && never(y),
                _ => false,
            },
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                match (args.first().and_then(|&a| self.int_value(a)), args.len()) {
                    (Some(FABS | EXP), 2) => name.starts_with("dx.op.unary.f"),
                    (Some(FMAD), 4) => name.starts_with("dx.op.tertiary.f") && never(args[3]),
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

/// A stretch of straight code: the products asked about together and what hangs on them.
#[derive(Default)]
struct Stretch {
    products: Vec<u32>,
    /// The products and every instruction that hangs on one, in order.
    order: Vec<u32>,
    /// What those read that does not hang on a product.
    inputs: HashSet<u32>,
    /// Whether one of them reads memory.
    reads: bool,
    /// Whether it takes no further product ([`Limits`]).
    full: bool,
}

struct Asking<'m> {
    m: &'m mut Module,
    effects: Vec<Effect>,
    readers: Readers,
    /// The products with something to ask, as they are read where the walk is now.
    ruled: HashMap<u32, Product>,
    /// Those that keep their rule before a question too ([`Limits::wary`]), and the tests that
    /// are theirs alone.
    wary: HashSet<u32>,
    tests: HashSet<u32>,
    /// Per instruction: whether it is a product whose zero is to be +0.
    signed: Vec<bool>,
    /// See [`Module::zero_rule_once`].
    zero: Option<V>,
    /// Per instruction: the number of the stretch it hangs on; `now` is the open one's.
    hangs: Vec<u32>,
    now: u32,
    /// What stands for a value behind the stretch it was computed in.
    stands: HashMap<u32, V>,
    open: Stretch,
    /// What went ahead of a question from further down its block.
    ahead: HashSet<u32>,
    limits: Limits,
    done: Once,
}

impl Asking<'_> {
    /// Whether instruction `i` hangs on a product of the open stretch.
    fn hanging(&self, i: u32) -> bool {
        self.hangs.get(i as usize) == Some(&self.now)
    }

    fn hanging_value(&self, v: V) -> Option<u32> {
        match v {
            V::Inst(i) if self.hanging(i) => Some(i),
            _ => None,
        }
    }

    /// The values `i` reads, a product under the rule as its factors.
    fn read_by(&self, i: u32) -> Vec<V> {
        match self.ruled.get(&i) {
            Some(p) => vec![p.a, p.b],
            None => {
                let mut read = Vec::new();
                for_each_operand(&self.m.insts[i as usize].op, |v| read.push(v));
                read
            }
        }
    }

    /// Goes through block `b`, which comes out as one piece more for each stretch.
    fn block(&mut self, b: usize) {
        let term = self.m.blocks[b].term;
        let body = std::mem::take(&mut self.m.blocks[b].body);
        let mut out = Vec::with_capacity(body.len());
        let mut piece = b;
        for (k, &i) in body.iter().enumerate() {
            if !self.ahead.contains(&i) && self.ends_before(i) {
                self.close(&mut piece, &mut out, &body[k..]);
            }
            // (gone ahead of a question, this one's perhaps)
            if self.ahead.contains(&i) {
                continue;
            }
            self.take(i);
            out.push(i);
        }
        self.close(&mut piece, &mut out, &[]);
        self.m.blocks[piece].body = out;
        self.m.blocks[piece].term = term;
        if piece == b {
            return;
        }
        for &s in successors(term).iter() {
            for p in self.m.blocks[s].phis.clone() {
                if let Op::Phi(inc) = &mut self.m.insts[p as usize].op {
                    for x in inc.iter_mut().filter(|x| x.1 == b) {
                        x.1 = piece;
                    }
                }
            }
        }
    }

    /// Whether the open stretch must end before `i`.
    fn ends_before(&self, i: u32) -> bool {
        if self.open.products.is_empty() {
            return false;
        }
        if self.ruled.contains_key(&i) {
            return self.open.full;
        }
        if self.read_by(i).iter().any(|&v| self.hanging_value(v).is_some()) {
            return !self.may_run_twice(i);
        }
        self.open.reads && self.m.class(&self.effects, i) == Effect::Writes
    }

    /// Whether `i`, which hangs on the stretch, may run on values that are not the rule's (then
    /// nothing comes of what it gives) and again on those that are.
    fn may_run_twice(&self, i: u32) -> bool {
        let inst = &self.m.insts[i as usize];
        match &inst.op {
            Op::Bin(Bin::UDiv | Bin::URem | Bin::SDiv, _, y) => {
                self.m.int_bits(inst.ty).is_none() || self.hanging_value(*y).is_none()
            }
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, _) => {
                let name = self.m.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                let code = self.m.dx_code(i);
                match self.effects[*f as usize] {
                    // (a derivative is the neighbours' too)
                    Effect::Pure => {
                        !matches!(code, Some(83..=86))
                            && ["unary.", "binary.", "tertiary.", "quaternary.", "dot2.", "dot3.", "dot4."]
                                .iter()
                                .chain(&["unaryBits.", "isSpecialFloat.", "legacyF32ToF16", "legacyF16ToF32"])
                                .any(|known| name.starts_with(*known))
                    }
                    // a texture read that names its level: `sampleLevel`, `sampleGrad`,
                    // `sampleCmpLevelZero`, `textureLoad` and the two gathers
                    Effect::Reads => matches!(code, Some(62 | 63 | 65 | 66 | 73 | 74)),
                    Effect::Lanes | Effect::Writes => false,
                }
            }
            _ => false,
        }
    }

    /// Takes `i` in: part of the stretch if it is a product or hangs on one, and from then on
    /// with what stands for its operands behind the stretches before.
    fn take(&mut self, i: u32) {
        let read = self.read_by(i);
        let product = self.ruled.contains_key(&i);
        if product || read.iter().any(|&v| self.hanging_value(v).is_some()) {
            for v in read {
                if let V::Inst(x) = v
                    && !self.hanging(x)
                {
                    self.open.inputs.insert(x);
                }
            }
            self.hangs[i as usize] = self.now;
            self.open.order.push(i);
            self.open.reads |= self.m.class(&self.effects, i) == Effect::Reads;
        }
        if product {
            self.open.products.push(i);
            let (home, seq) = (self.readers.home[i as usize], self.readers.seq[i as usize]);
            let last = |x: u32| self.readers.last[x as usize];
            let done_with = |x: &&u32| last(**x).is_some_and(|(at, last)| at == home && last < seq);
            self.open.full = self.open.products.len() >= self.limits.products
                || self.open.inputs.iter().filter(done_with).count() > self.limits.live;
        }
        let stands = &self.stands;
        map_operands(&mut self.m.insts[i as usize].op, |v| *v = behind(stands, *v));
        if let Some(p) = self.ruled.get_mut(&i) {
            for v in [&mut p.m, &mut p.a, &mut p.b] {
                *v = behind(stands, *v);
            }
        }
    }

    /// Ends the open stretch: `out`, the body of block `piece` so far, is then what stands
    /// behind it, and `piece` the block that goes on. `rest`: what the program's block has left.
    fn close(&mut self, piece: &mut usize, out: &mut Vec<u32>, rest: &[u32]) {
        let open = std::mem::take(&mut self.open);
        if !open.products.is_empty() && !self.split(&open, piece, out, rest) {
            self.done.left += open.products.len() as u32;
        }
        self.now += 1;
    }

    /// The memory reads of `rest` that hang on nothing of the stretch and stand behind no write,
    /// with what they do hang on there: in order.
    fn reads_ahead(&self, rest: &[u32]) -> Vec<u32> {
        let rest = &rest[..rest.len().min(AHEAD)];
        // Of `rest`: what would wait for the question anyway, and what would not.
        let mut waits: HashSet<u32> = HashSet::new();
        let mut free: HashSet<u32> = HashSet::new();
        let mut wanted: HashSet<u32> = HashSet::new();
        let mut reads = 0;
        for &x in rest {
            if reads == self.limits.reads {
                break;
            }
            if self.ahead.contains(&x) {
                continue;
            }
            let class = self.m.class(&self.effects, x);
            if class == Effect::Writes {
                break;
            }
            let mut held = false;
            for_each_operand(&self.m.insts[x as usize].op, |v| {
                held |= self.hanging_value(v).is_some() || matches!(v, V::Inst(i) if waits.contains(&i));
            });
            if held {
                waits.insert(x);
                continue;
            }
            free.insert(x);
            if class != Effect::Reads {
                continue;
            }
            let mut with: HashSet<u32> = HashSet::new();
            let mut work = vec![x];
            while let Some(y) = work.pop() {
                if !wanted.contains(&y) && with.insert(y) {
                    for_each_operand(&self.m.insts[y as usize].op, |v| {
                        if let V::Inst(i) = v
                            && free.contains(&i)
                        {
                            work.push(i);
                        }
                    });
                }
            }
            if with.iter().filter(|&y| self.ruled.contains_key(y)).count() <= AHEAD_PRODUCTS {
                wanted.extend(with);
                reads += 1;
            }
        }
        rest.iter().copied().filter(|x| wanted.contains(x)).collect()
    }

    /// The instructions of the stretch `x` reads, a product as it is written plainly.
    fn plain_reads(&self, x: u32) -> Vec<u32> {
        let read = match self.ruled.get(&x) {
            Some(p) if self.signed[x as usize] && self.zero.is_none() => vec![p.m],
            _ => self.read_by(x),
        };
        read.into_iter().filter_map(|v| self.hanging_value(v)).collect()
    }

    /// Those of them a NaN of which `x` would show, or could: a product's factors, what a choice
    /// is between, and everything arithmetic reads.
    fn heard(&self, x: u32) -> Vec<u32> {
        match self.m.insts[x as usize].op {
            // (a product under the rule is a choice as it is written, and a product as it runs)
            Op::Select(_, yes, no) if !self.ruled.contains_key(&x) => {
                [yes, no].into_iter().filter_map(|v| self.hanging_value(v)).collect()
            }
            _ => self.plain_reads(x),
        }
    }

    /// What `x` makes of a NaN, a product as it is written plainly.
    fn through(&self, x: u32) -> Through {
        if self.ruled.contains_key(&x) { Through::Keeps } else { self.m.through(x) }
    }

    /// Puts `first` and what they hang on into `hot`, with the products written plainly. `false`
    /// where that takes an aggregate read behind the stretch (which no join chooses between).
    fn bring(&self, hot: &mut HashSet<u32>, first: Vec<u32>) -> bool {
        let mut work = first;
        while let Some(x) = work.pop() {
            if !hot.insert(x) {
                continue;
            }
            work.extend(self.plain_reads(x));
            if !self.m.joins(self.m.insts[x as usize].ty) {
                // (its parts with it)
                for &r in &self.readers.of[x as usize] {
                    if !self.hanging(r) {
                        return false;
                    }
                    work.push(r);
                }
            }
        }
        true
    }

    /// Whether something behind the question reads `x`: outside the stretch, or among `late`.
    fn read_behind(&self, late: &HashSet<u32>, x: u32) -> bool {
        self.readers.of[x as usize].iter().any(|r| !self.hanging(*r) || late.contains(r))
    }

    /// What of the stretch runs before the question, and what waits until behind it. Before it:
    /// the products, the stretch's memory reads, what those hang on, and what then hands a NaN
    /// on, so that one value tells of many; but not a chain that ends in one value and starts
    /// from one, which would only make the copy longer. `None`: it cannot be parted so.
    fn placed(&self, open: &Stretch) -> Option<(HashSet<u32>, HashSet<u32>)> {
        // (its memory reads too, so that none waits for the others: where nothing behind the
        // stretch takes one apart)
        let mut first = open.products.clone();
        first.extend(open.order.iter().copied().filter(|&x| {
            open.reads
                && self.m.class(&self.effects, x) == Effect::Reads
                && self.readers.of[x as usize].iter().all(|&r| self.hanging(r))
        }));
        let mut hot: HashSet<u32> = HashSet::new();
        if !self.bring(&mut hot, first) {
            return None;
        }
        let least = hot.clone();
        for &x in &open.order {
            if hot.contains(&x) || self.through(x) == Through::Hides || self.tests.contains(&x) {
                continue;
            }
            // (one that keeps its rule brings its tests)
            let read = if self.wary.contains(&x) { self.factors(x) } else { self.plain_reads(x) };
            if read.iter().all(|y| hot.contains(y)) && !self.bring(&mut hot, vec![x]) {
                return None;
            }
        }
        let mut late: HashSet<u32> = HashSet::new();
        for &x in open.order.iter().rev() {
            if hot.contains(&x)
                && !least.contains(&x)
                && !self.readers.of[x as usize].iter().any(|r| hot.contains(r))
            {
                let mut read = if self.wary.contains(&x) { self.factors(x) } else { self.plain_reads(x) };
                read.sort_unstable();
                read.dedup();
                // (a choice stays: what it leaves out may be a NaN, and then nobody need know)
                let chain = read.len() <= 1 && self.through(x) == Through::Keeps;
                if self.tests.contains(&x) || chain || read.iter().all(|&y| self.read_behind(&late, y)) {
                    hot.remove(&x);
                }
            }
            if !hot.contains(&x) && self.read_behind(&late, x) {
                late.insert(x);
            }
        }
        Some((hot, late))
    }

    /// The factors that hang on the stretch of product `x`, which keeps its rule.
    fn factors(&self, x: u32) -> Vec<u32> {
        let Op::Select(_, _, V::Inst(m)) = self.m.insts[x as usize].op else { return self.plain_reads(x) };
        self.plain_reads(m)
    }

    /// The values of `hot` that may be a NaN in place of what the rule gives while none of
    /// `clear` is a NaN.
    fn doubted(&self, open: &Stretch, hot: &HashSet<u32>, clear: &HashSet<u32>) -> HashSet<u32> {
        let mut doubted: HashSet<u32> = HashSet::new();
        for &x in open.order.iter().filter(|x| hot.contains(x) && !clear.contains(x)) {
            if self.ruled.contains_key(&x)
                || (self.through(x) != Through::Hides && self.heard(x).iter().any(|y| doubted.contains(y)))
            {
                doubted.insert(x);
            }
        }
        doubted
    }

    /// Enters into `clear` what is no NaN where `x` is none.
    fn clears(&self, x: u32, clear: &mut HashSet<u32>) {
        let mut work = vec![x];
        while let Some(x) = work.pop() {
            if clear.insert(x) && self.through(x) == Through::Keeps {
                work.extend(self.heard(x));
            }
        }
    }

    /// The values of the stretch to ask: with none of them a NaN, everything in `hot` that is read
    /// behind the question (`outs`), or by something a NaN need not show in, is what the rule
    /// gives.
    fn questions(&self, open: &Stretch, hot: &HashSet<u32>, outs: &[u32]) -> Vec<u32> {
        let mut must: Vec<u32> = outs.to_vec();
        for &x in open.order.iter().filter(|x| hot.contains(x) && !self.tests.contains(x)) {
            match self.through(x) {
                Through::Keeps => {}
                Through::Picks => {
                    if let Op::Select(c, ..) = self.m.insts[x as usize].op
                        && let Some(c) = self.hanging_value(c)
                        && !self.tests.contains(&c)
                    {
                        must.push(c);
                    }
                }
                Through::Hides => must.extend(self.plain_reads(x)),
            }
        }
        // (the last first: it tells of the most)
        must.sort_unstable_by_key(|&x| std::cmp::Reverse(self.readers.seq[x as usize]));
        must.dedup();
        let mut clear: HashSet<u32> = HashSet::new();
        let mut doubted = self.doubted(open, hot, &clear);
        let mut asked: Vec<u32> = Vec::new();
        for &x in &must {
            if doubted.contains(&x) {
                asked.push(x);
                self.clears(x, &mut clear);
                doubted = self.doubted(open, hot, &clear);
            }
        }
        // (one asked early may be settled by those asked since)
        let mut k = 0;
        while asked.len() > 1 && k < asked.len() {
            let mut clear: HashSet<u32> = HashSet::new();
            for (n, &x) in asked.iter().enumerate() {
                if n != k {
                    self.clears(x, &mut clear);
                }
            }
            let doubted = self.doubted(open, hot, &clear);
            if must.iter().any(|x| doubted.contains(x)) {
                k += 1;
            } else {
                asked.remove(k);
            }
        }
        asked
    }

    /// Writes the stretch the new way. `false`: it is not worth it or cannot be, and nothing
    /// has changed.
    fn split(&mut self, open: &Stretch, piece: &mut usize, out: &mut Vec<u32>, rest: &[u32]) -> bool {
        if open.products.len() < FEWEST {
            return false;
        }
        let Some((hot, late)) = self.placed(open) else { return false };
        let outs: Vec<u32> =
            open.order.iter().copied().filter(|&x| hot.contains(&x) && self.read_behind(&late, x)).collect();
        if outs.is_empty() || outs.iter().any(|&x| !self.m.joins(self.m.insts[x as usize].ty)) {
            return false;
        }
        let asked = self.questions(open, &hot, &outs);
        if asked.is_empty() {
            return false;
        }
        // What the copy holds: those values, and what they hang on.
        let mut again: HashSet<u32> = HashSet::new();
        let mut work = outs.clone();
        while let Some(x) = work.pop() {
            if again.insert(x) {
                work.extend(self.read_by(x).into_iter().filter_map(|v| self.hanging_value(v)));
            }
        }
        if again.len() > COPY * open.products.len() + COPY_BESIDES {
            return false;
        }
        let mut tests: HashSet<V> = HashSet::new();
        for g in &open.products {
            let p = &self.ruled[g];
            let factors = [(p.a, p.asks[0]), (p.b, p.asks[1])];
            tests.extend(factors.into_iter().filter(|t| t.1).map(|t| self.m.unsigned(t.0)));
        }
        let signs = open.products.iter().filter(|&&g| self.signed[g as usize]).count();
        let saved = if self.limits.after {
            SAVED_AFTER * open.products.len()
        } else {
            SAVED_SELECT * open.products.len() + SAVED_TEST * tests.len()
        };
        let made_plus = if self.zero.is_some() { 0 } else { COST_SIGN * signs };
        let cost = COST_QUESTION + COST_ASKED * asked.len() + made_plus;
        if 100 * saved < self.limits.margin * cost && !whatever_it_costs() {
            return false;
        }

        for x in self.reads_ahead(rest) {
            // (a product one of them hangs on stays as it was written)
            self.done.left += u32::from(self.ruled.remove(&x).is_some());
            self.done.ahead += u32::from(self.m.class(&self.effects, x) == Effect::Reads);
            self.take(x);
            out.push(x);
            self.ahead.insert(x);
        }
        let (cold, join) = (self.m.new_block(), self.m.new_block());
        let mut copies: HashMap<u32, V> = HashMap::new();
        for &x in open.order.iter().filter(|&x| again.contains(x)) {
            let copy = self.copy(x, cold, &copies);
            copies.insert(x, copy);
        }
        // (what neither the question needs nor anything reads any more goes: the tests)
        self.m.blocks[*piece].body =
            out.iter().copied().filter(|&x| !self.hanging(x) || hot.contains(&x)).collect();
        for &g in &open.products {
            let p = self.ruled[&g];
            self.m.write_plain(g, &p, self.signed[g as usize], self.zero);
        }
        let mut values: Vec<V> = Vec::new();
        for &x in &asked {
            let v = self.m.nan_source(V::Inst(x));
            if !values.contains(&v) {
                values.push(v);
            }
        }
        let bad = self.m.any_nan(*piece, &values);
        self.m.terminate(*piece, Term::CondBr(bad, cold, join));
        self.m.terminate(cold, Term::Br(join));
        for &x in &outs {
            let ty = self.m.insts[x as usize].ty;
            let chosen = self.m.phi(join, ty);
            self.m.set_phi(chosen, vec![(V::Inst(x), *piece), (copies[&x], cold)]);
            self.stands.insert(x, chosen);
        }
        out.clear();
        out.extend(open.order.iter().copied().filter(|x| late.contains(x)));
        let stands = &self.stands;
        for &x in out.iter() {
            map_operands(&mut self.m.insts[x as usize].op, |v| *v = behind(stands, *v));
        }
        *piece = join;
        self.done.asked += open.products.len() as u32;
        self.done.signed += signs as u32;
        self.done.stretches += 1;
        self.done.values += values.len() as u32;
        self.done.again += again.len() as u32;
        true
    }

    /// Writes instruction `x` again in block `cold`, a product with its rule, reading `copies`.
    fn copy(&mut self, x: u32, cold: usize, copies: &HashMap<u32, V>) -> V {
        if let Some(p) = self.ruled.get(&x).copied() {
            let (a, b) = (behind(copies, p.a), behind(copies, p.b));
            let zero = self.m.f32(0);
            let m = self.m.bin_flags(cold, Bin::Mul, a, b, p.flags);
            if self.limits.after && p.asks == [true; 2] {
                let kept = self.m.cmp(cold, pred::ONE, m, zero);
                return self.m.select(cold, kept, m, zero);
            }
            let mut is_zero: Option<V> = None;
            for (v, asked) in [(a, p.asks[0]), (b, p.asks[1] && !(p.asks[0] && a == b))] {
                if asked {
                    let one = self.m.cmp(cold, pred::OEQ, v, zero);
                    is_zero = Some(match is_zero {
                        Some(other) => self.m.bin(cold, Bin::Or, other, one),
                        None => one,
                    });
                }
            }
            let is_zero = is_zero.expect("a product under the rule asks one of its factors");
            return self.m.select(cold, is_zero, zero, m);
        }
        let mut inst = self.m.insts[x as usize].clone();
        map_operands(&mut inst.op, |v| *v = behind(copies, *v));
        let v = self.m.push(cold, inst.ty, inst.op);
        self.m.set_flags(v, inst.flags);
        v
    }

    /// The joins and the branches of the program's own `blocks` blocks read what stands for each
    /// value where they are.
    fn settle(&mut self, blocks: usize) {
        let (m, stands) = (&mut *self.m, &self.stands);
        for (b, blk) in m.blocks.iter_mut().enumerate() {
            if let Some(Term::CondBr(c, ..)) = &mut blk.term {
                *c = behind(stands, *c);
            }
            if b < blocks {
                for &p in &blk.phis {
                    map_operands(&mut m.insts[p as usize].op, |v| *v = behind(stands, *v));
                }
            }
        }
    }
}

/// Whether a stretch is asked about even where that costs more than it saves: only for the tests,
/// whose programs are small.
#[cfg(not(test))]
const fn whatever_it_costs() -> bool {
    false
}

#[cfg(test)]
fn whatever_it_costs() -> bool {
    AT_ANY_COST.get()
}

#[cfg(test)]
thread_local! {
    static AT_ANY_COST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The programs the translations of this thread bring to the pass, as they are before it, with
    /// their limits and the zero each has: for the tests over the title's own.
    static SEEN: std::cell::RefCell<Option<Vec<(Module, Limits, Option<V>)>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn seen(m: &Module, limits: Limits, zero: Option<V>) {
    SEEN.with_borrow_mut(|s| {
        if let Some(s) = s {
            s.push((m.clone(), limits, zero));
        }
    });
}

#[cfg(test)]
mod hard_tests;
#[cfg(test)]
mod zero_rule_tests;
