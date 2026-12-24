//! Tests of [`super`] with the numbers that are hard for it (written for s28-idiomas' pass, kept
//! over the one there is now): the console's product against the multiply-add for every pair of
//! hard factors, each proof, what a stretch asks and where it ends, and random programs, each run
//! by an interpreter before and after, on a host that flushes denormals and on one that does not.
//! Not among `crate::sources()`: editing a test keeps the kept translations.

use super::super::{Attr, Const};
use super::*;

/// Zeros, denormals, the ends of the normals, small and plain numbers, infinities and NaNs.
const HARD: [u32; 24] = [
    0x00000000, 0x80000000, 0x00000001, 0x80000001, 0x007FFFFF, 0x00800000, 0x80800000, 0x1E3CE508,
    0x20000000, 0xA0000000, 0x3DCCCCCD, 0x3F000000, 0x3F800000, 0xBF800000, 0x40A00000, 0xC1200000,
    0x5F000000, 0x7F7FFFFF, 0xFF7FFFFF, 0x7F800000, 0xFF800000, 0x7FC00000, 0xFFC00001, 0x7F800001,
];

/// A few of them, for programs of three and four inputs.
const FEW: [u32; 9] = [
    0x00000000, 0x80000000, 0x00000001, 0x3DCCCCCD, 0xC1200000, 0x7F7FFFFF, 0x7F800000, 0xFF800000,
    0x7FC00000,
];

/// The NaN a host's arithmetic gives.
const NAN: u32 = 0x7FFF_FFFF;

/// The limits of the switch with no word but the program's, with no questions, with the products
/// of quotients left as they are, and with every plain product a multiply-add.
fn usual() -> Limits {
    Limits::default()
}

fn proofs() -> Limits {
    Limits { products: 0, ..usual() }
}

fn wary() -> Limits {
    Limits { wary: true, ..usual() }
}

fn fused() -> Limits {
    Limits { fused: true, ..usual() }
}

/// A host's float operations.
#[derive(Debug, Clone, Copy)]
struct Host {
    /// Whether it takes a denormal for a zero of its sign, read or given.
    flush: bool,
    /// Whether what is no zero but too small for its floats is a zero of its sign, as it is on
    /// every host. Else it is +0: the one zero whose sign the pass may change ([`super`]), but
    /// for where every plain product is a multiply-add.
    signed_tiny: bool,
}

impl Host {
    /// What an operation gives: one NaN, and `x` as this host holds it. `tiny`: `x` is a zero that
    /// only its size made one.
    fn given(self, x: f32, tiny: bool) -> u32 {
        if x.is_nan() {
            NAN
        } else if !self.signed_tiny && (tiny || (self.flush && x.is_subnormal())) {
            0
        } else {
            self.read(x.to_bits()).to_bits()
        }
    }

    /// The float an operation reads from `bits`.
    fn read(self, bits: u32) -> f32 {
        let x = f32::from_bits(bits);
        if self.flush && x.is_subnormal() { f32::from_bits(bits & 0x8000_0000) } else { x }
    }

    fn product(self, a: f32, b: f32) -> u32 {
        self.given(a * b, a * b == 0.0 && a != 0.0 && b != 0.0)
    }

    fn mad(self, a: f32, b: f32, c: f32) -> u32 {
        let x = a.mul_add(b, c);
        self.given(x, x == 0.0 && c == 0.0 && a != 0.0 && b != 0.0)
    }
}

fn compared(p: u8, a: f32, b: f32) -> bool {
    use std::cmp::Ordering::{Equal, Greater, Less};
    match a.partial_cmp(&b) {
        None => p & 8 != 0,
        Some(Equal) => p & 1 != 0,
        Some(Greater) => p & 2 != 0,
        Some(Less) => p & 4 != 0,
    }
}

/// What a program leaves.
#[derive(Debug, Default, PartialEq, Eq)]
struct Left {
    /// Its stores in order, each with what it was given.
    stores: Vec<Vec<u64>>,
    /// Its reads of memory, of other lanes and of the quad, with what each was given and how many
    /// stores stood before it: sorted, as the pass may bring a read ahead of others.
    reads: Vec<(String, Vec<u64>)>,
}

/// One lane running a program of the tests.
struct Lane<'a> {
    m: &'a Module,
    inputs: &'a [u32],
    host: Host,
    /// Per instruction: the bits it gave last.
    held: Vec<u64>,
    left: Left,
}

impl<'a> Lane<'a> {
    fn new(m: &'a Module, inputs: &'a [u32], host: Host) -> Self {
        Self { m, inputs, host, held: vec![0; m.insts.len()], left: Left::default() }
    }

    fn bits(&self, v: V) -> u64 {
        match v {
            V::Inst(i) => self.held[i as usize],
            V::Const(i) => match &self.m.consts[i as usize] {
                (_, Const::Float(bits)) => u64::from(*bits),
                (ty, Const::Int(x)) => *x as u64 & self.ones(*ty),
                (_, c) => unreachable!("{c:?}"),
            },
            _ => unreachable!("{v:?}"),
        }
    }

    /// Every bit of an integer of type `ty`.
    fn ones(&self, ty: Ty) -> u64 {
        match self.m.types[ty.0 as usize] {
            TypeDef::Int(1) => 1,
            _ => u64::from(u32::MAX),
        }
    }

    fn float(&self, v: V) -> f32 {
        self.host.read(self.bits(v) as u32)
    }

    fn step(&mut self, i: u32) {
        let m = self.m;
        let inst = &m.insts[i as usize];
        let float = m.types[inst.ty.0 as usize] == TypeDef::Float;
        let got = match &inst.op {
            Op::Bin(op, a, b) if float => {
                let (a, b) = (self.float(*a), self.float(*b));
                u64::from(match op {
                    Bin::Add => self.host.given(a + b, false),
                    Bin::Sub => self.host.given(a - b, false),
                    Bin::Mul => self.host.product(a, b),
                    Bin::SDiv => self.host.given(a / b, false),
                    _ => unreachable!("{op:?}"),
                })
            }
            Op::Bin(op, a, b) => {
                let (a, b) = (self.bits(*a), self.bits(*b));
                let x = match op {
                    Bin::Add => a.wrapping_add(b),
                    Bin::And => a & b,
                    Bin::Or => a | b,
                    Bin::Xor => a ^ b,
                    _ => unreachable!("{op:?}"),
                };
                x & self.ones(inst.ty)
            }
            Op::Cmp(p, a, b) if *p < 16 => u64::from(compared(*p, self.float(*a), self.float(*b))),
            Op::Cmp(pred::IULT, a, b) => u64::from(self.bits(*a) < self.bits(*b)),
            Op::Select(c, a, b) => self.bits(if self.bits(*c) != 0 { *a } else { *b }),
            Op::Cast(Cast::Bitcast, x) => self.bits(*x),
            Op::Cast(Cast::UiToFp, x) => u64::from((self.bits(*x) as u32 as f32).to_bits()),
            Op::Call(f, args) => self.call(*f, args),
            op => unreachable!("{op:?}"),
        };
        self.held[i as usize] = got;
    }

    /// Enters a read of `args` by `name`: a number that says which one it is.
    fn reads(&mut self, name: &str, args: &[V]) -> usize {
        let mut given: Vec<u64> = args.iter().map(|&v| self.bits(v)).collect();
        given.push(self.left.stores.len() as u64);
        let which = given.iter().fold(name.len() as u64, |h, x| (h ^ x).wrapping_mul(0x9E37_79B1) >> 3);
        self.left.reads.push((name.to_owned(), given));
        which as usize
    }

    fn call(&mut self, f: u32, args: &[V]) -> u64 {
        let m = self.m;
        let code = m.int_value(args[0]).expect("an operation's code");
        let name = m.funcs[f as usize].name.as_str();
        let x = match (name, code) {
            ("dx.op.unary.f32", 6) => return self.bits(args[1]) & 0x7FFF_FFFF,
            ("dx.op.unary.f32", _) => {
                let x = self.float(args[1]);
                match code {
                    7 => x.max(0.0).min(1.0) + 0.0,
                    21 => x.exp2(),
                    22 => x - x.floor(),
                    23 => x.log2(),
                    24 => x.sqrt(),
                    25 => 1.0 / x.sqrt(),
                    27 => x.floor(),
                    83 => {
                        self.reads(name, &args[1..]);
                        x * 0.5
                    }
                    _ => unreachable!("unary {code}"),
                }
            }
            ("dx.op.binary.f32", 35 | 36) => {
                let (a, b) = (self.float(args[1]), self.float(args[2]));
                // (a NaN gives the other value, and -0 is less than +0)
                let greater = if a == b { a.is_sign_positive() } else { a > b };
                if b.is_nan() || (!a.is_nan() && greater == (code == 35)) { a } else { b }
            }
            ("dx.op.tertiary.f32", 46) => {
                let [a, b, c] = [1, 2, 3].map(|k| self.float(args[k]));
                return u64::from(self.host.mad(a, b, c));
            }
            ("dx.op.testInput.f32", _) => {
                return u64::from(self.inputs[self.bits(args[1]) as usize]);
            }
            ("dx.op.testZero.f32", _) => 0.0,
            ("dx.op.testStore", _) => {
                let given = args[1..].iter().map(|&v| self.bits(v)).collect();
                self.left.stores.push(given);
                0.0
            }
            ("dx.op.testRead.f32" | "dx.op.waveTest.f32", _) => {
                let which = self.reads(name, &args[1..]);
                f32::from_bits(self.inputs[which % self.inputs.len()])
            }
            _ => unreachable!("{name} {code}"),
        };
        u64::from(self.host.given(x, false))
    }
}

/// What `m` leaves, run on `host` by one lane that finds `inputs`.
fn run(m: &Module, inputs: &[u32], host: Host) -> Left {
    let mut lane = Lane::new(m, inputs, host);
    let (mut at, mut from) = (0, 0);
    for _ in 0..10_000 {
        let block = &m.blocks[at];
        // (all joins of a block at once)
        let came: Vec<u64> = block
            .phis
            .iter()
            .map(|&p| {
                let Op::Phi(incoming) = &m.insts[p as usize].op else { unreachable!("a join") };
                lane.bits(incoming.iter().find(|x| x.1 == from).expect("a value for the edge").0)
            })
            .collect();
        for (&p, x) in block.phis.iter().zip(came) {
            lane.held[p as usize] = x;
        }
        for &i in &block.body {
            lane.step(i);
        }
        from = at;
        at = match block.term {
            Some(Term::Br(next)) => next,
            Some(Term::CondBr(c, yes, no)) => {
                if lane.bits(c) != 0 {
                    yes
                } else {
                    no
                }
            }
            _ => {
                lane.left.reads.sort_unstable();
                return lane.left;
            }
        };
    }
    panic!("a program that does not end")
}

/// A program being written: its module, the block written now, and how many values it stores.
struct Kit {
    m: Module,
    b: usize,
    stores: u32,
}

impl Kit {
    fn new() -> Kit {
        let mut m = Module::default();
        let void = m.void();
        let main = m.func_ty(void, vec![]);
        m.ptr(main);
        m.function("main", main, None, true);
        let b = m.new_block();
        Kit { m, b, stores: 0 }
    }

    /// A call of `dx.op.<name>`, declared as it is called.
    fn call(&mut self, name: &str, attr: Attr, ret: Ty, code: u32, args: &[V]) -> V {
        let mut all = vec![self.m.i32(code)];
        all.extend(args);
        let params = all.iter().map(|&a| self.m.type_of(a)).collect();
        let ty = self.m.func_ty(ret, params);
        self.m.ptr(ty);
        let f = self.m.function(&format!("dx.op.{name}"), ty, Some(attr), false);
        self.m.call(self.b, f, all)
    }

    /// [`Self::call`] of a function that gives a float.
    fn float(&mut self, name: &str, attr: Attr, code: u32, args: &[V]) -> V {
        let t = self.m.float();
        self.call(name, attr, t, code, args)
    }

    fn num(&mut self, x: f32) -> V {
        self.m.f32(x.to_bits())
    }

    /// Input `n`, which nothing is known of.
    fn input(&mut self, n: u32) -> V {
        let n = self.m.i32(n);
        self.float("testInput.f32", Attr::ReadNone, 1000, &[n])
    }

    fn unary(&mut self, code: u32, x: V) -> V {
        self.float("unary.f32", Attr::ReadNone, code, &[x])
    }

    fn bin(&mut self, op: Bin, a: V, b: V) -> V {
        self.m.bin(self.b, op, a, b)
    }

    fn cmp(&mut self, p: u8, a: V, b: V) -> V {
        self.m.cmp(self.b, p, a, b)
    }

    fn select(&mut self, c: V, a: V, b: V) -> V {
        self.m.select(self.b, c, a, b)
    }

    fn is_zero(&mut self, x: V) -> V {
        let zero = self.num(0.0);
        self.cmp(pred::OEQ, x, zero)
    }

    /// `v_mul_legacy_f32` as the lowering writes it, `none` its question.
    fn guard(&mut self, none: V, a: V, b: V) -> V {
        let product = self.bin(Bin::Mul, a, b);
        let zero = self.num(0.0);
        self.select(none, zero, product)
    }

    fn legacy(&mut self, a: V, b: V) -> V {
        let (x, y) = (self.is_zero(a), self.is_zero(b));
        let none = self.bin(Bin::Or, x, y);
        self.guard(none, a, b)
    }

    fn store(&mut self, x: V) {
        let void = self.m.void();
        let at = self.m.i32(self.stores);
        self.stores += 1;
        self.call("testStore", Attr::NoUnwind, void, 1001, &[at, x]);
    }

    /// Ends the block written now with `t`, and goes on in `next`.
    fn goto(&mut self, t: Term, next: usize) {
        self.m.terminate(self.b, t);
        self.b = next;
    }

    fn end(&mut self) {
        self.m.terminate(self.b, Term::Ret);
    }
}

/// The calls of a program that may not be made twice, by name.
fn single_calls(m: &Module) -> Vec<String> {
    let effects = m.effects();
    let mut names = Vec::new();
    for &i in m.blocks.iter().flat_map(|b| &b.body) {
        if let Op::Call(f, args) = &m.insts[i as usize].op
            && (effects[*f as usize] != Effect::Pure || m.int_value(args[0]) == Some(83))
        {
            names.push(m.funcs[*f as usize].name.clone());
        }
    }
    names.sort_unstable();
    names
}

/// What the pass makes of `k`'s program within `limits`, first with a zero for its multiply-adds
/// (as `Shader::zero_rule_once` has one for it), then without. Both must leave the same as before
/// for each of `cases` (its inputs), on a host that flushes denormals and on one that does not:
/// to the bit where every plain product is a multiply-add, else but for the sign of what is too
/// small for a float.
fn same_after(k: &Kit, limits: Limits, cases: &[Vec<u32>]) -> [(Module, Once); 2] {
    let runs = |m: &Module| -> Vec<Left> {
        let host = |flush| Host { flush, signed_tiny: limits.fused };
        cases.iter().flat_map(|case| [false, true].map(|flush| run(m, case, host(flush)))).collect()
    };
    let mut was = k.m.clone();
    was.optimise(opt::DEAD);
    was.well_formed().unwrap_or_else(|e| panic!("the program as made: {e}"));
    let (left, calls) = (runs(&was), single_calls(&was));
    [true, false].map(|with_a_zero| {
        let mut k = Kit { m: was.clone(), b: 0, stores: 0 };
        let zero = with_a_zero.then(|| {
            let before = k.m.body_len(0);
            let zero = k.float("testZero.f32", Attr::ReadNone, 1002, &[]);
            k.m.raise_to_top(0, before);
            zero
        });
        let who = format!("{limits:?}, a zero for it: {with_a_zero}");
        let done = k.m.zero_rule_once(limits, zero).unwrap_or_else(|e| panic!("{who}: {e}"));
        k.m.well_formed().unwrap_or_else(|e| panic!("{who}: {e}"));
        assert_eq!(single_calls(&k.m), calls, "{who}: calls made twice, or lost");
        for (n, (want, got)) in left.iter().zip(&runs(&k.m)).enumerate() {
            let (case, flush) = (&cases[n / 2], n % 2 == 1);
            assert_eq!(got, want, "{who}: inputs {case:08x?}, flush {flush}");
        }
        k.m.write();
        (k.m, done)
    })
}

/// Every way to take `n` inputs of the hard values, of [`FEW`] where there are more than two.
fn hard(n: u32) -> Vec<Vec<u32>> {
    let of: &[u32] = if n > 2 { &FEW } else { &HARD };
    let mut all: Vec<Vec<u32>> = vec![Vec::new()];
    for _ in 0..n {
        for case in std::mem::take(&mut all) {
            all.extend(of.iter().map(|&x| [case.as_slice(), &[x]].concat()));
        }
    }
    all
}

/// How a test writes what its program stores, from the program's inputs.
type Body = fn(&mut Kit, &[V]) -> V;

/// The program of `n` inputs that stores what `body` makes of them.
fn program(n: u32, body: Body) -> Kit {
    let mut k = Kit::new();
    let inputs: Vec<V> = (0..n).map(|n| k.input(n)).collect();
    let v = body(&mut k, &inputs);
    k.store(v);
    k.end();
    k
}

/// `n` guarded products, each of the one before (`v` first) and an input, and their sum. (The
/// first takes the second input: a chain from that one begins with a square, which asks nothing.)
fn chain(k: &mut Kit, mut v: V, x: &[V], n: usize) -> V {
    let mut sum = k.num(1.0);
    for i in 0..n {
        v = k.legacy(v, x[(i + 1) % x.len()]);
        sum = k.bin(Bin::Add, sum, v);
    }
    sum
}

/// The instructions of block `b` that are as `is` says.
fn count(m: &Module, b: usize, is: impl Fn(&Op) -> bool) -> usize {
    m.blocks[b].body.iter().filter(|&&i| is(&m.insts[i as usize].op)).count()
}

/// The multiply-adds of block `b`.
fn mads(m: &Module, b: usize) -> usize {
    m.blocks[b].body.iter().filter(|&&i| m.dx_code(i) == Some(FMAD)).count()
}

/// How many products and questions, and what they ask.
fn questions(done: &Once) -> [u32; 3] {
    [done.asked, done.stretches, done.values]
}

#[test]
fn the_multiply_add_is_the_guarded_product_but_for_0_times_an_infinity_or_a_nan() {
    let mut nans = 0;
    for host in [false, true].map(|flush| Host { flush, signed_tiny: true }) {
        for (x, y) in HARD.iter().flat_map(|&x| HARD.map(|y| (x, y))) {
            let (a, b) = (host.read(x), host.read(y));
            let guarded = if a == 0.0 || b == 0.0 { 0 } else { host.product(a, b) };
            let got = host.mad(a, b, 0.0);
            if (a == 0.0 && !b.is_finite()) || (b == 0.0 && !a.is_finite()) {
                assert_eq!((guarded, got), (0, NAN), "{x:08x} {y:08x}");
                nans += 1;
            } else {
                assert_eq!(got, guarded, "{x:08x} {y:08x}, {host:?}");
            }
        }
    }
    assert!(nans > 0);
}

#[test]
fn a_product_proven_the_same_is_one_operation() {
    let proven: [(&str, u32, u32, Body); 14] = [
        ("a constant", 1, 1, |k, x| {
            let two = k.num(-2.0);
            k.legacy(two, x[0])
        }),
        ("a constant, the other factor asked alone", 1, 1, |k, x| {
            let two = k.num(2.0);
            let none = k.is_zero(x[0]);
            k.guard(none, two, x[0])
        }),
        ("a square", 1, 1, |k, x| k.legacy(x[0], x[0])),
        ("a square but for its sign", 1, 1, |k, x| {
            let zero = k.num(-0.0);
            let minus = k.bin(Bin::Sub, zero, x[0]);
            k.legacy(x[0], minus)
        }),
        ("a square of magnitudes", 1, 1, |k, x| {
            let size = k.unary(6, x[0]);
            k.legacy(size, x[0])
        }),
        ("two finite factors", 2, 1, |k, x| {
            let (a, b) = (k.unary(7, x[0]), k.unary(7, x[1]));
            k.legacy(a, b)
        }),
        ("a product saturated", 2, 1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            k.unary(7, v)
        }),
        ("a product not under 0", 2, 1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let zero = k.num(0.0);
            k.float("binary.f32", Attr::ReadNone, 35, &[v, zero])
        }),
        ("a product not over -1", 2, 1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let least = k.num(-1.0);
            k.float("binary.f32", Attr::ReadNone, 36, &[least, v])
        }),
        ("a product over 0.5, false for 0 and for a NaN", 2, 1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let (half, yes, no) = (k.num(0.5), k.num(1.0), k.num(2.0));
            let c = k.cmp(pred::OGT, v, half);
            k.select(c, yes, no)
        }),
        ("a product under 0.5 or a NaN, true for both", 2, 1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let (half, yes, no) = (k.num(0.5), k.num(1.0), k.num(2.0));
            let c = k.cmp(pred::UGT, half, v);
            k.select(c, yes, no)
        }),
        // A NaN or +0 in the first is one or the other in the second, and so on.
        ("a product of a product saturated", 3, 2, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let v = k.legacy(x[2], v);
            k.unary(7, v)
        }),
        ("three products, the last saturated", 3, 3, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let v = k.legacy(v, x[2]);
            let v = k.legacy(v, x[0]);
            k.unary(7, v)
        }),
        ("the root of a product's magnitude, not under 0", 2, 1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let v = k.unary(6, v);
            let v = k.unary(24, v);
            let zero = k.num(0.0);
            k.float("binary.f32", Attr::ReadNone, 35, &[zero, v])
        }),
    ];
    for (name, n, products, body) in proven {
        for limits in [proofs(), usual(), wary(), fused()] {
            let k = program(n, body);
            let [(m, done), (without, second)] = same_after(&k, limits, &hard(n));
            let all = Once { plain: products, signed: done.signed, ..Once::default() };
            assert_eq!(done, all, "{name}, {limits:?}");
            assert!(m.blocks.len() == 1 && (!limits.fused || done.signed == products), "{name}");
            let asks = |op: &Op| matches!(op, Op::Cmp(pred::OEQ, ..) | Op::Bin(Bin::Or, ..));
            assert_eq!(count(&m, 0, asks), 0, "{name}: its questions went with it");
            let muls = count(&m, 0, |op| matches!(op, Op::Bin(Bin::Mul, ..)));
            let adds = count(&m, 0, |op| matches!(op, Op::Bin(Bin::Add, ..)));
            assert_eq!([muls + mads(&m, 0), adds], [products as usize, 0], "{name}: one operation");
            assert_eq!(mads(&m, 0), done.signed as usize, "{name}");
            if limits.fused {
                let left = Once { left: products, ..Once::default() };
                assert_eq!((second, without.blocks.len()), (left, 1), "{name}: no zero for it");
            } else {
                assert_eq!((second, mads(&without, 0)), (all, 0), "{name}: with an addition");
            }
        }
    }
}

#[test]
fn a_product_not_proven_stays_as_it_was_unless_it_is_asked_about() {
    // (each is a NaN, not +0, for some input: over -1 is true for 0 and false for a NaN)
    let open: [(u32, Body); 7] = [
        (1, |k, x| k.legacy(x[0], x[1])),
        (1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let (least, yes, no) = (k.num(-1.0), k.num(1.0), k.num(2.0));
            let c = k.cmp(pred::OGT, v, least);
            k.select(c, yes, no)
        }),
        (1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let least = k.num(-1.0);
            k.float("binary.f32", Attr::ReadNone, 35, &[v, least])
        }),
        // One finite factor is not enough: 0 times the other's infinity.
        (1, |k, x| {
            let part = k.unary(7, x[0]);
            k.legacy(part, x[1])
        }),
        // What is added to a NaN is lost, saturated or not.
        (1, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let one = k.num(1.0);
            let v = k.bin(Bin::Add, v, one);
            k.unary(7, v)
        }),
        // One reader that tells is enough, behind another product too.
        (2, |k, x| {
            let v = k.legacy(x[0], x[1]);
            let w = k.legacy(v, x[1]);
            let part = k.unary(7, w);
            k.bin(Bin::Add, part, v)
        }),
        // The factors asked may have another sign than those multiplied (the clean-up does that).
        (1, |k, x| {
            let (a, b) = (k.is_zero(x[0]), k.is_zero(x[1]));
            let none = k.bin(Bin::Or, a, b);
            let zero = k.num(-0.0);
            let minus = k.bin(Bin::Sub, zero, x[0]);
            k.guard(none, minus, x[1])
        }),
    ];
    for (n, (products, body)) in open.into_iter().enumerate() {
        for limits in [proofs(), usual(), fused()] {
            // (alone they save less than asking costs)
            for (m, done) in same_after(&program(2, body), limits, &hard(2)) {
                // (of the sixth, the product that is only saturated is proven)
                let plain = u32::from(n == 5 && done.plain == 1);
                let want = Once { plain, left: products - plain, signed: done.signed, ..Once::default() };
                assert_eq!(done, want, "program {n}, {limits:?}");
                assert_eq!(m.blocks.len(), 1);
            }
        }
        AT_ANY_COST.set(true);
        for (_, done) in same_after(&program(2, body), usual(), &hard(2)) {
            assert_eq!(done.stretches, 0, "a question takes {FEWEST} products");
        }
        AT_ANY_COST.set(false);
    }
}

#[test]
fn a_stretch_asks_its_sum_and_is_made_again_beside_it() {
    for limits in [usual(), wary(), fused()] {
        let k = program(3, |k, x| chain(k, x[0], x, 6));
        let [(m, done), (without, second)] = same_after(&k, limits, &hard(3));
        assert_eq!(questions(&done), [6, 1, 1]);
        assert_eq!((done.plain, done.left, m.blocks.len()), (0, 0, 3));
        let selects = |b: usize| count(&m, b, |op| matches!(op, Op::Select(..)));
        assert_eq!([0, 1, 2].map(selects), [0, 6, 0], "the guards only in the block at the side");
        // (the last product's alone: its sum began further up than the pass looks for a value that is
        // no -0, and what the program stores tells the sign)
        assert_eq!(mads(&m, 0), if limits.fused { 6 } else { 1 }, "the products whose zero's sign may be told");
        if limits.fused {
            assert_eq!((second.left, second.stretches, without.blocks.len()), (6, 0, 1));
        } else {
            assert_eq!(questions(&second), [6, 1, 1]);
        }
    }
}

/// What a question costs and a product's rule does were timed on the card.
#[test]
fn six_products_pay_for_a_question_and_five_do_not() {
    for (_, done) in same_after(&program(3, |k, x| chain(k, x[0], x, 5)), usual(), &hard(3)) {
        assert_eq!((done.stretches, done.left), (0, 5));
    }
    for (_, done) in same_after(&program(3, |k, x| chain(k, x[0], x, 6)), usual(), &hard(3)) {
        assert_eq!((done.stretches, done.left), (1, 0));
    }
}

#[test]
fn a_stretch_ends_before_what_may_not_be_made_again() {
    let fences: [Body; 4] = [
        |k, x| k.float("testRead.f32", Attr::ReadOnly, 1003, &[x[0]]),
        |k, x| k.float("waveTest.f32", Attr::NoUnwind, 1004, &[x[0]]),
        |k, x| k.unary(83, x[0]),
        |k, x| {
            k.store(x[0]);
            x[0]
        },
    ];
    for fence in fences {
        let mut k = Kit::new();
        let x: Vec<V> = (0..3).map(|n| k.input(n)).collect();
        let v = chain(&mut k, x[0], &x, 6);
        // What depends on no product stays where it is, inside the stretch.
        let apart = fence(&mut k, &[x[1]]);
        let v = fence(&mut k, &[v]);
        let sum = chain(&mut k, v, &x, 6);
        k.store(sum);
        k.store(apart);
        k.end();
        for (_, done) in same_after(&k, usual(), &hard(3)) {
            assert_eq!((done.asked, done.stretches), (12, 2));
        }
    }
}

#[test]
fn a_quotient_keeps_its_rule_where_the_pass_is_wary() {
    let body: Body = |k, x| {
        let one = k.num(1.0);
        let q = k.bin(Bin::SDiv, one, x[0]);
        let mut v = x[1];
        for i in 0..8 {
            let sum = k.bin(Bin::Add, v, x[i % 2]);
            v = k.legacy(sum, q);
        }
        v
    };
    for (m, done) in same_after(&program(2, body), wary(), &hard(2)) {
        assert_eq!((done.asked, done.left, m.blocks.len()), (0, 8, 1));
    }
    for (_, done) in same_after(&program(2, body), usual(), &hard(2)) {
        assert_eq!((done.asked, done.left, done.stretches), (8, 0, 1));
    }
    // Among others it stays as it is on both sides of the question, which waits for it.
    let mixed: Body = |k, x| {
        let one = k.num(1.0);
        let q = k.bin(Bin::SDiv, one, x[0]);
        let sum = chain(k, x[0], x, 7);
        let v = k.legacy(sum, q);
        k.bin(Bin::Add, v, one)
    };
    for (m, done) in same_after(&program(2, mixed), wary(), &hard(2)) {
        assert_eq!((done.asked, done.left, done.stretches), (7, 1, 1));
        let selects = |b: usize| count(&m, b, |op| matches!(op, Op::Select(..)));
        assert_eq!(selects(0) + selects(2), 1, "the quotient's rule, asked for on the way of all");
    }
}

#[test]
fn what_hides_a_nan_asks_for_it() {
    // A comparison, a register's bits, and a smaller of two, each read by a store; and two
    // selections that need not take the value, of one of them and of either.
    let hiding: [Body; 5] = [
        |k, v| {
            let (least, yes, no) = (k.num(-1.0), k.num(1.0), k.num(2.0));
            let c = k.cmp(pred::OGT, v[0], least);
            k.select(c, yes, no)
        },
        |k, v| {
            let (f32t, i32t) = (k.m.float(), k.m.int(32));
            let bits = k.m.cast(k.b, Cast::Bitcast, v[0], i32t);
            let low = k.m.i32(0x3F80_FFFF);
            let bits = k.bin(Bin::And, bits, low);
            k.m.cast(k.b, Cast::Bitcast, bits, f32t)
        },
        |k, v| {
            let five = k.num(5.0);
            k.float("binary.f32", Attr::ReadNone, 36, &[v[0], five])
        },
        |k, v| {
            let c = k.is_zero(v[2]);
            let five = k.num(5.0);
            k.select(c, five, v[0])
        },
        |k, v| {
            let c = k.is_zero(v[2]);
            k.select(c, v[1], v[0])
        },
    ];
    for (n, body) in hiding.into_iter().enumerate() {
        let mut k = Kit::new();
        let x: Vec<V> = (0..3).map(|n| k.input(n)).collect();
        let sums = [chain(&mut k, x[0], &x, 6), chain(&mut k, x[2], &x, 6)];
        let v = body(&mut k, &[sums[0], sums[1], x[2]]);
        k.store(v);
        k.end();
        for limits in [usual(), fused()] {
            let [(_, done), _] = same_after(&k, limits, &hard(3));
            // (of the first four, the second sum is read by nothing)
            assert_eq!(questions(&done), [if n == 4 { 12 } else { 6 }, 1, 1], "program {n}");
        }
    }
}

/// A block written later that runs first: what the first one gives is replaced in the copies the
/// other made of what reads it. And a branch on a value of a stretch, and one joined after it.
#[test]
fn values_are_followed_over_blocks_branches_and_joins() {
    let mut k = Kit::new();
    let x: Vec<V> = (0..4).map(|n| k.input(n)).collect();
    let (last, first) = (k.m.new_block(), k.m.new_block());
    k.goto(Term::Br(first), first);
    let v = chain(&mut k, x[0], &x[..2], 6);
    k.goto(Term::Br(last), last);
    let w = k.legacy(v, x[2]);
    let other = k.legacy(x[2], x[3]);
    let w = k.bin(Bin::Add, w, other);
    let w = chain(&mut k, w, &x[1..], 5);
    let w = k.bin(Bin::Add, w, v);
    let least = k.num(-1.0);
    let c = k.cmp(pred::OGT, w, least);
    let (then, join) = (k.m.new_block(), k.m.new_block());
    k.goto(Term::CondBr(c, then, join), then);
    let more = chain(&mut k, w, &x[1..], 6);
    k.goto(Term::Br(join), join);
    let f32t = k.m.float();
    let either = k.m.phi(join, f32t);
    k.m.set_phi(either, vec![(w, last), (more, then)]);
    k.store(either);
    k.end();
    for limits in [usual(), fused()] {
        let [(_, done), _] = same_after(&k, limits, &hard(4));
        assert_eq!((done.asked, done.stretches, done.left), (19, 3, 0));
    }
}

/// A block that is its own loop: what comes round it comes from where the block ends now.
#[test]
fn a_loop_of_one_block_goes_round_from_its_last_part() {
    let mut k = Kit::new();
    let x: Vec<V> = (0..3).map(|n| k.input(n)).collect();
    let (body, after) = (k.m.new_block(), k.m.new_block());
    k.goto(Term::Br(body), body);
    let (f32t, i32t) = (k.m.float(), k.m.int(32));
    let (v, turn) = (k.m.phi(body, f32t), k.m.phi(body, i32t));
    let next = chain(&mut k, v, &x, 6);
    let (none, one, three) = (k.m.i32(0), k.m.i32(1), k.m.i32(3));
    let count = k.bin(Bin::Add, turn, one);
    let more = k.cmp(pred::IULT, count, three);
    k.m.set_phi(v, vec![(x[0], 0), (next, body)]);
    k.m.set_phi(turn, vec![(none, 0), (count, body)]);
    k.goto(Term::CondBr(more, body, after), after);
    k.store(next);
    k.end();
    for (_, done) in same_after(&k, usual(), &hard(3)) {
        assert_eq!((done.asked, done.stretches, done.left), (6, 1, 0));
    }
}

/// Without a zero for its multiply-adds a program that must have them has no plain product; the
/// zero can be asked of its products all the same.
#[test]
fn no_multiply_add_no_plain_product() {
    let k = program(3, |k, x| {
        let two = k.num(2.0);
        let v = k.legacy(two, x[0]);
        chain(k, v, x, 8)
    });
    let [with, (without, left)] = same_after(&k, fused(), &hard(3));
    assert_eq!((with.1.plain, with.1.asked, mads(&with.0, 0)), (1, 8, 9));
    assert_eq!(left, Once { left: 9, ..Once::default() });
    assert_eq!(without.blocks.len(), 1);
    let mut m = k.m.clone();
    let done = m.zero_rule_once(Limits { after: true, ..fused() }, None).expect("written");
    // (all of them: the constant is asked here too, as a program not cleaned up asks it)
    assert_eq!((done.left, done.after, done.plain, done.stretches), (9, 9, 0, 0));
    assert_eq!(count(&m, 0, |op| matches!(op, Op::Cmp(pred::ONE, ..))), 9);
}

/// [`Module::blind_to_nan`] says yes only where +0 and a NaN give the same, and says it for the
/// readers the title's programs have.
#[test]
fn a_reader_is_blind_only_where_0_and_a_nan_give_the_same() {
    let mut k = Kit::new();
    let v = k.input(0);
    let id = |v: V| match v {
        V::Inst(i) => i,
        _ => unreachable!("{v:?}"),
    };
    let mut blind = 0;
    for bits in HARD {
        let (c, x) = (k.m.f32(bits), f32::from_bits(bits));
        for p in 1..15 {
            for left in [true, false] {
                let i = if left { k.cmp(p, v, c) } else { k.cmp(p, c, v) };
                let gives = |with: f32| if left { compared(p, with, x) } else { compared(p, x, with) };
                if k.m.blind_to_nan(id(i), v) {
                    assert_eq!(gives(0.0), gives(f32::NAN), "predicate {p}, {bits:08x}, left {left}");
                    blind += 1;
                } else if x.is_normal() || x == 0.0 || x.is_infinite() {
                    assert_ne!(gives(0.0), gives(f32::NAN), "predicate {p}, {bits:08x}, left {left}: seen");
                }
            }
        }
        for code in [35, 36] {
            let i = k.float("binary.f32", Attr::ReadNone, code, &[v, c]);
            let gives = |with: u32| {
                let inputs = [with];
                let mut lane = Lane::new(&k.m, &inputs, Host { flush: false, signed_tiny: true });
                lane.step(id(v));
                lane.step(id(i));
                lane.bits(i)
            };
            if k.m.blind_to_nan(id(i), v) {
                assert_eq!(gives(0), gives(NAN), "operation {code}, {bits:08x}");
                blind += 1;
            }
        }
    }
    assert!(blind > 200, "{blind}");
    for (code, wanted) in [(6, false), (7, true), (21, false), (22, false), (24, false), (27, false)] {
        let i = k.unary(code, v);
        assert_eq!(k.m.blind_to_nan(id(i), v), wanted, "operation {code}");
    }
    let sum = k.bin(Bin::Add, v, v);
    assert!(!k.m.blind_to_nan(id(sum), v));
}

// ---- random programs ----

/// Programs of the lowering's guarded products among everything a stretch meets, over ifs and
/// loops.
struct Random {
    k: Kit,
    seed: u64,
    floats: Vec<V>,
    ints: Vec<V>,
    flags: Vec<V>,
    /// The questions made in a block, by their float: guards share them, as the clean-up leaves
    /// them.
    zeros: HashMap<(usize, V), V>,
    /// Of 100 operations, how many are guards.
    dense: usize,
}

/// The values a [`Random`] can use at some place.
#[derive(Clone)]
struct Scope {
    floats: Vec<V>,
    ints: Vec<V>,
    flags: Vec<V>,
}

/// How many inputs a [`Random`] program has.
const INPUTS: u32 = 6;

impl Random {
    fn next(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }

    /// A place among `n`, the last ones more often: products of products.
    fn place(&mut self, n: usize) -> usize {
        if self.next(5) < 3 { n - 1 - self.next(4).min(n - 1) } else { self.next(n) }
    }

    fn float(&mut self) -> V {
        if self.next(8) == 0 {
            let bits = HARD[self.next(HARD.len())];
            return self.k.m.f32(bits);
        }
        let n = self.place(self.floats.len());
        self.floats[n]
    }

    fn flag(&mut self) -> V {
        let n = self.place(self.flags.len());
        self.flags[n]
    }

    fn int(&mut self) -> V {
        let n = self.place(self.ints.len());
        self.ints[n]
    }

    fn zero_asked(&mut self, x: V) -> V {
        let at = (self.k.b, x);
        if let Some(&c) = self.zeros.get(&at)
            && self.next(5) != 0
        {
            return c;
        }
        let c = self.k.is_zero(x);
        self.zeros.insert(at, c);
        c
    }

    fn guard(&mut self) -> V {
        let (a, b) = (self.float(), self.float());
        let b = if self.next(12) == 0 { a } else { b };
        let m = &self.k.m;
        let never_zero = m.bounded_nonzero(b, 12) || m.is_provably_nonzero_finite_f32(b);
        let none = if never_zero && self.next(2) == 0 {
            self.zero_asked(a)
        } else {
            let (x, y) = (self.zero_asked(a), self.zero_asked(b));
            self.k.bin(Bin::Or, x, y)
        };
        self.k.guard(none, a, b)
    }

    fn operation(&mut self) {
        if self.next(100) < self.dense {
            let v = self.guard();
            self.floats.push(v);
            return;
        }
        let (a, b) = (self.float(), self.float());
        let v = match self.next(24) {
            0..=3 => self.k.bin(Bin::Add, a, b),
            4 => self.k.bin(Bin::Sub, a, b),
            5 => self.k.bin(Bin::Mul, a, b),
            6 => self.k.bin(Bin::SDiv, a, b),
            7 => {
                let zero = self.k.num(-0.0);
                self.k.bin(Bin::Sub, zero, a)
            }
            8 | 9 => {
                let c = self.float();
                self.k.float("tertiary.f32", Attr::ReadNone, 46, &[a, b, c])
            }
            10 | 11 => {
                let code = [6, 7, 7, 21, 22, 23, 24, 25, 27][self.next(9)];
                self.k.unary(code, a)
            }
            12 | 13 => {
                let zero = self.k.num(0.0);
                let b = if self.next(2) == 0 { zero } else { b };
                let code = [35, 36][self.next(2)];
                self.k.float("binary.f32", Attr::ReadNone, code, &[a, b])
            }
            14 | 15 => {
                let p = 1 + self.next(14) as u8;
                let c = self.k.cmp(p, a, b);
                self.flags.push(c);
                return;
            }
            16 | 17 => {
                let c = self.flag();
                self.k.select(c, a, b)
            }
            18 => {
                let (x, y) = (self.flag(), self.flag());
                let op = [Bin::And, Bin::Or, Bin::Xor][self.next(3)];
                let c = self.k.bin(op, x, y);
                self.flags.push(c);
                return;
            }
            19 => {
                let i32t = self.k.m.int(32);
                let bits = self.k.m.cast(self.k.b, Cast::Bitcast, a, i32t);
                let other = self.int();
                let op = [Bin::And, Bin::Xor, Bin::Add][self.next(3)];
                let mixed = self.k.bin(op, bits, other);
                let kept = if self.next(2) == 0 { bits } else { mixed };
                self.ints.push(kept);
                return;
            }
            20 => {
                let (bits, f32t) = (self.int(), self.k.m.float());
                self.k.m.cast(self.k.b, Cast::Bitcast, bits, f32t)
            }
            21 => {
                let (bits, f32t) = (self.int(), self.k.m.float());
                self.k.m.cast(self.k.b, Cast::UiToFp, bits, f32t)
            }
            _ => match self.next(8) {
                0 => self.k.float("testRead.f32", Attr::ReadOnly, 1003, &[a]),
                1 => self.k.float("waveTest.f32", Attr::NoUnwind, 1004, &[a]),
                2 => self.k.unary(83, a),
                3 => {
                    self.k.store(a);
                    return;
                }
                _ => self.k.bin(Bin::Add, a, b),
            },
        };
        self.floats.push(v);
    }

    fn scope(&self) -> Scope {
        Scope { floats: self.floats.clone(), ints: self.ints.clone(), flags: self.flags.clone() }
    }

    fn back_to(&mut self, s: &Scope) {
        let s = s.clone();
        (self.floats, self.ints, self.flags) = (s.floats, s.ints, s.flags);
    }

    fn code(&mut self, depth: usize, parts: usize) {
        for _ in 0..parts {
            for _ in 0..4 + self.next(20) {
                self.operation();
            }
            if depth > 0 {
                match self.next(3) {
                    0 => self.branch(depth - 1),
                    1 => self.turns(depth - 1),
                    _ => {}
                }
            }
        }
    }

    /// An `if`, with or without an `else`, and joins of what its sides made.
    fn branch(&mut self, depth: usize) {
        let (c, before, top) = (self.flag(), self.scope(), self.k.b);
        let (then, join) = (self.k.m.new_block(), self.k.m.new_block());
        let other = if self.next(2) == 0 { self.k.m.new_block() } else { join };
        self.k.goto(Term::CondBr(c, then, other), then);
        self.code(depth, 1);
        let mut sides = vec![(self.scope(), self.k.b)];
        self.back_to(&before);
        if other == join {
            sides.push((self.scope(), top));
            self.k.goto(Term::Br(join), join);
        } else {
            self.k.goto(Term::Br(join), other);
            self.code(depth, 1);
            sides.push((self.scope(), self.k.b));
            self.back_to(&before);
            self.k.goto(Term::Br(join), join);
        }
        let (f32t, i1t) = (self.k.m.float(), self.k.m.int(1));
        for _ in 0..1 + self.next(3) {
            let from = sides.iter().map(|(s, b)| (s.floats[self.place(s.floats.len())], *b)).collect();
            let v = self.k.m.phi(join, f32t);
            self.k.m.set_phi(v, from);
            self.floats.push(v);
        }
        let from = sides.iter().map(|(s, b)| (s.flags[self.place(s.flags.len())], *b)).collect();
        let c = self.k.m.phi(join, i1t);
        self.k.m.set_phi(c, from);
        self.flags.push(c);
    }

    /// A loop of a few turns; of one block where its body has no branch.
    fn turns(&mut self, depth: usize) {
        let (before, top) = (self.scope(), self.k.b);
        let (head, after) = (self.k.m.new_block(), self.k.m.new_block());
        self.k.goto(Term::Br(head), head);
        let (f32t, i32t) = (self.k.m.float(), self.k.m.int(32));
        let turn = self.k.m.phi(head, i32t);
        let round: Vec<V> = (0..1 + self.next(3)).map(|_| self.k.m.phi(head, f32t)).collect();
        self.floats.extend(&round);
        let depth = if self.next(2) == 0 { 0 } else { depth };
        self.code(depth, 1);
        let most = 1 + self.next(3) as u32;
        let (none, one, most) = (self.k.m.i32(0), self.k.m.i32(1), self.k.m.i32(most));
        let count = self.k.bin(Bin::Add, turn, one);
        let mut more = self.k.cmp(pred::IULT, count, most);
        if self.next(2) == 0 {
            let c = self.flag();
            more = self.k.bin(Bin::And, more, c);
        }
        let latch = self.k.b;
        self.k.m.set_phi(turn, vec![(none, top), (count, latch)]);
        for v in round {
            let first = before.floats[self.place(before.floats.len())];
            let next = self.float();
            self.k.m.set_phi(v, vec![(first, top), (next, latch)]);
        }
        self.k.goto(Term::CondBr(more, head, after), after);
        // Whatever can be used at the end of the last turn can be after it.
        let last = self.scope();
        self.back_to(&before);
        for _ in 0..3 {
            let v = last.floats[self.place(last.floats.len())];
            self.floats.push(v);
        }
        let c = last.flags[self.place(last.flags.len())];
        self.flags.push(c);
    }

    fn program(seed: u64) -> Random {
        let mut k = Kit::new();
        let floats: Vec<V> = (0..INPUTS).map(|n| k.input(n)).collect();
        let ints = vec![k.m.i32(3), k.m.i32(0x3F80_0000)];
        let flags = vec![k.cmp(pred::OGT, floats[0], floats[1])];
        let mut r = Random {
            k,
            seed: (seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            floats,
            ints,
            flags,
            zeros: HashMap::new(),
            dense: 0,
        };
        r.dense = [25, 45, 70][r.next(3)];
        let (depth, parts) = (r.next(4), 1 + r.next(3));
        r.code(depth, parts);
        for _ in 0..1 + r.next(4) {
            let v = r.float();
            r.k.store(v);
        }
        let (c, yes, no) = (r.flag(), r.k.num(1.0), r.k.num(2.0));
        let v = r.k.select(c, yes, no);
        r.k.store(v);
        r.k.end();
        r
    }

    /// Inputs: plain numbers, some or many of them hard.
    fn inputs(&mut self) -> Vec<u32> {
        let hard = [0, 2, 5][self.next(3)];
        (0..INPUTS)
            .map(|_| {
                if self.next(10) < hard {
                    HARD[self.next(HARD.len())]
                } else {
                    ((self.next(4001) as f32 - 2000.0) / 128.0).to_bits()
                }
            })
            .collect()
    }
}

#[test]
fn random_programs_leave_the_same_after_every_form() {
    let short = Limits { live: 4, products: 6, reads: 2, ..usual() };
    let mut sums = Vec::new();
    for (name, limits, any_cost) in [
        ("proofs", proofs(), false),
        ("worth it", usual(), false),
        ("every question", usual(), true),
        ("short stretches", short, true),
        ("wary", wary(), true),
        ("multiply-adds", fused(), true),
        ("multiply-adds, wary", Limits { wary: true, ..fused() }, true),
    ] {
        AT_ANY_COST.set(any_cost);
        let mut sum = [0; 5];
        for seed in 0..600 {
            let mut r = Random::program(seed);
            let cases: Vec<Vec<u32>> = (0..4).map(|_| r.inputs()).collect();
            for (_, done) in same_after(&r.k, limits, &cases) {
                for (sum, n) in sum.iter_mut().zip([done.plain, done.asked, done.stretches, done.signed, done.left]) {
                    *sum += n;
                }
            }
        }
        println!("{name}: {sum:?} (plain, asked, stretches, signed, left)");
        sums.push(sum);
    }
    AT_ANY_COST.set(false);
    // (or the test says nothing)
    assert!(sums.iter().all(|s| s[0] > 700 && s[3] > 300), "{sums:?}");
    assert!(sums[0][1] == 0 && sums[1..].iter().all(|s| s[1] > 300 && s[2] > 50), "{sums:?}");
    assert!(sums[2][2] > 400 && sums[4][4] > sums[2][4], "{sums:?}");
}
