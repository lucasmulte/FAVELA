//! FAVELA s27-shader (22/12): a text listing of a module, as it is written (blocks in order,
//! phis then body), and a count of its instructions by kind: to read what the translator
//! emits for a program next to the console's own code, with no tool but ours. Only for
//! diagnosis ([`super::super::with_listing`]); nothing it makes reaches the bitcode.

use std::collections::BTreeMap;
use std::fmt::Write;

use super::{Bin, Cast, Const, Module, Op, Term, TypeDef, V};

/// Names of the `dx.op` codes the translator calls (DXIL's `OpCode` numbers).
fn dx_name(code: i64) -> &'static str {
    match code {
        0 => "TempRegLoad",
        1 => "TempRegStore",
        2 => "MinPrecXRegLoad",
        4 => "LoadInput",
        5 => "StoreOutput",
        6 => "FAbs",
        7 => "Saturate",
        8 => "IsNaN",
        9 => "IsInf",
        10 => "IsFinite",
        12 => "Cos",
        13 => "Sin",
        17 => "Atan",
        21 => "Exp",
        22 => "Frc",
        23 => "Log",
        24 => "Sqrt",
        25 => "Rsqrt",
        26 => "Round_ne",
        27 => "Round_ni",
        28 => "Round_pi",
        29 => "Round_z",
        30 => "Bfrev",
        31 => "Countbits",
        32 => "FirstbitLo",
        33 => "FirstbitHi",
        34 => "FirstbitSHi",
        35 => "FMax",
        36 => "FMin",
        37 => "IMax",
        38 => "IMin",
        39 => "UMax",
        40 => "UMin",
        41 => "IMul",
        42 => "UMul",
        43 => "UDiv",
        44 => "UAddc",
        45 => "USubb",
        46 => "FMad",
        47 => "Fma",
        48 => "IMad",
        49 => "UMad",
        51 => "Ibfe",
        52 => "Ubfe",
        53 => "Bfi",
        54 => "Dot2",
        55 => "Dot3",
        56 => "Dot4",
        57 => "CreateHandle",
        58 => "CBufferLoad",
        59 => "CBufferLoadLegacy",
        60 => "Sample",
        61 => "SampleBias",
        62 => "SampleLevel",
        63 => "SampleGrad",
        64 => "SampleCmp",
        65 => "SampleCmpLevelZero",
        66 => "TextureLoad",
        67 => "TextureStore",
        68 => "BufferLoad",
        69 => "BufferStore",
        70 => "BufferUpdateCounter",
        71 => "CheckAccessFullyMapped",
        72 => "GetDimensions",
        73 => "TextureGather",
        74 => "TextureGatherCmp",
        78 => "AtomicBinOp",
        79 => "AtomicCompareExchange",
        80 => "Barrier",
        81 => "CalculateLOD",
        82 => "Discard",
        83 => "DerivCoarseX",
        84 => "DerivCoarseY",
        85 => "DerivFineX",
        86 => "DerivFineY",
        93 => "ThreadId",
        94 => "GroupId",
        95 => "ThreadIdInGroup",
        96 => "FlattenedThreadIdInGroup",
        110 => "WaveIsFirstLane",
        111 => "WaveGetLaneIndex",
        112 => "WaveGetLaneCount",
        113 => "WaveAnyTrue",
        114 => "WaveAllTrue",
        115 => "WaveActiveAllEqual",
        116 => "WaveActiveBallot",
        117 => "WaveReadLaneAt",
        118 => "WaveReadLaneFirst",
        119 => "WaveActiveOp",
        120 => "WaveActiveBit",
        121 => "WavePrefixOp",
        122 => "QuadReadLaneAt",
        123 => "QuadOp",
        124 => "BitcastI16toF16",
        125 => "BitcastF16toI16",
        126 => "BitcastI32toF32",
        127 => "BitcastF32toI32",
        128 => "BitcastI64toF64",
        129 => "BitcastF64toI64",
        130 => "LegacyF32ToF16",
        131 => "LegacyF16ToF32",
        135 => "WaveAllBitCount",
        136 => "WavePrefixBitCount",
        139 => "RawBufferLoad",
        140 => "RawBufferStore",
        160 => "CreateHandleForLib",
        216 => "AnnotateHandle",
        217 => "CreateHandleFromBinding",
        218 => "CreateHandleFromHeap",
        165 => "WaveMatch",
        166 => "WaveMultiPrefixOp",
        167 => "WaveMultiPrefixBitCount",
        168 => "SetMeshOutputCounts",
        169 => "EmitIndices",
        170 => "GetMeshPayload",
        171 => "StoreVertexOutput",
        172 => "StorePrimitiveOutput",
        178..=215 => "RayQuery",
        _ => "?",
    }
}

fn bin_name(b: Bin) -> &'static str {
    match b {
        Bin::Add => "add",
        Bin::Sub => "sub",
        Bin::Mul => "mul",
        Bin::UDiv => "udiv",
        Bin::SDiv => "sdiv",
        Bin::URem => "urem",
        Bin::Shl => "shl",
        Bin::LShr => "lshr",
        Bin::AShr => "ashr",
        Bin::And => "and",
        Bin::Or => "or",
        Bin::Xor => "xor",
    }
}

fn cast_name(c: Cast) -> &'static str {
    match c {
        Cast::Trunc => "trunc",
        Cast::ZExt => "zext",
        Cast::SExt => "sext",
        Cast::FpToUi => "fptoui",
        Cast::FpToSi => "fptosi",
        Cast::UiToFp => "uitofp",
        Cast::SiToFp => "sitofp",
        Cast::FpTrunc => "fptrunc",
        Cast::FpExt => "fpext",
        Cast::Bitcast => "bitcast",
    }
}

impl Module {
    fn ty_name(&self, t: super::Ty) -> String {
        match &self.types[t.0 as usize] {
            TypeDef::Void => "void".into(),
            TypeDef::Int(b) => format!("i{b}"),
            TypeDef::Half => "half".into(),
            TypeDef::Float => "float".into(),
            TypeDef::Double => "double".into(),
            TypeDef::Ptr(p, s) => format!("{}*{}", self.ty_name(*p), if *s == 0 { String::new() } else { format!("@{s}") }),
            TypeDef::Struct(Some(n), _) => format!("%{n}"),
            TypeDef::Struct(None, f) => format!("{{{}}}", f.iter().map(|t| self.ty_name(*t)).collect::<Vec<_>>().join(",")),
            TypeDef::Array(n, t) => format!("[{n} x {}]", self.ty_name(*t)),
            TypeDef::Func(..) => "fn".into(),
        }
    }

    fn val(&self, v: V) -> String {
        match v {
            V::Global(i) => format!("@{}", self.globals[i as usize].name),
            V::Func(i) => format!("@{}", self.funcs[i as usize].name),
            V::Inst(i) => format!("%{i}"),
            V::Const(i) => match &self.consts[i as usize].1 {
                Const::Int(x) => format!("{x}"),
                Const::Half(b) => format!("h{b:#06x}"),
                Const::Float(b) => {
                    let f = f32::from_bits(*b);
                    if f.is_finite() && f == f.trunc() && f.abs() < 1e7 { format!("{f:.1}") } else { format!("{f:e}") }
                }
                Const::Undef => "undef".into(),
                Const::Aggregate(_) => format!("agg{i}"),
            },
        }
    }

    /// The `dx.op` name a call is to, or the callee's name.
    fn callee(&self, f: u32, args: &[V]) -> String {
        let name = &self.funcs[f as usize].name;
        if let Some(rest) = name.strip_prefix("dx.op.") {
            let code = args.first().and_then(|a| self.int_value(*a)).unwrap_or(-1);
            let ty = rest.rsplit('.').next().unwrap_or("");
            format!("dx.{}.{ty}", dx_name(code))
        } else {
            name.clone()
        }
    }

    /// The kind of an instruction, for [`Self::counts`].
    fn kind(&self, i: u32) -> String {
        let inst = &self.insts[i as usize];
        let ty = self.ty_name(inst.ty);
        match &inst.op {
            Op::Bin(b, ..) => format!("{} {ty}", bin_name(*b)),
            Op::Cast(c, x) => format!("{} {}>{ty}", cast_name(*c), self.ty_name(self.type_of(*x))),
            Op::Cmp(p, x, _) => format!("cmp{} {}", if *p >= 32 { "i" } else { "f" }, self.ty_name(self.type_of(*x))),
            Op::Select(..) => format!("select {ty}"),
            Op::Extract(..) => "extractvalue".into(),
            Op::Call(f, a) => self.callee(*f, a),
            Op::Phi(_) => format!("phi {ty}"),
            Op::Gep(..) => "gep".into(),
            Op::Load(_) => format!("load {ty}"),
            Op::Store(..) => "store".into(),
            Op::AtomicRmw(..) => "atomicrmw".into(),
            Op::CmpXchg(..) => "cmpxchg".into(),
        }
    }

    /// Instructions as written, by kind, and the number of blocks.
    pub(crate) fn counts(&self) -> (BTreeMap<String, usize>, usize) {
        let mut out = BTreeMap::new();
        for b in &self.blocks {
            for &i in b.phis.iter().chain(&b.body) {
                *out.entry(self.kind(i)).or_insert(0) += 1;
            }
        }
        (out, self.blocks.len())
    }

    /// The module's `main` as text (LLVM-like, ours), and its counts.
    pub(crate) fn listing(&self) -> String {
        let mut s = String::new();
        for (n, b) in self.blocks.iter().enumerate() {
            let _ = writeln!(s, "b{n}:");
            for &i in b.phis.iter().chain(&b.body) {
                let inst = &self.insts[i as usize];
                let ty = self.ty_name(inst.ty);
                let body = match &inst.op {
                    Op::Bin(op, x, y) => format!("{} {ty} {}, {}", bin_name(*op), self.val(*x), self.val(*y)),
                    Op::Cast(c, x) => format!("{} {} to {ty}", cast_name(*c), self.val(*x)),
                    Op::Cmp(p, x, y) => format!("cmp.{p} {}, {}", self.val(*x), self.val(*y)),
                    Op::Select(c, x, y) => format!("select {ty} {}, {}, {}", self.val(*c), self.val(*x), self.val(*y)),
                    Op::Extract(a, k) => format!("extract {}, {k}", self.val(*a)),
                    Op::Call(f, a) => format!(
                        "{ty} {}({})",
                        self.callee(*f, a),
                        a.iter().skip(1).map(|v| self.val(*v)).collect::<Vec<_>>().join(", ")
                    ),
                    Op::Phi(inc) => format!(
                        "phi {ty} {}",
                        inc.iter().map(|(v, b)| format!("[{}, b{b}]", self.val(*v))).collect::<Vec<_>>().join(" ")
                    ),
                    Op::Gep(_, p, ix) => format!(
                        "gep {}, {}",
                        self.val(*p),
                        ix.iter().map(|v| self.val(*v)).collect::<Vec<_>>().join(", ")
                    ),
                    Op::Load(p) => format!("load {ty} {}", self.val(*p)),
                    Op::Store(p, v) => format!("store {}, {}", self.val(*p), self.val(*v)),
                    Op::AtomicRmw(op, p, v) => format!("atomicrmw.{} {}, {}", *op as u8, self.val(*p), self.val(*v)),
                    Op::CmpXchg(p, e, n) => format!("cmpxchg {}, {}, {}", self.val(*p), self.val(*e), self.val(*n)),
                };
                let flags = if inst.flags != 0 { format!(" !f{}", inst.flags) } else { String::new() };
                let _ = if self.is_void(inst.ty) {
                    writeln!(s, "  {body}{flags}")
                } else {
                    writeln!(s, "  %{i} = {body}{flags}")
                };
            }
            let _ = match b.term {
                Some(Term::Br(t)) => writeln!(s, "  br b{t}"),
                Some(Term::CondBr(c, t, f)) => writeln!(s, "  br {}, b{t}, b{f}", self.val(c)),
                Some(Term::Ret) => writeln!(s, "  ret"),
                None => writeln!(s, "  <no terminator>"),
            };
        }
        s
    }
}
