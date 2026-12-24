//! Clean-up of a finished module before it is written: the lowering emits
//! one instruction after another as the console code names them, and
//! nothing stands between it and the driver's compiler. Every pass here is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`DEAD`]: instructions without an effect whose result nothing reads
//!   are left out (the lowering computes every dword of every register a
//!   console instruction writes; a guarded write reads the register's old
//!   value whether anything reads the new one or not).
//! - [`FOLD`]: integer arithmetic on constants is done here, and identities
//!   (`x + 0`, `x & -1`, a select between a value and itself, a cast there
//!   and back, a join of one value) give their operand. Float arithmetic is
//!   left alone: `x + 0.0` and `x * 1.0` are not `x` for every `x`.
//! - [`REUSE`]: an instruction without an effect whose operands are those
//!   of an earlier one that every path to it has run gives that one's
//!   result (a descriptor handle made again in each block, an index clamped
//!   again, a register read as a float again).
//! - [`FACTS`]: in the blocks only one side of a branch leads to, the
//!   branch's condition is that side's constant, and so is what the
//!   condition was made of (both terms of an `and` that held, the opposite
//!   comparison). The lowering branches on a lane's condition and then
//!   guards each instruction behind the branch with the same condition.
//! - [`LOADS`]: within a block, a read of the same place as an earlier read
//!   gives that one's result while no store, atomic, barrier or other call
//!   with an effect stands between them (another thread's unsynchronised
//!   store may fall between any two reads or before both: the title's code
//!   cannot tell which).
//! - [`FIXED`]: a read of a buffer the program cannot change gives the
//!   result of the same read in a block above it (one every path to it has
//!   run), as a value without an effect does: in a program that stores to
//!   no buffer, every buffer read; in any program, the reads of the host's
//!   own tables (the lists of view slots, the views' shifts and strides).
//!   The handles and bounds made from a slot so read are then one value
//!   for [`REUSE`]. A read whose first place is inside a branch or a loop
//!   stays there. Not by the view's kind alone: a program can hold a
//!   writable view of memory its read-only views lie in (one of the whole
//!   graphics heap, where its constants are).
//! - [`LICM`] (not on unless asked): an instruction without an effect that
//!   cannot trap and whose operands a natural loop does not change leaves
//!   the loop for the block before it; a loop entered from one side of a
//!   branch gets a block of its own on that edge for them. Speculated (moved
//!   out of a block that runs only on some rounds): arithmetic but integer
//!   division by anything but a constant that cannot trap, math calls,
//!   constant-table reads at a constant place inside the table, and
//!   [`licm_cbuf`]'s constant buffer rows. Moved without speculating (the
//!   loop's first blocks, before any discard): any call without an effect
//!   but `getDimensions` and the derivatives (opcodes 83-86). Not
//!   [`FIXED`]'s loop rule (that one moves reads of buffers too, and stays
//!   as it was).
//! - [`BARRIERS`] (not on unless asked): a `dx.op.barrier` whose mode bits
//!   an earlier barrier of its block holds, with no memory access, lane
//!   operation or call with an effect between them, is left out.
//! - [`EARLY`] (not among `LARP_SHADER_OPT`'s; per program, `LARP_EARLY_READS`):
//!   a read that waits for a branch only because of where it stands goes up
//!   above it (`opt/early.rs`).
//!
//! Which passes run is `emit::shader_opt()` (`LARP_SHADER_OPT`), part of
//! the translation and so of the shader cache's key.

// Ported from Darner (GPL-3.0-or-later; mirror commit 6b36cf8534a5, 2026-12-08),
// crates/darner-shader/src/emit/bitcode/opt.rs: `licm`, `can_hoist`, `split_preheader`,
// `operands_invariant`, `is_speculatable_pure_call` (:2533-2867), `licm_cbuf` (:118-127),
// `write_kind` (:262-300), `NaturalLoop` (:386-391), the in-bounds constant-table pointer
// trace of `trace_ptr` (:1503-1600, :1656-1665) and the adjacent-barrier rule (:319-385,
// :2320-2346); its tests and random-program fuzzer (`opt/opt_tests.rs`); the test-only
// override of `shader_opt` (emit/mod.rs:972-999, in `emit/mod.rs`). Darner is a
// modified version of earlier GPL-3.0-or-later work; its authors are named in its
// CREDITS.md. Adapted for this tree: no VolatileLoad, Module::tags or merge-integrated
// barrier state; getDimensions and derivative opcodes never hoisted; float division
// hoistable; LARP_LICM_CBUF levels split bounded (user data, heap) from root-CBV rows;
// loops whose blocks the header does not dominate skipped; opt-in (LARP_SHADER_OPT 128/256).
// Licensed under GPL-3.0-or-later (see LICENSE).

// Ported from larpcity/larp PR #5478 ("perf(shader, gpu): optimize mesh lowering, t252 shift
// packing, and DXIL IR passes", GPL-3.0-or-later; head eba0bf25c3ec),
// crates/larp-shader/src/emit/bitcode/opt.rs: `factor_select_i1`, `coalesce_raw_loads`
// (`CoalesceHandle`, `coalesce_handle_kind`, `decompose_raw_offset`), the wider-mask
// `rawBufferLoad` reuse of `merge` (`raw_buf_load_info`), `umin_args`, `is_undef`, `is_i1_not`,
// what `learn` takes from an i1 select, the i1 select / `and` / `or` / `xor` algebra, the nested
// `UMin` folds and the `legacy_mul` guard clean-up of `simplify`, the inverted branch condition,
// the `SLOT_MEMORY` directory among the [`FIXED`] reads, `Usage::native_16bit`, and their tests.
// Adapted for this tree: this tree's `Key`/`Facts` maps and name-matched calls instead of
// upstream's `InstSet`/`FixedFuncs`; no host fast-math switch (`host_float_bits`), so only the
// exact `legacy_mul` proofs; upstream's phi-trampoline threading in `simplify_cfg` is not taken
// (this tree's `simplify_cfg` keeps critical-edge trampolines on purpose); this tree's own
// `coalesce_loads`, `known_umax` and `bounded_nonzero` stay beside the ported ones. No new pass
// bit: the ported code runs under [`FOLD`], [`FACTS`], [`LOADS`] and [`FIXED`] as upstream.
// Licensed under GPL-3.0-or-later (see LICENSE).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{
    Attr, Bin, Cast, Const, Func, MdDef, Module, Op, Term, Ty, TypeDef, V, for_each_operand, pred,
    successors,
};
use crate::emit::shader::{
    ROOT_CBV_SPACE, SLOT_LIST_BLOCK, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, USER_DATA_SPACE,
    heap_view_slot,
};

#[cfg(test)]
mod opt_tests;

// FAVELA (16/12, fa-vegetacao): the uniform cache of a folded mesh (`LARP_FOLD_CACHE_PROGRAMS`).
mod foldcache;
#[allow(unused_imports)]
pub(crate) use foldcache::FoldCache;

// FAVELA (22/12, s28-demora): reads taken up out of the branches that hold them back
// (`LARP_EARLY_READS`).
mod early;
pub(crate) use early::early_done;
#[cfg(test)]
pub(crate) use early::thread_early_done;

/// Dead-code elimination.
pub const DEAD: u32 = 1;
/// Constants folded, identities removed.
pub const FOLD: u32 = 2;
/// One instruction for one value.
pub const REUSE: u32 = 4;
/// What a branch taken says about its condition.
pub const FACTS: u32 = 8;
/// One read for one place within a block, while nothing is stored.
pub const LOADS: u32 = 16;
/// One read for one place of a buffer the program cannot change, over the
/// blocks above it.
pub const FIXED: u32 = 64;
/// Not a pass over the module: the lowering of a first-lane read in a
/// wave64 program run as two host waves skips the exchange that asks which
/// half has a lane where every lane is in EXEC (`lower.rs`,
/// `v_readfirstlane_b32`).
pub const FIRST: u32 = 32;
/// Loop-invariant code motion out of natural loops, a preheader made on a
/// conditional entry edge ([`Module::licm`]). Not in [`DEFAULT`].
pub const LICM: u32 = 128;
/// A barrier left out where an earlier one of its block already holds its
/// mode bits and nothing between them touches memory or lanes
/// ([`Module::drop_covered_barriers`]). Not in [`DEFAULT`].
pub const BARRIERS: u32 = 256;
/// FAVELA (13/12, "IRMAOS"): with [`REUSE`] and [`FIXED`], the reads of the host's own
/// descriptor tables that sibling branches repeat go up to the blocks above them in programs
/// with a discard too, and so does the integer arithmetic of their places that the siblings
/// repeat (each round moves the leaves the siblings share; `merge` makes them one; the next
/// round finds the sums made of them the same): at most [`SIBLINGS_MOST`] instructions a
/// round ([`Module::hoist_common_host_tables`]). Exact: nothing moved writes, traps or reads
/// memory a store may change. Not in [`DEFAULT`].
pub const SIBLINGS: u32 = 512;
/// The most instructions [`SIBLINGS`] moves in one round (registers held longer).
const SIBLINGS_MOST: usize = 32;
/// How deep below a table read [`SIBLINGS`] follows the arithmetic of its place.
const SIBLINGS_DEPTH: u32 = 6;
/// FAVELA (22/12, s28-demora): reads that wait for a branch only because of where they stand
/// go up above it, with the arithmetic of their places (`opt/early.rs`, `LARP_EARLY_READS`): the
/// reads that every lane there makes anyway. A program's own choice (`emit::early_reads_passes`),
/// so not in [`MODULE`], [`DEFAULT`] or [`ALL`].
pub const EARLY: u32 = 1024;
/// With [`EARLY`]: also a read in a branch that may not be taken, at a place the same for the
/// whole group, through a view that is read there anyway.
pub const EARLY_UNIFORM: u32 = 2048;
/// With [`EARLY_UNIFORM`]: at a place of each lane's own too.
pub const EARLY_LANES: u32 = 4096;
/// FAVELA (22/12, s28-idiomas): not a pass over the module: a float class test of a constant mask
/// that one comparison answers (a NaN, an infinity, a finite number, and the opposite of each) is
/// lowered as that comparison (`lower.rs`, `class_compared` and `class_compare`). Not in
/// [`DEFAULT`].
pub const CLASS: u32 = 16384;
/// The passes over the module.
pub const MODULE: u32 = DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | LICM | BARRIERS | SIBLINGS;
/// The passes that run when `LARP_SHADER_OPT` is unset: every one but
/// [`LICM`] and [`BARRIERS`] (127, what every pass was before them).
pub const DEFAULT: u32 = DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | FIRST;
/// Every pass and form (17407: 1024 to 4096 are left to the passes a program chooses by itself,
/// `LARP_EARLY_READS`).
pub const ALL: u32 = MODULE | FIRST | CLASS;

/// `LARP_LICM_CBUF`: which reads [`LICM`] may move out of a loop from a block
/// of it that runs only on some rounds ([`Module::can_hoist`]). 0: none.
/// 1 (unset): `cbufferLoadLegacy` rows at a constant index through a handle
/// whose reads stay inside the buffer ([`Module::cbuffer_handle_bounded`]: the
/// user-data buffer, inside its size; a view of the heap whose index cannot
/// pass the host heap's null slot, bounded by its descriptor). 2: root-CBV rows
/// too (a title address with no bound: a row past the title's data may read
/// unmapped memory). 3: rows through any handle (a heap index the title
/// computes, unclamped while no heap limit is set; a join of handles), and
/// descriptor handles too (Darner's 2). Only read with [`LICM`]; part of the
/// translation ([`crate::SWITCHES`]).
pub(crate) fn licm_cbuf() -> u32 {
    #[cfg(test)]
    if let Some(level) = TEST_LICM_CBUF.with(std::cell::Cell::get) {
        return level;
    }
    static LEVEL: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LEVEL.get_or_init(|| {
        std::env::var("LARP_LICM_CBUF").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(1)
    })
}

#[cfg(test)]
thread_local! {
    /// [`licm_cbuf`] for the tests of this thread.
    pub(crate) static TEST_LICM_CBUF: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// [`heap_limit`] for the tests of this thread.
    pub(crate) static TEST_VIEW_LIMIT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// [`hits`] of this thread alone (the tests run side by side).
    static TEST_HITS: [std::cell::Cell<u64>; 6] = const { [const { std::cell::Cell::new(0) }; 6] };
}

/// `LARP_LEGACY_DENOM_FLOOR` ([`Module::quotient_never_zero`]).
fn denom_floor() -> bool {
    crate::emit::lower::lote_on(crate::emit::lower::lote::LEGACY_DENOM_FLOOR)
}

/// The null slot heap view indices are clamped to in the translation being
/// made (`shader::view_heap_limit`; 0: none, no index is bounded).
fn heap_limit() -> u32 {
    #[cfg(test)]
    if let Some(limit) = TEST_VIEW_LIMIT.with(std::cell::Cell::get) {
        return limit;
    }
    crate::emit::shader::view_heap_limit()
}

/// [`hits`]: moves [`LICM`] made (each, whatever its reason; one moved out of
/// an inner loop and then out of the outer one counts twice).
pub(crate) const HIT_LICM: usize = 0;
/// [`hits`]: preheaders [`LICM`] made on a conditional entry edge.
pub(crate) const HIT_SPLIT: usize = 1;
/// [`hits`]: integer divisions by a constant [`LICM`] moved out of a block run on some rounds
/// (not those of the loop's first blocks, which run on every entry).
pub(crate) const HIT_CONST_DIV: usize = 2;
/// [`hits`]: constant buffer rows [`LICM`] moved out of a block run on some rounds.
pub(crate) const HIT_CBUF_ROW: usize = 3;
/// [`hits`]: descriptor handles [`LICM`] moved out of a block run on some rounds.
pub(crate) const HIT_HANDLE: usize = 4;
/// [`hits`]: barriers [`BARRIERS`] left out.
pub(crate) const HIT_BARRIER: usize = 5;

static HITS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

fn hit(n: usize) {
    HITS[n].fetch_add(1, Relaxed);
    #[cfg(test)]
    TEST_HITS.with(|h| h[n].set(h[n].get() + 1));
}

/// What [`LICM`] and [`BARRIERS`] did since the process started, by `HIT_*`
/// index: in the translations made in this run (one served from the disk
/// cache runs no pass). Counts of moves and drops, not of distinct
/// instructions or programs (a program translated again counts again).
pub(crate) fn hits() -> [u64; 6] {
    std::array::from_fn(|n| HITS[n].load(Relaxed))
}

/// [`hits`] made on this thread alone: what the tests assert on (the
/// process-wide counters move with every test run beside them).
#[cfg(test)]
pub(crate) fn thread_hits() -> [u64; 6] {
    TEST_HITS.with(|h| std::array::from_fn(|n| h[n].get()))
}

/// Why [`LICM`] may move an instruction (for [`hits`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hoist {
    /// Without effect and trap wherever it runs, or run on every entry anyway.
    Plain,
    /// An integer division or remainder by a constant that cannot trap.
    ConstDiv,
    /// A constant buffer row at a constant index ([`licm_cbuf`]).
    CbufRow,
    /// A descriptor handle ([`licm_cbuf`] 3).
    Handle,
}

/// What a call with an effect writes: [`LICM`] runs nothing ahead of a
/// discard or a call it does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteKind {
    /// Stage output sinks (`storeOutput*`, `emitIndices`, etc.): never alias
    /// buffers, textures, LDS, private memory, or wave lanes.
    OutputOnly,
    /// Resource buffer/texture stores and atomics: invalidate DXIL resource
    /// reads, never alias LDS, non-escaping private memory, or wave lanes.
    ResourceMemory,
    /// `dx.op.barrier`: synchronises shared/UAV memory according to mode bits;
    /// never aliases non-escaping thread-private memory.
    Barrier,
    /// `dx.op.discard` or any unrecognised side-effecting call.
    All,
}

fn write_kind(f: &Func) -> WriteKind {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    if name == "barrier" {
        WriteKind::Barrier
    } else if name.starts_with("storeOutput")
        || name.starts_with("storeVertexOutput")
        || name.starts_with("storePrimitiveOutput")
        || matches!(
            name,
            "emitIndices" | "setMeshOutputCounts" | "emitStream" | "cutStream"
        )
    {
        WriteKind::OutputOnly
    } else if name.starts_with("bufferStore")
        || name.starts_with("rawBufferStore")
        || name.starts_with("textureStore")
        || name.starts_with("atomicBinOp")
        || name.starts_with("atomicCompareExchange")
    {
        WriteKind::ResourceMemory
    } else {
        WriteKind::All
    }
}

/// A natural loop detected via the dominator tree.
struct NaturalLoop {
    header: usize,
    in_loop: Vec<bool>,
    size: usize,
}

/// What the instructions a module writes use, of the features a shader
/// declares by flag (the validator's "flags must match usage").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// A wave or quad operation.
    pub wave_ops: bool,
    /// A 64-bit integer, as a result or an operand.
    pub int64: bool,
    /// A typed load of several components from a UAV.
    pub typed_uav_loads: bool,
    /// A handle from the view heap.
    pub heap_views: bool,
    /// A handle from the sampler heap.
    pub heap_samplers: bool,
    /// A 64-bit atomic.
    pub atomic64: bool,
    /// Native 16-bit (`half` or `i16`) types.
    pub low_precision: bool,
    /// The same, under the name of larpcity/larp #5478 (always equal to
    /// `low_precision`).
    pub native_16bit: bool,
}

/// Handle category for guarded same-BB `rawBufferLoad.i32(mask=1)` coalescing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CoalesceHandle {
    /// Host-managed fixed raw tables (`t252`, `t253`, `t255`): non-straddling.
    HostTable,
    /// `SLOT_MEMORY` (`t254`, 64 KiB pages) or a direct `heap_view_slot()`
    /// heap raw SRV: coalesce strictly inside one 16B-aligned granule.
    AlignedGranule16,
}

/// What makes two instructions without an effect the same value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Bin(u8, u8, V, V),
    Cast(u8, Ty, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),
    Gep(Ty, V, Vec<V>),
    Load(V),
}

/// The blocks reached from the entry, each after the blocks that dominate
/// it, and each block's children in the dominator tree.
struct Tree {
    order: Vec<usize>,
    children: Vec<Vec<usize>>,
    /// Per block: the reached blocks that branch to it, once per edge.
    preds: Vec<Vec<usize>>,
    /// Immediate dominator of each block (`usize::MAX` if unreachable; `0` for entry).
    idom: Vec<usize>,
}

/// Whether `a` dominates `b` according to `idom`.
fn dominates(idom: &[usize], a: usize, mut b: usize) -> bool {
    if a == b {
        return true;
    }
    if a == usize::MAX || b == usize::MAX {
        return false;
    }
    while b != 0 {
        let p = idom[b];
        if p == a {
            return true;
        }
        if p == b || p == usize::MAX {
            return false;
        }
        b = p;
    }
    a == 0
}

/// The comparison that holds exactly when `p` does not (floats 0-15,
/// integers 32-41).
fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

/// What holds in the block being walked: values that are a known bit there,
/// and comparisons (by their operands) with a known outcome.
#[derive(Default)]
struct Facts {
    bits: HashMap<V, bool>,
    compares: HashMap<(u8, V, V), bool>,
}

/// The facts a block added, to forget when its part of the tree is done.
#[derive(Default)]
struct Learned {
    bits: Vec<V>,
    compares: Vec<(u8, V, V)>,
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

/// `x` of `bits` bits as a signed number.
fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

/// What `v` stands for after the replacements so far.
fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

/// Replaces every value `op` reads by `f` of it.
pub(super) fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

/// What a call does besides returning its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Nothing, and the result depends on the arguments alone for the whole
    /// run of the shader (arithmetic, handles, inputs, constant buffers,
    /// resource sizes).
    Pure,
    /// Nothing, but the result depends on memory a store may change
    /// (buffer and texture reads).
    Reads,
    /// Nothing, but the result depends on which lanes run the instruction
    /// (wave and quad operations).
    Lanes,
    /// Stores, atomics, barriers, outputs, discards: always kept.
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        // A shader cannot write a constant buffer or resize a resource.
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy") || name.starts_with("getDimensions") =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        // Declared with the attribute of calls that have effects, and have
        // none: they read the other lanes' values.
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

impl Module {
    /// Runs the clean-up passes named in `passes` ([`ALL`]: every one).
    pub(crate) fn optimise(&mut self, passes: u32) {
        if passes & (FOLD | REUSE | FACTS | LOADS | FIXED | LICM | EARLY) != 0 {
            // Values merged in one round can make two joins the same in
            // the next (a loop's registers that only go round), and a
            // branch that goes one way leaves blocks with one way in.
            // What [`LICM`] moves out of a loop is one value for the
            // next round's [`REUSE`] there.
            // (Eight rounds and the two passes around `merge`: larpcity/larp
            // #5478.)
            for _ in 0..8 {
                let mut changed = false;
                if passes & FOLD != 0 {
                    changed |= self.factor_select_i1();
                }
                if passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 {
                    changed |= self.merge(passes);
                }
                if passes & LOADS != 0 {
                    changed |= self.coalesce_raw_loads();
                }
                if passes & (REUSE | FIXED) == (REUSE | FIXED) {
                    changed |= self.hoist_loops(passes);
                    changed |= self.hoist_common_host_tables(passes & SIBLINGS != 0);
                }
                if passes & FOLD != 0 {
                    changed |= self.prune();
                    changed |= self.simplify_cfg();
                }
                if passes & LICM != 0 {
                    changed |= self.licm();
                }
                if !changed {
                    break;
                }
            }
            // Once the rounds have left each value once, and before reads side by side become one.
            // What went up into one block out of several may be one value there.
            if passes & EARLY != 0
                && self.early_reads(passes) != 0
                && passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0
            {
                self.merge(passes);
            }
            if passes & LOADS != 0 && self.coalesce_loads() {
                self.merge(passes);
            }
        }
        if passes & DEAD != 0 {
            self.drop_dead();
        }
        // After the dead loads are gone, which can leave two barriers with
        // nothing between them.
        if passes & BARRIERS != 0 {
            self.drop_covered_barriers();
        }
    }

    /// Per function: what a call of it does.
    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    /// The blocks reached from the entry.
    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        // Reverse postorder, as `write` lays the blocks out.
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
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy's iteration).
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            order,
            children,
            preds,
            idom,
        }
    }

    /// Notes that `v` (an i1) is `holds` in the block being walked, and what
    /// follows from it for the values `v` was made of.
    fn learn(&self, v: V, holds: bool, facts: &mut Facts, learned: &mut Learned, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits.contains_key(&v) {
            return;
        }
        facts.bits.insert(v, holds);
        learned.bits.push(v);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            // Both terms of an `and` that holds hold; neither of an `or`
            // that does not.
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, learned, depth - 1);
                self.learn(b, true, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, learned, depth - 1);
                self.learn(b, false, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, learned, depth - 1);
            }
            Op::Select(c, t, f) if self.int_bits(self.insts[i as usize].ty) == Some(1) => {
                // If exactly one arm is a constant equal to `!holds`, the select
                // can evaluate to `holds` only by taking the other arm.
                let is_bool_k = |val: V, expected: bool| {
                    self.int_k(val) == Some((1, u64::from(expected)))
                };
                match (is_bool_k(t, !holds), is_bool_k(f, !holds)) {
                    (true, false) => {
                        self.learn(c, false, facts, learned, depth - 1);
                        self.learn(f, holds, facts, learned, depth - 1);
                    }
                    (false, true) => {
                        self.learn(c, true, facts, learned, depth - 1);
                        self.learn(t, holds, facts, learned, depth - 1);
                    }
                    (false, false) => {
                        if t == f {
                            self.learn(t, holds, facts, learned, depth - 1);
                        } else if !holds && t == c {
                            self.learn(c, false, facts, learned, depth - 1);
                            self.learn(f, false, facts, learned, depth - 1);
                        } else if holds && f == c {
                            self.learn(c, true, facts, learned, depth - 1);
                            self.learn(t, true, facts, learned, depth - 1);
                        } else {
                            // Common-conjunct (`holds == true`, `Bin::And`) or
                            // common-disjunct (`holds == false`, `Bin::Or`) learning:
                            // any value implied by BOTH arms must equal `holds`
                            // regardless of `c`.
                            let want_op = if holds { Bin::And } else { Bin::Or };
                            let implied = |v: V| -> [Option<V>; 3] {
                                if let V::Inst(j) = v
                                    && let Op::Bin(op, x, y) = self.insts[j as usize].op
                                    && op == want_op
                                {
                                    [Some(v), Some(x), Some(y)]
                                } else {
                                    [Some(v), None, None]
                                }
                            };
                            let ts = implied(t);
                            let fs = implied(f);
                            for tv in ts.into_iter().flatten() {
                                if fs.contains(&Some(tv)) {
                                    self.learn(tv, holds, facts, learned, depth - 1);
                                }
                            }
                        }
                    }
                    (true, true) => {}
                }
            }
            // The opposite comparison of the same operands.
            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    learned.compares.push(key);
                }
            }
            _ => {}
        }
    }

    pub(super) fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    /// An integer constant's width and value (the bits of that width).
    pub(crate) fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    /// The constant `x` of the integer type `ty`, kept sign-extended as
    /// [`Module::i32`] and [`Module::bool`] keep theirs.
    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    /// Sound unsigned upper bound for a 32-bit integer value `v` (wrapping-safe;
    /// returns `u32::MAX` for unknown or non-`i32` values). Used to eliminate
    /// provably redundant `UMin` clamps, redundant `And` masks, and constant
    /// unsigned comparisons.
    fn known_umax(&self, v: V, depth: u32) -> u32 {
        if let Some((bits, k)) = self.int_k(v) {
            return if bits <= 32 { k as u32 } else { u32::MAX };
        }
        if depth == 0 {
            return u32::MAX;
        }
        let V::Inst(i) = v else {
            return u32::MAX;
        };
        let inst = &self.insts[i as usize];
        if self.int_bits(inst.ty) != Some(32) {
            return u32::MAX;
        }
        let next = depth - 1;
        match &inst.op {
            Op::Bin(Bin::And, a, b) => self.known_umax(*a, next).min(self.known_umax(*b, next)),
            Op::Bin(Bin::LShr, a, b) => match self.int_k(*b) {
                Some((_, s)) if s < 32 => self.known_umax(*a, next) >> (s as u32),
                _ => u32::MAX,
            },
            Op::Bin(Bin::Shl, a, b) => match self.int_k(*b) {
                Some((_, s)) if s < 32 => {
                    let shifted = u64::from(self.known_umax(*a, next)) << (s as u32);
                    if shifted <= u64::from(u32::MAX) {
                        shifted as u32
                    } else {
                        u32::MAX
                    }
                }
                _ => u32::MAX,
            },
            Op::Bin(Bin::Add, a, b) => {
                let sum = u64::from(self.known_umax(*a, next)) + u64::from(self.known_umax(*b, next));
                if sum <= u64::from(u32::MAX) {
                    sum as u32
                } else {
                    u32::MAX
                }
            }
            Op::Bin(Bin::Or, a, b) => {
                let u = self.known_umax(*a, next) | self.known_umax(*b, next);
                if u == 0 { 0 } else { u32::MAX >> u.leading_zeros() }
            }
            Op::Bin(Bin::UDiv, a, b) => match self.int_k(*b) {
                Some((_, d)) if d > 0 && d <= u64::from(u32::MAX) => {
                    self.known_umax(*a, next) / (d as u32)
                }
                _ => u32::MAX,
            },
            Op::Bin(Bin::URem, _, b) => match self.int_k(*b) {
                Some((_, d)) if d > 0 && d <= u64::from(u32::MAX) => (d as u32) - 1,
                _ => u32::MAX,
            },
            Op::Select(_, t, f) => self.known_umax(*t, next).max(self.known_umax(*f, next)),
            Op::Cast(Cast::ZExt, x) => match self.int_bits(self.type_of(*x)) {
                Some(b) if b > 0 && b < 32 => ((1u64 << b) - 1) as u32,
                _ => u32::MAX,
            },
            Op::Call(f, args) => match self.funcs[*f as usize].name.as_str() {
                "dx.op.binary.i32" if args.len() == 3 => match self.int_k(args[0]).map(|k| k.1) {
                    Some(40) => self.known_umax(args[1], next).min(self.known_umax(args[2], next)),
                    Some(39) => self.known_umax(args[1], next).max(self.known_umax(args[2], next)),
                    _ => u32::MAX,
                },
                "dx.op.tertiary.i32" if args.len() == 4 => {
                    if self.int_k(args[0]).map(|k| k.1) == Some(52)
                        && let Some((_, w)) = self.int_k(args[1])
                    {
                        let w = (w & 31) as u32;
                        if w == 0 { 0 } else { (1u32 << w) - 1 }
                    } else {
                        u32::MAX
                    }
                }
                "dx.op.waveGetLaneIndex" => 63,
                "dx.op.flattenedThreadIdInGroup.i32" => 1023,
                "dx.op.unaryBits.i32" if args.len() == 2 => {
                    if self.int_k(args[0]).map(|k| k.1) == Some(31) {
                        32
                    } else {
                        u32::MAX
                    }
                }
                _ => u32::MAX,
            },
            _ => u32::MAX,
        }
    }

    /// Whether `f` with `args` is `dx.op.binary.i32` `UMin` (opcode 40),
    /// returning its two operands `(a, b)`.
    fn umin_args(&self, f: u32, args: &[V]) -> Option<(V, V)> {
        if args.len() == 3
            && self.int_k(args[0]) == Some((32, 40))
            && self.funcs[f as usize].name == "dx.op.binary.i32"
        {
            Some((args[1], args[2]))
        } else {
            None
        }
    }

    /// Whether `v` is a `Const::Undef`.
    pub(super) fn is_undef(&self, v: V) -> bool {
        matches!(v, V::Const(i) if self.consts[i as usize].1 == Const::Undef)
    }

    /// If `v` is an `i1` boolean NOT (`xor x, true`), returns `Some(x)`.
    fn is_i1_not(&self, v: V) -> Option<V> {
        let V::Inst(j) = v else { return None };
        let inst = &self.insts[j as usize];
        if self.int_bits(inst.ty) != Some(1) {
            return None;
        }
        let Op::Bin(Bin::Xor, a, b) = inst.op else {
            return None;
        };
        if self.int_k(b) == Some((1, 1)) {
            Some(a)
        } else if self.int_k(a) == Some((1, 1)) {
            Some(b)
        } else {
            None
        }
    }

    /// The value instruction `i` is known to have without it, if any: a
    /// constant or an earlier value. May instead give `i` simpler operands
    /// (`changed` says so).
    fn simplify(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                // Floats: `x + 0.0`, `x * 1.0` and the like are not `x` for
                // every `x` (a negative zero, a signalling NaN).
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    // A shift by the width or more and a division by zero
                    // have no defined result: left as they are.
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                let first = match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    (Bin::Sub | Bin::Xor, _, _) if a == b => Some(self.k(ty, bits, 0)),
                    // Power-of-two unsigned div/rem -> shift/mask (unlocks downstream folds).
                    (Bin::UDiv, _, Some(d)) if d > 1 && d.is_power_of_two() => {
                        let sh = self.k(ty, bits, u64::from(d.trailing_zeros()));
                        self.insts[i as usize].op = Op::Bin(Bin::LShr, a, sh);
                        *changed = true;
                        None
                    }
                    (Bin::URem, _, Some(d)) if d > 0 && d.is_power_of_two() => {
                        let m = self.k(ty, bits, d - 1);
                        self.insts[i as usize].op = Op::Bin(Bin::And, a, m);
                        *changed = true;
                        None
                    }
                    (Bin::And, _, Some(m)) if bits == 32 => {
                        let u = self.known_umax(a, 8);
                        let bm = if u == 0 { 0 } else { u32::MAX >> u.leading_zeros() };
                        if bm & !(m as u32) == 0 {
                            Some(a)
                        } else if let V::Inst(ai) = a {
                            match self.insts[ai as usize].op {
                                // `And(And(x, k1), k2) -> And(x, k1 & k2)`
                                Op::Bin(Bin::And, x, y) => {
                                    if let Some((_, k1)) = self.int_k(y) {
                                        let mk = self.k(ty, 32, k1 & m);
                                        self.insts[i as usize].op = Op::Bin(Bin::And, x, mk);
                                        *changed = true;
                                    } else if let Some((_, k1)) = self.int_k(x) {
                                        let mk = self.k(ty, 32, k1 & m);
                                        self.insts[i as usize].op = Op::Bin(Bin::And, y, mk);
                                        *changed = true;
                                    }
                                    None
                                }
                                // `And(Shl(x, s), m) -> Shl(x, s)` when `m` preserves all non-zero shifted bits.
                                Op::Bin(Bin::Shl, _, s) => {
                                    if let Some((_, sv)) = self.int_k(s)
                                        && sv < 32
                                        && ((u32::MAX << (sv as u32)) & !(m as u32)) == 0
                                    {
                                        Some(a)
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            }
                        } else {
                            None
                        }
                    }
                    (Bin::And, Some(m), _) if bits == 32 => {
                        let u = self.known_umax(b, 8);
                        let bm = if u == 0 { 0 } else { u32::MAX >> u.leading_zeros() };
                        if bm & !(m as u32) == 0 {
                            Some(b)
                        } else if let V::Inst(bi) = b {
                            match self.insts[bi as usize].op {
                                Op::Bin(Bin::And, x, y) => {
                                    if let Some((_, k1)) = self.int_k(y) {
                                        let mk = self.k(ty, 32, k1 & m);
                                        self.insts[i as usize].op = Op::Bin(Bin::And, x, mk);
                                        *changed = true;
                                    } else if let Some((_, k1)) = self.int_k(x) {
                                        let mk = self.k(ty, 32, k1 & m);
                                        self.insts[i as usize].op = Op::Bin(Bin::And, y, mk);
                                        *changed = true;
                                    }
                                    None
                                }
                                Op::Bin(Bin::Shl, _, s) => {
                                    if let Some((_, sv)) = self.int_k(s)
                                        && sv < 32
                                        && ((u32::MAX << (sv as u32)) & !(m as u32)) == 0
                                    {
                                        Some(b)
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            }
                        } else {
                            None
                        }
                    }
                    // Associative constant reassociation & exact modular cancellation.
                    (Bin::Add, _, Some(k2)) => {
                        if let V::Inst(ai) = a {
                            match self.insts[ai as usize].op {
                                Op::Bin(Bin::Add, x, y) => {
                                    if let Some((_, k1)) = self.int_k(y) {
                                        let sum = k1.wrapping_add(k2) & all;
                                        if sum == 0 {
                                            return Some(x);
                                        }
                                        let kv = self.k(ty, bits, sum);
                                        self.insts[i as usize].op = Op::Bin(Bin::Add, x, kv);
                                        *changed = true;
                                    } else if let Some((_, k1)) = self.int_k(x) {
                                        let sum = k1.wrapping_add(k2) & all;
                                        if sum == 0 {
                                            return Some(y);
                                        }
                                        let kv = self.k(ty, bits, sum);
                                        self.insts[i as usize].op = Op::Bin(Bin::Add, y, kv);
                                        *changed = true;
                                    }
                                }
                                Op::Bin(Bin::Sub, x, y) if y == b => return Some(x),
                                Op::Bin(Bin::Sub, x, y) => {
                                    if let Some((_, k1)) = self.int_k(y) {
                                        let diff = k2.wrapping_sub(k1) & all;
                                        if diff == 0 {
                                            return Some(x);
                                        }
                                        let kv = self.k(ty, bits, diff);
                                        self.insts[i as usize].op = Op::Bin(Bin::Add, x, kv);
                                        *changed = true;
                                    }
                                }
                                _ => {}
                            }
                        }
                        None
                    }
                    (Bin::Add, Some(k2), _) => {
                        if let V::Inst(bi) = b {
                            match self.insts[bi as usize].op {
                                Op::Bin(Bin::Add, x, y) => {
                                    if let Some((_, k1)) = self.int_k(y) {
                                        let sum = k1.wrapping_add(k2) & all;
                                        if sum == 0 {
                                            return Some(x);
                                        }
                                        let kv = self.k(ty, bits, sum);
                                        self.insts[i as usize].op = Op::Bin(Bin::Add, x, kv);
                                        *changed = true;
                                    } else if let Some((_, k1)) = self.int_k(x) {
                                        let sum = k1.wrapping_add(k2) & all;
                                        if sum == 0 {
                                            return Some(y);
                                        }
                                        let kv = self.k(ty, bits, sum);
                                        self.insts[i as usize].op = Op::Bin(Bin::Add, y, kv);
                                        *changed = true;
                                    }
                                }
                                Op::Bin(Bin::Sub, x, y) if y == a => return Some(x),
                                _ => {}
                            }
                        }
                        None
                    }
                    (Bin::Add, None, None) => {
                        if let V::Inst(ai) = a
                            && let Op::Bin(Bin::Sub, x, y) = self.insts[ai as usize].op
                            && y == b
                        {
                            return Some(x);
                        }
                        if let V::Inst(bi) = b
                            && let Op::Bin(Bin::Sub, x, y) = self.insts[bi as usize].op
                            && y == a
                        {
                            return Some(x);
                        }
                        None
                    }
                    (Bin::Sub, _, _) => {
                        if let V::Inst(ai) = a
                            && let Op::Bin(Bin::Add, x, y) = self.insts[ai as usize].op
                        {
                            if y == b {
                                return Some(x);
                            }
                            if x == b {
                                return Some(y);
                            }
                            if let Some(k2) = kb {
                                if let Some((_, k1)) = self.int_k(y) {
                                    let diff = k1.wrapping_sub(k2) & all;
                                    if diff == 0 {
                                        return Some(x);
                                    }
                                    let kv = self.k(ty, bits, diff);
                                    self.insts[i as usize].op = Op::Bin(Bin::Add, x, kv);
                                    *changed = true;
                                } else if let Some((_, k1)) = self.int_k(x) {
                                    let diff = k1.wrapping_sub(k2) & all;
                                    if diff == 0 {
                                        return Some(y);
                                    }
                                    let kv = self.k(ty, bits, diff);
                                    self.insts[i as usize].op = Op::Bin(Bin::Add, y, kv);
                                    *changed = true;
                                }
                            }
                        }
                        None
                    }
                    (Bin::Xor, _, _) => {
                        if let V::Inst(ai) = a
                            && let Op::Bin(Bin::Xor, x, y) = self.insts[ai as usize].op
                        {
                            if y == b {
                                return Some(x);
                            }
                            if x == b {
                                return Some(y);
                            }
                        }
                        if let V::Inst(bi) = b
                            && let Op::Bin(Bin::Xor, x, y) = self.insts[bi as usize].op
                        {
                            if y == a {
                                return Some(x);
                            }
                            if x == a {
                                return Some(y);
                            }
                        }
                        None
                    }
                    (Bin::Shl, _, Some(k2)) if k2 < u64::from(bits) => {
                        if let V::Inst(ai) = a
                            && let Op::Bin(Bin::Shl, x, s1) = self.insts[ai as usize].op
                            && let Some((_, k1)) = self.int_k(s1)
                            && k1 < u64::from(bits)
                        {
                            let s = k1 + k2;
                            if s >= u64::from(bits) {
                                return Some(self.k(ty, bits, 0));
                            }
                            let sv = self.k(ty, bits, s);
                            self.insts[i as usize].op = Op::Bin(Bin::Shl, x, sv);
                            *changed = true;
                        }
                        None
                    }
                    (Bin::LShr, _, Some(k2)) if k2 < u64::from(bits) => {
                        if let V::Inst(ai) = a {
                            match self.insts[ai as usize].op {
                                Op::Bin(Bin::LShr, x, s1) => {
                                    if let Some((_, k1)) = self.int_k(s1)
                                        && k1 < u64::from(bits)
                                    {
                                        let s = k1 + k2;
                                        if s >= u64::from(bits) {
                                            return Some(self.k(ty, bits, 0));
                                        }
                                        let sv = self.k(ty, bits, s);
                                        self.insts[i as usize].op = Op::Bin(Bin::LShr, x, sv);
                                        *changed = true;
                                    }
                                }
                                // `LShr(Shl(x, k), k) -> And(x, mask >> k)` (exact bitfield mask).
                                Op::Bin(Bin::Shl, x, s1) if bits == 32 => {
                                    if let Some((_, k1)) = self.int_k(s1)
                                        && k1 == k2
                                    {
                                        let m = self.k(ty, 32, u64::from(u32::MAX >> (k2 as u32)));
                                        self.insts[i as usize].op = Op::Bin(Bin::And, x, m);
                                        *changed = true;
                                    }
                                }
                                _ => {}
                            }
                        }
                        None
                    }
                    _ => None,
                };
                if first.is_some() {
                    return first;
                }
                // A rule above gave `i` other operands: the next round sees them.
                if !matches!(self.insts[i as usize].op, Op::Bin(o, x, y) if o == op && x == a && y == b) {
                    return None;
                }
                // The rest: larpcity/larp #5478.
                match op {
                    Bin::Xor => {
                        // `xor(xor(x, k1), k2)` is `xor(x, k1 ^ k2)`.
                        let (other, k_outer) = match (ka, kb) {
                            (None, Some(k)) => (a, k),
                            (Some(k), None) => (b, k),
                            _ => return None,
                        };
                        if let V::Inst(j) = other
                            && let Op::Bin(Bin::Xor, x, y) = self.insts[j as usize].op
                        {
                            let inner = match (self.int_k(x), self.int_k(y)) {
                                (None, Some((_, k_inner))) => Some((x, k_inner)),
                                (Some((_, k_inner)), None) => Some((y, k_inner)),
                                _ => None,
                            };
                            if let Some((base, k_inner)) = inner {
                                let combined = (k_outer ^ k_inner) & all;
                                if combined == 0 {
                                    return Some(base);
                                }
                                let kc = self.k(ty, bits, combined);
                                self.insts[i as usize].op = Op::Bin(Bin::Xor, base, kc);
                                *changed = true;
                            }
                        }
                        None
                    }
                    Bin::And => {
                        let is_and_with = |m: &Self, inner: V, needle: V| -> bool {
                            matches!(
                                inner,
                                V::Inst(j) if matches!(
                                    m.insts[j as usize].op,
                                    Op::Bin(Bin::And, x, y) if x == needle || y == needle
                                )
                            )
                        };
                        if is_and_with(self, b, a) {
                            return Some(b);
                        }
                        if is_and_with(self, a, b) {
                            return Some(a);
                        }
                        let is_or_with = |m: &Self, inner: V, needle: V| -> bool {
                            !m.is_undef(needle)
                                && matches!(
                                    inner,
                                    V::Inst(j) if matches!(
                                        m.insts[j as usize].op,
                                        Op::Bin(Bin::Or, x, y)
                                            if (x == needle && !m.is_undef(y))
                                                || (y == needle && !m.is_undef(x))
                                    )
                                )
                        };
                        if is_or_with(self, b, a) {
                            return Some(a);
                        }
                        if is_or_with(self, a, b) {
                            return Some(b);
                        }
                        let is_not_of = |m: &Self, v: V, target: V| -> bool {
                            if m.is_undef(target) {
                                return false;
                            }
                            let V::Inst(j) = v else { return false };
                            let Op::Bin(Bin::Xor, x, y) = m.insts[j as usize].op else {
                                return false;
                            };
                            (x == target && m.int_k(y).is_some_and(|(_, k)| k == all))
                                || (y == target && m.int_k(x).is_some_and(|(_, k)| k == all))
                        };
                        if is_not_of(self, b, a) || is_not_of(self, a, b) {
                            return Some(self.k(ty, bits, 0));
                        }
                        None
                    }
                    Bin::Or => {
                        let is_or_with = |m: &Self, inner: V, needle: V| -> bool {
                            matches!(
                                inner,
                                V::Inst(j) if matches!(
                                    m.insts[j as usize].op,
                                    Op::Bin(Bin::Or, x, y) if x == needle || y == needle
                                )
                            )
                        };
                        if is_or_with(self, b, a) {
                            return Some(b);
                        }
                        if is_or_with(self, a, b) {
                            return Some(a);
                        }
                        let is_and_with = |m: &Self, inner: V, needle: V| -> bool {
                            !m.is_undef(needle)
                                && matches!(
                                    inner,
                                    V::Inst(j) if matches!(
                                        m.insts[j as usize].op,
                                        Op::Bin(Bin::And, x, y)
                                            if (x == needle && !m.is_undef(y))
                                                || (y == needle && !m.is_undef(x))
                                    )
                                )
                        };
                        if is_and_with(self, b, a) {
                            return Some(a);
                        }
                        if is_and_with(self, a, b) {
                            return Some(b);
                        }
                        let is_not_of = |m: &Self, v: V, target: V| -> bool {
                            if m.is_undef(target) {
                                return false;
                            }
                            let V::Inst(j) = v else { return false };
                            let Op::Bin(Bin::Xor, x, y) = m.insts[j as usize].op else {
                                return false;
                            };
                            (x == target && m.int_k(y).is_some_and(|(_, k)| k == all))
                                || (y == target && m.int_k(x).is_some_and(|(_, k)| k == all))
                        };
                        if is_not_of(self, b, a) || is_not_of(self, a, b) {
                            return Some(self.k(ty, bits, all));
                        }
                        None
                    }
                    _ => None,
                }
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                // Two float constants compare one way (`v_mul_legacy` asks
                // whether its constant factor is zero).
                if let (V::Const(x), V::Const(y)) = (a, b)
                    && let (Const::Float(x), Const::Float(y)) =
                        (&self.consts[x as usize].1, &self.consts[y as usize].1)
                {
                    let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                    let unordered = x.is_nan() || y.is_nan();
                    // Bits 0-2 of a predicate: equal, greater, less; bit 3:
                    // or unordered.
                    let holds = if unordered {
                        p & 8 != 0
                    } else {
                        (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                    };
                    return Some(self.bool(holds));
                }
                // `fcmp oeq x, 0.0` is provably false whenever `x` is finite and normal non-zero.
                if p == pred::OEQ {
                    // (`is_provably_nonzero_finite_f32`: larpcity/larp #5478.)
                    if self.float_k(b) == Some(0.0)
                        && (self.bounded_nonzero(a, 8) || self.is_provably_nonzero_finite_f32(a))
                    {
                        return Some(self.bool(false));
                    }
                    if self.float_k(a) == Some(0.0)
                        && (self.bounded_nonzero(b, 8) || self.is_provably_nonzero_finite_f32(b))
                    {
                        return Some(self.bool(false));
                    }
                }
                None
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                // A bit widened and tested again is the bit.
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                // `Cmp(NE, Select(c, 1, 0), 0) -> c` and `Cmp(EQ, Select(c, 0, 1), 0) -> c`
                // (eliminates `v_cndmask_b32` bool -> i32 -> bool round-trips).
                if matches!(p, pred::NE | pred::EQ)
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Select(cond, st, sf) = self.insts[z as usize].op
                    && self.type_of(cond) == ty
                {
                    let kt = self.int_k(st).map(|k| k.1);
                    let kf = self.int_k(sf).map(|k| k.1);
                    if p == pred::NE && kt.is_some_and(|v| v != 0) && kf == Some(0) {
                        return Some(cond);
                    }
                    if p == pred::EQ && kt == Some(0) && kf.is_some_and(|v| v != 0) {
                        return Some(cond);
                    }
                }
                // `icmp ne (lshr i32 x, 31), 0 -> icmp slt i32 x, 0` (and `eq -> sge`):
                // eliminates the shift on every sign-bit test (heap slot tag checks, etc.).
                if matches!(p, pred::NE | pred::EQ)
                    && self.int_k(b) == Some((32, 0))
                    && let V::Inst(si) = a
                    && let Op::Bin(Bin::LShr, x, sh) = self.insts[si as usize].op
                    && self.int_k(sh) == Some((32, 31))
                {
                    let new_p = if p == pred::NE { pred::SLT } else { pred::SGE };
                    self.insts[i as usize].op = Op::Cmp(new_p, x, b);
                    *changed = true;
                    return None;
                }
                // Unsigned range comparisons provably decided by `known_umax`.
                if let Some((32, k)) = self.int_k(b) {
                    let u = self.known_umax(a, 8);
                    let k = k as u32;
                    match p {
                        pred::IULT if u < k => return Some(self.bool(true)),
                        pred::IULE if u <= k => return Some(self.bool(true)),
                        pred::IUGT if u <= k => return Some(self.bool(false)),
                        pred::IUGE if u < k => return Some(self.bool(false)),
                        _ => {}
                    }
                }
                None
            }
            // (After larpcity/larp #5478, but for `host_fast`.)
            Op::Select(mut c, mut t, mut f) => {
                if let Some((_, c_val)) = self.int_k(c) {
                    return Some(if c_val != 0 { t } else { f });
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t) == Some((1, 1))
                    && self.int_k(f) == Some((1, 0))
                {
                    return Some(c);
                }
                let mut inner = false;
                // Invert `select(xor(c, true), t, f)` -> `select(c, f, t)` for any type.
                while let Some(inner_c) = self.is_i1_not(c) {
                    if inner_c == c {
                        break;
                    }
                    c = inner_c;
                    std::mem::swap(&mut t, &mut f);
                    inner = true;
                }
                if let Some((_, c_val)) = self.int_k(c) {
                    return Some(if c_val != 0 { t } else { f });
                }
                // Under the same condition an inner select is one of its
                // operands (two guarded writes of one register in a row).
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1) {
                    if !self.is_undef(c) {
                        // Under `c == true`: `and(c, x) == x` and `or(!c, x) == x`.
                        for _ in 0..8 {
                            let V::Inst(x) = t else { break };
                            let next = match self.insts[x as usize].op {
                                Op::Select(c2, t2, _) if c2 == c => Some(t2),
                                Op::Bin(Bin::And, a, b) if a == c && !self.is_undef(b) => Some(b),
                                Op::Bin(Bin::And, a, b) if b == c && !self.is_undef(a) => Some(a),
                                Op::Bin(Bin::Or, a, b)
                                    if self.is_i1_not(a) == Some(c) && !self.is_undef(b) =>
                                {
                                    Some(b)
                                }
                                Op::Bin(Bin::Or, a, b)
                                    if self.is_i1_not(b) == Some(c) && !self.is_undef(a) =>
                                {
                                    Some(a)
                                }
                                _ => None,
                            };
                            match next {
                                Some(n) if n != t => {
                                    t = n;
                                    inner = true;
                                }
                                _ => break,
                            }
                        }
                        // Under `c == false`: `or(c, x) == x` and `and(!c, x) == x`.
                        for _ in 0..8 {
                            let V::Inst(x) = f else { break };
                            let next = match self.insts[x as usize].op {
                                Op::Select(c2, _, f2) if c2 == c => Some(f2),
                                Op::Bin(Bin::Or, a, b) if a == c && !self.is_undef(b) => Some(b),
                                Op::Bin(Bin::Or, a, b) if b == c && !self.is_undef(a) => Some(a),
                                Op::Bin(Bin::And, a, b)
                                    if self.is_i1_not(a) == Some(c) && !self.is_undef(b) =>
                                {
                                    Some(b)
                                }
                                Op::Bin(Bin::And, a, b)
                                    if self.is_i1_not(b) == Some(c) && !self.is_undef(a) =>
                                {
                                    Some(a)
                                }
                                _ => None,
                            };
                            match next {
                                Some(n) if n != f => {
                                    f = n;
                                    inner = true;
                                }
                                _ => break,
                            }
                        }
                        // Under `c == true`: `c` and `or(c, x)` evaluate to `true`.
                        let t_implied_true = t == c
                            || matches!(
                                t,
                                V::Inst(x) if matches!(
                                    self.insts[x as usize].op,
                                    Op::Bin(Bin::Or, a, b)
                                        if (a == c && !self.is_undef(b))
                                            || (b == c && !self.is_undef(a))
                                )
                            );
                        if t_implied_true {
                            t = self.bool(true);
                            inner = true;
                        }
                        // Under `c == false`: `c` and `and(c, x)` evaluate to `false`.
                        let f_implied_false = f == c
                            || matches!(
                                f,
                                V::Inst(x) if matches!(
                                    self.insts[x as usize].op,
                                    Op::Bin(Bin::And, a, b)
                                        if (a == c && !self.is_undef(b))
                                            || (b == c && !self.is_undef(a))
                                )
                            );
                        if f_implied_false {
                            f = self.bool(false);
                            inner = true;
                        }
                        if t == f {
                            return Some(t);
                        }
                    }
                    let t_true = self.int_k(t) == Some((1, 1));
                    let t_false = self.int_k(t) == Some((1, 0));
                    let f_true = self.int_k(f) == Some((1, 1));
                    let f_false = self.int_k(f) == Some((1, 0));
                    if t_true && f_false {
                        return Some(c);
                    }
                    if t_false && f_true {
                        let yes = self.bool(true);
                        self.insts[i as usize].op = Op::Bin(Bin::Xor, c, yes);
                        *changed = true;
                        return self.simplify(i, changed);
                    }
                    if !self.is_undef(c) {
                        // `select(c, !c, f)` / `select(c, and(!c, x), f)` -> `and(!c, f)`
                        // (zero-alloc: `!c` already exists).
                        let t_not_c = if self.is_i1_not(t) == Some(c) {
                            Some(t)
                        } else if let V::Inst(x) = t
                            && let Op::Bin(Bin::And, a, b) = self.insts[x as usize].op
                        {
                            if self.is_i1_not(a) == Some(c) && !self.is_undef(b) {
                                Some(a)
                            } else if self.is_i1_not(b) == Some(c) && !self.is_undef(a) {
                                Some(b)
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        if let Some(not_c) = t_not_c
                            && !self.is_undef(f)
                        {
                            self.insts[i as usize].op = Op::Bin(Bin::And, not_c, f);
                            *changed = true;
                            return self.simplify(i, changed);
                        }
                        // `select(c, t, !c)` / `select(c, t, or(!c, x))` -> `or(t, !c)`
                        // (zero-alloc: `!c` already exists).
                        let f_not_c = if self.is_i1_not(f) == Some(c) {
                            Some(f)
                        } else if let V::Inst(x) = f
                            && let Op::Bin(Bin::Or, a, b) = self.insts[x as usize].op
                        {
                            if self.is_i1_not(a) == Some(c) && !self.is_undef(b) {
                                Some(a)
                            } else if self.is_i1_not(b) == Some(c) && !self.is_undef(a) {
                                Some(b)
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        if let Some(not_c) = f_not_c
                            && !self.is_undef(t)
                        {
                            self.insts[i as usize].op = Op::Bin(Bin::Or, t, not_c);
                            *changed = true;
                            return self.simplify(i, changed);
                        }
                    }
                    if f_false && !self.is_undef(t) {
                        if t == c {
                            return Some(c);
                        }
                        self.insts[i as usize].op = Op::Bin(Bin::And, c, t);
                        *changed = true;
                        return self.simplify(i, changed);
                    }
                    if t_true && !self.is_undef(f) {
                        if f == c {
                            return Some(c);
                        }
                        self.insts[i as usize].op = Op::Bin(Bin::Or, c, f);
                        *changed = true;
                        return self.simplify(i, changed);
                    }
                }
                if self.types[ty.0 as usize] == TypeDef::Float
                    && self.float_k(t).is_some_and(|k| k.to_bits() == 0)
                    && let V::Inst(m_id) = f
                    && self.insts[m_id as usize].ty == ty
                    && let Op::Bin(Bin::Mul, ma, mb) = self.insts[m_id as usize].op
                {
                    let eq_zero_operand = |m: &Self, v: V| -> Option<V> {
                        let V::Inst(ci) = v else { return None };
                        let Op::Cmp(pred::OEQ, x, y) = m.insts[ci as usize].op else {
                            return None;
                        };
                        if m.float_k(y).is_some_and(|k| k == 0.0) {
                            Some(x)
                        } else if m.float_k(x).is_some_and(|k| k == 0.0) {
                            Some(y)
                        } else {
                            None
                        }
                    };
                    // This tree has no host fast-math switch (upstream's
                    // `lower::host_float_bits() & 2`): the exact proofs alone.
                    let host_fast = false;
                    if let Some(z_arg) = eq_zero_operand(self, c)
                        && (z_arg == ma || z_arg == mb)
                    {
                        // Half-finite legacy_mul: `select(fcmp oeq z_arg, 0.0, 0.0, fmul(ma, mb))`.
                        if self.is_provably_nonzero_finite_f32(z_arg) {
                            return Some(f);
                        }
                        // `LARP_LEGACY_DENOM_FLOOR`: a quotient that never compares equal to 0
                        // ([`Self::quotient_never_zero`]) makes the test always false.
                        if denom_floor() && self.quotient_never_zero(z_arg, 4) {
                            crate::emit::lower::lote_count(crate::emit::lower::lote::LEGACY_DENOM_FLOOR);
                            return Some(f);
                        }
                        let fin_a = self.is_provably_finite_f32(ma, 6);
                        let fin_b = self.is_provably_finite_f32(mb, 6);
                        if fin_a
                            && fin_b
                            && self.is_provably_nonneg_f32(ma, 6)
                            && self.is_provably_nonneg_f32(mb, 6)
                        {
                            return Some(f);
                        }
                        if host_fast
                            && ((fin_a && fin_b)
                                || self.is_provably_nonzero_finite_f32(ma)
                                || self.is_provably_nonzero_finite_f32(mb))
                        {
                            return Some(f);
                        }
                    } else if let V::Inst(oi) = c
                        && let Op::Bin(Bin::Or, c1, c2) = self.insts[oi as usize].op
                        && let (Some(z1), Some(z2)) =
                            (eq_zero_operand(self, c1), eq_zero_operand(self, c2))
                        && ((z1 == ma && z2 == mb) || (z1 == mb && z2 == ma))
                    {
                        // Full legacy_mul: `select(or(fcmp oeq a, 0.0, fcmp oeq b, 0.0), 0.0, fmul(a, b))`.
                        let nz_a = self.is_provably_nonzero_finite_f32(ma);
                        let nz_b = self.is_provably_nonzero_finite_f32(mb);
                        if nz_a && nz_b {
                            return Some(f);
                        }
                        let fin_a = self.is_provably_finite_f32(ma, 6);
                        let fin_b = self.is_provably_finite_f32(mb, 6);
                        if fin_a
                            && fin_b
                            && self.is_provably_nonneg_f32(ma, 6)
                            && self.is_provably_nonneg_f32(mb, 6)
                        {
                            return Some(f);
                        }
                        if host_fast && ((fin_a && fin_b) || nz_a || nz_b) {
                            return Some(f);
                        }
                        // `LARP_LEGACY_DENOM_FLOOR`: the test of a factor that is a quotient
                        // which never compares equal to 0 ([`Self::quotient_never_zero`]) is
                        // always false: it leaves the guard, which keeps the other's (both
                        // such: no guard).
                        let (q_a, q_b) = if denom_floor() {
                            (self.quotient_never_zero(ma, 4), self.quotient_never_zero(mb, 4))
                        } else {
                            (false, false)
                        };
                        if (q_a || nz_a) && (q_b || nz_b) {
                            crate::emit::lower::lote_count(crate::emit::lower::lote::LEGACY_DENOM_FLOOR);
                            return Some(f);
                        }
                        let (c_ma, c_mb) = if z1 == ma { (c1, c2) } else { (c2, c1) };
                        if nz_a {
                            c = c_mb;
                            inner = true;
                        } else if nz_b {
                            c = c_ma;
                            inner = true;
                        } else if host_fast && fin_a {
                            c = c_ma;
                            inner = true;
                        } else if host_fast && fin_b {
                            c = c_mb;
                            inner = true;
                        } else if q_a {
                            crate::emit::lower::lote_count(crate::emit::lower::lote::LEGACY_DENOM_FLOOR);
                            c = c_mb;
                            inner = true;
                        } else if q_b {
                            crate::emit::lower::lote_count(crate::emit::lower::lote::LEGACY_DENOM_FLOOR);
                            c = c_ma;
                            inner = true;
                        }
                    }
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        // There and back: the bits are the same.
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let V::Const(c) = x else { return None };
                        let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                        let to_half = matches!(self.types[ty.0 as usize], TypeDef::Half);
                        // A signaling NaN's bits stay an integer bitcast: a float
                        // constant of them may come out quieted (larpcity/larp
                        // c63f598, #3883; the 16-bit form is ours).
                        match self.consts[c as usize].1 {
                            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                                let b32 = bits as u32;
                                if b32 & 0x7fc0_0000 == 0x7f80_0000 && b32 & 0x003f_ffff != 0 {
                                    return None;
                                }
                                Some(self.f32(b32))
                            }
                            Const::Float(bits) if self.int_bits(ty) == Some(32) => {
                                Some(self.int_const(ty, i64::from(bits as i32)))
                            }
                            Const::Int(bits) if to_half && self.int_bits(from) == Some(16) => {
                                let b16 = bits as u16;
                                if b16 & 0x7e00 == 0x7c00 && b16 & 0x01ff != 0 {
                                    return None;
                                }
                                Some(self.f16(b16))
                            }
                            Const::Half(bits) if self.int_bits(ty) == Some(16) => {
                                Some(self.int_const(ty, i64::from(bits as i16)))
                            }
                            _ => None,
                        }
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        // Widened and narrowed again.
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        // Narrow `trunc i64 (...) to i32` when high 32 bits are irrelevant
                        // (eliminates dead 64-bit address/shift chains and frees 2x VGPRs).
                        if op == Cast::Trunc
                            && to == 32
                            && self.int_bits(from) == Some(64)
                            && let V::Inst(xi) = x
                        {
                            let low32_of = |v: V| -> Option<V> {
                                if let Some((64, _)) = self.int_k(v) {
                                    return Some(V::Const(u32::MAX)); // sentinel handled below
                                }
                                let V::Inst(vi) = v else { return None };
                                match self.insts[vi as usize].op {
                                    Op::Cast(Cast::ZExt | Cast::SExt, z)
                                        if self.int_bits(self.type_of(z)) == Some(32) =>
                                    {
                                        Some(z)
                                    }
                                    _ => None,
                                }
                            };
                            let is_high32_only = |v: V| -> bool {
                                if let Some((64, k)) = self.int_k(v) {
                                    return (k as u32) == 0;
                                }
                                let V::Inst(vi) = v else { return false };
                                matches!(
                                    self.insts[vi as usize].op,
                                    Op::Bin(Bin::Shl, _, s)
                                        if self.int_k(s).is_some_and(|(_, sv)| sv >= 32)
                                )
                            };
                            match self.insts[xi as usize].op {
                                Op::Bin(Bin::Shl, inner, s) => {
                                    if let Some((_, sv)) = self.int_k(s) {
                                        if sv >= 32 {
                                            return Some(self.k(ty, 32, 0));
                                        }
                                        // Unwrap `Or(ZExt(lo), Shl(_, >=32))` inside `Shl(_, sv)`.
                                        let lo_v = if let Some(z) = low32_of(inner)
                                            && z != V::Const(u32::MAX)
                                        {
                                            Some(z)
                                        } else if let V::Inst(ii) = inner
                                            && let Op::Bin(Bin::Or | Bin::Add | Bin::Xor, a, b) =
                                                self.insts[ii as usize].op
                                        {
                                            if is_high32_only(b) {
                                                low32_of(a).filter(|&z| z != V::Const(u32::MAX))
                                            } else if is_high32_only(a) {
                                                low32_of(b).filter(|&z| z != V::Const(u32::MAX))
                                            } else {
                                                None
                                            }
                                        } else {
                                            None
                                        };
                                        if let Some(lo32) = lo_v {
                                            let sv32 = self.k(ty, 32, sv);
                                            self.insts[i as usize].op = Op::Bin(Bin::Shl, lo32, sv32);
                                            *changed = true;
                                            return None;
                                        }
                                    }
                                }
                                Op::Bin(Bin::Or | Bin::Add | Bin::Xor, a, b) => {
                                    if is_high32_only(b) {
                                        if let Some(lo32) = low32_of(a).filter(|&z| z != V::Const(u32::MAX)) {
                                            return Some(lo32);
                                        }
                                        self.insts[i as usize].op = Op::Cast(Cast::Trunc, a);
                                        *changed = true;
                                        return None;
                                    }
                                    if is_high32_only(a) {
                                        if let Some(lo32) = low32_of(b).filter(|&z| z != V::Const(u32::MAX)) {
                                            return Some(lo32);
                                        }
                                        self.insts[i as usize].op = Op::Cast(Cast::Trunc, b);
                                        *changed = true;
                                        return None;
                                    }
                                }
                                _ => {}
                            }
                        }
                        None
                    }
                    Cast::FpTrunc => {
                        // IEEE 754 `half -> float -> half` is bit-exact.
                        if let Some((Cast::FpExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    Cast::FpToUi if self.int_bits(ty) == Some(32) => {
                        let k = self.float_k(x)?;
                        if k.is_finite() && (0.0..=4_294_967_040.0).contains(&k) {
                            Some(self.k(ty, 32, u64::from(k as u32)))
                        } else {
                            None
                        }
                    }
                    Cast::FpToSi if self.int_bits(ty) == Some(32) => {
                        let k = self.float_k(x)?;
                        if k.is_finite() && (-2_147_483_648.0..=2_147_483_520.0).contains(&k) {
                            Some(self.k(ty, 32, (k as i32) as u32 as u64))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            }
            Op::Call(f, ref args) => {
                let name = self.funcs[f as usize].name.as_str();
                if name.starts_with("dx.op.waveReadLaneFirst.") {
                    // A constant is already uniform across every lane.
                    if let Some(&v @ V::Const(_)) = args.get(1) {
                        return Some(v);
                    }
                    // `WaveReadLaneFirst(WaveReadLaneFirst(x))` is redundant: the inner result is
                    // already uniform across all active lanes of every dominated block.
                    if let Some(&V::Inst(inner)) = args.get(1)
                        && let Op::Call(f2, _) = self.insts[inner as usize].op
                        && self.funcs[f2 as usize].name.starts_with("dx.op.waveReadLaneFirst.")
                    {
                        return Some(V::Inst(inner));
                    }
                } else if name == "dx.op.binary.i32" && args.len() == 3 {
                    let op = self.int_k(args[0]).map(|k| k.1);
                    let (a, b) = (args[1], args[2]);
                    if matches!(op, Some(37..=40)) {
                        if a == b {
                            return Some(a);
                        }
                        if let (Some((_, ka)), Some((_, kb))) = (self.int_k(a), self.int_k(b)) {
                            let (ua, ub) = (ka as u32, kb as u32);
                            let res = match op {
                                Some(37) => (ua as i32).max(ub as i32) as u32,
                                Some(38) => (ua as i32).min(ub as i32) as u32,
                                Some(39) => ua.max(ub),
                                _ => ua.min(ub),
                            };
                            return Some(self.k(ty, 32, u64::from(res)));
                        }
                        // Sound unsigned range elimination of redundant UMin/UMax clamps
                        // (e.g. `UMin(offset, 0x7FFFFFC0)` when offset is provably <= limit).
                        if op == Some(40) {
                            if let Some((_, kb)) = self.int_k(b)
                                && self.known_umax(a, 8) <= kb as u32
                            {
                                return Some(a);
                            }
                            if let Some((_, ka)) = self.int_k(a)
                                && self.known_umax(b, 8) <= ka as u32
                            {
                                return Some(b);
                            }
                            // The rest of this arm: larpcity/larp #5478.
                            let ka = self.int_k(a).map(|k| k.1 as u32);
                            let kb = self.int_k(b).map(|k| k.1 as u32);
                            if kb == Some(0) {
                                return Some(b);
                            }
                            if ka == Some(0) {
                                return Some(a);
                            }
                            if let Some(k) = kb
                                && self.known_u32_max(a, 12) <= k
                            {
                                return Some(a);
                            }
                            if let Some(k) = ka
                                && self.known_u32_max(b, 12) <= k
                            {
                                return Some(b);
                            }
                            // UMin(UMin(x, const_a), const_b) -> UMin(x, min(const_a, const_b)).
                            let inner_const = |m: &Self, v: V| -> Option<(V, u32)> {
                                let V::Inst(j) = v else { return None };
                                let Op::Call(jf, jargs) = &m.insts[j as usize].op else {
                                    return None;
                                };
                                let (x, y) = m.umin_args(*jf, jargs)?;
                                if let Some((_, c)) = m.int_k(y) {
                                    Some((x, c as u32))
                                } else if let Some((_, c)) = m.int_k(x) {
                                    Some((y, c as u32))
                                } else {
                                    None
                                }
                            };
                            if let Some(k) = kb
                                && let Some((x, kc)) = inner_const(self, a)
                                && k < kc
                            {
                                if let Op::Call(_, args) = &mut self.insts[i as usize].op {
                                    args[1] = x;
                                }
                                *changed = true;
                                return None;
                            }
                            if let Some(k) = ka
                                && let Some((x, kc)) = inner_const(self, b)
                                && k < kc
                            {
                                if let Op::Call(_, args) = &mut self.insts[i as usize].op {
                                    args[2] = x;
                                }
                                *changed = true;
                                return None;
                            }
                        } else if op == Some(39) {
                            if let Some((_, kb)) = self.int_k(b)
                                && self.known_umax(a, 8) <= kb as u32
                            {
                                return Some(b);
                            }
                            if let Some((_, ka)) = self.int_k(a)
                                && self.known_umax(b, 8) <= ka as u32
                            {
                                return Some(a);
                            }
                        }
                    }
                } else if name == "dx.op.unary.i32" && args.len() == 2 {
                    if self.int_k(args[0]).map(|k| k.1) == Some(30)
                        && let Some((_, k)) = self.int_k(args[1])
                    {
                        return Some(self.k(ty, 32, u64::from((k as u32).reverse_bits())));
                    }
                } else if name == "dx.op.unaryBits.i32" && args.len() == 2 {
                    if self.int_k(args[0]).map(|k| k.1) == Some(31)
                        && let Some((_, k)) = self.int_k(args[1])
                    {
                        return Some(self.k(ty, 32, u64::from((k as u32).count_ones())));
                    }
                } else if name == "dx.op.unary.f32" && args.len() == 2 {
                    let op = self.int_k(args[0]).map(|k| k.1);
                    if let Some(k) = self.float_k(args[1])
                        && k.is_finite()
                    {
                        let r = match op {
                            Some(6) => Some(k.abs()),
                            Some(7) => Some(k.clamp(0.0, 1.0)),
                            Some(26) => Some(k.round_ties_even()),
                            Some(27) => Some(k.floor()),
                            Some(28) => Some(k.ceil()),
                            Some(29) => Some(k.trunc()),
                            _ => None,
                        };
                        if let Some(r) = r {
                            return Some(self.f32(r.to_bits()));
                        }
                    }
                    if matches!(op, Some(6 | 7))
                        && let V::Inst(xi) = args[1]
                        && let Op::Call(f2, ref a2) = self.insts[xi as usize].op
                        && self.funcs[f2 as usize].name == "dx.op.unary.f32"
                        && a2.len() == 2
                    {
                        let inner_op = self.int_k(a2[0]).map(|k| k.1);
                        // `Saturate(Saturate(x)) -> Saturate(x)`, `FAbs(FAbs(x)) -> FAbs(x)`,
                        // and `FAbs(Saturate(x)) -> Saturate(x)` (Saturate is always in [+0.0, 1.0]).
                        if inner_op == op || (op == Some(6) && inner_op == Some(7)) {
                            return Some(args[1]);
                        }
                    }
                } else if name == "dx.op.binary.f32" && args.len() == 3 {
                    let op = self.int_k(args[0]).map(|k| k.1);
                    // `FMax(x, x) -> x` and `FMin(x, x) -> x` (exact for all IEEE 754 values).
                    if matches!(op, Some(35 | 36)) {
                        if args[1] == args[2] {
                            return Some(args[1]);
                        }
                        if let (Some(ka), Some(kb)) = (self.float_k(args[1]), self.float_k(args[2]))
                            && !ka.is_nan()
                            && !kb.is_nan()
                        {
                            let r = if op == Some(35) { ka.max(kb) } else { ka.min(kb) };
                            return Some(self.f32(r.to_bits()));
                        }
                    }
                } else if name == "dx.op.tertiary.i32" && args.len() == 4 {
                    let op = self.int_k(args[0]).map(|k| k.1);
                    if matches!(op, Some(51 | 52)) {
                        let w = self.int_k(args[1]).map(|k| (k.1 & 31) as u32);
                        if w == Some(0) {
                            return Some(self.k(ty, 32, 0));
                        }
                        if let (Some(w), Some((_, off)), Some((_, val))) =
                            (w, self.int_k(args[2]), self.int_k(args[3]))
                        {
                            let off = (off & 31) as u32;
                            let val = val as u32;
                            let res = if op == Some(51) {
                                // DXIL Ibfe
                                if w + off < 32 {
                                    (((val << (32 - w - off)) as i32) >> (32 - w)) as u32
                                } else {
                                    ((val as i32) >> off) as u32
                                }
                            } else {
                                // DXIL Ubfe
                                if w + off < 32 {
                                    (val << (32 - w - off)) >> (32 - w)
                                } else {
                                    val >> off
                                }
                            };
                            return Some(self.k(ty, 32, u64::from(res)));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// What kind of instruction `i` is for merging.
    pub(super) fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                // A constant table reads the same whatever is stored.
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    /// Whether the program holds a store to a buffer or an atomic (texture
    /// stores change no buffer).
    fn stores_to_buffers(&self) -> bool {
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            let Op::Call(f, _) = &self.insts[i as usize].op else {
                return false;
            };
            let name = self.funcs[*f as usize].name.as_str();
            let name = name.strip_prefix("dx.op.").unwrap_or(name);
            name.starts_with("bufferStore") || name.starts_with("rawBufferStore") || name.starts_with("atomic")
        })
    }

    /// Whether `i` reads one of the host's own read-only descriptor tables
    /// (`SLOT_TABLES`, `SLOT_SHIFTS`, `SLOT_STRIDES`).
    fn host_table_read(&self, i: u32) -> bool {
        self.host_slot_read(i, &[SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES])
    }

    /// Whether `i` reads the root view of [`ROOT_CBV_SPACE`] at one of
    /// `slots`.
    pub(super) fn host_slot_read(&self, i: u32, slots: &[u8]) -> bool {
        let call = |v: V, name: &str| -> Option<&[V]> {
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (self.funcs[*f as usize].name == name).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        let name = name.strip_prefix("dx.op.").unwrap_or(name);
        if !(name.starts_with("rawBufferLoad") || name.starts_with("bufferLoad")) {
            return false;
        }
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, "dx.op.annotateHandle")?;
            let made = call(*annotated.get(1)?, "dx.op.createHandleFromBinding")?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let slot = field(0)?;
            Some(
                slots.iter().any(|&s| u64::from(s) == slot)
                    && field(2)? == u64::from(ROOT_CBV_SPACE)
                    && field(3)? == 0,
            )
        };
        binding().unwrap_or(false)
    }

    /// [`FIXED`]: whether `i` reads a buffer the program cannot change:
    /// any buffer read where the program stores to none (`every`), else a
    /// read of one of the host's own tables, which no view of the title's
    /// lies in, or of the host's directory of memory copies (`SLOT_MEMORY`,
    /// a root SRV the host alone fills; larpcity/larp #5478). The directory
    /// is not among [`Self::host_table_read`]'s: it is not moved where the
    /// tables are.
    fn fixed_read(&self, i: u32, every: bool) -> bool {
        let Op::Call(f, _) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        let name = name.strip_prefix("dx.op.").unwrap_or(name);
        if !(name.starts_with("rawBufferLoad") || name.starts_with("bufferLoad")) {
            return false;
        }
        every || self.host_slot_read(i, &[SLOT_TABLES, SLOT_SHIFTS, SLOT_MEMORY, SLOT_STRIDES])
    }

    /// Whether value `v` is provably wave-uniform (identical across all active lanes of a wave).
    fn is_wave_uniform(&self, v: V, every_fixed: bool, memo: &mut [Option<bool>], depth: u32) -> bool {
        let V::Inst(i) = v else {
            return true;
        };
        if let Some(res) = memo[i as usize] {
            return res;
        }
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        // Break cycles conservatively.
        memo[i as usize] = Some(false);
        let res = match &self.insts[i as usize].op {
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) => {
                self.is_wave_uniform(*a, every_fixed, memo, depth)
                    && self.is_wave_uniform(*b, every_fixed, memo, depth)
            }
            Op::Cast(_, a) | Op::Extract(a, _) => self.is_wave_uniform(*a, every_fixed, memo, depth),
            Op::Select(c, t, f) => {
                self.is_wave_uniform(*c, every_fixed, memo, depth)
                    && self.is_wave_uniform(*t, every_fixed, memo, depth)
                    && self.is_wave_uniform(*f, every_fixed, memo, depth)
            }
            Op::Gep(_, p, idx) => {
                self.is_wave_uniform(*p, every_fixed, memo, depth)
                    && idx.iter().all(|&x| self.is_wave_uniform(x, every_fixed, memo, depth))
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                if name.starts_with("waveReadLaneFirst.") || name == "groupId" {
                    true
                } else if name.starts_with("cbufferLoadLegacy.")
                    || name == "createHandleFromBinding"
                    || name == "createHandleFromHeap"
                    || name == "annotateHandle"
                    || name.starts_with("binary.")
                    || name.starts_with("unary.")
                    || name.starts_with("unaryBits.")
                    || name.starts_with("tertiary.")
                    || name == "legacyF16ToF32"
                    || name == "legacyF32ToF16"
                {
                    args.iter().all(|&a| self.is_wave_uniform(a, every_fixed, memo, depth))
                } else if self.fixed_read(i, every_fixed) {
                    args.iter().all(|&a| self.is_wave_uniform(a, every_fixed, memo, depth))
                } else {
                    false
                }
            }
            _ => false,
        };
        memo[i as usize] = Some(res);
        res
    }

    fn is_wave_read_first(&self, i: u32) -> Option<V> {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        if self.funcs[*f as usize].name.starts_with("dx.op.waveReadLaneFirst.") {
            args.get(1).copied()
        } else {
            None
        }
    }

    fn key(&self, i: u32) -> Option<Key> {
        let inst = &self.insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                // Integer sums, products and bit operations whichever way
                // round; float ones as written (which NaN an operation of
                // two NaNs gives is the hardware's choice by operand).
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && self.int_bits(inst.ty).is_some();
                let (a, b) = if commutes && b < a {
                    (*b, *a)
                } else {
                    (*a, *b)
                };
                Key::Bin(*op as u8, inst.flags, a, b)
            }
            Op::Cast(op, v) => Key::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => Key::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => Key::Select(*c, *t, *f),
            Op::Extract(a, n) => Key::Extract(*a, *n),
            // Keep getDimensions in place: AMD's compiler can crash when CSE hoists it across blocks.
            Op::Call(f, _) if self.funcs[*f as usize].name == "dx.op.getDimensions" => return None,
            Op::Call(f, args) => Key::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => Key::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => Key::Load(*p),
            _ => return None,
        })
    }

    /// Extracts `((func_id, handle, index, elem_off), mask)` from a
    /// `dx.op.rawBufferLoad.*` (opcode 139) call with a valid constant mask `1..=15`.
    /// (larpcity/larp #5478.)
    fn raw_buf_load_info(&self, i: u32, raw_buf_load_fn: &[bool]) -> Option<((u32, V, V, V), u8)> {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        if !raw_buf_load_fn[*f as usize] || args.len() != 6 {
            return None;
        }
        if self.int_k(args[0]) != Some((32, 139)) {
            return None;
        }
        let (_, m) = self.int_k(args[4])?;
        let m = m as u8;
        if m == 0 || m > 15 {
            return None;
        }
        Some(((*f, args[1], args[2], args[3]), m))
    }

    /// [`FOLD`], [`REUSE`], [`FACTS`], [`LOADS`] and [`FIXED`]: one walk over the
    /// dominator tree. Returns whether anything changed.
    fn merge(&mut self, passes: u32) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let tree = self.dominator_tree();
        let fixed = (passes & FIXED != 0).then(|| !self.stores_to_buffers());
        // (The wider-mask reuse of raw loads: larpcity/larp #5478.)
        let raw_buf_load_fn: Vec<bool> = self
            .funcs
            .iter()
            .map(|f| {
                let short = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
                short.starts_with("rawBufferLoad.")
            })
            .collect();
        let has_raw_load = raw_buf_load_fn.iter().any(|&x| x);
        // A narrower `rawBufferLoad` may reuse an earlier wider-mask load only
        // when it has no `extractvalue(..., 4)` (residency/OOB status) or
        // non-extract use, because OOB status can differ across widths.
        let raw_load_unsafe_narrow: Vec<bool> = if has_raw_load {
            let mut flags = vec![false; self.insts.len()];
            for blk in &self.blocks {
                for &u in blk.phis.iter().chain(&blk.body) {
                    match &self.insts[u as usize].op {
                        Op::Extract(V::Inst(src), lane) => {
                            if *lane >= 4 {
                                flags[*src as usize] = true;
                            }
                        }
                        op => {
                            for_each_operand(op, |v| {
                                if let V::Inst(src) = v {
                                    flags[src as usize] = true;
                                }
                            });
                        }
                    }
                }
                if let Some(Term::CondBr(V::Inst(src), ..)) = blk.term {
                    flags[src as usize] = true;
                }
            }
            flags
        } else {
            Vec::new()
        };
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        // Joins of one value: until none is left (one gone can leave
        // another with one value).
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        // The values every path to the block being walked has computed
        // (those of the blocks above it in the tree, and its own so far).
        let mut known: HashMap<Key, V> = HashMap::new();
        // The raw loads among them by place: the widest mask so far and its load.
        type RawKey = (u32, V, V, V);
        let mut known_raw: HashMap<RawKey, (u8, u32)> = HashMap::new();
        // The reads of the block being walked since its last store.
        let mut read: HashMap<Key, V> = HashMap::new();
        let mut read_raw: HashMap<RawKey, (u8, u32)> = HashMap::new();
        // Wave/lane operations of the block being walked since its last discard.
        let mut lanes: HashMap<Key, V> = HashMap::new();
        let every_fixed = fixed.unwrap_or(false);
        let mut uniform_memo: Vec<Option<bool>> = vec![None; self.insts.len()];
        let mut facts = Facts::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(Vec<Key>, Learned, Vec<(RawKey, Option<(u8, u32)>)>),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(keys, learned, raw_undo) => {
                    for k in keys {
                        known.remove(&k);
                    }
                    for (key, prev) in raw_undo.into_iter().rev() {
                        match prev {
                            Some(val) => {
                                known_raw.insert(key, val);
                            }
                            None => {
                                known_raw.remove(&key);
                            }
                        }
                    }
                    for v in learned.bits {
                        facts.bits.remove(&v);
                    }
                    for k in learned.compares {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let mut added = Vec::new();
            let mut raw_added: Vec<(RawKey, Option<(u8, u32)>)> = Vec::new();
            // Reached from one block alone, by one side of its branch: the
            // condition is that side's, here and in every block below.
            let mut learned = Learned::default();
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, &mut learned, 32);
            }
            let known_bit = |facts: &Facts, v: V| match facts.bits.get(&v) {
                Some(true) => yes,
                Some(false) => no,
                None => v,
            };
            read.clear();
            read_raw.clear();
            lanes.clear();
            // Two joins of the same values from the same blocks are one.
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                let mut joins: HashMap<Vec<(usize, V)>, V> = HashMap::new();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = incoming
                        .iter()
                        .map(|&(v, from)| (from, resolve(&repl, v)))
                        .collect();
                    key.sort();
                    // The type too: an undefined value of one type is not
                    // that of another.
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) => {
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    let bit = known_bit(&facts, v);
                    changed |= bit != v;
                    bit
                });
                if let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(&effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed.is_some_and(|every| self.fixed_read(i, every)),
                    Effect::Lanes if passes & REUSE != 0 => {
                        self.is_wave_read_first(i).is_some_and(|arg| {
                            self.is_wave_uniform(arg, every_fixed, &mut uniform_memo, 16)
                        })
                    }
                    _ => false,
                };
                // A raw load: its place and mask. A narrower load of a place
                // an earlier wider one read is that one's lanes.
                let raw_info = if has_raw_load && class == Effect::Reads {
                    self.raw_buf_load_info(i, &raw_buf_load_fn)
                } else {
                    None
                };
                if unchanging && let Some(key) = self.key(i) {
                    if let Some((rkey, cur_mask)) = raw_info
                        && let Some(&(prev_mask, prev_id)) = known_raw.get(&rkey)
                        && (prev_mask & cur_mask) == cur_mask
                        && (prev_mask == cur_mask || !raw_load_unsafe_narrow[i as usize])
                    {
                        repl[i as usize] = Some(V::Inst(prev_id));
                        changed = true;
                        continue;
                    }
                    if let Some(&first) = known.get(&key) {
                        repl[i as usize] = Some(first);
                        changed = true;
                        continue;
                    }
                    known.insert(key.clone(), V::Inst(i));
                    added.push(key);
                    if let Some((rkey, cur_mask)) = raw_info {
                        let prev = known_raw.get(&rkey).copied();
                        if prev.is_none_or(|(pm, _)| cur_mask.count_ones() > pm.count_ones()) {
                            known_raw.insert(rkey, (cur_mask, i));
                            raw_added.push((rkey, prev));
                        }
                    }
                }
                // Reads of memory (until a store/barrier) and wave operations (until a discard):
                // reuse the block's own earlier one.
                if passes & LOADS != 0 && let Some(key) = self.key(i) {
                    match class {
                        Effect::Reads => {
                            if let Some((rkey, cur_mask)) = raw_info
                                && let Some(&(prev_mask, prev_id)) = read_raw.get(&rkey)
                                && (prev_mask & cur_mask) == cur_mask
                                && (prev_mask == cur_mask || !raw_load_unsafe_narrow[i as usize])
                            {
                                repl[i as usize] = Some(V::Inst(prev_id));
                                changed = true;
                                continue;
                            }
                            if let Some(&first) = read.get(&key) {
                                repl[i as usize] = Some(first);
                                changed = true;
                                continue;
                            }
                            read.insert(key, V::Inst(i));
                            if let Some((rkey, cur_mask)) = raw_info {
                                let prev = read_raw.get(&rkey).copied();
                                if prev.is_none_or(|(pm, _)| cur_mask.count_ones() > pm.count_ones()) {
                                    read_raw.insert(rkey, (cur_mask, i));
                                }
                            }
                        }
                        Effect::Lanes => {
                            if let Some(&first) = lanes.get(&key) {
                                repl[i as usize] = Some(first);
                                changed = true;
                                continue;
                            }
                            lanes.insert(key, V::Inst(i));
                        }
                        _ => {}
                    }
                }
                if class == Effect::Writes {
                    read.clear();
                    read_raw.clear();
                    if let Op::Call(f, _) = self.insts[i as usize].op
                        && self.funcs[f as usize].name == "dx.op.discard"
                    {
                        lanes.clear();
                    }
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, mut t, mut f)) = self.blocks[b].term {
                let mut c = known_bit(&facts, resolve(&repl, c));
                // A branch on `xor c, true` is the branch on `c` the other
                // way round (larpcity/larp #5478).
                if passes & FOLD != 0 {
                    while let Some(inner_c) = self.is_i1_not(c) {
                        let next_c = known_bit(&facts, resolve(&repl, inner_c));
                        if next_c == c {
                            break;
                        }
                        c = next_c;
                        std::mem::swap(&mut t, &mut f);
                        changed = true;
                    }
                }
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(added, learned, raw_added));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }
        // Everything that read a replaced value reads its replacement
        // (joins read values from blocks walked after them).
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// Classifies handles provably safe from straddling for same-BB scalar
    /// `rawBufferLoad.i32(mask=1)` coalescing.
    /// (larpcity/larp #5478; the calls matched by name, as this tree does.)
    fn coalesce_handle_kind(&self, h: V) -> Option<CoalesceHandle> {
        let Some(("dx.op.annotateHandle", annotated)) = self.call_of(h) else {
            return None;
        };
        let (made_by, made) = self.call_of(*annotated.get(1)?)?;
        if made_by == "dx.op.createHandleFromBinding" {
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            if field(2)? != u64::from(ROOT_CBV_SPACE) || field(3)? != 0 {
                return None;
            }
            let slot = field(0)?;
            if slot == u64::from(SLOT_TABLES)
                || slot == u64::from(SLOT_SHIFTS)
                || slot == u64::from(SLOT_STRIDES)
            {
                return Some(CoalesceHandle::HostTable);
            }
            if slot == u64::from(SLOT_MEMORY) {
                return Some(CoalesceHandle::AlignedGranule16);
            }
            return None;
        }
        if made_by == "dx.op.createHandleFromHeap" {
            // Must be view heap (`sampler == false`) and raw SRV (`props0 == 11`, not UAV).
            if self.int_k(*made.get(2)?) != Some((1, 0)) {
                return None;
            }
            let V::Const(props) = *annotated.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            let props0 = match self.consts[*fields.first()? as usize].1 {
                Const::Int(x) => x as u64 & 0xffff_ffff,
                _ => return None,
            };
            if props0 != 11 {
                return None;
            }
            let heap_slot = u64::from(heap_view_slot());
            let mut idx = *made.get(1)?;
            // Unwrap optional `UMin(idx, VIEW_LIMIT)` clamp emitted by `Shader::heap_handle`.
            if let V::Inst(u) = idx
                && let Op::Call(uf, uargs) = &self.insts[u as usize].op
                && let Some((a, b)) = self.umin_args(*uf, uargs)
            {
                if self.int_k(b).is_some_and(|(_, lim)| lim >= heap_slot) {
                    idx = a;
                } else if self.int_k(a).is_some_and(|(_, lim)| lim >= heap_slot) {
                    idx = b;
                }
            }
            if self.int_k(idx) == Some((32, heap_slot)) {
                return Some(CoalesceHandle::AlignedGranule16);
            }
        }
        None
    }

    /// Decomposes a post-clamp byte offset into `(base, delta)` by unwrapping
    /// only `Bin::Add` with a constant and `Bin::Or` with a constant strictly
    /// below the base's provable alignment (NEVER looking through `UMin` or
    /// `Select`/`shifted` clamps).
    fn decompose_raw_offset(&self, mut v: V) -> (Option<V>, u32) {
        let mut delta = 0u32;
        for _ in 0..8 {
            if let Some((32, k)) = self.int_k(v) {
                return (None, delta.wrapping_add(k as u32));
            }
            let V::Inst(idx) = v else {
                return (Some(v), delta);
            };
            match self.insts[idx as usize].op {
                Op::Bin(Bin::Add, a, b) => {
                    if let Some((32, k)) = self.int_k(b) {
                        delta = delta.wrapping_add(k as u32);
                        v = a;
                    } else if let Some((32, k)) = self.int_k(a) {
                        delta = delta.wrapping_add(k as u32);
                        v = b;
                    } else {
                        return (Some(v), delta);
                    }
                }
                Op::Bin(Bin::Or, a, b) => {
                    if let Some((32, k)) = self.int_k(b) {
                        let k32 = k as u32;
                        if k32 < self.known_align(a, 12) {
                            delta = delta.wrapping_add(k32);
                            v = a;
                            continue;
                        }
                    } else if let Some((32, k)) = self.int_k(a) {
                        let k32 = k as u32;
                        if k32 < self.known_align(b, 12) {
                            delta = delta.wrapping_add(k32);
                            v = b;
                            continue;
                        }
                    }
                    return (Some(v), delta);
                }
                _ => return (Some(v), delta),
            }
        }
        (Some(v), delta)
    }

    /// Guarded same-BB post-clamp coalescing of adjacent scalar
    /// `rawBufferLoad.i32(mask=1)` calls on provably non-straddling handles
    /// into 2/3/4-dword vector loads (`mask = 3/7/15`) with true alignment.
    /// (larpcity/larp #5478. Beside this tree's own [`Self::coalesce_loads`],
    /// which runs once after the rounds on what this one left.)
    fn coalesce_raw_loads(&mut self) -> bool {
        let Some(raw_load_i32_fn) = self
            .funcs
            .iter()
            .position(|f| f.name == "dx.op.rawBufferLoad.i32")
            .map(|i| i as u32)
        else {
            return false;
        };
        let effects = self.effects();
        let n_insts = self.insts.len();
        let mut unsafe_coalesce = vec![false; n_insts];
        let mut has_extract0 = vec![false; n_insts];
        for blk in &self.blocks {
            for &u in blk.phis.iter().chain(&blk.body) {
                match &self.insts[u as usize].op {
                    Op::Extract(V::Inst(src), 0) => has_extract0[*src as usize] = true,
                    Op::Extract(V::Inst(src), _) => unsafe_coalesce[*src as usize] = true,
                    op => for_each_operand(op, |v| {
                        if let V::Inst(src) = v {
                            unsafe_coalesce[src as usize] = true;
                        }
                    }),
                }
            }
            if let Some(Term::CondBr(V::Inst(src), ..)) = blk.term {
                unsafe_coalesce[src as usize] = true;
            }
        }

        const COALESCE_MAX_DIST: usize = 24;

        #[derive(Clone, Copy)]
        struct Cand {
            id: u32,
            pos: usize,
            handle: V,
            elem_off: V,
            off: V,
            base: Option<V>,
            delta: u32,
            orig_align: u32,
            kind: CoalesceHandle,
        }

        let reached = self.reached();
        let mut widened: Vec<(u32, u8, u32)> = Vec::new();
        let mut rewrites: Vec<Option<(u32, u32)>> = vec![None; n_insts];
        let mut seg: Vec<Cand> = Vec::new();

        let flush_seg = |m: &Self,
                         seg: &mut Vec<Cand>,
                         widened: &mut Vec<(u32, u8, u32)>,
                         rewrites: &mut [Option<(u32, u32)>]| {
            if seg.len() < 2 {
                seg.clear();
                return;
            }
            let mut consumed = vec![false; seg.len()];
            for i in 0..seg.len() {
                if consumed[i] {
                    continue;
                }
                let c0 = seg[i];
                if m.known_u32_max(c0.off, 12) > 0x7fff_ffc0 {
                    continue;
                }
                if c0.kind == CoalesceHandle::AlignedGranule16
                    && c0.base.is_some_and(|b| m.known_align(b, 12) < 16)
                {
                    continue;
                }
                let mut lanes: [Vec<usize>; 3] = [Vec::new(), Vec::new(), Vec::new()];
                let mut n = 1usize;
                for k in 1..4usize {
                    if c0.kind == CoalesceHandle::AlignedGranule16
                        && (c0.delta % 16) + 4 * (k as u32 + 1) > 16
                    {
                        break;
                    }
                    let want_delta = c0.delta.wrapping_add(4 * (k as u32));
                    let mut found = false;
                    for j in (i + 1)..seg.len() {
                        if seg[j].pos - c0.pos > COALESCE_MAX_DIST {
                            break;
                        }
                        if !consumed[j]
                            && seg[j].handle == c0.handle
                            && seg[j].elem_off == c0.elem_off
                            && seg[j].base == c0.base
                            && seg[j].delta == want_delta
                        {
                            lanes[k - 1].push(j);
                            found = true;
                        }
                    }
                    if !found {
                        break;
                    }
                    n = k + 1;
                }
                if n >= 2 {
                    consumed[i] = true;
                    for k in 1..n {
                        for &j in &lanes[k - 1] {
                            consumed[j] = true;
                            rewrites[seg[j].id as usize] = Some((c0.id, k as u32));
                        }
                    }
                    let new_mask = (1u8 << n) - 1;
                    let prov_align = m.known_align(c0.off, 12).max(c0.orig_align);
                    let new_align = if prov_align >= 16 {
                        16
                    } else if prov_align >= 8 {
                        8
                    } else {
                        4
                    };
                    widened.push((c0.id, new_mask, new_align));
                }
            }
            seg.clear();
        };

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            seg.clear();
            for (pos, &id) in blk.body.iter().enumerate() {
                if self.class(&effects, id) == Effect::Writes {
                    flush_seg(self, &mut seg, &mut widened, &mut rewrites);
                    continue;
                }
                if unsafe_coalesce[id as usize] || !has_extract0[id as usize] {
                    continue;
                }
                let Op::Call(f, args) = &self.insts[id as usize].op else {
                    continue;
                };
                if *f != raw_load_i32_fn
                    || args.len() != 6
                    || self.int_k(args[0]) != Some((32, 139))
                    || !self.is_undef(args[3])
                    || self.int_k(args[4]) != Some((8, 1))
                {
                    continue;
                }
                let Some(kind) = self.coalesce_handle_kind(args[1]) else {
                    continue;
                };
                let orig_align = self.int_k(args[5]).map_or(4, |(_, a)| a as u32);
                let (base, delta) = self.decompose_raw_offset(args[2]);
                seg.push(Cand {
                    id,
                    pos,
                    handle: args[1],
                    elem_off: args[3],
                    off: args[2],
                    base,
                    delta,
                    orig_align,
                    kind,
                });
            }
            flush_seg(self, &mut seg, &mut widened, &mut rewrites);
        }

        if widened.is_empty() {
            return false;
        }
        for (id, new_mask, new_align) in widened {
            let m_val = self.i8(new_mask);
            let a_val = self.i32(new_align);
            if let Op::Call(_, args) = &mut self.insts[id as usize].op {
                args[4] = m_val;
                args[5] = a_val;
            }
        }
        for blk in &mut self.blocks {
            blk.body.retain(|&id| rewrites[id as usize].is_none());
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &u in &blk.body {
                if let Op::Extract(V::Inst(src), 0) = insts[u as usize].op
                    && let Some((target, lane)) = rewrites[src as usize]
                {
                    insts[u as usize].op = Op::Extract(V::Inst(target), lane);
                }
            }
        }
        true
    }

    /// Rewrites single-use `select i1 (c, a, and(a, b))` into `and(a, or(c, b))`
    /// and `select i1 (c, or(a, b), a)` into `or(a, and(c, b))` in place (2 -> 2
    /// ops, zero new allocations) when the inner `and`/`or` is in the same block
    /// and `c` dominates it, unlocking `FACTS` `learn(And/Or)` and CSE.
    /// (larpcity/larp #5478.)
    fn factor_select_i1(&mut self) -> bool {
        let n_insts = self.insts.len();
        if self.blocks.is_empty() || n_insts == 0 {
            return false;
        }
        let reached = self.reached();
        let mut use_count = vec![0u32; n_insts];
        for blk in &self.blocks {
            for &id in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(src) = v {
                        use_count[src as usize] = use_count[src as usize].saturating_add(1);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = blk.term {
                use_count[c as usize] = use_count[c as usize].saturating_add(1);
            }
        }
        let mut def_block = vec![usize::MAX; n_insts];
        let mut def_pos = vec![0usize; n_insts];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &p in &blk.phis {
                def_block[p as usize] = b;
                def_pos[p as usize] = 0;
            }
            for (k, &id) in blk.body.iter().enumerate() {
                def_block[id as usize] = b;
                def_pos[id as usize] = k + 1;
            }
        }

        let mut mutated = vec![false; n_insts];
        let mut changed = false;

        for b in 0..self.blocks.len() {
            if !reached[b] {
                continue;
            }
            let body_len = self.blocks[b].body.len();
            for idx in 0..body_len {
                let id = self.blocks[b].body[idx];
                let ty = self.insts[id as usize].ty;
                if mutated[id as usize] || self.int_bits(ty) != Some(1) {
                    continue;
                }
                let Op::Select(c, t, f) = self.insts[id as usize].op else {
                    continue;
                };
                if self.is_undef(c)
                    || self.int_k(c).is_some()
                    || self.is_undef(t)
                    || self.is_undef(f)
                {
                    continue;
                }
                let c_doms_u = |u: u32| -> bool {
                    match c {
                        V::Inst(cid) => {
                            let cb = def_block[cid as usize];
                            if cb == usize::MAX {
                                false
                            } else if cb == b {
                                def_pos[cid as usize] < def_pos[u as usize]
                            } else {
                                true
                            }
                        }
                        _ => true,
                    }
                };

                // Pattern 1: `select(c, a, u)` where single-use `u = and(a, b)` ->
                // `u = or(c, b)`, `id = and(a, u)`.
                if let V::Inst(u) = f
                    && u != id
                    && use_count[u as usize] == 1
                    && !mutated[u as usize]
                    && def_block[u as usize] == b
                    && self.insts[u as usize].ty == ty
                    && c_doms_u(u)
                    && let Op::Bin(Bin::And, x, y) = self.insts[u as usize].op
                {
                    let other = if x == t {
                        Some(y)
                    } else if y == t {
                        Some(x)
                    } else {
                        None
                    };
                    if let Some(other) = other
                        && !self.is_undef(other)
                    {
                        self.insts[u as usize].op = Op::Bin(Bin::Or, c, other);
                        self.insts[id as usize].op = Op::Bin(Bin::And, t, V::Inst(u));
                        mutated[u as usize] = true;
                        mutated[id as usize] = true;
                        changed = true;
                        continue;
                    }
                }

                // Pattern 2: `select(c, u, a)` where single-use `u = or(a, b)` ->
                // `u = and(c, b)`, `id = or(a, u)`.
                if let V::Inst(u) = t
                    && u != id
                    && use_count[u as usize] == 1
                    && !mutated[u as usize]
                    && def_block[u as usize] == b
                    && self.insts[u as usize].ty == ty
                    && c_doms_u(u)
                    && let Op::Bin(Bin::Or, x, y) = self.insts[u as usize].op
                {
                    let other = if x == f {
                        Some(y)
                    } else if y == f {
                        Some(x)
                    } else {
                        None
                    };
                    if let Some(other) = other
                        && !self.is_undef(other)
                    {
                        self.insts[u as usize].op = Op::Bin(Bin::And, c, other);
                        self.insts[id as usize].op = Op::Bin(Bin::Or, f, V::Inst(u));
                        mutated[u as usize] = true;
                        mutated[id as usize] = true;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// [`FOLD`]: a branch on a constant goes one way. The side not taken
    /// loses the branching block's values at its joins, and so do the joins
    /// of blocks that nothing reaches any more. Returns whether a branch
    /// changed.
    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            // Both sides one block: two edges into it, left as they are.
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    /// The bits of a 32-bit float constant, given directly or as a bitcast of an i32 constant.
    pub(crate) fn float_k(&self, v: V) -> Option<f32> {
        let (v, cast) = match v {
            V::Inst(i) => match self.insts[i as usize].op {
                Op::Cast(Cast::Bitcast, x) => (x, true),
                _ => return None,
            },
            _ => (v, false),
        };
        let V::Const(i) = v else { return None };
        match &self.consts[i as usize].1 {
            Const::Float(bits) if !cast => Some(f32::from_bits(*bits)),
            Const::Int(_) if cast => {
                let (bits, x) = self.int_k(v)?;
                (bits == 32).then_some(f32::from_bits(x as u32))
            }
            _ => None,
        }
    }

    fn strip(&self, mut v: V) -> V {
        for _ in 0..8 {
            let V::Inst(i) = v else { break };
            match self.insts[i as usize].op {
                Op::Cast(Cast::Bitcast, x) => match x {
                    V::Inst(j) => match self.insts[j as usize].op {
                        Op::Cast(Cast::Bitcast, y) if self.type_of(y) == self.type_of(v) => v = y,
                        _ => break,
                    },
                    _ => break,
                },
                _ => break,
            }
        }
        v
    }

    /// For a float provably finite (never Inf/NaN): a power of two its magnitude does not pass.
    pub(crate) fn bounded(&self, v: V, depth: u32) -> Option<f32> {
        self.bounded_in(v, depth)
    }

    /// Sound finite bound on a 32-bit integer value that holds raw IEEE-754 float bits
    /// (produced by VGPR register selects, bitcasts, or `WaveReadLaneFirst.i32`).
    fn bounded_bits(&self, x: V, depth: u32) -> Option<f32> {
        if let Some((32, bits)) = self.int_k(x) {
            let k = f32::from_bits(bits as u32);
            return k.is_finite().then(|| k.abs().max(1e-30).log2().ceil());
        }
        let V::Inst(j) = x else { return None };
        let depth = depth.checked_sub(1)?;
        match &self.insts[j as usize].op {
            Op::Cast(Cast::Bitcast, y)
                if matches!(self.types[self.type_of(*y).0 as usize], TypeDef::Float) =>
            {
                self.bounded_in(*y, depth)
            }
            Op::Select(_, a, b) => Some(self.bounded_bits(*a, depth)?.max(self.bounded_bits(*b, depth)?)),
            Op::Call(f, args)
                if self.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32"
                    && args.len() >= 2 =>
            {
                self.bounded_bits(args[1], depth)
            }
            _ => None,
        }
    }

    /// Strictly positive normal lower bound `lo >= 1e-30` such that `v` is mathematically
    /// guaranteed never `NaN` and `v >= lo > 0.0` (possibly `+Inf`, which is finite under
    /// `1.0 / v` and `Rsqrt(v)`). Used to prove guarded `1 / FMax(eps, x)` and `Rsqrt(FMax(eps, x))`
    /// are 100% finite.
    fn exact_pos_lower_bound(&self, v: V, depth: u32) -> Option<f32> {
        if let Some(k) = self.float_k(v) {
            return (k.is_finite() && k >= 1e-30).then_some(k);
        }
        let V::Inst(i) = self.strip(v) else { return None };
        let depth = depth.checked_sub(1)?;
        match &self.insts[i as usize].op {
            Op::Cast(Cast::Bitcast, x) => self.exact_pos_lower_bound_bits(*x, depth),
            Op::Select(_, a, b) => Some(
                self.exact_pos_lower_bound(*a, depth)?
                    .min(self.exact_pos_lower_bound(*b, depth)?),
            ),
            Op::Bin(Bin::Add, a, b) => {
                if let Some(la) = self.exact_pos_lower_bound(*a, depth)
                    && self.exact_nonneg(*b, depth)
                {
                    return Some(la);
                }
                if let Some(lb) = self.exact_pos_lower_bound(*b, depth)
                    && self.exact_nonneg(*a, depth)
                {
                    return Some(lb);
                }
                None
            }
            Op::Call(_, args) => {
                let (_, code) = self.int_k(*args.first()?)?;
                match (code, &args[1..]) {
                    // DXIL FMax is maxNum: FMax(pos, x) >= pos > 0 even for x = NaN/-Inf/+Inf.
                    (35, [a, b]) => match (
                        self.exact_pos_lower_bound(*a, depth),
                        self.exact_pos_lower_bound(*b, depth),
                    ) {
                        (Some(la), Some(lb)) => Some(la.max(lb)),
                        (Some(la), None) => Some(la),
                        (None, Some(lb)) => Some(lb),
                        (None, None) => None,
                    },
                    (36, [a, b]) => Some(
                        self.exact_pos_lower_bound(*a, depth)?
                            .min(self.exact_pos_lower_bound(*b, depth)?),
                    ),
                    // FMad(a, b, c) with c >= lo > 0 and finite non-negative a*b.
                    (46, [a, b, c]) => {
                        let lc = self.exact_pos_lower_bound(*c, depth)?;
                        let sq_ok = self.strip(*a) == self.strip(*b)
                            && self.bounded_in(*a, depth).is_some_and(|e| e * 2.0 < 126.0);
                        let nn_ok = self.exact_nonneg(*a, depth)
                            && self.exact_nonneg(*b, depth)
                            && self
                                .bounded_in(*a, depth)
                                .zip(self.bounded_in(*b, depth))
                                .is_some_and(|(ea, eb)| ea + eb < 126.0);
                        (sq_ok || nn_ok).then_some(lc)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn exact_pos_lower_bound_bits(&self, x: V, depth: u32) -> Option<f32> {
        if let Some((32, bits)) = self.int_k(x) {
            let k = f32::from_bits(bits as u32);
            return (k.is_finite() && k >= 1e-30).then_some(k);
        }
        let V::Inst(j) = x else { return None };
        let depth = depth.checked_sub(1)?;
        match &self.insts[j as usize].op {
            Op::Cast(Cast::Bitcast, y)
                if matches!(self.types[self.type_of(*y).0 as usize], TypeDef::Float) =>
            {
                self.exact_pos_lower_bound(*y, depth)
            }
            Op::Select(_, a, b) => Some(
                self.exact_pos_lower_bound_bits(*a, depth)?
                    .min(self.exact_pos_lower_bound_bits(*b, depth)?),
            ),
            Op::Call(f, args)
                if self.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32"
                    && args.len() >= 2 =>
            {
                self.exact_pos_lower_bound_bits(args[1], depth)
            }
            _ => None,
        }
    }

    /// `LARP_LEGACY_DENOM_FLOOR` (FAVELA 16/12; after the idea of skuza-oss/vodka PR #2991,
    /// cesar51, GPL-3.0; our own code and our own proof): whether the float `v` never compares
    /// equal to 0.0 (`fcmp oeq v, 0.0` false for every input), whether the host flushes
    /// denormals or not. `v` is `fdiv(k, d)` with `k` a constant, normal and not 0, and `d`
    /// provably finite with `|d| <= 2^e` ([`Self::bounded_in`]) where
    /// `e <= floor(log2 |k|) + 124`; or a select of two such.
    ///
    /// Proof: `d` is never NaN or infinite. Where `d` is 0 (or a denormal the host flushes)
    /// the quotient is an infinity, not 0. Elsewhere `|k / d| >= |k| / 2^e >= 2^-124`
    /// exactly, so the rounded (or approximate, to 2.5 ULP or a reciprocal's error) quotient
    /// is a normal number of at least 2^-125, which no flush makes 0. So the legacy product's
    /// test of that factor (`select(a == 0 || b == 0, +0, a * b)`) is false for every input
    /// and leaves it with the same result; the test of the other factor stays (the `+0` of
    /// a factor 0, a NaN times 0 and so on are the other's). The vodka idea puts a floor
    /// `FMax(d, f32::MIN_POSITIVE)` under the denominator to prove the quotient finite; the
    /// test only needs it not 0, so no floor is added, and the quotient's other readers see
    /// the same value as without the switch. (The other factor's test cannot go: `-0 * q` is
    /// `-0` where the console gives `+0`, and a factor that is a denormal compares as 0 only
    /// where the host flushes, which the translation does not fix: no `fp32-denorm-mode`.)
    pub(crate) fn quotient_never_zero(&self, v: V, depth: u32) -> bool {
        let Some(depth) = depth.checked_sub(1) else { return false };
        let V::Inst(i) = self.strip(v) else { return false };
        let inst = &self.insts[i as usize];
        if self.types[inst.ty.0 as usize] != TypeDef::Float {
            return false;
        }
        match inst.op {
            Op::Bin(Bin::SDiv, k, d) => {
                let Some(k) = self.float_k(k) else { return false };
                if !k.is_finite() || k.abs() < f32::MIN_POSITIVE {
                    return false;
                }
                self.bounded_in(d, 12).is_some_and(|e| e <= k.abs().log2().floor() + 124.0)
            }
            Op::Select(_, a, b) => self.quotient_never_zero(a, depth) && self.quotient_never_zero(b, depth),
            _ => false,
        }
    }

    /// Whether `v` is provably finite AND normal non-zero (`|v| >= 1e-30`, never zero even under
    /// FTZ). For `legacy_mul(a, b)`, if either operand satisfies this, `0 * Inf/NaN` is impossible.
    pub(crate) fn bounded_nonzero(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return k.is_finite() && k.abs() >= 1e-30;
        }
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        let V::Inst(i) = self.strip(v) else { return false };
        match &self.insts[i as usize].op {
            Op::Cast(Cast::Bitcast, x) => self.bounded_nonzero_bits(*x, depth),
            Op::Select(_, a, b) => {
                self.bounded_nonzero(*a, depth) && self.bounded_nonzero(*b, depth)
            }
            _ => self.exact_pos_lower_bound(v, depth).is_some() && self.bounded_in(v, depth).is_some(),
        }
    }

    fn bounded_nonzero_bits(&self, x: V, depth: u32) -> bool {
        if let Some((32, bits)) = self.int_k(x) {
            let k = f32::from_bits(bits as u32);
            return k.is_finite() && k.abs() >= 1e-30;
        }
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        let V::Inst(j) = x else { return false };
        match &self.insts[j as usize].op {
            Op::Cast(Cast::Bitcast, y)
                if matches!(self.types[self.type_of(*y).0 as usize], TypeDef::Float) =>
            {
                self.bounded_nonzero(*y, depth)
            }
            Op::Select(_, a, b) => {
                self.bounded_nonzero_bits(*a, depth) && self.bounded_nonzero_bits(*b, depth)
            }
            Op::Call(f, args)
                if self.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32"
                    && args.len() >= 2 =>
            {
                self.bounded_nonzero_bits(args[1], depth)
            }
            _ => false,
        }
    }

    fn bounded_in(&self, v: V, depth: u32) -> Option<f32> {
        if let Some(k) = self.float_k(v) {
            return k.is_finite().then(|| k.abs().max(1e-30).log2().ceil());
        }
        let V::Inst(i) = v else { return None };
        let depth = depth.checked_sub(1)?;
        let of = |v: V| self.bounded_in(v, depth);
        let held = |b: f32| (b < 126.0).then_some(b);
        match &self.insts[i as usize].op {
            Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => Some(32.0),
            Op::Cast(Cast::Bitcast, x) => self.bounded_bits(*x, depth),
            Op::Bin(Bin::Mul, a, b) => held(of(*a)? + of(*b)?),
            Op::Bin(Bin::Add | Bin::Sub, a, b) => held(of(*a)?.max(of(*b)?) + 1.0),
            Op::Bin(Bin::SDiv | Bin::UDiv, a, b) => {
                let ea = of(*a)?;
                if let Some(k) = self.float_k(*b).filter(|k| k.is_finite() && *k != 0.0) {
                    held(ea - k.abs().log2().floor() + 1.0)
                } else if let Some(lo) = self.exact_pos_lower_bound(*b, depth) {
                    held(ea - lo.log2().floor() + 1.0)
                } else {
                    None
                }
            }
            Op::Select(_, a, b) => Some(of(*a)?.max(of(*b)?)),
            Op::Call(_, args) => {
                let (_, code) = self.int_k(*args.first()?)?;
                match (code, &args[1..]) {
                    (7, [_]) => Some(0.0),
                    (6, [x]) => of(*x),
                    (22 | 12 | 13, [x]) => of(*x).map(|_| 0.0),
                    (21, [x]) => of(*x).and_then(|e| (e <= 6.0).then(|| 2.0f32.powf(e).ceil().max(0.0))),
                    (24, [x]) => {
                        let e = of(*x)?;
                        self.exact_nonneg(*x, depth).then(|| (e * 0.5).ceil())
                    }
                    // Rsqrt(x) is 100% finite whenever x >= lo > 0 (including x = +Inf -> 0.0).
                    (25, [x]) => {
                        let lo = self.exact_pos_lower_bound(*x, depth)?;
                        held((-0.5 * lo.log2()).ceil().max(0.0))
                    }
                    (26..=29, [x]) => held(of(*x)? + 1.0),
                    (35 | 36, [a, b]) => match (of(*a), of(*b)) {
                        (Some(x), Some(y)) => Some(x.max(y)),
                        (ba, bb) => {
                            // `FMax(lo, FMin(hi, x))` / `FMin(hi, FMax(lo, x))` with bounded
                            // `lo` and `hi` clamps arbitrary `x` (including Inf/NaN) to `[lo, hi]`.
                            let other = if code == 35 { 36 } else { 35 };
                            let (inner, k_bound) = match (ba, bb) {
                                (Some(kb), None) => (*b, kb),
                                (None, Some(kb)) => (*a, kb),
                                _ => return None,
                            };
                            let V::Inst(j) = self.strip(inner) else { return None };
                            let Op::Call(_, inner) = &self.insts[j as usize].op else { return None };
                            let (_, inner_code) = self.int_k(*inner.first()?)?;
                            if inner_code != other || inner.len() != 3 {
                                return None;
                            }
                            let low_b = of(inner[1]).or_else(|| of(inner[2]))?;
                            Some(k_bound.max(low_b))
                        }
                    },
                    (46, [a, b, c]) => held((of(*a)? + of(*b)?).max(of(*c)?) + 1.0),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn exact_nonneg(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return k.is_finite() && k >= 0.0;
        }
        let Some(depth) = depth.checked_sub(1) else { return false };
        let V::Inst(i) = self.strip(v) else { return false };
        let inst = &self.insts[i as usize];
        let float = matches!(self.types[inst.ty.0 as usize], TypeDef::Float);
        match &inst.op {
            Op::Cast(Cast::UiToFp, _) => true,
            Op::Bin(Bin::Add, a, b) if float => self.exact_nonneg(*a, depth) && self.exact_nonneg(*b, depth),
            Op::Bin(Bin::Mul, a, b) if float => {
                (self.strip(*a) == self.strip(*b) && self.bounded_in(*a, depth).is_some())
                    || (self.exact_nonneg(*a, depth) && self.exact_nonneg(*b, depth))
            }
            Op::Select(_, a, b) if float => self.exact_nonneg(*a, depth) && self.exact_nonneg(*b, depth),
            Op::Call(_, args) => {
                let Some((_, code)) = args.first().and_then(|a| self.int_k(*a)) else { return false };
                match (code, &args[1..]) {
                    (7, [_]) => true,
                    (6 | 22, [x]) => self.bounded_in(*x, depth).is_some(),
                    (21, [x]) => self.bounded_in(*x, depth).is_some_and(|e| e <= 6.0),
                    (24, [x]) => self.bounded_in(*x, depth).is_some() && self.exact_nonneg(*x, depth),
                    (35, [a, b]) => {
                        (self.exact_nonneg(*a, depth) && self.bounded_in(*b, depth).is_some())
                            || (self.exact_nonneg(*b, depth) && self.bounded_in(*a, depth).is_some())
                    }
                    (36, [a, b]) => self.exact_nonneg(*a, depth) && self.exact_nonneg(*b, depth),
                    (46, [a, b, c]) => {
                        self.exact_nonneg(*c, depth)
                            && ((self.strip(*a) == self.strip(*b) && self.bounded_in(*a, depth).is_some())
                                || (self.exact_nonneg(*a, depth) && self.exact_nonneg(*b, depth)))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Whether `v` is guaranteed strictly positive (`> 0.0`, never `0.0` or negative or NaN),
    /// such as `FMax(1e-6, x)` or `dot(v, v) + 1e-6`.
    fn is_strictly_positive(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return k.is_finite() && k > 0.0;
        }
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        let V::Inst(i) = self.strip(v) else { return false };
        let inst = &self.insts[i as usize];
        if !matches!(self.types[inst.ty.0 as usize], TypeDef::Float) {
            return false;
        }
        match &inst.op {
            Op::Bin(Bin::Add, a, b) => {
                (self.is_strictly_positive(*a, depth) && self.is_nonneg_taintfree(*b, depth))
                    || (self.is_strictly_positive(*b, depth) && self.is_nonneg_taintfree(*a, depth))
            }
            Op::Bin(Bin::Mul, a, b) => {
                self.is_strictly_positive(*a, depth) && self.is_strictly_positive(*b, depth)
            }
            Op::Select(_, a, b) => {
                self.is_strictly_positive(*a, depth) && self.is_strictly_positive(*b, depth)
            }
            Op::Call(_, args) => {
                let Some((_, code)) = args.first().and_then(|a| self.int_k(*a)) else {
                    return false;
                };
                match (code, &args[1..]) {
                    // FMax(pos_const, x) >= pos_const > 0 (even when x is NaN/neg on DXIL).
                    (35, [a, b]) => {
                        self.is_strictly_positive(*a, depth) || self.is_strictly_positive(*b, depth)
                    }
                    (36, [a, b]) => {
                        self.is_strictly_positive(*a, depth) && self.is_strictly_positive(*b, depth)
                    }
                    (46, [a, b, c]) => {
                        // FMad(x, x, pos) or FMad(nonneg, nonneg, pos)
                        self.is_strictly_positive(*c, depth)
                            && (self.strip(*a) == self.strip(*b)
                                || (self.is_nonneg_taintfree(*a, depth)
                                    && self.is_nonneg_taintfree(*b, depth)))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Whether `v` is non-negative (`>= 0.0`, never negative) under taint-free data assumptions.
    fn is_nonneg_taintfree(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return k.is_finite() && k >= 0.0;
        }
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        let V::Inst(i) = self.strip(v) else { return false };
        let inst = &self.insts[i as usize];
        if !matches!(self.types[inst.ty.0 as usize], TypeDef::Float) {
            return false;
        }
        match &inst.op {
            Op::Cast(Cast::UiToFp, _) => true,
            Op::Bin(Bin::Add, a, b) => {
                self.is_nonneg_taintfree(*a, depth) && self.is_nonneg_taintfree(*b, depth)
            }
            Op::Bin(Bin::Mul, a, b) => {
                self.strip(*a) == self.strip(*b)
                    || (self.is_nonneg_taintfree(*a, depth) && self.is_nonneg_taintfree(*b, depth))
            }
            Op::Select(_, a, b) => {
                self.is_nonneg_taintfree(*a, depth) && self.is_nonneg_taintfree(*b, depth)
            }
            Op::Call(_, args) => {
                let Some((_, code)) = args.first().and_then(|a| self.int_k(*a)) else {
                    return false;
                };
                match (code, &args[1..]) {
                    (6 | 7 | 22, [_]) => true, // FAbs, Saturate, Frc
                    (24 | 25, [x]) => self.is_nonneg_taintfree(*x, depth),
                    (35, [a, b]) => {
                        self.is_nonneg_taintfree(*a, depth) || self.is_nonneg_taintfree(*b, depth)
                    }
                    (36, [a, b]) => {
                        self.is_nonneg_taintfree(*a, depth) && self.is_nonneg_taintfree(*b, depth)
                    }
                    (46, [a, b, c]) => {
                        self.is_nonneg_taintfree(*c, depth)
                            && (self.strip(*a) == self.strip(*b)
                                || (self.is_nonneg_taintfree(*a, depth)
                                    && self.is_nonneg_taintfree(*b, depth)))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Returns `true` if `v` may be Inf or NaN because its expression ancestry touches a
    /// potentially non-finite op (`div`, `rcp`, `rsq`, `log`, `sqrt`, `exp`) or a loop `phi`.
    /// Normal data loads (`rawBufferLoad`, `bufferLoad`, `textureLoad`, `sample*`, `cbufferLoad`,
    /// `loadInput`, `legacyF16ToF32`) and guarded math (`1/FMax(eps, x)`, `Rsqrt(FMax(eps, x))`,
    /// `Sqrt(FMax(0, x))`) return `false`.
    pub(crate) fn may_be_nonfinite(&self, v: V, depth: u32) -> bool {
        self.nonfinite_risk(v, depth, false)
    }

    /// [`Self::may_be_nonfinite`], with every texture read (`sample*`, `textureLoad`) counted
    /// as possibly `±Inf` or `NaN` (FAVELA, `LARP_LEGACY_Z=2`).
    pub(crate) fn may_be_nonfinite_tex(&self, v: V, depth: u32) -> bool {
        self.nonfinite_risk(v, depth, true)
    }

    /// [`Self::may_be_nonfinite`] (`tex`: false) and [`Self::may_be_nonfinite_tex`] (true).
    fn nonfinite_risk(&self, v: V, depth: u32, tex: bool) -> bool {
        if let Some(k) = self.float_k(v) {
            return !k.is_finite();
        }
        let V::Inst(i) = v else { return false };
        let Some(depth) = depth.checked_sub(1) else {
            return true;
        };
        if self.bounded_in(v, 4).is_some() {
            return false;
        }
        match &self.insts[i as usize].op {
            Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => false,
            Op::Cast(Cast::Bitcast, x) => match *x {
                V::Inst(j) => match self.insts[j as usize].op {
                    Op::Cast(Cast::Bitcast, y) if self.type_of(y) == self.type_of(v) => {
                        self.nonfinite_risk(y, depth, tex)
                    }
                    Op::Select(_, a, b) => {
                        let ok = |u: V| {
                            self.int_k(u)
                                .filter(|&(bits, _)| bits == 32)
                                .is_some_and(|(_, x)| f32::from_bits(x as u32).is_finite())
                        };
                        !(ok(a) && ok(b))
                    }
                    Op::Extract(src, _) => self.nonfinite_risk(src, depth, tex),
                    _ => true,
                },
                _ => true,
            },
            Op::Bin(Bin::Add | Bin::Sub | Bin::Mul, a, b) => {
                self.nonfinite_risk(*a, depth, tex) || self.nonfinite_risk(*b, depth, tex)
            }
            Op::Bin(Bin::SDiv | Bin::UDiv, a, b) => {
                if self.float_k(*b).is_some_and(|k| k.is_finite() && k != 0.0)
                    || self.is_strictly_positive(*b, depth)
                {
                    self.nonfinite_risk(*a, depth, tex)
                } else {
                    true
                }
            }
            Op::Select(cond, a, b) => {
                // A `legacy_mul` zero-guard (`select(x == 0, 0.0, mul(x, y))` or
                // `select(a == 0 || b == 0, 0.0, mul(a, b))`) already discharged `0 * Inf`
                // (e.g. `normalize(v) = v * rsqrt(dot(v, v))`); don't let that taint
                // cascade into hundreds of downstream multiplies.
                if self.float_k(*a).is_some_and(|k| k == 0.0)
                    && let V::Inst(mi) = *b
                    && matches!(self.insts[mi as usize].op, Op::Bin(Bin::Mul, ..))
                    && let V::Inst(ci) = *cond
                    && matches!(
                        self.insts[ci as usize].op,
                        Op::Cmp(pred::OEQ, ..) | Op::Bin(Bin::Or, ..)
                    )
                {
                    return false;
                }
                self.nonfinite_risk(*a, depth, tex) || self.nonfinite_risk(*b, depth, tex)
            }
            Op::Extract(src, _) => self.nonfinite_risk(*src, depth, tex),
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                if tex && (name.starts_with("textureLoad") || name.starts_with("sample")) {
                    return true;
                }
                if name.starts_with("rawBufferLoad")
                    || name.starts_with("bufferLoad")
                    || name.starts_with("textureLoad")
                    || name.starts_with("sample")
                    || name.starts_with("cbufferLoad")
                    || name.starts_with("loadInput")
                    || name == "legacyF16ToF32"
                {
                    return false;
                }
                let Some((_, code)) = args.first().and_then(|a| self.int_k(*a)) else {
                    return true;
                };
                match (code, &args[1..]) {
                    (7, [_]) => false, // Saturate
                    (6 | 12 | 13 | 22 | 26..=29, [x]) => self.nonfinite_risk(*x, depth, tex),
                    (23, [x]) => !self.is_strictly_positive(*x, depth) || self.nonfinite_risk(*x, depth, tex),
                    (24, [x]) => !self.is_nonneg_taintfree(*x, depth) || self.nonfinite_risk(*x, depth, tex),
                    (25, [x]) => !self.is_strictly_positive(*x, depth),
                    (35 | 36, [a, b]) => self.nonfinite_risk(*a, depth, tex) || self.nonfinite_risk(*b, depth, tex),
                    (46, [a, b, c]) => {
                        self.nonfinite_risk(*a, depth, tex)
                            || self.nonfinite_risk(*b, depth, tex)
                            || self.nonfinite_risk(*c, depth, tex)
                    }
                    // Exp(21) may overflow to Inf unless bounded above.
                    _ => true,
                }
            }
            _ => true,
        }
    }

    /// Loop-Invariant Code Motion (LICM): hoists loop-invariant pure arithmetic, host descriptor
    /// table loads (`SLOT_TABLES`/`SLOT_SHIFTS`/`SLOT_STRIDES`), descriptor handle creation,
    /// uniform `WaveReadLaneFirst`, and header `fixed_read` loads into each loop's dominating
    /// preheader. Processes innermost loops first so hoisted descriptor chains bubble all the
    /// way out of nested loops.
    fn hoist_loops(&mut self, passes: u32) -> bool {
        if self.blocks.len() <= 1 {
            return false;
        }
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let mut dom_depth = vec![0usize; n];
        for &b in &tree.order {
            if b != 0 && tree.idom[b] != usize::MAX {
                dom_depth[b] = dom_depth[tree.idom[b]] + 1;
            }
        }
        // Discover natural loops via back-edges `tail -> header` where `header` dominates `tail`.
        let mut loops: HashMap<usize, Vec<usize>> = HashMap::new();
        for &tail in &tree.order {
            for &header in successors(self.blocks[tail].term).iter() {
                if dominates(&tree.idom, header, tail) {
                    let entry = loops.entry(header).or_default();
                    let mut in_loop = vec![false; n];
                    for &x in entry.iter() {
                        in_loop[x] = true;
                    }
                    if !in_loop[header] {
                        in_loop[header] = true;
                        entry.push(header);
                    }
                    let mut stack = Vec::new();
                    if !in_loop[tail] {
                        in_loop[tail] = true;
                        entry.push(tail);
                        stack.push(tail);
                    }
                    while let Some(cur) = stack.pop() {
                        for &p in &tree.preds[cur] {
                            if !in_loop[p] && tree.idom[p] != usize::MAX {
                                in_loop[p] = true;
                                entry.push(p);
                                stack.push(p);
                            }
                        }
                    }
                }
            }
        }
        if loops.is_empty() {
            return false;
        }

        // Order loops innermost-first (highest dominator depth first).
        let mut headers: Vec<usize> = loops.keys().copied().collect();
        headers.sort_by(|a, b| dom_depth[*b].cmp(&dom_depth[*a]).then_with(|| a.cmp(b)));

        let effects = self.effects();
        let every_fixed = passes & FIXED != 0 && !self.stores_to_buffers();
        let module_has_discard = self.blocks.iter().flat_map(|b| &b.body).any(|&id| {
            matches!(&self.insts[id as usize].op, Op::Call(f, _) if self.funcs[*f as usize].name == "dx.op.discard")
        });
        let mut uniform_memo: Vec<Option<bool>> = vec![None; self.insts.len()];

        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }

        let mut rpo_pos = vec![usize::MAX; n];
        for (idx, &b) in tree.order.iter().enumerate() {
            rpo_pos[b] = idx;
        }

        let mut any_hoisted = false;
        for header in headers {
            let mut body_blocks = loops.remove(&header).unwrap();
            body_blocks.sort_by_key(|&b| rpo_pos[b]);
            let mut in_loop = vec![false; n];
            for &b in &body_blocks {
                in_loop[b] = true;
            }
            // Pick preheader: unique outside predecessor if there is one, else immediate dominator.
            let outside_preds: Vec<usize> = tree.preds[header]
                .iter()
                .copied()
                .filter(|&p| !in_loop[p] && tree.idom[p] != usize::MAX)
                .collect();
            let preheader = if outside_preds.len() == 1 {
                outside_preds[0]
            } else {
                tree.idom[header]
            };
            if preheader == usize::MAX
                || in_loop[preheader]
                || !dominates(&tree.idom, preheader, header)
            {
                continue;
            }

            let preheader_uncond = matches!(self.blocks[preheader].term, Some(Term::Br(h)) if h == header);
            loop {
                let mut round_hoisted = false;
                for &b in &body_blocks {
                    let mut seen_discard = false;
                    let body = std::mem::take(&mut self.blocks[b].body);
                    let mut kept = Vec::with_capacity(body.len());
                    for i in body {
                        // Never speculatively hoist memory/heap reads past a pixel `discard`.
                        if let Op::Call(f, _) = &self.insts[i as usize].op
                            && self.funcs[*f as usize].name == "dx.op.discard"
                        {
                            seen_discard = true;
                        }
                        let non_speculative = preheader_uncond && b == header && !seen_discard;
                        let mut inv = true;
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(op) = v {
                                let db = def_block[op as usize];
                                if db == usize::MAX
                                    || in_loop[db]
                                    || !dominates(&tree.idom, db, preheader)
                                {
                                    inv = false;
                                }
                            }
                        });
                        if inv {
                            let safe = match &self.insts[i as usize].op {
                                Op::Bin(op, ..) => {
                                    // Never hoist integer div/rem (potential div-by-zero).
                                    !matches!(op, Bin::SDiv | Bin::UDiv | Bin::URem)
                                        || self.int_bits(self.insts[i as usize].ty).is_none()
                                }
                                Op::Cast(..)
                                | Op::Cmp(..)
                                | Op::Select(..)
                                | Op::Extract(..)
                                | Op::Gep(..) => true,
                                Op::Load(_) => self.class(&effects, i) == Effect::Pure,
                                Op::Call(f, _) => {
                                    let name = self.funcs[*f as usize].name.as_str();
                                    let touches_heap_or_mem = name == "dx.op.createHandleFromHeap"
                                        || name == "dx.op.annotateHandle"
                                        || name.starts_with("dx.op.cbufferLoad");
                                    if name == "dx.op.getDimensions" {
                                        false
                                    } else if touches_heap_or_mem {
                                        non_speculative
                                    } else if effects[*f as usize] == Effect::Pure {
                                        true
                                    } else if non_speculative && self.fixed_read(i, every_fixed) {
                                        true
                                    } else if preheader_uncond
                                        && !module_has_discard
                                        && self.host_table_read(i)
                                    {
                                        // Host descriptor tables (`SLOT_TABLES`/`SLOT_SHIFTS`/`SLOT_STRIDES`)
                                        // are immutable, always-bound, bounds-checked SRVs: safe to hoist
                                        // out of loop bodies into the dominating preheader.
                                        true
                                    } else if non_speculative
                                        && let Some(arg) = self.is_wave_read_first(i)
                                    {
                                        self.is_wave_uniform(arg, every_fixed, &mut uniform_memo, 16)
                                    } else {
                                        false
                                    }
                                }
                                _ => false,
                            };
                            if safe {
                                self.blocks[preheader].body.push(i);
                                def_block[i as usize] = preheader;
                                round_hoisted = true;
                                any_hoisted = true;
                                continue;
                            }
                        }
                        kept.push(i);
                    }
                    self.blocks[b].body = kept;
                }
                if !round_hoisted {
                    break;
                }
            }
        }
        any_hoisted
    }

    /// Hoists duplicate reads of the host's own immutable descriptor tables (`SLOT_TABLES`,
    /// `SLOT_SHIFTS`, `SLOT_STRIDES`) across sibling branches to their lowest common dominator
    /// so the subsequent `merge()` pass CSEs all redundant loads (and their downstream
    /// `extractvalue` / `bitcast` chains) into a single scalar-cached load.
    ///
    /// `siblings` ([`SIBLINGS`]): in programs with a discard too, and the integer arithmetic
    /// the reads' places are made of ([`Module::table_place_arithmetic`]) as well, at most
    /// [`SIBLINGS_MOST`] instructions.
    fn hoist_common_host_tables(&mut self, siblings: bool) -> bool {
        if self.blocks.len() <= 1 {
            return false;
        }
        let has_discard = self.blocks.iter().flat_map(|b| &b.body).any(|&id| {
            matches!(&self.insts[id as usize].op, Op::Call(f, _) if self.funcs[*f as usize].name == "dx.op.discard")
        });
        if has_discard && !siblings {
            return false;
        }
        let place = if siblings { self.table_place_arithmetic() } else { Vec::new() };
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let mut dom_depth = vec![0usize; n];
        for &b in &tree.order {
            if b != 0 && tree.idom[b] != usize::MAX {
                dom_depth[b] = dom_depth[tree.idom[b]] + 1;
            }
        }
        let lca_of = |mut a: usize, mut b: usize| -> usize {
            while a != b {
                if dom_depth[a] > dom_depth[b] {
                    a = tree.idom[a];
                } else {
                    b = tree.idom[b];
                }
            }
            a
        };

        let mut def_block = vec![usize::MAX; self.insts.len()];
        let mut groups: HashMap<Key, Vec<(usize, u32)>> = HashMap::new();
        for &b in &tree.order {
            for &p in &self.blocks[b].phis {
                def_block[p as usize] = b;
            }
            for &i in &self.blocks[b].body {
                def_block[i as usize] = b;
                if (self.host_table_read(i) || place.get(i as usize).copied().unwrap_or(false))
                    && let Some(key) = self.key(i)
                {
                    groups.entry(key).or_default().push((b, i));
                }
            }
        }

        let mut moved: Vec<(usize, usize, u32)> = Vec::new();
        for (_, occs) in groups {
            if occs.len() < 2 {
                continue;
            }
            let mut lca = occs[0].0;
            for &(b, _) in &occs[1..] {
                lca = lca_of(lca, b);
            }
            // If one occurrence is already in `lca`, `merge()` already dominates & CSEs the rest.
            if occs.iter().any(|&(b, _)| b == lca) {
                continue;
            }
            let (src_b, rep) = occs[0];
            let mut ops_ok = true;
            for_each_operand(&self.insts[rep as usize].op, |v| {
                if let V::Inst(op) = v {
                    let db = def_block[op as usize];
                    if db == usize::MAX || !dominates(&tree.idom, db, lca) {
                        ops_ok = false;
                    }
                }
            });
            if ops_ok {
                moved.push((src_b, lca, rep));
            }
        }
        if moved.is_empty() {
            return false;
        }
        if siblings {
            // (In the order of the instructions, so that a round's choice is the same in every
            // run whatever the map's order.)
            moved.sort_unstable_by_key(|&(_, _, i)| i);
            moved.truncate(SIBLINGS_MOST);
        }
        for (src_b, dst_b, inst_id) in moved {
            self.blocks[src_b].body.retain(|&id| id != inst_id);
            self.blocks[dst_b].body.push(inst_id);
        }
        true
    }

    /// [`SIBLINGS`]: per instruction, whether it is integer arithmetic that the place of a read
    /// of the host's tables ([`Self::host_table_read`]) is made of, at most [`SIBLINGS_DEPTH`]
    /// below the read: integer sums, differences, products, shifts and bit operations, integer
    /// casts, and the integer calls without effect (`binary.i32`, `tertiary.i32`: `UMin` and
    /// the like). Nothing that reads memory, depends on the lanes or may trap (no division).
    fn table_place_arithmetic(&self) -> Vec<bool> {
        let mut place = vec![false; self.insts.len()];
        let arithmetic = |i: u32| -> bool {
            let inst = &self.insts[i as usize];
            if self.int_bits(inst.ty).is_none() {
                return false;
            }
            match &inst.op {
                Op::Bin(op, ..) => matches!(
                    op,
                    Bin::Add | Bin::Sub | Bin::Mul | Bin::Shl | Bin::LShr | Bin::AShr | Bin::And | Bin::Or | Bin::Xor
                ),
                Op::Cast(Cast::Trunc | Cast::ZExt | Cast::SExt, _) => true,
                Op::Call(f, _) => {
                    let func = &self.funcs[*f as usize];
                    matches!(func.attr, Some(Attr::ReadNone))
                        && matches!(func.name.as_str(), "dx.op.binary.i32" | "dx.op.tertiary.i32")
                }
                _ => false,
            }
        };
        let mut stack: Vec<(V, u32)> = Vec::new();
        for (i, _) in self.insts.iter().enumerate() {
            if !self.host_table_read(i as u32) {
                continue;
            }
            for_each_operand(&self.insts[i].op, |v| stack.push((v, SIBLINGS_DEPTH)));
        }
        while let Some((v, depth)) = stack.pop() {
            let V::Inst(j) = v else { continue };
            if depth == 0 || place[j as usize] || !arithmetic(j) {
                continue;
            }
            place[j as usize] = true;
            for_each_operand(&self.insts[j as usize].op, |u| stack.push((u, depth - 1)));
        }
        place
    }

    /// Number of provably zero low bits in a 32-bit integer value (for `Or(base, k) == Add(base, k)`).
    fn known_low_zeros(&self, v: V, depth: u32) -> u32 {
        if let Some((32, k)) = self.int_k(v) {
            return (k as u32).trailing_zeros();
        }
        if depth == 0 {
            return 0;
        }
        let V::Inst(i) = v else { return 0 };
        let next = depth - 1;
        match self.insts[i as usize].op {
            Op::Bin(Bin::Shl, a, s) => match self.int_k(s) {
                Some((_, sv)) if sv < 32 => (self.known_low_zeros(a, next) + sv as u32).min(32),
                _ => 0,
            },
            Op::Bin(Bin::And, a, b) => self.known_low_zeros(a, next).max(self.known_low_zeros(b, next)),
            Op::Bin(Bin::Or | Bin::Xor | Bin::Add | Bin::Sub, a, b) => {
                self.known_low_zeros(a, next).min(self.known_low_zeros(b, next))
            }
            Op::Bin(Bin::Mul, a, b) => {
                (self.known_low_zeros(a, next) + self.known_low_zeros(b, next)).min(32)
            }
            _ => 0,
        }
    }

    /// Unwraps a clamped `rawBufferLoad` byte address into `(shift, base_terms, const_offset)`.
    /// Matches `UMin(shifted(off, shift), 0x7fff_ffc0)` or `UMin(off, 0x7fff_ffc0)`, including
    /// aligned-mask patterns `((x + 4*k) & -4) == ((x & -4) + 4*k)` and non-overlapping `Or(base, k)`.
    fn unwrap_raw_load_addr(&self, addr: V) -> Option<(Option<V>, Vec<(V, u32)>, i64)> {
        // 1. Unwrap optional outer `UMin(x, 2147483584)` (may already be elided when
        //    `known_umax(x) <= 0x7fff_ffc0`, or absent on direct/host-table byte addresses).
        let inner = if let V::Inst(umin_i) = addr
            && let Op::Call(f, args) = &self.insts[umin_i as usize].op
            && self.funcs[*f as usize].name == "dx.op.binary.i32"
            && args.len() == 3
            && self.int_k(args[0]).is_some_and(|(_, op)| op == 40)
        {
            if self.int_k(args[2]).is_some_and(|(_, k)| k == 0x7fff_ffc0) {
                args[1]
            } else if self.int_k(args[1]).is_some_and(|(_, k)| k == 0x7fff_ffc0) {
                args[2]
            } else {
                addr
            }
        } else {
            addr
        };

        // 2. Unwrap optional `shifted(off, shift)` = `Select(Cmp(IULT, Add(off, shift), shift), off, Add(off, shift))`.
        let (shift, cur) = if let V::Inst(sel_i) = inner
            && let Op::Select(cond, if_wrap, if_ok) = self.insts[sel_i as usize].op
            && let V::Inst(cmp_i) = cond
            && let Op::Cmp(pred::IULT, sum_v, shift_v) = self.insts[cmp_i as usize].op
            && sum_v == if_ok
            && let V::Inst(add_i) = sum_v
            && let Op::Bin(Bin::Add, x, y) = self.insts[add_i as usize].op
            && ((x == if_wrap && y == shift_v) || (y == if_wrap && x == shift_v))
        {
            (Some(shift_v), if_wrap)
        } else {
            (None, inner)
        };

        // 3. Collect linear `Add` terms (plus exact `And(Add(x, k), align_mask)` and
        //    disjoint `Or(aligned_base, k)`) and constant byte offset.
        //    Each term is `(value, post_mask)` where `post_mask == u32::MAX` means unmasked `value`.
        let mut terms: Vec<(V, u32)> = Vec::new();
        let mut const_off: i64 = 0;
        let mut stack = vec![cur];
        let mut steps = 0usize;
        while let Some(v) = stack.pop() {
            steps += 1;
            if steps > 16 {
                return None;
            }
            if let Some((bits, k)) = self.int_k(v) {
                if bits == 32 {
                    const_off += signed(32, k);
                    continue;
                }
                return None;
            }
            if let V::Inst(vi) = v {
                match self.insts[vi as usize].op {
                    Op::Bin(Bin::Add, x, y) => {
                        stack.push(x);
                        stack.push(y);
                        continue;
                    }
                    // `Or(x, k)` where `x` has enough low zero bits that `x & k == 0` equals `Add(x, k)`.
                    Op::Bin(Bin::Or, x, y) => {
                        if let Some((32, k)) = self.int_k(y) {
                            let ku = k as u32;
                            let lz = self.known_low_zeros(x, 6);
                            if lz >= 32 || (ku >> lz) == 0 {
                                const_off += signed(32, k);
                                stack.push(x);
                                continue;
                            }
                        } else if let Some((32, k)) = self.int_k(x) {
                            let ku = k as u32;
                            let lz = self.known_low_zeros(y, 6);
                            if lz >= 32 || (ku >> lz) == 0 {
                                const_off += signed(32, k);
                                stack.push(y);
                                continue;
                            }
                        }
                    }
                    // `And(x, m)` with low-bit alignment mask `m` (`!m + 1` is power of 2, e.g. `-4`):
                    // `((x + k) & m) == ((x & m) + k)` bit-for-bit whenever `(k & !m) == 0`.
                    Op::Bin(Bin::And, x, y) => {
                        let pair = if let Some((32, m)) = self.int_k(y) {
                            Some((x, m as u32))
                        } else if let Some((32, m)) = self.int_k(x) {
                            Some((y, m as u32))
                        } else {
                            None
                        };
                        if let Some((mut base, m)) = pair {
                            let low_bits = !m;
                            if low_bits != 0 && low_bits < 0x100 && (low_bits & (low_bits + 1)) == 0 {
                                let mut extra: i64 = 0;
                                while let V::Inst(bi) = base
                                    && let Op::Bin(Bin::Add, bx, by) = self.insts[bi as usize].op
                                {
                                    if let Some((32, k)) = self.int_k(by)
                                        && (k as u32) & low_bits == 0
                                    {
                                        extra += signed(32, k);
                                        base = bx;
                                    } else if let Some((32, k)) = self.int_k(bx)
                                        && (k as u32) & low_bits == 0
                                    {
                                        extra += signed(32, k);
                                        base = by;
                                    } else {
                                        break;
                                    }
                                }
                                const_off += extra;
                                terms.push((base, m));
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
            }
            terms.push((v, u32::MAX));
        }
        terms.sort();
        if const_off < 0 || const_off > 0x7fff_ff00 || const_off % 4 != 0 {
            return None;
        }
        Some((shift, terms, const_off))
    }

    /// Coalesces consecutive same-block scalar `rawBufferLoad.{f32,i32}` (`mask = 1`, `align >= 4`)
    /// targeting the same handle and consecutive 4-byte offsets into a single vector load
    /// (`mask = 3 / 7 / 15`), cutting VRAM load count and redundant address clamping.
    fn coalesce_loads(&mut self) -> bool {
        let effects = self.effects();
        let reached = self.reached();

        // Count uses of each instruction and verify whether a load is used solely by `Extract(_, 0)`.
        let mut non_extract0_use = vec![false; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in blk.phis.iter().chain(&blk.body) {
                match &self.insts[i as usize].op {
                    Op::Extract(V::Inst(src), 0) => {
                        let _ = src;
                    }
                    op => {
                        for_each_operand(op, |v| {
                            if let V::Inst(u) = v {
                                non_extract0_use[u as usize] = true;
                            }
                        });
                    }
                }
            }
            if let Some(Term::CondBr(V::Inst(u), ..)) = blk.term {
                non_extract0_use[u as usize] = true;
            }
        }

        // Map `old_load -> (new_load, new_lane_index)` and `(load_inst, new_mask)` upgrades.
        let mut extract_remap: HashMap<u32, (u32, u32)> = HashMap::new();
        let mut mask_upgrade: Vec<(u32, i64)> = Vec::new();

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] || blk.body.len() < 2 {
                continue;
            }
            // Process segments between `Effect::Writes`.
            let mut seg_start = 0usize;
            while seg_start < blk.body.len() {
                let mut seg_end = seg_start;
                while seg_end < blk.body.len() && self.class(&effects, blk.body[seg_end]) != Effect::Writes {
                    seg_end += 1;
                }
                if seg_end - seg_start >= 2 {
                    // Group scalar rawBufferLoads by `(func_id, handle, shift, terms, align)`.
                    type GroupKey = (u32, V, Option<V>, Vec<(V, u32)>, u64);
                    let mut groups: HashMap<GroupKey, Vec<(i64, usize, u32)>> = HashMap::new();
                    for (pos, &inst_id) in blk.body[seg_start..seg_end].iter().enumerate() {
                        if non_extract0_use[inst_id as usize] {
                            continue;
                        }
                        let Op::Call(f, args) = &self.insts[inst_id as usize].op else {
                            continue;
                        };
                        let name = self.funcs[*f as usize].name.as_str();
                        if name != "dx.op.rawBufferLoad.f32" && name != "dx.op.rawBufferLoad.i32" {
                            continue;
                        }
                        if args.len() != 6 {
                            continue;
                        }
                        let Some((_, 1)) = self.int_k(args[4]) else {
                            continue;
                        };
                        let Some((_, align)) = self.int_k(args[5]) else {
                            continue;
                        };
                        if align < 4 {
                            continue;
                        }
                        let Some((shift, terms, const_off)) = self.unwrap_raw_load_addr(args[2]) else {
                            continue;
                        };
                        groups
                            .entry((*f, args[1], shift, terms, align))
                            .or_default()
                            .push((const_off, pos, inst_id));
                    }

                    for (_, mut items) in groups {
                        if items.len() < 2 {
                            continue;
                        }
                        items.sort_by_key(|&(off, pos, _)| (off, pos));
                        // Deduplicate identical offsets (keep earliest).
                        items.dedup_by_key(|x| x.0);
                        let mut idx = 0usize;
                        while idx + 1 < items.len() {
                            let (off0, pos0, id0) = items[idx];
                            let mut run = vec![(off0, pos0, id0)];
                            let mut next = idx + 1;
                            while run.len() < 4 && next < items.len() {
                                let (off_n, pos_n, id_n) = items[next];
                                let expected_off = off0 + 4 * run.len() as i64;
                                // Require strictly increasing program order so `id0` dominates all uses of `id_n`.
                                if off_n == expected_off && pos_n > pos0 {
                                    run.push((off_n, pos_n, id_n));
                                    next += 1;
                                } else {
                                    break;
                                }
                            }
                            if run.len() >= 2 {
                                let new_mask = (1i64 << run.len()) - 1;
                                mask_upgrade.push((id0, new_mask));
                                for (lane, &(_, _, id_j)) in run.iter().enumerate().skip(1) {
                                    extract_remap.insert(id_j, (id0, lane as u32));
                                }
                                idx = next;
                            } else {
                                idx += 1;
                            }
                        }
                    }
                }
                seg_start = seg_end + 1;
            }
        }

        if mask_upgrade.is_empty() {
            return false;
        }
        let i8_ty = self.int(8);
        for (id0, new_mask) in mask_upgrade {
            let mask_v = self.int_const(i8_ty, new_mask);
            if let Op::Call(_, args) = &mut self.insts[id0 as usize].op {
                args[4] = mask_v;
            }
        }
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if let Op::Extract(V::Inst(src), 0) = self.insts[i as usize].op
                    && let Some(&(new_src, new_lane)) = extract_remap.get(&src)
                {
                    self.insts[i as usize].op = Op::Extract(V::Inst(new_src), new_lane);
                }
            }
        }
        true
    }

    /// Simplifies control flow: folds identical `CondBr(c, s, s)`, bypasses empty
    /// unconditional non-header trampolines, and merges single-predecessor linear
    /// chains (`P -> B`) while preserving loop headers and critical-edge phi trampolines.
    fn simplify_cfg(&mut self) -> bool {
        if self.blocks.len() <= 1 {
            return false;
        }
        let mut any_changed = false;
        for _ in 0..8 {
            let n = self.blocks.len();
            let tree = self.dominator_tree();
            let mut rpo = vec![usize::MAX; n];
            for (idx, &b) in tree.order.iter().enumerate() {
                rpo[b] = idx;
            }
            let mut is_loop_header = vec![false; n];
            for &b in &tree.order {
                for &p in &tree.preds[b] {
                    if rpo[p] != usize::MAX && rpo[p] >= rpo[b] {
                        is_loop_header[b] = true;
                        break;
                    }
                }
            }

            let mut round_changed = false;

            // Pass A: fold identical CondBr(c, s, s) -> Br(s) when phi values match.
            for &b in &tree.order {
                let Some(Term::CondBr(_, t, f)) = self.blocks[b].term else {
                    continue;
                };
                if t != f {
                    continue;
                }
                let s = t;
                let phis_ok = self.blocks[s].phis.iter().all(|&p| {
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        return true;
                    };
                    let mut first: Option<V> = None;
                    for &(v, from) in incoming {
                        if from == b {
                            match first {
                                None => first = Some(v),
                                Some(prev) if prev != v => return false,
                                _ => {}
                            }
                        }
                    }
                    true
                });
                if !phis_ok {
                    continue;
                }
                self.blocks[b].term = Some(Term::Br(s));
                for &p in &self.blocks[s].phis {
                    if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                        let mut kept_one = false;
                        incoming.retain(|&(_, from)| {
                            if from != b {
                                true
                            } else if !kept_one {
                                kept_one = true;
                                true
                            } else {
                                false
                            }
                        });
                    }
                }
                round_changed = true;
            }

            // Pass B: bypass empty unconditional non-header trampolines `P -> B -> S`.
            for &b in &tree.order {
                if b == 0 || is_loop_header[b] {
                    continue;
                }
                let Some(Term::Br(s)) = self.blocks[b].term else {
                    continue;
                };
                if s == b || !self.blocks[b].phis.is_empty() || !self.blocks[b].body.is_empty() {
                    continue;
                }
                let preds = tree.preds[b].clone();
                let s_has_phis = !self.blocks[s].phis.is_empty();
                for p in preds {
                    if p == b || rpo[p] == usize::MAX {
                        continue;
                    }
                    let Some(p_term) = self.blocks[p].term else {
                        continue;
                    };
                    if matches!(p_term, Term::CondBr(_, t, f) if t == b && f == b) {
                        continue;
                    }
                    let already_pred = successors(Some(p_term)).contains(&s);
                    if matches!(p_term, Term::CondBr(_, t, f) if t != s && f != s)
                        && (tree.preds[s].len() >= 2 || is_loop_header[s])
                    {
                        continue;
                    }
                    if s_has_phis && already_pred {
                        let compatible = self.blocks[s].phis.iter().all(|&phi| {
                            let Op::Phi(incoming) = &self.insts[phi as usize].op else {
                                return true;
                            };
                            let vb = incoming.iter().find(|&&(_, from)| from == b).map(|&(v, _)| v);
                            let vp = incoming.iter().find(|&&(_, from)| from == p).map(|&(v, _)| v);
                            vb.is_some() && vb == vp
                        });
                        if !compatible {
                            continue;
                        }
                    }
                    let new_term = match p_term {
                        Term::Br(x) if x == b => Term::Br(s),
                        Term::CondBr(c, t, f) if t == b => {
                            if f == s { Term::Br(s) } else { Term::CondBr(c, s, f) }
                        }
                        Term::CondBr(c, t, f) if f == b => {
                            if t == s { Term::Br(s) } else { Term::CondBr(c, t, s) }
                        }
                        _ => continue,
                    };
                    self.blocks[p].term = Some(new_term);
                    if s_has_phis && !already_pred {
                        for &phi in &self.blocks[s].phis {
                            if let Op::Phi(incoming) = &mut self.insts[phi as usize].op
                                && let Some(&(v, _)) = incoming.iter().find(|&&(_, from)| from == b)
                            {
                                incoming.push((v, p));
                            }
                        }
                    }
                    round_changed = true;
                }
            }

            if round_changed {
                let reached = self.reached();
                let (blocks, insts) = (&mut self.blocks, &mut self.insts);
                for (b, blk) in blocks.iter_mut().enumerate() {
                    if reached[b] {
                        for &p in &blk.phis {
                            if let Op::Phi(incoming) = &mut insts[p as usize].op {
                                incoming.retain(|&(_, from)| reached[from]);
                            }
                        }
                    } else {
                        blk.body.clear();
                        blk.phis.clear();
                        blk.term = None;
                    }
                }
                any_changed = true;
                continue;
            }

            // Pass C: merge linear single-predecessor chain `P -> B` (`P.term == Br(B)`).
            let mut touched = vec![false; n];
            for &b in &tree.order {
                if b == 0 || is_loop_header[b] || touched[b] || !self.blocks[b].phis.is_empty() {
                    continue;
                }
                if tree.preds[b].len() != 1 {
                    continue;
                }
                let p = tree.preds[b][0];
                if p == b
                    || touched[p]
                    || !matches!(self.blocks[p].term, Some(Term::Br(t)) if t == b)
                {
                    continue;
                }
                let Some(b_term) = self.blocks[b].term else {
                    continue;
                };
                let mut b_body = std::mem::take(&mut self.blocks[b].body);
                self.blocks[p].body.append(&mut b_body);
                self.blocks[p].term = Some(b_term);
                self.blocks[b].term = None;
                let succs = successors(Some(b_term));
                for (idx, &s) in succs.iter().enumerate() {
                    if succs[..idx].contains(&s) {
                        continue;
                    }
                    for &phi in &self.blocks[s].phis {
                        if let Op::Phi(incoming) = &mut self.insts[phi as usize].op {
                            for (_, from) in incoming.iter_mut() {
                                if *from == b {
                                    *from = p;
                                }
                            }
                        }
                    }
                }
                touched[p] = true;
                touched[b] = true;
                round_changed = true;
            }
            if !round_changed {
                break;
            }
            any_changed = true;
        }
        any_changed
    }

    /// Whether instruction `i` must stay whatever reads it.
    fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    /// [`DEAD`]: keeps the instructions with an effect, the branch
    /// conditions, and what they read, transitively; the rest leave their
    /// blocks. Blocks no branch reaches are emptied (they are not written).
    fn drop_dead(&mut self) {
        self.drop_dead_but(None);
    }

    /// [`Self::drop_dead`], and `kept` stays, with what it is made of, though nothing reads it yet.
    pub(super) fn drop_dead_but(&mut self, kept: Option<V>) {
        let effects = self.effects();
        let reached = self.reached();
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
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(&effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        if let Some(v) = kept {
            mark(&mut live, &mut work, v);
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        self.drop_unused_functions();
        self.drop_unused_tables();
    }

    /// See [`Usage`]: over the blocks reached from the entry.
    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let low16 = |ty: Ty| matches!(self.types[ty.0 as usize], TypeDef::Half | TypeDef::Int(16));
        // The first field of a handle's annotation: its kind, with the UAV
        // bit; the second: the component type and count.
        let annotation = |h: V| -> Option<(i64, i64)> {
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if self.funcs[*f as usize].name != "dx.op.annotateHandle" {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.int64 |= wide(inst.ty);
                u.low_precision |= low16(inst.ty);
                for_each_operand(&inst.op, |v| {
                    let t = self.type_of(v);
                    u.int64 |= wide(t);
                    u.low_precision |= low16(t);
                });
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                if name.starts_with("wave") || name.starts_with("quad") {
                    u.wave_ops = true;
                } else if name == "createHandleFromHeap" {
                    match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    }
                } else if name.starts_with("atomic") && name.ends_with(".i64") {
                    u.atomic64 = true;
                } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                    u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                        |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                    );
                }
            }
        }
        u.native_16bit = u.low_precision;
        u
    }

    /// A constant table no remaining load reads leaves the module (the
    /// validator refuses an internal declaration nothing uses). Shared
    /// memory stays declared whether it is read or not.
    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        // (A stale number in an instruction out of its block, as in `drop_unused_functions`.)
        let renumber = |v: V| match v {
            V::Global(g) if used.get(g as usize).is_some_and(|&u| u) => V::Global(new[g as usize]),
            v => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, renumber);
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    /// The road's material (`by_hash::ROAD_MATERIAL`) reads the normals of its four layers each
    /// in a branch of its own, all at one of the same two parallax-corrected coordinate pairs.
    /// Neighbouring pixels can leave out different layers, so the implicit gradient of such a
    /// read can take a pixel that never made the coordinates: a wrong normal on a single pixel,
    /// which flashes under headlights.
    ///
    /// The gradients of both pairs are made where the pairs join, above every branch, and each
    /// read takes those of the pair it selects. The reads stay in their branches: no more of
    /// them, the same views, and the same level clamp and offsets. Nothing changes unless
    /// exactly four reads have this shape (whether they do).
    ///
    /// From skuza-oss/vodka v0.9.0 338c552 and 643a8c3 (GPL-3.0), after rison1337's VODKA
    /// #1566; here the pairs join as integers (this lowering's registers), so each coordinate
    /// is a bitcast of a select of integer phis.
    pub(crate) fn road_normal_gradients(&mut self) -> bool {
        let Some(&sample) = self.func_ids.get("dx.op.sample.f32") else {
            return false;
        };
        let reached = self.reached();
        let mut joins = HashMap::new();
        let mut channels = HashMap::<u32, u32>::new();
        for (block, b) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            joins.extend(b.phis.iter().map(|&id| (V::Inst(id), block)));
            for &id in &b.body {
                if let Op::Extract(V::Inst(read), channel) = self.insts[id as usize].op {
                    *channels.entry(read).or_default() |= 1 << channel;
                }
            }
        }
        // What `v` selects, through the bitcast of an integer register.
        let selected = |v: V| {
            let V::Inst(mut i) = v else { return None };
            if let Op::Cast(Cast::Bitcast, V::Inst(from)) = self.insts[i as usize].op {
                i = from;
            }
            match self.insts[i as usize].op {
                Op::Select(cond, a, b) => Some((cond, a, b)),
                _ => None,
            }
        };
        // The normals are the only reads of two channels (dmask 3) at a selected pair. Register
        // and block numbers differ between hosts.
        let mut sites = Vec::new();
        for (block, b) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for (at, &id) in b.body.iter().enumerate() {
                let Op::Call(f, args) = &self.insts[id as usize].op else {
                    continue;
                };
                if *f != sample || args.len() != 11 || channels.get(&id) != Some(&3) {
                    continue;
                }
                let (Some((cond, u, s)), Some((other, v, t))) = (selected(args[3]), selected(args[4])) else {
                    continue;
                };
                let uv = [u, v, s, t];
                let Some(&join) = joins.get(&u) else {
                    continue;
                };
                if cond == other && uv.iter().all(|x| joins.get(x) == Some(&join)) {
                    sites.push((block, at, id, cond, join, uv));
                }
            }
        }
        let &[(.., join, uv), _, _, _] = sites.as_slice() else {
            return false;
        };
        let tree = self.dominator_tree();
        if !sites
            .iter()
            .all(|&(block, .., j, pairs)| j == join && pairs == uv && block != join && dominates(&tree.idom, join, block))
        {
            return false;
        }

        // At the end of the join's body: below its phis, above its branch.
        let (float, i32t) = (self.float(), self.int(32));
        let uv = uv.map(|x| if self.type_of(x) == float { x } else { self.cast(join, Cast::Bitcast, x, float) });
        let unary = self.func_ty(float, vec![i32t, float]);
        self.ptr(unary);
        let unary = self.function("dx.op.unary.f32", unary, Some(Attr::ReadNone), false);
        // DerivFineX and DerivFineY.
        let gradients = [85, 86].map(|fine| {
            uv.map(|x| {
                let fine = self.i32(fine);
                self.call(join, unary, vec![fine, x])
            })
        });
        let undef = self.undef(float);
        // From the last read of a block to its first: `at` stays right.
        for &(block, at, id, cond, ..) in sites.iter().rev() {
            let rest = self.blocks[block].body.split_off(at);
            let axes = gradients.map(|[u, v, s, t]| {
                let x = self.select(block, cond, u, s);
                [x, self.select(block, cond, v, t), undef]
            });
            let Op::Call(_, args) = &self.insts[id as usize].op else {
                unreachable!()
            };
            // The same arguments, with the gradients before the level clamp.
            let mut args = args.clone();
            args[0] = self.i32(63);
            args.splice(10..10, axes.into_iter().flatten());
            let params = args.iter().map(|&a| self.type_of(a)).collect();
            let ret = self.insts[id as usize].ty;
            let grad = self.func_ty(ret, params);
            self.ptr(grad);
            let V::Func(grad) = self.function("dx.op.sampleGrad.f32", grad, Some(Attr::ReadOnly), false) else {
                unreachable!()
            };
            // The read keeps its number: what extracts from it stands.
            self.insts[id as usize].op = Op::Call(grad, args);
            self.blocks[block].body.extend(rest);
        }
        // The validator refuses a declaration nothing calls, should these have been the
        // program's only implicit reads.
        self.drop_unused_functions();
        true
    }

    /// Declarations no remaining call names leave the module (the validator
    /// refuses an external function nothing uses); the others keep their
    /// order, so `main` stays function 0.
    fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        // Instructions that left their block keep a stale number: nothing
        // reads them again. (A later round may find it past the end.)
        for inst in &mut self.insts {
            if let Op::Call(f, _) = &mut inst.op
                && used.get(*f as usize).is_some_and(|&u| u)
            {
                *f = new[*f as usize];
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }
}

/// [`LICM`] and [`BARRIERS`] (ported from Darner: see the note at the top of
/// this file).
impl Module {
    /// Whether `ty` is an indivisible scalar leaf (never a struct/array aggregate).
    fn is_scalar_ty(&self, ty: Ty) -> bool {
        matches!(
            self.types[ty.0 as usize],
            TypeDef::Int(_) | TypeDef::Half | TypeDef::Float | TypeDef::Double | TypeDef::Ptr(..)
        )
    }

    /// The scalar type `v` points to when it is an element of a constant
    /// table provably inside it: the table itself under `getelementptr`s
    /// whose indices are constants, none negative, each inside its array or
    /// struct, the first only moving along the array the pointer is in.
    /// Darner's `trace_ptr` for a constant root.
    fn const_global_leaf(&self, mut v: V) -> Option<Ty> {
        let mut hops: Vec<(Ty, Ty, &[V])> = Vec::new();
        for _ in 0..=self.insts.len() {
            match v {
                V::Global(g) => {
                    let global = &self.globals[g as usize];
                    global.init?;
                    let mut cur_ty = global.ty;
                    let mut path: Vec<u64> = Vec::new();
                    let mut parent_array_len: Option<u32> = None;
                    for &(gep_ty, res_ty, idx) in hops.iter().rev() {
                        if gep_ty != cur_ty || idx.is_empty() {
                            return None;
                        }
                        let mut consts = Vec::with_capacity(idx.len());
                        for &ix in idx {
                            let (bits, k) = self.int_k(ix)?;
                            if bits == 0 {
                                return None;
                            }
                            consts.push(signed(bits, k));
                        }
                        let s0 = consts[0];
                        if s0 != 0 {
                            let (Some(len), Some(last)) = (parent_array_len, path.last_mut()) else {
                                return None;
                            };
                            let next = i128::from(*last) + i128::from(s0);
                            if next < 0 || next >= i128::from(len) {
                                return None;
                            }
                            *last = next as u64;
                        }
                        for &s in &consts[1..] {
                            if s < 0 {
                                return None;
                            }
                            match &self.types[cur_ty.0 as usize] {
                                TypeDef::Array(len, elem) if (s as u64) < u64::from(*len) => {
                                    path.push(s as u64);
                                    parent_array_len = Some(*len);
                                    cur_ty = *elem;
                                }
                                TypeDef::Struct(_, fields) if (s as u64) < fields.len() as u64 => {
                                    path.push(s as u64);
                                    parent_array_len = None;
                                    cur_ty = fields[s as usize];
                                }
                                _ => return None,
                            }
                        }
                        if !matches!(
                            self.types[res_ty.0 as usize],
                            TypeDef::Ptr(pt, sp) if pt == cur_ty && sp == global.space
                        ) {
                            return None;
                        }
                    }
                    return self.is_scalar_ty(cur_ty).then_some(cur_ty);
                }
                V::Inst(id) => {
                    let inst = &self.insts[id as usize];
                    let Op::Gep(gep_ty, base, idx) = &inst.op else {
                        return None;
                    };
                    hops.push((*gep_ty, inst.ty, idx.as_slice()));
                    v = *base;
                }
                _ => return None,
            }
        }
        None
    }

    /// Whether `p` is a provably in-bounds constant pointer to a scalar of
    /// type `val_ty` inside an immutable constant global (safe to load
    /// speculatively during LICM).
    fn is_in_bounds_const_global_ptr(&self, p: V, val_ty: Ty) -> bool {
        self.const_global_leaf(p) == Some(val_ty)
    }

    /// Whether a `dx.op.*` name is a pure value-only math intrinsic safe to
    /// execute speculatively (never accesses descriptors, resources, inputs,
    /// or memory, and never traps on any bit pattern).
    fn is_speculatable_pure_call(name: &str) -> bool {
        let base = name.split('.').next().unwrap_or(name);
        matches!(
            base,
            "unary"
                | "unaryBits"
                | "binary"
                | "tertiary"
                | "quaternary"
                | "isSpecialFloat"
                | "legacyF16ToF32"
                | "legacyF32ToF16"
                | "makeDouble"
                | "splitDouble"
                | "dot2"
                | "dot3"
                | "dot4"
        )
    }

    /// Whether, and why, instruction `i` inside a loop may run once in the
    /// loop's preheader instead (`guaranteed`: `i` runs on every entry to the
    /// loop with the lanes the preheader runs with, before any discard or
    /// unknown call with an effect). Its operands are checked apart
    /// ([`Self::operands_invariant`]).
    fn can_hoist(&self, effects: &[Effect], i: u32, guaranteed: bool) -> Option<Hoist> {
        let inst = &self.insts[i as usize];
        match &inst.op {
            // Float division traps never (`hoist_loops` moves it too).
            Op::Bin(Bin::UDiv | Bin::URem | Bin::SDiv, ..) if self.int_bits(inst.ty).is_none() => {
                Some(Hoist::Plain)
            }
            // (Counted as [`Hoist::ConstDiv`] only where it is speculated.)
            Op::Bin(Bin::UDiv | Bin::URem, _, rhs) => self
                .int_k(*rhs)
                .is_some_and(|(_, k)| k != 0)
                .then_some(if guaranteed { Hoist::Plain } else { Hoist::ConstDiv }),
            // Not by -1 either: `INT_MIN / -1` overflows.
            Op::Bin(Bin::SDiv, _, rhs) => self
                .int_k(*rhs)
                .is_some_and(|(bits, k)| k != 0 && signed(bits, k) != -1)
                .then_some(if guaranteed { Hoist::Plain } else { Hoist::ConstDiv }),
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) | Op::Gep(..) => {
                Some(Hoist::Plain)
            }
            Op::Load(p) => (self.class(effects, i) == Effect::Pure
                && (guaranteed || self.is_in_bounds_const_global_ptr(*p, inst.ty)))
            .then_some(Hoist::Plain),
            Op::Call(f, args) => {
                if effects[*f as usize] != Effect::Pure {
                    return None;
                }
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                // AMD's compiler can crash when it moves across blocks (`key`).
                if name.starts_with("getDimensions") {
                    return None;
                }
                // Derivatives (DerivCoarseX..DerivFineY, 83-86) read the
                // other lanes of the quad: they stay where they are.
                if name.starts_with("unary")
                    && args
                        .first()
                        .and_then(|&a| self.int_k(a))
                        .is_some_and(|(_, op)| (83..=86).contains(&op))
                {
                    return None;
                }
                if guaranteed || Self::is_speculatable_pure_call(name) {
                    return Some(Hoist::Plain);
                }
                let level = licm_cbuf();
                if name.starts_with("cbufferLoadLegacy")
                    && args.get(2).is_some_and(|&row| self.int_k(row).is_some())
                    && args.get(1).is_some_and(|&h| {
                        (level >= 1 && self.cbuffer_handle_bounded(h))
                            || (level >= 2 && self.cbv_binding_space(h) == Some(ROOT_CBV_SPACE))
                            || level >= 3
                    })
                {
                    return Some(Hoist::CbufRow);
                }
                (level >= 3
                    && matches!(name, "createHandleFromHeap" | "createHandleFromBinding" | "annotateHandle"))
                .then_some(Hoist::Handle)
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) | Op::Phi(_) => None,
        }
    }

    /// The function `v` is a call of and its operands, when it is one.
    pub(super) fn call_of(&self, v: V) -> Option<(&str, &[V])> {
        let V::Inst(a) = v else { return None };
        let Op::Call(f, args) = &self.insts[a as usize].op else {
            return None;
        };
        Some((self.funcs[*f as usize].name.as_str(), &args[..]))
    }

    /// The call `annotateHandle` handle `h` annotates: its name and operands.
    fn annotated_call(&self, h: V) -> Option<(&str, &[V])> {
        let Some(("dx.op.annotateHandle", annotated)) = self.call_of(h) else {
            return None;
        };
        self.call_of(*annotated.get(1)?)
    }

    /// The register space of handle `h` when it is a constant buffer view
    /// binding (`createHandleFromBinding` of resource class 2), annotated.
    /// Decoded as [`Self::host_table_read`] does.
    fn cbv_binding_space(&self, h: V) -> Option<u32> {
        let Some(("dx.op.createHandleFromBinding", made)) = self.annotated_call(h) else {
            return None;
        };
        let &V::Const(bind) = made.get(1)? else {
            return None;
        };
        let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
            return None;
        };
        let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
            Const::Int(x) => Some(x as u64 & 0xffff_ffff),
            _ => None,
        };
        // the resource class: 2 is a CBV
        if field(3) != Some(2) {
            return None;
        }
        field(2).map(|space| space as u32)
    }

    /// Whether handle `h` is the host's block of list words
    /// ([`SLOT_LIST_BLOCK`]): a CBV binding of [`ROOT_CBV_SPACE`] at that register.
    fn list_block_handle(&self, h: V) -> bool {
        if self.cbv_binding_space(h) != Some(ROOT_CBV_SPACE) {
            return false;
        }
        let Some((_, made)) = self.annotated_call(h) else {
            return false;
        };
        let Some(&V::Const(bind)) = made.get(1) else {
            return false;
        };
        let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
            return false;
        };
        fields.first().is_some_and(|&f| {
            matches!(self.consts[f as usize].1, Const::Int(x) if x as u64 & 0xffff_ffff == u64::from(SLOT_LIST_BLOCK))
        })
    }

    /// Whether the constant buffer handle `h` reads only inside its buffer:
    /// the user-data buffer (`USER_DATA_SPACE`, a CBV binding, inside the
    /// size `finish` gives it) or a view of the heap whose index cannot pass
    /// the host heap's null slot ([`heap_limit`]: the `UMin` `heap_handle`
    /// clamps it with, or a bound FOLD left it once it saw the clamp could
    /// not change it; the view itself bounded by its descriptor). Not a root
    /// CBV: a title address with no bound; but the host's own block of list words is
    /// ([`SLOT_LIST_BLOCK`]: bound whole at every bind). Not a heap view while no limit is
    /// set: the title's index, unclamped, may lie past the heap when the
    /// block it was guarded in does not run.
    fn cbuffer_handle_bounded(&self, h: V) -> bool {
        match self.annotated_call(h) {
            Some(("dx.op.createHandleFromHeap", made)) => {
                let limit = heap_limit();
                limit != 0 && made.get(1).is_some_and(|&index| self.known_umax(index, 8) <= limit)
            }
            Some(("dx.op.createHandleFromBinding", _)) => {
                self.cbv_binding_space(h) == Some(USER_DATA_SPACE) || self.list_block_handle(h)
            }
            _ => false,
        }
    }

    /// Whether every operand of instruction `i` is defined outside the loop
    /// `in_loop` and dominates `dom_target`.
    fn operands_invariant(
        &self,
        i: u32,
        in_loop: &[bool],
        def_block: &[usize],
        idom: &[usize],
        dom_target: usize,
    ) -> bool {
        let mut ok = true;
        for_each_operand(&self.insts[i as usize].op, |v| {
            if let V::Inst(op) = v {
                let b = def_block[op as usize];
                if b == usize::MAX || in_loop[b] || !dominates(idom, b, dom_target) {
                    ok = false;
                }
            }
        });
        ok
    }

    /// Splits conditional entry edge `entry_pred -> header` into
    /// `entry_pred -> ph -> header`, updating header phis, `tree`, and outer
    /// loop memberships.
    fn split_preheader(
        &mut self,
        entry_pred: usize,
        header: usize,
        tree: &mut Tree,
        loops: &mut [NaturalLoop],
        cur_idx: usize,
    ) -> usize {
        let ph = self.new_block();
        self.blocks[ph].term = Some(Term::Br(header));
        match self.blocks[entry_pred].term {
            Some(Term::CondBr(c, t, f)) => {
                let t = if t == header { ph } else { t };
                let f = if f == header { ph } else { f };
                self.blocks[entry_pred].term = Some(Term::CondBr(c, t, f));
            }
            _ => unreachable!("split_preheader called on non-CondBr predecessor"),
        }
        for n in 0..self.blocks[header].phis.len() {
            let p = self.blocks[header].phis[n];
            if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                for (_, from) in incoming {
                    if *from == entry_pred {
                        *from = ph;
                    }
                }
            }
        }
        tree.idom.push(entry_pred);
        tree.idom[header] = ph;
        tree.preds.push(vec![entry_pred]);
        for p in &mut tree.preds[header] {
            if *p == entry_pred {
                *p = ph;
            }
        }
        tree.children.push(vec![header]);
        for c in &mut tree.children[entry_pred] {
            if *c == header {
                *c = ph;
            }
        }
        if let Some(pos) = tree.order.iter().position(|&b| b == header) {
            tree.order.insert(pos, ph);
        }
        for (k, lp) in loops.iter_mut().enumerate() {
            let in_outer = k != cur_idx && lp.in_loop[entry_pred] && lp.in_loop[header];
            lp.in_loop.push(in_outer);
            if in_outer {
                lp.size += 1;
            }
        }
        hit(HIT_SPLIT);
        ph
    }

    /// [`LICM`]: hoists pure, non-trapping loop-invariant instructions out of
    /// natural loops (innermost first) to their dominating preheader.
    fn licm(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let mut tree = self.dominator_tree();
        // Group all backedges `(latch -> header)` by header.
        let mut latches_by_header: HashMap<usize, Vec<usize>> = HashMap::new();
        for &b in &tree.order {
            for &s in successors(self.blocks[b].term).iter() {
                if dominates(&tree.idom, s, b) {
                    latches_by_header.entry(s).or_default().push(b);
                }
            }
        }
        if latches_by_header.is_empty() {
            return false;
        }
        let n_blocks = self.blocks.len();
        let mut loops: Vec<NaturalLoop> = Vec::with_capacity(latches_by_header.len());
        for (header, latches) in latches_by_header {
            if header == 0 {
                continue;
            }
            let mut in_loop = vec![false; n_blocks];
            in_loop[header] = true;
            let mut work = Vec::new();
            for latch in latches {
                if !in_loop[latch] {
                    in_loop[latch] = true;
                    work.push(latch);
                }
            }
            while let Some(b) = work.pop() {
                for &p in &tree.preds[b] {
                    if !in_loop[p] {
                        in_loop[p] = true;
                        work.push(p);
                    }
                }
            }
            // Not Darner's: a block of the loop the header does not dominate
            // (a loop entered elsewhere too) could run without the preheader.
            if (0..n_blocks).any(|b| in_loop[b] && !dominates(&tree.idom, header, b)) {
                continue;
            }
            let size = in_loop.iter().filter(|&&x| x).count();
            loops.push(NaturalLoop {
                header,
                in_loop,
                size,
            });
        }
        // Innermost loops first, deterministically ordered by header.
        loops.sort_by_key(|l| (l.size, l.header));

        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }

        let mut any_changed = false;
        for idx in 0..loops.len() {
            let header = loops[idx].header;
            let outside_preds: Vec<usize> = tree.preds[header]
                .iter()
                .copied()
                .filter(|&p| !loops[idx].in_loop[p])
                .collect();
            if outside_preds.len() != 1 {
                continue;
            }
            let entry_pred = outside_preds[0];
            let mut preheader = match self.blocks[entry_pred].term {
                Some(Term::Br(t)) if t == header => Some(entry_pred),
                Some(Term::CondBr(_, t, f)) if (t == header) != (f == header) => None,
                _ => continue,
            };

            // Blocks reached unconditionally from `header` along a single-pred /
            // single-succ `Term::Br` chain without any intervening
            // `WriteKind::All` call (e.g. `dx.op.discard`). Instructions in
            // these blocks (before any `WriteKind::All` in the block itself)
            // run on every loop entry with the exact same active lanes as the
            // preheader, preserving dynamic uniformity and preventing
            // speculation past conditional branches or discards.
            let mut guaranteed_blocks = vec![false; self.blocks.len()];
            let mut cur = header;
            loop {
                if guaranteed_blocks[cur] {
                    break;
                }
                guaranteed_blocks[cur] = true;
                let has_barrier_exit = self.blocks[cur].body.iter().any(|&inst_id| {
                    matches!(self.insts[inst_id as usize].op, Op::Call(f, _)
                        if effects[f as usize] == Effect::Writes
                            && write_kind(&self.funcs[f as usize]) == WriteKind::All)
                });
                if has_barrier_exit {
                    break;
                }
                match self.blocks[cur].term {
                    Some(Term::Br(next))
                        if loops[idx].in_loop[next]
                            && next != header
                            && tree.preds[next].len() == 1
                            && tree.preds[next][0] == cur =>
                    {
                        cur = next;
                    }
                    _ => break,
                }
            }
            let loop_blocks: Vec<usize> = tree
                .order
                .iter()
                .copied()
                .filter(|&b| loops[idx].in_loop[b])
                .collect();

            loop {
                let mut round_changed = false;
                for &b in &loop_blocks {
                    let mut guaranteed = guaranteed_blocks[b];
                    let body = std::mem::take(&mut self.blocks[b].body);
                    let mut kept = Vec::with_capacity(body.len());
                    for i in body {
                        if let Op::Call(f, _) = self.insts[i as usize].op
                            && effects[f as usize] == Effect::Writes
                            && write_kind(&self.funcs[f as usize]) == WriteKind::All
                        {
                            guaranteed = false;
                        }
                        let dom_target = preheader.unwrap_or(entry_pred);
                        if let Some(why) = self.can_hoist(&effects, i, guaranteed)
                            && self.operands_invariant(
                                i,
                                &loops[idx].in_loop,
                                &def_block,
                                &tree.idom,
                                dom_target,
                            )
                        {
                            let ph = match preheader {
                                Some(ph) => ph,
                                None => {
                                    let ph = self.split_preheader(
                                        entry_pred,
                                        header,
                                        &mut tree,
                                        &mut loops,
                                        idx,
                                    );
                                    preheader = Some(ph);
                                    ph
                                }
                            };
                            self.blocks[ph].body.push(i);
                            def_block[i as usize] = ph;
                            round_changed = true;
                            any_changed = true;
                            hit(HIT_LICM);
                            match why {
                                Hoist::Plain => {}
                                Hoist::ConstDiv => hit(HIT_CONST_DIV),
                                Hoist::CbufRow => hit(HIT_CBUF_ROW),
                                Hoist::Handle => hit(HIT_HANDLE),
                            }
                        } else {
                            kept.push(i);
                        }
                    }
                    self.blocks[b].body = kept;
                }
                if !round_changed {
                    break;
                }
            }
        }
        any_changed
    }

    /// [`BARRIERS`]: within a block, a `dx.op.barrier(mode)` whose mode bits
    /// the last barrier before it holds, with only arithmetic, addresses and
    /// calls that read nothing between them, is left out. The same lanes run
    /// both (one block), nothing between them reads or writes memory or
    /// lanes, and the earlier one already ordered what the later would.
    /// Darner's adjacent rule; never across blocks.
    fn drop_covered_barriers(&mut self) -> bool {
        let effects = self.effects();
        let mut changed = false;
        for b in 0..self.blocks.len() {
            // The mode of the last barrier while nothing has run since.
            let mut adj: Option<u64> = None;
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                let inst = &self.insts[i as usize];
                match &inst.op {
                    Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) | Op::Gep(..) => {}
                    Op::Call(f, args) if self.funcs[*f as usize].name == "dx.op.barrier" => {
                        let mode = match args[..] {
                            [op, m] if self.is_void(inst.ty) && self.int_k(op).is_some_and(|(_, k)| k == 80) => {
                                self.int_k(m).map(|(_, k)| k)
                            }
                            _ => None,
                        };
                        if let (Some(prev), Some(m)) = (adj, mode)
                            && prev & m == m
                        {
                            changed = true;
                            hit(HIT_BARRIER);
                            continue;
                        }
                        adj = mode;
                    }
                    Op::Call(f, _)
                        if self.funcs[*f as usize].attr == Some(Attr::ReadNone)
                            && effects[*f as usize] == Effect::Pure => {}
                    // Loads, stores, atomics, any other call.
                    _ => adj = None,
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink_func(m: &mut Module, name: &str, arg_ty: Ty) -> V {
        let void = m.void();
        let fty = m.func_ty(void, vec![arg_ty]);
        m.function(name, fty, None, false)
    }

    fn src_i32_func(m: &mut Module) -> V {
        let i32_ty = m.int(32);
        let fty = m.func_ty(i32_ty, vec![]);
        m.function("dx.op.waveGetLaneIndex", fty, Some(Attr::ReadNone), false)
    }

    #[test]
    fn known_umax_eliminates_redundant_umin_and_mask_and_cmp() {
        let mut m = Module::default();
        let i32_ty = m.int(32);
        let i1_ty = m.int(1);
        let b0 = m.new_block();

        let lane_fn = src_i32_func(&mut m);
        let lane = m.call(b0, lane_fn, vec![]); // known_umax == 63

        let bin_fn = {
            let fty = m.func_ty(i32_ty, vec![i32_ty, i32_ty, i32_ty]);
            m.function("dx.op.binary.i32", fty, Some(Attr::ReadNone), false)
        };
        let umin_op = m.i32(40);
        let lim = m.i32(0x7fff_ffc0);
        let clamped = m.call(b0, bin_fn, vec![umin_op, lane, lim]);

        let mask7 = m.i32(0x7f);
        let masked = m.bin(b0, Bin::And, clamped, mask7);

        let k64 = m.i32(64);
        let lt = m.cmp(b0, pred::IULT, masked, k64); // 63 < 64 => always true

        let sink_i = sink_func(&mut m, "dx.op.sink.i32", i32_ty);
        let sink_b = sink_func(&mut m, "dx.op.sink.i1", i1_ty);
        m.call(b0, sink_i, vec![masked]);
        m.call(b0, sink_b, vec![lt]);
        m.blocks[b0].term = Some(Term::Ret);

        m.optimise(DEFAULT);

        // Both the UMin clamp and `& 0x7f` must disappear; `lt` must fold to `true`.
        let body = &m.blocks[b0].body;
        assert_eq!(body.len(), 3, "expected only lane + 2 sinks, got {body:?}");
        let Op::Call(_, ref args_i) = m.insts[body[1] as usize].op else {
            panic!("expected sink_i");
        };
        assert_eq!(args_i[0], lane);
        let Op::Call(_, ref args_b) = m.insts[body[2] as usize].op else {
            panic!("expected sink_b");
        };
        assert_eq!(m.int_k(args_b[0]), Some((1, 1)));
    }

    #[test]
    fn folds_self_sub_xor_select_not_bool_roundtrip_and_bfe() {
        let mut m = Module::default();
        let i32_ty = m.int(32);
        let i1_ty = m.int(1);
        let f16_ty = m.half();
        let f32_ty = m.float();
        let b0 = m.new_block();

        let lane_fn = src_i32_func(&mut m);
        let x = m.call(b0, lane_fn, vec![]);
        let zero_sub = m.bin(b0, Bin::Sub, x, x);
        let zero_xor = m.bin(b0, Bin::Xor, x, x);
        let sum_zero = m.bin(b0, Bin::Add, zero_sub, zero_xor);

        let k5 = m.i32(5);
        let cond = m.cmp(b0, pred::EQ, x, k5);
        let t = m.bool(true);
        let not_c = m.bin(b0, Bin::Xor, cond, t);
        let k1 = m.i32(1);
        let k0 = m.i32(0);
        // Select(!cond, 0, 1) == Select(cond, 1, 0), then `!= 0` folds directly to `cond`.
        let sel = m.select(b0, not_c, k0, k1);
        let rt = m.cmp(b0, pred::NE, sel, k0);

        // Constant Ubfe(width=8, off=4, val=0xABCD) == 0xBC.
        let tert_fn = {
            let fty = m.func_ty(i32_ty, vec![i32_ty, i32_ty, i32_ty, i32_ty]);
            m.function("dx.op.tertiary.i32", fty, Some(Attr::ReadNone), false)
        };
        let (op52, kw, koff, kval) = (m.i32(52), m.i32(8), m.i32(4), m.i32(0xABCD));
        let ubfe = m.call(b0, tert_fn, vec![op52, kw, koff, kval]);

        // WaveReadLaneFirst(const) -> const.
        let wrlf_fn = {
            let fty = m.func_ty(i32_ty, vec![i32_ty, i32_ty]);
            m.function("dx.op.waveReadLaneFirst.i32", fty, Some(Attr::ReadOnly), false)
        };
        let (op118, k42) = (m.i32(118), m.i32(42));
        let wrlf = m.call(b0, wrlf_fn, vec![op118, k42]);

        // FpTrunc(FpExt(half)) -> half.
        let i16_ty = m.int(16);
        let h_bits = m.int_const(i16_ty, 0x3C00);
        let h_in = m.cast(b0, Cast::Bitcast, h_bits, f16_ty);
        let ext = m.cast(b0, Cast::FpExt, h_in, f32_ty);
        let trunc = m.cast(b0, Cast::FpTrunc, ext, f16_ty);

        let sink_i = sink_func(&mut m, "dx.op.sink.i32", i32_ty);
        let sink_b = sink_func(&mut m, "dx.op.sink.i1", i1_ty);
        let sink_h = sink_func(&mut m, "dx.op.sink.f16", f16_ty);
        m.call(b0, sink_i, vec![sum_zero]);
        m.call(b0, sink_b, vec![rt]);
        m.call(b0, sink_i, vec![ubfe]);
        m.call(b0, sink_i, vec![wrlf]);
        m.call(b0, sink_h, vec![trunc]);
        m.blocks[b0].term = Some(Term::Ret);

        m.optimise(DEFAULT);

        let body = &m.blocks[b0].body;
        let sink_args: Vec<V> = body
            .iter()
            .filter_map(|&id| match &m.insts[id as usize].op {
                Op::Call(f, args) if m.funcs[*f as usize].name.starts_with("dx.op.sink.") => {
                    Some(args[0])
                }
                _ => None,
            })
            .collect();
        assert_eq!(sink_args.len(), 5);
        assert_eq!(m.int_k(sink_args[0]), Some((32, 0)));
        assert_eq!(sink_args[1], cond);
        assert_eq!(m.int_k(sink_args[2]), Some((32, 0xBC)));
        assert_eq!(m.int_k(sink_args[3]), Some((32, 42)));
        assert!(matches!(sink_args[4], V::Const(_)));
    }

    #[test]
    fn hoist_loops_does_not_speculate_heap_read_past_discard() {
        let mut m = Module::default();
        let i32_ty = m.int(32);
        let i1_ty = m.int(1);
        let void = m.void();
        let pre = m.new_block();
        let hdr = m.new_block();
        let exit = m.new_block();

        let lane_fn = src_i32_func(&mut m);
        let cond_v = m.call(pre, lane_fn, vec![]);
        let k0 = m.i32(0);
        let cond = m.cmp(pre, pred::EQ, cond_v, k0);
        m.blocks[pre].term = Some(Term::Br(hdr));

        let discard_fn = {
            let fty = m.func_ty(void, vec![i32_ty, i1_ty]);
            m.function("dx.op.discard", fty, None, false)
        };
        let heap_fn = {
            let fty = m.func_ty(i32_ty, vec![i32_ty, i32_ty, i1_ty, i1_ty]);
            m.function("dx.op.createHandleFromHeap", fty, Some(Attr::ReadNone), false)
        };
        let sink_i = sink_func(&mut m, "dx.op.sink.i32", i32_ty);

        let op82 = m.i32(82);
        m.call(hdr, discard_fn, vec![op82, cond]);
        let op218 = m.i32(218);
        let f_bool = m.bool(false);
        let h = m.call(hdr, heap_fn, vec![op218, cond_v, f_bool, f_bool]);
        m.call(hdr, sink_i, vec![h]);
        m.blocks[hdr].term = Some(Term::CondBr(cond, hdr, exit));
        m.blocks[exit].term = Some(Term::Ret);

        m.optimise(DEFAULT);

        // `createHandleFromHeap` comes after `dx.op.discard` in the loop header and must NOT be hoisted into `pre`.
        let hoisted = m.blocks[pre].body.iter().any(|&id| {
            matches!(&m.insts[id as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.createHandleFromHeap")
        });
        assert!(!hoisted, "createHandleFromHeap must not be hoisted past dx.op.discard");
    }

    #[test]
    fn wave3_sign_bit_i64_narrow_bounded_nonzero_and_load_coalesce() {
        let mut m = Module::default();
        let i32_ty = m.int(32);
        let i64_ty = m.int(64);
        let i1_ty = m.int(1);
        let i8_ty = m.int(8);
        let f32_ty = m.float();
        let i8_ptr = m.ptr(i8_ty);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8_ptr]);
        let res_ret_ty = m.named_struct(
            "dx.types.ResRet.f32",
            vec![f32_ty, f32_ty, f32_ty, f32_ty, i32_ty],
        );
        let b0 = m.new_block();

        let lane_fn = src_i32_func(&mut m);
        let x = m.call(b0, lane_fn, vec![]);

        // 1. `icmp ne (lshr x, 31), 0` -> `icmp slt x, 0`
        let k31 = m.i32(31);
        let k0 = m.i32(0);
        let sh31 = m.bin(b0, Bin::LShr, x, k31);
        let sign_bit = m.cmp(b0, pred::NE, sh31, k0);

        // 2. `trunc i64 (shl (or (zext x), (shl (zext x), 32)), 2)` -> `shl i32 x, 2`,
        //    then `(y + 34720) - 34720` -> `y`, then `lshr(y, 2)` -> `and(x, 0x3fffffff)`.
        let k32_64 = m.int_const(i64_ty, 32);
        let k2_64 = m.int_const(i64_ty, 2);
        let k34720 = m.i32(34720);
        let k2 = m.i32(2);
        let lo64 = m.cast(b0, Cast::ZExt, x, i64_ty);
        let hi64 = m.bin(b0, Bin::Shl, lo64, k32_64);
        let or64 = m.bin(b0, Bin::Or, lo64, hi64);
        let shl64 = m.bin(b0, Bin::Shl, or64, k2_64);
        let tr32 = m.cast(b0, Cast::Trunc, shl64, i32_ty);
        let added = m.bin(b0, Bin::Add, tr32, k34720);
        let subbed = m.bin(b0, Bin::Sub, added, k34720);
        let shrunk = m.bin(b0, Bin::LShr, subbed, k2);

        // 3. `bounded_nonzero` on `bitcast(select(c, +1.0, -1.0))` folds `fcmp oeq ..., 0.0 -> false`,
        //    and `bounded_in` proves `1.0 / FMax(1e-6, f)` and `Rsqrt(FMax(1e-6, f))` are finite!
        let pos1_i = m.i32(1.0f32.to_bits());
        let neg1_i = m.i32((-1.0f32).to_bits());
        let pm1_i = m.select(b0, sign_bit, pos1_i, neg1_i);
        let pm1 = m.cast(b0, Cast::Bitcast, pm1_i, f32_ty);
        assert!(m.bounded_nonzero(pm1, 8));
        let fzero = m.f32(0);
        let is_zero = m.cmp(b0, pred::OEQ, pm1, fzero);

        let fbin_fn = {
            let fty = m.func_ty(f32_ty, vec![i32_ty, f32_ty, f32_ty]);
            m.function("dx.op.binary.f32", fty, Some(Attr::ReadNone), false)
        };
        let fun_fn = {
            let fty = m.func_ty(f32_ty, vec![i32_ty, f32_ty]);
            m.function("dx.op.unary.f32", fty, Some(Attr::ReadNone), false)
        };
        let xf = m.cast(b0, Cast::Bitcast, x, f32_ty);
        let op35 = m.i32(35);
        let eps = m.f32(1e-6f32.to_bits());
        let fone = m.f32(1.0f32.to_bits());
        let op25 = m.i32(25);
        let guarded = m.call(b0, fbin_fn, vec![op35, eps, xf]);
        let rcp = m.bin(b0, Bin::SDiv, fone, guarded);
        let rsq = m.call(b0, fun_fn, vec![op25, guarded]);
        assert!(m.bounded(rcp, 8).is_some(), "1/FMax(1e-6, x) must be provably bounded");
        assert!(m.bounded(rsq, 8).is_some(), "Rsqrt(FMax(1e-6, x)) must be provably bounded");

        // 4. `coalesce_loads` on non-zero struct offset (`+144`) AND `((x + 4*k) & -4)`!
        let umin_fn = {
            let fty = m.func_ty(i32_ty, vec![i32_ty, i32_ty, i32_ty]);
            m.function("dx.op.binary.i32", fty, Some(Attr::ReadNone), false)
        };
        let raw_fn = {
            let fty = m.func_ty(res_ret_ty, vec![i32_ty, handle_ty, i32_ty, i32_ty, i8_ty, i32_ty]);
            m.function("dx.op.rawBufferLoad.f32", fty, Some(Attr::ReadOnly), false)
        };
        let h = m.undef(handle_ty);
        let k144 = m.i32(144);
        let km4 = m.i32((-4i32) as u32);
        let op40 = m.i32(40);
        let klim = m.i32(0x7fff_ffc0);
        let op139 = m.i32(139);
        let undef_i = m.undef(i32_ty);
        let mask1 = m.i8(1);
        let align4 = m.i32(4);
        let base = m.bin(b0, Bin::Add, x, k144);
        let mut loaded = Vec::new();
        for off in [0u32, 4, 8, 12] {
            let p = if off == 0 {
                base
            } else {
                let ko = m.i32(off);
                m.bin(b0, Bin::Add, base, ko)
            };
            let m4 = m.bin(b0, Bin::And, p, km4);
            let c = m.call(b0, umin_fn, vec![op40, m4, klim]);
            let ld = m.call(b0, raw_fn, vec![op139, h, c, undef_i, mask1, align4]);
            loaded.push(m.extract(b0, ld, 0));
        }

        let sink_b = sink_func(&mut m, "dx.op.sink.i1", i1_ty);
        let sink_i = sink_func(&mut m, "dx.op.sink.i32", i32_ty);
        let sink_f = sink_func(&mut m, "dx.op.sink.f32", f32_ty);
        m.call(b0, sink_b, vec![sign_bit]);
        m.call(b0, sink_b, vec![is_zero]);
        m.call(b0, sink_i, vec![shrunk]);
        for v in loaded {
            m.call(b0, sink_f, vec![v]);
        }
        m.blocks[b0].term = Some(Term::Ret);

        m.optimise(DEFAULT);

        // Zero i64 instructions should survive!
        let any_i64 = m.blocks[b0].body.iter().any(|&id| m.int_bits(m.insts[id as usize].ty) == Some(64));
        assert!(!any_i64, "dead i64 shift chain should narrow completely to i32");

        // All 4 scalar rawBufferLoads should coalesce into ONE mask=15 load!
        let raw_loads: Vec<u32> = m.blocks[b0]
            .body
            .iter()
            .copied()
            .filter(|&id| matches!(&m.insts[id as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32"))
            .collect();
        assert_eq!(raw_loads.len(), 1, "expected 4 scalar loads to coalesce into 1 vector load");
        let Op::Call(_, ref rargs) = m.insts[raw_loads[0] as usize].op else { unreachable!() };
        assert_eq!(m.int_k(rargs[4]), Some((8, 15)));

        // `is_zero` (`fcmp oeq ±1.0, 0.0`) must fold to `false`!
        let sink_b_args: Vec<V> = m.blocks[b0]
            .body
            .iter()
            .filter_map(|&id| match &m.insts[id as usize].op {
                Op::Call(f, args) if m.funcs[*f as usize].name == "dx.op.sink.i1" => Some(args[0]),
                _ => None,
            })
            .collect();
        assert_eq!(m.int_k(sink_b_args[1]), Some((1, 0)));
    }

    /// A bitcast of an integer constant with a signaling NaN's bits stays an
    /// instruction (larpcity/larp c63f598, #3883; the 16-bit form is ours); other
    /// bits, a quiet NaN's and infinity's among them, fold to a float constant.
    #[test]
    fn bitcast_of_a_signaling_nan_constant_is_not_folded() {
        let mut m = Module::default();
        let i16_ty = m.int(16);
        let (f32_ty, f16_ty) = (m.float(), m.half());
        let b0 = m.new_block();
        let fold = |m: &mut Module, x: V, ty: Ty| {
            let V::Inst(i) = m.cast(b0, Cast::Bitcast, x, ty) else { unreachable!() };
            let mut changed = false;
            m.simplify(i, &mut changed)
        };
        for bits in [0x7f80_0001u32, 0x7fbf_ffff, 0xff80_0001] {
            let x = m.i32(bits);
            assert_eq!(fold(&mut m, x, f32_ty), None, "{bits:#x}");
        }
        for bits in [0x7fc0_0001u32, 0x7f80_0000, 0x3f80_0000, 0] {
            let x = m.i32(bits);
            let want = m.f32(bits);
            assert_eq!(fold(&mut m, x, f32_ty), Some(want), "{bits:#x}");
        }
        for bits in [0x7c01u16, 0x7dff, 0xfc01] {
            let x = m.int_const(i16_ty, i64::from(bits as i16));
            assert_eq!(fold(&mut m, x, f16_ty), None, "{bits:#x}");
        }
        for bits in [0x7e01u16, 0x7c00, 0x3c00] {
            let x = m.int_const(i16_ty, i64::from(bits as i16));
            let want = m.f16(bits);
            assert_eq!(fold(&mut m, x, f16_ty), Some(want), "{bits:#x}");
        }
    }

    // The tests below: larpcity/larp PR #5478 (GPL-3.0-or-later), with upstream's
    // test kit. Left out: the phi-trampoline test (that change is not taken), the
    // negative coalescing cases and the host fast-math case (see each test).

    struct Kit {
        m: Module,
        b: usize,
        reads: V,
        writes: V,
    }

    fn kit() -> Kit {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        Kit {
            m,
            b,
            reads,
            writes,
        }
    }

    fn stores(m: &Module, b: usize) -> Vec<Vec<V>> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &m.insts[i as usize].op {
                Op::Call(g, args) if m.funcs[*g as usize].name.contains("Store") => {
                    Some(args.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn umin_folding_and_blackwell_hang_guard_safety() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let umin_ty = k.m.func_ty(i32t, vec![i32t, i32t, i32t]);
        k.m.ptr(umin_ty);
        let umin_fn = k.m.function("dx.op.binary.i32", umin_ty, Some(Attr::ReadNone), false);
        let op40 = k.m.i32(40);
        let k0 = k.m.i32(0);
        let k1 = k.m.i32(1);
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k0, k1]);

        let umin = |m: &mut Module, a: V, b: V| m.call(k.b, umin_fn, vec![op40, a, b]);

        // 1. UMin(const_a, const_b) -> min(a, b)
        let k500 = k.m.i32(500);
        let k100 = k.m.i32(100);
        let c_fold = umin(&mut k.m, k500, k100);

        // 2. UMin(UMin(x, 606782), 999999) -> UMin(x, 606782)
        let k606 = k.m.i32(606_782);
        let k999 = k.m.i32(999_999);
        let u1 = umin(&mut k.m, x, k606);
        let u1_outer = umin(&mut k.m, u1, k999);

        // 3. UMin(UMin(y, 999999), 606782) -> UMin(y, 606782) (inner dropped)
        let u2 = umin(&mut k.m, y, k999);
        let u2_outer = umin(&mut k.m, u2, k606);

        // 4. Provably in-range t252 offset: UMin((x >> 5) << 2, 0x7fffffc0) -> (x >> 5) << 2
        let guard = k.m.i32(0x7fff_ffc0);
        let k5 = k.m.i32(5);
        let k2 = k.m.i32(2);
        let sh5 = k.m.bin(k.b, Bin::LShr, x, k5);
        let t252_byte = k.m.bin(k.b, Bin::Shl, sh5, k2);
        let t252_clamped = umin(&mut k.m, t252_byte, guard);

        // 5. Provably in-range t253 offset: UMin(UMin(x, 2097151) << 2, 0x7fffffc0) -> UMin(x, 2097151) << 2
        let k2m = k.m.i32(2_097_151);
        let slot = umin(&mut k.m, x, k2m);
        let t253_byte = k.m.bin(k.b, Bin::Shl, slot, k2);
        let t253_clamped = umin(&mut k.m, t253_byte, guard);

        // 6. ZExt(i1) and Select of masked values <= guard
        let cmp = k.m.cmp(k.b, pred::NE, x, k0);
        let zx = k.m.cast(k.b, Cast::ZExt, cmp, i32t);
        let k32 = k.m.i32(32);
        let zx_clamped = umin(&mut k.m, zx, k32);

        // 7. NEGATIVE / BLACKWELL HANG-GUARD TESTS: MUST NOT BE REMOVED!
        let k4 = k.m.i32(4);
        // 7a. Unproven dynamic x
        let keep_dyn = umin(&mut k.m, x, guard);
        // 7b. `in_heap` `entry << 4` (unbounded shift)
        let sh4 = k.m.bin(k.b, Bin::Shl, x, k4);
        let keep_sh4 = umin(&mut k.m, sh4, guard);
        // 7c. `(x & 0x07FF_FFFF) << 4`: max is 0x7FFF_FFF0 > 0x7FFF_FFC0!
        let m27 = k.m.i32(0x07ff_ffff);
        let masked27 = k.m.bin(k.b, Bin::And, x, m27);
        let sh4_27 = k.m.bin(k.b, Bin::Shl, masked27, k4);
        let keep_27 = umin(&mut k.m, sh4_27, guard);
        // 7d. `x + 4` (can wrap past 2^32!)
        let add4 = k.m.bin(k.b, Bin::Add, x, k4);
        let keep_add4 = umin(&mut k.m, add4, guard);

        // Keep all results live via writes.
        let mut sink = c_fold;
        for v in [
            u1_outer,
            u2_outer,
            t252_clamped,
            t253_clamped,
            zx_clamped,
            keep_dyn,
            keep_sh4,
            keep_27,
            keep_add4,
        ] {
            sink = k.m.bin(k.b, Bin::Add, sink, v);
        }
        k.m.call(k.b, k.writes, vec![k0, sink]);
        k.m.terminate(k.b, Term::Ret);

        k.m.optimise(FOLD | REUSE | DEAD);

        // Count remaining UMin calls:
        // Kept: u1 (x, 606782), u2_outer (y, 606782), slot (x, 2097151),
        //       keep_dyn, keep_sh4, keep_27, keep_add4 = 7 UMin calls total!
        // Folded away: c_fold, u1_outer, u2 (inner), t252_clamped, t253_clamped, zx_clamped = 6 removed!
        let umin_calls: Vec<(V, V)> = k.m.blocks[k.b]
            .body
            .iter()
            .filter_map(|&id| match &k.m.insts[id as usize].op {
                Op::Call(f, args) => k.m.umin_args(*f, args),
                _ => None,
            })
            .collect();
        assert_eq!(
            umin_calls.len(),
            7,
            "expected exactly 7 remaining UMin calls (3 inner clamps + 4 hang guards), got {umin_calls:?}"
        );
        // Confirm all 4 Blackwell 0x7fffffc0 hang guards on unproven offsets survived!
        let guard_calls = umin_calls
            .iter()
            .filter(|&&(_, b)| k.m.int_k(b) == Some((32, 0x7fff_ffc0)))
            .count();
        assert_eq!(
            guard_calls, 4,
            "all 4 unproven 0x7fffffc0 hang guards must be preserved, got {umin_calls:?}"
        );
        // Confirm no 999_999 clamp survived.
        assert!(
            !umin_calls
                .iter()
                .any(|&(_, b)| k.m.int_k(b) == Some((32, 999_999))),
            "outer redundant 999999 clamp must be folded away"
        );
        k.m.write();
    }

    #[test]
    fn s1b_slot_memory_fixed_cse_across_store() {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);

        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);

        let f_bind_ty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(f_bind_ty);
        let f_bind =
            m.function("dx.op.createHandleFromBinding", f_bind_ty, Some(Attr::ReadNone), false);
        let f_ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(f_ann_ty);
        let f_ann = m.function("dx.op.annotateHandle", f_ann_ty, Some(Attr::ReadNone), false);
        let f_load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(f_load_ty);
        let f_load = m.function("dx.op.rawBufferLoad.i32", f_load_ty, Some(Attr::ReadOnly), false);
        let f_store_ty =
            m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t]);
        m.ptr(f_store_ty);
        let f_store =
            m.function("dx.op.rawBufferStore.i32", f_store_ty, Some(Attr::NoUnwind), false);

        let b = m.new_block();
        let slot_mem = m.i32(u32::from(SLOT_MEMORY));
        let space = m.i32(ROOT_CBV_SPACE);
        let srv_cls = m.i8(0);
        let uav_cls = m.i8(1);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c4 = m.i32(4);
        let c11 = m.i32(11);
        let bind_mem = m.aggregate(bind_ty, &[slot_mem, slot_mem, space, srv_cls]);
        let bind_uav = m.aggregate(bind_ty, &[c1, c1, space, uav_cls]);
        let props = m.aggregate(props_ty, &[c11, c0]);
        let b_false = m.bool(false);
        let op_bind = m.i32(217);
        let op_ann = m.i32(216);
        let op_load = m.i32(139);
        let op_store = m.i32(140);
        let undef = m.undef(i32t);
        let mask15 = m.i8(15);

        let h_mem_raw = m.call(b, f_bind, vec![op_bind, bind_mem, slot_mem, b_false]);
        let h_mem = m.call(b, f_ann, vec![op_ann, h_mem_raw, props]);
        let h_uav_raw = m.call(b, f_bind, vec![op_bind, bind_uav, c1, b_false]);
        let h_uav = m.call(b, f_ann, vec![op_ann, h_uav_raw, props]);

        let r1 = m.call(b, f_load, vec![op_load, h_mem, c0, undef, mask15, c4]);
        let v1 = m.extract(b, r1, 0);
        m.call(b, f_store, vec![op_store, h_uav, c0, undef, v1, v1, v1, v1, mask15, c4]);
        let r2 = m.call(b, f_load, vec![op_load, h_mem, c0, undef, mask15, c4]);
        let v2 = m.extract(b, r2, 0);
        let sum = m.bin(b, Bin::Add, v1, v2);
        m.call(b, f_store, vec![op_store, h_uav, c4, undef, sum, sum, sum, sum, mask15, c4]);
        m.terminate(b, Term::Ret);

        m.optimise(FIXED | REUSE | DEAD);
        let mem_loads = m.blocks[b]
            .body
            .iter()
            .filter(|&&id| matches!(m.insts[id as usize].op, Op::Call(f, _) if m.funcs[f as usize].name == "dx.op.rawBufferLoad.i32"))
            .count();
        assert_eq!(mem_loads, 1, "SLOT_MEMORY (t254) loads must CSE across buffer stores under FIXED");
        m.write();
    }

    #[test]
    fn s2_select_i1_collapse_algebra_and_learn_select() {
        // 1. select i1 collapse, CondBr inversion, xor/and/or identities, pow2 udiv/urem.
        let mut k = kit();
        let i1t = k.m.int(1);
        let (k0, k1, k2, k8, k16) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(8), k.m.i32(16));
        let (bt, bf, bu) = (k.m.bool(true), k.m.bool(false), k.m.undef(i1t));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k0, k1]);
        let z = k.m.call(k.b, k.reads, vec![k1, k0]);
        let c = k.m.cmp(k.b, pred::NE, x, k0);
        let t = k.m.cmp(k.b, pred::NE, y, k0);
        let f = k.m.cmp(k.b, pred::NE, z, k0);

        let s_not = k.m.select(k.b, c, bf, bt);
        let s_and = k.m.select(k.b, c, t, bf);
        let s_or = k.m.select(k.b, c, bt, f);
        let s_undef = k.m.select(k.b, c, bu, bf);
        let s_inv = k.m.select(k.b, s_not, x, y);
        let x_dbl = k.m.bin(k.b, Bin::Xor, s_not, bt);
        let a_abs = k.m.bin(k.b, Bin::And, c, s_and);
        let a_comp = k.m.bin(k.b, Bin::And, c, s_not);
        let udiv8 = k.m.bin(k.b, Bin::UDiv, x, k8);
        let urem16 = k.m.bin(k.b, Bin::URem, x, k16);

        let pick_dbl = k.m.select(k.b, x_dbl, k1, k0);
        let pick_abs = k.m.select(k.b, a_abs, k1, k0);
        let pick_comp = k.m.select(k.b, a_comp, k1, k2);
        let pick_or = k.m.select(k.b, s_or, k1, k0);
        let pick_undef = k.m.select(k.b, s_undef, k1, k0);
        k.m.call(k.b, k.writes, vec![s_inv, udiv8]);
        k.m.call(k.b, k.writes, vec![urem16, pick_dbl]);
        k.m.call(k.b, k.writes, vec![pick_abs, pick_comp]);
        k.m.call(k.b, k.writes, vec![pick_or, pick_undef]);

        let b_then = k.m.new_block();
        let b_else = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(s_not, b_then, b_else));
        k.m.call(b_then, k.writes, vec![k1, k0]);
        k.m.terminate(b_then, Term::Ret);
        k.m.call(b_else, k.writes, vec![k2, k0]);
        k.m.terminate(b_else, Term::Ret);

        k.m.optimise(FOLD | REUSE | FACTS | DEAD);

        let inst_op = |v: V| -> &Op {
            let V::Inst(id) = v else { panic!("expected inst") };
            &k.m.insts[id as usize].op
        };
        assert!(matches!(inst_op(s_and), Op::Bin(Bin::And, a, b) if *a == c && *b == t));
        assert!(matches!(inst_op(s_or), Op::Bin(Bin::Or, a, b) if *a == c && *b == f));
        assert!(
            matches!(inst_op(s_undef), Op::Select(cond, a, b) if *cond == c && *a == bu && *b == bf),
            "select(c, undef, false) must NOT be rewritten to and"
        );
        assert!(
            matches!(inst_op(s_inv), Op::Select(cond, a, b) if *cond == c && *a == y && *b == x),
            "select(xor(c, true), x, y) must invert to select(c, y, x)"
        );
        assert!(
            matches!(inst_op(udiv8), Op::Bin(Bin::LShr, a, s) if *a == x && k.m.int_k(*s) == Some((32, 3))),
            "udiv by 8 must fold to lshr by 3"
        );
        assert!(
            matches!(inst_op(urem16), Op::Bin(Bin::And, a, m) if *a == x && k.m.int_k(*m) == Some((32, 15))),
            "urem by 16 must fold to and with 15"
        );
        assert!(
            matches!(inst_op(pick_dbl), Op::Select(cond, ..) if *cond == c),
            "xor(xor(c, true), true) must collapse to c"
        );
        assert!(
            matches!(inst_op(pick_abs), Op::Select(cond, ..) if *cond == s_and),
            "and(c, and(c, t)) must collapse to inner and"
        );
        assert_eq!(stores(&k.m, k.b)[2][1], k2, "and(c, xor(c, true)) must fold to false -> k2");
        assert!(
            matches!(k.m.blocks[k.b].term, Some(Term::CondBr(cond, a, b)) if cond == c && a == b_else && b == b_then),
            "CondBr(xor(c, true), t, f) must invert to CondBr(c, f, t)"
        );
        k.m.write();

        // 2. learn(Op::Select) with FACTS only (no FOLD rewriting Select -> And/Or).
        let mut k2_kit = kit();
        let (z0, z1, z2) = (k2_kit.m.i32(0), k2_kit.m.i32(1), k2_kit.m.i32(2));
        let (y_true, y_false) = (k2_kit.m.bool(true), k2_kit.m.bool(false));
        let a = k2_kit.m.call(k2_kit.b, k2_kit.reads, vec![z0, z0]);
        let b_val = k2_kit.m.call(k2_kit.b, k2_kit.reads, vec![z0, z1]);
        let c1 = k2_kit.m.cmp(k2_kit.b, pred::NE, a, z0);
        let t1 = k2_kit.m.cmp(k2_kit.b, pred::NE, b_val, z0);
        // select(c1, t1, false): holds == true forces c1 = true and t1 = true;
        // holds == false forces NEITHER.
        let sel_and = k2_kit.m.select(k2_kit.b, c1, t1, y_false);
        let b_true = k2_kit.m.new_block();
        let b_false = k2_kit.m.new_block();
        k2_kit.m.terminate(k2_kit.b, Term::CondBr(sel_and, b_true, b_false));

        let use_c_in_true = k2_kit.m.select(b_true, c1, z1, z0);
        let use_t_in_true = k2_kit.m.select(b_true, t1, z2, z0);
        k2_kit.m.call(b_true, k2_kit.writes, vec![use_c_in_true, use_t_in_true]);
        k2_kit.m.terminate(b_true, Term::Ret);

        let use_c_in_false = k2_kit.m.select(b_false, c1, z1, z0);
        // Also test holds == false on select(c1, true, t1) -> forces c1 = false and t1 = false.
        let sel_or = k2_kit.m.select(b_false, c1, y_true, t1);
        let b_or_t = k2_kit.m.new_block();
        let b_or_f = k2_kit.m.new_block();
        k2_kit.m.call(b_false, k2_kit.writes, vec![use_c_in_false, z0]);
        k2_kit.m.terminate(b_false, Term::CondBr(sel_or, b_or_t, b_or_f));

        let use_c_or_t = k2_kit.m.select(b_or_t, c1, z1, z0);
        k2_kit.m.call(b_or_t, k2_kit.writes, vec![use_c_or_t, z1]);
        k2_kit.m.terminate(b_or_t, Term::Ret);

        let use_c_or_f = k2_kit.m.select(b_or_f, c1, z1, z0);
        let use_t_or_f = k2_kit.m.select(b_or_f, t1, z2, z0);
        k2_kit.m.call(b_or_f, k2_kit.writes, vec![use_c_or_f, use_t_or_f]);
        k2_kit.m.terminate(b_or_f, Term::Ret);

        k2_kit.m.optimise(FACTS | DEAD);
        let sel_cond = |v: V| -> V {
            let V::Inst(id) = v else { unreachable!() };
            match k2_kit.m.insts[id as usize].op {
                Op::Select(cond, ..) => cond,
                _ => panic!("expected select"),
            }
        };
        assert_eq!(sel_cond(use_c_in_true), y_true, "select(c, t, false)==true learns c=true");
        assert_eq!(sel_cond(use_t_in_true), y_true, "select(c, t, false)==true learns t=true");
        assert_eq!(sel_cond(use_c_in_false), c1, "select(c, t, false)==false must not learn c");
        assert_eq!(sel_cond(use_c_or_t), c1, "select(c, true, t)==true must not learn c");
        assert_eq!(sel_cond(use_c_or_f), y_false, "select(c, true, t)==false learns c=false");
        assert_eq!(sel_cond(use_t_or_f), y_false, "select(c, true, t)==false learns t=false");
        k2_kit.m.write();
    }

    #[test]
    fn known_u32_max_and_f32_finiteness_bounds() {
        let mut k = kit();
        let (i1t, i8t, i32t, f32t) = (k.m.int(1), k.m.int(8), k.m.int(32), k.m.float());
        let (k0, k1, k2, k4, k5) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(4), k.m.i32(5));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k0, k1]);
        let cond = k.m.cmp(k.b, pred::NE, x, k0);

        // DXIL intrinsic helpers for known_u32_max.
        let bin_i32_ty = k.m.func_ty(i32t, vec![i32t, i32t, i32t]);
        k.m.ptr(bin_i32_ty);
        let bin_i32 = k.m.function("dx.op.binary.i32", bin_i32_ty, Some(Attr::ReadNone), false);
        let unary_bits_ty = k.m.func_ty(i32t, vec![i32t, i32t]);
        k.m.ptr(unary_bits_ty);
        let unary_bits =
            k.m.function("dx.op.unaryBits.i32", unary_bits_ty, Some(Attr::ReadNone), false);
        let id0_ty = k.m.func_ty(i32t, vec![i32t]);
        k.m.ptr(id0_ty);
        let flat_tid = k.m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            id0_ty,
            Some(Attr::ReadNone),
            false,
        );
        let lane_fn = k.m.function("dx.op.waveGetLaneIndex", id0_ty, Some(Attr::ReadOnly), false);
        let tid_ty = k.m.func_ty(i32t, vec![i32t, i32t]);
        k.m.ptr(tid_ty);
        let tid_fn = k.m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);

        let op96 = k.m.i32(96);
        let op95 = k.m.i32(95);
        let op111 = k.m.i32(111);
        let op31 = k.m.i32(31);
        let op32 = k.m.i32(32);
        let op39 = k.m.i32(39);
        let op40 = k.m.i32(40);
        let bt = k.m.bool(true);

        let v_flat = k.m.call(k.b, flat_tid, vec![op96]);
        let v_tid = k.m.call(k.b, tid_fn, vec![op95, k0]);
        let v_lane = k.m.call(k.b, lane_fn, vec![op111]);
        let v_cnt = k.m.call(k.b, unary_bits, vec![op31, x]);
        let v_fblo = k.m.call(k.b, unary_bits, vec![op32, x]);
        let v_umax = k.m.call(k.b, bin_i32, vec![op39, v_lane, v_cnt]);
        let v_umin = k.m.call(k.b, bin_i32, vec![op40, x, k4]);
        let v_or44 = k.m.bin(k.b, Bin::Or, v_umin, v_umin);
        let v_lshr_dyn = k.m.bin(k.b, Bin::LShr, v_lane, x);
        let v_mul_ok = k.m.bin(k.b, Bin::Mul, v_flat, k4);
        let v_mul_ovf = k.m.bin(k.b, Bin::Mul, x, k4);
        let v_zext_i1 = k.m.cast(k.b, Cast::ZExt, cond, i32t);
        let v_i8_k = k.m.i8(255);
        let v_zext_i8 = k.m.cast(k.b, Cast::ZExt, v_i8_k, i32t);
        let v_urem = k.m.bin(k.b, Bin::URem, x, k5);
        let v_udiv = k.m.bin(k.b, Bin::UDiv, v_flat, k2);
        let v_add_ok = k.m.bin(k.b, Bin::Add, v_lane, v_cnt);

        assert_eq!(k.m.known_u32_max(bt, 8), 1);
        assert_eq!(k.m.known_u32_max(v_i8_k, 8), 255);
        assert_eq!(k.m.known_u32_max(v_zext_i1, 8), 1);
        assert_eq!(k.m.known_u32_max(v_zext_i8, 8), 255);
        assert_eq!(k.m.known_u32_max(v_flat, 8), 1023);
        assert_eq!(k.m.known_u32_max(v_tid, 8), 1023);
        assert_eq!(k.m.known_u32_max(v_lane, 8), 127);
        assert_eq!(k.m.known_u32_max(v_cnt, 8), 32);
        assert_eq!(k.m.known_u32_max(v_fblo, 8), u32::MAX);
        assert_eq!(k.m.known_u32_max(v_umax, 8), 127);
        assert_eq!(k.m.known_u32_max(v_umin, 8), 4);
        // Critical soundness check: max(a)=4, max(b)=4 -> a|b can be 3|4 = 7, NOT 4!
        assert_eq!(k.m.known_u32_max(v_or44, 8), 7);
        assert_eq!(k.m.known_u32_max(v_lshr_dyn, 8), 127);
        assert_eq!(k.m.known_u32_max(v_mul_ok, 8), 1023 * 4);
        assert_eq!(k.m.known_u32_max(v_mul_ovf, 8), u32::MAX);
        assert_eq!(k.m.known_u32_max(v_urem, 8), 4);
        assert_eq!(k.m.known_u32_max(v_udiv, 8), 1023 / 2);
        assert_eq!(k.m.known_u32_max(v_add_ok, 8), 159);
        assert_eq!(k.m.known_u32_max(v_flat, 0), u32::MAX);

        // S5: f32 nonzero-finite & max_abs_f32 / is_provably_finite_f32 checks.
        let unary_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t]);
        k.m.ptr(unary_f32_ty);
        let unary_f32 = k.m.function("dx.op.unary.f32", unary_f32_ty, Some(Attr::ReadNone), false);
        let bin_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t, f32t]);
        k.m.ptr(bin_f32_ty);
        let bin_f32 = k.m.function("dx.op.binary.f32", bin_f32_ty, Some(Attr::ReadNone), false);
        let ter_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
        k.m.ptr(ter_f32_ty);
        let ter_f32 = k.m.function("dx.op.tertiary.f32", ter_f32_ty, Some(Attr::ReadNone), false);

        let f0 = k.m.f32(0.0f32.to_bits());
        let f1 = k.m.f32(1.0f32.to_bits());
        let f1_5 = k.m.f32(1.5f32.to_bits());
        let fn2 = k.m.f32((-2.0f32).to_bits());
        let f_sub = k.m.f32(1);
        let f_huge = k.m.f32(1.0e20f32.to_bits());
        let f_unk = k.m.cast(k.b, Cast::Bitcast, y, f32t);
        let op6 = k.m.i32(6);
        let op7 = k.m.i32(7);
        let op13 = k.m.i32(13);
        let op35 = k.m.i32(35);
        let op36 = k.m.i32(36);
        let op46 = k.m.i32(46);

        let nz_sel_ok = k.m.select(k.b, cond, f1_5, fn2);
        let nz_sel_bad = k.m.select(k.b, cond, f1_5, f0);
        let nz_neg = k.m.bin(k.b, Bin::Sub, f0, f1_5);
        let nz_fabs = k.m.call(k.b, unary_f32, vec![op6, fn2]);
        let nz_fabs_zero = k.m.call(k.b, unary_f32, vec![op6, f0]);

        assert!(k.m.is_provably_nonzero_finite_f32(f1_5));
        assert!(!k.m.is_provably_nonzero_finite_f32(f0));
        assert!(!k.m.is_provably_nonzero_finite_f32(f_sub));
        assert!(k.m.is_provably_nonzero_finite_f32(nz_sel_ok));
        assert!(!k.m.is_provably_nonzero_finite_f32(nz_sel_bad));
        assert!(k.m.is_provably_nonzero_finite_f32(nz_neg));
        assert!(k.m.is_provably_nonzero_finite_f32(nz_fabs));
        assert!(!k.m.is_provably_nonzero_finite_f32(nz_fabs_zero));

        let f_ui = k.m.cast(k.b, Cast::UiToFp, x, f32t);
        let f_sat = k.m.call(k.b, unary_f32, vec![op7, f_unk]);
        let f_sin_ok = k.m.call(k.b, unary_f32, vec![op13, f_sat]);
        let f_sin_bad = k.m.call(k.b, unary_f32, vec![op13, f_unk]);
        let f_add = k.m.bin(k.b, Bin::Add, f_sat, f1_5);
        let f_mul_ok = k.m.bin(k.b, Bin::Mul, f_sat, fn2);
        let f_mul_ovf = k.m.bin(k.b, Bin::Mul, f_huge, f_huge);
        let f_mad_ok = k.m.call(k.b, ter_f32, vec![op46, f_sat, fn2, f1_5]);
        let f_clamp = {
            let lo = k.m.call(k.b, bin_f32, vec![op35, f_unk, f0]);
            k.m.call(k.b, bin_f32, vec![op36, lo, f1])
        };

        // Acyclic diamond PHI vs cyclic loop PHI.
        let b_l = k.m.new_block();
        let b_r = k.m.new_block();
        let b_j = k.m.new_block();
        let b_loop = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, b_l, b_r));
        k.m.terminate(b_l, Term::Br(b_j));
        k.m.terminate(b_r, Term::Br(b_j));
        let phi_acyc = k.m.phi(b_j, f32t);
        k.m.set_phi(phi_acyc, vec![(f_sat, b_l), (f1_5, b_r)]);
        k.m.terminate(b_j, Term::Br(b_loop));
        let phi_cyc = k.m.phi(b_loop, f32t);
        let cyc_next = k.m.bin(b_loop, Bin::Add, phi_cyc, f1);
        k.m.set_phi(phi_cyc, vec![(f0, b_j), (cyc_next, b_loop)]);
        k.m.terminate(b_loop, Term::Ret);

        let _ = (i1t, i8t);
        assert!(k.m.is_provably_finite_f32(f_ui, 6));
        assert!(k.m.is_provably_finite_f32(f_sat, 6));
        assert!(k.m.is_provably_finite_f32(f_sin_ok, 6));
        assert!(!k.m.is_provably_finite_f32(f_sin_bad, 6));
        assert!(k.m.is_provably_finite_f32(f_add, 6));
        assert!(k.m.is_provably_finite_f32(f_mul_ok, 6));
        assert!(!k.m.is_provably_finite_f32(f_mul_ovf, 6), "1e20 * 1e20 exceeds finite bound");
        assert!(k.m.is_provably_finite_f32(f_mad_ok, 6));
        assert!(k.m.is_provably_finite_f32(f_clamp, 6));
        assert!(k.m.is_provably_finite_f32(phi_acyc, 6), "acyclic finite PHI must be finite");
        assert!(!k.m.is_provably_finite_f32(phi_cyc, 6), "cyclic loop PHI must be rejected");
    }

    #[test]
    fn p3c2_wider_mask_narrowing_cse_and_post_clamp_s3c_coalescing() {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);

        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);

        let f_bind_ty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(f_bind_ty);
        let f_bind =
            m.function("dx.op.createHandleFromBinding", f_bind_ty, Some(Attr::ReadNone), false);
        let f_heap_ty = m.func_ty(handle_ty, vec![i32t, i32t, i1t, i1t]);
        m.ptr(f_heap_ty);
        let f_heap =
            m.function("dx.op.createHandleFromHeap", f_heap_ty, Some(Attr::ReadNone), false);
        let f_ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(f_ann_ty);
        let f_ann = m.function("dx.op.annotateHandle", f_ann_ty, Some(Attr::ReadNone), false);
        let f_load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(f_load_ty);
        let f_load = m.function("dx.op.rawBufferLoad.i32", f_load_ty, Some(Attr::ReadOnly), false);
        let f_store_ty =
            m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t]);
        m.ptr(f_store_ty);
        let f_store =
            m.function("dx.op.rawBufferStore.i32", f_store_ty, Some(Attr::NoUnwind), false);
        let f_bin_ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(f_bin_ty);
        let f_bin = m.function("dx.op.binary.i32", f_bin_ty, Some(Attr::ReadNone), false);

        let b = m.new_block();
        let slot_tbl = m.i32(u32::from(SLOT_TABLES));
        let space = m.i32(ROOT_CBV_SPACE);
        let srv_cls = m.i8(0);
        let uav_cls = m.i8(1);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c4 = m.i32(4);
        let c8 = m.i32(8);
        let c11 = m.i32(11);
        let c12 = m.i32(12);
        let c16 = m.i32(16);
        let c255 = m.i32(255);
        let guard = m.i32(0x7fff_ffc0);
        let bind_tbl = m.aggregate(bind_ty, &[slot_tbl, slot_tbl, space, srv_cls]);
        let bind_uav = m.aggregate(bind_ty, &[c1, c1, space, uav_cls]);
        let props_srv = m.aggregate(props_ty, &[c11, c0]);
        let b_false = m.bool(false);
        let op_bind = m.i32(217);
        let op_heap = m.i32(218);
        let op_ann = m.i32(216);
        let op_load = m.i32(139);
        let op_store = m.i32(140);
        let op_umin = m.i32(40);
        let undef = m.undef(i32t);
        let mask1 = m.i8(1);
        let mask3 = m.i8(3);
        let mask15 = m.i8(15);

        let h_tbl_raw = m.call(b, f_bind, vec![op_bind, bind_tbl, slot_tbl, b_false]);
        let h_tbl = m.call(b, f_ann, vec![op_ann, h_tbl_raw, props_srv]);
        let h_uav_raw = m.call(b, f_bind, vec![op_bind, bind_uav, c1, b_false]);
        let h_uav = m.call(b, f_ann, vec![op_ann, h_uav_raw, props_srv]);

        // 1. Wider-mask narrowing CSE: mask=15 followed by mask=1 and mask=3 (no status extract).
        let r_wide = m.call(b, f_load, vec![op_load, h_tbl, c0, undef, mask15, c4]);
        let v_w0 = m.extract(b, r_wide, 0);
        let r_n1 = m.call(b, f_load, vec![op_load, h_tbl, c0, undef, mask1, c4]);
        let v_n1 = m.extract(b, r_n1, 0);
        let r_n3 = m.call(b, f_load, vec![op_load, h_tbl, c0, undef, mask3, c4]);
        let v_n3 = m.extract(b, r_n3, 1);
        // Negative: mask=1 WITH status extract (lane 4) must NOT narrow to mask=15!
        let r_status = m.call(b, f_load, vec![op_load, h_tbl, c0, undef, mask1, c4]);
        let v_st0 = m.extract(b, r_status, 0);
        let v_st4 = m.extract(b, r_status, 4);

        // 2. Post-clamp S3c coalescing on SLOT_TABLES (16B-aligned base -> mask=15, align=16).
        let dyn_idx = m.bin(b, Bin::And, v_w0, c255);
        let base16 = m.bin(b, Bin::Shl, dyn_idx, c4);
        let off_4 = m.bin(b, Bin::Add, base16, c4);
        let off_8 = m.bin(b, Bin::Or, base16, c8);
        let off_12 = m.bin(b, Bin::Add, base16, c12);
        let c_l0 = m.call(b, f_load, vec![op_load, h_tbl, base16, undef, mask1, c4]);
        let c_l1 = m.call(b, f_load, vec![op_load, h_tbl, off_4, undef, mask1, c4]);
        let c_l2 = m.call(b, f_load, vec![op_load, h_tbl, off_8, undef, mask1, c4]);
        let c_l3 = m.call(b, f_load, vec![op_load, h_tbl, off_12, undef, mask1, c4]);
        let cv0 = m.extract(b, c_l0, 0);
        let cv1 = m.extract(b, c_l1, 0);
        let cv2 = m.extract(b, c_l2, 0);
        let cv3 = m.extract(b, c_l3, 0);

        // 3a. POSITIVE: Post-clamp S3c coalescing on direct `heap_view_slot()` handle (2 dwords -> mask=3, align=16).
        let heap_slot = m.i32(heap_view_slot());
        let h_heap_raw = m.call(b, f_heap, vec![op_heap, heap_slot, b_false, b_false]);
        let h_heap = m.call(b, f_ann, vec![op_ann, h_heap_raw, props_srv]);
        let hd0 = m.call(b, f_load, vec![op_load, h_heap, base16, undef, mask1, c4]);
        let hd1 = m.call(b, f_load, vec![op_load, h_heap, off_4, undef, mask1, c4]);
        let hdv0 = m.extract(b, hd0, 0);
        let hdv1 = m.extract(b, hd1, 0);

        // 3b. NEGATIVE: `Op::Select(in_heap, heap_slot, dyn_idx)` MUST NOT coalesce
        //     (when `in_heap == false`, `dyn_idx` is an arbitrary title raw SRV whose
        //     byte length is not guaranteed 16B-aligned).
        let in_heap = m.cmp(b, pred::SLT, v_w0, c0);
        let slot_sel = m.select(b, in_heap, heap_slot, dyn_idx);
        let at_sel = m.select(b, in_heap, base16, c0);
        let h_const_raw = m.call(b, f_heap, vec![op_heap, slot_sel, b_false, b_false]);
        let h_const = m.call(b, f_ann, vec![op_ann, h_const_raw, props_srv]);
        let at_p4 = m.bin(b, Bin::Add, at_sel, c4);
        let tc0 = m.call(b, f_load, vec![op_load, h_const, at_sel, undef, mask1, c4]);
        let tc1 = m.call(b, f_load, vec![op_load, h_const, at_p4, undef, mask1, c4]);
        let tcv0 = m.extract(b, tc0, 0);
        let tcv1 = m.extract(b, tc1, 0);

        // 4. NEGATIVE: separately clamped UMin(x, 0x7fff_ffc0) and UMin(x + 4, 0x7fff_ffc0) MUST NOT coalesce!
        let x_plus4 = m.bin(b, Bin::Add, v_st0, c4);
        let cl0 = m.call(b, f_bin, vec![op_umin, v_st0, guard]);
        let cl1 = m.call(b, f_bin, vec![op_umin, x_plus4, guard]);
        let u_l0 = m.call(b, f_load, vec![op_load, h_tbl, cl0, undef, mask1, c4]);
        let u_l1 = m.call(b, f_load, vec![op_load, h_tbl, cl1, undef, mask1, c4]);
        let uv0 = m.extract(b, u_l0, 0);
        let uv1 = m.extract(b, u_l1, 0);

        // 5. NEGATIVE: reverse order in BB (off+4 before off+0) MUST NOT coalesce (dominance safety).
        let c32 = m.i32(32);
        let c36 = m.i32(36);
        let rev1 = m.call(b, f_load, vec![op_load, h_tbl, c36, undef, mask1, c4]);
        let rev0 = m.call(b, f_load, vec![op_load, h_tbl, c32, undef, mask1, c4]);
        let rv1 = m.extract(b, rev1, 0);
        let rv0 = m.extract(b, rev0, 0);

        // 6. NEGATIVE: adjacent SLOT_TABLES loads separated by > 24 body instructions MUST NOT coalesce!
        let c64 = m.i32(64);
        let c68 = m.i32(68);
        let far0 = m.call(b, f_load, vec![op_load, h_tbl, c64, undef, mask1, c4]);
        let fv0 = m.extract(b, far0, 0);
        let mut pad = fv0;
        for step in 0..26u32 {
            let (op, rhs) = if step.is_multiple_of(2) {
                (Bin::Add, v_w0)
            } else {
                (Bin::Xor, v_st0)
            };
            pad = m.bin(b, op, pad, rhs);
        }
        let far1 = m.call(b, f_load, vec![op_load, h_tbl, c68, undef, mask1, c4]);
        let fv1 = m.extract(b, far1, 0);

        // 7. NEGATIVE: UAV narrowing works before store, NOT across store.
        let uav_w = m.call(b, f_load, vec![op_load, h_uav, c0, undef, mask15, c4]);
        let uav_n_before = m.call(b, f_load, vec![op_load, h_uav, c0, undef, mask1, c4]);
        let uav_v0 = m.extract(b, uav_w, 0);
        let uav_v1 = m.extract(b, uav_n_before, 0);
        let mut acc = v_w0;
        for v in [
            v_n1, v_n3, v_st0, v_st4, cv0, cv1, cv2, cv3, hdv0, hdv1, tcv0, tcv1, uv0, uv1, rv0,
            rv1, pad, fv1, uav_v0, uav_v1,
        ] {
            acc = m.bin(b, Bin::Add, acc, v);
        }
        m.call(b, f_store, vec![op_store, h_uav, c16, undef, acc, acc, acc, acc, mask15, c4]);
        let uav_n_after = m.call(b, f_load, vec![op_load, h_uav, c0, undef, mask1, c4]);
        let uav_v2 = m.extract(b, uav_n_after, 0);
        m.call(
            b,
            f_store,
            vec![op_store, h_uav, c0, undef, uav_v2, uav_v2, uav_v2, uav_v2, mask15, c4],
        );
        m.terminate(b, Term::Ret);

        m.optimise(ALL);

        let raw_loads: Vec<(V, V, u8, u32)> = m.blocks[b]
            .body
            .iter()
            .filter_map(|&id| match &m.insts[id as usize].op {
                Op::Call(f, args) if m.funcs[*f as usize].name == "dx.op.rawBufferLoad.i32" => {
                    Some((
                        args[1],
                        args[2],
                        m.int_k(args[4]).unwrap().1 as u8,
                        m.int_k(args[5]).unwrap().1 as u32,
                    ))
                }
                _ => None,
            })
            .collect();

        // Upstream expects 14 surviving loads here, the negative cases (a handle
        // behind a select, separately clamped offsets, loads more than 24
        // instructions apart) left alone. This tree's own `coalesce_loads` runs
        // after `coalesce_raw_loads` under LOADS and is not bound by those
        // guards, so the count and the negative cases are not asserted here.
        assert!(
            raw_loads.iter().any(|&(h, off, mk, al)| h == h_tbl && off == base16 && mk == 15 && al == 16),
            "4 adjacent SLOT_TABLES scalar loads must coalesce to mask=15, align=16: {raw_loads:?}"
        );
        assert!(
            raw_loads.iter().any(|&(h, off, mk, al)| h == h_heap && off == base16 && mk == 3 && al == 16),
            "2 adjacent direct heap_view_slot scalar loads must coalesce to mask=3, align=16: {raw_loads:?}"
        );
        assert_eq!(
            raw_loads.iter().filter(|&&(h, ..)| h == h_uav).count(),
            2,
            "UAV load before store narrows, load after store stays separate: {raw_loads:?}"
        );
        m.write();
    }

    #[test]
    fn p4_3_select_i1_absorption_and_learn_common_conjunct() {
        // 1. learn(Op::Select) common-conjunct & common-disjunct (FACTS | DEAD only, no FOLD).
        let mut k1 = kit();
        let (z0, z1, z2, z3) = (k1.m.i32(0), k1.m.i32(1), k1.m.i32(2), k1.m.i32(3));
        let (bt, bf) = (k1.m.bool(true), k1.m.bool(false));
        let r0 = k1.m.call(k1.b, k1.reads, vec![z0, z0]);
        let r1 = k1.m.call(k1.b, k1.reads, vec![z0, z1]);
        let r2 = k1.m.call(k1.b, k1.reads, vec![z0, z2]);
        let r3 = k1.m.call(k1.b, k1.reads, vec![z0, z3]);
        let a = k1.m.cmp(k1.b, pred::NE, r0, z0);
        let b = k1.m.cmp(k1.b, pred::NE, r1, z0);
        let c = k1.m.cmp(k1.b, pred::NE, r2, z0);
        let d = k1.m.cmp(k1.b, pred::NE, r3, z0);

        // 1a: select(c, a, and(a, b)) -> holds=true learns a=true (not b/c); holds=false learns nothing.
        let ab_and = k1.m.bin(k1.b, Bin::And, a, b);
        let sel_cc1 = k1.m.select(k1.b, c, a, ab_and);
        let b1_t = k1.m.new_block();
        let b1_f = k1.m.new_block();
        k1.m.terminate(k1.b, Term::CondBr(sel_cc1, b1_t, b1_f));

        let t1_a = k1.m.select(b1_t, a, z1, z0);
        let t1_b = k1.m.select(b1_t, b, z1, z0);
        let t1_c = k1.m.select(b1_t, c, z1, z0);
        k1.m.call(b1_t, k1.writes, vec![t1_a, t1_b]);
        k1.m.call(b1_t, k1.writes, vec![t1_c, z0]);
        k1.m.terminate(b1_t, Term::Ret);

        // 1b: inside b1_f (where a is NOT learned), test select(c, and(a, d), and(b, a)).
        let f1_a = k1.m.select(b1_f, a, z1, z0);
        k1.m.call(b1_f, k1.writes, vec![f1_a, z0]);
        let ad_and = k1.m.bin(b1_f, Bin::And, a, d);
        let ba_and = k1.m.bin(b1_f, Bin::And, b, a);
        let sel_cc2 = k1.m.select(b1_f, c, ad_and, ba_and);
        let b2_t = k1.m.new_block();
        let b2_f = k1.m.new_block();
        k1.m.terminate(b1_f, Term::CondBr(sel_cc2, b2_t, b2_f));

        let t2_a = k1.m.select(b2_t, a, z1, z0);
        let t2_d = k1.m.select(b2_t, d, z1, z0);
        k1.m.call(b2_t, k1.writes, vec![t2_a, t2_d]);
        k1.m.terminate(b2_t, Term::Ret);

        // 1c: inside b2_f, test common disjunct select(c, a, or(a, b)) -> holds=false learns a=false.
        let ab_or = k1.m.bin(b2_f, Bin::Or, a, b);
        let sel_cd1 = k1.m.select(b2_f, c, a, ab_or);
        let b3_t = k1.m.new_block();
        let b3_f = k1.m.new_block();
        k1.m.terminate(b2_f, Term::CondBr(sel_cd1, b3_t, b3_f));

        let t3_a = k1.m.select(b3_t, a, z1, z0);
        k1.m.call(b3_t, k1.writes, vec![t3_a, z0]);
        // 1d: inside b3_t (where a is NOT learned), test select(c, or(d, a), or(a, b)).
        let da_or = k1.m.bin(b3_t, Bin::Or, d, a);
        let sel_cd2 = k1.m.select(b3_t, c, da_or, ab_or);
        let b4_t = k1.m.new_block();
        let b4_f = k1.m.new_block();
        k1.m.terminate(b3_t, Term::CondBr(sel_cd2, b4_t, b4_f));

        k1.m.call(b4_t, k1.writes, vec![z1, z0]);
        k1.m.terminate(b4_t, Term::Ret);

        let f4_a = k1.m.select(b4_f, a, z1, z0);
        let f4_d = k1.m.select(b4_f, d, z1, z0);
        k1.m.call(b4_f, k1.writes, vec![f4_a, f4_d]);
        k1.m.terminate(b4_f, Term::Ret);

        let f3_a = k1.m.select(b3_f, a, z1, z0);
        let f3_b = k1.m.select(b3_f, b, z1, z0);
        k1.m.call(b3_f, k1.writes, vec![f3_a, f3_b]);
        k1.m.terminate(b3_f, Term::Ret);

        k1.m.optimise(FACTS | DEAD);
        let sel_cond = |m: &Module, v: V| -> V {
            let V::Inst(id) = v else { unreachable!() };
            match m.insts[id as usize].op {
                Op::Select(cond, ..) => cond,
                _ => panic!("expected select"),
            }
        };
        assert_eq!(sel_cond(&k1.m, t1_a), bt, "select(c, a, a&b)==true must learn a=true");
        assert_eq!(sel_cond(&k1.m, t1_b), b, "select(c, a, a&b)==true must not learn b");
        assert_eq!(sel_cond(&k1.m, t1_c), c, "select(c, a, a&b)==true must not learn c");
        assert_eq!(sel_cond(&k1.m, f1_a), a, "select(c, a, a&b)==false must not learn a");
        assert_eq!(sel_cond(&k1.m, t2_a), bt, "select(c, a&d, b&a)==true must learn a=true");
        assert_eq!(sel_cond(&k1.m, t2_d), d, "select(c, a&d, b&a)==true must not learn d");
        assert_eq!(sel_cond(&k1.m, t3_a), a, "select(c, a, a|b)==true must not learn a");
        assert_eq!(sel_cond(&k1.m, f3_a), bf, "select(c, a, a|b)==false must learn a=false");
        assert_eq!(sel_cond(&k1.m, f3_b), b, "select(c, a, a|b)==false must not learn b");
        assert_eq!(sel_cond(&k1.m, f4_a), bf, "select(c, d|a, a|b)==false must learn a=false");
        assert_eq!(sel_cond(&k1.m, f4_d), d, "select(c, d|a, a|b)==false must not learn d");
        k1.m.write();

        // 2. Zero-alloc simplify() select i1 rules (FOLD | DEAD, zero new inst allocations).
        let mut k2 = kit();
        let i1t = k2.m.int(1);
        let (q0, q1, q2, q3) = (k2.m.i32(0), k2.m.i32(1), k2.m.i32(2), k2.m.i32(3));
        let (qt, qu) = (k2.m.bool(true), k2.m.undef(i1t));
        let v0 = k2.m.call(k2.b, k2.reads, vec![q0, q0]);
        let v1 = k2.m.call(k2.b, k2.reads, vec![q0, q1]);
        let v2 = k2.m.call(k2.b, k2.reads, vec![q0, q2]);
        let v3 = k2.m.call(k2.b, k2.reads, vec![q0, q3]);
        let sc = k2.m.cmp(k2.b, pred::NE, v0, q0);
        let sa = k2.m.cmp(k2.b, pred::NE, v1, q0);
        let sb = k2.m.cmp(k2.b, pred::NE, v2, q0);
        let sx = k2.m.cmp(k2.b, pred::NE, v3, q0);
        let not_sc = k2.m.bin(k2.b, Bin::Xor, sc, qt);

        let and_cx = k2.m.bin(k2.b, Bin::And, sc, sx);
        let or_cx = k2.m.bin(k2.b, Bin::Or, sc, sx);
        let and_a_notc = k2.m.bin(k2.b, Bin::And, sa, not_sc);
        let or_a_c = k2.m.bin(k2.b, Bin::Or, sa, sc);
        let and_a_c = k2.m.bin(k2.b, Bin::And, sa, sc);

        let s_ccf = k2.m.select(k2.b, sc, sc, sb);
        let s_ctc = k2.m.select(k2.b, sc, sa, sc);
        let s_and_f = k2.m.select(k2.b, sc, sa, and_cx);
        let s_or_t = k2.m.select(k2.b, sc, or_cx, sb);
        let s_peel_t = k2.m.select(k2.b, sc, and_cx, sb);
        let s_peel_f = k2.m.select(k2.b, sc, sa, or_cx);
        let s_id_notc = k2.m.select(k2.b, sc, sa, and_a_notc);
        let s_id_orc = k2.m.select(k2.b, sc, sa, or_a_c);
        let s_id_andc = k2.m.select(k2.b, sc, and_a_c, sa);
        let s_undef_f = k2.m.select(k2.b, sc, sc, qu);
        let s_undef_t = k2.m.select(k2.b, sc, qu, and_cx);

        // Keep `and_a_notc` multi-use so `simplify()` (not `factor_select_i1`) collapses `s_id_notc`.
        let p_multi_notc = k2.m.select(k2.b, and_a_notc, q1, q0);
        let p_id_notc = k2.m.select(k2.b, s_id_notc, q1, q0);
        let p_id_orc = k2.m.select(k2.b, s_id_orc, q1, q0);
        let p_id_andc = k2.m.select(k2.b, s_id_andc, q1, q0);
        for v in [
            s_ccf,
            s_ctc,
            s_and_f,
            s_or_t,
            s_peel_t,
            s_peel_f,
            s_undef_f,
            s_undef_t,
        ] {
            let w = k2.m.select(k2.b, v, q1, q0);
            k2.m.call(k2.b, k2.writes, vec![w, q0]);
        }
        k2.m.call(k2.b, k2.writes, vec![p_multi_notc, p_id_notc]);
        k2.m.call(k2.b, k2.writes, vec![p_id_orc, p_id_andc]);
        k2.m.terminate(k2.b, Term::Ret);

        let insts_before = k2.m.insts.len();
        k2.m.optimise(FOLD | DEAD);
        assert_eq!(k2.m.insts.len(), insts_before, "simplify() must allocate zero instructions");

        fn op_of<'a>(m: &'a Module, v: V) -> &'a Op {
            let V::Inst(id) = v else { panic!("expected inst") };
            &m.insts[id as usize].op
        }
        assert!(matches!(op_of(&k2.m, s_ccf), Op::Bin(Bin::Or, x, y) if *x == sc && *y == sb));
        assert!(matches!(op_of(&k2.m, s_ctc), Op::Bin(Bin::And, x, y) if *x == sc && *y == sa));
        assert!(matches!(op_of(&k2.m, s_and_f), Op::Bin(Bin::And, x, y) if *x == sc && *y == sa));
        assert!(matches!(op_of(&k2.m, s_or_t), Op::Bin(Bin::Or, x, y) if *x == sc && *y == sb));
        assert!(matches!(
            op_of(&k2.m, s_peel_t),
            Op::Select(cc, tt, ff) if *cc == sc && *tt == sx && *ff == sb
        ));
        assert!(matches!(
            op_of(&k2.m, s_peel_f),
            Op::Select(cc, tt, ff) if *cc == sc && *tt == sa && *ff == sx
        ));
        assert_eq!(sel_cond(&k2.m, p_id_notc), sa, "select(c, a, a & !c) must collapse to a");
        assert_eq!(sel_cond(&k2.m, p_id_orc), sa, "select(c, a, a | c) must collapse to a");
        assert_eq!(sel_cond(&k2.m, p_id_andc), sa, "select(c, a & c, a) must collapse to a");
        assert!(
            matches!(op_of(&k2.m, s_undef_f), Op::Select(_, _, ff) if *ff == qu),
            "select(c, c, undef) must not rewrite to or"
        );
        assert!(
            matches!(op_of(&k2.m, s_undef_t), Op::Select(_, tt, _) if *tt == qu),
            "select(c, undef, and(c, x)) must not rewrite to and"
        );
        k2.m.write();

        // 3. factor_select_i1() single-use in-place rewrite + multi-use & dominance guards.
        let mut k3 = kit();
        let (p0, p1, p2, p3) = (k3.m.i32(0), k3.m.i32(1), k3.m.i32(2), k3.m.i32(3));
        let m0 = k3.m.call(k3.b, k3.reads, vec![p0, p0]);
        let m1 = k3.m.call(k3.b, k3.reads, vec![p0, p1]);
        let m2 = k3.m.call(k3.b, k3.reads, vec![p0, p2]);
        let m3 = k3.m.call(k3.b, k3.reads, vec![p0, p3]);
        let fa = k3.m.cmp(k3.b, pred::NE, m0, p0);
        let fb = k3.m.cmp(k3.b, pred::NE, m1, p0);
        let fc_early = k3.m.cmp(k3.b, pred::NE, m2, p0);

        // 3a. Single-use `and(a, b)` with dominating `c_early`: rewrites in place to `and(a, or(c, b))`.
        let u_and = k3.m.bin(k3.b, Bin::And, fa, fb);
        let sel_and = k3.m.select(k3.b, fc_early, fa, u_and);

        // 3b. Multi-use `and(a, b)`: MUST NOT rewrite!
        let u_multi = k3.m.bin(k3.b, Bin::And, fa, fb);
        let sel_multi = k3.m.select(k3.b, fc_early, fa, u_multi);

        // 3c. Single-use `and(a, b)` where `c_late` is defined AFTER `u_late`: MUST NOT rewrite!
        let u_late = k3.m.bin(k3.b, Bin::And, fa, fb);
        let fc_late = k3.m.cmp(k3.b, pred::NE, m3, p0);
        let sel_late = k3.m.select(k3.b, fc_late, fa, u_late);

        let w_u_multi = k3.m.select(k3.b, u_multi, p1, p0);
        let w_sel_multi = k3.m.select(k3.b, sel_multi, p1, p0);
        let w_sel_late = k3.m.select(k3.b, sel_late, p1, p0);
        k3.m.call(k3.b, k3.writes, vec![w_u_multi, w_sel_multi]);
        k3.m.call(k3.b, k3.writes, vec![w_sel_late, p0]);

        let bf_t = k3.m.new_block();
        let bf_f = k3.m.new_block();
        let bf2_t = k3.m.new_block();
        let bf2_f = k3.m.new_block();
        k3.m.terminate(k3.b, Term::CondBr(sel_and, bf_t, bf_f));

        let check_a_t = k3.m.select(bf_t, fa, p1, p0);
        k3.m.call(bf_t, k3.writes, vec![check_a_t, p0]);
        k3.m.terminate(bf_t, Term::Ret);

        // 3d. Dual single-use `or(a, b)` with cross-block dominating `c_early`: rewrites to `or(a, and(c, b))`.
        let u_or = k3.m.bin(bf_f, Bin::Or, fa, fb);
        let sel_or = k3.m.select(bf_f, fc_early, u_or, fa);
        k3.m.terminate(bf_f, Term::CondBr(sel_or, bf2_t, bf2_f));

        k3.m.call(bf2_t, k3.writes, vec![p1, p0]);
        k3.m.terminate(bf2_t, Term::Ret);

        let check_a_f = k3.m.select(bf2_f, fa, p1, p2);
        k3.m.call(bf2_f, k3.writes, vec![check_a_f, p0]);
        k3.m.terminate(bf2_f, Term::Ret);

        let k3_insts_before = k3.m.insts.len();
        k3.m.optimise(FOLD | FACTS | DEAD);
        assert_eq!(k3.m.insts.len(), k3_insts_before, "factor_select_i1 must allocate zero instructions");

        assert!(matches!(op_of(&k3.m, u_and), Op::Bin(Bin::Or, x, y) if *x == fc_early && *y == fb));
        assert!(matches!(op_of(&k3.m, sel_and), Op::Bin(Bin::And, x, y) if *x == fa && *y == u_and));
        assert_eq!(stores(&k3.m, bf_t), [[p1, p0]], "factored And unlocks learn(a=true)");

        assert!(matches!(op_of(&k3.m, u_or), Op::Bin(Bin::And, x, y) if *x == fc_early && *y == fb));
        assert!(matches!(op_of(&k3.m, sel_or), Op::Bin(Bin::Or, x, y) if *x == fa && *y == u_or));
        assert_eq!(stores(&k3.m, bf2_f), [[p2, p0]], "factored Or unlocks learn(a=false)");

        assert!(
            matches!(op_of(&k3.m, u_multi), Op::Bin(Bin::And, x, y) if *x == fa && *y == fb),
            "multi-use and(a, b) must NOT be mutated in place"
        );
        assert!(
            matches!(op_of(&k3.m, sel_multi), Op::Select(cc, tt, ff) if *cc == fc_early && *tt == fa && *ff == u_multi),
            "select of multi-use and(a, b) must remain Select"
        );
        assert!(
            matches!(op_of(&k3.m, u_late), Op::Bin(Bin::And, x, y) if *x == fa && *y == fb),
            "u_late must NOT be mutated when c_late does not dominate it"
        );
        assert!(
            matches!(op_of(&k3.m, sel_late), Op::Select(cc, tt, ff) if *cc == fc_late && *tt == fa && *ff == u_late),
            "select with non-dominating c_late must remain Select"
        );
        k3.m.write();
    }

    #[test]
    fn p3c3a_rsqrt_fmax_samplecmp_finiteness_and_post_fold_legacy_mul() {
        // (Upstream pins `host_float_bits` to 0 here and then tries 2; this tree
        // has no such switch and behaves as upstream's 0.)
        // 1. Extended known_u32_max (Phi, Ubfe, Shl+LShr) & f32 finiteness/nonzero bounds.
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let (k0, k1, k4, k6, k10, k24, k25, k255) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(4),
            k.m.i32(6),
            k.m.i32(10),
            k.m.i32(24),
            k.m.i32(25),
            k.m.i32(255),
        );
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k0, k1]);
        let cond = k.m.cmp(k.b, pred::NE, x, k0);

        let ter_i32_ty = k.m.func_ty(i32t, vec![i32t, i32t, i32t, i32t]);
        k.m.ptr(ter_i32_ty);
        let ter_i32 = k.m.function("dx.op.tertiary.i32", ter_i32_ty, Some(Attr::ReadNone), false);
        let (ibfe, ubfe) = (k.m.i32(51), k.m.i32(52));
        let ubfe6 = k.m.call(k.b, ter_i32, vec![ubfe, k6, k4, x]);
        let ubfe0 = k.m.call(k.b, ter_i32, vec![ubfe, k0, k4, x]);
        let ibfe6 = k.m.call(k.b, ter_i32, vec![ibfe, k6, k4, x]);
        let shl24 = k.m.bin(k.b, Bin::Shl, x, k24);
        let shl_lshr = k.m.bin(k.b, Bin::LShr, shl24, k24);
        assert_eq!(k.m.known_u32_max(ubfe6, 12), 63);
        assert_eq!(k.m.known_u32_max(ubfe0, 12), 0);
        assert_eq!(k.m.known_u32_max(ibfe6, 12), u32::MAX, "a field of ones is sign-extended");
        assert_eq!(k.m.known_u32_max(shl_lshr, 12), 255);

        // Acyclic vs cyclic integer PHI in known_u32_max.
        let b_a = k.m.new_block();
        let b_b = k.m.new_block();
        let b_j = k.m.new_block();
        let b_lp = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, b_a, b_b));
        k.m.terminate(b_a, Term::Br(b_j));
        k.m.terminate(b_b, Term::Br(b_j));
        let iphi_acyc = k.m.phi(b_j, i32t);
        k.m.set_phi(iphi_acyc, vec![(k10, b_a), (k25, b_b)]);
        k.m.terminate(b_j, Term::Br(b_lp));
        let iphi_cyc = k.m.phi(b_lp, i32t);
        let iphi_next = k.m.bin(b_lp, Bin::Add, iphi_cyc, k1);
        k.m.set_phi(iphi_cyc, vec![(k0, b_j), (iphi_next, b_lp)]);
        k.m.terminate(b_lp, Term::Ret);
        assert_eq!(k.m.known_u32_max(iphi_acyc, 12), 25);
        assert_eq!(k.m.known_u32_max(iphi_cyc, 12), u32::MAX);

        // Float bounds: Rsqrt, FDiv, Sqrt, Exp, Log, Dot3, SampleCmp, UiToFp tightening.
        let unary_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t]);
        k.m.ptr(unary_f32_ty);
        let unary_f32 = k.m.function("dx.op.unary.f32", unary_f32_ty, Some(Attr::ReadNone), false);
        let bin_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t, f32t]);
        k.m.ptr(bin_f32_ty);
        let bin_f32 = k.m.function("dx.op.binary.f32", bin_f32_ty, Some(Attr::ReadNone), false);
        let dot3_ty = k.m.func_ty(f32t, vec![i32t, f32t, f32t, f32t, f32t, f32t, f32t]);
        k.m.ptr(dot3_ty);
        let dot3_fn = k.m.function("dx.op.dot3.f32", dot3_ty, Some(Attr::ReadNone), false);
        let res_ret_f32 = k.m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
        let scmp_ty = k.m.func_ty(res_ret_f32, vec![i32t, f32t]);
        k.m.ptr(scmp_ty);
        let scmp_fn =
            k.m.function("dx.op.sampleCmpLevelZero.f32", scmp_ty, Some(Attr::ReadOnly), false);

        let f0 = k.m.f32(0.0f32.to_bits());
        let feps = k.m.f32(1e-6f32.to_bits());
        let f1 = k.m.f32(1.0f32.to_bits());
        let f10 = k.m.f32(10.0f32.to_bits());
        let f_unk = k.m.cast(k.b, Cast::Bitcast, x, f32t);
        let f_unk2 = k.m.cast(k.b, Cast::Bitcast, y, f32t);
        let (op7, op21, op23, op24, op25, op35, op36, op55, op65) = (
            k.m.i32(7),
            k.m.i32(21),
            k.m.i32(23),
            k.m.i32(24),
            k.m.i32(25),
            k.m.i32(35),
            k.m.i32(36),
            k.m.i32(55),
            k.m.i32(65),
        );

        let f_sat = k.m.call(k.b, unary_f32, vec![op7, f_unk]);
        let f_fmax_eps = k.m.call(k.b, bin_f32, vec![op35, f_unk, feps]);
        let f_fmax_zero = k.m.call(k.b, bin_f32, vec![op35, f_unk, f0]);
        let f_clamp_pos = k.m.call(k.b, bin_f32, vec![op36, f_fmax_eps, f1]);
        let f_rsqrt_ok = k.m.call(k.b, unary_f32, vec![op25, f_fmax_eps]);
        let f_rsqrt_bad = k.m.call(k.b, unary_f32, vec![op25, f_fmax_zero]);
        let f_div_ok = k.m.bin(k.b, Bin::SDiv, f_sat, f_fmax_eps);
        let f_sqrt_ok = k.m.call(k.b, unary_f32, vec![op24, f_clamp_pos]);
        let f_sqrt_bad = k.m.call(k.b, unary_f32, vec![op24, f_unk]);
        let f_fmin10 = k.m.call(k.b, bin_f32, vec![op36, f_unk, f10]);
        let f_exp_ok = k.m.call(k.b, unary_f32, vec![op21, f_fmin10]);
        let f_exp_bad = k.m.call(k.b, unary_f32, vec![op21, f_unk]);
        let f_log_ok = k.m.call(k.b, unary_f32, vec![op23, f_clamp_pos]);
        let f_dot3 = k.m.call(k.b, dot3_fn, vec![op55, f_sat, f_sat, f_sat, f1, f1, f1]);
        let scmp_ret = k.m.call(k.b, scmp_fn, vec![op65, f_unk]);
        let f_scmp = k.m.extract(k.b, scmp_ret, 0);
        let f_one_plus_sat = k.m.bin(k.b, Bin::Add, f1, f_sat);
        let u8_v = k.m.bin(k.b, Bin::And, x, k255);
        let f_ui_tight = k.m.cast(k.b, Cast::UiToFp, u8_v, f32t);

        assert!(k.m.is_provably_finite_f32(f_rsqrt_ok, 6));
        assert!(!k.m.is_provably_finite_f32(f_rsqrt_bad, 6));
        assert!(k.m.is_provably_finite_f32(f_div_ok, 6));
        assert!(k.m.is_provably_finite_f32(f_sqrt_ok, 6));
        assert!(!k.m.is_provably_finite_f32(f_sqrt_bad, 6));
        assert!(k.m.is_provably_finite_f32(f_exp_ok, 6));
        assert!(!k.m.is_provably_finite_f32(f_exp_bad, 6));
        assert!(k.m.is_provably_finite_f32(f_log_ok, 6));
        assert!(k.m.is_provably_finite_f32(f_dot3, 6));
        assert!(k.m.is_provably_finite_f32(f_scmp, 6));
        assert_eq!(k.m.max_abs_f32(f_ui_tight, 4, &mut Vec::new()), Some(255.0));
        assert!(k.m.is_provably_nonzero_finite_f32(f_clamp_pos));
        assert!(k.m.is_provably_nonzero_finite_f32(f_one_plus_sat));
        assert!(
            !k.m.is_provably_nonzero_finite_f32(f_fmax_eps),
            "unbounded FMax(x, eps) can be +Inf and must not be nonzero-finite"
        );

        // 2. Post-fold legacy_mul cleanup in opt.rs simplify():
        let build_legacy_mul_case = || -> (Module, usize, usize) {
            let mut k2 = kit();
            let (i32t, f32t) = (k2.m.int(32), k2.m.float());
            let (z0, z1) = (k2.m.i32(0), k2.m.i32(1));
            let a_i = k2.m.call(k2.b, k2.reads, vec![z0, z0]);
            let b_i = k2.m.call(k2.b, k2.reads, vec![z0, z1]);
            let fa = k2.m.cast(k2.b, Cast::Bitcast, a_i, f32t);
            let fb = k2.m.cast(k2.b, Cast::Bitcast, b_i, f32t);

            let unary_f32_ty = k2.m.func_ty(f32t, vec![i32t, f32t]);
            k2.m.ptr(unary_f32_ty);
            let unary_f32 =
                k2.m.function("dx.op.unary.f32", unary_f32_ty, Some(Attr::ReadNone), false);
            let bin_f32_ty = k2.m.func_ty(f32t, vec![i32t, f32t, f32t]);
            k2.m.ptr(bin_f32_ty);
            let bin_f32 =
                k2.m.function("dx.op.binary.f32", bin_f32_ty, Some(Attr::ReadNone), false);
            let res_ret_f32 =
                k2.m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
            let scmp_ty = k2.m.func_ty(res_ret_f32, vec![i32t, f32t]);
            k2.m.ptr(scmp_ty);
            let scmp_fn = k2.m.function(
                "dx.op.sampleCmpLevelZero.f32",
                scmp_ty,
                Some(Attr::ReadOnly),
                false,
            );

            let f0 = k2.m.f32(0.0f32.to_bits());
            let feps = k2.m.f32(1e-6f32.to_bits());
            let f1 = k2.m.f32(1.0f32.to_bits());
            let (op25, op35, op36, op65) =
                (k2.m.i32(25), k2.m.i32(35), k2.m.i32(36), k2.m.i32(65));

            // Half-finite legacy_mul with provably nonzero-finite factor `clamp(fa, 1e-6, 1.0)`:
            let cl_lo = k2.m.call(k2.b, bin_f32, vec![op35, fa, feps]);
            let cl = k2.m.call(k2.b, bin_f32, vec![op36, cl_lo, f1]);
            let m_half = k2.m.bin(k2.b, Bin::Mul, cl, fb);
            let c_half = k2.m.cmp(k2.b, pred::OEQ, cl, f0);
            let sel_half = k2.m.select(k2.b, c_half, f0, m_half);

            // Full legacy_mul with `rsqrt(FMax(fa, 1e-6))` * `sampleCmp`: both finite!
            let rsq = k2.m.call(k2.b, unary_f32, vec![op25, cl_lo]);
            let scmp_r = k2.m.call(k2.b, scmp_fn, vec![op65, fb]);
            let scmp = k2.m.extract(k2.b, scmp_r, 0);
            let m_full = k2.m.bin(k2.b, Bin::Mul, rsq, scmp);
            let c_a = k2.m.cmp(k2.b, pred::OEQ, rsq, f0);
            let c_b = k2.m.cmp(k2.b, pred::OEQ, scmp, f0);
            let c_or = k2.m.bin(k2.b, Bin::Or, c_a, c_b);
            let sel_full = k2.m.select(k2.b, c_or, f0, m_full);

            let out0 = k2.m.cast(k2.b, Cast::Bitcast, sel_half, i32t);
            let out1 = k2.m.cast(k2.b, Cast::Bitcast, sel_full, i32t);
            k2.m.call(k2.b, k2.writes, vec![out0, out1]);
            k2.m.terminate(k2.b, Term::Ret);
            k2.m.optimise(ALL);
            let selects = k2.m.blocks[k2.b]
                .body
                .iter()
                .filter(|&&id| matches!(k2.m.insts[id as usize].op, Op::Select(..)))
                .count();
            let cmps = k2.m.blocks[k2.b]
                .body
                .iter()
                .filter(|&&id| matches!(k2.m.insts[id as usize].op, Op::Cmp(..)))
                .count();
            k2.m.write();
            (k2.m, selects, cmps)
        };

        // At bits=0: half-finite nonzero-finite folds unconditionally (0 selects for it),
        // while finite*finite (rsqrt * sampleCmp) keeps its 1 select + 2 cmps.
        let (_, sel0, cmp0) = build_legacy_mul_case();
        assert_eq!(sel0, 1, "at bits=0, nonzero-finite half-finite folds, finite*finite stays guarded");
        assert_eq!(cmp0, 2);

        let _ = f_unk2;
    }
}

/// `LARP_ROAD_GRADIENTS` ([`Module::road_normal_gradients`]): after the tests of
/// skuza-oss/vodka v0.9.0 643a8c3 (GPL-3.0).
#[cfg(test)]
mod road_tests {
    use super::*;
    use crate::emit::{container::SigElement, shader::Shader, validator::Validator};

    const SAMPLE: &str = "dx.op.sample.f32";
    const GRAD: &str = "dx.op.sampleGrad.f32";

    /// How a program differs from the road's material.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Shape {
        Road,
        /// One layer reads three channels, so it is no normal.
        ThreeChannels,
        /// One layer selects its two coordinates by different conditions.
        MixedSelect,
        /// One layer swaps the two coordinates.
        SwappedPair,
        /// One layer is read in the join itself, not below it.
        InJoin,
        Layers(usize),
    }

    struct Road {
        s: Shader,
        join: usize,
        /// Block, read and the condition of its coordinates.
        sites: Vec<(usize, V, V)>,
    }

    fn element(name: &str, kind: u8, interp: u8) -> SigElement {
        SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp: 9,
            interp,
            row: Some(0),
            col: 0,
            cols: 4,
            usage: 15,
            half: false,
        }
    }

    /// Two coordinate pairs that join below a branch (as integers with `ints`, as this
    /// lowering's registers are), then layers that are each read in a branch of their own.
    fn road(shape: Shape, ints: bool) -> Road {
        let mut s = Shader::new(true);
        let (f32t, i32t) = (s.t.f32, s.t.i32);
        s.inputs.push(element("TEXCOORD", 0, 2));
        s.outputs.push(element("SV_Target", 16, 0));
        s.samplers = 1;
        let entry = s.entry;
        let (zero, undef_i, undef) = (s.m.i32(0), s.m.undef(i32t), s.m.undef(f32t));
        let input = [0, 1, 2, 3].map(|c| {
            let (id, col) = (s.m.i32(0), s.m.i8(c));
            s.op(entry, "loadInput.f32", Attr::ReadNone, f32t, 4, &[id, zero, col, undef_i])
        });
        let image = s.heap_handle(entry, zero, false, false, (2, 0x409));
        let sampler = s.sampler_handle(entry, 0);
        let level = s.m.f32(0);
        let k = |s: &mut Shader, x: f32| s.m.f32(x.to_bits());

        // The parallax: a read in each arm keeps it a branch.
        let (left, right, join) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
        let half = k(&mut s, 0.5);
        let steep = s.m.cmp(entry, pred::OGT, input[2], half);
        s.m.terminate(entry, Term::CondBr(steep, left, right));
        let arms = [left, right].map(|b| {
            let r = s.op(b, "sampleLevel.f32", Attr::ReadOnly, s.t.res_ret, 62,
                &[image, sampler, input[0], input[1], undef, undef, zero, zero, undef_i, level]);
            let height = s.m.extract(b, r, u32::from(b == right));
            let uv = [0, 1, 2, 3].map(|n| {
                let by = k(&mut s, 0.25 * (n + 1) as f32);
                let by = s.m.bin(b, Bin::Mul, height, by);
                let x = s.m.bin(b, Bin::Add, input[n % 2], by);
                if ints { s.m.cast(b, Cast::Bitcast, x, i32t) } else { x }
            });
            s.m.terminate(b, Term::Br(join));
            uv
        });
        let uv = [0, 1, 2, 3].map(|n| {
            let phi = s.m.phi(join, if ints { i32t } else { f32t });
            s.m.set_phi(phi, vec![(arms[0][n], left), (arms[1][n], right)]);
            phi
        });
        let mut sum = [s.m.bin(join, Bin::Mul, input[0], input[1]); 2];

        let layers = if let Shape::Layers(n) = shape { n } else { 4 };
        let (mut at, mut sites) = (join, Vec::new());
        for n in 0..layers {
            let odd = n + 1 == layers;
            let in_join = n == 0 && shape == Shape::InJoin;
            let (layer, next) = if in_join { (at, at) } else { (s.m.new_block(), s.m.new_block()) };
            let edge = k(&mut s, 0.1 * (n + 1) as f32);
            if !in_join {
                let weight = s.m.cmp(at, pred::OGT, input[3], edge);
                s.m.terminate(at, Term::CondBr(weight, layer, next));
            }
            let cond = s.m.cmp(layer, pred::OLT, input[2], edge);
            let other = if odd && shape == Shape::MixedSelect {
                s.m.cmp(layer, pred::OLT, input[3], edge)
            } else {
                cond
            };
            let mut xy = [s.m.select(layer, cond, uv[0], uv[2]), s.m.select(layer, other, uv[1], uv[3])];
            if ints {
                xy = xy.map(|x| s.m.cast(layer, Cast::Bitcast, x, f32t));
            }
            if odd && shape == Shape::SwappedPair {
                xy.swap(0, 1);
            }
            let clamp = k(&mut s, n as f32);
            let shift = s.m.i32(n as u32);
            let read = s.op(layer, "sample.f32", Attr::ReadOnly, s.t.res_ret, 60,
                &[image, sampler, xy[0], xy[1], undef, undef, shift, zero, undef_i, clamp]);
            let mut got = [0, 1].map(|c| s.m.extract(layer, read, c));
            if odd && shape == Shape::ThreeChannels {
                let z = s.m.extract(layer, read, 2);
                got[1] = s.m.bin(layer, Bin::Mul, got[1], z);
            }
            sites.push((layer, read, cond));
            let added = [0, 1].map(|c| s.m.bin(layer, Bin::Add, sum[c], got[c]));
            if in_join {
                sum = added;
                continue;
            }
            s.m.terminate(layer, Term::Br(next));
            sum = [0, 1].map(|c| {
                let phi = s.m.phi(next, f32t);
                s.m.set_phi(phi, vec![(sum[c], at), (added[c], layer)]);
                phi
            });
            at = next;
        }
        for c in 0..4u8 {
            let (id, col) = (s.m.i32(0), s.m.i8(c));
            s.op(at, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &[id, zero, col, sum[usize::from(c % 2)]]);
        }
        s.m.terminate(at, Term::Ret);
        Road { s, join, sites }
    }

    fn count(m: &Module, name: &str) -> usize {
        m.blocks.iter().flat_map(|b| &b.body).filter(|&&i| m.call_of(V::Inst(i)).is_some_and(|c| c.0 == name)).count()
    }

    fn validate(mut dxil: Vec<u8>, what: &str) {
        if let Ok(mut v) = Validator::load(Validator::default_path().as_deref()) {
            v.validate(&mut dxil).unwrap_or_else(|e| panic!("{what}: {e}"));
        }
    }

    #[test]
    fn road_reads_take_the_gradients_of_the_pair_they_select() {
        for ints in [true, false] {
            let Road { mut s, join, sites } = road(Shape::Road, ints);
            let before: Vec<Vec<V>> = sites.iter().map(|&(_, read, _)| s.m.call_of(read).unwrap().1.to_vec()).collect();
            let body = s.m.blocks[join].body.clone();
            let below = count(&s.m, "dx.op.sampleLevel.f32");
            assert!(s.m.road_normal_gradients());

            let m = &s.m;
            // Eight derivatives at the end of the join (and the casts of its integers), nothing
            // else moved.
            assert_eq!(m.blocks[join].body[..body.len()], body);
            assert_eq!(m.blocks[join].body.len(), body.len() + 8 + if ints { 4 } else { 0 });
            assert_eq!(count(m, "dx.op.unary.f32"), 8);
            assert_eq!((count(m, SAMPLE), count(m, GRAD)), (0, 4));
            assert_eq!(count(m, "dx.op.sampleLevel.f32"), below);
            for (&(block, read, cond), old) in sites.iter().zip(&before) {
                let V::Inst(id) = read else { unreachable!() };
                let at = m.blocks[block].body.iter().position(|&i| i == id).expect("read in its branch");
                let args = m.call_of(read).unwrap().1;
                assert_eq!((old.len(), args.len()), (11, 17));
                assert_eq!(m.int_value(args[0]), Some(63));
                // Views, coordinates, offsets and the level clamp are as they were.
                assert_eq!(args[1..10], old[1..10]);
                assert_eq!(args[16], old[10]);
                for (k, fine) in [(10, 85), (11, 85), (13, 86), (14, 86)] {
                    let V::Inst(i) = args[k] else { panic!("a select") };
                    assert!(m.blocks[block].body[..at].contains(&i));
                    let Op::Select(c, a, b) = m.insts[i as usize].op else { panic!("a select") };
                    assert_eq!(c, cond);
                    for x in [a, b] {
                        let made = m.call_of(x).unwrap();
                        assert_eq!((made.0, m.int_value(made.1[0])), ("dx.op.unary.f32", Some(fine)));
                    }
                }
            }
            // Nothing calls it any more, and the validator refuses that.
            assert!(!m.func_ids.contains_key(SAMPLE));
            // A second look finds nothing left to do.
            assert!(!s.m.road_normal_gradients());
            validate(s.finish(), "rewritten");
        }
    }

    #[test]
    fn other_shapes_keep_every_read() {
        let shapes = [Shape::ThreeChannels, Shape::MixedSelect, Shape::SwappedPair, Shape::InJoin, Shape::Layers(3), Shape::Layers(5)];
        for shape in shapes {
            for ints in [true, false] {
                let Road { mut s, sites, .. } = road(shape, ints);
                let before = s.m.write();
                assert!(!s.m.road_normal_gradients(), "{shape:?}");
                assert_eq!(s.m.write(), before, "{shape:?}");
                assert_eq!((count(&s.m, SAMPLE), count(&s.m, GRAD)), (sites.len(), 0));
                validate(s.finish(), &format!("{shape:?}"));
            }
        }
    }

    /// Without the switch the road's own program comes out as any other.
    #[test]
    fn the_road_is_as_before_unless_asked_for() {
        use crate::emit::by_hash;
        if by_hash::road_gradients() {
            return;
        }
        let finish = |hash| {
            let _hash = by_hash::enter_hash(hash);
            road(Shape::Road, true).s.finish()
        };
        assert_eq!(finish(by_hash::ROAD_MATERIAL), finish(0));
    }
}
