//! Tests of the infinities stopped where they are made ([`super`]): programs written by hand for
//! what the pass must and must not do, made-up ones run as they are and rewritten on a model of one
//! lane (the model of `s28-zero`'s tests, with what is asked here), and (when asked for) the
//! title's own, run the same way and validated.
//!
//! What must hold of a rewritten program, whatever its inputs are where nothing is taken for
//! granted, and for any numbers in memory where that is: 0 times anything is 0, at every product
//! under the rule, each time it runs. And a run in which no source that is stopped gave an infinity
//! or a NaN writes what it wrote, to the bit, whatever else in it was one. Not among
//! `crate::sources()`: editing a test keeps the kept translations.

use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::super::Rmw;
use super::*;

thread_local! {
    /// The modules the pass was given on this thread, while this holds a list.
    pub(super) static SEEN: RefCell<Option<Vec<(Module, Limits)>>> = const { RefCell::new(None) };
}

// ---- the model ----

/// The instructions after which a run is given up: a loop on made-up numbers.
const LONGEST: usize = 60_000;

/// What memory holds in a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum World {
    /// Small numbers and zeros.
    Small,
    /// Numbers of every size up to 2^40, and zeros.
    Numbers,
    /// Infinities and NaNs too, and any bits in a register.
    Wild,
}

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

/// A float as the card gives it: one NaN; and +0 for a result too small for it, the one thing the
/// pass may change the sign of.
fn bits_of(x: f32) -> u64 {
    u64::from(if x.is_nan() {
        0x7FC0_0000
    } else if x.is_subnormal() {
        0
    } else {
        x.to_bits()
    })
}

/// What a run of one lane did.
#[derive(Debug, Default)]
struct Ran {
    /// Every write in order, with all it was given.
    did: Vec<(String, Vec<u64>)>,
    /// Whether a source that is stopped gave an infinity, a NaN or more than it does then.
    blew: bool,
    /// Whether a sum or a product of numbers passed the largest one.
    spilled: bool,
    /// Whether a product had a NaN for a factor and no zero for the other.
    carried: bool,
    /// Whether what is taken for granted has failed: nothing is asked of the run from there on.
    beside: bool,
    /// The first product under the rule with a zero for a factor that was none itself.
    broke: Option<String>,
}

struct Lane<'m> {
    m: &'m Module,
    fx: Vec<Effect>,
    seed: u64,
    world: World,
    /// The products under the rule, by the instruction that gives them, with their factors; and
    /// what is taken for granted of the run.
    rule: Option<(&'m HashMap<u32, Ruled>, Trust)>,
    /// The sources that are stopped in what the pass made of this program.
    stopped: &'m HashSet<u32>,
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
        let sign = if h >> 40 & 1 != 0 { -1.0 } else { 1.0 };
        bits_of(match h & 63 {
            0 if self.world == World::Wild => f32::INFINITY,
            1 if self.world == World::Wild => f32::NEG_INFINITY,
            2 if self.world == World::Wild => f32::NAN,
            3..=10 => 0.0,
            11..=14 => -0.0,
            // (of any size a memory of numbers has)
            15..=30 if self.world != World::Small => sign * (((h >> 8) % 157) as f32 - 117.0).exp2(),
            _ => sign * ((h >> 8) % 29 + 1) as f32 * 0.25,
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
                _ => {
                    let any = h >> 8 & low(32);
                    // (memory holds no infinity: not one of whole numbers either)
                    if self.world == World::Wild { any } else { any & !0x6000_0000 }
                }
            },
            TypeDef::Int(bits) => h >> 8 & low(*bits),
            TypeDef::Half => [0, 0x3C00, 0xBC00, 0x4000][(h & 3) as usize],
            TypeDef::Double => f64::from(float(self.made_up_float(h))).to_bits(),
            _ => h,
        }
    }

    /// Whether register `v` holds a float the pass follows bit for bit: one with its sign turned,
    /// taken off or another's.
    fn followed(&self, v: V, depth: u32) -> bool {
        let Some(depth) = depth.checked_sub(1) else { return false };
        let V::Inst(i) = v else { return matches!(self.constant_of(v), Some(0x7FFF_FFFF | 0x8000_0000)) };
        match &self.m.insts[i as usize].op {
            Op::Cast(Cast::Bitcast, _) => true,
            Op::Bin(Bin::And | Bin::Or | Bin::Xor, x, y) | Op::Select(_, x, y) => {
                self.followed(*x, depth) && self.followed(*y, depth)
            }
            _ => false,
        }
    }

    fn constant_of(&self, v: V) -> Option<u64> {
        self.m.int_k(v).map(|(_, x)| x)
    }

    fn loaded(&self, at: u64, ty: Ty) -> u64 {
        self.memory.get(&at).copied().unwrap_or_else(|| self.made_up(mix(self.seed, at), ty))
    }

    fn put(&mut self, what: &str, at: u64, x: u64) {
        // (what the program itself leaves in memory: past what is taken for granted of it?)
        let as_float = float(x);
        self.ran.beside |= !as_float.is_finite() || f64::from(as_float.abs()) > MEMORY;
        self.memory.insert(at, x);
        self.ran.did.push((what.to_owned(), vec![at, x]));
    }

    /// The float `x`, which a sum or a product of `of` gave.
    fn summed(&mut self, x: f32, of: &[f32]) -> u64 {
        if !x.is_finite() && of.iter().all(|x| x.is_finite()) {
            self.ran.spilled = true;
            self.ran.beside |= matches!(self.rule, Some((_, Trust::Sums)));
        }
        bits_of(x)
    }

    /// The float `x`, which source `i` gave; `most`: what one that is stopped does not pass.
    fn made(&mut self, i: u32, x: f32, most: u32) -> u64 {
        self.ran.blew |= self.stopped.contains(&i) && (x.is_nan() || x.abs() > f32::from_bits(most));
        bits_of(x)
    }

    /// What instruction `i` gives; `None`: the model does not know it.
    fn inst(&mut self, i: u32) -> Option<u64> {
        let x = self.inst_as_it_is(i)?;
        let ty = self.m.insts[i as usize].ty;
        if self.m.types[ty.0 as usize] != TypeDef::Float {
            return Some(x);
        }
        if let Some((ruled, trust)) = self.rule
            && let Some(p) = ruled.get(&i)
            && (!self.ran.beside || trust == Trust::Nothing)
            && self.ran.broke.is_none()
        {
            let (a, b) = (float(self.val(p.a)), float(self.val(p.b)));
            if (a == 0.0 || b == 0.0) && float(x) != 0.0 {
                self.ran.broke = Some(format!("%{i} is {} of {a} and {b}", float(x)));
            }
        }
        Some(x)
    }

    fn inst_as_it_is(&mut self, i: u32) -> Option<u64> {
        let m = self.m;
        let Inst { ty, op, .. } = &m.insts[i as usize];
        let ty = *ty;
        let def = &m.types[ty.0 as usize];
        let v = |x: &V| self.val(*x);
        Some(match op {
            Op::Bin(op, x, y) if *def == TypeDef::Float => {
                let (x, y) = (float(v(x)), float(v(y)));
                match op {
                    Bin::Add => self.summed(x + y, &[x, y]),
                    Bin::Sub => self.summed(x - y, &[x, y]),
                    // (too small)
                    Bin::Mul if x != 0.0 && y != 0.0 && x * y == 0.0 => 0,
                    Bin::Mul => {
                        self.ran.carried |= x != 0.0 && y != 0.0 && (x * y).is_nan();
                        self.summed(x * y, &[x, y])
                    }
                    Bin::SDiv => self.made(i, x / y, STOP),
                    _ => return None,
                }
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
                let of = *x;
                let x = v(x);
                match (op, from, def) {
                    // (a whole number's bits taken for a float: what is taken for granted of them)
                    (Cast::Bitcast, TypeDef::Int(32), TypeDef::Float) => {
                        let f = float(x);
                        if !f.is_finite() || f64::from(f.abs()) > MEMORY {
                            self.ran.beside |= !self.followed(of, 6);
                        }
                        x
                    }
                    (Cast::Bitcast, ..) => x,
                    (Cast::Trunc | Cast::ZExt, TypeDef::Int(_), TypeDef::Int(bits)) => x & low(*bits),
                    (Cast::SExt, TypeDef::Int(of), TypeDef::Int(bits)) => wide(*of, x) as u64 & low(*bits),
                    (Cast::FpToUi, TypeDef::Float, TypeDef::Int(bits)) => u64::from(float(x) as u32) & low(*bits),
                    (Cast::FpToSi, TypeDef::Float, TypeDef::Int(bits)) => i64::from(float(x) as i32) as u64 & low(*bits),
                    (Cast::UiToFp, TypeDef::Int(_), TypeDef::Float) => bits_of(x as f32),
                    (Cast::SiToFp, TypeDef::Int(of), TypeDef::Float) => bits_of(wide(*of, x) as f32),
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
            Op::Extract(from, k) => {
                let x = self.made_up(mix(v(from), u64::from(*k) + 1), ty);
                match from {
                    // (how much of a comparison held)
                    V::Inst(j) if matches!(m.dx_code(*j), Some(64 | 65 | 74)) && *def == TypeDef::Float => {
                        bits_of(if float(x).is_finite() { float(x).abs().min(1.0) } else { 1.0 })
                    }
                    _ => x,
                }
            }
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
        let x = |k: usize| float(a[k]);
        Some(match (short, code) {
            ("unary.f32", 6) => bits_of(x(1).abs()),
            ("unary.f32", 7) => bits_of(if x(1).is_nan() || x(1) < 0.0 { 0.0 } else { x(1).min(1.0) }),
            ("unary.f32", 12) => bits_of(x(1).cos()),
            ("unary.f32", 13) => bits_of(x(1).sin()),
            ("unary.f32", 21) => self.made(i, x(1).exp2(), STOP_EXP),
            // (a zero of the sign it had, where a card may give either)
            ("unary.f32", 22) => bits_of(if x(1) == 0.0 { x(1) } else { x(1) - x(1).floor() }),
            ("unary.f32", 23) => self.made(i, x(1).log2(), STOP),
            ("unary.f32", 24) => self.made(i, x(1).sqrt(), STOP),
            ("unary.f32", 25) => self.made(i, 1.0 / x(1).sqrt(), STOP),
            ("unary.f32", 26) => bits_of(x(1).round_ties_even()),
            ("unary.f32", 27) => bits_of(x(1).floor()),
            ("unary.f32", 28) => bits_of(x(1).ceil()),
            ("unary.f32", 29) => bits_of(x(1).trunc()),
            // (a derivative: the lane beside holds the same)
            ("unary.f32", 83..=86) => bits_of(x(1) - x(1)),
            ("binary.f32", 35 | 36) => {
                let (x, y) = (x(1), x(2));
                let first = if code == 35 { x >= y } else { x <= y };
                bits_of(if y.is_nan() || first { x } else { y })
            }
            ("binary.i32", 37) => wide(32, a[1]).max(wide(32, a[2])) as u64 & low(32),
            ("binary.i32", 38) => wide(32, a[1]).min(wide(32, a[2])) as u64 & low(32),
            ("binary.i32", 39) => a[1].max(a[2]),
            ("binary.i32", 40) => a[1].min(a[2]),
            ("tertiary.f32", FMAD) => {
                let (x, y, z) = (x(1), x(2), x(3));
                self.summed(x.mul_add(y, z), &[x, y, z])
            }
            ("dot2.f32" | "dot3.f32" | "dot4.f32", _) => {
                let n = (a.len() - 1) / 2;
                let of: Vec<f32> = (1..a.len()).map(x).collect();
                let sum = (1..=n).map(|k| x(k) * x(k + n)).reduce(|s, p| s + p)?;
                self.summed(sum, &of)
            }
            ("isSpecialFloat.f32", 8) => u64::from(x(1).is_nan()),
            ("isSpecialFloat.f32", 9) => u64::from(x(1).is_infinite()),
            ("isSpecialFloat.f32", 10) => u64::from(x(1).is_finite()),
            ("isSpecialFloat.f32", 11) => u64::from(x(1).is_normal()),
            // (a 16-bit float and a level: of the size they have)
            (_, 81 | 131) => bits_of(((mix(named(name), a[a.len() - 1]) >> 8) % 29) as f32 * 0.25),
            // (the bits of one, small ones)
            (_, 130) => mix(self.seed, a[1]) >> 8 & 0x3FFF,
            // (a wave of this lane alone)
            (_, 110 | 115) => 1,
            (_, 111 | 121 | 136) => 0,
            (_, 112) => 32,
            (_, 113 | 114 | 116 | 135) => a[1] & 1,
            (_, 117..=120 | 122 | 123) => a[1],
            _ => {
                // (+0 and -0 are one place in a texture, one level, one depth to compare with)
                let one_zero = matches!(code, 60..=66 | 73 | 74);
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

/// One lane of `m` on made-up inputs and a memory as `world` has it. `None`: it does not end within
/// `longest` instructions, or it holds what the model does not know.
fn run(
    m: &Module,
    seed: u64,
    world: World,
    rule: Option<(&HashMap<u32, Ruled>, Trust)>,
    stopped: &HashSet<u32>,
    longest: usize,
) -> Option<Ran> {
    let mut lane = Lane {
        m,
        fx: m.effects(),
        seed,
        world,
        rule,
        stopped,
        vals: vec![0; m.insts.len()],
        pairs: HashMap::new(),
        memory: HashMap::new(),
        ran: Ran::default(),
    };
    let (mut at, mut from, mut steps) = (0, usize::MAX, 0);
    loop {
        let blk = &m.blocks[at];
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

fn ruled_of(m: &Module) -> HashMap<u32, Ruled> {
    m.blocks.iter().flat_map(|b| &b.body).filter_map(|&i| under_rule(m, i).map(|p| (i, p))).collect()
}

/// The sources of `was` that are stopped in `new`, which the pass made of it.
fn stopped_in(was: &Module, new: &Module) -> HashSet<u32> {
    let is_one = |m: &Module, i: u32| match &m.insts[i as usize].op {
        Op::Bin(Bin::SDiv, ..) => m.int_bits(m.insts[i as usize].ty).is_none(),
        Op::Call(..) => matches!(m.dx_code(i), Some(EXP | LOG | SQRT | RSQRT)),
        _ => false,
    };
    // (a root is stopped at what it is taken of)
    let root_of = |m: &Module, i: u32| match &m.insts[i as usize].op {
        Op::Call(_, args) if m.dx_code(i) == Some(SQRT) => args.get(1).copied(),
        _ => None,
    };
    let all = was.blocks.iter().flat_map(|b| &b.body).copied();
    all.filter(|&i| is_one(was, i) && (!is_one(new, i) || root_of(was, i) != root_of(new, i))).collect()
}

/// `m` with these numbers for those inputs.
fn told(m: &Module, inputs: &[(V, f32)]) -> Module {
    let mut m = m.clone();
    for &(input, x) in inputs {
        let (V::Inst(i), k, one) = (input, m.f32(x.to_bits()), m.f32(0x3F80_0000)) else { unreachable!() };
        m.insts[i as usize] = Inst { ty: m.type_of(k), op: Op::Bin(Bin::Mul, k, one), flags: 0 };
    }
    m
}

/// What `m` writes with these numbers for those inputs.
fn writes(m: &Module, inputs: &[(V, f32)]) -> Vec<(String, Vec<u64>)> {
    run(&told(m, inputs), 1, World::Small, None, &HashSet::new(), LONGEST).expect("a program that ends").did
}

/// How a program and what the pass made of it compare.
#[derive(Debug, Default, Clone, Copy)]
struct Runs {
    /// The runs that ended, and those of them that had to write the same and did.
    ran: u32,
    same: u32,
}

/// Runs `was` and `new`, which the pass made of it, on the same made-up inputs. `Err`: what of the
/// module notes does not hold.
fn hold(was: &Module, new: &Module, limits: Limits, seeds: RangeInclusive<u64>) -> Result<Runs, String> {
    let ruled = ruled_of(was);
    let (stopped, none) = (stopped_in(was, new), HashSet::new());
    // (a NaN the console carries on through a product is +0 where the product itself is asked, in
    // the program as it was or as it is now)
    let loses = limits.after || ruled.values().any(|p| p.after);
    let mut runs = Runs::default();
    for seed in seeds {
        let world = match (limits.trust, seed % 3) {
            (Trust::Nothing, 0) | (_, 1) => World::Small,
            (Trust::Nothing, _) => World::Wild,
            _ => World::Numbers,
        };
        let Some(want) = run(was, seed, world, None, &stopped, LONGEST) else { continue };
        // What must be the same, to the bit: a run in which nothing that is stopped had to be, and
        // what is taken for granted held; but for a NaN that the console carries on through a
        // product.
        let granted = match limits.trust {
            Trust::Nothing => true,
            Trust::Memory => !want.blew && !want.beside,
            Trust::Sums => !want.blew && !want.beside && !want.spilled,
        };
        let exact = granted && (!loses || !want.carried);
        let Some(got) = run(new, seed, world, Some((&ruled, limits.trust)), &none, 2 * LONGEST) else {
            // (numbers where infinities were may take another way through a loop)
            if exact {
                return Err(format!("run {seed}: rewritten, it does not end"));
            }
            continue;
        };
        runs.ran += 1;
        if let Some(broke) = got.broke {
            return Err(format!("run {seed}, {world:?}: a zero times something is no zero: {broke}"));
        }
        if !exact {
            continue;
        }
        runs.same += 1;
        if want.did != got.did {
            let k = want.did.iter().zip(&got.did).take_while(|(a, b)| a == b).count();
            return Err(format!("run {seed}, {world:?}: write {k} is {:x?}, and was {:x?}", got.did.get(k), want.did.get(k)));
        }
    }
    Ok(runs)
}

/// `m` rewritten, checked, and run against itself.
fn rewritten(m: &Module, limits: Limits) -> (Module, Stopped) {
    m.well_formed().expect("the program as it is written here");
    let mut new = m.clone();
    let done = new.finite_sources(limits).expect("a program the pass can write");
    new.well_formed().expect("the program rewritten");
    assert!(!new.write().is_empty());
    let runs = hold(m, &new, limits, 1..=300).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(runs.ran, 300);
    assert!(runs.same >= 40, "{runs:?}");
    (new, done)
}

const PROVED: Limits = Limits { trust: Trust::Nothing, after: true, position: None, vertices: false, nans: true };
const CLOSED: Limits = Limits { trust: Trust::Memory, ..PROVED };
const SUMS: Limits = Limits { trust: Trust::Sums, ..PROVED };
/// The usual: what the program makes a NaN of, and does not write, is left.
const KEPT: Limits = Limits { nans: false, ..CLOSED };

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
    f_output: V,
    f_store: V,
    f_buffer: V,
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
        let f_output = declare(&mut m, "dx.op.storeOutput.f32", Attr::NoUnwind, void, &[i, i, i8t, f]);
        let f_store = declare(&mut m, "dx.op.rawBufferStore.i32", Attr::NoUnwind, void, &[h, i, i, i, i, i, i, i8t, i]);
        let f_buffer = declare(&mut m, "dx.op.rawBufferLoad.f32", Attr::ReadOnly, four, &[h, i, i, i8t, i]);
        let f_heap = declare(&mut m, "dx.op.createHandleFromHeap", Attr::ReadNone, h, &[i, i1t, i1t]);
        let at = m.new_block();
        let (code, zero, no) = (m.i32(218), m.i32(0), m.bool(false));
        let view = m.call(at, f_heap, vec![code, zero, no, no]);
        Self { m, f32t: f, i32t: i, f_unary, f_binary, f_fmad, f_special, f_input, f_output, f_store, f_buffer, view }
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

    /// The same with the zero asked of the product (`LARP_LEGACY_AFTER`).
    fn mul_after(&mut self, at: usize, a: V, b: V) -> V {
        let zero = self.m.f32(0);
        let product = self.m.bin(at, Bin::Mul, a, b);
        let kept = self.m.cmp(at, pred::ONE, product, zero);
        self.m.select(at, kept, product, zero)
    }

    fn add(&mut self, at: usize, a: V, b: V) -> V {
        self.m.bin(at, Bin::Add, a, b)
    }

    fn rcp(&mut self, at: usize, x: V) -> V {
        let one = self.num(1.0);
        self.m.bin(at, Bin::SDiv, one, x)
    }

    fn unary(&mut self, at: usize, code: i64, x: V) -> V {
        let code = self.m.i32(code as u32);
        self.m.call(at, self.f_unary, vec![code, x])
    }

    fn binary(&mut self, at: usize, code: i64, x: V, y: V) -> V {
        let code = self.m.i32(code as u32);
        self.m.call(at, self.f_binary, vec![code, x, y])
    }

    fn fmad(&mut self, at: usize, x: V, y: V, z: V) -> V {
        let code = self.m.i32(FMAD as u32);
        self.m.call(at, self.f_fmad, vec![code, x, y, z])
    }

    /// Whether `x` is a NaN (8), an infinity (9), a number (10).
    fn is(&mut self, at: usize, code: u32, x: V) -> V {
        let code = self.m.i32(code);
        self.m.call(at, self.f_special, vec![code, x])
    }

    /// Writes the bits of `x` to dword `k`.
    fn store(&mut self, at: usize, k: u32, x: V) {
        let x = self.m.cast(at, Cast::Bitcast, x, self.i32t);
        let (code, place, none, mask, align) =
            (self.m.i32(140), self.m.i32(4 * k), self.m.undef(self.i32t), self.m.i8(1), self.m.i32(4));
        self.m.call(at, self.f_store, vec![code, self.view, place, none, x, none, none, none, mask, align]);
    }

    /// Writes `x` to output `k`.
    fn output(&mut self, at: usize, k: u32, x: V) {
        let (code, k, row, column) = (self.m.i32(5), self.m.i32(k), self.m.i32(0), self.m.i8(0));
        self.m.call(at, self.f_output, vec![code, k, row, column, x]);
    }

    /// Number `part` of the buffer at byte `place`.
    fn buffer(&mut self, at: usize, place: V, part: u32) -> V {
        let (code, none, mask, align) = (self.m.i32(139), self.m.undef(self.i32t), self.m.i8(15), self.m.i32(4));
        let all = self.m.call(at, self.f_buffer, vec![code, self.view, place, none, mask, align]);
        self.m.extract(at, all, part)
    }

    /// The bits of `x`, and a float of bits.
    fn bits(&mut self, at: usize, x: V) -> V {
        self.m.cast(at, Cast::Bitcast, x, self.i32t)
    }

    fn of_bits(&mut self, at: usize, x: V) -> V {
        self.m.cast(at, Cast::Bitcast, x, self.f32t)
    }

    fn ends(mut self, at: usize) -> Module {
        self.m.terminate(at, Term::Ret);
        self.m
    }
}

/// The instructions of the program that are as `is` says.
fn count(m: &Module, is: impl Fn(&Op) -> bool) -> usize {
    m.blocks.iter().flat_map(|b| &b.body).filter(|&&i| is(&m.insts[i as usize].op)).count()
}

/// The factors asked to be 0, and the products asked to be a number other than 0.
fn asks(m: &Module) -> (usize, usize) {
    (count(m, |op| matches!(op, Op::Cmp(pred::OEQ, ..))), count(m, |op| matches!(op, Op::Cmp(pred::ONE, ..))))
}

fn calls(m: &Module, code: i64) -> usize {
    m.blocks.iter().flat_map(|b| &b.body).filter(|&&i| m.dx_code(i) == Some(code)).count()
}

/// `a * b * c + d` of a reciprocal: what an infinity stopped at its source is for.
#[test]
fn a_reciprocal_is_stopped_and_what_is_behind_it_asks_nothing() {
    let mut k = Kit::new();
    let (x, y, z) = (k.read(0, 0), k.read(0, 1), k.read(0, 2));
    let over = k.rcp(0, x);
    let mut sum = k.mul(0, over, y);
    for _ in 0..3 {
        let part = k.mul(0, over, z);
        sum = k.add(0, sum, part);
    }
    k.store(0, 0, sum);
    let was = k.ends(0);
    assert_eq!(asks(&was), (8, 0));
    // The program proves nothing (one over an infinity is 0): the zero is asked of the products.
    let (m, done) = rewritten(&was, PROVED);
    assert_eq!((done.ruled, done.plain, done.one, done.after, done.left, done.sources), (4, 0, 0, 4, 0, 0));
    assert_eq!(asks(&m), (0, 4));
    // The world closed: two instructions at the source (either sign may come), nothing behind it.
    for limits in [CLOSED, SUMS] {
        let (m, done) = rewritten(&was, limits);
        assert_eq!((done.plain, done.one, done.after, done.left, done.sources, done.clamps), (4, 0, 0, 0, 1, 2));
        assert_eq!((asks(&m), calls(&m, FMIN), calls(&m, FMAX)), ((0, 0), 1, 1));
    }
    // (an AMD host: as it was, where the product itself would be asked)
    let (m, done) = rewritten(&was, Limits { after: false, ..PROVED });
    assert_eq!((done.plain, done.after, done.left, asks(&m).1), (0, 0, 4, 0));
    assert_eq!(m.write(), was.write(), "nothing done, nothing changed");
}

#[test]
fn a_source_whose_sign_is_known_takes_one_instruction() {
    let mut k = Kit::new();
    let (x, y) = (k.read(0, 0), k.read(0, 1));
    let square = k.m.bin(0, Bin::Mul, x, x);
    let size = k.unary(0, RSQRT, square);
    let over = k.rcp(0, square);
    for (n, v) in [size, over].into_iter().enumerate() {
        let r = k.mul(0, v, y);
        k.store(0, n as u32, r);
    }
    let (m, done) = rewritten(&k.ends(0), CLOSED);
    assert_eq!((done.plain, done.sources, done.clamps), (2, 2, 2));
    assert_eq!((calls(&m, FMIN), calls(&m, FMAX), asks(&m)), (2, 0, (0, 0)));
}

/// A vector over its length: no part of it is more than 1, however long the vector was.
#[test]
fn a_vector_over_its_length_stays_small() {
    let mut k = Kit::new();
    let of: Vec<V> = (0..3).map(|n| k.read(0, n)).collect();
    let mut sum = k.mul(0, of[0], of[0]);
    for &x in &of[1..] {
        sum = k.fmad(0, x, x, sum);
    }
    let over = k.unary(0, RSQRT, sum);
    let parts: Vec<V> = of.iter().map(|&x| k.mul(0, x, over)).collect();
    // (the fourth power of one, times what is large: it would pass the largest number by far)
    let mut power = parts[0];
    for _ in 0..3 {
        power = k.m.bin(0, Bin::Mul, power, parts[1]);
    }
    let far = k.read(0, 5);
    let end = k.mul(0, power, far);
    let place = k.m.i32(16);
    let other = k.buffer(0, place, 0);
    let end = k.mul(0, end, other);
    k.store(0, 0, end);
    let (m, done) = rewritten(&k.ends(0), CLOSED);
    assert_eq!((done.ruled, done.plain, done.sources, done.clamps), (6, 6, 1, 1));
    assert_eq!(asks(&m), (0, 0));
}

/// `pow(x, y)` as the console computes it, `exp2(y * log2(x))` with the product under the rule:
/// 1 at `y == 0` whatever `x` is, 0 at `x == 0` for every `y > 0`.
#[test]
fn a_power_of_zero_is_still_zero_and_one() {
    for (x, y, want) in [(0.0, 0.0, 1.0f32), (0.0, 0.01, 0.0), (0.0, 5.0, 0.0), (4.0, 0.5, 2.0), (0.0, -1.0, f32::from_bits(STOP_EXP))] {
        let mut k = Kit::new();
        // (a number the pass knows nothing of, and is this one in this test)
        let (a, b) = (k.read(0, 0), k.read(0, 1));
        let log = k.unary(0, LOG, a);
        let scaled = k.mul(0, b, log);
        let power = k.unary(0, EXP, scaled);
        let c = k.read(0, 2);
        let end = k.mul(0, power, c);
        k.store(0, 0, end);
        k.store(0, 1, power);
        let was = k.ends(0);
        let (new, done) = rewritten(&was, CLOSED);
        assert_eq!((done.plain, done.sources, done.clamps), (2, 2, 2));
        assert_eq!(asks(&new), (0, 0));
        // The same code with the numbers for the inputs.
        assert_eq!(float(writes(&new, &[(a, x), (b, y)])[1].1[4]), want, "{x} to the {y}");
    }
}

#[test]
fn the_root_of_a_number_below_zero_is_that_of_zero() {
    let mut k = Kit::new();
    let (x, y) = (k.read(0, 0), k.read(0, 1));
    let root = k.unary(0, SQRT, x);
    let r = k.mul(0, root, y);
    k.store(0, 0, r);
    let (m, done) = rewritten(&k.ends(0), CLOSED);
    assert_eq!((done.plain, done.sources, done.clamps, asks(&m)), (1, 1, 1, (0, 0)));
    // (before the root, not behind it: a NaN would come out as the lowest number)
    let root = m.blocks[0].body.iter().position(|&i| m.dx_code(i) == Some(SQRT)).unwrap();
    let floor = m.blocks[0].body.iter().position(|&i| m.dx_code(i) == Some(FMAX)).unwrap();
    assert!(floor < root);
}

/// A clamp, a comparison, a sum, a product, a reciprocal and an exponential make of the number that
/// stands for an infinity what they made of the infinity.
#[test]
fn what_reads_a_stopped_infinity_gives_what_it_gave() {
    type Reads = fn(&mut Kit, V) -> V;
    let ways: [(&str, Reads); 7] = [
        ("saturate", |k, v| k.unary(0, SATURATE, v)),
        ("clamp", |k, v| {
            let (least, most) = (k.num(-65408.0), k.num(65408.0));
            let v = k.binary(0, FMAX, v, least);
            k.binary(0, FMIN, v, most)
        }),
        ("compare", |k, v| {
            let (some, yes, no) = (k.num(1e6), k.num(1.0), k.num(2.0));
            let more = k.m.cmp(0, pred::OGT, v, some);
            k.m.select(0, more, yes, no)
        }),
        ("sum", |k, v| {
            let some = k.num(-5e8);
            let sum = k.add(0, v, some);
            k.unary(0, SATURATE, sum)
        }),
        ("product", |k, v| {
            let some = k.num(1e-4);
            let part = k.m.bin(0, Bin::Mul, v, some);
            k.unary(0, SATURATE, part)
        }),
        ("one over it", |k, v| {
            let (over, one) = (k.rcp(0, v), k.num(1.0));
            k.add(0, over, one)
        }),
        ("exponential", |k, v| {
            let zero = k.num(0.0);
            let less = k.m.bin(0, Bin::Sub, zero, v);
            let power = k.unary(0, EXP, less);
            k.unary(0, SATURATE, power)
        }),
    ];
    for (what, way) in ways {
        let mut k = Kit::new();
        let (x, y) = (k.read(0, 0), k.read(0, 1));
        let over = k.rcp(0, x);
        let r = way(&mut k, over);
        let part = k.mul(0, over, y);
        let part = k.unary(0, SATURATE, part);
        k.store(0, 0, r);
        k.store(0, 1, part);
        let was = k.ends(0);
        let (new, done) = rewritten(&was, KEPT);
        assert_eq!((done.sources, done.nans), (1, 0), "{what}");
        for zero in [0.0, -0.0] {
            assert_eq!(writes(&new, &[(x, zero)]), writes(&was, &[(x, zero)]), "{what} of 1 / {zero}");
        }
    }
}

/// What the program makes a NaN of and deals with itself is left to it; one that is written is
/// stopped for all that, and so is one that is an infinity to the end.
#[test]
fn an_infinity_that_becomes_a_nan_is_left_unless_it_is_written() {
    type Makes = fn(&mut Kit, V, V) -> V;
    // (with the sources that are written where the NaN is)
    let ways: [(&str, Makes, u32); 3] = [
        ("0 times it", |k, v, y| k.m.bin(0, Bin::Mul, v, y), 1),
        (
            "it taken from another",
            |k, v, y| {
                let other = k.rcp(0, y);
                k.m.bin(0, Bin::Sub, other, v)
            },
            2,
        ),
        ("its fraction", |k, v, _| k.unary(0, FRC, v), 1),
    ];
    for (what, way, sources) in ways {
        for written in [false, true] {
            let mut k = Kit::new();
            let (x, y, z) = (k.read(0, 0), k.read(0, 1), k.read(0, 2));
            let over = k.rcp(0, x);
            let odd = way(&mut k, over, y);
            let clipped = k.unary(0, SATURATE, odd);
            let part = k.mul(0, over, z);
            let part = k.unary(0, SATURATE, part);
            k.store(0, 0, clipped);
            k.store(0, 1, part);
            if written {
                k.store(0, 2, odd);
            }
            let was = k.ends(0);
            let (_, done) = rewritten(&was, KEPT);
            let want = if written { (sources, 0, 1) } else { (0, 1, 0) };
            assert_eq!((done.sources, done.nans, done.plain), want, "{what}, written: {written}");
            let (_, done) = rewritten(&was, CLOSED);
            let want = if written { sources } else { 1 };
            assert_eq!((done.sources, done.nans, done.plain), (want, 0, 1), "{what}, written: {written}");
        }
    }
    // A NaN of the source's own.
    for code in [SQRT, RSQRT, LOG] {
        let mut k = Kit::new();
        let (x, y) = (k.read(0, 0), k.read(0, 1));
        let own = k.unary(0, code, x);
        let part = k.mul(0, own, y);
        let part = k.unary(0, SATURATE, part);
        k.store(0, 0, part);
        let was = k.ends(0);
        let (_, done) = rewritten(&was, KEPT);
        assert_eq!((done.sources, done.nans, done.plain), (0, 1, 0), "{code}");
        let (_, done) = rewritten(&was, CLOSED);
        assert_eq!((done.sources, done.nans, done.plain), (1, 0, 1), "{code}");
    }
}

/// A NaN of a source that is stopped comes out as the lowest number: the title's clamps, which made
/// 0 of the NaN, make 0 of that.
#[test]
fn a_nan_that_is_stopped_is_the_lowest_number() {
    let most = f32::from_bits(STOP);
    for (code, x, want) in [
        (RSQRT, -4.0, -most),
        (RSQRT, 0.0, most),
        (RSQRT, -0.0, -most),
        (RSQRT, 4.0, 0.5),
        (LOG, -4.0, -most),
        (LOG, 0.0, -most),
        (LOG, 8.0, 8f32.log2()),
        (SQRT, -4.0, 0.0),
        (SQRT, 4.0, 2.0),
    ] {
        let mut k = Kit::new();
        let of = k.read(0, 0);
        let r = k.unary(0, code, of);
        k.store(0, 0, r);
        let (new, done) = rewritten(&k.ends(0), KEPT);
        assert_eq!((done.sources, done.nans), (1, 0), "{code}");
        assert_eq!(float(writes(&new, &[(of, x)])[0].1[4]), want, "{code} of {x}");
    }
}

/// A program that asks for the infinity itself keeps it, and what it asks about.
#[test]
fn an_infinity_asked_for_is_left() {
    type Asks = fn(&mut Kit, V) -> V;
    let ways: [(&str, Asks); 6] = [
        ("is it one", |k, x| k.is(0, 9, x)),
        ("is it a number", |k, x| k.is(0, 10, x)),
        ("is it itself", |k, x| k.m.cmp(0, pred::UNO, x, x)),
        ("is it as large", |k, x| {
            let most = k.num(f32::MAX);
            k.m.cmp(0, pred::OGT, x, most)
        }),
        ("its bits", |k, x| {
            let (bits, all, inf) = (k.bits(0, x), k.m.i32(0x7FFF_FFFF), k.m.i32(0x7F80_0000));
            let size = k.m.bin(0, Bin::And, bits, all);
            k.m.cmp(0, pred::EQ, size, inf)
        }),
        ("its exponent", |k, x| {
            let (bits, by, all) = (k.bits(0, x), k.m.i32(23), k.m.i32(255));
            let down = k.m.bin(0, Bin::LShr, bits, by);
            let exponent = k.m.bin(0, Bin::And, down, all);
            k.m.cmp(0, pred::EQ, exponent, all)
        }),
    ];
    for (what, way) in ways {
        let mut k = Kit::new();
        let (x, y, z) = (k.read(0, 0), k.read(0, 1), k.read(0, 2));
        let over = k.rcp(0, x);
        let scaled = k.mul(0, over, y);
        let found = way(&mut k, scaled);
        let r = k.m.select(0, found, z, scaled);
        let end = k.mul(0, r, z);
        k.store(0, 0, end);
        let (m, done) = rewritten(&k.ends(0), CLOSED);
        assert_eq!((done.sources, done.asked, done.plain, done.left), (0, 1, 0, 0), "{what}");
        // (both have one question left, of the two: a number that may be 0 times the infinity)
        let (one, after) = asks(&m);
        assert_eq!((one, after, one + after), (done.one as usize, done.after as usize, 2), "{what}: {done:?}");
    }
    // A comparison with a number of the title's own is none of those.
    let mut k = Kit::new();
    let (x, y, far) = (k.read(0, 0), k.read(0, 1), k.num(65408.0));
    let over = k.rcp(0, x);
    let more = k.m.cmp(0, pred::OGT, over, far);
    let r = k.m.select(0, more, far, over);
    let end = k.mul(0, r, y);
    k.store(0, 0, end);
    let (_, done) = rewritten(&k.ends(0), CLOSED);
    assert_eq!((done.sources, done.asked, done.plain), (1, 0, 1));
}

/// A primitive goes away by a position that is no number: that one is not touched, the others are.
#[test]
fn a_position_keeps_its_infinities() {
    let program = |out: u32| {
        let mut k = Kit::new();
        let (x, y) = (k.read(0, 0), k.read(0, 1));
        let over = k.rcp(0, x);
        let r = k.mul(0, over, y);
        k.output(0, out, r);
        k.ends(0)
    };
    let limits = Limits { position: Some(2), ..CLOSED };
    let (_, done) = rewritten(&program(2), limits);
    assert_eq!((done.sources, done.asked, done.plain, done.after), (0, 1, 0, 1));
    let (_, done) = rewritten(&program(1), limits);
    assert_eq!((done.sources, done.asked, done.plain), (1, 0, 1));
}

/// A program of vertices: the host's compiler would take `k * (x * y)` of plain products for
/// `(k * x) * y`, so every one keeps a select between it and the next.
#[test]
fn a_program_of_vertices_has_no_product_made_plain() {
    let mut k = Kit::new();
    let (x, y, z) = (k.read(0, 0), k.read(0, 1), k.read(0, 2));
    let first = k.mul(0, x, y);
    let last = k.mul(0, z, first);
    k.store(0, 0, last);
    let was = k.ends(0);
    let (m, done) = rewritten(&was, CLOSED);
    assert_eq!((done.ruled, done.plain, asks(&m)), (2, 2, (0, 0)));
    let vertices = Limits { vertices: true, ..CLOSED };
    let (m, done) = rewritten(&was, vertices);
    assert_eq!((done.plain, done.signed, done.one, done.after, done.left), (0, 0, 0, 2, 0));
    assert_eq!(asks(&m), (0, 2));
    // (an AMD host: as it was)
    let (m, done) = rewritten(&was, Limits { after: false, ..vertices });
    assert_eq!((done.plain, done.one, done.after, done.left), (0, 0, 0, 2));
    assert_eq!(m.write(), was.write(), "nothing done, nothing changed");
    // A NaN that goes on is no zero: that product stays as it was, too.
    let mut k = Kit::new();
    let (x, y, two) = (k.read(0, 0), k.read(0, 1), k.num(2.0));
    let root = k.unary(0, SQRT, x);
    let twice = k.mul(0, two, root);
    let most = k.binary(0, FMAX, twice, y);
    k.store(0, 0, most);
    let was = k.ends(0);
    let (_, done) = rewritten(&was, KEPT);
    assert_eq!((done.ruled, done.plain, done.after, done.left), (1, 1, 0, 0));
    let (_, done) = rewritten(&was, Limits { vertices: true, ..KEPT });
    assert_eq!((done.ruled, done.plain, done.after, done.left), (1, 0, 0, 1));
}

/// A source nothing multiplies is stopped only if it is written: memory is to hold numbers.
#[test]
fn a_source_that_is_only_compared_stays_and_one_that_is_written_does_not() {
    let mut k = Kit::new();
    let (x, y, near) = (k.read(0, 0), k.read(0, 1), k.num(10.0));
    let (a, b) = (k.rcp(0, x), k.rcp(0, y));
    let more = k.m.cmp(0, pred::OGT, a, near);
    let r = k.m.select(0, more, y, x);
    k.store(0, 0, r);
    k.store(0, 1, b);
    let (m, done) = rewritten(&k.ends(0), CLOSED);
    assert_eq!((done.ruled, done.sources, done.clamps, done.leaks), (0, 1, 2, 0));
    assert_eq!(calls(&m, FMIN), 1);
}

/// Three reciprocals multiplied pass the largest number, stopped or not: what is behind them is
/// asked still, unless sums and products are taken for numbers.
#[test]
fn what_may_pass_the_largest_number_is_asked() {
    let mut k = Kit::new();
    let mut all = k.read(0, 0);
    for n in 1..4 {
        let x = k.read(0, n);
        let over = k.rcp(0, x);
        all = k.mul(0, all, over);
    }
    let last = k.read(0, 5);
    let end = k.mul(0, all, last);
    k.store(0, 0, end);
    let was = k.ends(0);
    let (m, done) = rewritten(&was, CLOSED);
    // (2^40 * 2^60 is a number, times 2^60 none; a reciprocal is not 0; the sign of the last zero shows)
    assert_eq!((done.ruled, done.plain, done.one, done.after, done.sources), (4, 3, 0, 1, 3));
    assert_eq!(asks(&m), (0, 1));
    let (m, done) = rewritten(&was, SUMS);
    assert_eq!((done.plain, done.sources, asks(&m)), (4, 3, (0, 0)));
}

/// What a comparison, an absolute value, a maximum say of a value counts.
#[test]
fn a_program_that_looks_first_needs_no_stop() {
    let ways: [fn(&mut Kit, V) -> V; 5] = [
        |k, x| {
            let (size, least) = (k.unary(0, FABS, x), k.num(0.001));
            k.binary(0, FMAX, size, least)
        },
        |k, x| {
            let least = k.num(0.001);
            let less = k.m.cmp(0, pred::OLT, x, least);
            k.m.select(0, less, least, x)
        },
        |k, x| {
            let least = k.num(0.001);
            let more = k.m.cmp(0, pred::OGE, x, least);
            k.m.select(0, more, x, least)
        },
        |k, x| {
            let (square, one) = (k.m.bin(0, Bin::Mul, x, x), k.num(1.0));
            k.add(0, square, one)
        },
        |k, x| {
            let (bits, all, one) = (k.bits(0, x), k.m.i32(0x7FFF_FFFF), k.num(1.0));
            let size = k.m.bin(0, Bin::And, bits, all);
            let size = k.of_bits(0, size);
            k.add(0, size, one)
        },
    ];
    for (n, way) in ways.into_iter().enumerate() {
        let mut k = Kit::new();
        let (x, y) = (k.read(0, 0), k.read(0, 1));
        let looked = way(&mut k, x);
        let over = k.rcp(0, looked);
        let r = k.mul(0, over, y);
        k.store(0, 0, r);
        let was = k.ends(0);
        let (m, done) = rewritten(&was, CLOSED);
        assert_eq!((done.sources, done.plain, asks(&m)), (0, 1, (0, 0)), "way {n}");
    }
}

/// `0 * -5` is -0, and the console says +0: seen where it is divided by, not where it is added.
#[test]
fn the_sign_of_a_zero_is_put_right_where_it_shows() {
    let mut k = Kit::new();
    let (x, y, z) = (k.read(0, 0), k.read(0, 1), k.read(0, 2));
    let shown = k.mul(0, x, y);
    let hidden = k.mul(0, y, z);
    let one = k.num(1.0);
    let sum = k.add(0, hidden, one);
    k.store(0, 0, shown);
    k.store(0, 1, sum);
    let (m, done) = rewritten(&k.ends(0), CLOSED);
    assert_eq!((done.plain, done.signed, asks(&m)), (2, 1, (0, 0)));
    // One factor asked, and the sign of the other's zero shown: asked of the product, which gives +0.
    for (written, forms) in [(true, (0, 1)), (false, (1, 0))] {
        let mut k = Kit::new();
        let (x, y, one) = (k.read(0, 0), k.read(0, 1), k.num(1.0));
        let over = k.rcp(0, x);
        let odd = k.is(0, 9, over);
        let r = k.mul(0, over, y);
        let r = if written { r } else { k.add(0, r, one) };
        let r = k.m.select(0, odd, r, r);
        k.store(0, 0, r);
        let (m, done) = rewritten(&k.ends(0), CLOSED);
        assert_eq!((done.asked, (done.one, done.after)), (1, if written { (0, 1) } else { (1, 0) }), "{done:?}");
        assert_eq!(asks(&m), forms);
    }
}

/// A sum goes round a loop: what it may be settles, and what comes in from outside counts.
#[test]
fn a_loop_settles() {
    for by in [0.5f32, 2.0] {
        let mut k = Kit::new();
        let (first, step, turns) = (k.read(0, 0), k.read(0, 1), k.m.i32(5));
        let over = k.rcp(0, step);
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        k.m.terminate(0, Term::Br(head));
        let (n, held) = (k.m.phi(head, k.i32t), k.m.phi(head, k.f32t));
        let factor = k.num(by);
        let less = k.mul(head, held, factor);
        let part = k.mul(head, over, less);
        let part = k.unary(head, SATURATE, part);
        let next = k.add(head, less, part);
        let (zero, one) = (k.m.i32(0), k.m.i32(1));
        let after = k.m.bin(head, Bin::Add, n, one);
        let again = k.m.cmp(head, pred::IULT, after, turns);
        k.m.terminate(head, Term::CondBr(again, head, exit));
        k.m.set_phi(n, vec![(zero, 0), (after, head)]);
        k.m.set_phi(held, vec![(first, 0), (next, head)]);
        k.store(exit, 0, next);
        let was = k.ends(exit);
        let (_, done) = rewritten(&was, CLOSED);
        // (doubled every time round, it may pass the largest number for all the pass knows)
        assert_eq!((done.sources, done.ruled), (1, 2), "{by}: {done:?}");
        let (m, done) = rewritten(&was, SUMS);
        assert_eq!((done.plain, asks(&m)), (2, (0, 0)), "{by}: {done:?}");
    }
}

/// The form `LARP_LEGACY_AFTER` writes is known, and goes where there is nothing to ask.
#[test]
fn a_product_asked_itself_is_known() {
    let mut k = Kit::new();
    let (x, y) = (k.read(0, 0), k.read(0, 1));
    let r = k.mul_after(0, x, y);
    k.store(0, 0, r);
    let was = k.ends(0);
    let (m, done) = rewritten(&was, CLOSED);
    assert_eq!((done.ruled, done.plain, done.signed, asks(&m)), (1, 1, 1, (0, 0)));
    let (m, done) = rewritten(&was, PROVED);
    assert_eq!((done.ruled, done.left, m.write() == was.write()), (1, 1, true));
}

#[test]
fn a_program_without_products_or_sources_stays_as_it_is() {
    let mut k = Kit::new();
    let (x, y) = (k.read(0, 0), k.read(0, 1));
    let r = k.add(0, x, y);
    k.store(0, 0, r);
    let was = k.ends(0);
    for limits in [PROVED, CLOSED, SUMS] {
        let (m, done) = rewritten(&was, limits);
        assert_eq!(done, Stopped::default());
        assert_eq!(m.write(), was.write());
    }
}

/// What the ranges say of single values: the largest number they reach, and the zero.
#[test]
fn ranges_hold_what_the_numbers_do() {
    let some = [
        f32::NEG_INFINITY,
        -f32::MAX,
        -1e30,
        -7.5,
        -1.0,
        -f32::MIN_POSITIVE,
        -0.0,
        0.0,
        f32::MIN_POSITIVE,
        1e-20,
        0.25,
        1.0,
        3.0,
        1e19,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ];
    let holds = |s: Span, x: f32| {
        let v = f64::from(if x.is_subnormal() { 0.0 } else { x });
        if x.is_nan() {
            s.nan
        } else if x.is_infinite() {
            if x > 0.0 { s.up } else { s.down }
        } else {
            s.low <= v && v <= s.high && if v == 0.0 { s.zero() } else { v.abs() >= s.least }
        }
    };
    let spans: Vec<(Span, Vec<f32>)> = (0..some.len())
        .flat_map(|a| (a..some.len()).map(move |b| (a, b)))
        .map(|(a, b)| (Span::number(some[a]).join(Span::number(some[b])), vec![some[a], some[b]]))
        .collect();
    for (s, of) in &spans {
        for &x in of {
            assert!(holds(*s, x) && holds(s.neg(), -x) && holds(s.abs(), x.abs()), "{s:?} {x}");
            assert!(holds(s.saturated(), if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }), "{s:?} {x}");
            assert!(holds(s.squared(true), x * x), "{s:?} {x}");
            for (code, f) in [
                (RSQRT, (|x: f32| 1.0 / x.sqrt()) as fn(f32) -> f32),
                (SQRT, f32::sqrt),
                (LOG, f32::log2),
                (EXP, f32::exp2),
                (12, f32::cos),
                (13, f32::sin),
                (FRC, |x| x - x.floor()),
                (26, f32::round_ties_even),
                (27, f32::floor),
                (28, f32::ceil),
                (29, f32::trunc),
            ] {
                let (r, made) = function(code, *s, true);
                assert!(holds(r, f(x)), "{code} of {s:?} at {x}: {r:?}, {}", f(x));
                assert!(f(x).is_finite() || !x.is_finite() || made.any(), "{code} of {s:?} at {x}: {made:?}");
            }
        }
    }
    for (s, of) in &spans {
        for (t, with) in &spans {
            for &x in of {
                for &y in with {
                    let all = [
                        ("+", s.plus(*t, true), x + y),
                        ("*", s.times(*t, [false; 2], true), x * y),
                        ("* ruled", s.times(*t, [true; 2], true), if x == 0.0 || y == 0.0 { 0.0 } else { x * y }),
                        ("* ruled by one", s.times(*t, [true, false], true), if x == 0.0 { 0.0 } else { x * y }),
                        ("/", quotient(*s, *t, true).0, x / y),
                        ("larger", s.larger(*t), if x >= y || y.is_nan() { x } else { y }),
                        ("smaller", s.smaller(*t), if x <= y || y.is_nan() { x } else { y }),
                    ];
                    for (what, r, is) in all {
                        assert!(holds(r, is), "{s:?} {what} {t:?} at {x}, {y}: {r:?}, {is}");
                    }
                }
            }
        }
    }
    assert_eq!([0x3C00, 0xC000, 0x7BFF, 0x0001, 0x8000].map(half), [1.0, -2.0, 65504.0, 5.960_464_5e-8, 0.0]);
    assert!(half(0x7C00) == f32::INFINITY && half(0x7E00).is_nan());
}

// ---- made-up programs ----

/// Writes programs, to a pattern that `r` draws.
struct Maker {
    k: Kit,
    r: u64,
    /// The floats there are to read, the last ones first in line.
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
        let (kind, pick) = (self.draw(48), self.draw(4) as usize);
        let k = &mut self.k;
        let made = match kind {
            0..=11 => k.mul(at, a, b),
            // (a factor goes unasked where it cannot be 0; this one may be an infinity)
            12 | 13 => {
                let (size, least) = (k.unary(at, FABS, b), k.num(0.25));
                let by = k.binary(at, FMAX, size, least);
                k.ruled(at, a, by, [true, false])
            }
            14 => {
                let by = k.num([0.5, -2.0, 3.0, -1.0][pick]);
                k.ruled(at, a, by, [true, false])
            }
            15 => k.mul(at, a, a),
            16..=19 => k.add(at, a, b),
            20 => k.m.bin(at, Bin::Sub, a, b),
            21 => {
                let zero = k.num(-0.0);
                k.m.bin(at, Bin::Sub, zero, a)
            }
            22 | 23 => k.rcp(at, a),
            24 => k.m.bin(at, Bin::SDiv, a, b),
            25 | 26 => k.unary(at, [SQRT, RSQRT, LOG, EXP][pick], a),
            27 => k.unary(at, [FABS, SATURATE, 12, 13][pick], a),
            28 => k.unary(at, [FRC, 26, 27, 83][pick], a),
            29 => k.binary(at, [FMAX, FMIN][pick % 2], a, b),
            30 | 31 => {
                let by = k.num([0.0, 1.0, 65408.0, 1e-4][pick]);
                k.binary(at, [FMAX, FMIN][usize::from(kind == 31)], a, by)
            }
            32 | 33 => k.fmad(at, a, b, c),
            // (what a comparison says of its own operands, of constants, or of others)
            34 | 35 => {
                let p = [pred::OLT, pred::OGE, pred::UGT, pred::ONE][pick];
                let less = k.m.cmp(at, p, a, b);
                if kind == 34 { k.m.select(at, less, a, b) } else { k.m.select(at, less, b, a) }
            }
            36 => {
                let by = k.num([0.0, 2.0, -1.0, 1e-3][pick]);
                let less = k.m.cmp(at, [pred::OLE, pred::OGT, pred::ULT, pred::UNE][pick], a, by);
                k.m.select(at, less, by, a)
            }
            37 => {
                let less = k.m.cmp(at, pred::OLT, a, b);
                k.m.select(at, less, c, a)
            }
            // A vector over its length, and a part of another.
            38 | 39 => {
                let square = k.mul(at, a, a);
                let more = k.fmad(at, b, b, square);
                let sum = if pick == 0 { k.add(at, more, c) } else { more };
                let over = k.unary(at, RSQRT, sum);
                k.mul(at, [a, b, c, a][pick], over)
            }
            // The sign turned, taken off, put on or taken from another, as whole numbers.
            40 | 41 => {
                let (top, rest) = (k.m.i32(0x8000_0000), k.m.i32(0x7FFF_FFFF));
                let (x, y) = (k.bits(at, a), k.bits(at, b));
                let r = match pick {
                    0 => k.m.bin(at, Bin::Xor, x, top),
                    1 => k.m.bin(at, Bin::And, x, rest),
                    2 => k.m.bin(at, Bin::Or, x, top),
                    _ => {
                        let (size, sign) = (k.m.bin(at, Bin::And, x, rest), k.m.bin(at, Bin::And, y, top));
                        k.m.bin(at, Bin::Or, size, sign)
                    }
                };
                k.of_bits(at, r)
            }
            // The larger of two with the console's zero, as the lowering writes it.
            42 => {
                let (x, y, rest, zero) = (k.bits(at, a), k.bits(at, b), k.m.i32(0x7FFF_FFFF), k.m.i32(0));
                let either = k.m.bin(at, Bin::Or, x, y);
                let size = k.m.bin(at, Bin::And, either, rest);
                let zeros = k.m.cmp(at, pred::EQ, size, zero);
                let both = k.m.bin(at, Bin::And, x, y);
                let both = k.of_bits(at, both);
                let larger = k.binary(at, FMAX, a, b);
                k.m.select(at, zeros, both, larger)
            }
            43 => {
                let odd = k.is(at, [8, 9, 10, 8][pick], a);
                k.m.select(at, odd, b, a)
            }
            44 => {
                let place = k.m.i32(16 * pick as u32);
                k.buffer(at, place, pick as u32)
            }
            45 => {
                let whole = k.m.cast(at, Cast::FpToUi, a, k.i32t);
                let (few, some) = (k.m.i32(7), k.m.i32(1));
                let whole = k.m.bin(at, Bin::And, whole, few);
                let whole = if pick == 0 { k.m.bin(at, Bin::Add, whole, some) } else { whole };
                k.m.cast(at, Cast::UiToFp, whole, k.f32t)
            }
            46 => k.mul_after(at, a, b),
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

fn add_up(all: &mut Stopped, done: &Stopped) {
    for (sum, n) in [
        (&mut all.ruled, done.ruled),
        (&mut all.plain, done.plain),
        (&mut all.signed, done.signed),
        (&mut all.one, done.one),
        (&mut all.after, done.after),
        (&mut all.left, done.left),
        (&mut all.sources, done.sources),
        (&mut all.clamps, done.clamps),
        (&mut all.asked, done.asked),
        (&mut all.nans, done.nans),
        (&mut all.leaks, done.leaks),
    ] {
        *sum += n;
    }
}

#[test]
fn made_up_programs_keep_the_rule() {
    let asked_each = |limits: Limits| Limits { after: false, ..limits };
    let vertices = Limits { vertices: true, ..KEPT };
    for limits in [asked_each(PROVED), PROVED, asked_each(CLOSED), CLOSED, SUMS, asked_each(KEPT), KEPT, vertices] {
        let (mut all, mut runs, mut refused) = (Stopped::default(), Runs::default(), 0);
        for seed in 1..=400 {
            let m = made_up(seed);
            m.well_formed().unwrap_or_else(|e| panic!("program {seed} as made: {e}"));
            let who = || format!("program {seed}, {limits:?}");
            let mut new = m.clone();
            let Ok(done) = new.finite_sources(limits) else {
                refused += 1;
                assert_eq!(new.write(), m.write(), "refused, it is what it was");
                continue;
            };
            new.well_formed().unwrap_or_else(|e| panic!("{}: {e}", who()));
            let did = hold(&m, &new, limits, 1..=12).unwrap_or_else(|e| panic!("{}: {e}", who()));
            (runs.ran, runs.same) = (runs.ran + did.ran, runs.same + did.same);
            add_up(&mut all, &done);
        }
        println!("{limits:?}: {all:?}; {runs:?}; {refused} refused");
        // (what a loop in a loop holds may take longer to settle than is waited for)
        assert!(refused < 10, "{refused} refused");
        // (the test is worth nothing where the pass finds nothing to do)
        let plain = if limits.vertices { all.plain == 0 } else { all.plain > 1000 };
        assert!(plain && all.one > 100, "{all:?}");
        // (in most runs of the others something that is stopped had to be)
        let same = if limits.trust == Trust::Nothing { 700 } else { 20 };
        assert!(runs.ran > 3500 && runs.same > same, "{runs:?}");
        let closed = limits.trust != Trust::Nothing;
        assert_eq!((all.after > 0, all.sources > 100, all.nans > 0), (limits.after, closed, closed && !limits.nans), "{all:?}");
    }
}

/// The programs of the folder `LARP_TEST_SHADERS` (containers as the title brings them), as a host
/// of 32-lane waves that is not AMD translates them: each is rewritten, run against itself on
/// made-up inputs (`LARP_TEST_FINITE_SEEDS`, 6), and translated with the switch on and off,
/// validated where `dxil.dll` is. `LARP_TEST_FINITE_WORDS`: the words of the switch (`todos`).
/// `LARP_TEST_FINITE_OUT=<folder>`: the containers made, in `off` and `on`. The files:
/// `LARP_TEST_FINITE_ONLY=<text>`, those whose names hold it, and `LARP_TEST_FINITE_LIST=<file>`,
/// those whose names begin with one of its lines. `LARP_TEST_FINITE_KEEP=<file>`: a copy of this
/// very test program is left there first. `LARP_TEST_FINITE_WAIT=<file>`: it stands still while
/// that file is there. `LARP_TEST_FINITE_THREADS` (8). Says per program what was done.
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_SHADERS"]
fn the_finite_sources_of_a_folder() {
    use crate::emit::{validator::Validator, with_finite_sources};
    let var = |name: &str| std::env::var(name).ok();
    if let Some(to) = var("LARP_TEST_FINITE_KEEP") {
        std::fs::copy(std::env::current_exe().expect("a program"), to).expect("its copy");
    }
    let Some(dir) = var("LARP_TEST_SHADERS") else { return };
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    crate::emit::set_host_native_fp16(true);
    crate::emit::sites::trace_on_host(true);
    let wait = var("LARP_TEST_FINITE_WAIT");
    let list: Option<Vec<String>> = var("LARP_TEST_FINITE_LIST")
        .map(|p| std::fs::read_to_string(p).expect("the list").split_whitespace().map(str::to_owned).collect());
    let only = var("LARP_TEST_FINITE_ONLY").unwrap_or_default();
    let out = var("LARP_TEST_FINITE_OUT");
    let seeds: u64 = var("LARP_TEST_FINITE_SEEDS").and_then(|v| v.parse().ok()).unwrap_or(6);
    let words = format!("todos {}", var("LARP_TEST_FINITE_WORDS").unwrap_or_default());
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.retain(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // (the folder may hold what an earlier translator made of them)
        let named = list.as_ref().is_none_or(|l| l.iter().any(|h| name.starts_with(h.as_str())));
        p.is_file() && !name.ends_with(".dxil") && name.contains(&only) && named
    });
    files.sort();
    if let Some(out) = &out {
        for what in ["off", "on"] {
            std::fs::create_dir_all(format!("{out}/{what}")).expect("the folder for the containers");
        }
    }
    let translated = |bytes: &[u8], words: &str| {
        SEEN.set(Some(Vec::new()));
        let began = std::time::Instant::now();
        let made = with_finite_sources(words, || crate::emit::translate(bytes));
        (made, SEEN.take().unwrap_or_default(), began.elapsed())
    };

    #[derive(Default)]
    struct Sum {
        programs: u32,
        changed: u32,
        runs: Runs,
        not_run: u32,
        invalid: u32,
        done: Stopped,
        took: std::time::Duration,
        whole: std::time::Duration,
        wrong: Vec<String>,
    }
    let sum = Mutex::new(Sum::default());
    let next = AtomicUsize::new(0);
    let work = || {
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        while let Some(path) = files.get(next.fetch_add(1, Relaxed)) {
            while wait.as_ref().is_some_and(|w| std::path::Path::new(w).exists()) {
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let Ok(bytes) = std::fs::read(path) else { continue };
            let (Ok(before), _, whole) = translated(&bytes, "0") else { continue };
            let (after, seen, _) = translated(&bytes, &words);
            let mut wrong: Vec<String> = Vec::new();
            let (Ok(after), Some((m, limits))) = (after, seen.into_iter().last()) else {
                sum.lock().unwrap().wrong.push(format!("{name}: not translated with the switch on"));
                continue;
            };
            let mut new = m.clone();
            let began = std::time::Instant::now();
            let done = match new.finite_sources(limits) {
                Ok(done) => done,
                Err(e) => {
                    sum.lock().unwrap().wrong.push(format!("{name}: {e}"));
                    continue;
                }
            };
            let took = began.elapsed();
            let runs = hold(&m, &new, limits, 1..=seeds).unwrap_or_else(|e| {
                wrong.push(format!("{name}: {e}"));
                Runs::default()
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
                let hash = name.split('.').next().unwrap_or(&name);
                for (what, made) in [("off", &before), ("on", &after)] {
                    std::fs::write(format!("{out}/{what}/{hash}.dxil"), &made.dxil).expect("the folder for the containers");
                }
            }
            println!(
                "{name}: {:?}: {done:?}; {runs:?} of {seeds}; {} bytes, were {}; {:.2} of {:.1} ms",
                before.stage,
                after.dxil.len(),
                before.dxil.len(),
                took.as_secs_f64() * 1e3,
                whole.as_secs_f64() * 1e3
            );
            let mut sum = sum.lock().unwrap();
            sum.programs += 1;
            sum.changed += u32::from(done.sources + done.plain + done.one + done.after > 0);
            (sum.runs.ran, sum.runs.same) = (sum.runs.ran + runs.ran, sum.runs.same + runs.same);
            sum.not_run += u32::from(runs.ran == 0);
            sum.invalid += invalid;
            sum.took += took;
            sum.whole += whole;
            add_up(&mut sum.done, &done);
            sum.wrong.extend(wrong);
        }
    };
    let threads = var("LARP_TEST_FINITE_THREADS").and_then(|v| v.parse().ok()).unwrap_or(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            // (a translation goes deep into the program's structure)
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).expect("a thread");
        }
    });
    let sum = sum.into_inner().unwrap();
    println!(
        "{words}: {} programs, {} changed: {:?}; {:?}, {} programs not run to the end; {} not valid; {} wrong; the pass took {:.0} ms \
         of the {:.0} ms the translations without it did",
        sum.programs,
        sum.changed,
        sum.done,
        sum.runs,
        sum.not_run,
        sum.invalid,
        sum.wrong.len(),
        sum.took.as_secs_f64() * 1e3,
        sum.whole.as_secs_f64() * 1e3
    );
    for w in &sum.wrong {
        println!("WRONG {w}");
    }
    assert!(sum.programs > 0, "no program in the folder");
    assert!(sum.wrong.is_empty(), "{} wrong", sum.wrong.len());
}
