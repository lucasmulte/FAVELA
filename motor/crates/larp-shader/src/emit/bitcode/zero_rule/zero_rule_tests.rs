//! Tests of the zero rule asked once ([`super`]): programs written by hand for what the pass must
//! and must not do, made-up ones run as they are and rewritten on a model of one lane, and (when
//! asked for) the title's own, run the same way and validated. What a program writes, and in
//! which order, must be the same to the bit. Not among `crate::sources()`: editing a test keeps
//! the kept translations.

use std::ops::RangeInclusive;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::super::{Attr, Const, Inst, Rmw};
use super::*;

// ---- the model ----

/// The instructions after which a run is given up: a loop on made-up numbers.
const LONGEST: usize = 60_000;

fn mix(a: u64, b: u64) -> u64 {
    let mut x = (a ^ b.rotate_left(29)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ (x >> 27)
}

fn named(name: &str) -> u64 {
    name.bytes().fold(0x0A3E, |h, c| mix(h, u64::from(c)))
}

fn low(bits: u32) -> u64 {
    if bits >= 64 { u64::MAX } else { (1 << bits) - 1 }
}

fn wide(bits: u32, x: u64) -> i64 {
    if bits >= 64 { x as i64 } else { ((x << (64 - bits)) as i64) >> (64 - bits) }
}

/// A float as the card takes it: one too small for it is a zero of its sign.
fn float(bits: u64) -> f32 {
    let x = f32::from_bits(bits as u32);
    if x.is_subnormal() { 0f32.copysign(x) } else { x }
}

/// A float as the card gives it: one NaN; and +0 for a result too small for it, the one thing
/// the pass may change the sign of.
fn bits_of(x: f32) -> u64 {
    u64::from(if x.is_nan() {
        0x7FC0_0000
    } else if x.is_subnormal() {
        0
    } else {
        x.to_bits()
    })
}

/// A half as a float.
fn half(bits: u64) -> f32 {
    let (e, m) = ((bits as u32 >> 10) & 31, bits as u32 & 0x3FF);
    let size = match e {
        0 => m as f32 / (1 << 24) as f32,
        31 if m != 0 => f32::NAN,
        31 => f32::INFINITY,
        _ => f32::from_bits((e + 112) << 23 | m << 13),
    };
    if bits & 0x8000 != 0 { -size } else { size }
}

/// The nearest half of a float: one NaN.
fn half_bits(x: f32) -> u64 {
    u64::from(if x.is_nan() { 0x7E00 } else { crate::emit::lower::f16_bits_rne_model(x.to_bits(), true) })
}

/// What a run of one lane did: every write in order, with all it was given, and the blocks it
/// went through.
#[derive(Debug, Default)]
struct Ran {
    did: Vec<(String, Vec<u64>)>,
    went: Vec<usize>,
}

struct Lane<'m> {
    m: &'m Module,
    fx: Vec<Effect>,
    seed: u64,
    /// Whether infinities and NaNs are among the made-up floats.
    wild: bool,
    vals: Vec<u64>,
    /// What each compare-exchange gave: the old value, and whether it was exchanged.
    pairs: HashMap<u32, [u64; 2]>,
    memory: HashMap<u64, u64>,
    ran: Ran,
}

impl Lane<'_> {
    fn constant(&self, c: u32) -> u64 {
        let (ty, c) = &self.m.consts[c as usize];
        match c {
            Const::Int(x) => *x as u64 & low(self.m.int_bits(*ty).unwrap_or(64)),
            Const::Half(x) => u64::from(*x),
            Const::Float(x) => u64::from(*x),
            Const::Undef => 0,
            Const::Aggregate(of) => of.iter().fold(7, |h, &c| mix(h, self.constant(c))),
        }
    }

    fn val(&self, v: V) -> u64 {
        match v {
            V::Inst(i) => self.vals[i as usize],
            V::Const(c) => self.constant(c),
            V::Global(g) => named(&self.m.globals[g as usize].name),
            V::Func(_) => 0,
        }
    }

    fn made_up_float(&self, h: u64) -> u64 {
        bits_of(match h & 63 {
            0 if self.wild => f32::INFINITY,
            1 if self.wild => f32::NEG_INFINITY,
            2 if self.wild => f32::NAN,
            3..=10 => 0.0,
            11..=14 => -0.0,
            _ => {
                let x = ((h >> 8) % 29 + 1) as f32 * 0.25;
                if h >> 40 & 1 != 0 { -x } else { x }
            }
        })
    }

    /// A made-up value of type `ty` out of `h`.
    fn made_up(&self, h: u64, ty: Ty) -> u64 {
        match &self.m.types[ty.0 as usize] {
            TypeDef::Float => self.made_up_float(h),
            // (a register: a float as often as a number)
            TypeDef::Int(32) => match h & 7 {
                0..=3 => self.made_up_float(h >> 3),
                4..=6 => h >> 8 & 15,
                _ => h >> 8 & low(32),
            },
            TypeDef::Int(bits) => h >> 8 & low(*bits),
            TypeDef::Half => [0, 0x3C00, 0xBC00, 0x4000][(h & 3) as usize],
            TypeDef::Double => f64::from(float(self.made_up_float(h))).to_bits(),
            _ => h,
        }
    }

    fn loaded(&self, at: u64, ty: Ty) -> u64 {
        self.memory.get(&at).copied().unwrap_or_else(|| self.made_up(mix(self.seed, at), ty))
    }

    fn put(&mut self, what: &str, at: u64, x: u64) {
        self.memory.insert(at, x);
        self.ran.did.push((what.to_owned(), vec![at, x]));
    }

    /// What instruction `i` gives; `None`: the model does not know it.
    fn inst(&mut self, i: u32) -> Option<u64> {
        let m = self.m;
        let Inst { ty, op, .. } = &m.insts[i as usize];
        let ty = *ty;
        let def = &m.types[ty.0 as usize];
        let v = |x: &V| self.val(*x);
        Some(match op {
            Op::Bin(op, x, y) if matches!(def, TypeDef::Float | TypeDef::Half) => {
                let halves = *def == TypeDef::Half;
                let [x, y] = [x, y].map(|x| if halves { half(v(x)) } else { float(v(x)) });
                let r = match op {
                    Bin::Add => x + y,
                    Bin::Sub => x - y,
                    // (too small)
                    Bin::Mul if x != 0.0 && y != 0.0 && x * y == 0.0 => 0.0,
                    Bin::Mul => x * y,
                    Bin::SDiv => x / y,
                    _ => return None,
                };
                if halves { half_bits(r) } else { bits_of(r) }
            }
            Op::Bin(op, x, y) if *def == TypeDef::Double => {
                let (x, y) = (f64::from_bits(v(x)), f64::from_bits(v(y)));
                let r = match op {
                    Bin::Add => x + y,
                    Bin::Sub => x - y,
                    Bin::Mul => x * y,
                    Bin::SDiv => x / y,
                    _ => return None,
                };
                if r.is_nan() { f64::NAN.to_bits() } else { r.to_bits() }
            }
            Op::Bin(op, x, y) => {
                let bits = m.int_bits(ty)?;
                let (x, y) = (v(x), v(y));
                let (sx, sy) = (wide(bits, x), wide(bits, y));
                let by = (y % u64::from(bits)) as u32;
                let r = match op {
                    Bin::Add => x.wrapping_add(y),
                    Bin::Sub => x.wrapping_sub(y),
                    Bin::Mul => x.wrapping_mul(y),
                    Bin::And => x & y,
                    Bin::Or => x | y,
                    Bin::Xor => x ^ y,
                    Bin::Shl => x << by,
                    Bin::LShr => x >> by,
                    Bin::AShr => (sx >> by) as u64,
                    Bin::UDiv | Bin::SDiv | Bin::URem if y == 0 => 0,
                    Bin::UDiv => x / y,
                    Bin::URem => x % y,
                    Bin::SDiv => sx.wrapping_div(sy) as u64,
                };
                r & low(bits)
            }
            Op::Cast(op, x) => {
                let from = &m.types[m.type_of(*x).0 as usize];
                let x = v(x);
                match (op, from, def) {
                    (Cast::Bitcast, ..) => x,
                    (Cast::Trunc | Cast::ZExt, TypeDef::Int(_), TypeDef::Int(bits)) => x & low(*bits),
                    (Cast::SExt, TypeDef::Int(of), TypeDef::Int(bits)) => wide(*of, x) as u64 & low(*bits),
                    (Cast::FpToUi, TypeDef::Float, TypeDef::Int(bits)) => u64::from(float(x) as u32) & low(*bits),
                    (Cast::FpToSi, TypeDef::Float, TypeDef::Int(bits)) => i64::from(float(x) as i32) as u64 & low(*bits),
                    (Cast::UiToFp, TypeDef::Int(_), TypeDef::Float) => bits_of(x as f32),
                    (Cast::SiToFp, TypeDef::Int(of), TypeDef::Float) => bits_of(wide(*of, x) as f32),
                    (Cast::UiToFp, TypeDef::Int(_), TypeDef::Half) => half_bits(x as f32),
                    (Cast::SiToFp, TypeDef::Int(of), TypeDef::Half) => half_bits(wide(*of, x) as f32),
                    (Cast::FpExt, TypeDef::Half, TypeDef::Float) => bits_of(half(x)),
                    (Cast::FpTrunc, TypeDef::Float, TypeDef::Half) => half_bits(float(x)),
                    (Cast::FpExt, TypeDef::Float, TypeDef::Double) => f64::from(float(x)).to_bits(),
                    (Cast::FpTrunc, TypeDef::Double, TypeDef::Float) => bits_of(f64::from_bits(x) as f32),
                    _ => return None,
                }
            }
            Op::Cmp(p, x, y) => {
                let of = &m.types[m.type_of(*x).0 as usize];
                let (x, y) = (v(x), v(y));
                let holds = |x: f64, y: f64| {
                    let order = match x.partial_cmp(&y) {
                        None => 8,
                        Some(std::cmp::Ordering::Equal) => 1,
                        Some(std::cmp::Ordering::Greater) => 2,
                        Some(std::cmp::Ordering::Less) => 4,
                    };
                    *p & order != 0
                };
                u64::from(match of {
                    TypeDef::Float => holds(f64::from(float(x)), f64::from(float(y))),
                    TypeDef::Half => holds(f64::from(half(x)), f64::from(half(y))),
                    TypeDef::Double => holds(f64::from_bits(x), f64::from_bits(y)),
                    TypeDef::Int(bits) => {
                        let (sx, sy) = (wide(*bits, x), wide(*bits, y));
                        match *p {
                            pred::EQ => x == y,
                            pred::NE => x != y,
                            pred::IUGT => x > y,
                            pred::IUGE => x >= y,
                            pred::IULT => x < y,
                            pred::IULE => x <= y,
                            pred::SGT => sx > sy,
                            pred::SGE => sx >= sy,
                            pred::SLT => sx < sy,
                            pred::SLE => sx <= sy,
                            _ => return None,
                        }
                    }
                    _ => return None,
                })
            }
            Op::Select(c, x, y) => {
                if v(c) & 1 != 0 {
                    v(x)
                } else {
                    v(y)
                }
            }
            Op::Extract(V::Inst(j), k) if self.pairs.contains_key(j) => self.pairs[j][*k as usize],
            // (a ballot: this lane's bit)
            Op::Extract(V::Inst(j), k) if m.dx_code(*j) == Some(116) => {
                if *k == 0 {
                    self.vals[*j as usize] & 1
                } else {
                    0
                }
            }
            Op::Extract(from, k) => self.made_up(mix(v(from), u64::from(*k) + 1), ty),
            Op::Call(func, args) => return self.call(i, ty, *func, args),
            Op::Phi(_) => unreachable!("a join among the instructions of a block"),
            Op::Gep(_, p, of) => of.iter().fold(mix(v(p), 0x6E9), |h, x| mix(h, v(x))),
            Op::Load(p) => self.loaded(v(p), ty),
            Op::Store(p, x) => {
                let (p, x) = (v(p), v(x));
                self.put("store", p, x);
                0
            }
            Op::AtomicRmw(op, p, x) => {
                let bits = m.int_bits(ty)?;
                let (p, x) = (v(p), v(x));
                let old = self.loaded(p, ty);
                let new = match op {
                    Rmw::Xchg => x,
                    Rmw::Add => old.wrapping_add(x) & low(bits),
                    Rmw::Sub => old.wrapping_sub(x) & low(bits),
                    Rmw::And => old & x,
                    Rmw::Or => old | x,
                    Rmw::Xor => old ^ x,
                    Rmw::Max if wide(bits, old) > wide(bits, x) => old,
                    Rmw::Min if wide(bits, old) < wide(bits, x) => old,
                    Rmw::Max | Rmw::Min => x,
                    Rmw::UMax => old.max(x),
                    Rmw::UMin => old.min(x),
                };
                self.put("atomic", p, new);
                old
            }
            Op::CmpXchg(p, c, x) => {
                let of = m.type_of(*x);
                let (p, c, x) = (v(p), v(c), v(x));
                let old = self.loaded(p, of);
                self.pairs.insert(i, [old, u64::from(old == c)]);
                self.put("exchange", p, if old == c { x } else { old });
                0
            }
        })
    }

    fn call(&mut self, i: u32, ty: Ty, func: u32, args: &[V]) -> Option<u64> {
        let m = self.m;
        let name = m.funcs[func as usize].name.as_str();
        let short = name.strip_prefix("dx.op.").unwrap_or(name);
        let code = m.dx_code(i).unwrap_or(-1);
        let a: Vec<u64> = args.iter().map(|&x| self.val(x)).collect();
        // (of halves, the floats' and then the nearest half)
        let halves = short.ends_with(".f16");
        let short = short.strip_suffix(".f16").or_else(|| short.strip_suffix(".f32")).unwrap_or(short);
        let x = |k: usize| if halves { half(a[k]) } else { float(a[k]) };
        let bits_of = |x: f32| if halves { half_bits(x) } else { bits_of(x) };
        Some(match (short, code) {
            ("unary", 6) => bits_of(x(1).abs()),
            ("unary", 7) => bits_of(if x(1).is_nan() || x(1) < 0.0 { 0.0 } else { x(1).min(1.0) }),
            ("unary", 12) => bits_of(x(1).cos()),
            ("unary", 13) => bits_of(x(1).sin()),
            ("unary", 21) => bits_of(x(1).exp2()),
            // (a zero of the sign it had, where a card may give either)
            ("unary", 22) => bits_of(if x(1) == 0.0 { x(1) } else { x(1) - x(1).floor() }),
            ("unary", 23) => bits_of(x(1).log2()),
            ("unary", 24) => bits_of(x(1).sqrt()),
            ("unary", 25) => bits_of(1.0 / x(1).sqrt()),
            ("unary", 26) => bits_of(x(1).round_ties_even()),
            ("unary", 27) => bits_of(x(1).floor()),
            ("unary", 28) => bits_of(x(1).ceil()),
            ("unary", 29) => bits_of(x(1).trunc()),
            // (a derivative: the lane beside holds half as much)
            ("unary", 83..=86) => bits_of(x(1) * 0.5),
            ("binary", 35 | 36) => {
                let (x, y) = (x(1), x(2));
                let first = if code == 35 { x >= y } else { x <= y };
                bits_of(if y.is_nan() || first { x } else { y })
            }
            ("binary.i32", 37) => wide(32, a[1]).max(wide(32, a[2])) as u64 & low(32),
            ("binary.i32", 38) => wide(32, a[1]).min(wide(32, a[2])) as u64 & low(32),
            ("binary.i32", 39) => a[1].max(a[2]),
            ("binary.i32", 40) => a[1].min(a[2]),
            // (a product too small as `Bin::Mul`'s above, with nothing added to it)
            ("tertiary", FMAD) => {
                let r = x(1).mul_add(x(2), x(3));
                bits_of(if x(1) != 0.0 && x(2) != 0.0 && r == 0.0 && x(3) == 0.0 { 0.0 } else { r })
            }
            ("dot2" | "dot3" | "dot4", _) => {
                let n = (a.len() - 1) / 2;
                bits_of((1..=n).map(|k| x(k) * x(k + n)).reduce(|s, p| s + p)?)
            }
            ("isSpecialFloat", 8) => u64::from(x(1).is_nan()),
            ("isSpecialFloat", 9) => u64::from(x(1).is_infinite()),
            ("isSpecialFloat", 10) => u64::from(x(1).is_finite()),
            ("isSpecialFloat", 11) => u64::from(x(1).is_normal()),
            // (a wave of this lane alone)
            (_, 110 | 115) => 1,
            (_, 111 | 121 | 136) => 0,
            (_, 112) => 32,
            (_, 113 | 114 | 116 | 135) => a[1] & 1,
            (_, 117..=120 | 122 | 123) => a[1],
            _ => {
                // (+0 and -0 are one place in a texture, one level, one depth to compare with)
                let one_zero = matches!(code, 60..=66 | 73 | 74 | 81);
                let told = args.iter().zip(&a).map(|(&v, &x)| {
                    let a_float = m.types[m.type_of(v).0 as usize] == TypeDef::Float;
                    if one_zero && a_float && x == 0x8000_0000 { 0 } else { x }
                });
                let mut h = told.fold(mix(self.seed, named(name)), mix);
                let writes = self.ran.did.len() as u64;
                match self.fx[func as usize] {
                    Effect::Pure | Effect::Lanes => {}
                    Effect::Reads => h = mix(h, writes),
                    Effect::Writes => {
                        h = mix(h, writes);
                        self.ran.did.push((name.to_owned(), a.clone()));
                    }
                }
                self.made_up(h, ty)
            }
        })
    }
}

/// One lane of `m` on made-up inputs and memory. `None`: it does not end within `longest`
/// instructions, or it holds what the model does not know.
fn run(m: &Module, seed: u64, longest: usize) -> Option<Ran> {
    let mut lane = Lane {
        m,
        fx: m.effects(),
        seed,
        wild: !seed.is_multiple_of(3),
        vals: vec![0; m.insts.len()],
        pairs: HashMap::new(),
        memory: HashMap::new(),
        ran: Ran::default(),
    };
    let (mut at, mut from, mut steps) = (0, usize::MAX, 0);
    loop {
        let blk = &m.blocks[at];
        lane.ran.went.push(at);
        steps += 1 + blk.phis.len() + blk.body.len();
        if steps > longest {
            return None;
        }
        let mut joined = Vec::with_capacity(blk.phis.len());
        for &p in &blk.phis {
            let Op::Phi(inc) = &m.insts[p as usize].op else { panic!("%{p} is no join") };
            let v = inc.iter().find(|x| x.1 == from).expect("a value for the edge taken").0;
            joined.push(lane.val(v));
        }
        for (&p, x) in blk.phis.iter().zip(joined) {
            lane.vals[p as usize] = x;
        }
        for &i in &blk.body {
            let x = lane.inst(i)?;
            lane.vals[i as usize] = x;
        }
        from = at;
        at = match blk.term.expect("a block ends") {
            Term::Ret => return Some(lane.ran),
            Term::Br(t) => t,
            Term::CondBr(c, yes, no) => {
                if lane.val(c) & 1 != 0 {
                    yes
                } else {
                    no
                }
            }
        };
    }
}

/// Runs `was` and `new`, which the pass made of it, on the same made-up inputs: how many of the
/// runs ended, and how many of those went through a copy. `Err`: they did not write the same.
fn same_runs(was: &Module, new: &Module, seeds: RangeInclusive<u64>) -> Result<(u32, u32), String> {
    let (mut ran, mut again) = (0, 0);
    for seed in seeds {
        let Some(want) = run(was, seed, LONGEST) else { continue };
        let Some(got) = run(new, seed, 8 * LONGEST) else { return Err(format!("run {seed}: rewritten, it does not end")) };
        if want.did != got.did {
            let k = want.did.iter().zip(&got.did).take_while(|(a, b)| a == b).count();
            return Err(format!("run {seed}: write {k} is {:x?}, and was {:x?}", got.did.get(k), want.did.get(k)));
        }
        ran += 1;
        // (what the pass adds: for each stretch its copy, then where the ways meet)
        let first = was.blocks.len();
        again += u32::from(got.went.iter().any(|&b| b >= first && (b - first).is_multiple_of(2)));
    }
    Ok((ran, again))
}

/// `m` rewritten, checked, and run against itself; and so with a zero for its multiply-adds, which
/// leaves its products no more to do.
fn rewritten(m: &Module, limits: Limits) -> (Module, Once) {
    m.well_formed().expect("the program as it is written here");
    let (with, zero) = with_a_zero(m);
    let [plain, mad] = [(m, None), (&with, Some(zero))].map(|(m, zero)| {
        let mut new = m.clone();
        let done = new.zero_rule_once(limits, zero).expect("a program the pass can write");
        new.well_formed().expect("the program rewritten");
        assert!(!new.write().is_empty());
        let (ran, _) = same_runs(m, &new, 1..=300).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ran, 300);
        (new, done)
    });
    let products = |done: &Once| done.plain + done.asked + done.left;
    assert!(products(&mad.1) == products(&plain.1) && mad.1.asked >= plain.1.asked, "{:?}, {:?}", mad.1, plain.1);
    plain
}

/// `m` with a +0 ahead of everything else that nothing takes for one, and that zero.
fn with_a_zero(m: &Module) -> (Module, V) {
    let mut m = m.clone();
    let before = m.body_len(0);
    let (f32t, bits, none) = (m.float(), m.i32(6), m.i32(1));
    let bits = m.bin(0, Bin::And, bits, none);
    let zero = m.cast(0, Cast::Bitcast, bits, f32t);
    m.raise_to_top(0, before);
    (m, zero)
}

// ---- programs ----

/// A module and the functions its programs call.
struct Kit {
    m: Module,
    f32t: Ty,
    i32t: Ty,
    f_unary: V,
    f_binary: V,
    f_fmad: V,
    f_special: V,
    f_input: V,
    f_store: V,
    f_buffer: V,
    f_texture: V,
    /// A view, made in the entry block (0).
    view: V,
}

impl Kit {
    fn new() -> Self {
        fn declare(m: &mut Module, name: &str, attr: Attr, ret: Ty, of: &[Ty]) -> V {
            let i = m.int(32);
            let ty = m.func_ty(ret, [&[i][..], of].concat());
            m.ptr(ty);
            m.function(name, ty, Some(attr), false)
        }
        let mut m = Module::default();
        let (void, f, i, i8t, i1t) = (m.void(), m.float(), m.int(32), m.int(8), m.int(1));
        let main = m.func_ty(void, vec![]);
        m.ptr(main);
        m.function("main", main, None, true);
        let bytes = m.ptr(i8t);
        let h = m.named_struct("dx.types.Handle", vec![bytes]);
        let four = m.named_struct("dx.types.ResRet.f32", vec![f, f, f, f, i]);
        let f_unary = declare(&mut m, "dx.op.unary.f32", Attr::ReadNone, f, &[f]);
        let f_binary = declare(&mut m, "dx.op.binary.f32", Attr::ReadNone, f, &[f, f]);
        let f_fmad = declare(&mut m, "dx.op.tertiary.f32", Attr::ReadNone, f, &[f, f, f]);
        let f_special = declare(&mut m, "dx.op.isSpecialFloat.f32", Attr::ReadNone, i1t, &[f]);
        let f_input = declare(&mut m, "dx.op.loadInput.f32", Attr::ReadNone, f, &[i, i, i8t, i]);
        let f_store = declare(&mut m, "dx.op.rawBufferStore.i32", Attr::NoUnwind, void, &[h, i, i, i, i, i, i, i8t, i]);
        let f_buffer = declare(&mut m, "dx.op.rawBufferLoad.f32", Attr::ReadOnly, four, &[h, i, i, i8t, i]);
        let f_texture = declare(&mut m, "dx.op.sampleLevel.f32", Attr::ReadOnly, four, &[h, h, f, f, f, f, i, i, i, f]);
        let f_heap = declare(&mut m, "dx.op.createHandleFromHeap", Attr::ReadNone, h, &[i, i1t, i1t]);
        let at = m.new_block();
        let (code, zero, no) = (m.i32(218), m.i32(0), m.bool(false));
        let view = m.call(at, f_heap, vec![code, zero, no, no]);
        Self { m, f32t: f, i32t: i, f_unary, f_binary, f_fmad, f_special, f_input, f_store, f_buffer, f_texture, view }
    }

    fn num(&mut self, x: f32) -> V {
        self.m.f32(x.to_bits())
    }

    /// Input `k`.
    fn read(&mut self, at: usize, k: u32) -> V {
        let (code, zero, k, column, vertex) =
            (self.m.i32(4), self.m.i32(0), self.m.i32(k), self.m.i8(0), self.m.undef(self.i32t));
        self.m.call(at, self.f_input, vec![code, zero, k, column, vertex])
    }

    /// `a * b` under the rule as the lowering writes it, with the factors of `asks` asked.
    fn ruled(&mut self, at: usize, a: V, b: V, asks: [bool; 2]) -> V {
        let zero = self.m.f32(0);
        let product = self.m.bin(at, Bin::Mul, a, b);
        let mut is_zero = None;
        for (x, asked) in [(a, asks[0]), (b, asks[1])] {
            if asked {
                let one = self.m.cmp(at, pred::OEQ, x, zero);
                is_zero = Some(match is_zero {
                    Some(other) => self.m.bin(at, Bin::Or, other, one),
                    None => one,
                });
            }
        }
        self.m.select(at, is_zero.expect("a factor asked"), zero, product)
    }

    fn mul(&mut self, at: usize, a: V, b: V) -> V {
        self.ruled(at, a, b, [true, true])
    }

    fn add(&mut self, at: usize, a: V, b: V) -> V {
        self.m.bin(at, Bin::Add, a, b)
    }

    fn unary(&mut self, at: usize, code: i64, x: V) -> V {
        let code = self.m.i32(code as u32);
        self.m.call(at, self.f_unary, vec![code, x])
    }

    fn binary(&mut self, at: usize, code: u32, x: V, y: V) -> V {
        let code = self.m.i32(code);
        self.m.call(at, self.f_binary, vec![code, x, y])
    }

    fn fmad(&mut self, at: usize, x: V, y: V, z: V) -> V {
        let code = self.m.i32(FMAD as u32);
        self.m.call(at, self.f_fmad, vec![code, x, y, z])
    }

    fn is_nan(&mut self, at: usize, x: V) -> V {
        let code = self.m.i32(8);
        self.m.call(at, self.f_special, vec![code, x])
    }

    /// Writes the bits of `x` to dword `k`.
    fn store(&mut self, at: usize, k: u32, x: V) {
        let x = self.m.cast(at, Cast::Bitcast, x, self.i32t);
        let (code, place, none, mask, align) =
            (self.m.i32(140), self.m.i32(4 * k), self.m.undef(self.i32t), self.m.i8(1), self.m.i32(4));
        self.m.call(at, self.f_store, vec![code, self.view, place, none, x, none, none, none, mask, align]);
    }

    /// Number `part` of the texture at (`x`, `y`), read at level 0.
    fn texture(&mut self, at: usize, x: V, y: V, part: u32) -> V {
        let (code, none, level) = (self.m.i32(62), self.m.undef(self.f32t), self.m.f32(0));
        let offset = self.m.undef(self.i32t);
        let all = self.m.call(
            at,
            self.f_texture,
            vec![code, self.view, self.view, x, y, none, none, offset, offset, offset, level],
        );
        self.m.extract(at, all, part)
    }

    /// Number `part` of the buffer at byte `place`.
    fn buffer(&mut self, at: usize, place: V, part: u32) -> V {
        let (code, none, mask, align) = (self.m.i32(139), self.m.undef(self.i32t), self.m.i8(15), self.m.i32(4));
        let all = self.m.call(at, self.f_buffer, vec![code, self.view, place, none, mask, align]);
        self.m.extract(at, all, part)
    }

    /// `n` products of inputs of their own, the first `first`, added up.
    fn sum(&mut self, at: usize, first: u32, n: u32) -> V {
        let mut sum = None;
        for k in 0..n {
            let (a, b) = (self.read(at, first + 2 * k), self.read(at, first + 2 * k + 1));
            let product = self.mul(at, a, b);
            sum = Some(match sum {
                Some(s) => self.add(at, s, product),
                None => product,
            });
        }
        sum.expect("products to add")
    }

    fn ends(mut self, at: usize) -> Module {
        self.m.terminate(at, Term::Ret);
        self.m
    }
}

/// The instructions of block `b` that are as `is` says.
fn count(m: &Module, b: usize, is: impl Fn(&Op) -> bool) -> usize {
    m.blocks[b].body.iter().filter(|&&i| is(&m.insts[i as usize].op)).count()
}

/// The tests of factors, and the questions, in block `b`.
fn asks(m: &Module, b: usize) -> (usize, usize) {
    (count(m, b, |op| matches!(op, Op::Cmp(pred::OEQ, ..))), count(m, b, |op| matches!(op, Op::Cmp(pred::UNO, ..))))
}

fn calls(m: &Module, b: usize, code: i64) -> usize {
    m.blocks[b].body.iter().filter(|&&i| m.dx_code(i) == Some(code)).count()
}

#[test]
fn a_sum_of_products_asks_once() {
    let mut k = Kit::new();
    let sum = k.sum(0, 0, 8);
    k.store(0, 0, sum);
    let was = k.ends(0);
    assert_eq!(asks(&was, 0), (16, 0));
    let (m, done) = rewritten(&was, Limits::default());
    // (the last product alone is +0 for the sum's sign: the others are added to a number that
    // then is never -0, or to one that is)
    assert_eq!((done.asked, done.stretches, done.signed, done.plain, done.left), (8, 1, 1, 0, 0));
    assert_eq!(m.blocks.len(), 3);
    assert_eq!([asks(&m, 0), asks(&m, 1), asks(&m, 2)], [(0, 1), (16, 0), (0, 0)]);
    assert_eq!(m.blocks[2].phis.len(), 1, "of the stretch, only the sum is read behind it");
}

#[test]
fn a_finite_factor_leaves_nothing_to_ask() {
    let mut k = Kit::new();
    let two = k.num(2.0);
    let (a, b, c) = (k.read(0, 0), k.read(0, 1), k.read(0, 2));
    let told = k.ruled(0, a, two, [true, false]);
    let compared = k.ruled(0, b, two, [true, false]);
    let square = k.mul(0, c, c);
    let less = k.m.cmp(0, pred::OLT, compared, a);
    let either = k.m.select(0, less, a, b);
    for (n, x) in [told, either, square].into_iter().enumerate() {
        k.store(0, n as u32, x);
    }
    let (m, done) = rewritten(&k.ends(0), Limits::default());
    assert_eq!((done.plain, done.signed, done.stretches, done.left), (3, 1, 0, 0));
    assert_eq!((m.blocks.len(), asks(&m, 0)), (1, (0, 0)));
}

#[test]
fn a_write_of_a_product_ends_the_stretch() {
    let mut k = Kit::new();
    let first = k.sum(0, 0, 6);
    k.store(0, 0, first);
    let second = k.sum(0, 12, 6);
    let both = k.mul(0, first, second);
    k.store(0, 1, both);
    let (m, done) = rewritten(&k.ends(0), Limits::default());
    assert_eq!((done.asked, done.stretches, done.left), (13, 2, 0));
    assert_eq!(m.blocks.len(), 5);
    assert_eq!((calls(&m, 0, 140), calls(&m, 2, 140), calls(&m, 4, 140)), (0, 1, 1));
}

#[test]
fn a_write_behind_a_read_of_the_stretch_ends_it() {
    let mut k = Kit::new();
    let (x, other) = (k.sum(0, 0, 6), k.read(0, 40));
    let read = k.texture(0, x, other, 0);
    k.store(0, 0, other);
    k.store(0, 1, read);
    let (m, done) = rewritten(&k.ends(0), Limits::default());
    assert_eq!((done.stretches, done.asked), (1, 6));
    // (the copy reads the texture again, and the write waits for it)
    assert_eq!((calls(&m, 0, 62), calls(&m, 1, 62), calls(&m, 2, 62)), (1, 1, 0));
    assert_eq!((calls(&m, 0, 140), calls(&m, 2, 140)), (0, 2));
}

#[test]
fn the_limits_hold() {
    let mut k = Kit::new();
    let sum = k.sum(0, 0, 12);
    k.store(0, 0, sum);
    let was = k.ends(0);
    let (m, done) = rewritten(&was, Limits { products: 6, ..Limits::default() });
    assert_eq!((done.asked, done.stretches, m.blocks.len()), (12, 2, 5));
    // (no factor may be kept alive for a copy: a stretch is full at its second product)
    let (m, done) = rewritten(&was, Limits { live: 0, ..Limits::default() });
    assert_eq!((done.asked, done.stretches, done.left), (0, 0, 12));
    assert_eq!(m.write(), was.write(), "nothing done, nothing changed");
    let (m, done) = rewritten(&was, Limits { products: 0, ..Limits::default() });
    assert_eq!((done.asked, done.stretches, done.left), (0, 0, 12));
    assert_eq!(m.write(), was.write(), "no questions asked for, none asked");
}

#[test]
fn a_program_without_the_rule_stays_as_it_is() {
    let mut k = Kit::new();
    let (a, b) = (k.read(0, 0), k.read(0, 1));
    let product = k.m.bin(0, Bin::Mul, a, b);
    k.store(0, 0, product);
    let was = k.ends(0);
    let (m, done) = rewritten(&was, Limits::default());
    assert_eq!(done, Once::default());
    assert_eq!(m.write(), was.write());
}

/// The zero asked of the product and not of its two factors ([`Limits::after`]), with no
/// question: one compare a product, and the rule's result but for a NaN the console carries on.
#[test]
fn the_zero_is_asked_of_the_product() {
    let mut k = Kit::new();
    let (a, b, size) = (k.read(0, 0), k.read(0, 1), k.read(0, 2));
    let both = k.mul(0, a, b);
    k.store(0, 0, both);
    let (size, least) = (k.unary(0, FABS, size), k.num(0.25));
    let never_zero = k.binary(0, 35, size, least);
    let one = k.ruled(0, a, never_zero, [true, false]);
    k.store(0, 1, one);
    let was = k.ends(0);
    let mut new = was.clone();
    let done = new.zero_rule_once(Limits { products: 0, after: true, ..Limits::default() }, None).expect("written");
    new.well_formed().expect("the program rewritten");
    assert_eq!((done.after, done.left, done.stretches, new.blocks.len()), (1, 2, 0, 1));
    assert_eq!((asks(&was, 0).0, asks(&new, 0).0), (3, 1), "the product with one factor asked keeps its test");
    assert_eq!(count(&new, 0, |op| matches!(op, Op::Cmp(pred::ONE, ..))), 1);
    let (mut same, mut carried) = (0, 0);
    for seed in 1..=4000 {
        let (want, got) = (run(&was, seed, LONGEST).unwrap(), run(&new, seed, LONGEST).unwrap());
        assert_eq!(want.did[1], got.did[1]);
        let written = |ran: &Ran| ran.did[0].1[4];
        match (written(&want), written(&got)) {
            (x, y) if x == y => same += 1,
            (0x7FC0_0000, 0) => carried += 1,
            (x, y) => panic!("run {seed}: {y:#x}, and the rule gives {x:#x}"),
        }
    }
    assert!(same > 3000 && carried > 10, "{same} the same, {carried} NaNs not carried on");
}

/// With [`Limits::after`], a stretch's copy and the products of no stretch have the same form.
#[test]
fn a_copy_asks_the_zero_of_its_products() {
    let after = Limits { after: true, ..Limits::default() };
    let mut k = Kit::new();
    let sum = k.sum(0, 0, 12);
    k.store(0, 0, sum);
    let rest = k.sum(0, 24, 2);
    k.store(0, 1, rest);
    let was = k.ends(0);
    let mut new = was.clone();
    let done = new.zero_rule_once(after, None).expect("written");
    assert_eq!((done.asked, done.stretches, done.left, done.after), (12, 1, 2, 2));
    let products = |b: usize| count(&new, b, |op| matches!(op, Op::Cmp(pred::ONE, ..)));
    assert_eq!([products(0), products(1), products(2)], [0, 12, 2]);
    assert_eq!([asks(&new, 0), asks(&new, 1), asks(&new, 2)], [(0, 1), (0, 0), (0, 0)]);
    same_as_asked_one_by_one(&was, after);
}

/// `m` rewritten with `limits`, which ask the zero of the product, against the same with no
/// questions.
fn same_as_asked_one_by_one(m: &Module, limits: Limits) -> (Once, u32, u32) {
    let (mut plain, mut new) = (m.clone(), m.clone());
    plain.zero_rule_once(Limits { products: 0, ..limits }, None).expect("written with no questions");
    let done = new.zero_rule_once(limits, None).expect("written");
    new.well_formed().expect("the program rewritten");
    let mut again = 0;
    let mut ran = 0;
    for seed in 1..=9 {
        let Some(want) = run(&plain, seed, LONGEST) else { continue };
        let got = run(&new, seed, 8 * LONGEST).expect("rewritten, it ends");
        assert_eq!(want.did, got.did, "run {seed}");
        ran += 1;
        let first = m.blocks.len();
        again += u32::from(got.went.iter().any(|&b| b >= first && (b - first).is_multiple_of(2)));
    }
    (done, ran, again)
}

/// Four products that each go their own way, with their signs asked for, cost more to ask about
/// together than one by one.
#[test]
fn a_question_that_costs_more_than_it_saves_is_not_asked() {
    let mut k = Kit::new();
    let inputs: Vec<V> = (0..8).map(|n| k.read(0, n)).collect();
    let products: Vec<V> = inputs.chunks(2).map(|x| k.mul(0, x[0], x[1])).collect();
    for (n, &x) in products.iter().enumerate() {
        k.store(0, n as u32, x);
    }
    let was = k.ends(0);
    let (m, done) = rewritten(&was, Limits::default());
    assert_eq!((done.asked, done.left), (0, 4));
    assert_eq!(m.write(), was.write());
}

#[test]
fn reads_behind_a_question_go_ahead_of_it_but_not_of_a_write() {
    let program = |written: bool| {
        let mut k = Kit::new();
        let sum = k.sum(0, 0, 6);
        // (a derivative reads the lanes beside this one: the stretch ends)
        let slope = k.unary(0, 83, sum);
        let (x, y) = (k.read(0, 20), k.read(0, 21));
        if written {
            k.store(0, 1, x);
        }
        let read = k.texture(0, x, y, 0);
        let all = k.add(0, slope, read);
        k.store(0, 0, all);
        k.ends(0)
    };
    let (m, done) = rewritten(&program(false), Limits::default());
    assert_eq!((done.stretches, done.ahead), (1, 1));
    assert_eq!((calls(&m, 0, 62), calls(&m, 1, 62), calls(&m, 2, 62)), (1, 0, 0));
    assert_eq!((calls(&m, 0, 83), calls(&m, 2, 83)), (0, 1));
    let (m, done) = rewritten(&program(false), Limits { reads: 0, ..Limits::default() });
    assert_eq!((done.ahead, calls(&m, 2, 62)), (0, 1));
    let (m, done) = rewritten(&program(true), Limits::default());
    assert_eq!((done.stretches, done.ahead), (1, 0));
    assert_eq!((calls(&m, 0, 62), calls(&m, 2, 62)), (0, 1));
}

/// A zero whose sign is asked for by a division above it, the next time round the loop, behind
/// the question of the stretch the divisor is computed in.
#[test]
fn the_sign_of_a_zero_goes_round_a_loop() {
    let mut k = Kit::new();
    let (f32t, i32t) = (k.f32t, k.i32t);
    let (start, scale) = (k.read(0, 30), k.read(0, 31));
    let (body, exit) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(0, Term::Br(body));
    let (n, held) = (k.m.phi(body, i32t), k.m.phi(body, f32t));
    let divisor = k.mul(body, held, scale);
    let more = k.sum(body, 0, 6);
    let sum = k.add(body, divisor, more);
    let slope = k.unary(body, 83, sum);
    let one = k.num(1.0);
    let inverse = k.m.bin(body, Bin::SDiv, one, divisor);
    let next = k.sum(body, 12, 1);
    let others = k.sum(body, 14, 6);
    k.store(body, 0, inverse);
    k.store(body, 1, others);
    k.store(body, 2, slope);
    let (zero, step, turns) = (k.m.i32(0), k.m.i32(1), k.m.i32(3));
    let after = k.m.bin(body, Bin::Add, n, step);
    let again = k.m.cmp(body, pred::IULT, after, turns);
    k.m.terminate(body, Term::CondBr(again, body, exit));
    k.m.set_phi(n, vec![(zero, 0), (after, body)]);
    k.m.set_phi(held, vec![(start, 0), (next, body)]);
    let (_, done) = rewritten(&k.ends(exit), Limits::default());
    assert_eq!((done.stretches, done.left), (2, 0));
}

/// Writes made-up programs: straight code, branches that join and loops, full of products under
/// the rule.
struct Maker {
    k: Kit,
    r: u64,
    /// The floats that may be read where the program is, the newest last. The first two are
    /// inputs.
    floats: Vec<V>,
}

impl Maker {
    fn draw(&mut self, n: u64) -> u64 {
        self.r = mix(self.r, 0x5EED);
        (self.r >> 16) % n
    }

    /// A float to read, more often than not one of the last.
    fn any(&mut self) -> V {
        let n = self.floats.len() as u64;
        let back = self.draw(n).min(self.draw(n)).min(self.draw(n));
        self.floats[(n - 1 - back) as usize]
    }

    fn one(&mut self, at: usize) {
        let (a, b, c) = (self.any(), self.any(), self.any());
        let (kind, pick) = (self.draw(42), self.draw(4) as usize);
        let k = &mut self.k;
        let made = match kind {
            0..=11 => k.mul(at, a, b),
            // (a factor goes unasked where it cannot be 0; this one may be an infinity)
            12 | 13 => {
                let (size, least) = (k.unary(at, FABS, b), k.num(0.25));
                let by = k.binary(at, 35, size, least);
                k.ruled(at, a, by, [true, false])
            }
            14 => {
                let by = k.num([0.5, -2.0, 3.0, -1.0][pick]);
                k.ruled(at, a, by, [true, false])
            }
            15 => k.mul(at, a, a),
            16..=22 => k.add(at, a, b),
            23 => k.m.bin(at, Bin::Sub, a, b),
            24 => {
                let zero = k.num(-0.0);
                k.m.bin(at, Bin::Sub, zero, a)
            }
            25 => k.m.bin(at, Bin::SDiv, a, b),
            26 => k.unary(at, [FABS, SQRT, RSQRT, 7][pick], a),
            27 => k.unary(at, [22, 26, 27, 83][pick], a),
            28 => k.binary(at, 35 + pick as u32 % 2, a, b),
            29 | 30 => k.fmad(at, a, b, c),
            31 => {
                let less = k.m.cmp(at, pred::OLT, a, b);
                k.m.select(at, less, c, a)
            }
            32 => {
                let bad = k.is_nan(at, a);
                k.m.select(at, bad, b, a)
            }
            // (the sign turned as a whole number's top bit)
            33 => {
                let (i32t, f32t, top) = (k.i32t, k.f32t, k.m.i32(0x8000_0000));
                let bits = k.m.cast(at, Cast::Bitcast, a, i32t);
                let bits = k.m.bin(at, Bin::Xor, bits, top);
                k.m.cast(at, Cast::Bitcast, bits, f32t)
            }
            34 | 35 => k.texture(at, a, b, pick as u32),
            36 => {
                let place = k.m.cast(at, Cast::FpToUi, a, k.i32t);
                k.buffer(at, place, pick as u32)
            }
            37 => {
                let place = k.m.i32(16 * pick as u32);
                k.buffer(at, place, pick as u32)
            }
            38 => k.texture(at, self.floats[0], self.floats[1], pick as u32),
            // (as a half and back, alone or in a sum of halves)
            39 | 40 => {
                let (half, f32t) = (k.m.half(), k.f32t);
                let [x, y] = [a, b].map(|x| k.m.cast(at, Cast::FpTrunc, x, half));
                let x = if pick == 0 { k.m.bin(at, Bin::Add, x, y) } else { x };
                k.m.cast(at, Cast::FpExt, x, f32t)
            }
            _ => return k.store(at, pick as u32, a),
        };
        self.floats.push(made);
    }

    /// Code from the end of block `at` on: the block it ends in.
    fn code(&mut self, mut at: usize, depth: u32) -> usize {
        for _ in 0..1 + self.draw(3) {
            for _ in 0..6 + self.draw(40) {
                self.one(at);
            }
            if depth > 0 {
                at = match self.draw(4) {
                    0 | 1 => self.branch(at, depth - 1),
                    2 => self.rounds(at, depth - 1),
                    _ => at,
                };
            }
        }
        at
    }

    fn branch(&mut self, at: usize, depth: u32) -> usize {
        let (a, b, two_sides) = (self.any(), self.any(), self.draw(2) == 0);
        let m = &mut self.k.m;
        let c = m.cmp(at, pred::OLT, a, b);
        let (yes, join) = (m.new_block(), m.new_block());
        let no = if two_sides { m.new_block() } else { join };
        m.terminate(at, Term::CondBr(c, yes, no));
        let here = self.floats.len();
        let mut ways = Vec::new();
        for side in [Some(yes), two_sides.then_some(no)] {
            // (one side only: the join is reached from `at` itself)
            let end = side.map_or(at, |b| self.code(b, depth));
            ways.push((end, [self.any(), self.any(), self.any()]));
            if side.is_some() {
                self.k.m.terminate(end, Term::Br(join));
            }
            self.floats.truncate(here);
        }
        for n in 0..3 {
            let p = self.k.m.phi(join, self.k.f32t);
            self.k.m.set_phi(p, ways.iter().map(|(end, of)| (of[n], *end)).collect());
            self.floats.push(p);
        }
        join
    }

    /// A loop of two to four rounds that comes back to its first block.
    fn rounds(&mut self, at: usize, depth: u32) -> usize {
        let (first, turns) = ([self.any(), self.any()], 2 + self.draw(3) as u32);
        let (f32t, i32t) = (self.k.f32t, self.k.i32t);
        let m = &mut self.k.m;
        let (head, exit) = (m.new_block(), m.new_block());
        m.terminate(at, Term::Br(head));
        let (n, held) = (m.phi(head, i32t), [m.phi(head, f32t), m.phi(head, f32t)]);
        let here = self.floats.len();
        self.floats.extend(held);
        let end = self.code(head, depth);
        let next = [self.any(), self.any()];
        let m = &mut self.k.m;
        let (zero, step, turns) = (m.i32(0), m.i32(1), m.i32(turns));
        let after = m.bin(end, Bin::Add, n, step);
        let again = m.cmp(end, pred::IULT, after, turns);
        m.terminate(end, Term::CondBr(again, head, exit));
        m.set_phi(n, vec![(zero, at), (after, end)]);
        for (k, p) in held.into_iter().enumerate() {
            m.set_phi(p, vec![(first[k], at), (next[k], end)]);
        }
        self.floats.truncate(here);
        self.floats.extend(next);
        exit
    }
}

fn made_up(seed: u64) -> Module {
    let mut k = Kit::new();
    let mut floats: Vec<V> = (0..8).map(|n| k.read(0, n)).collect();
    floats.extend([0.5, -3.0, 1.0].map(|x| k.num(x)));
    let mut maker = Maker { k, r: mix(seed, 0x00FA_7E1A), floats };
    let end = maker.code(0, 2);
    for n in 0..4 {
        let x = maker.any();
        maker.k.store(end, 8 + n, x);
    }
    maker.k.ends(end)
}

fn add_up(all: &mut Once, done: &Once) {
    for (sum, n) in [
        (&mut all.plain, done.plain),
        (&mut all.asked, done.asked),
        (&mut all.signed, done.signed),
        (&mut all.stretches, done.stretches),
        (&mut all.values, done.values),
        (&mut all.again, done.again),
        (&mut all.ahead, done.ahead),
        (&mut all.left, done.left),
        (&mut all.after, done.after),
    ] {
        *sum += n;
    }
}

#[test]
fn made_up_programs_do_the_same() {
    let usual = Limits::default();
    let few = Limits { live: 3, products: 6, reads: 2, ..usual };
    let many = Limits { live: 64, products: 64, reads: 64, ..usual };
    let (wary, fused) = (Limits { wary: true, ..many }, Limits { fused: true, ..many });
    let (mut all, mut ran, mut again) = (Once::default(), 0, 0);
    let (mut after, mut after_ran, mut after_again) = (Once::default(), 0, 0);
    for seed in 1..=240 {
        let m = made_up(seed);
        m.well_formed().unwrap_or_else(|e| panic!("program {seed} as made: {e}"));
        let (with, zero) = with_a_zero(&m);
        let (alone, with) = ((&m, None), (&with, Some(zero)));
        let forms = [(usual, alone), (few, alone), (many, alone), (many, with), (wary, with), (fused, with)];
        for (limits, (m, zero)) in forms {
            let who = || format!("program {seed}, {limits:?}, a zero: {}", zero.is_some());
            // (the programs are small: with limits of its own, a stretch is asked about whatever
            // that costs)
            AT_ANY_COST.set(limits != usual);
            let mut new = m.clone();
            let done = new.zero_rule_once(limits, zero).unwrap_or_else(|e| panic!("{}: {e}", who()));
            new.well_formed().unwrap_or_else(|e| panic!("{}: {e}", who()));
            assert!(!new.write().is_empty());
            let (runs, copies) = same_runs(m, &new, 1..=9).unwrap_or_else(|e| panic!("{}: {e}", who()));
            (ran, again) = (ran + runs, again + copies);
            add_up(&mut all, &done);
        }
        let (done, runs, copies) = same_as_asked_one_by_one(&m, Limits { after: true, ..many });
        (after_ran, after_again) = (after_ran + runs, after_again + copies);
        add_up(&mut after, &done);
    }
    AT_ANY_COST.set(false);
    println!("{all:?}; {ran} runs, {again} of them through a copy");
    println!("the zero asked of the product: {after:?}; {after_ran} runs, {after_again} of them through a copy");
    assert!(after.stretches > 100 && after.after > 1000 && after_again > 100, "{after:?}, {after_again} through a copy");
    // (the test is worth nothing where the pass finds nothing to do)
    assert!(all.stretches > 300 && all.plain > 300 && all.signed > 100 && all.ahead > 50, "{all:?}");
    assert!(again > 300 && ran - again > 300, "{ran} runs, {again} through a copy");
}

/// The files of a folder, in order: with `LARP_TEST_ZERO_LIST` (a file of hashes, one a line),
/// those whose names begin with one of them.
fn listed(dir: &str) -> Vec<std::path::PathBuf> {
    let list: Option<Vec<String>> = std::env::var("LARP_TEST_ZERO_LIST").ok().map(|p| {
        let text = std::fs::read_to_string(p).expect("the list");
        text.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect()
    });
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.retain(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        p.is_file() && list.as_ref().is_none_or(|l| l.iter().any(|h| name.starts_with(h.as_str())))
    });
    files.sort();
    files
}

/// How many threads the tests over a folder take: `LARP_TEST_ZERO_THREADS`, 4 without it.
fn threads() -> usize {
    std::env::var("LARP_TEST_ZERO_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(4)
}

/// Waits while the file `LARP_TEST_PAUSE` names is there: this machine's card is being measured.
fn while_a_card_is_measured() {
    while std::env::var_os("LARP_TEST_PAUSE").is_some_and(|p| std::path::Path::new(&p).exists()) {
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

/// The programs of the folder `LARP_TEST_SHADERS` (containers as the title brings them), as a
/// host of 32-lane waves that is not AMD translates them: each is rewritten, run against itself
/// on made-up inputs (`LARP_TEST_ZERO_SEEDS`, 6), and translated with the switch on and off,
/// validated where `dxil.dll` is. `LARP_TEST_ZERO_WORDS`: the limits, as the switch takes them.
/// `LARP_TEST_ZERO_OUT=<folder>`: the containers made, both ways. `LARP_TEST_ZERO_ONLY=<text>`:
/// the files whose names hold it; `LARP_TEST_ZERO_LIST=<file>`: those named there, a hash a line.
/// `LARP_TEST_ZERO_THREADS`: 4. Says per program what was done.
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_SHADERS"]
fn the_zero_rule_of_a_folder() {
    use crate::emit::{TEST_ZERO_RULE_ONCE, ZeroRule, validator::Validator};
    let var = |name: &str| std::env::var(name).ok();
    let dir = var("LARP_TEST_SHADERS").expect("LARP_TEST_SHADERS: a folder of containers");
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    crate::emit::set_host_native_fp16(true);
    let only = var("LARP_TEST_ZERO_ONLY").unwrap_or_default();
    let out = var("LARP_TEST_ZERO_OUT");
    let seeds: u64 = var("LARP_TEST_ZERO_SEEDS").and_then(|v| v.parse().ok()).unwrap_or(6);
    let words = format!("todos {}", var("LARP_TEST_ZERO_WORDS").unwrap_or_default());
    let on: &'static ZeroRule = Box::leak(Box::new(ZeroRule::parse(Some(&words))));
    let off: &'static ZeroRule = Box::leak(Box::default());
    let mut files = listed(&dir);
    files.retain(|p| p.to_string_lossy().contains(&only));
    let translated = |bytes: &[u8], rule: &'static ZeroRule| {
        TEST_ZERO_RULE_ONCE.set(Some(rule));
        SEEN.set(Some(Vec::new()));
        let made = crate::emit::translate(bytes);
        TEST_ZERO_RULE_ONCE.set(None);
        (made, SEEN.take().unwrap_or_default())
    };

    #[derive(Default)]
    struct Sum {
        programs: u32,
        changed: u32,
        ran: u32,
        again: u32,
        not_run: u32,
        invalid: u32,
        done: Once,
        wrong: Vec<String>,
    }
    let sum = Mutex::new(Sum::default());
    let next = AtomicUsize::new(0);
    let work = || {
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        while let Some(path) = files.get(next.fetch_add(1, Relaxed)) {
            while_a_card_is_measured();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let Ok(bytes) = std::fs::read(path) else { continue };
            let (Ok(before), _) = translated(&bytes, off) else { continue };
            let (after, seen) = translated(&bytes, on);
            let mut wrong: Vec<String> = Vec::new();
            let (Ok(after), Some((m, limits, zero))) = (after, seen.into_iter().last()) else {
                sum.lock().unwrap().wrong.push(format!("{name}: not translated with the switch on"));
                continue;
            };
            let mut new = m.clone();
            let done = match new.zero_rule_once(limits, zero) {
                Ok(done) => done,
                Err(e) => {
                    sum.lock().unwrap().wrong.push(format!("{name}: {e}"));
                    continue;
                }
            };
            let (ran, again) = same_runs(&m, &new, 1..=seeds).unwrap_or_else(|e| {
                wrong.push(format!("{name}: {e}"));
                (0, 0)
            });
            let mut invalid = 0;
            if let Some(v) = validator.as_mut() {
                // (one the validator refuses as it is says nothing of the pass)
                if let (Ok(_), Err(e)) = (v.validate(&mut before.dxil.clone()), v.validate(&mut after.dxil.clone())) {
                    invalid = 1;
                    wrong.push(format!("{name}: NOT VALID: {e}"));
                }
            }
            if let Some(out) = &out {
                for (what, made) in [("off", &before), ("on", &after)] {
                    std::fs::write(format!("{out}/{name}.{what}.dxil"), &made.dxil).expect("the folder for the containers");
                }
            }
            println!(
                "{name}: {:?}: {done:?}; ran {ran} of {seeds}, {again} through a copy; {} blocks and {} bytes, were {} and {}",
                before.stage,
                new.blocks.len(),
                after.dxil.len(),
                m.blocks.len(),
                before.dxil.len()
            );
            let mut sum = sum.lock().unwrap();
            sum.programs += 1;
            sum.changed += u32::from(done.changed());
            sum.ran += ran;
            sum.again += again;
            sum.not_run += u32::from(ran == 0);
            sum.invalid += invalid;
            add_up(&mut sum.done, &done);
            sum.wrong.extend(wrong);
        }
    };
    std::thread::scope(|s| {
        for _ in 0..threads() {
            // (a translation goes deep into the program's structure)
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).expect("a thread");
        }
    });
    let sum = sum.into_inner().unwrap();
    println!(
        "{} programs, {} changed: {:?}; {} runs, {} through a copy, {} programs not run to the end; {} not valid; {} wrong",
        sum.programs,
        sum.changed,
        sum.done,
        sum.ran,
        sum.again,
        sum.not_run,
        sum.invalid,
        sum.wrong.len()
    );
    for w in &sum.wrong {
        println!("WRONG {w}");
    }
    assert!(sum.programs > 0, "no program in the folder");
    assert!(sum.wrong.is_empty(), "{} wrong", sum.wrong.len());
}

/// The pass's forms side by side over the title's programs, for a script to weigh: each container of
/// `LARP_TEST_SHADERS` ([`listed`]) is translated once, as for a host of 32-lane waves with halves of
/// its own that is not AMD, and what the pass is given there is rewritten in every form of
/// `LARP_TEST_ZERO_FORMS` (`name=words of the switch`, between `;`; `name=0`: as it was) into
/// `LARP_TEST_ZERO_OUT/<name>/<hash>.dxil`, its code alone. `LARP_TEST_ZERO_SEEDS` (6; 0: none is
/// run, only written): on how many made-up inputs each is run against the program as it was; one
/// that asks the zero of the product, against the same with no questions (a NaN carried on is a zero
/// in both).
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_SHADERS"]
fn the_zero_rules_forms_side_by_side() {
    use crate::emit::{ZeroRule, with_zero_rule_once};
    let var = |name: &str| std::env::var(name).ok();
    let dir = var("LARP_TEST_SHADERS").expect("LARP_TEST_SHADERS: a folder of containers");
    let out = var("LARP_TEST_ZERO_OUT").expect("LARP_TEST_ZERO_OUT: a folder");
    let seeds: u64 = var("LARP_TEST_ZERO_SEEDS").and_then(|v| v.parse().ok()).unwrap_or(6);
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    crate::emit::set_host_native_fp16(true);
    crate::emit::sites::trace_on_host(true);
    let forms: Vec<(String, Option<Limits>)> = var("LARP_TEST_ZERO_FORMS")
        .expect("LARP_TEST_ZERO_FORMS: name=words;...")
        .split(';')
        .filter_map(|form| form.trim().split_once('='))
        .map(|(name, words)| {
            std::fs::create_dir_all(format!("{out}/{name}")).expect("the folder of a form");
            (name.to_owned(), ZeroRule::parse(Some(words)).of(1))
        })
        .collect();
    assert!(!forms.is_empty(), "no form asked for");
    let files = listed(&dir);
    assert!(!files.is_empty(), "no program in the folder, or none of the list");
    let next = AtomicUsize::new(0);
    let lines = Mutex::new(Vec::new());
    let work = || {
        while let Some(path) = files.get(next.fetch_add(1, Relaxed)) {
            while_a_card_is_measured();
            let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let hash = name.split('.').next().unwrap_or(&name);
            let Ok(bytes) = std::fs::read(path) else { continue };
            let began = std::time::Instant::now();
            SEEN.set(Some(Vec::new()));
            let made = with_zero_rule_once("todos", || crate::emit::translate(&bytes));
            let seen = SEEN.take().unwrap_or_default().into_iter().last();
            let (Ok(_), Some((was, given, zero))) = (made, seen) else {
                lines.lock().unwrap().push(format!("{hash} WRONG: not translated"));
                continue;
            };
            let mut of_it = Vec::new();
            for (form, limits) in &forms {
                // (a program of vertices has its multiply-adds, whatever the words)
                let limits = limits.map(|l| Limits { fused: l.fused || given.fused, ..l });
                let written = |limits: Option<Limits>| {
                    let mut new = was.clone();
                    let done = limits.map_or(Ok(Once::default()), |l| new.zero_rule_once(l, zero))?;
                    new.optimise(opt::DEAD);
                    Ok::<_, Why>((new, done))
                };
                let (new, done) = match written(limits) {
                    Ok(both) => both,
                    Err(e) => {
                        of_it.push(format!("{hash} {form} WRONG: {e}"));
                        continue;
                    }
                };
                let alone = limits.filter(|l| l.after && seeds > 0).map(|l| written(Some(Limits { products: 0, ..l })));
                let against = match &alone {
                    Some(Ok((alone, _))) => alone,
                    _ => &was,
                };
                let same = same_runs(against, &new, 1..=seeds);
                let same = same.map_or_else(|e| format!("WRONG: {e}"), |(ran, again)| format!("ran {ran}, {again} through a copy"));
                let code = new.write();
                let head = [0, code.len() as u32 / 4 + 6, u32::from_le_bytes(*b"DXIL"), 0x106, 16, code.len() as u32];
                let file: Vec<u8> = head.iter().flat_map(|w| w.to_le_bytes()).chain(code).collect();
                std::fs::write(format!("{out}/{form}/{hash}.dxil"), &file).expect("the program");
                of_it.push(format!("{hash} {form} {} bytes {done:?}; {same}", file.len()));
            }
            of_it.push(format!("{hash} {} ms", began.elapsed().as_millis()));
            lines.lock().unwrap().extend(of_it);
        }
    };
    std::thread::scope(|s| {
        for _ in 0..threads() {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).expect("a thread");
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    std::fs::write(format!("{out}/formas.txt"), lines.join("\n")).expect("the lines");
    let wrong: Vec<&String> = lines.iter().filter(|l| l.contains("WRONG")).collect();
    let ran = lines.iter().filter(|l| l.contains("; ran ") && !l.contains("; ran 0,")).count();
    println!("{} files, {} lines, {ran} of them of forms that ran, {} wrong", files.len(), lines.len(), wrong.len());
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(seeds == 0 || ran > 0, "nothing was compared: no program ran to its end");
}
