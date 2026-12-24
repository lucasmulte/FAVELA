//! Tests of the fold's jam ([`super`]): programs of every shape it takes, and the title's own,
//! run on a model of host waves of 32 lanes as they are, folded, jammed, and jammed and folded.
//! What each leaves in the mesh outputs must be the same, and nothing may be read (nor divided)
//! that the program as it is does not. Not among `crate::sources()`: editing a test keeps the
//! kept translations.

use std::collections::{BTreeMap, BTreeSet};

use super::super::{Attr, Cast, Const};
use super::*;

// ---- the model ----

/// The steps (blocks run) after which a wave is given up: a loop on made-up numbers.
const LIMIT: u32 = 30_000;

/// A place of the mesh outputs: the call's code and what says where (signature, row, column,
/// vertex), or the primitive, or nothing (the counts).
pub(in crate::emit::bitcode) type Place = (i64, Vec<u64>);

/// What was written to a place: the value there at the end, and each thread's last.
#[derive(Debug, Default, Clone)]
pub(in crate::emit::bitcode) struct Written {
    pub(in crate::emit::bitcode) last: Vec<u64>,
    by: BTreeMap<u32, Vec<u64>>,
}

/// What a group leaves.
#[derive(Debug, Default)]
pub(in crate::emit::bitcode) struct Left {
    pub(in crate::emit::bitcode) outs: BTreeMap<Place, Written>,
    /// Every read, descriptor and division by zero: a digest of what and where.
    pub(in crate::emit::bitcode) touched: BTreeSet<u64>,
    /// Memory reads run, once per wave each.
    pub(in crate::emit::bitcode) reads: u64,
    /// The slowest wave's time on a plain clock ([`Wave::spend`]), and the instructions run.
    pub(in crate::emit::bitcode) time: u64,
    pub(in crate::emit::bitcode) run: u64,
}

fn mix(a: u64, b: u64) -> u64 {
    let mut x = (a ^ b.rotate_left(29)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ (x >> 27)
}

fn low(bits: u32) -> u64 {
    if bits >= 64 { u64::MAX } else { (1 << bits) - 1 }
}

fn wide(bits: u32, x: u64) -> i64 {
    if bits >= 64 { x as i64 } else { ((x << (64 - bits)) as i64) >> (64 - bits) }
}

fn f(x: u64) -> f32 {
    f32::from_bits(x as u32)
}

fn b(x: f32) -> u64 {
    u64::from(if x.is_nan() { 0x7FC0_0000 } else { x.to_bits() })
}

/// One wave of 32 lanes: its lanes run together while they go the same way; where they part,
/// one side runs and then the other, and they are together again where the ways meet.
struct Wave<'a> {
    m: &'a Module,
    meet: &'a [usize],
    fx: &'a [opt::Effect],
    seed: u64,
    /// The first thread of the wave.
    base: u32,
    vals: Vec<[u64; 32]>,
    from: [usize; 32],
    steps: u32,
    left: &'a mut Left,
    /// The clock: when the block under way began, the instructions given out since, and when
    /// each value is there.
    now: u64,
    given: u64,
    there: Vec<u64>,
}

/// How long a memory read, a constant buffer's row and any other instruction take on that clock.
const READ: u64 = 600;
const ROW: u64 = 60;
const PLAIN: u64 = 5;

fn lanes(mask: u32) -> impl Iterator<Item = usize> {
    (0..32).filter(move |l| mask >> l & 1 != 0)
}

impl Wave<'_> {
    fn when(&self, v: V) -> u64 {
        if let V::Inst(i) = v { self.there[i as usize] } else { 0 }
    }

    /// Instruction `i` on the clock: one is given out at a time, each starts once what it takes
    /// is there (in any order within its block, as a compiler would have them), and a block ends
    /// when its branch is decided. A wave alone on its processor: what waits is seen, what
    /// crowds is not.
    fn spend(&mut self, i: u32) {
        let op = &self.m.insts[i as usize].op;
        let mut from = self.now;
        for_each_operand(op, |v| from = from.max(self.when(v)));
        let long = match op {
            Op::Call(func, _) if self.fx[*func as usize] == opt::Effect::Reads => READ,
            Op::Call(func, _) if self.m.funcs[*func as usize].name.contains("cbufferLoad") => ROW,
            Op::Extract(..) => 0,
            _ => PLAIN,
        };
        self.there[i as usize] = from + long;
        self.given += u64::from(!matches!(op, Op::Extract(..)));
        self.left.time = self.left.time.max(from + long).max(self.now + self.given);
        self.left.run += 1;
    }

    fn constant(&self, c: u32) -> u64 {
        let (ty, c) = &self.m.consts[c as usize];
        match c {
            Const::Int(x) => *x as u64 & low(self.m.int_bits(*ty).unwrap_or(64)),
            Const::Half(x) => u64::from(*x),
            Const::Float(x) => u64::from(*x),
            Const::Undef => 0x0BAD_BAD0_0BAD_BAD1 & low(self.m.int_bits(*ty).unwrap_or(32)),
            Const::Aggregate(ids) => ids.iter().fold(7, |h, &i| mix(h, self.constant(i))),
        }
    }

    fn val(&self, v: V, lane: usize) -> u64 {
        match v {
            V::Inst(i) => self.vals[i as usize][lane],
            V::Const(c) => self.constant(c),
            V::Global(g) => 1 << 63 | u64::from(g) << 32,
            V::Func(_) => 0,
        }
    }

    /// A made-up value of type `ty` out of `h`: small numbers more often than not.
    fn made_up(&self, h: u64, ty: Ty) -> u64 {
        match &self.m.types[ty.0 as usize] {
            TypeDef::Int(bits) => {
                let x = h >> 8;
                low(*bits)
                    & match h & 15 {
                        0..=3 => x & 1,
                        4..=8 => x & 7,
                        9..=11 => x & 63,
                        12 => x & 0xFFF,
                        13 => 0x8000_0000 | x & 0xFF,
                        _ => x,
                    }
            }
            TypeDef::Float => b(match h & 7 {
                0 => 0.0,
                1 => 1.0,
                2 => -1.0,
                _ => ((h >> 8) as i16 as f32) / 256.0,
            }),
            TypeDef::Half => [0, 0x3C00, 0xBC00, 0x4000][(h & 3) as usize],
            _ => h,
        }
    }

    /// Runs the lanes of `mask` from block `at` to `stop`; false when it takes too long.
    fn go(&mut self, mut at: usize, mask: u32, stop: usize) -> bool {
        while at != stop {
            self.steps += 1;
            if self.steps > LIMIT {
                return false;
            }
            let blk = &self.m.blocks[at];
            let joined: Vec<[u64; 32]> = blk
                .phis
                .iter()
                .map(|&p| {
                    let Op::Phi(inc) = &self.m.insts[p as usize].op else { panic!("%{p} is no join") };
                    let mut now = [0; 32];
                    for l in lanes(mask) {
                        let v = inc.iter().find(|x| x.1 == self.from[l]).expect("a value for the edge taken");
                        now[l] = self.val(v.0, l);
                    }
                    now
                })
                .collect();
            let mut whens = Vec::with_capacity(blk.phis.len());
            for &p in &blk.phis {
                let Op::Phi(inc) = &self.m.insts[p as usize].op else { unreachable!() };
                whens.push(inc.iter().filter(|x| lanes(mask).any(|l| self.from[l] == x.1)).map(|x| self.when(x.0)).max().unwrap_or(0));
            }
            for ((&p, now), when) in blk.phis.iter().zip(joined).zip(whens) {
                self.there[p as usize] = when;
                for l in lanes(mask) {
                    self.vals[p as usize][l] = now[l];
                }
            }
            for &i in &blk.body {
                self.inst(i, mask);
                self.spend(i);
            }
            self.now += self.given;
            self.given = 0;
            if let Some(Term::CondBr(c, ..)) = blk.term {
                self.now = self.now.max(self.when(c));
            }
            for l in lanes(mask) {
                self.from[l] = at;
            }
            at = match blk.term.expect("a block ends") {
                Term::Ret => return true,
                Term::Br(t) => t,
                Term::CondBr(c, t, f) => {
                    let on = lanes(mask).filter(|&l| self.val(c, l) & 1 != 0).fold(0, |m, l| m | 1u32 << l);
                    if on == mask {
                        t
                    } else if on == 0 {
                        f
                    } else {
                        let meet = self.meet[at];
                        if !self.go(t, on, meet) || !self.go(f, mask & !on, meet) {
                            return false;
                        }
                        if meet >= self.m.blocks.len() {
                            return true;
                        }
                        meet
                    }
                }
            };
        }
        true
    }

    fn touch(&mut self, h: u64) {
        self.left.touched.insert(h);
    }

    fn put(&mut self, place: Place, value: Vec<u64>, lane: usize) {
        let w = self.left.outs.entry(place).or_default();
        w.last = value.clone();
        w.by.insert(self.base + lane as u32, value);
    }

    fn inst(&mut self, i: u32, mask: u32) {
        let m = self.m;
        let Inst { ty, op, .. } = &m.insts[i as usize];
        let ty = *ty;
        let bits = m.int_bits(ty);
        let float = m.types[ty.0 as usize] == TypeDef::Float;
        if let Op::Call(func, args) = op {
            return self.call(i, ty, *func, args, mask);
        }
        for l in lanes(mask) {
            let v = |x: V| self.val(x, l);
            let mut zero = None;
            let r = match op {
                Op::Bin(op, x, y) if float => {
                    let (x, y) = (f(v(*x)), f(v(*y)));
                    b(match *op as u8 {
                        0 => x + y,
                        1 => x - y,
                        2 => x * y,
                        4 => x / y,
                        _ => x % y,
                    })
                }
                Op::Bin(op, x, y) => {
                    let (x, y) = (v(*x), v(*y));
                    let Some(bits) = bits else {
                        self.vals[i as usize][l] = mix(mix(*op as u64, x), y);
                        continue;
                    };
                    let (sx, sy) = (wide(bits, x), wide(bits, y));
                    low(bits)
                        & match op {
                            Bin::Add => x.wrapping_add(y),
                            Bin::Sub => x.wrapping_sub(y),
                            Bin::Mul => x.wrapping_mul(y),
                            Bin::And => x & y,
                            Bin::Or => x | y,
                            Bin::Xor => x ^ y,
                            Bin::Shl => x << (y % u64::from(bits)),
                            Bin::LShr => x >> (y % u64::from(bits)),
                            Bin::AShr => (sx >> (y % u64::from(bits))) as u64,
                            Bin::UDiv | Bin::SDiv | Bin::URem if y == 0 => {
                                zero = Some(mix(0xD1, x));
                                0
                            }
                            Bin::UDiv => x / y,
                            Bin::URem => x % y,
                            Bin::SDiv => sx.wrapping_div(sy) as u64,
                        }
                }
                Op::Cast(op, x) => {
                    let from = m.type_of(*x);
                    let x = v(*x);
                    let small = m.int_bits(from).unwrap_or(32);
                    let r = match op {
                        Cast::Trunc | Cast::ZExt | Cast::Bitcast => x,
                        Cast::SExt => wide(small, x) as u64,
                        Cast::FpToUi if m.types[from.0 as usize] == TypeDef::Float => u64::from(f(x) as u32),
                        Cast::FpToSi if m.types[from.0 as usize] == TypeDef::Float => f(x) as i32 as u64,
                        Cast::UiToFp if float => b(x as f32),
                        Cast::SiToFp if float => b(wide(small, x) as f32),
                        _ => mix(*op as u64, x),
                    };
                    r & low(bits.unwrap_or(if float { 32 } else { 64 }))
                }
                Op::Cmp(p, x, y) => {
                    let ty = m.type_of(*x);
                    let (x, y) = (v(*x), v(*y));
                    u64::from(if *p < 16 {
                        let (x, y) = if m.types[ty.0 as usize] == TypeDef::Float { (f(x), f(y)) } else { (x as f32, y as f32) };
                        let order = match x.partial_cmp(&y) {
                            None => 8,
                            Some(std::cmp::Ordering::Equal) => 1,
                            Some(std::cmp::Ordering::Greater) => 2,
                            Some(std::cmp::Ordering::Less) => 4,
                        };
                        *p & order != 0
                    } else {
                        let bits = m.int_bits(ty).unwrap_or(64);
                        let (sx, sy) = (wide(bits, x), wide(bits, y));
                        match *p {
                            32 => x == y,
                            33 => x != y,
                            34 => x > y,
                            35 => x >= y,
                            36 => x < y,
                            37 => x <= y,
                            38 => sx > sy,
                            39 => sx >= sy,
                            40 => sx < sy,
                            _ => sx <= sy,
                        }
                    })
                }
                Op::Select(c, x, y) => {
                    if v(*c) & 1 != 0 {
                        v(*x)
                    } else {
                        v(*y)
                    }
                }
                Op::Extract(x, k) => {
                    let h = mix(v(*x), u64::from(*k) + 1);
                    self.made_up(h, ty)
                }
                Op::Gep(_, p, at) => {
                    let at = at.last().map_or(0, |&k| v(k) & 0xFFFF_FFFF);
                    v(*p).wrapping_add(at)
                }
                Op::Load(p) => {
                    let p = v(*p);
                    zero = Some(mix(0x10AD, p));
                    let (table, at) = ((p >> 32) as u32 & 0x7FFF_FFFF, p as u32 as usize);
                    let init = m.globals.get(table as usize).and_then(|g| g.init);
                    let row = init.and_then(|k| match &m.consts[k as usize].1 {
                        Const::Aggregate(ids) => ids.get(at).copied(),
                        _ => None,
                    });
                    match row {
                        Some(k) => self.constant(k),
                        None => {
                            zero = Some(mix(0xF00D, p));
                            self.made_up(p, ty)
                        }
                    }
                }
                _ => panic!("%{i}: {op:?} in a mesh program"),
            };
            if let Some(h) = zero {
                self.touch(h);
            }
            self.vals[i as usize][l] = r;
        }
    }

    fn call(&mut self, i: u32, ty: Ty, func: u32, args: &[V], mask: u32) {
        let m = self.m;
        let name = m.funcs[func as usize].name.as_str();
        let short = name.strip_prefix("dx.op.").unwrap_or(name);
        let code = m.dx_code(i).unwrap_or(-1);
        let first = mask.trailing_zeros() as usize;
        let reads = self.fx[func as usize] == opt::Effect::Reads;
        self.left.reads += u64::from(reads);
        // (more than arithmetic on numbers: a descriptor, a constant buffer)
        let views = !m.plain_number(ty) || args.iter().any(|&a| !m.plain_number(m.type_of(a)));
        let what = name.bytes().fold(self.seed, |h, c| mix(h, u64::from(c)));
        for l in lanes(mask) {
            let a: Vec<u64> = args.iter().map(|&x| self.val(x, l)).collect();
            let (x, y, z) = (
                a.get(1).copied().unwrap_or(0) as u32,
                a.get(2).copied().unwrap_or(0) as u32,
                a.get(3).copied().unwrap_or(0) as u32,
            );
            let r = match code {
                FLAT_THREAD_ID | THREAD_ID_IN_GROUP => u64::from(self.base) + l as u64,
                FIRST_LANE => self.val(args[1], first),
                COUNTS => {
                    self.put((code, vec![]), a[1..].to_vec(), l);
                    0
                }
                INDICES => {
                    self.put((code, vec![a[1]]), a[2..].to_vec(), l);
                    0
                }
                _ if short.starts_with("storeVertexOutput") || short.starts_with("storePrimitiveOutput") => {
                    self.put((code, vec![a[1], a[2], a[3], a[5]]), vec![a[4]], l);
                    0
                }
                124..=127 => a[1],
                37 => (x as i32).max(y as i32) as u32 as u64,
                38 => (x as i32).min(y as i32) as u32 as u64,
                39 => u64::from(x.max(y)),
                40 => u64::from(x.min(y)),
                48 | 49 => u64::from(x.wrapping_mul(y).wrapping_add(z)),
                31 => u64::from(x.count_ones()),
                52 => {
                    // (width, offset, value)
                    let (w, o) = (x & 31, y & 31);
                    u64::from(z >> o) & if w == 0 { 0 } else { low(w) }
                }
                35 => b(f(a[1]).max(f(a[2]))),
                36 => b(f(a[1]).min(f(a[2]))),
                6 => b(f(a[1]).abs()),
                46 => b(f(a[1]) * f(a[2]) + f(a[3])),
                _ => {
                    assert!(
                        matches!(self.fx[func as usize], opt::Effect::Reads | opt::Effect::Pure),
                        "a call of {name} in a mesh program"
                    );
                    let h = a.iter().fold(what, |h, &x| mix(h, x));
                    if reads || views {
                        self.touch(h);
                    }
                    self.made_up(h, ty)
                }
            };
            self.vals[i as usize][l] = r;
        }
    }
}

/// The instructions that take a value nothing gave: the validator has them in joins only.
pub(in crate::emit::bitcode) fn take_nothing(m: &Module) -> usize {
    let mut n = 0;
    for i in m.blocks.iter().flat_map(|b| &b.body) {
        for_each_operand(&m.insts[*i as usize].op, |v| n += usize::from(m.is_undef(v)));
    }
    n
}

/// Where the ways out of each block meet (the blocks' number for none).
fn meets(m: &Module) -> Vec<usize> {
    let n = m.blocks.len();
    let reached = m.reached();
    let mut back: Vec<Vec<usize>> = vec![Vec::new(); n + 1];
    for b in (0..n).filter(|&b| reached[b]) {
        let to = successors(m.blocks[b].term);
        if to.is_empty() {
            back[n].push(b);
        }
        for &t in to.iter() {
            back[t].push(b);
        }
    }
    pairs::idoms(&back, n)
}

/// Runs a group of `threads` threads of `m`, wave by wave; none when a wave takes too long.
pub(in crate::emit::bitcode) fn run(m: &Module, threads: u32, seed: u64) -> Option<Left> {
    let (meet, fx) = (meets(m), m.effects());
    let mut left = Left::default();
    for w in 0..threads / 32 {
        let mut wave = Wave {
            m,
            meet: &meet,
            fx: &fx,
            seed,
            base: w * 32,
            vals: vec![[0; 32]; m.insts.len()],
            from: [usize::MAX; 32],
            steps: 0,
            left: &mut left,
            now: 0,
            given: 0,
            there: vec![0; m.insts.len()],
        };
        if !wave.go(0, u32::MAX, usize::MAX) {
            return None;
        }
    }
    Some(left)
}

/// Whether `got` leaves what `want` does: every place written and no other, each with what the
/// program as it is leaves there (any of the threads' last, where several wrote it), and nothing
/// touched that it does not touch.
pub(in crate::emit::bitcode) fn same(want: &Left, got: &Left) -> Result<(), String> {
    for (place, w) in &want.outs {
        let Some(g) = got.outs.get(place) else {
            return Err(format!("{place:?} is not written"));
        };
        if !w.by.values().any(|v| *v == g.last) {
            return Err(format!("{place:?} holds {:x?}, not {:x?}", g.last, w.last));
        }
    }
    if let Some((place, g)) = got.outs.iter().find(|x| !want.outs.contains_key(x.0)) {
        return Err(format!("{place:?} is written ({:x?})", g.last));
    }
    let more = got.touched.difference(&want.touched).count();
    if more > 0 {
        return Err(format!("{more} reads (or divisions by zero) of its own"));
    }
    Ok(())
}

// ---- programs ----

pub(in crate::emit::bitcode) struct Fns {
    out: V,
    prim: V,
    indices: V,
    raw: V,
    cb: V,
    wave: V,
    binary: V,
    heap: V,
    annotate: V,
    props: V,
    pub(in crate::emit::bitcode) user: V,
    table: V,
}

/// Makes programs block by block. A block several ways lead to has a join for every register;
/// their values are named at the end, from what the registers hold on each way in.
pub(in crate::emit::bitcode) struct Gen {
    pub(in crate::emit::bitcode) m: Module,
    pub(in crate::emit::bitcode) f: Fns,
    rng: u64,
    pub(in crate::emit::bitcode) regs: Vec<V>,
    pub(in crate::emit::bitcode) cur: usize,
    pub(in crate::emit::bitcode) tid: V,
    /// Descriptors made in blocks every way to here passes.
    pub(in crate::emit::bitcode) views: Vec<V>,
    joins: HashMap<usize, Vec<V>>,
    edges: Vec<(usize, usize, Vec<V>)>,
    /// The loops around: where the next turn starts and where they are left to.
    loops: Vec<(usize, usize)>,
    rows: u32,
    /// Whether every thread of the wave is surely here together.
    together: bool,
    /// How often (of 8) a first-lane read is made where the threads may not be together.
    first_apart: u64,
}

fn declare(m: &mut Module, name: &str, ret: Ty, params: Vec<Ty>, attr: Attr) -> V {
    let fty = m.func_ty(ret, params);
    m.ptr(fty);
    m.function(name, fty, Some(attr), false)
}

impl Gen {
    pub(in crate::emit::bitcode) fn new(seed: u64, threads: u32, first_apart: u64) -> Self {
        let mut m = Module::default();
        let (i32t, i1t, i8t, void) = (m.int(32), m.int(1), m.int(8), m.void());
        let handle = m.named_struct("dx.types.Handle", vec![i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let row_ty = m.named_struct("dx.types.CBufRet.i32", vec![i32t; 4]);
        let read_ty = m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        let tid = declare(&mut m, "dx.op.flattenedThreadIdInGroup.i32", i32t, vec![i32t], Attr::ReadNone);
        let counts = declare(&mut m, "dx.op.setMeshOutputCounts", void, vec![i32t; 3], Attr::NoUnwind);
        let mut out_params = vec![i32t; 6];
        out_params[3] = i8t;
        let out = declare(&mut m, "dx.op.storeVertexOutput.i32", void, out_params.clone(), Attr::NoUnwind);
        let prim = declare(&mut m, "dx.op.storePrimitiveOutput.i32", void, out_params, Attr::NoUnwind);
        let indices = declare(&mut m, "dx.op.emitIndices", void, vec![i32t; 5], Attr::NoUnwind);
        let raw = declare(&mut m, "dx.op.rawBufferLoad.i32", read_ty, vec![i32t, handle, i32t, i32t, i8t, i32t], Attr::ReadOnly);
        let cb = declare(&mut m, "dx.op.cbufferLoadLegacy.i32", row_ty, vec![i32t, handle, i32t], Attr::ReadOnly);
        let wave = declare(&mut m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t, i32t], Attr::NoUnwind);
        let binary = declare(&mut m, "dx.op.binary.i32", i32t, vec![i32t; 3], Attr::ReadNone);
        let heap = declare(&mut m, "dx.op.createHandleFromHeap", handle, vec![i32t, i32t, i1t, i1t], Attr::ReadNone);
        let annotate = declare(&mut m, "dx.op.annotateHandle", handle, vec![i32t, handle, props_ty], Attr::ReadNone);
        let (k0, k13) = (m.i32(0), m.i32(13));
        let props = m.aggregate(props_ty, &[k13, k0]);
        let words: Vec<V> = (0..8u32).map(|n| m.i32(n * 37 + 5)).collect();
        let words_ty = m.array(8, i32t);
        let words = m.aggregate(words_ty, &words);
        let table = m.constant_global("words", words);
        let (k218, k5, k216, no) = (m.i32(218), m.i32(5), m.i32(216), m.bool(false));
        let made = m.call(b, heap, vec![k218, k5, no, no]);
        let user = m.call(b, annotate, vec![k216, made, props]);
        let (k168, kn, k96) = (m.i32(168), m.i32(threads), m.i32(96));
        m.call(b, counts, vec![k168, kn, kn]);
        let id = m.call(b, tid, vec![k96]);
        let f = Fns { out, prim, indices, raw, cb, wave, binary, heap, annotate, props, user, table };
        let mut g = Self {
            m,
            f,
            rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            regs: vec![id],
            cur: b,
            tid: id,
            views: Vec::new(),
            joins: HashMap::new(),
            edges: Vec::new(),
            loops: Vec::new(),
            rows: 0,
            together: true,
            first_apart,
        };
        for r in 0..4 {
            let v = g.row(r);
            g.regs.push(v);
        }
        let k3 = g.m.i32(3);
        let v = g.m.bin(b, Bin::Mul, id, k3);
        g.regs.push(v);
        g
    }

    pub(in crate::emit::bitcode) fn next(&mut self, n: u64) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) % n
    }
    fn reg(&mut self) -> V {
        let n = self.next(self.regs.len() as u64) as usize;
        self.regs[n]
    }
    fn value(&mut self) -> V {
        if self.next(4) == 0 {
            let k = [0, 1, 5, 31, 64, u32::MAX, 0x8000_0000, 0x7F_FFFF][self.next(8) as usize];
            self.m.i32(k)
        } else {
            self.reg()
        }
    }
    pub(in crate::emit::bitcode) fn set(&mut self, v: V) {
        let n = self.next(self.regs.len() as u64) as usize;
        self.regs[n] = v;
    }
    pub(in crate::emit::bitcode) fn umin(&mut self, a: V, k: u32) -> V {
        let (op, k) = (self.m.i32(40), self.m.i32(k));
        self.m.call(self.cur, self.f.binary, vec![op, a, k])
    }
    pub(in crate::emit::bitcode) fn row(&mut self, r: u32) -> V {
        let (op, r) = (self.m.i32(59), self.m.i32(r));
        let got = self.m.call(self.cur, self.f.cb, vec![op, self.f.user, r]);
        self.m.extract(self.cur, got, 0)
    }
    pub(in crate::emit::bitcode) fn view(&mut self, at: V) -> V {
        let at = self.umin(at, 999);
        let (k218, k216, no) = (self.m.i32(218), self.m.i32(216), self.m.bool(false));
        let made = self.m.call(self.cur, self.f.heap, vec![k218, at, no, no]);
        self.m.call(self.cur, self.f.annotate, vec![k216, made, self.f.props])
    }
    pub(in crate::emit::bitcode) fn read(&mut self, view: V, at: V) -> V {
        let (op, z, one, four) = (self.m.i32(139), self.m.i32(0), self.m.i8(1), self.m.i32(4));
        let got = self.m.call(self.cur, self.f.raw, vec![op, view, at, z, one, four]);
        self.m.extract(self.cur, got, 0)
    }
    pub(in crate::emit::bitcode) fn first(&mut self, x: V) -> V {
        let op = self.m.i32(118);
        self.m.call(self.cur, self.f.wave, vec![op, x])
    }
    pub(in crate::emit::bitcode) fn store(&mut self, x: V) {
        let (z, z8, row, tid) = (self.m.i32(0), self.m.i8(0), self.m.i32(self.rows), self.tid);
        self.rows += 1;
        match self.next(6) {
            0 => {
                let op = self.m.i32(172);
                self.m.call(self.cur, self.f.prim, vec![op, z, row, z8, x, tid]);
            }
            1 => {
                let (op, y) = (self.m.i32(169), self.value());
                self.m.call(self.cur, self.f.indices, vec![op, tid, x, y, x]);
            }
            _ => {
                let op = self.m.i32(171);
                self.m.call(self.cur, self.f.out, vec![op, z, row, z8, x, tid]);
            }
        }
    }

    // -- control flow --

    pub(in crate::emit::bitcode) fn join(&mut self) -> usize {
        let b = self.m.new_block();
        let i32t = self.m.int(32);
        let phis = (0..self.regs.len()).map(|_| self.m.phi(b, i32t)).collect();
        self.joins.insert(b, phis);
        b
    }
    fn way(&mut self, to: usize) {
        self.edges.push((self.cur, to, self.regs.clone()));
    }
    pub(in crate::emit::bitcode) fn goto(&mut self, to: usize) {
        self.way(to);
        self.m.terminate(self.cur, Term::Br(to));
    }
    pub(in crate::emit::bitcode) fn split(&mut self, c: V, t: usize, f: usize) {
        self.way(t);
        self.way(f);
        self.m.terminate(self.cur, Term::CondBr(c, t, f));
    }
    /// Goes on in `b` (whose one way in, if it is no join, was from where the registers hold
    /// `regs`).
    pub(in crate::emit::bitcode) fn enter(&mut self, b: usize, regs: &[V]) {
        self.cur = b;
        self.regs = self.joins.get(&b).cloned().unwrap_or_else(|| regs.to_vec());
    }
    pub(in crate::emit::bitcode) fn cond(&mut self) -> V {
        let b = self.cur;
        let (x, y) = (self.reg(), self.value());
        match self.next(4) {
            0 | 1 => {
                let (k7, k) = (self.m.i32(7), self.next(8) as u32);
                let k = self.m.i32(k);
                let x = self.m.bin(b, Bin::And, x, k7);
                self.m.cmp(b, pred::IULT, x, k)
            }
            2 => {
                let (k1, k0) = (self.m.i32(1), self.m.i32(0));
                let x = self.m.bin(b, Bin::And, x, k1);
                self.m.cmp(b, pred::EQ, x, k0)
            }
            _ => {
                let p = [pred::IULT, pred::SGT, pred::NE][self.next(3) as usize];
                self.m.cmp(b, p, x, y)
            }
        }
    }
    /// A condition every thread of the wave holds alike: of a constant buffer's row, or of the
    /// first lane's value (then the two lanes of a thread may differ).
    fn alike(&mut self) -> V {
        let r = self.next(4) as u32;
        let mut x = self.row(r);
        if self.together && self.next(2) == 0 {
            let y = self.reg();
            x = self.first(y);
        }
        let (k3, k) = (self.m.i32(3), self.next(4) as u32);
        let k = self.m.i32(k);
        let x = self.m.bin(self.cur, Bin::And, x, k3);
        self.m.cmp(self.cur, pred::IULT, x, k)
    }

    /// Code in a place of its own: descriptors made there stay there.
    pub(in crate::emit::bitcode) fn inside(&mut self, together: bool, depth: u32) {
        let (views, was) = (self.views.len(), self.together);
        self.together = together;
        self.code(depth);
        self.views.truncate(views);
        self.together = was;
    }

    fn branch(&mut self, depth: u32) {
        let alike = self.next(4) == 0;
        let c = if alike { self.alike() } else { self.cond() };
        let together = self.together && alike;
        let j = self.join();
        let regs = self.regs.clone();
        let t = self.m.new_block();
        if self.next(2) == 0 {
            // if: no other side
            if self.next(2) == 0 { self.split(c, t, j) } else { self.split(c, j, t) }
            self.enter(t, &regs);
            self.inside(together, depth);
            self.goto(j);
        } else {
            let e = self.m.new_block();
            self.split(c, t, e);
            for b in [t, e] {
                self.enter(b, &regs);
                self.inside(together, depth);
                self.goto(j);
            }
        }
        self.enter(j, &regs);
    }

    /// `if (a && b) { } else { }`: the other side has two ways in.
    fn short_circuit(&mut self, depth: u32) {
        let (n, t, e, j) = (self.m.new_block(), self.m.new_block(), self.join(), self.join());
        let regs = self.regs.clone();
        let c = self.cond();
        self.split(c, n, e);
        self.enter(n, &regs);
        let c = self.cond();
        self.split(c, t, e);
        self.enter(t, &regs);
        self.inside(false, depth);
        self.goto(j);
        self.enter(e, &regs);
        if self.next(2) == 0 {
            self.inside(false, depth);
        }
        self.goto(j);
        self.enter(j, &regs);
    }

    /// Two sides that end in one tail, or go past it.
    fn shared_tail(&mut self, depth: u32) {
        let (t, e, tail, j) = (self.m.new_block(), self.m.new_block(), self.join(), self.join());
        let regs = self.regs.clone();
        let c = self.cond();
        self.split(c, t, e);
        for b in [t, e] {
            self.enter(b, &regs);
            self.inside(false, depth);
            match self.next(3) {
                0 => self.goto(tail),
                _ => {
                    let c = self.cond();
                    self.split(c, tail, j);
                }
            }
        }
        self.enter(tail, &regs);
        self.inside(false, 0);
        self.goto(j);
        self.enter(j, &regs);
    }

    /// A loop of a few turns, left at its top, at its bottom or from inside.
    pub(in crate::emit::bitcode) fn turns(&mut self, depth: u32) {
        let own = self.next(3) != 0;
        let b = self.cur;
        let k3 = self.m.i32(3);
        let most = if own {
            let x = self.reg();
            self.m.bin(b, Bin::And, x, k3)
        } else {
            let r = self.next(4) as u32;
            let x = self.row(r);
            self.m.bin(b, Bin::And, x, k3)
        };
        let i32t = self.m.int(32);
        let (views, together) = (self.views.len(), self.together);
        let (head, latch, after) = (self.join(), self.join(), self.join());
        let turn = self.m.phi(head, i32t);
        let regs = self.regs.clone();
        let entry = self.cur;
        self.goto(head);
        self.enter(head, &regs);
        self.set(turn);
        self.together = together && !own;
        self.loops.push((latch, after));
        self.code(depth);
        let c = self.m.cmp(self.cur, pred::IULT, turn, most);
        let body = self.m.new_block();
        self.split(c, body, after);
        let regs = self.regs.clone();
        self.enter(body, &regs);
        self.code(depth);
        self.goto(latch);
        self.loops.pop();
        self.enter(latch, &regs);
        let (k1, k6, k0) = (self.m.i32(1), self.m.i32(6), self.m.i32(0));
        let next = self.m.bin(latch, Bin::Add, turn, k1);
        let mut c = self.m.cmp(latch, pred::IULT, next, k6);
        if self.next(3) == 0 {
            let more = self.cond();
            c = self.m.bin(latch, Bin::And, c, more);
        }
        if self.next(2) == 0 {
            self.split(c, head, after);
        } else {
            let yes = self.m.bool(true);
            let c = self.m.bin(latch, Bin::Xor, c, yes);
            self.split(c, after, head);
        }
        self.m.set_phi(turn, vec![(k0, entry), (next, latch)]);
        self.enter(after, &regs);
        self.views.truncate(views);
        self.together = together;
    }

    /// The console's way to use a scalar register the lanes disagree on: turns that each serve
    /// the lanes whose value is the first one's.
    fn first_lane_turns(&mut self) {
        let two = self.next(2) == 0;
        let (x, y, was, coord) = (self.reg(), self.reg(), self.reg(), self.reg());
        let view = self.views.last().copied().unwrap_or(self.f.user);
        let (entry, b, out) = (self.cur, self.m.new_block(), self.m.new_block());
        self.m.terminate(entry, Term::Br(b));
        let (i32t, i64t) = (self.m.int(32), self.m.int(64));
        let (turn, kept) = (self.m.phi(b, i32t), self.m.phi(b, i32t));
        self.cur = b;
        let fx = self.first(x);
        let (all, got) = if two {
            // (the two halves of a pair compared as one number of 64 bits)
            let fy = self.first(y);
            let k32 = self.m.int_const(i64t, 32);
            let pair = |g: &mut Self, lo: V, hi: V| {
                let (lo, hi) = (g.m.cast(b, Cast::ZExt, lo, i64t), g.m.cast(b, Cast::ZExt, hi, i64t));
                let hi = g.m.bin(b, Bin::Shl, hi, k32);
                g.m.bin(b, Bin::Or, lo, hi)
            };
            let (p, q) = (pair(self, fx, fy), pair(self, x, y));
            let all = self.m.cmp(b, pred::EQ, p, q);
            let got = self.read(view, coord);
            (all, got)
        } else {
            let all = self.m.cmp(b, pred::EQ, fx, x);
            let at = self.m.bin(b, Bin::Add, fx, coord);
            let got = if self.next(2) == 0 { self.read(view, at) } else { at };
            (all, got)
        };
        let next = self.m.select(b, all, got, kept);
        let (k1, k256, k0, yes) = (self.m.i32(1), self.m.i32(256), self.m.i32(0), self.m.bool(true));
        let more = self.m.bin(b, Bin::Add, turn, k1);
        let under = self.m.cmp(b, pred::IULT, more, k256);
        let wait = self.m.bin(b, Bin::Xor, all, yes);
        let stay = self.m.bin(b, Bin::And, wait, under);
        self.m.terminate(b, Term::CondBr(stay, b, out));
        self.m.set_phi(turn, vec![(k0, entry), (more, b)]);
        self.m.set_phi(kept, vec![(was, entry), (next, b)]);
        self.cur = out;
        self.set(next);
    }

    pub(in crate::emit::bitcode) fn code(&mut self, depth: u32) {
        for _ in 0..2 + self.next(5) {
            let b = self.cur;
            match self.next(20) {
                0..=2 => {
                    let ops = [Bin::Add, Bin::Sub, Bin::Mul, Bin::Xor, Bin::And, Bin::Or, Bin::Shl, Bin::LShr, Bin::AShr];
                    let op = ops[self.next(9) as usize];
                    let (x, mut y) = (self.value(), self.value());
                    if matches!(op, Bin::Shl | Bin::LShr | Bin::AShr) {
                        let k31 = self.m.i32(31);
                        y = self.m.bin(b, Bin::And, y, k31);
                    }
                    let v = self.m.bin(b, op, x, y);
                    self.set(v);
                }
                3 => {
                    let r = self.next(4) as u32;
                    let v = self.row(r);
                    self.set(v);
                }
                4 => {
                    // a constant buffer at a row of the lane's own
                    let x = self.reg();
                    let r = self.umin(x, 15);
                    let op = self.m.i32(59);
                    let got = self.m.call(b, self.f.cb, vec![op, self.f.user, r]);
                    let v = self.m.extract(b, got, 1);
                    self.set(v);
                }
                5 => {
                    let x = self.value();
                    let v = self.view(x);
                    self.views.push(v);
                }
                6..=8 => {
                    let n = self.next(self.views.len() as u64 + 1) as usize;
                    let view = self.views.get(n).copied().unwrap_or(self.f.user);
                    let at = self.value();
                    let v = self.read(view, at);
                    self.set(v);
                }
                9 => {
                    let ok = if self.together { 8 } else { self.first_apart };
                    if self.next(8) < ok {
                        let x = self.reg();
                        let v = self.first(x);
                        self.set(v);
                    }
                }
                10 => {
                    let (c, t, e) = (self.cond(), self.value(), self.value());
                    let v = self.m.select(b, c, t, e);
                    self.set(v);
                }
                11 => {
                    // a division behind the test of what it divides by, and a table behind the
                    // test of its end
                    let (x, y) = (self.value(), self.reg());
                    let (t, j) = (self.m.new_block(), self.join());
                    let regs = self.regs.clone();
                    let (k0, k8) = (self.m.i32(0), self.m.i32(8));
                    let table = self.next(2) == 0;
                    let c = if table { self.m.cmp(b, pred::IULT, y, k8) } else { self.m.cmp(b, pred::NE, y, k0) };
                    self.split(c, t, j);
                    self.enter(t, &regs);
                    let v = if table {
                        let at = self.m.element(t, self.f.table, y);
                        self.m.load(t, at)
                    } else {
                        let op = [Bin::UDiv, Bin::URem][self.next(2) as usize];
                        self.m.bin(t, op, x, y)
                    };
                    self.set(v);
                    self.goto(j);
                    self.enter(j, &regs);
                }
                12 | 13 => {
                    let x = self.value();
                    self.store(x);
                }
                14 if depth > 0 => self.branch(depth - 1),
                15 if depth > 0 => self.short_circuit(depth - 1),
                16 if depth > 0 => self.shared_tail(depth - 1),
                17 if depth > 0 => self.turns(depth - 1),
                18 if !self.loops.is_empty() => {
                    // break or continue
                    let n = if self.next(4) == 0 { self.next(self.loops.len() as u64) as usize } else { self.loops.len() - 1 };
                    let to = if self.next(2) == 0 { self.loops[n].0 } else { self.loops[n].1 };
                    let c = self.cond();
                    let on = self.m.new_block();
                    let regs = self.regs.clone();
                    self.split(c, to, on);
                    self.enter(on, &regs);
                    self.together = false;
                }
                19 => self.first_lane_turns(),
                _ => {
                    // floating point, by way of the bits
                    let (i32t, f32t) = (self.m.int(32), self.m.float());
                    let (x, y) = (self.value(), self.value());
                    let (x, y) = (self.m.cast(b, Cast::Bitcast, x, f32t), self.m.cast(b, Cast::Bitcast, y, f32t));
                    let op = [Bin::Add, Bin::Mul, Bin::SDiv][self.next(3) as usize];
                    let v = self.m.bin(b, op, x, y);
                    let v = self.m.cast(b, Cast::Bitcast, v, i32t);
                    self.set(v);
                }
            }
        }
    }

    pub(in crate::emit::bitcode) fn finish(mut self) -> Module {
        for v in self.regs.clone() {
            self.store(v);
        }
        self.m.terminate(self.cur, Term::Ret);
        for (b, phis) in &self.joins {
            for (n, &p) in phis.iter().enumerate() {
                let inc = self.edges.iter().filter(|e| e.1 == *b).map(|e| (e.2[n], e.0)).collect();
                self.m.set_phi(p, inc);
            }
        }
        // joins no way leads to, and those of one value (the registers a branch did not touch)
        let reached = self.m.reached();
        for blk in self.m.blocks.iter_mut().zip(&reached).filter(|x| !x.1).map(|x| x.0) {
            *blk = super::super::Block { term: Some(Term::Ret), ..Default::default() };
        }
        for i in 0..self.m.insts.len() {
            if let Op::Phi(inc) = &mut self.m.insts[i].op {
                inc.retain(|x| reached[x.1]);
            }
        }
        loop {
            let mut one: Option<(u32, V)> = None;
            'find: for blk in &self.m.blocks {
                for &p in &blk.phis {
                    let Op::Phi(inc) = &self.m.insts[p as usize].op else { continue };
                    let mut other = inc.iter().map(|x| x.0).filter(|&v| v != V::Inst(p));
                    if let Some(v) = other.next()
                        && other.all(|x| x == v)
                    {
                        one = Some((p, v));
                        break 'find;
                    }
                }
            }
            let Some((p, v)) = one else { break };
            for blk in &mut self.m.blocks {
                blk.phis.retain(|&i| i != p);
                if let Some(Term::CondBr(c, ..)) = &mut blk.term
                    && *c == V::Inst(p)
                {
                    *c = v;
                }
            }
            for inst in &mut self.m.insts {
                map_operands(&mut inst.op, |x| {
                    if *x == V::Inst(p) {
                        *x = v;
                    }
                });
            }
        }
        self.m
    }
}

pub(in crate::emit::bitcode) fn program(seed: u64, threads: u32) -> Module {
    let mut g = Gen::new(seed, threads, seed % 3);
    g.code(3);
    g.code(2);
    let m = g.finish();
    if let Err(e) = m.well_formed() {
        panic!("seed {seed}: the generator made a program that is not well formed ({e})");
    }
    m
}

// ---- the tests ----

thread_local! {
    /// The programs [`check`] jammed twice.
    static FOUR: Cell<u32> = const { Cell::new(0) };
}

/// What `m`, a program of `threads` lanes, does jammed, jammed and folded, and jammed twice:
/// `seeds` of made-up memory. The jam's report, or why it was refused.
fn check(name: &str, m: &Module, threads: u32, seeds: &[u64]) -> Result<Jammed, Why> {
    let mut jam = m.clone();
    let done = match jam.jam_mesh_lanes(threads, false) {
        Ok(done) => done,
        Err(why) => {
            assert_eq!(jam.write(), m.write(), "{name}: refused, and not what it was");
            return Err(why);
        }
    };
    if let Err(e) = jam.well_formed() {
        panic!("{name}: jammed: {e}");
    }
    assert_eq!(take_nothing(&jam), 0, "{name}: jammed, it computes with a value nothing gave");
    jam.write();
    // (the ways a program of 128 lanes becomes one wave: folded, or jammed again)
    let mut one_wave: Vec<(&str, Module)> = Vec::new();
    if threads == 128 {
        let mut both = jam.clone();
        let i32t = both.int(32);
        if both.fold_mesh_wave32(2, i32t) {
            one_wave.push(("jammed and folded", both));
        }
        let mut four = jam.clone();
        if four.jam_mesh_lanes(64, false).is_ok() {
            one_wave.push(("jammed twice", four));
        }
    }
    for (how, m) in &one_wave {
        if let Err(e) = m.well_formed() {
            panic!("{name}: {how}: {e}");
        }
        assert_eq!(take_nothing(m), 0, "{name}: {how}, it computes with a value nothing gave");
        m.write();
    }
    FOUR.set(FOUR.get() + one_wave.iter().filter(|x| x.0 == "jammed twice").count() as u32);
    for &seed in seeds {
        let Some(want) = run(m, threads, seed) else { continue };
        let got = run(&jam, threads / 2, seed).unwrap_or_else(|| panic!("{name}/{seed}: jammed, it does not end"));
        if let Err(e) = same(&want, &got) {
            panic!("{name}/{seed}: jammed: {e}");
        }
        for (how, m) in &one_wave {
            let got = run(m, 32, seed).unwrap_or_else(|| panic!("{name}/{seed}: {how}, it does not end"));
            if let Err(e) = same(&want, &got) {
                panic!("{name}/{seed}: {how}: {e}");
            }
        }
    }
    Ok(done)
}

#[test]
fn random_programs_leave_the_same_outputs_jammed() {
    let mut total = Jammed::default();
    let mut refused: BTreeMap<Why, u32> = BTreeMap::new();
    let mut taken = 0;
    let programs: u64 = std::env::var("LARP_TEST_JAM_PROGRAMS").ok().and_then(|v| v.parse().ok()).unwrap_or(500);
    for seed in 1..=programs {
        let threads = if seed % 5 == 0 { 64 } else { 128 };
        let m = program(seed, threads);
        match check(&format!("seed {seed}"), &m, threads, &[seed, seed ^ 0xdead_beef]) {
            Ok(done) => {
                taken += 1;
                total.once += done.once;
                total.each += done.each;
                total.forks += done.forks;
                total.turns += done.turns;
                total.taken += done.taken;
                total.loops_once += done.loops_once;
            }
            Err(why) => *refused.entry(why).or_default() += 1,
        }
    }
    let four = FOUR.get();
    eprintln!("fold jam: {taken} of {programs} programs ({four} also twice), {total:?}; refused: {refused:?}");
    assert!(taken > 250 && four > 150, "{taken} of {programs} programs, {four} twice: {refused:?}");
    assert!(total.forks > 1000 && total.turns > 100 && total.taken > 2000 && total.loops_once > 200, "{total:?}");
}

/// `m` with its first-lane loops run once, as `Shader::finish` writes it with
/// `LARP_FIRST_LANE_ONCE=1`, and how many there were.
fn served_once(m: &Module) -> (Module, u32) {
    let mut once = m.clone();
    let gone = once.first_lane_loops_once();
    if gone > 0 {
        once.optimise(opt::FOLD | opt::DEAD);
    } else {
        assert_eq!(once.write(), m.write(), "no loop went, and it is not what it was");
    }
    (once, gone)
}

/// `LARP_FIRST_LANE_ONCE`: the same programs with their first-lane loops run once, and nothing
/// else done to them, leave the same outputs and read nothing of their own.
#[test]
fn random_programs_leave_the_same_outputs_with_their_first_lane_loops_run_once() {
    let (mut programs, mut loops, mut ran, mut fewer) = (0, 0, 0, 0u32);
    for seed in 1..=400u64 {
        let threads = if seed % 5 == 0 { 64 } else { 128 };
        let m = program(seed, threads);
        let (once, gone) = served_once(&m);
        if gone == 0 {
            continue;
        }
        (programs, loops) = (programs + 1, loops + gone);
        if let Err(e) = once.well_formed() {
            panic!("seed {seed}: {e}");
        }
        assert_eq!(take_nothing(&once), 0, "seed {seed}: it computes with a value nothing gave");
        for memory in [seed, seed ^ 0xdead_beef] {
            let Some(want) = run(&m, threads, memory) else { continue };
            let got = run(&once, threads, memory).unwrap_or_else(|| panic!("{seed}/{memory}: it does not end"));
            if let Err(e) = same(&want, &got) {
                panic!("{seed}/{memory}: {e}");
            }
            assert!(got.run <= want.run, "{seed}/{memory}: {} instructions run, {} before", got.run, want.run);
            ran += 1;
            fewer += u32::from(got.run < want.run);
        }
    }
    eprintln!("first-lane loops run once: {loops} in {programs} programs, {ran} runs compared, {fewer} of them shorter");
    assert!(programs > 100 && loops > 150 && ran > 200 && fewer > 100, "{loops} loops in {programs} programs, {ran} runs, {fewer} shorter");
}

/// The fold itself on the same programs: the model and the fold agree on what they leave (so a
/// difference above is the jam's).
#[test]
fn random_programs_leave_the_same_outputs_folded() {
    let mut folded = 0;
    for seed in 1..=400u64 {
        let m = program(seed, 128);
        let mut fold = m.clone();
        let i32t = fold.int(32);
        if !fold.fold_mesh_wave32(4, i32t) {
            continue;
        }
        folded += 1;
        for s in [seed, seed ^ 0xdead_beef] {
            let Some(want) = run(&m, 128, s) else { continue };
            let got = run(&fold, 32, s).expect("folded, it ends too");
            if let Err(e) = same(&want, &got) {
                panic!("seed {seed}/{s}: folded: {e}");
            }
        }
    }
    assert!(folded > 300, "{folded} of 400 programs fold");
}

/// A loop the two lanes of a thread leave on different turns: a sum over reads, each at the
/// place the last one gave.
fn uneven_turns() -> Module {
    let mut g = Gen::new(11, 128, 0);
    let regs = g.regs.clone();
    let (tid, i32t, entry) = (g.tid, g.m.int(32), g.cur);
    let (k0, k1, k3, k5, k7) = (g.m.i32(0), g.m.i32(1), g.m.i32(3), g.m.i32(5), g.m.i32(7));
    let which = g.m.bin(entry, Bin::LShr, tid, k5);
    let low = g.m.bin(entry, Bin::And, tid, k7);
    let most = g.m.bin(entry, Bin::Add, which, low);
    let (head, after) = (g.m.new_block(), g.m.new_block());
    g.m.terminate(entry, Term::Br(head));
    let (turn, sum) = (g.m.phi(head, i32t), g.m.phi(head, i32t));
    g.cur = head;
    let got = g.read(g.f.user, sum);
    let more = g.m.bin(head, Bin::Mul, sum, k3);
    let next_sum = g.m.bin(head, Bin::Add, more, got);
    let next = g.m.bin(head, Bin::Add, turn, k1);
    let c = g.m.cmp(head, pred::IULT, turn, most);
    g.m.terminate(head, Term::CondBr(c, head, after));
    g.m.set_phi(turn, vec![(k0, entry), (next, head)]);
    g.m.set_phi(sum, vec![(tid, entry), (next_sum, head)]);
    g.cur = after;
    g.regs = vec![next_sum, turn];
    let _ = regs;
    g.finish()
}

#[test]
fn a_lane_done_with_its_loop_waits_for_the_other() {
    let m = uneven_turns();
    let done = check("uneven turns", &m, 128, &[1, 2, 3, 4]).expect("a plain loop");
    assert_eq!((done.turns, done.forks), (1, 0), "{done:?}");
}

/// The comparison notices what the jam must not do: an idle lane reading with values of its own,
/// a lane that goes on past its last turn.
#[test]
fn a_broken_jam_is_noticed() {
    for how in [1, 2] {
        let mut noticed = 0;
        for seed in 1..=150u64 {
            let m = if how == 2 { uneven_turns() } else { program(seed, 128) };
            let mut jam = m.clone();
            BROKEN.set(how);
            let done = jam.jam_mesh_lanes(128, false);
            BROKEN.set(0);
            if done.is_err() {
                continue;
            }
            let Some(want) = run(&m, 128, seed) else { continue };
            noticed += u32::from(run(&jam, 64, seed).is_none_or(|got| same(&want, &got).is_err()));
        }
        assert!(noticed > 5, "broken way {how}: {noticed} programs of 150 told apart");
    }
}

/// Two of the reads of a straight program, one at a place of the lane's own and one at the same
/// place for every lane: the first is made for each lane, the second once; and the group of 64
/// lanes is one of 32 threads.
#[test]
fn what_no_lane_has_of_its_own_is_read_once() {
    let mut g = Gen::new(3, 64, 0);
    let (tid, user) = (g.tid, g.f.user);
    let row = g.row(2);
    let same_place = g.read(user, row);
    let own_place = g.read(user, tid);
    let v = g.m.bin(g.cur, Bin::Add, same_place, own_place);
    g.regs = vec![v];
    let m = g.finish();
    let done = check("straight", &m, 64, &[1, 2, 3]).expect("a straight program");
    assert_eq!((done.once, done.each, done.forks, done.turns), (1, 1, 0, 0), "{done:?}");
    let mut jam = m.clone();
    jam.jam_mesh_lanes(64, false).unwrap();
    let (plain, two) = (run(&m, 64, 9).unwrap().reads, run(&jam, 32, 9).unwrap().reads);
    assert_eq!((plain, two), (4, 3), "reads issued by the group's waves");
}

/// A first-lane read where the threads of the wave are not together stays refused; the program
/// is what it was.
#[test]
fn a_first_lane_read_inside_a_branch_of_the_lanes_is_refused() {
    let mut g = Gen::new(5, 128, 0);
    let regs = g.regs.clone();
    let (t, j) = (g.m.new_block(), g.join());
    let k1 = g.m.i32(1);
    let odd = g.m.bin(g.cur, Bin::And, regs[0], k1);
    let c = g.m.cmp(g.cur, pred::EQ, odd, k1);
    g.split(c, t, j);
    g.enter(t, &regs);
    let v = g.first(regs[0]);
    g.regs[1] = v;
    g.goto(j);
    g.enter(j, &regs);
    let m = g.finish();
    assert_eq!(check("first lane", &m, 128, &[1]), Err(FIRST));
}

/// 96 lanes make three passes: refused.
#[test]
fn three_passes_are_left_alone() {
    let m = program(7, 96);
    assert_eq!(check("three passes", &m, 96, &[]), Err(NOT_A_FOLD));
}

// ---- the title's programs ----

/// The programs of 128 lanes of the folder `LARP_TEST_MESH` on the model's clock, one wave each
/// way: the fold as it is and with `lean`, jammed and folded (both), and jammed twice. By how
/// many 32s of vertices or primitives the group asks for, which made-up memory decides (up to
/// `LARP_TEST_JAM_SEEDS` groups of each): `MODEL hash 32s groups`, then time, instructions and
/// reads of each form. Not a measurement: which form suits which size.
#[test]
#[ignore = "reads the title's mesh shaders from LARP_TEST_MESH"]
fn the_clock_of_a_folder() {
    use crate::emit::lower;
    let dir = std::env::var("LARP_TEST_MESH").expect("LARP_TEST_MESH: a folder of mesh containers");
    let most: u32 = std::env::var("LARP_TEST_JAM_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    let only = std::env::var("LARP_TEST_JAM_ONLY").unwrap_or_default();
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    static NONE: (bool, Vec<u64>) = (false, Vec::new());
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.contains(&only) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        lower::TEST_MESH_COUNTS_FOLD.set(Some(true));
        lower::TEST_MESH_COUNTS_LEAN.set(Some(true));
        crate::emit::TEST_MESH_FOLD_JAM.set(Some(&NONE));
        SEEN.set(Some(Vec::new()));
        let made = crate::emit::translate(&bytes);
        let seen = SEEN.take().unwrap_or_default();
        // (its own counts, or none to go by)
        let Some((m, 4, true)) = seen.into_iter().last().filter(|_| made.is_ok()) else { continue };
        let form = |jams: u32, lean: bool| {
            let mut one = m.clone();
            for n in 0..jams {
                one.jam_mesh_lanes(128 >> n, true).ok()?;
            }
            let i32t = one.int(32);
            one.fold_mesh_wave32_how(4 >> jams, i32t, true, lean).then_some(one)
        };
        let forms = [form(0, false), form(0, true), form(1, false), form(1, true), form(2, false)];
        let Some(forms) = forms.into_iter().collect::<Option<Vec<Module>>>() else {
            println!("{name}: not every form of it");
            continue;
        };
        let mut sums: BTreeMap<u64, (u32, Vec<[u64; 3]>)> = BTreeMap::new();
        for seed in 1..=400u64 {
            let Some(plain) = run(&forms[0], 32, seed) else { continue };
            let Some(asked) = plain.outs.get(&(COUNTS, vec![])) else { break };
            let size = asked.last.iter().max().copied().unwrap_or(0).min(128).div_ceil(32);
            let sum = sums.entry(size).or_insert_with(|| (0, vec![[0; 3]; forms.len()]));
            if sum.0 >= most {
                if sums.len() == 5 && sums.values().all(|s| s.0 >= most) {
                    break;
                }
                continue;
            }
            sum.0 += 1;
            for (m, s) in forms.iter().zip(&mut sum.1) {
                if let Some(left) = run(m, 32, seed) {
                    s[0] += left.time;
                    s[1] += left.run;
                    s[2] += left.reads;
                }
            }
        }
        for (size, (n, s)) in sums {
            println!("MODEL {} {size} {n} {s:?}", &name[..8.min(name.len())]);
        }
    }
}

/// The mesh programs of the folder `LARP_TEST_MESH` (containers as the title brings them), as a
/// host of 32-lane waves that is not AMD translates them: each brought to the fold is jammed,
/// run against itself on made-up memory (`LARP_TEST_JAM_SEEDS`, 3), and translated with the
/// switch on and off, validated where `dxil.dll` is. `LARP_TEST_MESH_LEAN=1`: with
/// `LARP_MESH_COUNTS_FOLD=lean`; `LARP_TEST_JAM_FOUR=1`: four lanes to a thread.
/// `LARP_TEST_JAM_OUT=<folder>`: the containers made, both ways.
/// `LARP_TEST_JAM_ONLY=<text>`: the files whose names hold it. Says per program what was done.
#[test]
#[ignore = "reads the title's mesh shaders from LARP_TEST_MESH"]
fn the_jam_of_a_folder() {
    use crate::emit::{lower, validator::Validator};
    let dir = std::env::var("LARP_TEST_MESH").expect("LARP_TEST_MESH: a folder of mesh containers");
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    let lean = std::env::var("LARP_TEST_MESH_LEAN").is_ok_and(|v| v == "1");
    let only = std::env::var("LARP_TEST_JAM_ONLY").unwrap_or_default();
    let out = std::env::var("LARP_TEST_JAM_OUT").ok();
    let seeds: u64 = std::env::var("LARP_TEST_JAM_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
    static ALL: (bool, Vec<u64>) = (true, Vec::new());
    static NONE: (bool, Vec<u64>) = (false, Vec::new());
    let translated = |bytes: &[u8], on: bool| {
        lower::TEST_MESH_COUNTS_FOLD.set(Some(lean));
        lower::TEST_MESH_COUNTS_LEAN.set(Some(lean));
        crate::emit::TEST_MESH_FOLD_JAM.set(Some(if on { &ALL } else { &NONE }));
        SEEN.set(Some(Vec::new()));
        let made = crate::emit::translate(bytes);
        crate::emit::TEST_MESH_FOLD_JAM.set(None);
        lower::TEST_MESH_COUNTS_LEAN.set(None);
        lower::TEST_MESH_COUNTS_FOLD.set(None);
        (made, SEEN.take().unwrap_or_default())
    };
    println!("the validator is {}", if validator.is_some() { "here" } else { "NOT here" });
    let four = std::env::var("LARP_TEST_JAM_FOUR").is_ok_and(|v| v == "1");
    crate::emit::TEST_MESH_FOLD_JAM_FOUR.set(Some(four));
    let (mut programs, mut brought, mut taken, mut run_short, mut invalid) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut twice = 0;
    let mut refused: BTreeMap<Why, u32> = BTreeMap::new();
    let mut wrong: Vec<String> = Vec::new();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.contains(&only) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let (Ok(off), seen) = translated(&bytes, false) else { continue };
        if off.stage != crate::native::HwStage::Ms {
            continue;
        }
        programs += 1;
        // (made again with the maxima, a program comes twice: the one that stands is the last)
        let Some((m, passes, counted)) = seen.into_iter().last() else { continue };
        brought += 1;
        let mut jam = m.clone();
        let done = match jam.jam_mesh_lanes(passes * 32, counted) {
            Ok(done) => done,
            Err(why) => {
                *refused.entry(why).or_default() += 1;
                println!("{name}: {} lanes: refused: {why}", passes * 32);
                continue;
            }
        };
        taken += 1;
        let mut threads = passes * 16;
        let mut said = format!("{} lanes: {done:?}", passes * 32);
        if four && passes == 4 {
            match jam.jam_mesh_lanes(64, counted) {
                Ok(done) => {
                    threads = 32;
                    twice += 1;
                    said.push_str(&format!(" and again {done:?}"));
                }
                Err(why) => said.push_str(&format!(" and not again: {why}")),
            }
        }
        let mut ran = 0;
        for seed in 1..=seeds {
            let Some(want) = run(&m, passes * 32, seed) else { continue };
            ran += 1;
            let Some(got) = run(&jam, threads, seed) else {
                wrong.push(format!("{name}/{seed}: jammed, it does not end"));
                continue;
            };
            // (counts of the thread's own stand only folded: the group's are the first's)
            let (mut want, mut got) = (want, got);
            if counted {
                want.outs.remove(&(COUNTS, vec![]));
                got.outs.remove(&(COUNTS, vec![]));
            }
            if let Err(e) = same(&want, &got) {
                wrong.push(format!("{name}/{seed}: {e}"));
            }
            if seed == 1 {
                said.push_str(&format!("; {} reads issued, {} jammed; {} places", want.reads, got.reads, want.outs.len()));
            }
        }
        run_short += u32::from(ran == 0);
        let (on, _) = translated(&bytes, true);
        let on = on.unwrap_or_else(|e| panic!("{name}: not translated with the switch on: {e}"));
        if on.dxil == off.dxil {
            wrong.push(format!("{name}: jammed, and the bytes of the switch off"));
        }
        if let Some(v) = validator.as_mut() {
            // (one the validator refuses as it is says nothing of the jam)
            match (v.validate(&mut off.dxil.clone()), v.validate(&mut on.dxil.clone())) {
                (Err(_), Err(_)) => said.push_str(", not valid either way"),
                (_, Err(e)) => {
                    invalid += 1;
                    said.push_str(&format!(", NOT VALID: {e}"));
                }
                _ => said.push_str(", valid"),
            }
        }
        if let Some(out) = &out {
            for (what, made) in [("off", &off), ("on", &on)] {
                std::fs::write(format!("{out}/{name}.{what}.dxil"), &made.dxil).expect("the folder for the containers");
            }
        }
        println!("{name}: {said}; {} bytes off, {} on; run {ran} of {seeds}", off.dxil.len(), on.dxil.len());
    }
    println!(
        "{programs} mesh programs, {brought} brought to the fold: {taken} jammed, {twice} of them twice ({run_short} not run to the end), refused {refused:?}; {invalid} not valid; {} wrong",
        wrong.len()
    );
    for w in &wrong {
        println!("WRONG {w}");
    }
    assert!(programs > 0, "no mesh program in the folder");
    assert!(wrong.is_empty() && invalid == 0, "{} wrong, {invalid} not valid", wrong.len());
}

/// The programs of the folder `LARP_TEST_FIRST_LANE` (containers as the title brings them, of any
/// stage), as a host of 32-lane waves that is not AMD translates them, with
/// `LARP_FIRST_LANE_ONCE` off and on (and `LARP_MESH_COUNTS_FOLD=lean`): both validated where
/// `dxil.dll` is. A program with no such loop must come out byte for byte what it was. The folded
/// meshes run both ways on made-up memory too, and on the plain clock ([`Wave::spend`]).
/// `LARP_TEST_JAM_OUT=<folder>`: the containers of the programs that changed, both ways.
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_FIRST_LANE"]
fn the_first_lane_loops_of_a_folder() {
    use crate::emit::{lower, validator::Validator};
    let dir = std::env::var("LARP_TEST_FIRST_LANE").expect("LARP_TEST_FIRST_LANE: a folder of containers");
    let out = std::env::var("LARP_TEST_JAM_OUT").ok();
    let seeds: u64 = std::env::var("LARP_TEST_JAM_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    static NONE: (bool, Vec<u64>) = (false, Vec::new());
    let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
    println!("the validator is {}", if validator.is_some() { "here" } else { "NOT here" });
    let translated = |bytes: &[u8], on: bool| {
        lower::TEST_MESH_COUNTS_FOLD.set(Some(true));
        lower::TEST_MESH_COUNTS_LEAN.set(Some(true));
        crate::emit::TEST_MESH_FOLD_JAM.set(Some(&NONE));
        SEEN.set(Some(Vec::new()));
        let before = crate::emit::first_lanes_once()[1];
        let made = crate::emit::with_first_lane_once(on, || crate::emit::translate(bytes));
        let loops = crate::emit::first_lanes_once()[1] - before;
        crate::emit::TEST_MESH_FOLD_JAM.set(None);
        lower::TEST_MESH_COUNTS_LEAN.set(None);
        lower::TEST_MESH_COUNTS_FOLD.set(None);
        (made, SEEN.take().unwrap_or_default(), loops)
    };
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    let (mut programs, mut changed, mut all_loops, mut invalid) = (0u32, 0u32, 0u64, 0u32);
    let mut wrong: Vec<String> = Vec::new();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let (Ok(off), seen_off, _) = translated(&bytes, false) else { continue };
        programs += 1;
        let (on, seen_on, loops) = translated(&bytes, true);
        let on = on.unwrap_or_else(|e| panic!("{name}: not translated with the switch on: {e}"));
        if (on.dxil != off.dxil) != (loops > 0) {
            wrong.push(format!("{name}: {loops} loops went, and the bytes are {}the same", if loops > 0 { "" } else { "not " }));
        }
        if loops == 0 {
            continue;
        }
        (changed, all_loops) = (changed + 1, all_loops + loops);
        let mut said = format!("{:?}: {loops} loops; {} bytes off, {} on", off.stage, off.dxil.len(), on.dxil.len());
        if let Some(v) = validator.as_mut() {
            match (v.validate(&mut off.dxil.clone()), v.validate(&mut on.dxil.clone())) {
                (Err(_), Err(_)) => said.push_str(", not valid either way"),
                (_, Err(e)) => {
                    invalid += 1;
                    said.push_str(&format!(", NOT VALID: {e}"));
                }
                _ => said.push_str(", valid"),
            }
        }
        // (a mesh the fold takes, as it is before it: the last one stands)
        if let (Some((a, passes, counted)), Some((b, again, _))) = (seen_off.into_iter().last(), seen_on.into_iter().last()) {
            assert_eq!(passes, again, "{name}: the same fold");
            let (mut ran, mut clock) = (0, [0u64; 6]);
            for seed in 1..=seeds {
                let Some(mut want) = run(&a, passes * 32, seed) else { continue };
                ran += 1;
                let Some(mut got) = run(&b, passes * 32, seed) else {
                    wrong.push(format!("{name}/{seed}: it does not end"));
                    continue;
                };
                // (counts of the thread's own stand only folded: the group's are the first's)
                if counted {
                    want.outs.remove(&(COUNTS, vec![]));
                    got.outs.remove(&(COUNTS, vec![]));
                }
                if let Err(e) = same(&want, &got) {
                    wrong.push(format!("{name}/{seed}: {e}"));
                }
                for (sum, n) in clock.iter_mut().zip([want.time, got.time, want.run, got.run, want.reads, got.reads]) {
                    *sum += n;
                }
            }
            said.push_str(&format!("; run {ran} of {seeds}: clock, instructions and reads off/on {clock:?}"));
        }
        if let Some(out) = &out {
            for (what, made) in [("off", &off), ("on", &on)] {
                std::fs::write(format!("{out}/{name}.{what}.dxil"), &made.dxil).expect("the folder for the containers");
            }
        }
        println!("{name}: {said}");
    }
    println!("{programs} programs, {changed} with first-lane loops ({all_loops}); {invalid} not valid; {} wrong", wrong.len());
    for w in &wrong {
        println!("WRONG {w}");
    }
    assert!(programs > 0, "no program in the folder");
    assert!(wrong.is_empty() && invalid == 0, "{} wrong, {invalid} not valid", wrong.len());
}
