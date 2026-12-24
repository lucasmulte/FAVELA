//! A DXIL module and its LLVM 3.7 bitcode, written with unabbreviated
//! records only (the format DXIL fixes; codes from LLVM's `LLVMBitCodes.h`).
//!
//! Values are symbolic while the module is built ([`V`]) and numbered when
//! it is written: functions, then constants (all at module level), then the
//! instructions of `main` in block order.

use std::collections::HashMap;

pub(crate) mod aligned;
mod banks;
pub(crate) mod finite;
pub(crate) mod helper_exit;
pub(crate) mod jam;
mod listing;
mod meetings;
pub(crate) mod once;
pub mod opt;
mod pairs;
pub(crate) mod rows;
pub(crate) mod zero_rule;

pub(crate) use banks::{Banked, Xchg};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ty(u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TypeDef {
    Void,
    Int(u32),
    Half,
    Float,
    Double,
    /// Pointee and address space.
    Ptr(Ty, u32),
    Struct(Option<String>, Vec<Ty>),
    Array(u32, Ty),
    Func(Ty, Vec<Ty>),
}

/// A value: a global variable, a function, a module constant, or an
/// instruction result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum V {
    Global(u32),
    Func(u32),
    Const(u32),
    Inst(u32),
}

/// A global variable declaration (thread-group shared memory).
#[derive(Clone)]
struct Global {
    name: String,
    ty: Ty,
    /// Its pointer type.
    ptr: Ty,
    space: u32,
    /// An internal constant with this initialiser (a constant table).
    init: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Const {
    Int(i64),
    Half(u16),
    Float(u32),
    Undef,
    Aggregate(Vec<u32>),
}

/// LLVM binary opcodes (the same codes serve the float forms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bin {
    Add = 0,
    Sub = 1,
    Mul = 2,
    UDiv = 3,
    SDiv = 4,
    URem = 5,
    Shl = 7,
    LShr = 8,
    AShr = 9,
    And = 10,
    Or = 11,
    Xor = 12,
}

/// `atomicrmw` operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rmw {
    Xchg = 0,
    Add = 1,
    Sub = 2,
    And = 3,
    Or = 5,
    Xor = 6,
    Max = 7,
    Min = 8,
    UMax = 9,
    UMin = 10,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cast {
    Trunc = 0,
    ZExt = 1,
    SExt = 2,
    FpToUi = 3,
    FpToSi = 4,
    UiToFp = 5,
    SiToFp = 6,
    FpTrunc = 7,
    FpExt = 8,
    Bitcast = 11,
}

/// Compare predicates: floats 0-15, integers 32-41.
pub(crate) mod pred {
    // FALSE and TRUE are not emitted: WARP removes its device on them (and
    // DXC folds them away), so constant compares lower as constants.
    #[allow(dead_code)]
    pub const FALSE: u8 = 0;
    pub const OEQ: u8 = 1;
    pub const OGT: u8 = 2;
    pub const OGE: u8 = 3;
    pub const OLT: u8 = 4;
    pub const OLE: u8 = 5;
    // The AMD D3D12 driver treats it as UNE, so `v_cmp_lg` lowers as OLT | OGT instead.
    // Emitted only by `LARP_ZERO_RULE_ONCE` with `after` ([`zero_rule`]) and by `LARP_FINITE_SOURCES`
    // ([`finite`], `Limits::after`), never for an AMD host.
    pub const ONE: u8 = 6;
    pub const ORD: u8 = 7;
    pub const UNO: u8 = 8;
    pub const UEQ: u8 = 9;
    pub const UGT: u8 = 10;
    pub const UGE: u8 = 11;
    pub const ULT: u8 = 12;
    pub const ULE: u8 = 13;
    pub const UNE: u8 = 14;
    #[allow(dead_code)]
    pub const TRUE: u8 = 15;
    pub const EQ: u8 = 32;
    pub const NE: u8 = 33;
    pub const IUGT: u8 = 34;
    pub const IUGE: u8 = 35;
    pub const IULT: u8 = 36;
    pub const IULE: u8 = 37;
    pub const SGT: u8 = 38;
    pub const SGE: u8 = 39;
    pub const SLT: u8 = 40;
    pub const SLE: u8 = 41;
}

#[derive(Debug, Clone)]
enum Op {
    Bin(Bin, V, V),
    Cast(Cast, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),
    /// Filled in later: (value, block).
    Phi(Vec<(V, usize)>),
    /// `getelementptr` over the pointee type, from a pointer.
    Gep(Ty, V, Vec<V>),
    Load(V),
    /// Pointer, value.
    Store(V, V),
    AtomicRmw(Rmw, V, V),
    /// Pointer, expected, new; returns `{i32, i1}`.
    CmpXchg(V, V, V),
}

#[derive(Debug, Clone)]
struct Inst {
    ty: Ty,
    op: Op,
    flags: u8,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Term {
    Br(usize),
    CondBr(V, usize, usize),
    Ret,
}

#[derive(Debug, Clone, Default)]
struct Block {
    phis: Vec<u32>,
    body: Vec<u32>,
    term: Option<Term>,
}

/// Function attributes of a `dx.op` declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attr {
    ReadNone = 1,
    NoUnwind = 2,
    ReadOnly = 3,
    /// Barriers.
    NoDuplicate = 4,
}

#[derive(Clone)]
struct Func {
    name: String,
    ty: Ty,
    attr: Option<Attr>,
    body: bool,
}

/// A metadata node operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Md(u32);

#[derive(Clone)]
enum MdDef {
    Str(String),
    Value(Ty, V),
    Node(Vec<Option<Md>>),
}

#[derive(Clone, Default)]
pub(crate) struct Module {
    types: Vec<TypeDef>,
    type_ids: HashMap<TypeDef, u32>,
    consts: Vec<(Ty, Const)>,
    const_ids: HashMap<(Ty, Const), u32>,
    globals: Vec<Global>,
    funcs: Vec<Func>,
    func_ids: HashMap<String, u32>,
    insts: Vec<Inst>,
    blocks: Vec<Block>,
    mds: Vec<MdDef>,
    named: Vec<(String, Vec<Md>)>,
    /// FAVELA (22/12, s28-jam): 2 or 4 once every thread carries as many lanes ([`jam`]), or 0:
    /// a pass of the fold holds 32 times that.
    lanes_a_thread: u32,
}

impl Module {
    fn ty(&mut self, def: TypeDef) -> Ty {
        if let Some(&t) = self.type_ids.get(&def) {
            return Ty(t);
        }
        let t = self.types.len() as u32;
        self.types.push(def.clone());
        self.type_ids.insert(def, t);
        Ty(t)
    }

    pub fn void(&mut self) -> Ty {
        self.ty(TypeDef::Void)
    }
    pub fn int(&mut self, bits: u32) -> Ty {
        self.ty(TypeDef::Int(bits))
    }
    pub fn half(&mut self) -> Ty {
        self.ty(TypeDef::Half)
    }
    pub fn float(&mut self) -> Ty {
        self.ty(TypeDef::Float)
    }
    pub fn double(&mut self) -> Ty {
        self.ty(TypeDef::Double)
    }
    pub fn ptr(&mut self, to: Ty) -> Ty {
        self.ty(TypeDef::Ptr(to, 0))
    }
    pub fn ptr_in(&mut self, to: Ty, space: u32) -> Ty {
        self.ty(TypeDef::Ptr(to, space))
    }
    pub fn array(&mut self, n: u32, of: Ty) -> Ty {
        self.ty(TypeDef::Array(n, of))
    }
    pub fn named_struct(&mut self, name: &str, fields: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Struct(Some(name.into()), fields))
    }
    pub fn func_ty(&mut self, ret: Ty, params: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Func(ret, params))
    }

    fn is_void(&self, t: Ty) -> bool {
        self.types[t.0 as usize] == TypeDef::Void
    }

    fn constant(&mut self, ty: Ty, c: Const) -> V {
        if let Some(&i) = self.const_ids.get(&(ty, c.clone())) {
            return V::Const(i);
        }
        let i = self.consts.len() as u32;
        self.consts.push((ty, c.clone()));
        self.const_ids.insert((ty, c), i);
        V::Const(i)
    }

    pub fn int_const(&mut self, ty: Ty, v: i64) -> V {
        self.constant(ty, Const::Int(v))
    }
    pub fn i32(&mut self, v: u32) -> V {
        let t = self.int(32);
        self.int_const(t, i64::from(v as i32))
    }
    pub fn i8(&mut self, v: u8) -> V {
        let t = self.int(8);
        self.int_const(t, i64::from(v as i8))
    }
    pub fn bool(&mut self, v: bool) -> V {
        let t = self.int(1);
        self.int_const(t, -i64::from(v))
    }
    pub fn f16(&mut self, bits: u16) -> V {
        let t = self.half();
        self.constant(t, Const::Half(bits))
    }
    pub fn f32(&mut self, bits: u32) -> V {
        let t = self.float();
        self.constant(t, Const::Float(bits))
    }
    pub fn undef(&mut self, ty: Ty) -> V {
        self.constant(ty, Const::Undef)
    }
    /// A constant struct or array of constants.
    pub fn aggregate(&mut self, ty: Ty, fields: &[V]) -> V {
        let ids = fields
            .iter()
            .map(|f| match f {
                V::Const(i) => *i,
                _ => panic!("aggregate of a non-constant"),
            })
            .collect();
        self.constant(ty, Const::Aggregate(ids))
    }

    /// The value of an integer constant; `None` for anything else.
    pub fn int_value(&self, v: V) -> Option<i64> {
        match v {
            V::Const(i) => match self.consts[i as usize].1 {
                Const::Int(x) => Some(x),
                _ => None,
            },
            _ => None,
        }
    }

    // (`float_k` of larpcity/larp #5478 is this tree's own, in `opt.rs`.)

    /// Sound upper bound on the unsigned 32-bit value of `v` (never
    /// underestimates; returns `u32::MAX` when unknown or `depth == 0`).
    pub fn known_u32_max(&self, v: V, depth: u32) -> u32 {
        let mut visiting = Vec::new();
        self.known_u32_max_inner(v, depth, &mut visiting)
    }

    fn known_u32_max_inner(&self, v: V, depth: u32, visiting: &mut Vec<u32>) -> u32 {
        if let Some((bits, k)) = self.int_k(v) {
            return if bits <= 32 { k as u32 } else { u32::MAX };
        }
        if depth == 0 {
            return u32::MAX;
        }
        let V::Inst(idx) = v else {
            return u32::MAX;
        };
        let TypeDef::Int(bits) = self.types[self.insts[idx as usize].ty.0 as usize] else {
            return u32::MAX;
        };
        if bits > 32 {
            return u32::MAX;
        }
        let type_max = if bits < 32 { (1u32 << bits) - 1 } else { u32::MAX };
        let next = depth - 1;
        let bound = match &self.insts[idx as usize].op {
            Op::Cast(Cast::ZExt, x) => match self.types[self.type_of(*x).0 as usize] {
                TypeDef::Int(b) if b < 32 => {
                    let bits_max = (1u32 << b) - 1;
                    self.known_u32_max_inner(*x, next, visiting).min(bits_max)
                }
                TypeDef::Int(32) => self.known_u32_max_inner(*x, next, visiting),
                _ => type_max,
            },
            Op::Cast(Cast::Trunc, x) => self.known_u32_max_inner(*x, next, visiting),
            Op::Bin(Bin::And, x, y) => self
                .known_u32_max_inner(*x, next, visiting)
                .min(self.known_u32_max_inner(*y, next, visiting)),
            Op::Bin(Bin::LShr, x, y) => match self.int_k(*y) {
                Some((_, s)) if s < u64::from(bits) => {
                    self.known_u32_max_inner(*x, next, visiting).min(type_max) >> (s as u32)
                }
                Some(_) => type_max,
                None => self.known_u32_max_inner(*x, next, visiting),
            },
            Op::Bin(Bin::Shl, x, y) => match self.int_k(*y) {
                Some((_, s)) if s < u64::from(bits) => {
                    let shifted = u64::from(self.known_u32_max_inner(*x, next, visiting)) << s;
                    if shifted <= u64::from(type_max) {
                        shifted as u32
                    } else {
                        type_max & !((1u32 << (s as u32)) - 1)
                    }
                }
                _ => type_max,
            },
            Op::Bin(Bin::Add, x, y) => {
                let sum = u64::from(self.known_u32_max_inner(*x, next, visiting))
                    + u64::from(self.known_u32_max_inner(*y, next, visiting));
                if sum <= u64::from(type_max) {
                    sum as u32
                } else {
                    type_max
                }
            }
            Op::Bin(Bin::Sub, x, y) => {
                if self.int_k(*y).is_some_and(|(_, k)| k == 0) {
                    self.known_u32_max_inner(*x, next, visiting)
                } else if self.int_k(*y).is_some_and(|(_, k)| k == 1)
                    && let V::Inst(sx) = *x
                    && let Op::Bin(Bin::Shl, one, w) = self.insts[sx as usize].op
                    && self.int_k(one).is_some_and(|(_, k)| k == 1)
                {
                    let mw = self.known_u32_max_inner(w, next, visiting);
                    if mw < bits {
                        (1u32 << mw) - 1
                    } else {
                        type_max
                    }
                } else {
                    type_max
                }
            }
            Op::Bin(Bin::Mul, x, y) => {
                let prod = u64::from(self.known_u32_max_inner(*x, next, visiting))
                    * u64::from(self.known_u32_max_inner(*y, next, visiting));
                if prod <= u64::from(type_max) {
                    prod as u32
                } else {
                    type_max
                }
            }
            Op::Bin(Bin::Or, x, y) => {
                let ma = self.known_u32_max_inner(*x, next, visiting);
                let mb = self.known_u32_max_inner(*y, next, visiting);
                if ma == 0 {
                    mb
                } else if mb == 0 {
                    ma
                } else {
                    u32::MAX >> (ma | mb).leading_zeros()
                }
            }
            Op::Bin(Bin::UDiv, x, y) => match self.int_k(*y) {
                Some((_, d)) if d > 0 && d <= u64::from(type_max) => {
                    self.known_u32_max_inner(*x, next, visiting) / (d as u32)
                }
                _ => type_max,
            },
            Op::Bin(Bin::URem, _, y) => match self.int_k(*y) {
                Some((_, d)) if d > 0 && d <= u64::from(type_max) => (d as u32) - 1,
                _ => type_max,
            },
            Op::Select(cond, x, y) => {
                if let Some((1, k)) = self.int_k(*cond) {
                    if k != 0 {
                        self.known_u32_max_inner(*x, next, visiting)
                    } else {
                        self.known_u32_max_inner(*y, next, visiting)
                    }
                } else if let V::Inst(ci) = *cond
                    && let Op::Cmp(p, ca, cb) = self.insts[ci as usize].op
                    && let Some((cb_bits, k)) = self.int_k(cb)
                    && cb_bits <= 32
                    && matches!(self.types[self.type_of(ca).0 as usize], TypeDef::Int(ab) if ab <= 32)
                    && self.known_u32_max_inner(ca, next, visiting) < k as u32
                {
                    match p {
                        pred::IUGE => self.known_u32_max_inner(*y, next, visiting),
                        pred::IULT => self.known_u32_max_inner(*x, next, visiting),
                        _ => self
                            .known_u32_max_inner(*x, next, visiting)
                            .max(self.known_u32_max_inner(*y, next, visiting)),
                    }
                } else {
                    self.known_u32_max_inner(*x, next, visiting)
                        .max(self.known_u32_max_inner(*y, next, visiting))
                }
            }
            Op::Phi(inc) => {
                if inc.is_empty() || visiting.contains(&idx) {
                    return type_max;
                }
                visiting.push(idx);
                let mut best = 0u32;
                for &(val, _) in inc {
                    best = best.max(self.known_u32_max_inner(val, next, visiting));
                    if best >= type_max {
                        break;
                    }
                }
                visiting.pop();
                best
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                if name == "dx.op.binary.i32" && args.len() == 3 {
                    match self.int_value(args[0]) {
                        // UMin (40): min of both bounds.
                        Some(40) => self
                            .known_u32_max_inner(args[1], next, visiting)
                            .min(self.known_u32_max_inner(args[2], next, visiting)),
                        // UMax (39): max of both bounds.
                        Some(39) => self
                            .known_u32_max_inner(args[1], next, visiting)
                            .max(self.known_u32_max_inner(args[2], next, visiting)),
                        _ => type_max,
                    }
                } else if name == "dx.op.tertiary.i32"
                    && args.len() == 4
                    && self.int_value(args[0]) == Some(52)
                {
                    // Ubfe (52): unsigned bitfield extract of `width` bits. (51 is Ibfe, whose
                    // field is sign-extended: a field of ones is 0xFFFF_FFFF, not its mask.)
                    match self.int_k(args[1]) {
                        Some((_, 0)) => 0,
                        Some((_, w)) if w < 32 => (1u32 << (w as u32)) - 1,
                        _ => type_max,
                    }
                } else if (name == "dx.op.flattenedThreadIdInGroup.i32"
                    || name == "dx.op.flattenedThreadIdInGroup")
                    && args.first().and_then(|&a| self.int_value(a)) == Some(96)
                {
                    1023
                } else if (name == "dx.op.threadIdInGroup.i32" || name == "dx.op.threadIdInGroup")
                    && args.first().and_then(|&a| self.int_value(a)) == Some(95)
                {
                    1023
                } else if name == "dx.op.waveGetLaneIndex"
                    && args.first().and_then(|&a| self.int_value(a)) == Some(111)
                {
                    127
                } else if name == "dx.op.unaryBits.i32"
                    && args.len() == 2
                    && self.int_value(args[0]) == Some(31)
                {
                    // Countbits (31): popcount of a 32-bit integer is in 0..=32.
                    32
                } else {
                    type_max
                }
            }
            _ => type_max,
        };
        bound.min(type_max)
    }

    /// Provable power-of-2 byte alignment of an integer value `v`, capped at 16
    /// (returns one of `1, 2, 4, 8, 16`).
    pub(crate) fn known_align(&self, v: V, depth: u32) -> u32 {
        let mut visiting = Vec::new();
        self.known_align_inner(v, depth, &mut visiting)
    }

    fn known_align_inner(&self, v: V, depth: u32, visiting: &mut Vec<u32>) -> u32 {
        if let Some((_, k)) = self.int_k(v) {
            return if k == 0 {
                16
            } else {
                1u32 << k.trailing_zeros().min(4)
            };
        }
        if depth == 0 {
            return 1;
        }
        let V::Inst(idx) = v else {
            return 1;
        };
        let next = depth - 1;
        match &self.insts[idx as usize].op {
            Op::Bin(Bin::Shl, x, y) => match self.int_k(*y) {
                Some((_, s)) => {
                    let s = (s.min(4)) as u32;
                    let base = self.known_align_inner(*x, next, visiting);
                    (base << s).min(16)
                }
                None => self.known_align_inner(*x, next, visiting),
            },
            Op::Bin(Bin::And, x, y) => self
                .known_align_inner(*x, next, visiting)
                .max(self.known_align_inner(*y, next, visiting)),
            Op::Bin(Bin::Add | Bin::Sub | Bin::Or | Bin::Xor, x, y) => self
                .known_align_inner(*x, next, visiting)
                .min(self.known_align_inner(*y, next, visiting)),
            Op::Bin(Bin::Mul, x, y) => {
                let a = self.known_align_inner(*x, next, visiting);
                let b = self.known_align_inner(*y, next, visiting);
                a.saturating_mul(b).min(16)
            }
            Op::Select(_, x, y) => self
                .known_align_inner(*x, next, visiting)
                .min(self.known_align_inner(*y, next, visiting)),
            Op::Phi(inc) => {
                if inc.is_empty() || visiting.contains(&idx) {
                    return 1;
                }
                visiting.push(idx);
                let mut best = 16u32;
                for &(val, _) in inc {
                    best = best.min(self.known_align_inner(val, next, visiting));
                    if best <= 1 {
                        break;
                    }
                }
                visiting.pop();
                best
            }
            Op::Call(f, args)
                if self.funcs[*f as usize].name == "dx.op.binary.i32"
                    && args.len() == 3
                    && matches!(self.int_value(args[0]), Some(39 | 40)) =>
            {
                self.known_align_inner(args[1], next, visiting)
                    .min(self.known_align_inner(args[2], next, visiting))
            }
            _ => 1,
        }
    }

    /// Whether `v` is a provably finite, non-zero, normal `f32` value (never 0,
    /// subnormal, Inf, or NaN).
    pub fn is_provably_nonzero_finite_f32(&self, v: V) -> bool {
        if self.is_provably_nonzero_finite_f32_rec(v, 4) {
            return true;
        }
        let mut min_vis = Vec::new();
        if self
            .min_val_f32(v, 6, &mut min_vis)
            .is_some_and(|lo| lo >= 1e-30)
        {
            let mut max_vis = Vec::new();
            if self.max_abs_f32(v, 6, &mut max_vis).is_some() {
                return true;
            }
        }
        false
    }

    fn is_provably_nonzero_finite_f32_rec(&self, v: V, depth: u32) -> bool {
        if self.float_k(v).is_some_and(|k| k.is_normal()) {
            return true;
        }
        if depth == 0 {
            return false;
        }
        let V::Inst(idx) = v else {
            return false;
        };
        let next = depth - 1;
        match &self.insts[idx as usize].op {
            Op::Cast(Cast::Bitcast, inner) => {
                if self.types[self.type_of(*inner).0 as usize] == TypeDef::Float {
                    return self.is_provably_nonzero_finite_f32_rec(*inner, next);
                }
                if let V::Inst(j) = *inner
                    && let Op::Cast(Cast::Bitcast, f) = self.insts[j as usize].op
                    && self.types[self.type_of(f).0 as usize] == TypeDef::Float
                {
                    return self.is_provably_nonzero_finite_f32_rec(f, next);
                }
                false
            }
            Op::Select(_, x, y) => {
                self.is_provably_nonzero_finite_f32_rec(*x, next)
                    && self.is_provably_nonzero_finite_f32_rec(*y, next)
            }
            Op::Bin(Bin::Sub, a, b)
                if self.types[self.insts[idx as usize].ty.0 as usize] == TypeDef::Float =>
            {
                self.float_k(*a).is_some_and(|k| k == 0.0)
                    && self.is_provably_nonzero_finite_f32_rec(*b, next)
            }
            Op::Call(f, args) => {
                self.funcs[*f as usize].name == "dx.op.unary.f32"
                    && args.len() == 2
                    && self.int_value(args[0]) == Some(6)
                    && self.is_provably_nonzero_finite_f32_rec(args[1], next)
            }
            _ => false,
        }
    }

    /// Whether `agg` is a `dx.op.sampleCmp.f32` (64) or `dx.op.sampleCmpLevelZero.f32` (65) call.
    fn is_sample_cmp_call(&self, agg: V) -> bool {
        let V::Inst(j) = agg else { return false };
        let Op::Call(f, args) = &self.insts[j as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        (name == "dx.op.sampleCmp.f32" && args.first().and_then(|&a| self.int_value(a)) == Some(64))
            || (name == "dx.op.sampleCmpLevelZero.f32"
                && args.first().and_then(|&a| self.int_value(a)) == Some(65))
    }

    /// Sound finite `f64` lower bound `lo` on `v` (`v >= lo` for all runtime
    /// bit patterns; `v` is provably NEVER `NaN` and NEVER `-Inf`, though `+Inf`
    /// is permitted).
    pub fn min_val_f32(&self, v: V, depth: u32, visiting: &mut Vec<u32>) -> Option<f64> {
        const MAX_ARITH_BOUND: f64 = 1e35;
        const ROUND_DOWN: f64 = 1.0 - 1e-6;
        const ROUND_UP: f64 = 1.0 + 1e-6;

        if let Some(k) = self.float_k(v) {
            return k.is_finite().then(|| f64::from(k));
        }
        if depth == 0 {
            return None;
        }
        let V::Inst(idx) = v else {
            return None;
        };
        let is_f32 = self.types[self.insts[idx as usize].ty.0 as usize] == TypeDef::Float;
        let next = depth - 1;
        match &self.insts[idx as usize].op {
            Op::Cast(Cast::UiToFp, _) if is_f32 => Some(0.0),
            Op::Cast(Cast::Bitcast, inner) => {
                if self.types[self.type_of(*inner).0 as usize] == TypeDef::Float {
                    return self.min_val_f32(*inner, next, visiting);
                }
                if let V::Inst(j) = *inner
                    && let Op::Cast(Cast::Bitcast, f) = self.insts[j as usize].op
                    && self.types[self.type_of(f).0 as usize] == TypeDef::Float
                {
                    return self.min_val_f32(f, next, visiting);
                }
                None
            }
            Op::Extract(agg, lane) if is_f32 && *lane < 4 && self.is_sample_cmp_call(*agg) => {
                Some(0.0)
            }
            Op::Select(_, x, y) if is_f32 => {
                let lx = self.min_val_f32(*x, next, visiting)?;
                let ly = self.min_val_f32(*y, next, visiting)?;
                Some(lx.min(ly))
            }
            Op::Phi(inc) if is_f32 => {
                if inc.is_empty() || visiting.contains(&idx) {
                    return None;
                }
                visiting.push(idx);
                let mut best = f64::INFINITY;
                let mut ok = true;
                for &(val, _) in inc {
                    if let Some(lo) = self.min_val_f32(val, next, visiting) {
                        best = best.min(lo);
                    } else {
                        ok = false;
                        break;
                    }
                }
                visiting.pop();
                (ok && best.is_finite()).then_some(best)
            }
            Op::Bin(Bin::Add, a, b) if is_f32 => {
                let la = self.min_val_f32(*a, next, visiting)?;
                let lb = self.min_val_f32(*b, next, visiting)?;
                let raw = la + lb;
                let lo = if la >= 0.0 && lb >= 0.0 {
                    (raw * ROUND_DOWN).max(la.max(lb))
                } else if raw >= 0.0 {
                    raw * ROUND_DOWN
                } else {
                    raw * ROUND_UP
                };
                (lo.is_finite() && lo >= -MAX_ARITH_BOUND).then_some(lo)
            }
            Op::Bin(Bin::Sub, a, b) if is_f32 => {
                let la = self.min_val_f32(*a, next, visiting)?;
                let mut max_vis = Vec::new();
                let mb = self.max_abs_f32(*b, next, &mut max_vis)?;
                let raw = la - mb;
                let lo = if raw >= 0.0 {
                    raw * ROUND_DOWN
                } else {
                    raw * ROUND_UP
                };
                (lo.is_finite() && lo >= -MAX_ARITH_BOUND).then_some(lo)
            }
            Op::Bin(Bin::Mul, a, b) if is_f32 => {
                if a == b {
                    let mut max_vis = Vec::new();
                    if self.max_abs_f32(*a, next, &mut max_vis).is_some() {
                        return Some(0.0);
                    }
                }
                let la = self.min_val_f32(*a, next, visiting)?;
                let lb = self.min_val_f32(*b, next, visiting)?;
                if la >= 0.0 && lb >= 0.0 {
                    let both_pos = la >= 1e-30 && lb >= 1e-30;
                    let both_finite = if both_pos {
                        true
                    } else {
                        let mut va = Vec::new();
                        let mut vb = Vec::new();
                        self.max_abs_f32(*a, next, &mut va).is_some()
                            && self.max_abs_f32(*b, next, &mut vb).is_some()
                    };
                    if both_finite {
                        let prod = la * lb;
                        let lo = if prod < 1e-35 { 0.0 } else { prod * ROUND_DOWN };
                        return (lo.is_finite()).then_some(lo);
                    }
                }
                None
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                if name == "dx.op.unary.f32" && args.len() == 2 {
                    match self.int_value(args[0]) {
                        // Saturate: always in [0, 1].
                        Some(7) => Some(0.0),
                        // FAbs of finite: always >= 0.
                        Some(6) => {
                            let mut max_vis = Vec::new();
                            self.max_abs_f32(args[1], next, &mut max_vis).map(|_| 0.0)
                        }
                        // Sqrt of non-negative: >= 0 (and >= sqrt(lo) when lo >= 1e-30).
                        Some(24) => {
                            let lo = self.min_val_f32(args[1], next, visiting)?;
                            if lo >= 1e-30 {
                                Some(lo.sqrt() * ROUND_DOWN)
                            } else if lo >= 0.0 {
                                Some(0.0)
                            } else {
                                None
                            }
                        }
                        // Rsqrt of positive: >= 0 (and >= 1/sqrt(ma) when finite).
                        Some(25) => {
                            let lo = self.min_val_f32(args[1], next, visiting)?;
                            if lo >= 1e-30 {
                                let mut max_vis = Vec::new();
                                if let Some(ma) = self.max_abs_f32(args[1], next, &mut max_vis) {
                                    let lb = (1.0 / ma.max(lo).sqrt()) * ROUND_DOWN;
                                    Some(if lb < 1e-35 { 0.0 } else { lb })
                                } else {
                                    Some(0.0)
                                }
                            } else {
                                None
                            }
                        }
                        // Exp (exp2) of non-NaN / finite: >= 0 (or >= 2^lo when bounded below).
                        Some(21) => {
                            if let Some(lo) = self.min_val_f32(args[1], next, visiting) {
                                if lo >= -100.0 {
                                    Some(2.0f64.powf(lo.min(100.0)) * ROUND_DOWN)
                                } else {
                                    Some(0.0)
                                }
                            } else {
                                let mut max_vis = Vec::new();
                                let ma = self.max_abs_f32(args[1], next, &mut max_vis)?;
                                if ma <= 100.0 {
                                    Some(2.0f64.powf(-ma) * ROUND_DOWN)
                                } else {
                                    Some(0.0)
                                }
                            }
                        }
                        // Cos, Sin of finite: always >= -1.0.
                        Some(12 | 13) => {
                            let mut max_vis = Vec::new();
                            self.max_abs_f32(args[1], next, &mut max_vis).map(|_| -1.0)
                        }
                        // Frac of finite: always >= 0.0.
                        Some(22) => {
                            let mut max_vis = Vec::new();
                            self.max_abs_f32(args[1], next, &mut max_vis).map(|_| 0.0)
                        }
                        _ => None,
                    }
                } else if name == "dx.op.binary.f32" && args.len() == 3 {
                    match self.int_value(args[0]) {
                        // FMax (35): DXIL maxNum(NaN, y) == y, so if EITHER arg has a sound
                        // lower bound, the result is never NaN and always >= that bound.
                        Some(35) => {
                            let la = self.min_val_f32(args[1], next, visiting);
                            let lb = self.min_val_f32(args[2], next, visiting);
                            match (la, lb) {
                                (Some(a), Some(b)) => Some(a.max(b)),
                                (Some(a), None) => Some(a),
                                (None, Some(b)) => Some(b),
                                (None, None) => None,
                            }
                        }
                        // FMin (36): both args must have sound lower bounds.
                        Some(36) => {
                            let la = self.min_val_f32(args[1], next, visiting)?;
                            let lb = self.min_val_f32(args[2], next, visiting)?;
                            Some(la.min(lb))
                        }
                        _ => None,
                    }
                } else if is_f32 && self.is_sample_cmp_call(v) {
                    Some(0.0)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Sound finite `f64` upper bound `hi` on `v` (`v <= hi` for all runtime
    /// bit patterns; `v` is provably NEVER `NaN` and NEVER `+Inf`, though `-Inf`
    /// is permitted).
    pub fn max_val_f32(&self, v: V, depth: u32, visiting: &mut Vec<u32>) -> Option<f64> {
        const MAX_ARITH_BOUND: f64 = 1e35;
        const ROUND_DOWN: f64 = 1.0 - 1e-6;
        const ROUND_UP: f64 = 1.0 + 1e-6;

        if let Some(k) = self.float_k(v) {
            return k.is_finite().then(|| f64::from(k));
        }
        if depth == 0 {
            return None;
        }
        let V::Inst(idx) = v else {
            return None;
        };
        let is_f32 = self.types[self.insts[idx as usize].ty.0 as usize] == TypeDef::Float;
        let next = depth - 1;
        match &self.insts[idx as usize].op {
            Op::Cast(Cast::Bitcast, inner) => {
                if self.types[self.type_of(*inner).0 as usize] == TypeDef::Float {
                    return self.max_val_f32(*inner, next, visiting);
                }
                if let V::Inst(j) = *inner
                    && let Op::Cast(Cast::Bitcast, f) = self.insts[j as usize].op
                    && self.types[self.type_of(f).0 as usize] == TypeDef::Float
                {
                    return self.max_val_f32(f, next, visiting);
                }
                None
            }
            Op::Extract(agg, lane) if is_f32 && *lane < 4 && self.is_sample_cmp_call(*agg) => {
                Some(1.0)
            }
            Op::Select(_, x, y) if is_f32 => {
                let hx = self.max_val_f32(*x, next, visiting)?;
                let hy = self.max_val_f32(*y, next, visiting)?;
                Some(hx.max(hy))
            }
            Op::Phi(inc) if is_f32 => {
                if inc.is_empty() || visiting.contains(&idx) {
                    return None;
                }
                visiting.push(idx);
                let mut best = f64::NEG_INFINITY;
                let mut ok = true;
                for &(val, _) in inc {
                    if let Some(hi) = self.max_val_f32(val, next, visiting) {
                        best = best.max(hi);
                    } else {
                        ok = false;
                        break;
                    }
                }
                visiting.pop();
                (ok && best.is_finite()).then_some(best)
            }
            Op::Bin(Bin::Add, a, b) if is_f32 => {
                let ha = self.max_val_f32(*a, next, visiting)?;
                let hb = self.max_val_f32(*b, next, visiting)?;
                let raw = ha + hb;
                let hi = if raw >= 0.0 {
                    raw * ROUND_UP
                } else {
                    raw * ROUND_DOWN
                };
                (hi.is_finite() && hi <= MAX_ARITH_BOUND).then_some(hi)
            }
            Op::Bin(Bin::Sub, a, b) if is_f32 => {
                if self.float_k(*a).is_some_and(|k| k == 0.0) {
                    let mut min_vis = Vec::new();
                    return self.min_val_f32(*b, next, &mut min_vis).map(|lo| -lo);
                }
                let mut max_vis = Vec::new();
                self.max_abs_f32(v, depth, &mut max_vis)
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                if name == "dx.op.unary.f32" && args.len() == 2 && self.int_value(args[0]) == Some(7)
                {
                    // Saturate: always <= 1.0.
                    Some(1.0)
                } else if name == "dx.op.binary.f32" && args.len() == 3 {
                    match self.int_value(args[0]) {
                        // FMin (36): DXIL minNum(NaN, y) == y, so if EITHER arg has a sound
                        // upper bound, the result is never NaN and always <= that bound.
                        Some(36) => {
                            let ha = self.max_val_f32(args[1], next, visiting);
                            let hb = self.max_val_f32(args[2], next, visiting);
                            match (ha, hb) {
                                (Some(a), Some(b)) => Some(a.min(b)),
                                (Some(a), None) => Some(a),
                                (None, Some(b)) => Some(b),
                                (None, None) => None,
                            }
                        }
                        // FMax (35): both args must have sound upper bounds.
                        Some(35) => {
                            let ha = self.max_val_f32(args[1], next, visiting)?;
                            let hb = self.max_val_f32(args[2], next, visiting)?;
                            Some(ha.max(hb))
                        }
                        _ => None,
                    }
                } else {
                    let mut max_vis = Vec::new();
                    self.max_abs_f32(v, depth, &mut max_vis)
                }
            }
            _ => {
                let mut max_vis = Vec::new();
                self.max_abs_f32(v, depth, &mut max_vis)
            }
        }
    }

    /// Sound `f64` upper bound on `|v|` when `v` is provably a finite `f32`
    /// (never `±Inf` or `NaN`), rejecting cyclic `Phi` nodes via `visiting`.
    pub fn max_abs_f32(&self, v: V, depth: u32, visiting: &mut Vec<u32>) -> Option<f64> {
        /// Safety ceiling well below `f32::MAX` (`~3.4e38`) so combined
        /// arithmetic results cannot overflow to `±Inf` under `f32` rounding.
        const MAX_ARITH_BOUND: f64 = 1e35;
        /// Conservative multiplicative slack per `f32` rounding step (`>> 2^-23`).
        const ROUND_SLACK: f64 = 1.0 + 1e-6;

        if let Some(k) = self.float_k(v) {
            return k.is_finite().then(|| f64::from(k).abs());
        }
        if depth == 0 {
            return None;
        }
        let V::Inst(idx) = v else {
            return None;
        };
        let is_f32 = self.types[self.insts[idx as usize].ty.0 as usize] == TypeDef::Float;
        let next = depth - 1;
        match &self.insts[idx as usize].op {
            Op::Cast(Cast::UiToFp, x) if is_f32 => {
                match self.types[self.type_of(*x).0 as usize] {
                    TypeDef::Int(b) if b <= 32 => {
                        Some(f64::from(self.known_u32_max(*x, 4) as f32))
                    }
                    TypeDef::Int(b) if b <= 64 => Some(u64::MAX as f64),
                    _ => None,
                }
            }
            Op::Cast(Cast::SiToFp, x) if is_f32 => {
                match self.types[self.type_of(*x).0 as usize] {
                    TypeDef::Int(b) if b <= 32 => Some(f64::from(u32::MAX)),
                    TypeDef::Int(b) if b <= 64 => Some(u64::MAX as f64),
                    _ => None,
                }
            }
            Op::Cast(Cast::Bitcast, inner) => {
                if self.types[self.type_of(*inner).0 as usize] == TypeDef::Float {
                    return self.max_abs_f32(*inner, next, visiting);
                }
                if let V::Inst(j) = *inner
                    && let Op::Cast(Cast::Bitcast, f) = self.insts[j as usize].op
                    && self.types[self.type_of(f).0 as usize] == TypeDef::Float
                {
                    return self.max_abs_f32(f, next, visiting);
                }
                None
            }
            Op::Extract(agg, lane) if is_f32 && *lane < 4 && self.is_sample_cmp_call(*agg) => {
                Some(1.0)
            }
            Op::Select(_, x, y) => {
                let mx = self.max_abs_f32(*x, next, visiting)?;
                let my = self.max_abs_f32(*y, next, visiting)?;
                Some(mx.max(my))
            }
            Op::Bin(op @ (Bin::Add | Bin::Sub), a, b) if is_f32 => {
                if *op == Bin::Sub && self.float_k(*a).is_some_and(|k| k == 0.0) {
                    return self.max_abs_f32(*b, next, visiting);
                }
                let ma = self.max_abs_f32(*a, next, visiting)?;
                let mb = self.max_abs_f32(*b, next, visiting)?;
                let bound = (ma + mb) * ROUND_SLACK;
                (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
            }
            Op::Bin(Bin::Mul, a, b) if is_f32 => {
                let ma = self.max_abs_f32(*a, next, visiting)?;
                let mb = self.max_abs_f32(*b, next, visiting)?;
                let bound = (ma * mb) * ROUND_SLACK;
                (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
            }
            Op::Bin(Bin::SDiv, num, den) if is_f32 => {
                // LLVM/DXIL FDiv is encoded as Bin::SDiv on Float types.
                let mn = self.max_abs_f32(*num, next, visiting)?;
                let eps = if let Some(k) = self.float_k(*den)
                    && k.is_finite()
                {
                    f64::from(k).abs()
                } else {
                    let mut min_vis = Vec::new();
                    self.min_val_f32(*den, next, &mut min_vis)?
                };
                if eps >= 1e-30 {
                    let bound = (mn / eps) * ROUND_SLACK;
                    (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
                } else {
                    None
                }
            }
            Op::Phi(inc) if is_f32 => {
                if inc.is_empty() || visiting.contains(&idx) {
                    return None;
                }
                visiting.push(idx);
                let mut best = 0.0f64;
                let mut ok = true;
                for &(val, _) in inc {
                    if let Some(m) = self.max_abs_f32(val, next, visiting) {
                        best = best.max(m);
                    } else {
                        ok = false;
                        break;
                    }
                }
                visiting.pop();
                ok.then_some(best)
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                if name == "dx.op.unary.f32" && args.len() == 2 {
                    match self.int_value(args[0]) {
                        // Saturate clamps NaN -> 0 and ±Inf -> [0, 1].
                        Some(7) => Some(1.0),
                        // FAbs preserves magnitude and finiteness.
                        Some(6) => self.max_abs_f32(args[1], next, visiting),
                        // Cos, Sin, Frac: bounded in [-1, 1] / [0, 1] iff input finite.
                        Some(12 | 13 | 22) => {
                            self.max_abs_f32(args[1], next, visiting).map(|_| 1.0)
                        }
                        // Exp (exp2): finite if upper-bounded <= 116 (exp2(-Inf) == 0).
                        Some(21) => {
                            let mut max_vis = Vec::new();
                            let hi = self.max_val_f32(args[1], next, &mut max_vis)?;
                            if hi <= 116.0 {
                                let bound = 2.0f64.powf(hi.max(-150.0)) * ROUND_SLACK;
                                (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
                            } else {
                                None
                            }
                        }
                        // Log (log2): finite iff 0 < eps <= arg <= ma < +Inf.
                        Some(23) => {
                            let ma = self.max_abs_f32(args[1], next, visiting)?;
                            let mut min_vis = Vec::new();
                            let eps = self.min_val_f32(args[1], next, &mut min_vis)?;
                            if eps >= 1e-30 && ma >= eps {
                                let bound =
                                    eps.log2().abs().max(ma.log2().abs()) * ROUND_SLACK;
                                (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
                            } else {
                                None
                            }
                        }
                        // Sqrt: finite iff 0 <= arg <= ma < +Inf.
                        Some(24) => {
                            let ma = self.max_abs_f32(args[1], next, visiting)?;
                            let mut min_vis = Vec::new();
                            let lo = self.min_val_f32(args[1], next, &mut min_vis)?;
                            if lo >= 0.0 {
                                let bound = ma.sqrt() * ROUND_SLACK;
                                (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
                            } else {
                                None
                            }
                        }
                        // Rsqrt: finite iff arg >= eps >= 1e-30 (rsqrt(+Inf) == +0.0).
                        Some(25) => {
                            let mut min_vis = Vec::new();
                            let eps = self.min_val_f32(args[1], next, &mut min_vis)?;
                            if eps >= 1e-30 {
                                let bound = (1.0 / eps.sqrt()) * ROUND_SLACK;
                                (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
                            } else {
                                None
                            }
                        }
                        // Round_{ne,ni,pi,z}: always finite iff input finite; grows by <= 1.
                        Some(26 | 27 | 28 | 29) => self
                            .max_abs_f32(args[1], next, visiting)
                            .map(|m| (m + 1.0).min(f64::from(f32::MAX))),
                        _ => None,
                    }
                } else if name == "dx.op.binary.f32" && args.len() == 3 {
                    match self.int_value(args[0]) {
                        // FMax: finite if both finite, or one finite and the other has a finite upper bound.
                        Some(35) => {
                            let fa = self.max_abs_f32(args[1], next, visiting);
                            let fb = self.max_abs_f32(args[2], next, visiting);
                            match (fa, fb) {
                                (Some(ma), Some(mb)) => Some(ma.max(mb)),
                                (None, Some(mb)) => self
                                    .fmin_operand_max_abs_f32(args[1], next, visiting)
                                    .or_else(|| {
                                        let mut max_vis = Vec::new();
                                        self.max_val_f32(args[1], next, &mut max_vis)
                                            .map(f64::abs)
                                    })
                                    .map(|ua| mb.max(ua)),
                                (Some(ma), None) => self
                                    .fmin_operand_max_abs_f32(args[2], next, visiting)
                                    .or_else(|| {
                                        let mut max_vis = Vec::new();
                                        self.max_val_f32(args[2], next, &mut max_vis)
                                            .map(f64::abs)
                                    })
                                    .map(|ub| ma.max(ub)),
                                (None, None) => None,
                            }
                        }
                        // FMin: finite if both finite, or one finite and the other has a finite lower bound.
                        Some(36) => {
                            let fa = self.max_abs_f32(args[1], next, visiting);
                            let fb = self.max_abs_f32(args[2], next, visiting);
                            match (fa, fb) {
                                (Some(ma), Some(mb)) => Some(ma.max(mb)),
                                (None, Some(mb)) => self
                                    .fmax_operand_max_abs_f32(args[1], next, visiting)
                                    .or_else(|| {
                                        let mut min_vis = Vec::new();
                                        self.min_val_f32(args[1], next, &mut min_vis)
                                            .map(f64::abs)
                                    })
                                    .map(|la| mb.max(la)),
                                (Some(ma), None) => self
                                    .fmax_operand_max_abs_f32(args[2], next, visiting)
                                    .or_else(|| {
                                        let mut min_vis = Vec::new();
                                        self.min_val_f32(args[2], next, &mut min_vis)
                                            .map(f64::abs)
                                    })
                                    .map(|lb| ma.max(lb)),
                                (None, None) => None,
                            }
                        }
                        _ => None,
                    }
                } else if name == "dx.op.tertiary.f32"
                    && args.len() == 4
                    && self.int_value(args[0]) == Some(46)
                {
                    // FMad(a, b, c) = a * b + c.
                    let ma = self.max_abs_f32(args[1], next, visiting)?;
                    let mb = self.max_abs_f32(args[2], next, visiting)?;
                    let mc = self.max_abs_f32(args[3], next, visiting)?;
                    let bound = (ma * mb + mc) * ROUND_SLACK;
                    (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
                } else if (name == "dx.op.dot2.f32"
                    && args.len() == 5
                    && self.int_value(args[0]) == Some(54))
                    || (name == "dx.op.dot3.f32"
                        && args.len() == 7
                        && self.int_value(args[0]) == Some(55))
                    || (name == "dx.op.dot4.f32"
                        && args.len() == 9
                        && self.int_value(args[0]) == Some(56))
                {
                    let n = (args.len() - 1) / 2;
                    let mut sum = 0.0f64;
                    for k in 0..n {
                        let ma = self.max_abs_f32(args[1 + k], next, visiting)?;
                        let mb = self.max_abs_f32(args[1 + n + k], next, visiting)?;
                        sum += ma * mb;
                    }
                    let bound = sum * ROUND_SLACK;
                    (bound.is_finite() && bound <= MAX_ARITH_BOUND).then_some(bound)
                } else if is_f32 && self.is_sample_cmp_call(v) {
                    Some(1.0)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn fmax_operand_max_abs_f32(
        &self,
        v: V,
        depth: u32,
        visiting: &mut Vec<u32>,
    ) -> Option<f64> {
        if depth == 0 {
            return None;
        }
        let V::Inst(idx) = v else {
            return None;
        };
        if let Op::Call(f, args) = &self.insts[idx as usize].op
            && self.funcs[*f as usize].name == "dx.op.binary.f32"
            && args.len() == 3
            && self.int_value(args[0]) == Some(35)
        {
            return self
                .max_abs_f32(args[1], depth - 1, visiting)
                .or_else(|| self.max_abs_f32(args[2], depth - 1, visiting));
        }
        None
    }

    fn fmin_operand_max_abs_f32(
        &self,
        v: V,
        depth: u32,
        visiting: &mut Vec<u32>,
    ) -> Option<f64> {
        if depth == 0 {
            return None;
        }
        let V::Inst(idx) = v else {
            return None;
        };
        if let Op::Call(f, args) = &self.insts[idx as usize].op
            && self.funcs[*f as usize].name == "dx.op.binary.f32"
            && args.len() == 3
            && self.int_value(args[0]) == Some(36)
        {
            return self
                .max_abs_f32(args[1], depth - 1, visiting)
                .or_else(|| self.max_abs_f32(args[2], depth - 1, visiting));
        }
        None
    }

    /// Whether `v` (an `f32` value) is provably finite (never `±Inf` or `NaN`).
    pub fn is_provably_finite_f32(&self, v: V, depth: u32) -> bool {
        let mut visiting = Vec::new();
        self.max_abs_f32(v, depth, &mut visiting).is_some()
    }

    /// Whether `v` (an `f32` value) is provably non-negative with positive sign bit
    /// (never `-0.0` or negative).
    pub fn is_provably_nonneg_f32(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return !k.is_nan() && k.is_sign_positive();
        }
        if depth == 0 {
            return false;
        }
        let V::Inst(idx) = v else {
            return false;
        };
        let next = depth - 1;
        match &self.insts[idx as usize].op {
            Op::Cast(Cast::UiToFp, _) => true,
            Op::Select(_, x, y) => {
                self.is_provably_nonneg_f32(*x, next) && self.is_provably_nonneg_f32(*y, next)
            }
            Op::Call(f, args) => {
                self.funcs[*f as usize].name == "dx.op.unary.f32"
                    && args.len() == 2
                    && self.int_value(args[0]) == Some(6) // FAbs clears sign bit
            }
            _ => false,
        }
    }

    /// FAVELA (16/12): whether the f32 `v` can be a NaN only as the host's float arithmetic
    /// makes one (no NaN carried from memory, an interpolant, an integer or a move: a sign and
    /// payload of its own). It looks through bitcast pairs (f32 -> i32 -> f32, the registers'
    /// round trip) for an `fadd`/`fsub`/`fmul`/`fdiv`, a fused multiply-add (`FMad`), saturate,
    /// exp, log, sqrt or rsqrt, a conversion from an integer, or a constant that is no NaN. On
    /// the host such a NaN is the canonical one, whose narrowing by `fptrunc` is the exact
    /// path's bit for bit; the card test `fp16_forms_tests` checks those operations.
    pub fn nan_only_from_arithmetic_f32(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return !k.is_nan();
        }
        if depth == 0 {
            return false;
        }
        // FAVELA fa-gi (16/12): a value that is never a NaN is none of another kind either.
        if self.never_nan_f32(v, depth) {
            return true;
        }
        let V::Inst(idx) = v else {
            return false;
        };
        let inst = &self.insts[idx as usize];
        let float = matches!(self.types[inst.ty.0 as usize], TypeDef::Float);
        match &inst.op {
            Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::SDiv, _, _) => float,
            Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => float,
            Op::Cast(Cast::Bitcast, x) if float => {
                // i32 -> f32 of an f32 -> i32
                let V::Inst(j) = *x else { return false };
                match self.insts[j as usize].op {
                    Op::Cast(Cast::Bitcast, y) if matches!(self.types[self.type_of(y).0 as usize], TypeDef::Float) => {
                        self.nan_only_from_arithmetic_f32(y, depth - 1)
                    }
                    _ => false,
                }
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let op = args.first().and_then(|&a| self.int_value(a));
                (name == "dx.op.tertiary.f32" && op == Some(46))
                    || (name == "dx.op.unary.f32" && matches!(op, Some(7 | 21 | 23 | 24 | 25)))
                    // FAVELA fa-gi (16/12): the host's FMax/FMin (35/36) give one of their
                    // operands, or the canonical NaN.
                    || (name == "dx.op.binary.f32"
                        && matches!(op, Some(35 | 36))
                        && args.len() == 3
                        && self.nan_only_from_arithmetic_f32(args[1], depth - 1)
                        && self.nan_only_from_arithmetic_f32(args[2], depth - 1))
            }
            // FAVELA fa-gi (16/12): a select gives one of its two values.
            Op::Select(_, x, y) if float => {
                self.nan_only_from_arithmetic_f32(*x, depth - 1) && self.nan_only_from_arithmetic_f32(*y, depth - 1)
            }
            _ => false,
        }
    }

    /// FAVELA fa-gi (16/12): whether the f32 `v` is never a NaN on the host: a constant that is
    /// none; the host's FMax or FMin (`dx.op.binary.f32` 35/36) of which one operand is never a
    /// NaN (DXIL's are IEEE maxNum/minNum: of a NaN and a number, the number; the translator's
    /// `med3` relies on the same, and NVIDIA's `FMNMX` swallows a NaN, see `fract`); a select of
    /// two such values. It looks through bitcast pairs (f32 -> i32 -> f32). The console clamps a
    /// value with `v_med3_f32(x, -65504, limit)` before `v_cvt_f16_f32` (the GI programs
    /// 17e73620 and 0a5d4f90): such a value needs no NaN repair in the safe native 16-bit form.
    pub fn never_nan_f32(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return !k.is_nan();
        }
        if depth == 0 {
            return false;
        }
        let V::Inst(idx) = v else {
            return false;
        };
        let inst = &self.insts[idx as usize];
        if !matches!(self.types[inst.ty.0 as usize], TypeDef::Float) {
            return false;
        }
        match &inst.op {
            Op::Cast(Cast::Bitcast, x) => {
                let V::Inst(j) = *x else { return false };
                match self.insts[j as usize].op {
                    Op::Cast(Cast::Bitcast, y) if matches!(self.types[self.type_of(y).0 as usize], TypeDef::Float) => {
                        self.never_nan_f32(y, depth - 1)
                    }
                    _ => false,
                }
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let op = args.first().and_then(|&a| self.int_value(a));
                name == "dx.op.binary.f32"
                    && matches!(op, Some(35 | 36))
                    && args.len() == 3
                    && (self.never_nan_f32(args[1], depth - 1) || self.never_nan_f32(args[2], depth - 1))
            }
            Op::Select(_, x, y) => self.never_nan_f32(*x, depth - 1) && self.never_nan_f32(*y, depth - 1),
            _ => false,
        }
    }

    #[cfg(all(test, windows))]
    pub(super) fn typed_buffer_accesses(&self) -> impl Iterator<Item = (&str, [i64; 2], Option<i64>)> {
        self.insts.iter().filter_map(move |inst| {
            let Op::Call(func, args) = &inst.op else { return None };
            let name = self.funcs[*func as usize].name.as_str();
            let store = name.starts_with("dx.op.bufferStore.");
            if !store && !name.starts_with("dx.op.bufferLoad.") {
                return None;
            }
            let V::Inst(handle) = *args.get(1)? else { return None };
            let Op::Call(annotate, props) = &self.insts[handle as usize].op else { return None };
            if self.funcs[*annotate as usize].name != "dx.op.annotateHandle" {
                return None;
            }
            let V::Const(props) = *props.get(2)? else { return None };
            let Const::Aggregate(values) = &self.consts[props as usize].1 else { return None };
            let [kind, format] = values.as_slice() else { return None };
            let props = [self.int_value(V::Const(*kind))?, self.int_value(V::Const(*format))?];
            let mask = if store { self.int_value(*args.last()?) } else { None };
            Some((name, props, mask))
        })
    }

    /// Each `cbufferLoadLegacy` on `handle`, before any clean-up: its constant row, and the
    /// value added to that row if the row is `row + value` (`None` for a constant row).
    #[cfg(test)]
    pub(super) fn cbuffer_rows(&self, handle: V) -> Vec<(i64, Option<V>)> {
        self.insts.iter().filter_map(|inst| {
            let Op::Call(func, args) = &inst.op else { return None };
            if !self.funcs[*func as usize].name.starts_with("dx.op.cbufferLoadLegacy.") || args.get(1) != Some(&handle) {
                return None;
            }
            let row = *args.get(2)?;
            if let Some(r) = self.int_value(row) {
                return Some((r, None));
            }
            let V::Inst(i) = row else { return None };
            let Op::Bin(Bin::Add, a, b) = self.insts[i as usize].op else { return None };
            Some((self.int_value(a)?, Some(b)))
        }).collect()
    }

    /// Gives constant `old` the content of `new` (both stay valid).
    pub fn replace_const(&mut self, old: V, new: V) {
        if let (V::Const(o), V::Const(n)) = (old, new) {
            self.consts[o as usize] = self.consts[n as usize].clone();
        }
    }

    /// A function declaration (or `main` with `body`), found by name.
    pub fn function(&mut self, name: &str, ty: Ty, attr: Option<Attr>, body: bool) -> V {
        if let Some(&i) = self.func_ids.get(name) {
            return V::Func(i);
        }
        let i = self.funcs.len() as u32;
        self.funcs.push(Func {
            name: name.into(),
            ty,
            attr,
            body,
        });
        self.func_ids.insert(name.into(), i);
        V::Func(i)
    }

    /// An external global of type `ty` in address space `space` (DXIL
    /// declares thread-group shared memory this way).
    pub fn global(&mut self, name: &str, ty: Ty, space: u32) -> V {
        let ptr = self.ptr_in(ty, space);
        self.globals.push(Global {
            name: name.into(),
            ty,
            ptr,
            space,
            init: None,
        });
        V::Global(self.globals.len() as u32 - 1)
    }

    /// An internal constant global initialised with the constant `init`.
    pub fn constant_global(&mut self, name: &str, init: V) -> V {
        let V::Const(i) = init else {
            panic!("a global initialised with a non-constant")
        };
        let ty = self.consts[i as usize].0;
        let g = self.global(name, ty, 0);
        if let V::Global(n) = g {
            self.globals[n as usize].init = Some(i);
        }
        g
    }

    pub fn new_block(&mut self) -> usize {
        self.blocks.push(Block::default());
        self.blocks.len() - 1
    }

    pub fn type_of(&self, v: V) -> Ty {
        match v {
            V::Global(i) => self.globals[i as usize].ptr,
            V::Const(i) => self.consts[i as usize].0,
            V::Inst(i) => self.insts[i as usize].ty,
            V::Func(i) => {
                let t = self.funcs[i as usize].ty;
                *self
                    .type_ids
                    .get(&TypeDef::Ptr(t, 0))
                    .map(|t| Ty(*t))
                    .as_ref()
                    .expect("function pointer type")
            }
        }
    }

    fn push(&mut self, block: usize, ty: Ty, op: Op) -> V {
        let i = self.insts.len() as u32;
        self.insts.push(Inst { ty, op, flags: 0 });
        // Terminators are kept apart, so a block can still grow at its end.
        self.blocks[block].body.push(i);
        V::Inst(i)
    }

    pub fn bin(&mut self, block: usize, op: Bin, a: V, b: V) -> V {
        let ty = self.type_of(a);
        self.push(block, ty, Op::Bin(op, a, b))
    }
    pub fn bin_flags(&mut self, block: usize, op: Bin, a: V, b: V, flags: u8) -> V {
        let v = self.bin(block, op, a, b);
        if flags != 0 {
            self.set_flags(v, flags);
        }
        v
    }
    pub fn set_flags(&mut self, v: V, flags: u8) {
        if let V::Inst(i) = v {
            self.insts[i as usize].flags = flags;
        }
    }
    pub fn cast(&mut self, block: usize, op: Cast, v: V, to: Ty) -> V {
        self.push(block, to, Op::Cast(op, v))
    }
    pub fn cmp(&mut self, block: usize, pred: u8, a: V, b: V) -> V {
        let t = self.int(1);
        self.push(block, t, Op::Cmp(pred, a, b))
    }
    pub fn select(&mut self, block: usize, c: V, t: V, f: V) -> V {
        let ty = self.type_of(t);
        self.push(block, ty, Op::Select(c, t, f))
    }
    pub fn extract(&mut self, block: usize, agg: V, index: u32) -> V {
        let ty = match &self.types[self.type_of(agg).0 as usize] {
            TypeDef::Struct(_, f) => f[index as usize],
            TypeDef::Array(_, t) => *t,
            t => panic!("extractvalue from {t:?}"),
        };
        self.push(block, ty, Op::Extract(agg, index))
    }
    pub fn call(&mut self, block: usize, f: V, args: Vec<V>) -> V {
        let V::Func(i) = f else {
            panic!("call of a non-function")
        };
        let TypeDef::Func(ret, _) = self.types[self.funcs[i as usize].ty.0 as usize] else {
            unreachable!()
        };
        self.push(block, ret, Op::Call(i, args))
    }
    /// A phi at the top of `block`; incoming values come with [`Module::set_phi`].
    pub fn phi(&mut self, block: usize, ty: Ty) -> V {
        let i = self.insts.len() as u32;
        self.insts.push(Inst {
            ty,
            op: Op::Phi(Vec::new()),
            flags: 0,
        });
        self.blocks[block].phis.push(i);
        V::Inst(i)
    }
    /// The address of element `index` of the array `ptr` points to.
    pub fn element(&mut self, block: usize, ptr: V, index: V) -> V {
        let TypeDef::Ptr(arr, space) = self.types[self.type_of(ptr).0 as usize] else {
            panic!("element of a non-pointer")
        };
        let TypeDef::Array(_, elem) = self.types[arr.0 as usize] else {
            panic!("element of a non-array")
        };
        let ty = self.ptr_in(elem, space);
        let zero = self.i32(0);
        self.push(block, ty, Op::Gep(arr, ptr, vec![zero, index]))
    }
    pub fn load(&mut self, block: usize, ptr: V) -> V {
        let TypeDef::Ptr(ty, _) = self.types[self.type_of(ptr).0 as usize] else {
            panic!("load from a non-pointer")
        };
        self.push(block, ty, Op::Load(ptr))
    }
    pub fn store(&mut self, block: usize, ptr: V, value: V) {
        let void = self.void();
        self.push(block, void, Op::Store(ptr, value));
    }
    /// [`Self::store`], and the store made.
    pub(crate) fn store_v(&mut self, block: usize, ptr: V, value: V) -> V {
        let void = self.void();
        self.push(block, void, Op::Store(ptr, value))
    }
    pub fn atomic(&mut self, block: usize, op: Rmw, ptr: V, value: V) -> V {
        let ty = self.type_of(value);
        self.push(block, ty, Op::AtomicRmw(op, ptr, value))
    }
    /// The old value of a compare-exchange.
    pub fn cmpxchg(&mut self, block: usize, ptr: V, expected: V, new: V) -> V {
        let (i32t, i1) = (self.type_of(new), self.int(1));
        let pair = self.ty(TypeDef::Struct(None, vec![i32t, i1]));
        let r = self.push(block, pair, Op::CmpXchg(ptr, expected, new));
        self.extract(block, r, 0)
    }

    pub fn set_phi(&mut self, phi: V, incoming: Vec<(V, usize)>) {
        let V::Inst(i) = phi else { panic!() };
        self.insts[i as usize].op = Op::Phi(incoming);
    }
    pub fn terminate(&mut self, block: usize, t: Term) {
        self.blocks[block].term = Some(t);
    }

    /// How `block` ends, once it does.
    pub fn term(&self, block: usize) -> Option<Term> {
        self.blocks[block].term
    }

    pub fn md_str(&mut self, s: &str) -> Md {
        self.mds.push(MdDef::Str(s.into()));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn md_value(&mut self, v: V) -> Md {
        let ty = self.type_of(v);
        self.mds.push(MdDef::Value(ty, v));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn md_node(&mut self, ops: Vec<Option<Md>>) -> Md {
        self.mds.push(MdDef::Node(ops));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn named_md(&mut self, name: &str, nodes: Vec<Md>) {
        self.named.push((name.into(), nodes));
    }

    /// The module as bitcode.
    /// Which instructions are written: every body instruction, the branch
    /// conditions, and whatever they read, transitively (a phi nothing reads
    /// is dropped). A worklist visits each instruction once, so a long chain
    /// of merges costs one pass, not one pass per merge.
    fn live(&self) -> Vec<bool> {
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for b in &self.blocks {
            for &i in &b.body {
                mark(&mut live, &mut work, V::Inst(i));
            }
            if let Some(Term::CondBr(c, ..)) = b.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        live
    }

    /// The blocks block `b` branches to.
    fn successors(&self, b: usize) -> Succs {
        successors(self.blocks[b].term)
    }

    /// `LARP_JOIN_EDGES` (on by default on Windows, `super::join_edges`): a block with no phi
    /// and no instruction that only jumps on (the lowering gives every forward edge into a
    /// join a block of its own, for what it computes on that edge, and most stay empty) is
    /// left out: the block before it goes straight on and the target's phis name that block.
    /// A loop whose exits all lead to one join then has one exit block, as DXC's code has, not
    /// one empty block per exit, which the AMD compiler joined behind per-lane flags. Not
    /// where the block before already reaches the target (its two sides would be one block
    /// with two values), nor for the entry. Exact: no instruction moves. A block left out
    /// keeps no way in, so [`Self::write`] (blocks reached from the entry) leaves it out.
    /// Ported from cool_fox 1e316adbe.
    pub fn skip_empty_edges(&mut self) {
        let n = self.blocks.len();
        let reached = {
            let mut seen = vec![false; n];
            let mut stack = Vec::new();
            if n > 0 {
                seen[0] = true;
                stack.push(0usize);
            }
            while let Some(b) = stack.pop() {
                for &s in self.successors(b).iter() {
                    if !seen[s] {
                        seen[s] = true;
                        stack.push(s);
                    }
                }
            }
            seen
        };
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        for b in (0..n).filter(|&b| reached[b]) {
            for &s in self.successors(b).iter() {
                preds[s].push(b);
            }
        }
        for t in 1..n {
            if !reached[t] || !self.blocks[t].phis.is_empty() || !self.blocks[t].body.is_empty() {
                continue;
            }
            let Some(Term::Br(target)) = self.blocks[t].term else {
                continue;
            };
            let [p] = preds[t][..] else { continue };
            if target == t || p == t || self.successors(p).contains(&target) {
                continue;
            }
            let to = |x: usize| if x == t { target } else { x };
            self.blocks[p].term = match self.blocks[p].term {
                Some(Term::Br(x)) => Some(Term::Br(to(x))),
                Some(Term::CondBr(c, x, y)) => Some(Term::CondBr(c, to(x), to(y))),
                other => other,
            };
            for &id in &self.blocks[target].phis {
                if let Op::Phi(incoming) = &mut self.insts[id as usize].op {
                    for (_, from) in incoming.iter_mut() {
                        if *from == t {
                            *from = p;
                        }
                    }
                }
            }
            // (no way in: not written)
            preds[t].clear();
            if let Some(k) = preds[target].iter().position(|&q| q == t) {
                preds[target][k] = p;
            }
            self.blocks[t].term = Some(Term::Ret);
        }
    }

    /// Gives every loop one latch ([`Self::split_shared_latches`],
    /// [`Self::unify_latches`]) and changes nothing else: no value is
    /// rerouted or left undefined. dxil-spirv's structurizer (vkd3d-proton
    /// v3.1-83 and later) converts programs with several returns and loops
    /// of several exits as they are, but never finishes on a header with two
    /// back edges. Its legacy structurizer, in older vkd3d-proton builds, got
    /// loops leaving both to a return and to the code after them wrong, and
    /// the NVIDIA Linux driver crashed compiling what it made of them; the
    /// module is not reshaped for those builds.
    pub fn single_latches(&mut self) {
        self.split_shared_latches();
        self.unify_latches();
    }

    /// A block that branches back to two loop headers (the inner loop's,
    /// and the outer's: "continue the outer loop" from inside the inner one)
    /// gets a latch block of its own for the outer loop, so each loop has
    /// one. dxil-spirv's structurizer never finished on a compute program
    /// with such a block.
    fn split_shared_latches(&mut self) {
        let (rpo, _, idom) = self.analyze();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        for u in rpo {
            let Some(Term::CondBr(c, t, f)) = self.blocks[u].term else { continue };
            if t == f || !dominates(t, u) || !dominates(f, u) {
                continue;
            }
            // The outer header dominates the inner one.
            let outer_is_t = dominates(t, f);
            let outer = if outer_is_t { t } else { f };
            let latch = self.new_block();
            self.terminate(latch, Term::Br(outer));
            for p in self.blocks[outer].phis.clone() {
                if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                    for x in inc.iter_mut().filter(|x| x.1 == u) {
                        x.1 = latch;
                    }
                }
            }
            self.blocks[u].term = Some(if outer_is_t {
                Term::CondBr(c, latch, f)
            } else {
                Term::CondBr(c, t, latch)
            });
        }
    }

    /// A loop header reached by two or more back edges ("continue" from
    /// two places) gets one latch block they all go through, as DXC's loops
    /// have (LLVM's loop-simplify). dxil-spirv's structurizer never finished
    /// on compute programs with such a header (the title's
    /// irradiance cache shading).
    fn unify_latches(&mut self) {
        let (rpo, preds, idom) = self.analyze();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        for &h in &rpo {
            let mut back: Vec<usize> = preds[h].iter().copied().filter(|&u| dominates(h, u)).collect();
            back.sort_unstable();
            back.dedup();
            if back.len() < 2 {
                continue;
            }
            let latch = self.new_block();
            self.terminate(latch, Term::Br(h));
            for p in self.blocks[h].phis.clone() {
                let ty = self.insts[p as usize].ty;
                let Op::Phi(incoming) = self.insts[p as usize].op.clone() else { continue };
                let (round, mut kept): (Vec<_>, Vec<_>) = incoming.into_iter().partition(|x| back.contains(&x.1));
                let Some(&(first, _)) = round.first() else { continue };
                let v = if round.iter().all(|x| x.0 == first) {
                    first
                } else {
                    let q = self.phi(latch, ty);
                    self.set_phi(q, round);
                    q
                };
                kept.push((v, latch));
                self.set_phi(V::Inst(p), kept);
            }
            let to = |b: usize| if b == h { latch } else { b };
            for &u in &back {
                self.blocks[u].term = match self.blocks[u].term {
                    Some(Term::Br(t)) => Some(Term::Br(to(t))),
                    Some(Term::CondBr(c, t, f)) => Some(Term::CondBr(c, to(t), to(f))),
                    other => other,
                };
            }
        }
    }

    /// Reverse postorder from the entry, predecessors, immediate dominators
    /// (Cooper, Harvey and Kennedy; `usize::MAX` for unreachable blocks).
    fn analyze(&self) -> (Vec<usize>, Vec<Vec<usize>>, Vec<usize>) {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let rpo = post;
        let mut order = vec![usize::MAX; n];
        for (i, &b) in rpo.iter().enumerate() {
            order[b] = i;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &rpo {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    new = if new == usize::MAX {
                        p
                    } else {
                        let (mut x, mut y) = (p, new);
                        while x != y {
                            while order[x] > order[y] {
                                x = idom[x];
                            }
                            while order[y] > order[x] {
                                y = idom[y];
                            }
                        }
                        x
                    };
                }
                if new != idom[b] {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        (rpo, preds, idom)
    }

    // Ported from larpcity/larp PR #5449 (GPL-3.0-or-later; the fold of #773 by Bud-Open).
    /// Waves of 32 (`Shader::try_fold_mesh_wave32`): folds a `32 * passes`-thread mesh shader
    /// (`passes in 2..=4`) into a single 32-lane warp (`[32, 1, 1]`) executing `passes`
    /// iterations (`flat = lane + iter * 32`), hoisting `setMeshOutputCounts`, `lane`, and
    /// loop-invariant pure setup/handles out of the loop into block `0`.
    ///
    /// Safety preconditions verified strictly before mutating anything:
    /// - Zero uninitialized globals (no LDS / TGSM).
    /// - Entry block `0` has no phis and no predecessors.
    /// - Reachable blocks contain zero `Store` / `AtomicRmw` / `CmpXchg`, zero `dx.op.barrier`,
    ///   zero UAV stores or atomics, zero non-mesh-output `Effect::Writes` intrinsics
    ///   (strict whitelist: `setMeshOutputCounts`, `emitIndices`, `storeVertexOutput*`,
    ///   `storePrimitiveOutput*`), zero `quad*` ops, zero cross-lane `wave*` ops other than
    ///   `waveReadLaneFirst` (already per-32-lane-warp on Wave32 hardware), zero `threadId`
    ///   (93), and zero non-x `threadIdInGroup` (95).
    /// - Exactly one `dx.op.setMeshOutputCounts` (168) call, in entry block `0`, with constant
    ///   vertex and primitive counts.
    /// - At least one reachable `Term::Ret`, and only one if the shader reads
    ///   `waveReadLaneFirst` (an early return could start a lane's next pass before the
    ///   others leave this one).
    ///
    /// Returns `true` iff the module was transformed; otherwise leaves `self` untouched.
    /// How many loads [`Module::hoist_fold_loads`] may take out of one
    /// folded program. Each one stays live across the whole loop, so the
    /// cap is also a register budget.
    pub(crate) const FOLD_HOIST_LIMIT: usize = 16;

    /// Take out of a folded wave32 loop the loads every pass would repeat
    /// with the same operands, moving them to entry block 0, which runs
    /// once. A load qualifies when:
    /// - it is a `rawBufferLoad`, a `textureLoad` or a
    ///   `textureSampleLevel` (an explicit LOD: no implicit derivatives,
    ///   so its value cannot depend on the pass's lanes);
    /// - its block is on every path from the loop's entry to its latch,
    ///   so the load ran on every pass anyway and moving it speculates
    ///   nothing;
    /// - every instruction operand is defined in block 0 or is a load
    ///   taken out earlier in this same walk.
    ///
    /// The fold's own preconditions are what make this sound: the program
    /// holds no store, atomic, barrier or discard, so nothing can change
    /// what a load reads between passes. Returns how many loads moved.
    pub(crate) fn hoist_fold_loads(&mut self, header: usize, latch: usize, entry: usize) -> usize {
        use std::collections::HashSet;
        // The loop's body blocks: from its entry, not expanding the latch,
        // the header or anything past them.
        let mut in_body: HashSet<usize> = HashSet::new();
        let mut stack = vec![entry];
        in_body.insert(entry);
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if s != latch && s != header && in_body.insert(s) {
                    stack.push(s);
                }
            }
        }
        // A snapshot of the body's edges, so the checks below borrow
        // nothing of `self` while the body is being rewritten.
        let edges: std::collections::HashMap<usize, Vec<usize>> = in_body
            .iter()
            .map(|&b| (b, successors(self.blocks[b].term).iter().copied().collect()))
            .collect();
        // Reverse postorder from the entry, so a load is considered after
        // the loads it may feed on.
        let mut post: Vec<usize> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut walk = vec![(entry, 0usize)];
        seen.insert(entry);
        while let Some(top) = walk.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match edges[&b].get(k) {
                Some(&s) if in_body.contains(&s) && seen.insert(s) => walk.push((s, 0)),
                Some(_) => {}
                None => {
                    post.push(b);
                    walk.pop();
                }
            }
        }
        post.reverse();
        // Whether every path from the entry to the latch goes through `b`.
        let dominates_latch = |from: usize, avoid: usize| -> bool {
            if from == avoid {
                return true;
            }
            let mut seen: HashSet<usize> = HashSet::new();
            let mut stack = vec![from];
            seen.insert(from);
            while let Some(b) = stack.pop() {
                if b == latch {
                    return false;
                }
                for &s in edges[&b].iter() {
                    if s != avoid && s != header && seen.insert(s) {
                        stack.push(s);
                    }
                }
            }
            true
        };
        let mut def_block = vec![usize::MAX; self.insts.len()];
        for (b, block) in self.blocks.iter().enumerate() {
            for &i in block.phis.iter().chain(&block.body) {
                def_block[i as usize] = b;
            }
        }
        let effects = self.effects();
        let mut hoisted: HashSet<u32> = HashSet::new();
        let mut moved = 0usize;
        for &b in &post {
            if moved >= Self::FOLD_HOIST_LIMIT {
                break;
            }
            if !dominates_latch(entry, b) {
                continue;
            }
            let ids: Vec<u32> = self.blocks[b].body.clone();
            for id in ids {
                if moved >= Self::FOLD_HOIST_LIMIT {
                    break;
                }
                let Op::Call(f, _) = &self.insts[id as usize].op else {
                    continue;
                };
                let name = self.funcs[*f as usize].name.as_str();
                let short = name.strip_prefix("dx.op.").unwrap_or(name);
                let is_load = ["rawBufferLoad", "textureLoad", "textureSampleLevel"].iter().any(|p| {
                    short == *p
                        || (short.len() > p.len()
                            && short.starts_with(p)
                            && short.as_bytes()[p.len()] == b'.')
                });
                if !is_load || self.class(&effects, id) == opt::Effect::Writes {
                    continue;
                }
                let mut ok = true;
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(o) = v
                        && def_block[o as usize] != 0
                        && !hoisted.contains(&o)
                    {
                        ok = false;
                    }
                });
                if !ok {
                    continue;
                }
                self.blocks[b].body.retain(|&x| x != id);
                self.blocks[0].body.push(id);
                hoisted.insert(id);
                moved += 1;
            }
        }
        if moved > 0 {
            FOLD_HOIST_PROGRAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            FOLD_HOIST_VALUES.fetch_add(moved as u64, std::sync::atomic::Ordering::Relaxed);
        }
        moved
    }

    /// What `roots` are computed from, added to `slice`: every instruction they read, and
    /// what those read (a join: what comes along its edges from reached blocks). False when
    /// one of them cannot be computed ahead of the program by a prologue
    /// ([`Self::fold_mesh_wave32_counted`]): a store or an exchange, a call with an effect,
    /// a lane operation other than the first lane's read. The thread's index
    /// (`tid_insts`) is in the slice and read no further: the prologue takes thread 0's.
    fn counted_slice(
        &self,
        roots: &[V],
        slice: &mut std::collections::HashSet<u32>,
        tid_insts: &std::collections::HashSet<u32>,
        reached: &[bool],
        effects: &[opt::Effect],
        def_block: &[usize],
    ) -> bool {
        let mut work: Vec<u32> = Vec::new();
        for &r in roots {
            if let V::Inst(i) = r
                && slice.insert(i)
            {
                work.push(i);
            }
        }
        while let Some(i) = work.pop() {
            if def_block[i as usize] == usize::MAX {
                return false;
            }
            if tid_insts.contains(&i) {
                continue;
            }
            let mut reads: Vec<V> = Vec::new();
            match &self.insts[i as usize].op {
                Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return false,
                Op::Phi(inc) => {
                    reads.extend(inc.iter().filter(|x| x.1 < reached.len() && reached[x.1]).map(|x| x.0));
                }
                Op::Call(_, args) => {
                    let ahead = match self.class(effects, i) {
                        opt::Effect::Pure | opt::Effect::Reads => true,
                        opt::Effect::Lanes => args.first().and_then(|&a| self.int_value(a)) == Some(118),
                        opt::Effect::Writes => false,
                    };
                    if !ahead {
                        return false;
                    }
                    reads.extend(args.iter().copied());
                }
                op => for_each_operand(op, |v| reads.push(v)),
            }
            for v in reads {
                if let V::Inst(o) = v
                    && slice.insert(o)
                {
                    work.push(o);
                }
            }
        }
        true
    }

    /// A copy of instruction `i` at the end of `block`, reading what `copy` names in place
    /// of the program's instructions.
    fn counted_copy(&mut self, i: u32, block: usize, copy: &HashMap<u32, V>) -> V {
        let mut inst = self.insts[i as usize].clone();
        map_operands(&mut inst.op, |v| {
            if let V::Inst(o) = *v
                && let Some(&n) = copy.get(&o)
            {
                *v = n;
            }
        });
        let id = self.insts.len() as u32;
        self.insts.push(inst);
        self.blocks[block].body.push(id);
        V::Inst(id)
    }

    /// The blocks `from` and what they lead to, not going on from `avoid`.
    fn reach_avoiding(&self, from: &[usize], avoid: usize) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        let mut stack: Vec<usize> = Vec::new();
        for &b in from {
            if !seen[b] {
                seen[b] = true;
                stack.push(b);
            }
        }
        while let Some(b) = stack.pop() {
            if b == avoid {
                continue;
            }
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    // FAVELA (17/12, kel-dobra; `LARP_MESH_COUNTS_FOLD`). Counts taken from the program's own
    // scalars, with no group memory and no barrier, are the idea of the Kelvaroq
    // contributors (kelvaroq-shader `emit/mesh_counts.rs`, GPL-3.0-or-later); they have no
    // fold, and the prologue under it is made here.
    /// [`Self::fold_mesh_wave32_with`] for a program whose one `setMeshOutputCounts` (in block
    /// `at`) is not a call of constants in block 0: the lowering put it where every thread
    /// passes once, with the counts as the thread computes them, and means the ones thread 0
    /// computes (the thread that sends the console's allocation request). The call cannot
    /// stay in the loop of passes (it would run once per pass, and guarded by the pass it
    /// would not dominate the writes), so a prologue ahead of the loop computes the counts
    /// once, as thread 0 does, and calls:
    ///
    /// - the slice: what the two counts are computed from ([`Self::counted_slice`]);
    /// - `e`, the prologue's last block: the lowest block on the way down the dominators to
    ///   `at` that holds a join of the slice (block 0 with none). Which way a join came is
    ///   only known by going the ways to it, so the prologue has a copy of every block on a
    ///   way from the entry to `e`, each holding the copies of its instructions of the
    ///   slice, the thread's index 0 in them, and ending as the block does (the tests of
    ///   these branches are in the slice too: the prologue goes thread 0's way);
    /// - past `e` the slice has no join: its instructions there are copied to the end of
    ///   `e`'s copy in the program's order, then the call, then the loop.
    ///
    /// Nothing runs in the prologue that thread 0 would not run: every way from the entry
    /// comes to `at` before it ends, `at` and `e` are on no cycle, and what is copied from
    /// below `e` lies in blocks every way from `e` to `at` passes. The loop keeps the whole
    /// program but the call (and block 0's pure setup, taken out as the plain fold does);
    /// what it reads of the two counts themselves it reads from the prologue, so the guards
    /// the lowering made of them test the counts declared.
    ///
    /// Refused (nothing changed, false) when the slice holds what cannot run ahead, a way
    /// ends before the counts, a block of the prologue leads out of it, or a join of the
    /// slice lies off the prologue.
    #[allow(clippy::too_many_arguments)]
    fn fold_mesh_wave32_counted(
        &mut self,
        passes: u32,
        i32t: Ty,
        counts_inst: u32,
        at: usize,
        tid_insts: &std::collections::HashSet<u32>,
        reached: &[bool],
        effects: &[opt::Effect],
        lean: bool,
        wide: bool,
    ) -> bool {
        use std::collections::HashSet;

        let old_n = self.blocks.len();
        let asked = match &self.insts[counts_inst as usize].op {
            Op::Call(_, args) if args.len() >= 3 => [args[1], args[2]],
            _ => return false,
        };
        // Where each instruction of a reached block is.
        let mut def_block = vec![usize::MAX; self.insts.len()];
        let mut def_pos = vec![0usize; self.insts.len()];
        let mut is_phi = vec![false; self.insts.len()];
        for b in (0..old_n).filter(|&b| reached[b]) {
            for &i in &self.blocks[b].phis {
                def_block[i as usize] = b;
                is_phi[i as usize] = true;
            }
            for (k, &i) in self.blocks[b].body.iter().enumerate() {
                def_block[i as usize] = b;
                def_pos[i as usize] = k;
            }
        }
        let mut slice: HashSet<u32> = HashSet::new();
        if !self.counted_slice(&asked, &mut slice, tid_insts, reached, effects, &def_block) {
            return false;
        }
        let (rpo, preds, idom) = self.analyze();
        let mut order = vec![usize::MAX; old_n];
        for (k, &b) in rpo.iter().enumerate() {
            order[b] = k;
        }
        let dominates = |a: usize, mut b: usize| loop {
            if b == a {
                break true;
            }
            if b == 0 || idom[b] == usize::MAX {
                break false;
            }
            b = idom[b];
        };
        // Lean: what every pass computes alike, and the reads of it on the way to the counts.
        let same = if lean {
            self.same_every_pass(tid_insts, effects, &rpo, &self.reach_avoiding(&[0], at))
        } else {
            Vec::new()
        };
        if wide {
            let mut roots: Vec<V> = Vec::new();
            for b in (0..old_n).filter(|&b| reached[b] && dominates(b, at)) {
                for &i in &self.blocks[b].body {
                    let read = matches!(self.insts[i as usize].op, Op::Call(..))
                        && matches!(self.class(effects, i), opt::Effect::Reads | opt::Effect::Lanes);
                    if read && same[i as usize] {
                        roots.push(V::Inst(i));
                    }
                }
            }
            if !self.counted_slice(&roots, &mut slice, tid_insts, reached, effects, &def_block) {
                return false;
            }
        }
        // The prologue's last block.
        let mut e = at;
        while e != 0 && !self.blocks[e].phis.iter().any(|p| slice.contains(p)) {
            e = idom[e];
            if e == usize::MAX {
                return false;
            }
        }
        // Every thread comes to the counts: no way from the entry ends before them.
        let before = self.reach_avoiding(&[0], at);
        if (0..old_n).any(|b| before[b] && b != at && successors(self.blocks[b].term).is_empty()) {
            return false;
        }
        // And once: neither the counts' block nor the prologue's last is on a cycle.
        for b in [at, e] {
            let next: Vec<usize> = successors(self.blocks[b].term).iter().copied().collect();
            if self.reach_avoiding(&next, usize::MAX)[b] {
                return false;
            }
        }
        // The prologue's blocks: on a way from the entry to `e`.
        let mut region = vec![false; old_n];
        {
            let ahead = self.reach_avoiding(&[0], e);
            let mut stack = vec![e];
            region[e] = true;
            while let Some(b) = stack.pop() {
                for &q in &preds[b] {
                    if !region[q] {
                        region[q] = true;
                        stack.push(q);
                    }
                }
            }
            for b in 0..old_n {
                region[b] = region[b] && ahead[b];
            }
        }
        if !region[0] {
            return false;
        }
        let mut tests: Vec<V> = Vec::new();
        for b in (0..old_n).filter(|&b| region[b] && b != e) {
            let next = successors(self.blocks[b].term);
            if next.is_empty() || next.iter().any(|&s| !region[s]) {
                return false;
            }
            if let Some(Term::CondBr(c, ..)) = self.blocks[b].term {
                tests.push(c);
            }
        }
        if !self.counted_slice(&tests, &mut slice, tid_insts, reached, effects, &def_block) {
            return false;
        }
        // The slice below `e`: no join, in blocks every way from `e` to the counts passes.
        let mut below: Vec<u32> = Vec::new();
        for &i in &slice {
            if tid_insts.contains(&i) {
                continue;
            }
            let y = def_block[i as usize];
            if region[y] {
                continue;
            }
            if is_phi[i as usize] || !dominates(e, y) || !dominates(y, at) {
                return false;
            }
            below.push(i);
        }
        below.sort_unstable_by_key(|&i| (order[def_block[i as usize]], def_pos[i as usize]));

        // --- All preconditions verified. ---
        // 1. Block 0's code leaves for `old_entry`, as in the plain fold; the loop's blocks
        //    and one block of the prologue per block on a way to `e` (block 0 for block 0).
        let old_body = std::mem::take(&mut self.blocks[0].body);
        let old_term = self.blocks[0].term.take();
        let old_entry = self.new_block();
        let loop_header = self.new_block();
        let loop_latch = self.new_block();
        let exit_block = self.new_block();
        let mut pre_of = vec![usize::MAX; old_n];
        pre_of[0] = 0;
        for &b in &rpo {
            if b != 0 && region[b] {
                pre_of[b] = self.new_block();
            }
        }
        let zero = self.i32(0);
        let fty = self.func_ty(i32t, vec![i32t]);
        self.ptr(fty);
        let flat_fn = self.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            fty,
            Some(Attr::ReadNone),
            false,
        );
        let op96 = self.i32(96);
        let lane = self.call(0, flat_fn, vec![op96]);

        let mut limit = self.i32(passes);
        // 2. The prologue, in reverse postorder (what an instruction reads is copied before
        //    it; a join's values are named once every block is done). In it the thread's
        //    index is thread 0's.
        let mut copy: HashMap<u32, V> = tid_insts.iter().map(|&t| (t, zero)).collect();
        let mut hoisted: HashSet<u32> = HashSet::new();
        let mut old_entry_body: Vec<u32> = Vec::with_capacity(old_body.len());
        let mut joins: Vec<(u32, u32)> = Vec::new();
        for &b in &rpo {
            if !region[b] {
                continue;
            }
            let pb = pre_of[b];
            let (phis, body) = if b == 0 {
                (Vec::new(), old_body.clone())
            } else {
                (self.blocks[b].phis.clone(), self.blocks[b].body.clone())
            };
            for i in phis {
                if !slice.contains(&i) {
                    continue;
                }
                let ty = self.insts[i as usize].ty;
                let new = self.phi(pb, ty);
                copy.insert(i, new);
                if let V::Inst(n) = new {
                    joins.push((i, n));
                }
            }
            for i in body {
                if i == counts_inst || tid_insts.contains(&i) {
                    continue;
                }
                if b == 0 {
                    // Block 0's pure setup that reads no thread index leaves the loop, as
                    // in the plain fold; the rest stays in the loop.
                    let mut deps_ok = self.class(effects, i) == opt::Effect::Pure;
                    if deps_ok {
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(dep) = v
                                && (tid_insts.contains(&dep) || !hoisted.contains(&dep))
                            {
                                deps_ok = false;
                            }
                        });
                    }
                    if deps_ok {
                        self.blocks[0].body.push(i);
                        hoisted.insert(i);
                        continue;
                    }
                    old_entry_body.push(i);
                }
                if slice.contains(&i) {
                    let made = self.counted_copy(i, pb, &copy);
                    copy.insert(i, made);
                }
            }
            if b == e {
                for &i in &below {
                    let made = self.counted_copy(i, pb, &copy);
                    copy.insert(i, made);
                }
                map_operands(&mut self.insts[counts_inst as usize].op, |v| {
                    if let V::Inst(o) = *v
                        && let Some(&n) = copy.get(&o)
                    {
                        *v = n;
                    }
                });
                self.blocks[pb].body.push(counts_inst);
                let declared = match &self.insts[counts_inst as usize].op {
                    Op::Call(_, args) => [args[1], args[2]],
                    _ => asked,
                };
                self.blocks[pb].term = if lean {
                    // The passes that hold a vertex or a primitive of the count: no other
                    // lane writes (every output is held within the counts). A group with no
                    // vertex or no primitive draws nothing: no pass.
                    let [v, p] = declared;
                    let more = self.cmp(pb, pred::IULT, p, v);
                    let top = self.select(pb, more, v, p);
                    let least = self.select(pb, more, p, v);
                    // (a pass holds 32 lanes, or as many times that as a thread carries: `jam`)
                    let shift = 5 + self.lanes_a_thread.max(1).ilog2();
                    let (k31, k5) = (self.i32((1 << shift) - 1), self.i32(shift));
                    let up = self.bin(pb, Bin::Add, top, k31);
                    let turns = self.bin(pb, Bin::LShr, up, k5);
                    let within = self.cmp(pb, pred::IULT, turns, limit);
                    limit = self.select(pb, within, turns, limit);
                    let none = self.cmp(pb, pred::EQ, least, zero);
                    Some(Term::CondBr(none, exit_block, loop_header))
                } else {
                    Some(Term::Br(loop_header))
                };
            } else {
                let term = if b == 0 { old_term } else { self.blocks[b].term };
                self.blocks[pb].term = match term {
                    Some(Term::Br(t)) => Some(Term::Br(pre_of[t])),
                    Some(Term::CondBr(c, t, f)) => {
                        let c = match c {
                            V::Inst(o) => copy.get(&o).copied().unwrap_or(c),
                            _ => c,
                        };
                        Some(Term::CondBr(c, pre_of[t], pre_of[f]))
                    }
                    // (not reached: a block of the prologue but its last leads on)
                    other => other,
                };
            }
        }
        for (i, new) in joins {
            let Op::Phi(inc) = &self.insts[i as usize].op else {
                continue;
            };
            let inc: Vec<(V, usize)> = inc
                .iter()
                .filter(|x| x.1 < old_n && region[x.1])
                .map(|&(v, from)| {
                    let v = match v {
                        V::Inst(o) => copy.get(&o).copied().unwrap_or(v),
                        _ => v,
                    };
                    (v, pre_of[from])
                })
                .collect();
            self.insts[new as usize].op = Op::Phi(inc);
        }

        // 3. The loop, as in the plain fold: `old_entry` takes what stayed of block 0.
        self.blocks[old_entry].body = old_entry_body;
        self.blocks[old_entry].term = old_term;
        for b in (1..old_n).filter(|&b| reached[b]) {
            for &pid in &self.blocks[b].phis {
                if let Op::Phi(inc) = &mut self.insts[pid as usize].op {
                    for (_, from) in inc.iter_mut() {
                        if *from == 0 {
                            *from = old_entry;
                        }
                    }
                }
            }
        }
        let iter = self.phi(loop_header, i32t);
        let five = self.i32(5);
        let base = self.bin(loop_header, Bin::Shl, iter, five);
        let flat = self.bin(loop_header, Bin::Add, lane, base);
        self.terminate(loop_header, Term::Br(old_entry));

        let one = self.i32(1);
        let next_iter = self.bin(loop_latch, Bin::Add, iter, one);
        let cont = self.cmp(loop_latch, pred::IULT, next_iter, limit);
        self.terminate(loop_latch, Term::CondBr(cont, loop_header, exit_block));

        self.terminate(exit_block, Term::Ret);
        self.set_phi(iter, vec![(zero, pre_of[e]), (next_iter, loop_latch)]);

        // 4. In the loop the thread's index is `flat`, the returns go to the latch, and the
        //    two counts asked are the prologue's (one value for the group: the guards made
        //    of them test what was declared, not a pass's own first lane).
        let mut swap: HashMap<u32, V> = tid_insts.iter().map(|&t| (t, flat)).collect();
        for a in asked {
            if let V::Inst(o) = a
                && !tid_insts.contains(&o)
                && let Some(&n) = copy.get(&o)
            {
                swap.insert(o, n);
            }
        }
        // Lean: what every pass computes alike is read from the prologue, where its copy
        // stands on every way to the loop, and leaves the loop.
        let mut gone: HashSet<u32> = HashSet::new();
        if lean {
            for &i in &slice {
                let y = def_block[i as usize];
                if tid_insts.contains(&i) || !same[i as usize] || (region[y] && !dominates(y, e)) {
                    continue;
                }
                if let Some(&n) = copy.get(&i) {
                    swap.insert(i, n);
                    gone.insert(i);
                }
            }
            let is_read = |i: u32| matches!(self.insts[i as usize].op, Op::Call(..)) && self.class(effects, i) == opt::Effect::Reads;
            let all = (1..old_n)
                .filter(|&b| reached[b])
                .chain(std::iter::once(old_entry))
                .flat_map(|b| self.blocks[b].body.iter())
                .filter(|&&i| is_read(i))
                .count();
            let once = gone.iter().filter(|&&i| is_read(i)).count();
            FOLD_LEAN_READS.fetch_add(all as u64, std::sync::atomic::Ordering::Relaxed);
            FOLD_LEAN_ONCE.fetch_add(once as u64, std::sync::atomic::Ordering::Relaxed);
            self.blocks[old_entry].body.retain(|id| !gone.contains(id));
        }
        for b in 1..old_n {
            if !reached[b] {
                self.blocks[b].phis.clear();
                self.blocks[b].body.clear();
                self.blocks[b].term = Some(Term::Ret);
                continue;
            }
            self.blocks[b].body.retain(|id| !tid_insts.contains(id) && *id != counts_inst && !gone.contains(id));
            self.blocks[b].phis.retain(|id| !gone.contains(id));
        }
        for b in (1..old_n)
            .filter(|&b| reached[b])
            .chain(std::iter::once(old_entry))
        {
            if matches!(self.blocks[b].term, Some(Term::Ret)) {
                self.blocks[b].term = Some(Term::Br(loop_latch));
            }
            if let Some(Term::CondBr(ref mut c, _, _)) = self.blocks[b].term
                && let V::Inst(id) = *c
                && let Some(&n) = swap.get(&id)
            {
                *c = n;
            }
            let ids: Vec<u32> = self.blocks[b]
                .phis
                .iter()
                .chain(&self.blocks[b].body)
                .copied()
                .collect();
            for id in ids {
                map_operands(&mut self.insts[id as usize].op, |v| {
                    if let V::Inst(orig) = *v
                        && let Some(&n) = swap.get(&orig)
                    {
                        *v = n;
                    }
                });
            }
        }
        if mesh_fold_hoist() {
            self.hoist_fold_loads(loop_header, loop_latch, old_entry);
        }
        if lean {
            // What only the values taken out read (the sides of a branch the prologue took).
            self.optimise(opt::DEAD);
        }
        true
    }

    // FAVELA (22/12, s27-placa15; `LARP_MESH_COUNTS_FOLD=lean`).
    /// Per instruction: whether every pass of the fold (and every lane) that runs it holds the
    /// same value. True of what is computed without the thread's index, by calls that only
    /// read (a program the fold takes writes no memory) or by the first lane's copy of such a
    /// value. A join is alike only where the way to it is: in the blocks `before` (on a way
    /// from the entry to the counts), when every branch among them is on a value alike.
    fn same_every_pass(
        &self,
        tid_insts: &std::collections::HashSet<u32>,
        effects: &[opt::Effect],
        rpo: &[usize],
        before: &[bool],
    ) -> Vec<bool> {
        let mut joins = true;
        loop {
            let mut same = vec![false; self.insts.len()];
            for &b in rpo {
                for &i in &self.blocks[b].phis {
                    same[i as usize] = joins && before[b];
                }
                for &i in &self.blocks[b].body {
                    same[i as usize] = !tid_insts.contains(&i)
                        && match &self.insts[i as usize].op {
                            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => false,
                            Op::Call(_, args) => match self.class(effects, i) {
                                opt::Effect::Pure | opt::Effect::Reads => true,
                                opt::Effect::Lanes => args.first().and_then(|&a| self.int_value(a)) == Some(118),
                                opt::Effect::Writes => false,
                            },
                            _ => true,
                        };
                }
            }
            loop {
                let mut changed = false;
                for &b in rpo {
                    for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                        if !same[i as usize] {
                            continue;
                        }
                        let mut alike = true;
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(o) = v {
                                alike &= same[o as usize];
                            }
                        });
                        if !alike {
                            same[i as usize] = false;
                            changed = true;
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
            // (the last of `before` is the counts' block: where it leads is past them)
            let split = |b: usize| match self.blocks[b].term {
                Some(Term::CondBr(V::Inst(c), t, f)) => (before[t] || before[f]) && !same[c as usize],
                _ => false,
            };
            if joins && rpo.iter().any(|&b| before[b] && split(b)) {
                joins = false;
                continue;
            }
            return same;
        }
    }

    pub(crate) fn fold_mesh_wave32(&mut self, passes: u32, i32t: Ty) -> bool {
        self.fold_mesh_wave32_with(passes, i32t, false)
    }

    /// [`Self::fold_mesh_wave32`]; with `counted` (`LARP_MESH_COUNTS_FOLD`: the lowering put
    /// the program's own counts where every thread passes) also a program whose one
    /// `setMeshOutputCounts` is not a call of constants in block 0
    /// ([`Self::fold_mesh_wave32_counted`]). Without it, and for any program whose call is
    /// one of constants in block 0, the fold is the one it was.
    pub(crate) fn fold_mesh_wave32_with(&mut self, passes: u32, i32t: Ty, counted: bool) -> bool {
        self.fold_mesh_wave32_how(passes, i32t, counted, false)
    }

    /// [`Self::fold_mesh_wave32_with`]; with `lean` (`LARP_MESH_COUNTS_FOLD=lean`), a program
    /// folded under its own counts goes round only for the passes that hold a vertex or a
    /// primitive of the count, and what every pass computes alike on the way to the counts is
    /// computed once, ahead of the loop. The caller holds every output within the counts.
    pub(crate) fn fold_mesh_wave32_how(&mut self, passes: u32, i32t: Ty, counted: bool, lean: bool) -> bool {
        use std::collections::HashSet;

        // (one pass: a group whose threads carry all its lanes, `jam`, for its own counts)
        let one = passes == 1 && counted && self.lanes_a_thread > 1;
        if !((2..=4).contains(&passes) || one) || self.blocks.is_empty() {
            return false;
        }
        // Zero LDS / uninitialized globals.
        if self.globals.iter().any(|g| g.init.is_none()) {
            return false;
        }
        if !self.blocks[0].phis.is_empty() {
            return false;
        }
        let old_n = self.blocks.len();
        let reached = self.reached();
        // Entry block 0 must have no predecessors.
        for b in (0..old_n).filter(|&b| reached[b]) {
            if successors(self.blocks[b].term).contains(&0) {
                return false;
            }
        }

        let effects = self.effects();
        let mut counts_inst: Option<u32> = None;
        let mut counted_at: Option<usize> = None;
        let mut tid_insts: HashSet<u32> = HashSet::new();
        let mut ret_count = 0usize;
        let mut reads_first_lane = false;

        for b in (0..old_n).filter(|&b| reached[b]) {
            if matches!(self.blocks[b].term, Some(Term::Ret)) {
                ret_count += 1;
            }
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                match &self.insts[i as usize].op {
                    Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return false,
                    Op::Call(f, args) => {
                        let name = self.funcs[*f as usize].name.as_str();
                        let short = name.strip_prefix("dx.op.").unwrap_or(name);
                        let code = args.first().and_then(|&a| self.int_value(a));
                        // Disallow barriers, UAV stores/atomics, discard.
                        if code == Some(80)
                            || short == "barrier"
                            || short == "discard"
                            || short.starts_with("bufferStore")
                            || short.starts_with("rawBufferStore")
                            || short.starts_with("textureStore")
                            || short.starts_with("atomic")
                        {
                            return false;
                        }
                        // Disallow all quad ops and any wave op other than waveReadLaneFirst (118).
                        if short.starts_with("quad")
                            || (short.starts_with("wave") && code != Some(118))
                        {
                            return false;
                        }
                        reads_first_lane |= code == Some(118);
                        // Strict Effect::Writes whitelist: only standard mesh output intrinsics
                        // (setMeshOutputCounts, emitIndices, storeVertexOutput*, storePrimitiveOutput*)
                        // are permitted; rejects allocateRayQuery (178), rayQuery_* (179/180/182),
                        // UAV stores/atomics, barriers, discard, or any other stateful intrinsic.
                        if self.class(&effects, i) == opt::Effect::Writes {
                            let allowed_mesh_write = code == Some(168)
                                || code == Some(169)
                                || short.starts_with("storeVertexOutput")
                                || short.starts_with("storePrimitiveOutput");
                            if !allowed_mesh_write {
                                return false;
                            }
                        }
                        // Disallow threadId (93) and non-x threadIdInGroup (95).
                        if code == Some(93) {
                            return false;
                        }
                        if code == Some(95) {
                            let comp = args.get(1).and_then(|&a| self.int_value(a));
                            if comp != Some(0) {
                                return false;
                            }
                            tid_insts.insert(i);
                        } else if code == Some(96) {
                            tid_insts.insert(i);
                        } else if code == Some(168) {
                            // setMeshOutputCounts must appear once in entry block 0 with constant counts
                            // (with `counted`: once, wherever and of whatever counts; the
                            // counted fold takes it from there or refuses).
                            if counts_inst.is_some() {
                                return false;
                            }
                            let v_const = args.get(1).is_some_and(|a| matches!(a, V::Const(_)));
                            let p_const = args.get(2).is_some_and(|a| matches!(a, V::Const(_)));
                            if b != 0 || !v_const || !p_const {
                                if !counted {
                                    return false;
                                }
                                counted_at = Some(b);
                            }
                            counts_inst = Some(i);
                        }
                    }
                    _ => {}
                }
            }
        }

        let Some(counts_inst) = counts_inst else {
            return false;
        };
        if ret_count == 0 || tid_insts.is_empty() {
            return false;
        }
        // A lane that returns early would branch to the latch and could start its next pass
        // while the others are still in this one; D3D12 does not promise they reconverge
        // first, so a later `waveReadLaneFirst` could take a lane of the next pass. None of
        // the folded programs seen in-game return early, so refusing the pair costs nothing.
        if reads_first_lane && ret_count > 1 {
            return false;
        }
        if let Some(at) = counted_at {
            // (lean: first with every read alike on the way to the counts in the prologue,
            // then with what the counts are computed from alone; a refusal changes nothing)
            return (lean && self.fold_mesh_wave32_counted(passes, i32t, counts_inst, at, &tid_insts, &reached, &effects, lean, true))
                || self.fold_mesh_wave32_counted(passes, i32t, counts_inst, at, &tid_insts, &reached, &effects, lean, false);
        }

        // --- All preconditions verified. Perform exact SSA/CFG transform. ---
        // 1. Move original block 0's body/term out and allocate `old_entry`.
        let old_body = std::mem::take(&mut self.blocks[0].body);
        let old_term = self.blocks[0].term.take();
        let old_entry = self.new_block();

        // 2. Rewrite original phis referencing predecessor block 0 to reference `old_entry`
        //    (must happen BEFORE creating `loop_header`'s `iter` phi that references block 0).
        for b in (1..old_n).filter(|&b| reached[b]) {
            for &pid in &self.blocks[b].phis {
                if let Op::Phi(inc) = &mut self.insts[pid as usize].op {
                    for (_, from) in inc.iter_mut() {
                        if *from == 0 {
                            *from = old_entry;
                        }
                    }
                }
            }
        }

        // 3. Populate block 0 (`outer_entry`): `setMeshOutputCounts`, single `lane` read,
        //    and hoisted loop-invariant pure instructions from original block 0.
        self.blocks[0].body.push(counts_inst);
        let fty = self.func_ty(i32t, vec![i32t]);
        self.ptr(fty);
        let flat_fn = self.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            fty,
            Some(Attr::ReadNone),
            false,
        );
        let op96 = self.i32(96);
        let lane = self.call(0, flat_fn, vec![op96]);

        let mut hoisted: HashSet<u32> = HashSet::new();
        let mut old_entry_body: Vec<u32> = Vec::with_capacity(old_body.len());
        for inst_id in old_body {
            if inst_id == counts_inst || tid_insts.contains(&inst_id) {
                continue;
            }
            let pure = self.class(&effects, inst_id) == opt::Effect::Pure;
            let mut deps_ok = pure;
            if deps_ok {
                for_each_operand(&self.insts[inst_id as usize].op, |v| {
                    if let V::Inst(dep) = v
                        && (tid_insts.contains(&dep) || !hoisted.contains(&dep))
                    {
                        deps_ok = false;
                    }
                });
            }
            if deps_ok {
                self.blocks[0].body.push(inst_id);
                hoisted.insert(inst_id);
            } else {
                old_entry_body.push(inst_id);
            }
        }
        self.blocks[old_entry].body = old_entry_body;
        self.blocks[old_entry].term = old_term;

        // 4. Create outer single-warp loop: outer_entry(0) -> loop_header -> old_entry -> ... -> loop_latch -> exit_block.
        let loop_header = self.new_block();
        let loop_latch = self.new_block();
        let exit_block = self.new_block();

        self.terminate(0, Term::Br(loop_header));

        let iter = self.phi(loop_header, i32t);
        let five = self.i32(5);
        let base = self.bin(loop_header, Bin::Shl, iter, five);
        let flat = self.bin(loop_header, Bin::Add, lane, base);
        self.terminate(loop_header, Term::Br(old_entry));

        let one = self.i32(1);
        let next_iter = self.bin(loop_latch, Bin::Add, iter, one);
        let limit = self.i32(passes);
        let cont = self.cmp(loop_latch, pred::IULT, next_iter, limit);
        self.terminate(loop_latch, Term::CondBr(cont, loop_header, exit_block));

        self.terminate(exit_block, Term::Ret);

        let zero = self.i32(0);
        self.set_phi(iter, vec![(zero, 0), (next_iter, loop_latch)]);

        // 5. Remove original tid calls from body blocks, rewrite all uses to `flat`,
        //    redirect all original `Term::Ret` to `Term::Br(loop_latch)`, and clean
        //    any unreachable legacy blocks.
        for b in 1..old_n {
            if !reached[b] {
                self.blocks[b].phis.clear();
                self.blocks[b].body.clear();
                self.blocks[b].term = Some(Term::Ret);
                continue;
            }
            self.blocks[b].body.retain(|id| !tid_insts.contains(id));
        }
        for b in (1..old_n)
            .filter(|&b| reached[b])
            .chain(std::iter::once(old_entry))
        {
            if matches!(self.blocks[b].term, Some(Term::Ret)) {
                self.blocks[b].term = Some(Term::Br(loop_latch));
            }
            if let Some(Term::CondBr(ref mut c, _, _)) = self.blocks[b].term
                && let V::Inst(id) = *c
                && tid_insts.contains(&id)
            {
                *c = flat;
            }
            let ids: Vec<u32> = self.blocks[b]
                .phis
                .iter()
                .chain(&self.blocks[b].body)
                .copied()
                .collect();
            for id in ids {
                map_operands(&mut self.insts[id as usize].op, |v| {
                    if let V::Inst(orig) = *v
                        && tid_insts.contains(&orig)
                    {
                        *v = flat;
                    }
                });
            }
        }
        // PLANO-0616 P2, level 1 only: take out of the folded loop the
        // loads every pass repeats (`LARP_MESH_FOLD_HOIST`).
        if mesh_fold_hoist() {
            self.hoist_fold_loads(loop_header, loop_latch, old_entry);
        }
        true
    }

    #[cfg(test)]
    pub fn write(&self) -> Vec<u8> {
        self.write_with_16bit(false)
    }

    /// [`Self::write`], with the data layout of native 16-bit types when `native_16bit`
    /// (larpcity/larp #5478).
    pub fn write_with_16bit(&self, native_16bit: bool) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes(b"BC\xC0\xDE");
        w.enter(MODULE_BLOCK, 3);
        w.record(1, &[1]); // VERSION: relative value ids

        // Attribute groups 1-4 and one list per group.
        w.enter(PARAMATTR_GROUP_BLOCK, 3);
        for (id, kinds) in [
            (1, &[18u64, 20][..]),
            (2, &[18]),
            (3, &[18, 21]),
            (4, &[12, 18]),
        ] {
            let mut r = vec![id, 0xFFFF_FFFF];
            for &k in kinds {
                r.extend([0, k]);
            }
            w.record(3, &r);
        }
        w.exit();
        w.enter(PARAMATTR_BLOCK, 3);
        for id in 1..=4 {
            w.record(2, &[id]);
        }
        w.exit();

        w.enter(TYPE_BLOCK, 4);
        w.record(1, &[self.types.len() as u64]);
        for t in &self.types {
            match t {
                TypeDef::Void => w.record(2, &[]),
                TypeDef::Half => w.record(10, &[]),
                TypeDef::Float => w.record(3, &[]),
                TypeDef::Double => w.record(4, &[]),
                TypeDef::Int(b) => w.record(7, &[u64::from(*b)]),
                TypeDef::Ptr(p, space) => w.record(8, &[u64::from(p.0), u64::from(*space)]),
                TypeDef::Array(n, e) => w.record(11, &[u64::from(*n), u64::from(e.0)]),
                TypeDef::Struct(name, fields) => {
                    let mut r = vec![0];
                    r.extend(fields.iter().map(|f| u64::from(f.0)));
                    match name {
                        Some(n) => {
                            w.record(19, &chars(n));
                            w.record(20, &r);
                        }
                        None => w.record(18, &r),
                    }
                }
                TypeDef::Func(ret, params) => {
                    let mut r = vec![0, u64::from(ret.0)];
                    r.extend(params.iter().map(|p| u64::from(p.0)));
                    w.record(21, &r);
                }
            }
        }
        w.exit();

        w.record(2, &chars("dxil-ms-dx"));
        let datalayout = if native_16bit {
            "e-m:e-p:32:32-i1:32-i8:8-i16:16-i32:32-i64:64-f16:16-f32:32-f64:64-n8:16:32:64"
        } else {
            "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64"
        };
        w.record(3, &chars(datalayout));
        let first_const = (self.globals.len() + self.funcs.len()) as u64;
        for g in &self.globals {
            // [type, address space << 2 | explicit type | constant, init id
            // + 1, linkage (external 0, internal 3), log2 alignment + 1,
            // section]
            let (constant, init, linkage) = match g.init {
                Some(i) => (1, first_const + u64::from(i) + 1, 3),
                None => (0, 0, 0),
            };
            w.record(
                7,
                &[
                    u64::from(g.ty.0),
                    u64::from(g.space) << 2 | 2 | constant,
                    init,
                    linkage,
                    3,
                    0,
                ],
            );
        }
        for f in &self.funcs {
            // [type, cc, isproto, linkage, paramattr, align, section,
            // visibility, gc, unnamed_addr, prologue, dllstorage, comdat, prefix]
            let attr = f.attr.map_or(0, |a| a as u64);
            w.record(
                8,
                &[
                    u64::from(f.ty.0),
                    0,
                    u64::from(!f.body),
                    0,
                    attr,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
            );
        }

        // Value ids: globals, functions, constants, instructions.
        let globals = self.globals.len() as u32;
        let funcs = globals + self.funcs.len() as u32;
        let const_id = |i: u32| u64::from(funcs + i);
        w.enter(CONSTANTS_BLOCK, 4);
        let mut current = None;
        for (ty, c) in &self.consts {
            if current != Some(*ty) {
                w.record(1, &[u64::from(ty.0)]);
                current = Some(*ty);
            }
            match c {
                Const::Undef => w.record(3, &[]),
                Const::Int(v) => w.record(4, &[signed(*v)]),
                Const::Half(bits) => w.record(6, &[u64::from(*bits)]),
                Const::Float(bits) => w.record(6, &[u64::from(*bits)]),
                Const::Aggregate(ids) => {
                    let r: Vec<u64> = ids.iter().map(|&i| const_id(i)).collect();
                    w.record(7, &r);
                }
            }
        }
        w.exit();

        // Phis nothing reads are left out (one register per phi makes many).
        let live = self.live();

        // Blocks are laid out in reverse postorder, so every block follows
        // its forward predecessors (drivers take a branch to an earlier
        // block for a loop's back edge).
        let succs = |b: usize| successors(self.blocks[b].term);
        let mut seen = vec![false; self.blocks.len()];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let mut pos = vec![u64::MAX; self.blocks.len()];
        for (n, &b) in post.iter().enumerate() {
            pos[b] = n as u64;
        }
        // An empty latch (only a branch back to its loop header) is folded
        // into its one predecessor, so the exiting block is the latch as in
        // DXC's loops; the AMD driver hangs on divergent loops otherwise.
        let mut preds = vec![Vec::new(); self.blocks.len()];
        for &b in &post {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        let mut fold = vec![None; self.blocks.len()];
        for &b in &post {
            let blk = &self.blocks[b];
            if let (Some(Term::Br(h)), true, [p]) = (
                blk.term,
                blk.phis.is_empty() && blk.body.is_empty(),
                &preds[b][..],
            ) && pos[h] < pos[b]
                && !succs(*p).contains(&h)
                // Not into the latch of another loop: one block would close
                // two loops (see `split_shared_latches`).
                && !succs(*p).iter().any(|&s| s != b && pos[s] <= pos[*p])
            {
                fold[b] = Some((*p, h));
            }
        }
        let layout: Vec<usize> = post.into_iter().filter(|&b| fold[b].is_none()).collect();
        let mut pos = vec![u64::MAX; self.blocks.len()];
        for (n, &b) in layout.iter().enumerate() {
            pos[b] = n as u64;
        }
        // Branch targets and phi blocks through folded latches.
        let target = |t: usize| fold[t].map_or(pos[t], |(_, h)| pos[h]);
        let from = |b: usize| fold[b].map_or(pos[b], |(p, _)| pos[p]);

        // Instruction value ids, in layout order.
        let base = funcs + self.consts.len() as u32;
        let mut ids = vec![u32::MAX; self.insts.len()];
        let mut next = base;
        for b in layout.iter().map(|&b| &self.blocks[b]) {
            for &i in b.phis.iter().filter(|&&i| live[i as usize]).chain(&b.body) {
                if !self.is_void(self.insts[i as usize].ty) {
                    ids[i as usize] = next;
                    next += 1;
                }
            }
        }
        let abs = |v: V| -> u32 {
            match v {
                V::Global(i) => i,
                V::Func(i) => globals + i,
                V::Const(i) => funcs + i,
                V::Inst(i) => {
                    let id = ids[i as usize];
                    assert_ne!(id, u32::MAX, "use of a void value");
                    id
                }
            }
        };

        w.enter(METADATA_BLOCK, 3);
        for m in &self.mds {
            match m {
                MdDef::Str(s) => w.record(1, &chars(s)),
                MdDef::Value(ty, v) => w.record(2, &[u64::from(ty.0), u64::from(abs(*v))]),
                MdDef::Node(ops) => {
                    let r: Vec<u64> = ops
                        .iter()
                        .map(|o| o.map_or(0, |m| u64::from(m.0) + 1))
                        .collect();
                    w.record(3, &r);
                }
            }
        }
        for (name, nodes) in &self.named {
            w.record(4, &chars(name));
            let r: Vec<u64> = nodes.iter().map(|m| u64::from(m.0)).collect();
            w.record(10, &r);
        }
        w.exit();
        // The metadata kinds an LLVM 3.7 module declares, as DXC writes them.
        w.enter(METADATA_BLOCK, 3);
        for (id, kind) in [
            "dbg",
            "tbaa",
            "prof",
            "fpmath",
            "range",
            "tbaa.struct",
            "invariant.load",
            "alias.scope",
            "noalias",
            "nontemporal",
            "llvm.mem.parallel_loop_access",
            "nonnull",
            "dereferenceable",
            "dereferenceable_or_null",
        ]
        .into_iter()
        .enumerate()
        {
            let mut r = vec![id as u64];
            r.extend(chars(kind));
            w.record(6, &r);
        }
        w.exit();

        w.enter(VALUE_SYMTAB_BLOCK, 4);
        let names = self.globals.iter().map(|g| &g.name);
        for (i, name) in names.chain(self.funcs.iter().map(|f| &f.name)).enumerate() {
            let mut r = vec![i as u64];
            r.extend(chars(name));
            w.record(1, &r);
        }
        w.exit();

        w.enter(FUNCTION_BLOCK, 4);
        w.record(1, &[layout.len() as u64]);
        let mut inst_id = base;
        // The operands of variable-length records, reused across them.
        let mut r: Vec<u64> = Vec::new();
        for b in layout.iter().map(|&b| &self.blocks[b]) {
            for &i in b.phis.iter().filter(|&&i| live[i as usize]).chain(&b.body) {
                let inst = &self.insts[i as usize];
                let rel = |v: V| {
                    let a = abs(v);
                    assert!(a < inst_id, "forward reference outside a phi");
                    u64::from(inst_id - a)
                };
                match &inst.op {
                    Op::Bin(op, a, b) => {
                        if inst.flags != 0
                            && matches!(self.types[inst.ty.0 as usize], TypeDef::Float | TypeDef::Half)
                        {
                            w.record(2, &[rel(*a), rel(*b), *op as u64, u64::from(inst.flags)]);
                        } else {
                            w.record(2, &[rel(*a), rel(*b), *op as u64]);
                        }
                    }
                    Op::Cast(op, v) => w.record(3, &[rel(*v), u64::from(inst.ty.0), *op as u64]),
                    Op::Cmp(p, a, b) => w.record(28, &[rel(*a), rel(*b), u64::from(*p)]),
                    Op::Select(c, t, f) => w.record(29, &[rel(*t), rel(*f), rel(*c)]),
                    Op::Extract(a, idx) => w.record(26, &[rel(*a), u64::from(*idx)]),
                    Op::Call(f, args) => {
                        r.clear();
                        r.extend([0, 1 << 15, u64::from(self.funcs[*f as usize].ty.0)]);
                        r.push(rel(V::Func(*f)));
                        r.extend(args.iter().map(|&a| rel(a)));
                        w.record(34, &r);
                    }
                    Op::Phi(incoming) => {
                        r.clear();
                        r.push(u64::from(inst.ty.0));
                        for &(v, b) in incoming {
                            r.push(signed(i64::from(inst_id) - i64::from(abs(v))));
                            r.push(from(b));
                        }
                        w.record(16, &r);
                    }
                    Op::Gep(ty, p, idx) => {
                        r.clear();
                        r.extend([0, u64::from(ty.0), rel(*p)]);
                        r.extend(idx.iter().map(|&i| rel(i)));
                        w.record(43, &r);
                    }
                    // Alignment 4 (log2 + 1), not volatile.
                    Op::Load(p) => w.record(20, &[rel(*p), u64::from(inst.ty.0), 3, 0]),
                    Op::Store(p, v) => w.record(44, &[rel(*p), rel(*v), 3, 0]),
                    // Sequentially consistent, across threads.
                    Op::AtomicRmw(op, p, v) => {
                        w.record(38, &[rel(*p), rel(*v), *op as u64, 0, 6, 1])
                    }
                    Op::CmpXchg(p, c, n) => {
                        w.record(46, &[rel(*p), rel(*c), rel(*n), 0, 6, 1, 6, 0]);
                    }
                }
                if !self.is_void(inst.ty) {
                    inst_id += 1;
                }
            }
            match b.term.expect("unterminated block") {
                Term::Ret => w.record(10, &[]),
                Term::Br(t) => w.record(11, &[target(t)]),
                Term::CondBr(c, t, f) => {
                    let a = abs(c);
                    assert!(a < inst_id);
                    w.record(11, &[target(t), target(f), u64::from(inst_id - a)]);
                }
            }
        }
        w.exit();
        w.exit();
        w.finish()
    }
}

const MODULE_BLOCK: u64 = 8;
const PARAMATTR_BLOCK: u64 = 9;
const PARAMATTR_GROUP_BLOCK: u64 = 10;
const CONSTANTS_BLOCK: u64 = 11;
const FUNCTION_BLOCK: u64 = 12;
const VALUE_SYMTAB_BLOCK: u64 = 14;
const METADATA_BLOCK: u64 = 15;
const TYPE_BLOCK: u64 = 17;

/// Calls `f` with every value `op` reads, in operand order.
fn for_each_operand(op: &Op, mut f: impl FnMut(V)) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            f(*a);
            f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            f(*a);
            f(*b);
            f(*c);
        }
        Op::Call(_, args) => args.iter().copied().for_each(f),
        Op::Phi(inc) => inc.iter().for_each(|x| f(x.0)),
        Op::Gep(_, p, idx) => {
            f(*p);
            idx.iter().copied().for_each(f);
        }
    }
}

fn map_operands(op: &mut Op, mut f: impl FnMut(&mut V)) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            f(a);
            f(b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => f(v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            f(a);
            f(b);
            f(c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(f),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| f(&mut x.0)),
        Op::Gep(_, p, idx) => {
            f(p);
            idx.iter_mut().for_each(f);
        }
    }
}

/// A block's successors (at most two), without allocating.
struct Succs {
    to: [usize; 2],
    len: usize,
}

impl std::ops::Deref for Succs {
    type Target = [usize];
    fn deref(&self) -> &[usize] {
        &self.to[..self.len]
    }
}

fn successors(term: Option<Term>) -> Succs {
    match term {
        Some(Term::Br(t)) => Succs { to: [t, 0], len: 1 },
        Some(Term::CondBr(_, t, f)) => Succs { to: [t, f], len: 2 },
        _ => Succs { to: [0, 0], len: 0 },
    }
}

fn chars(s: &str) -> Vec<u64> {
    s.bytes().map(u64::from).collect()
}

/// LLVM's signed VBR operand: magnitude shifted left, sign in bit 0.
fn signed(v: i64) -> u64 {
    if v >= 0 {
        (v as u64) << 1
    } else {
        (v.unsigned_abs() << 1) | 1
    }
}

/// The bitstream: little-endian 32-bit words filled from bit 0.
#[derive(Default)]
struct Writer {
    words: Vec<u32>,
    cur: u64,
    bits: u32,
    /// Per open block: abbreviation width, index of its length word.
    stack: Vec<(u32, usize)>,
}

impl Writer {
    fn width(&self) -> u32 {
        self.stack.last().map_or(2, |b| b.0)
    }

    fn emit(&mut self, v: u64, width: u32) {
        debug_assert!(width == 64 || v >> width == 0);
        self.cur |= v << self.bits;
        self.bits += width;
        while self.bits >= 32 {
            self.words.push(self.cur as u32);
            self.cur >>= 32;
            self.bits -= 32;
        }
    }

    fn vbr(&mut self, mut v: u64, width: u32) {
        let hi = 1u64 << (width - 1);
        while v >= hi {
            self.emit(v & (hi - 1) | hi, width);
            v >>= width - 1;
        }
        self.emit(v, width);
    }

    fn align(&mut self) {
        if self.bits > 0 {
            self.words.push(self.cur as u32);
            self.cur = 0;
            self.bits = 0;
        }
    }

    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.emit(u64::from(x), 8);
        }
    }

    fn enter(&mut self, id: u64, width: u32) {
        self.emit(1, self.width()); // ENTER_SUBBLOCK
        self.vbr(id, 8);
        self.vbr(u64::from(width), 4);
        self.align();
        self.words.push(0);
        self.stack.push((width, self.words.len()));
    }

    fn exit(&mut self) {
        self.emit(0, self.width()); // END_BLOCK
        self.align();
        let (_, start) = self.stack.pop().expect("open block");
        self.words[start - 1] = (self.words.len() - start) as u32;
    }

    /// An unabbreviated record.
    fn record(&mut self, code: u64, ops: &[u64]) {
        self.emit(3, self.width());
        self.vbr(code, 6);
        self.vbr(ops.len() as u64, 6);
        for &o in ops {
            self.vbr(o, 6);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.align();
        self.words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// `LARP_MESH_FOLD_HOIST` (PLANO-0616 P2): whether the folded mesh loop's
/// invariant loads are taken out of it. Off unless asked for.
pub(crate) fn mesh_fold_hoist() -> bool {
    if let Some(on) = TEST_MESH_FOLD_HOIST.with(|c| c.get()) {
        return on;
    }
    std::env::var("LARP_MESH_FOLD_HOIST").is_ok_and(|v| {
        let v = v.trim();
        v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
    })
}

thread_local! {
    /// [`mesh_fold_hoist`] for the tests of this thread.
    pub(crate) static TEST_MESH_FOLD_HOIST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Folded programs [`Module::hoist_fold_loads`] took loads out of, and how
/// many loads it took, since the process started.
pub(crate) static FOLD_HOIST_PROGRAMS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// See [`FOLD_HOIST_PROGRAMS`].
pub(crate) static FOLD_HOIST_VALUES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The memory reads of the programs folded lean (`LARP_MESH_COUNTS_FOLD=lean`).
pub(crate) static FOLD_LEAN_READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Of [`FOLD_LEAN_READS`], the ones read once, ahead of the passes.
pub(crate) static FOLD_LEAN_ONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn empty_edge_blocks_are_left_out() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        let f = m.function("dx.op.synthetic", fty, Some(Attr::ReadNone), false);
        let main_ty = m.func_ty(void, vec![]);
        m.function("main", main_ty, None, true);
        let (b0, e1, b2, e2, j, e3, k) = (
            m.new_block(),
            m.new_block(),
            m.new_block(),
            m.new_block(),
            m.new_block(),
            m.new_block(),
            m.new_block(),
        );
        let (zero, one) = (m.i32(0), m.i32(1));
        let c = m.cmp(b0, pred::EQ, zero, one);
        m.terminate(b0, Term::CondBr(c, e1, b2));
        m.terminate(e1, Term::Br(j));
        let x = m.call(b2, f, vec![zero, one]);
        m.terminate(b2, Term::Br(e2));
        m.terminate(e2, Term::Br(j));
        let p = m.phi(j, i32t);
        m.set_phi(p, vec![(zero, e1), (x, e2)]);
        // j also reaches k directly: its edge block on the other side stays
        m.terminate(j, Term::CondBr(c, e3, k));
        m.terminate(e3, Term::Br(k));
        let q = m.phi(k, i32t);
        m.set_phi(q, vec![(p, e3), (one, j)]);
        let _ = m.call(k, f, vec![q, p]);
        m.terminate(k, Term::Ret);
        m.skip_empty_edges();
        assert!(matches!(m.blocks[b0].term, Some(Term::CondBr(_, t, f)) if t == j && f == b2));
        assert!(matches!(m.blocks[b2].term, Some(Term::Br(t)) if t == j));
        let V::Inst(pi) = p else { unreachable!() };
        let Op::Phi(inc) = &m.insts[pi as usize].op else { panic!() };
        assert_eq!(inc.iter().map(|&(_, b)| b).collect::<Vec<_>>(), [b0, b2]);
        assert!(matches!(m.blocks[j].term, Some(Term::CondBr(_, t, f)) if t == e3 && f == k));
        assert!(matches!(m.blocks[e3].term, Some(Term::Br(t)) if t == k));
        let _ = m.write();
    }

    /// PLANO-0616 P2: of two loads in a folded loop's body, the one whose
    /// operands all come from entry block 0 leaves the loop; the one
    /// addressed by the pass's own `flat` stays.
    #[test]
    fn fold_hoist_takes_only_the_invariant_load_out() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        let load = m.function("dx.op.rawBufferLoad", fty, Some(Attr::ReadNone), false);
        let main_ty = m.func_ty(void, vec![]);
        m.function("main", main_ty, None, true);
        let (b0, header, body_b, latch, exit) = (
            m.new_block(),
            m.new_block(),
            m.new_block(),
            m.new_block(),
            m.new_block(),
        );
        let (zero, one, four) = (m.i32(0), m.i32(1), m.i32(4));
        let outside = m.call(b0, load, vec![zero, one, zero]);
        m.terminate(b0, Term::Br(header));
        let iter = m.phi(header, i32t);
        let flat = m.bin(header, Bin::Add, iter, iter);
        m.terminate(header, Term::Br(body_b));
        let invariant = m.call(body_b, load, vec![zero, outside, zero]);
        let dependent = m.call(body_b, load, vec![zero, flat, zero]);
        let _ = m.bin(body_b, Bin::Add, invariant, dependent);
        m.terminate(body_b, Term::Br(latch));
        let next = m.bin(latch, Bin::Add, iter, one);
        let cont = m.cmp(latch, pred::IULT, next, four);
        m.terminate(latch, Term::CondBr(cont, header, exit));
        m.terminate(exit, Term::Ret);
        m.set_phi(iter, vec![(zero, b0), (next, latch)]);
        let V::Inst(inv_id) = invariant else { unreachable!() };
        let V::Inst(dep_id) = dependent else { unreachable!() };
        assert_eq!(m.hoist_fold_loads(header, latch, body_b), 1);
        assert!(m.blocks[b0].body.contains(&inv_id), "the invariant load is in block 0");
        assert!(m.blocks[body_b].body.contains(&dep_id), "the flat-addressed load stays");
        assert!(!m.blocks[body_b].body.contains(&inv_id));
        let _ = m.write();
    }
}

