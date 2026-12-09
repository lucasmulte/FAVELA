//! Host ray queries in place of the console compiler's inlined structure walks.
//!
//! The title's trace programs are D3D12 inline ray tracing compiled for the console: each
//! query is a walk of the console's own structure format, inlined into the program. The
//! programs listed here by hash have such a walk replaced, at decode time, by synthetic instructions that the lowering turns into a host ray query on a host
//! structure the layer builds (`larp-gpu` `rt`). Everything else of the program is
//! translated as before; a program not listed, or one whose code does not pass every check
//! below, is translated with its walks.
//!
//! A site, in the program's console code (byte offsets):
//! - **E**, the block the walk's loop is entered at from outside it, and **X**, the block
//!   the walk leaves to; **W**, the blocks reachable from E without passing X, is the walk.
//! - the node test in W the walk starts at (`image_bvh64_intersect_ray`, or in the 32-bit
//!   form `image_bvh_intersect_ray` on the top level, with a second one on the bottom level),
//!   whose operands name the ray's registers: t max, origin, direction (the walk changes
//!   them inside W; at E they hold the ray the query was given);
//! - the scalar load of the structure view (an SRV of a ray-tracing structure in a
//!   descriptor table) the walk starts from, and the loads outside W of the structure's
//!   root pointer (header +48), which become the constant 1: a non-empty root, whose
//!   emptiness the host query decides instead;
//! - the query's flags, instance mask and t min (a constant, or a register the walk's
//!   triangle test reads), read from the walk's code;
//! - the registers the code after X reads of what W wrote, each with its meaning;
//! - the loads after X of fields of the committed hit's instance and triangle,
//!   through the node pointers the walk leaves, each with its field;
//! - where the walk runs title code for each non-opaque candidate (a candidate body):
//!   the body's first instruction C and the instruction J where the walk takes over
//!   again, the register whose value decides a commit and the value (or the value it must
//!   not have) that commits, the candidate registers the body reads with their meanings, and
//!   the body's loads of the candidate's fields;
//! - the other site of a pair: two sites whose committed hits one block after both reads.
//!
//! Checked against the code before anything is replaced ([`plan`]), each by name in the
//! reason a program is left as it was: one entry and one exit; the node tests in W are
//! exactly the listed ones, the first names the listed ray registers and takes its nodes'
//! addresses from the listed view; W stores nothing and exports nothing (LDS writes aside:
//! the walk's stack) and holds no LDS atomic but the exchange that pops that stack; EXEC at
//! X is EXEC at E; every value W defines that is read after it is in a listed register, and
//! a node pointer it leaves is read only by the committed-status test and as the address of
//! listed loads; every memory access outside W whose address comes from a structure view or
//! a node pointer is a listed load, and a field load's bits the query does not give are
//! dropped by each use. A body is entered only at C and left only to J, holds no node test,
//! LDS access, scalar load or cross-lane operation, writes no output, and reads of what the
//! walk defines only the candidate registers; the walk after J takes the candidate's node
//! pointer exactly where the decision register holds the listed commit value.
//!
//! A site without a body becomes one query at E. A site with a body
//! becomes a per-lane `Proceed` loop around the body, which stays as it is: E traces the
//! ray, the loop head steps the query, the edge into C gives the candidate registers and
//! fields, J commits where the decision says so, and the edge out to X gives the committed
//! hit's outputs and fields; each listed field load becomes a copy of its field's register.
//!
//! Diagnostics builds substitute as release builds do; a site with a body there also counts
//! its lanes, candidates, commits and hits into the counters the host reads back
//! ([`SLOT_RT_COUNTS`]), and keeps samples of the hits.
//!
//! The table holds offsets in the program's code and small constants read from it, as
//! [`crate::emit`]'s rules by hash do; the comments say in words what the code does.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::gfx10::{Encoding, Fields, Instruction, Operand};
use crate::ir::{Block, EXEC, Exit, Inst, Program, Reg, Value};
use crate::structure::{Atom, Bool, Bools, Structured};
use crate::ShaderError;

/// Whether the sites with a candidate body count their lanes, candidates, commits and hits
/// and keep samples of the hits ([`SLOT_RT_COUNTS`]; diagnostics builds).
pub fn counted() -> bool {
    cfg!(feature = "diagnostics")
}

/// D3D12 ray flags.
const FORCE_OPAQUE: u32 = 0x1;
const FORCE_NON_OPAQUE: u32 = 0x2;
const ACCEPT_FIRST_HIT_AND_END_SEARCH: u32 = 0x4;
const CULL_BACK_FACING_TRIANGLES: u32 = 0x10;
const CULL_FRONT_FACING_TRIANGLES: u32 = 0x20;

/// What a register holds: after X, of the committed hit; at a candidate body's first
/// instruction, of the candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Meaning {
    /// The walk's committed node pointer, 0 when it enters the walk and a triangle's pointer
    /// after a commit (never 0, its type bit 2 clear): the query gives 1 on a hit, 0 on a
    /// miss. Read only by the committed-status test ([`status_test`]), which gives the same
    /// for both, and, where the site lists field loads, as an operand of address arithmetic
    /// that ends in listed loads ([`memory_check`]). A candidate's triangle pointer: 1.
    Hit,
    /// The instance's pointer: as [`Meaning::Hit`].
    Instance,
    /// The walk's iteration count, 0 when it enters the walk: 0 (the query has no cap). A
    /// candidate's: the instance's front-counter-clockwise bit, which a body XORs into a
    /// hit kind it is given before that bit ([`Meaning::HitKind`]): 0, since the query's
    /// front face already holds the instance's winding.
    Zero,
    /// The walk's t max, which each commit shortens to the committed t: the committed t on
    /// a hit, else the register's value at E.
    CommittedTOrEntry,
    /// A candidate's t.
    T,
    /// D3D12's hit kind, 0xFE for a front face and 0xFF for a back face (the console computes
    /// it from the denominator's sign and the instance's counter-clockwise flag, which the
    /// host's front face holds). Committed: the register's value at E on a miss. A
    /// candidate's may be the kind from the denominator's sign alone, where the body XORs
    /// the instance's flag in itself from a register that then has [`Meaning::Zero`].
    HitKind,
    /// The barycentrics, the console's I and J over the denominator: bary.x, bary.y.
    /// Committed: the register's value at E on a miss.
//~ ray tracing
    BaryI,
    BaryJ,
    /// Where the walk commits hits of one facing alone ([`Site::facing`]): the nearest t of the
    /// others it met, or the register's value at E where that is less.
    NearestOther,
}
//~ was
//    BaryI,
//    BaryJ,
//}
//~ end

impl Meaning {
    /// Whether the query reads the register's value at E (the value it keeps on a miss).
    fn reads_entry(self) -> bool {
//~ ray tracing
        matches!(
            self,
            Meaning::CommittedTOrEntry | Meaning::HitKind | Meaning::BaryI | Meaning::BaryJ | Meaning::NearestOther
        )
//~ was
//        matches!(self, Meaning::CommittedTOrEntry | Meaning::HitKind | Meaning::BaryI | Meaning::BaryJ)
//~ end
    }

    /// A node pointer: read only by the status test and address arithmetic.
    fn pointer(self) -> bool {
        matches!(self, Meaning::Hit | Meaning::Instance)
    }
}

/// A field of the console's structure a listed load reads, and what the query
/// gives for it: of the candidate inside a body, of the committed hit after X.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    /// Instance +48: InstanceID in bits 0-23. The mask in bits 24-31 has no ray-query
    /// getter: those bits are 0, and every use of the load must clear them.
    InstanceId,
    /// Instance +52: the contribution to the hit group index in bits 0-23. The instance
    /// flags in bits 24-31 likewise.
    Contribution,
    /// Instance +56 or +60: only a base for further listed loads; 0.
    Base,
    /// Instance +112: InstanceIndex.
    InstanceIndex,
    /// Triangle +48: GeometryIndex << 8. Bit 0 (the geometry's opaque flag on the console)
    /// is 0, and every use must clear it.
    Geometry,
    /// Triangle +52 or +56, chosen by the node pointer's kind (`& 7`): PrimitiveIndex (the
    /// query's hit is one triangle, whichever of a node's two the console's pointer named).
    Primitive,
//~ ray tracing
    /// Triangle +60: a byte for each triangle of the node, saying in which order the node keeps
    /// its corners (the console's builder may turn a triangle round). The host's copy keeps
    /// every triangle's corners in the order they were given: 0x04040404, that order for each
    /// (a turn is cyclic, so the facing is kept either way).
    TriangleWord60,
    /// Bottom level's header +60: how its positions are kept. 0x00FFFFFF: as floats, with no
    /// scale to undo, as the host's copy keeps them.
    BlasHeader60,
    /// Corner 0, 1 or 2 of the triangle, in the order it was given (a `global_load_dwordx3`
    /// of the node's positions): x, y, z as the bottom level's copy of its positions holds them
    /// ([`SLOT_POOL`]), read where the load was ([`Kind::Load`]).
    Vertex(u8),
    /// Instance +0, +16 or +32: row 0, 1 or 2 of the instance's object-to-world matrix (a
    /// `global_load_dwordx4`), from the query's getter at X' ([`MATRIX_REGS`]).
    ObjectToWorld(u8),
//~ end
}

/// Field registers per query ([`Field::slot`]).
pub(crate) const FIELD_REGS: u8 = 5;

impl Field {
    /// Its register among a query's field registers; `None`: a constant.
    pub(crate) fn slot(self) -> Option<u8> {
        match self {
            Field::InstanceId => Some(0),
            Field::Contribution => Some(1),
            Field::InstanceIndex => Some(2),
            Field::Geometry => Some(3),
            Field::Primitive => Some(4),
//~ ray tracing
            Field::Base | Field::TriangleWord60 | Field::BlasHeader60 | Field::Vertex(_) | Field::ObjectToWorld(_) => None,
        }
    }

    /// The dwords its load writes.
    pub(crate) fn dwords(self) -> u8 {
        match self {
            Field::Vertex(_) => 3,
            Field::ObjectToWorld(_) => 4,
            _ => 1,
        }
    }

    /// The load it is: `global_load_dword`, or of its [`Self::dwords`].
    fn load_name(self) -> &'static str {
        match self.dwords() {
            3 => "global_load_dwordx3",
            4 => "global_load_dwordx4",
            _ => "global_load_dword",
        }
    }

    /// What a field whose query gives a constant gives.
    pub(crate) fn constant(self) -> Option<u32> {
        match self {
            Field::Base => Some(0),
            Field::TriangleWord60 => Some(0x0404_0404),
            Field::BlasHeader60 => Some(0x00FF_FFFF),
            _ => None,
        }
    }

    /// Its code in a [`Kind::Load`].
    fn code(self) -> u32 {
        match self {
            Field::Vertex(k) => u32::from(k),
            Field::ObjectToWorld(k) => 0x10 + u32::from(k),
            _ => 0xFF,
        }
    }

    fn of_code(code: u32) -> Option<Field> {
        match code {
            0..=2 => Some(Field::Vertex(code as u8)),
            0x10..=0x12 => Some(Field::ObjectToWorld((code - 0x10) as u8)),
            _ => None,
        }
    }
//~ was
//            Field::Base => None,
//        }
//    }
//~ end

    /// The bits the query does not give, which no use of the load may keep.
    fn unknown(self) -> u32 {
        match self {
            Field::InstanceId | Field::Contribution => 0xFF00_0000,
            Field::Geometry => 1,
            _ => 0,
        }
    }
}

/// A candidate body: the title code the walk runs for a non-opaque candidate,
/// kept as it is inside a per-lane `Proceed` loop. Offsets are of instructions; a block is
/// split where one falls inside it.
#[derive(Debug)]
pub(crate) struct Body {
    /// The body's first instruction.
    pub c: usize,
    /// The instruction where the walk takes over again: the select that copies the
    /// candidate into the committed registers where the decision register holds the commit
    /// value. It and the walk after it go; a `CommitNonOpaqueTriangleHit` takes its place.
    pub j: usize,
    /// The decision register (a VGPR) and the values of it that commit.
    pub decision: u8,
    pub commit: Commit,
    /// The candidate registers the body reads, with their meanings.
    pub candidates: &'static [(u8, Meaning)],
//~ ray tracing
    /// The loads through the candidate pointers inside the body.
    pub loads: &'static [(usize, Field)],
    /// The walk's scalar registers the body reads: where the wave takes one instance at a
    /// time, its pointer and the words made from it.
    pub scalars: &'static [(u8, Scalar)],
    /// The body's first-lane reads and scalar loads, each lane's own on the host
    /// ([`own_lanes`]).
    pub own: &'static [usize],
}

/// What a walk's scalar register holds where a body starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scalar {
    /// The candidate's instance pointer: 1, as [`Meaning::Instance`].
    Pointer,
    /// A word that only goes into listed loads' addresses ([`pointer_uses`] holds the body to
    /// that): 0.
    Address,
}
//~ was
//    /// The loads through the candidate pointers inside the body.
//    pub loads: &'static [(usize, Field)],
//}
//~ end

/// Which values of a body's decision register commit the candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Commit {
    /// This value.
    Eq(u32),
    /// Any value but this one.
    Ne(u32),
}

/// The query's t min.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Tmin {
    Const(f32),
    /// A VGPR the walk does not write, which the walk's triangle test (the instruction at
    /// `test`, in W) compares t against: its value at E.
    Reg { reg: u8, test: usize },
}

/// One query site of a program.
#[derive(Debug)]
pub(crate) struct Site {
    pub entry: usize,
    pub exit: usize,
    /// The node test inside W the walk starts at (the top level's in the 32-bit form).
    pub test: usize,
    /// The 32-bit form: the bottom level's node test inside W. `None`: the 64-bit form, one
    /// node test for both levels.
    pub bottom: Option<usize>,
    /// The ray as the node test names it: t max, origin x y z, direction x y z (VGPRs).
    pub ray: [u8; 7],
    /// The `s_load_dwordx4` of the structure view.
//~ ray tracing
    pub view: usize,
    /// The program's first `s_load_dwordx4` of that same view (`view` itself, or an earlier
    /// load from the same place of the same table).
    pub same: usize,
//~ was
//    pub view: usize,
//~ end
    /// The loads of the structure's root pointer outside W.
    pub roots: &'static [usize],
//~ ray tracing
    pub flags: u32,
    pub mask: u32,
    /// Ray flags the title computes: a register the walk does not write, and the bits of its
    /// value at E that are flags beside [`Self::flags`].
    pub flags_of: Option<(Reg, u32)>,
    /// An instance mask the title computes: a register the walk does not write, whose value at
    /// E the walk ANDs with the instances' masks, as it does [`Self::mask`].
    pub mask_of: Option<Reg>,
    pub tmin: Tmin,
//~ was
//    pub flags: u32,
//    pub mask: u32,
//    pub tmin: Tmin,
//~ end
    pub outputs: &'static [(u8, Meaning)],
    /// The loads of committed fields after X. For a pair, those after both
    /// sites, listed with the first.
    pub loads: &'static [(usize, Field)],
    pub body: Option<Body>,
    /// The other site of a pair (its place in the program): the two write the same field
    /// registers, each under its own lanes.
//~ ray tracing
    pub pair: Option<usize>,
    /// A walk without a body that commits only the front faces (`true`) or the back faces,
    /// whatever the flags that cull and the opacity: its query takes every triangle as a
    /// candidate and commits those.
    pub facing: Option<bool>,
    /// A walk without a body that commits every candidate its flags leave, opaque or not.
    pub every: bool,
}
//~ was
//    pub pair: Option<usize>,
//}
//~ end

impl Site {
    /// Whether `r` is one of the listed outputs.
    fn output(&self, r: Reg) -> bool {
        self.meaning(r).is_some()
    }

    fn meaning(&self, r: Reg) -> Option<Meaning> {
        match r {
            Reg::V(v) => self.outputs.iter().find(|o| o.0 == v).map(|o| o.1),
            _ => None,
        }
    }

    /// Whether `r` is one of the body's candidate registers.
    fn candidate(&self, r: Reg) -> bool {
        match (r, &self.body) {
//~ ray tracing
            (Reg::V(v), Some(body)) => body.candidates.iter().any(|c| c.0 == v),
            (Reg::S(s), Some(body)) => body.scalars.iter().any(|c| c.0 == s),
            _ => false,
        }
    }

    /// A site without a body whose query gives more than the hit and its t: what
    /// [`Kind::Committed`] gives, written by its [`Kind::Query`].
    pub(crate) fn full(&self) -> bool {
        self.body.is_none()
            && (self.pair.is_some()
                || self.facing.is_some()
                || self.every
                || !self.loads.is_empty()
                || self.outputs.iter().any(|o| !matches!(o.1, Meaning::Hit | Meaning::Zero | Meaning::CommittedTOrEntry)))
    }
//~ was
//            (Reg::V(v), Some(body)) => body.candidates.iter().any(|c| c.0 == v),
//            _ => false,
//        }
//    }
//~ end

    /// The registers the query's trace reads besides EXEC: the ray and t min's register.
    fn ray_inputs(&self) -> Vec<Reg> {
        let mut regs: Vec<Reg> = self.ray.iter().map(|&r| Reg::V(r)).collect();
        if let Tmin::Reg { reg, .. } = self.tmin {
//~ ray tracing
            regs.push(Reg::V(reg));
        }
        regs.extend(self.flags_of.map(|f| f.0));
        regs.extend(self.mask_of);
        dedup(regs)
    }
//~ was
//            regs.push(Reg::V(reg));
//        }
//        dedup(regs)
//    }
//~ end

    /// The outputs whose value at E the query keeps on a miss.
    fn entry_outputs(&self) -> Vec<Reg> {
        self.outputs.iter().filter(|o| o.1.reads_entry()).map(|o| Reg::V(o.0)).collect()
    }

    /// Whether the query's committed t is an output.
    pub(crate) fn needs_t(&self) -> bool {
        self.outputs.iter().any(|o| o.1 == Meaning::CommittedTOrEntry)
    }

    /// The registers the query reads besides EXEC: the ray, t min's register, and the
    /// outputs whose value at E it gives on a miss.
    fn inputs(&self) -> Vec<Reg> {
        dedup(self.ray_inputs().into_iter().chain(self.entry_outputs()).collect())
    }
}

/// `regs` without repeats, in order.
fn dedup(regs: Vec<Reg>) -> Vec<Reg> {
    let mut out: Vec<Reg> = Vec::with_capacity(regs.len());
    for r in regs {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

struct Entry {
    hash: u64,
    sites: &'static [Site],
}

//~ ray tracing
mod find;
mod run;
#[cfg(test)]
mod tests;

/// The programs whose sites [`find`] has found in this run ([`found`]), in the order they were
/// met: each once, whichever thread comes first. Nothing a translation holds follows from the
/// order: a site is named by its program's hash and its place in the program ([`ordinal`]).
static FOUND: std::sync::RwLock<Vec<&'static Entry>> = std::sync::RwLock::new(Vec::new());

/// Programs the list above may hold (the title has 64 with a walk).
pub const PROGRAMS: usize = 256;

/// Whether walks are replaced by host ray queries: set once before the first translation
/// ([`trace_on_host`]).
static ON_HOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Has the walks of every program translated from now on replaced by host ray queries, where
/// [`plan`] lets them be; without it every program is translated with its walks. A translation
/// kept on disk tells the two apart ([`feed`]).
pub fn trace_on_host(on: bool) {
    ON_HOST.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether [`trace_on_host`] was asked for.
pub fn on_host() -> bool {
    ON_HOST.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the program in `container` walks structures, where walks are to be ray queries
/// ([`trace_on_host`]).
pub fn walker(container: &[u8]) -> bool {
    on_host()
        && crate::Container::parse(container)
            .and_then(|c| super::translated_program(&c))
            .is_ok_and(|p| walks(&p.code))
}

/// The programs found so far.
fn entries() -> Vec<&'static Entry> {
    FOUND.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The sites of the program with this hash, `p`, found in its code and kept for the run;
/// `None`: it has no walk. `Err`: what of a walk was not understood.
fn found(hash: u64, p: &Program) -> Option<Result<&'static Entry, String>> {
    if let Some(e) = entries().into_iter().find(|e| e.hash == hash) {
        return Some(Ok(e));
    }
    let sites = match find::find(p) {
        Ok(s) if s.is_empty() => return None,
        Ok(s) => s,
        Err(e) => return Some(Err(e)),
    };
    let mut all = FOUND.write().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = all.iter().find(|e| e.hash == hash) {
        return Some(Ok(*e));
    }
    if sites.len() > SITES || all.len() >= PROGRAMS || all.iter().any(|e| first_ordinal(e.hash) == first_ordinal(hash)) {
        return Some(Err("no room for its sites".into()));
    }
    let entry: &'static Entry = Box::leak(Box::new(Entry { hash, sites: sites.leak() }));
    all.push(entry);
    Some(Ok(entry))
}

/// The sites whose committed hits are read in one place with site `k`'s ([`Site::pair`]): a ring
/// from `k` back to it, only `k` where it names none. `None`: a ring that does not close.
fn ring(sites: &[Site], k: usize) -> Option<Vec<usize>> {
    let mut out = vec![k];
    let mut at = sites.get(k)?.pair;
    while let Some(next) = at.filter(|&n| n != k) {
        if out.contains(&next) {
            return None;
        }
        out.push(next);
        at = Some(sites.get(next)?.pair?);
    }
    Some(out)
}

/// Sites a program may have: the low byte of an [`ordinal`].
const SITES: usize = 256;

/// Whether `code` (a program's console code) holds a walk: a node test among its instructions.
pub fn walks(code: &[u8]) -> bool {
    // MIMG: opcodes 230 (`image_bvh_intersect_ray`) and 231 (`image_bvh64_intersect_ray`).
    // (a constant that looks like one only gives a program without a walk a key of its own)
    code.chunks_exact(4).any(|w| {
        let w = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        w >> 26 == 0x3C && matches!(w >> 18 & 0x7F | (w & 1) << 7, 230 | 231)
    })
}

//~ was
//const TABLE: &[Entry] = include!("sites/table.rs");
//
///// Programs in the table.
//pub const PROGRAMS: usize = TABLE.len();
//
//~ end
/// Host structure views a program may query: the root SRVs [`SLOT_RTAS`]`..+RTAS_VIEWS`.
pub const RTAS_VIEWS: u8 = 4;
/// The root SRV `t<SLOT_RTAS + k>` in `ROOT_CBV_SPACE`: the host top-level structure for the
/// structure view `k` of the program (`k` the place of a site's view load among the
/// distinct view loads of the program's sites, [`view_slot`]: sites that trace one view
/// share its slot), the one whose table slot and dword the user-data dword of kind
/// [`USER_RTAS`]` + k` names (the shader does not read the dword).
pub const SLOT_RTAS: u8 = 248;
/// The root UAV `u<SLOT_RT_COUNTS>`: four dwords per site at the site's ordinal in the table
/// times 4 ([`counter_site`]), where a site with a candidate body (diagnostics builds)
/// counts the lanes that traced, the candidates, the commits and the lanes that left with a
/// hit ([`has_body`]). A site without one counts nothing.
pub const SLOT_RT_COUNTS: u8 = 252;
/// Dwords of the [`SLOT_RT_COUNTS`] buffer.
//~ ray tracing
pub const RT_COUNTS: u32 = 4 * COUNTER_PLACES;
/// Sites with counters of their own: a site's place among them follows from its program's hash
/// and its place in the program ([`counter_place`]), so that a kept translation counts where
/// the next run looks. Two sites may share a place: their counts are then one.
const COUNTER_PLACES: u32 = 1024;
//~ was
//pub const RT_COUNTS: u32 = 4 * 64;
//~ end
//~ ray tracing
//~ was
///// Spare VGPRs per site with a candidate body ([`Synthetic::spares`]).
//pub(crate) const SPARES: u8 = 16;
//~ end
/// The samples of the committed hits, in the [`SLOT_RT_COUNTS`] buffer from this dword
/// (after the counters and the instance pass's misses): for each of the first
/// [`SAMPLE_SITES`] sites by ordinal, [`SITE_SAMPLES`] dwords: the count of lanes that left
/// a site with a candidate body with a hit, then up to [`SAMPLES_KEPT`] records of
/// [`SAMPLE_DWORDS`], the first such lanes since the host last read and cleared the count. A
/// record: origin x y z, direction x y z, t min, t max, then of the committed hit t,
/// instance index, instance ID, geometry index, primitive index, front face (1 or 0), then
/// two dwords 0 (a record is stored in fours).
pub const SAMPLES_AT: u32 = RT_COUNTS + 4;
pub const SAMPLE_SITES: u32 = 16;
pub const SAMPLE_DWORDS: u32 = 16;
pub const SAMPLES_KEPT: u32 = 16;
pub const SITE_SAMPLES: u32 = 1 + SAMPLES_KEPT * SAMPLE_DWORDS;
/// Dwords of the samples.
pub const SAMPLES: u32 = SAMPLE_SITES * SITE_SAMPLES;
/// `RootType::Other` code: see [`SLOT_RTAS`].
pub const USER_RTAS: u32 = 0x105;
//~ ray tracing
/// The root UAV `u<SLOT_POOL>` in `ROOT_CBV_SPACE`: the pool of the bottom levels' copies of
/// their triangles' positions (`larp-gpu` `rt`), read only. A copy: G, the geometries; then a
/// dword per geometry, its first triangle; then the triangles' count; then 36 bytes a
/// triangle (three corners of x, y, z).
pub const SLOT_POOL: u8 = 254;
/// The root UAV `u<SLOT_INSTANCES + k>`: the instance array of the top level bound for
/// structure view `k` ([`SLOT_RTAS`]): a dword an instance, by InstanceIndex, the pool offset of
/// the copy of the bottom level it names (`u32::MAX`: none).
pub const SLOT_INSTANCES: u8 = SLOT_RTAS;
/// `RootType::Other` code: the bytes of [`SLOT_POOL`] (0: no pool, nothing is read from it).
pub const USER_POSITIONS: u32 = 0x10B;
/// Committed field registers a query whose hit's object-to-world matrix is loaded has beyond
/// [`FIELD_REGS`]: the three rows, four dwords each ([`Field::ObjectToWorld`]).
pub(crate) const MATRIX_REGS: u8 = 12;
//~ end

//~ ray tracing
/// The place of the counters of the site with ordinal `n` in [`SLOT_RT_COUNTS`] (times 4), and
/// of its samples if below [`SAMPLE_SITES`].
pub fn counter_place(n: u32) -> u32 {
    ((n >> 8).wrapping_mul(0x9E37_79B1) >> 12).wrapping_add(n & 0xFF) % COUNTER_PLACES
}

/// The sites found so far of the program with this hash, for the host's report: each site's
/// ordinal and entry offset.
pub fn sites_of(hash: u64) -> Vec<(u32, usize)> {
    let first = first_ordinal(hash);
    entries()
        .into_iter()
        .filter(|e| e.hash == hash)
        .flat_map(|e| e.sites.iter().enumerate().map(move |(k, s)| (first + k as u32, s.entry)))
        .collect()
}
//~ was
///// Of the site with ordinal `n` (its counters' place), for the host's report: the program's
///// hash, the site's place among the program's sites, the program's number of sites, and the
///// site's entry offset.
//pub fn counter_site(n: usize) -> Option<(u64, usize, usize, usize)> {
//    TABLE
//        .iter()
//        .flat_map(|e| e.sites.iter().enumerate().map(move |(k, s)| (e.hash, k, e.sites.len(), s.entry)))
//        .nth(n)
//}
//~ end

/// Whether the site with ordinal `n` has a candidate body: only such a site has counters and
/// samples in [`SLOT_RT_COUNTS`].
pub fn has_body(n: usize) -> bool {
    site(n as u32).is_some_and(|s| s.body.is_some())
}

//~ ray tracing
/// The program with the site of ordinal `n`.
fn program_of(n: u32) -> Option<&'static Entry> {
    let all = FOUND.read().unwrap_or_else(|e| e.into_inner());
    all.iter().copied().find(|e| first_ordinal(e.hash) == n & !0xFF)
}

/// The site with ordinal `n`.
pub(crate) fn site(n: u32) -> Option<&'static Site> {
    program_of(n)?.sites.get(n as usize & 0xFF)
}

/// The structure view of the site with ordinal `n`: the place of its view load among the
/// distinct view loads of its program's sites, in their order ([`SLOT_RTAS`]).
pub fn view_slot(n: u32) -> Option<u32> {
    let e = program_of(n)?;
    let view = e.sites.get(n as usize & 0xFF)?.same;
    program_views(e.sites).iter().position(|&v| v == view).map(|k| k as u32)
}

/// Whether the committed hit of the site with ordinal `n` (that of its ring: its sites share
/// their registers) has its object-to-world matrix in registers ([`MATRIX_REGS`]): whether a
/// listed load after it reads a row.
pub(crate) fn rows(n: u32) -> bool {
    let Some(e) = program_of(n) else { return false };
    let k = n as usize & 0xFF;
    ring_loads_rows(e.sites, k)
}

/// [`rows`] of site `k` of `sites`.
fn ring_loads_rows(sites: &[Site], k: usize) -> bool {
    ring(sites, k)
        .unwrap_or_else(|| vec![k])
        .iter()
        .any(|&m| sites.get(m).is_some_and(|s| s.loads.iter().any(|l| matches!(l.1, Field::ObjectToWorld(_)))))
}
//~ was
///// Sites in the table, all programs.
//pub fn sites_listed() -> usize {
//    TABLE.iter().map(|e| e.sites.len()).sum()
//}
//
///// Whether the program with this hash (as logs name it) has sites in the table.
//pub fn listed(hash: u64) -> bool {
//    TABLE.iter().any(|e| e.hash == hash)
//}
//
///// Whether the program with this hash has a site with a candidate body: its translation
///// counts in diagnostics builds ([`counted`]).
//pub fn has_bodies(hash: u64) -> bool {
//    TABLE.iter().any(|e| e.hash == hash && e.sites.iter().any(|s| s.body.is_some()))
//}
//
///// The place in the table (below [`PROGRAMS`]) of the program with this hash.
//pub fn program(hash: u64) -> Option<usize> {
//    TABLE.iter().position(|e| e.hash == hash)
//}
//
///// The hash of the program at place `k` in the table.
//pub fn program_hash(k: usize) -> Option<u64> {
//    TABLE.get(k).map(|e| e.hash)
//}
//
///// The site with ordinal `n`.
//pub(crate) fn site(n: u32) -> Option<&'static Site> {
//    TABLE.iter().flat_map(|e| e.sites.iter()).nth(n as usize)
//}
//
///// The structure view of the site with ordinal `n`: the place of its view load among the
///// distinct view loads of its program's sites, in table order ([`SLOT_RTAS`]).
//pub fn view_slot(n: u32) -> Option<u32> {
//    let mut first = 0;
//    for e in TABLE {
//        let len = e.sites.len() as u32;
//        if n < first + len {
//            let views = program_views(e.sites);
//            return views.iter().position(|&v| v == e.sites[(n - first) as usize].view).map(|k| k as u32);
//        }
//        first += len;
//    }
//    None
//}
//~ end

/// The distinct view loads of a program's sites, in table order.
fn program_views(sites: &[Site]) -> Vec<usize> {
    let mut views: Vec<usize> = Vec::new();
    for s in sites {
//~ ray tracing
        if !views.contains(&s.same) {
            views.push(s.same);
        }
//~ was
//        if !views.contains(&s.view) {
//            views.push(s.view);
//        }
//~ end
    }
    views
}

/// Whether root SRV `slot` is one of the host structures ([`SLOT_RTAS`]).
pub fn is_rtas_slot(slot: u8) -> bool {
    (SLOT_RTAS..SLOT_RTAS + RTAS_VIEWS).contains(&slot)
}

//~ ray tracing
/// The ordinal of the first site of the program with this hash: from the hash alone, so that
/// it is the same in every run and on every thread ([`found`] refuses a second program with
/// the same one).
fn first_ordinal(hash: u64) -> u32 {
    ((hash >> 40) as u32) << 8
}

/// Of [`crate::emit::rules_for`]: for a program with a walk, where walks are replaced
/// ([`trace_on_host`]), the sources that find its sites and make its queries (what they find
/// follows from them and the program's code, which the key has anyway). A program without a
/// walk, and every program where walks are kept, has the key it had before there was any of
/// this. Whether the program is such a one.
pub(super) fn feed(code: &[u8], f: &mut super::by_hash::Feed) -> bool {
    if !on_host() || !walks(code) {
        return false;
    }
    static SOURCES: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    let sources = SOURCES.get_or_init(|| {
        let mut hash = blake3::Hasher::new();
        for source in [
            include_str!("sites.rs"),
            include_str!("sites/find.rs"),
            include_str!("sites/run.rs"),
            include_str!("rayquery.rs"),
            include_str!("mod.rs"),
            include_str!("by_hash.rs"),
            include_str!("../resource.rs"),
        ] {
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        *hash.finalize().as_bytes()
    });
    f.u64(8);
    f.list(sources, |f, &b| f.u8(b));
    true
}

//~ was
///// The ordinal of the first site of the program with this hash.
//fn first_ordinal(hash: u64) -> u32 {
//    TABLE.iter().take_while(|e| e.hash != hash).map(|e| e.sites.len() as u32).sum()
//}
//
///// Of [`crate::emit::rules_for`]: the sites of the program with this hash as [`plan`] finds
///// them, every field, and in diagnostics builds the ordinal of its first site, which places
///// its counters and samples in the translation ([`SLOT_RT_COUNTS`]) and follows from the
///// entries before it (a release build reads an ordinal only to find the site again). Whether the
///// program is listed.
//pub(super) fn feed(hash: u64, f: &mut super::by_hash::Feed) -> bool {
//    let Some(Entry { hash: _, sites }) = TABLE.iter().find(|e| e.hash == hash) else {
//        return false;
//    };
//    f.u64(7);
//    f.list(sites, feed_site);
//    if counted() {
//        f.u32(first_ordinal(hash));
//    }
//    true
//}
//
//~ end
//~ ray tracing
//~ was
//fn feed_site(f: &mut super::by_hash::Feed, s: &Site) {
//    let Site { entry, exit, test, bottom, ray, view, roots, flags, mask, tmin, outputs, loads, body, pair } = s;
//    let at = |f: &mut super::by_hash::Feed, at: &Option<usize>| match at {
//        None => f.u64(0),
//        Some(at) => {
//            f.u64(1);
//            f.usize(*at);
//        }
//    };
//    let meaning = |m: Meaning| match m {
//        Meaning::Hit => 0,
//        Meaning::Instance => 1,
//        Meaning::Zero => 2,
//        Meaning::CommittedTOrEntry => 3,
//        Meaning::T => 4,
//        Meaning::HitKind => 5,
//        Meaning::BaryI => 6,
//        Meaning::BaryJ => 7,
//    };
//    let field = |x: Field| match x {
//        Field::InstanceId => 0,
//        Field::Contribution => 1,
//        Field::Base => 2,
//        Field::InstanceIndex => 3,
//        Field::Geometry => 4,
//        Field::Primitive => 5,
//    };
//    f.usize(*entry);
//    f.usize(*exit);
//    f.usize(*test);
//    at(f, bottom);
//    f.list(ray, |f, &r| f.u8(r));
//    f.usize(*view);
//    f.list(roots, |f, &r| f.usize(r));
//    f.u32(*flags);
//    f.u32(*mask);
//    match *tmin {
//        Tmin::Const(t) => {
//            f.u64(0);
//            f.u32(t.to_bits());
//        }
//        Tmin::Reg { reg, test } => {
//            f.u64(1);
//            f.u8(reg);
//            f.usize(test);
//        }
//    }
//    f.list(outputs, |f, &(r, m)| {
//        f.u8(r);
//        f.u64(meaning(m));
//    });
//    f.list(loads, |f, &(at, x)| {
//        f.usize(at);
//        f.u64(field(x));
//    });
//    match body {
//        None => f.u64(0),
//        Some(Body { c, j, decision, commit, candidates, loads }) => {
//            f.u64(1);
//            f.usize(*c);
//            f.usize(*j);
//            f.u8(*decision);
//            match *commit {
//                Commit::Eq(v) => {
//                    f.u64(0);
//                    f.u32(v);
//                }
//                Commit::Ne(v) => {
//                    f.u64(1);
//                    f.u32(v);
//                }
//            }
//            f.list(candidates, |f, &(r, m)| {
//                f.u8(r);
//                f.u64(meaning(m));
//            });
//            f.list(loads, |f, &(at, x)| {
//                f.usize(at);
//                f.u64(field(x));
//            });
//        }
//    }
//    at(f, pair);
//}
//
//~ end
/// What a synthetic instruction does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The query, at E: writes the outputs (lanes in EXEC).
    Query,
    /// At the program's start (a site with a candidate body): the spare registers 0 in
    /// every lane.
    Init,
    /// A site with a candidate body, at E: allocates the query and traces the ray in the
    /// lanes in EXEC whose ray is valid; writes nothing.
    Trace,
    /// At the loop head P: the proceed flag ([`PROCEED`]) 1 where the query has a
    /// candidate (only in lanes that traced), else 0, in every lane.
    Proceed,
    /// At P', the edge into the body: the candidate registers and the candidate's field
    /// registers ([`CANDIDATE_FIELDS`]).
    Candidate,
    /// At J: `CommitNonOpaqueTriangleHit` where the decision register holds the commit
    /// value, under J's guard.
    Commit,
    /// At X', the edge out of the loop to X: the committed outputs and the committed
    /// field registers (from [`Synthetic::fields`]).
    Committed,
//~ ray tracing
    /// A listed load of the committed hit's of more than one dword ([`Field::Vertex`],
    /// [`Field::ObjectToWorld`]), where the load was: its registers from the committed field
    /// registers (a corner through the positions' pool), under its guard ([`Synthetic::load`]).
    Load,
//~ end
}

/// The `v_nop` word and the mark after it: an instruction of ours, never decoded from code.
const VNOP: u32 = 0x7E00_0000;
const MARK: u32 = 0x5254_4851;

/// A site with a candidate body, among its spare registers: the proceed flag, then the
/// candidate's field registers, then the committed hit's ([`Field::slot`] order).
pub(crate) const PROCEED: u8 = 0;
pub(crate) const CANDIDATE_FIELDS: u8 = 1;
pub(crate) const COMMITTED_FIELDS: u8 = CANDIDATE_FIELDS + FIELD_REGS;

/// A synthetic instruction ([`Kind`]) of site `site` (ordinal), with the first of its spare
/// registers ([`Synthetic::spares`]) and the first of the committed field registers it
/// writes (its own, or for the second site of a pair the first site's).
//~ ray tracing
#[derive(Debug, Clone, Copy)]
pub(crate) struct Synthetic {
    pub kind: Kind,
    pub site: u32,
    pub spare: u8,
    pub fields: u8,
    /// A [`Kind::Load`]'s field and the first register it writes.
    pub load: Option<(Field, u8)>,
}

const KINDS: [Kind; 8] = [
    Kind::Query,
    Kind::Init,
    Kind::Trace,
    Kind::Proceed,
    Kind::Candidate,
    Kind::Commit,
    Kind::Committed,
    Kind::Load,
];

impl Synthetic {
    /// The synthetic instruction `inst` is, if it is one.
    pub(crate) fn of(inst: &Instruction) -> Option<Synthetic> {
        let w = &inst.words;
        if !matches!(w.len(), 6 | 8) || w[0] != VNOP || w[1] != MARK {
            return None;
        }
        let kind = *KINDS.get(w[2] as usize)?;
        let load = match w.len() {
            8 => Some((Field::of_code(w[6])?, w[7] as u8)),
            _ => None,
        };
        if (kind == Kind::Load) != load.is_some() {
            return None;
        }
        Some(Synthetic { kind, site: w[3], spare: w[4] as u8, fields: w[5] as u8, load })
    }

    fn machine(self, offset: usize) -> Instruction {
        let kind = KINDS.iter().position(|&k| k == self.kind).expect("listed") as u32;
        let mut words = vec![VNOP, MARK, kind, self.site, u32::from(self.spare), u32::from(self.fields)];
        if let Some((field, dst)) = self.load {
            words.extend([field.code(), u32::from(dst)]);
        }
        Instruction { offset, encoding: Encoding::Vop1, opcode: 0, words }
    }

    /// The registers of the committed object-to-world matrix ([`MATRIX_REGS`], after the
    /// committed field registers), where the site's ring loads it ([`rows`]).
    pub(crate) fn matrix(self) -> Vec<Reg> {
        if !rows(self.site) {
            return Vec::new();
        }
        (0..MATRIX_REGS).map(|k| Reg::V(self.fields + FIELD_REGS + k)).collect()
    }

    /// What a [`Kind::Load`] reads of the committed field registers: InstanceIndex, the
    /// geometry's word and PrimitiveIndex for a corner, the row's four for a row.
    pub(crate) fn load_reads(self) -> Vec<Reg> {
        match self.load {
            Some((Field::Vertex(_), _)) => [2, 3, 4].map(|k| Reg::V(self.fields + k)).to_vec(),
            Some((Field::ObjectToWorld(r), _)) => {
                (0..4).map(|k| Reg::V(self.fields + FIELD_REGS + 4 * r + k)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The registers a [`Kind::Load`] writes.
    pub(crate) fn load_writes(self) -> Vec<Reg> {
        match self.load {
            Some((field, dst)) => (0..field.dwords()).map(|k| Reg::V(dst + k)).collect(),
            None => Vec::new(),
        }
    }
//~ was
//#[derive(Debug, Clone, Copy)]
//pub(crate) struct Synthetic {
//    pub kind: Kind,
//    pub site: u32,
//    pub spare: u8,
//    pub fields: u8,
//}
//
//const KINDS: [Kind; 7] = [
//    Kind::Query,
//    Kind::Init,
//    Kind::Trace,
//    Kind::Proceed,
//    Kind::Candidate,
//    Kind::Commit,
//    Kind::Committed,
//];
//
//impl Synthetic {
//    /// The synthetic instruction `inst` is, if it is one.
//    pub(crate) fn of(inst: &Instruction) -> Option<Synthetic> {
//        let w = &inst.words;
//        if w.len() != 6 || w[0] != VNOP || w[1] != MARK {
//            return None;
//        }
//        let kind = *KINDS.get(w[2] as usize)?;
//        Some(Synthetic { kind, site: w[3], spare: w[4] as u8, fields: w[5] as u8 })
//    }
//
//    fn machine(self, offset: usize) -> Instruction {
//        let kind = KINDS.iter().position(|&k| k == self.kind).expect("listed") as u32;
//        Instruction {
//            offset,
//            encoding: Encoding::Vop1,
//            opcode: 0,
//            words: vec![VNOP, MARK, kind, self.site, u32::from(self.spare), u32::from(self.fields)],
//        }
//    }
//~ end

    /// The proceed flag of a site with a candidate body.
    pub(crate) fn proceed(self) -> Reg {
        Reg::V(self.spare + PROCEED)
    }

    /// The candidate's field registers.
    pub(crate) fn candidate_fields(self) -> Vec<Reg> {
        (0..FIELD_REGS).map(|k| Reg::V(self.spare + CANDIDATE_FIELDS + k)).collect()
    }

    /// The committed hit's field registers.
//~ ray tracing
    /// (With the matrix's, [`Self::matrix`], where they are.)
    pub(crate) fn committed_fields(self) -> Vec<Reg> {
        (0..FIELD_REGS).map(|k| Reg::V(self.fields + k)).chain(self.matrix()).collect()
    }
//~ was
//    pub(crate) fn committed_fields(self) -> Vec<Reg> {
//        (0..FIELD_REGS).map(|k| Reg::V(self.fields + k)).collect()
//    }
//~ end

//~ ray tracing
    /// The registers it has beyond the program's own: the proceed flag and the candidate's
    /// fields ([`PROCEED`], [`CANDIDATE_FIELDS`]: one set for every site of the program, whose
    /// loops are never one in another), then the committed hit's.
    pub(crate) fn spares(self) -> Vec<Reg> {
        (0..COMMITTED_FIELDS).map(|k| Reg::V(self.spare + k)).chain(self.committed_fields()).collect()
    }
//~ was
//    /// The spare registers ([`SPARES`] from [`Self::spare`]): the proceed flag and the
//    /// candidate's fields ([`PROCEED`], [`CANDIDATE_FIELDS`]), then the committed hit's.
//    fn spares(self) -> Vec<Reg> {
//        (0..SPARES).map(|k| Reg::V(self.spare + k)).collect()
//    }
//~ end

    /// Registers read and written (the IR's effects; a VGPR written is read too, for the
    /// lanes that keep it).
    pub(crate) fn effects(self, lanes: u8) -> (Vec<Reg>, Vec<Reg>) {
        let Some(site) = site(self.site) else { return (Vec::new(), Vec::new()) };
        let outputs: Vec<Reg> = site.outputs.iter().map(|o| Reg::V(o.0)).collect();
        let spares = self.spares();
        let candidates: Vec<Reg> = site
            .body
            .iter()
            .flat_map(|b| b.candidates.iter().map(|c| Reg::V(c.0)))
            .chain(self.candidate_fields())
            .collect();
        let committed: Vec<Reg> = outputs.iter().copied().chain(self.committed_fields()).collect();
        let reads_and = |w: &[Reg]| -> Vec<Reg> { self.operand_reads(lanes).into_iter().chain(w.iter().copied()).collect() };
        let (reads, writes) = match self.kind {
//~ ray tracing
            Kind::Query if site.full() => (reads_and(&committed), committed),
            Kind::Query => (self.operand_reads(lanes).into_iter().chain(outputs.clone()).collect(), outputs),
//~ was
//            Kind::Query => (self.operand_reads(lanes).into_iter().chain(outputs.clone()).collect(), outputs),
//~ end
            // (at the program's start, in every lane: nothing to keep)
            Kind::Init => (Vec::new(), spares),
            Kind::Trace | Kind::Commit => (self.operand_reads(lanes), Vec::new()),
            Kind::Proceed => (reads_and(&[self.proceed()]), vec![self.proceed()]),
            Kind::Candidate => (reads_and(&candidates), candidates),
            Kind::Committed => (reads_and(&committed), committed),
//~ ray tracing
            Kind::Load => {
                let writes = self.load_writes();
                (reads_and(&writes), writes)
            }
//~ end
        };
        (dedup(reads), writes)
    }

    /// [`crate::ir::operand_reads`]: its reads without the old value of a register it
    /// only writes.
    pub(crate) fn operand_reads(self, lanes: u8) -> Vec<Reg> {
        let Some(site) = site(self.site) else { return Vec::new() };
        let exec = (0..lanes).map(|i| Reg::S(EXEC + i));
        match self.kind {
            Kind::Query => dedup(site.inputs().into_iter().chain(exec).collect()),
            Kind::Init => Vec::new(),
            Kind::Trace => dedup(site.ray_inputs().into_iter().chain(exec).collect()),
            Kind::Proceed | Kind::Candidate => exec.collect(),
            Kind::Commit => {
                let decision = site.body.as_ref().map(|b| Reg::V(b.decision));
                dedup(decision.into_iter().chain(exec).collect())
            }
            Kind::Committed => dedup(site.entry_outputs().into_iter().chain(exec).collect()),
//~ ray tracing
            Kind::Load => dedup(self.load_reads().into_iter().chain(exec).collect()),
//~ end
        }
    }

    fn inst(self, offset: usize, wave64: bool) -> Inst {
        let machine = self.machine(offset);
        let fields = machine.fields(wave64);
        let (reads, writes) = self.effects(1 + u8::from(wave64));
        Inst {
            machine,
            fields,
            reads: reads.into_iter().map(|r| (r, crate::ir::NONE)).collect(),
            writes: writes.into_iter().map(|r| (r, crate::ir::NONE)).collect(),
        }
    }
}

/// One site as [`plan`] verified it.
#[derive(Debug)]
struct Planned {
    ordinal: u32,
    site: &'static Site,
    /// The first of its spare registers.
    spare: u8,
    /// The first committed field register it writes: its own, or for the second site of a
    /// pair the first site's.
    fields: u8,
    /// Its E and X blocks and its body, in the program as decoded.
    e: usize,
    x: usize,
    body: Option<Range>,
    /// The scalar register that keeps VCC from E to X' ([`vcc_keeper`]).
    vcc: Option<u8>,
}

impl Planned {
//~ ray tracing
    fn synthetic(&self, kind: Kind) -> Synthetic {
        Synthetic { kind, site: self.ordinal, spare: self.spare, fields: self.fields, load: None }
    }
//~ was
//    fn synthetic(&self, kind: Kind) -> Synthetic {
//        Synthetic { kind, site: self.ordinal, spare: self.spare, fields: self.fields }
//    }
//~ end
}

/// What [`plan`] verified: the sites to substitute.
#[derive(Debug)]
pub(crate) struct Plan {
    sites: Vec<Planned>,
}

impl Plan {
    /// Sites substituted.
    pub(crate) fn len(&self) -> usize {
        self.sites.len()
    }

    /// How the sites are substituted, for the log line.
    fn mode(&self) -> &'static str {
        if counted() && self.sites.iter().any(|s| s.site.body.is_some()) {
            "in place of the walks (with candidate bodies; counted)"
        } else {
            "in place of the walks"
        }
    }
}

/// The sites of the program with this hash, checked against `p` (the program as decoded,
/// without substitution, whose resources `native` describes): `None` when the program is not
/// listed; otherwise the plan, or the name of the first check that failed.
pub(crate) fn plan(hash: u64, native: &crate::NativeProgram, p: &Program) -> Option<Result<Plan, String>> {
//~ ray tracing
    if !on_host() || p.blocks.iter().all(|b| b.insts.iter().all(|i| !i.name().starts_with("image_bvh"))) {
        return None;
    }
    Some(found(hash, p)?.and_then(|entry| check_all(entry, native, p)))
//~ was
//    let entry = TABLE.iter().find(|e| e.hash == hash)?;
//    Some(check_all(entry, native, p))
//~ end
}

/// A body's instructions in the program as built: from C (block, index) up to J, which is
/// not one of them.
#[derive(Debug, Clone)]
struct Range {
    c: (usize, usize),
    j: (usize, usize),
    /// The blocks holding body instructions (C's and J's among them).
    blocks: Vec<bool>,
}

impl Range {
    fn contains(&self, b: usize, i: usize) -> bool {
        self.blocks[b] && (b != self.c.0 || i >= self.c.1) && (b != self.j.0 || i < self.j.1)
    }

    /// Whether the phis of block `b` are the body's: C's block is entered from the walk.
    fn phis(&self, b: usize) -> bool {
        self.blocks[b] && b != self.c.0
    }
}

/// A site in the program as built: its E and X blocks, and its body's instructions.
struct End<'a> {
    e: usize,
    x: usize,
    site: &'a Site,
    body: Option<Range>,
    /// The substitution keeps VCC around the loop ([`vcc_keeper`]).
    vcc_kept: bool,
}

fn check_all(entry: &Entry, native: &crate::NativeProgram, p: &Program) -> Result<Plan, String> {
    if p.wave64 {
        return Err("a wave64 program (the sites are read for wave32)".into());
    }
    let first = first_ordinal(entry.hash);
    // Spare VGPRs: above every register the program names.
//~ ray tracing
    let spare = p.vgprs.max(highest_vgpr(p).map_or(0, |v| u16::from(v) + 1));
    let mut free = spare + u16::from(COMMITTED_FIELDS);
    if free > 256 {
        return Err("no spare VGPR for the queries".into());
    }
//~ was
//    let mut spare = p.vgprs.max(highest_vgpr(p).map_or(0, |v| u16::from(v) + 1));
//~ end
    let st = crate::structure::structure(p).map_err(|e| format!("structurisation: {e}"))?;
    // The resources as the program translates with its walks (its per-lane loops proven
    // there are lowered as one pass). Untracked, none is taken as proven.
//~ ray tracing
    let mut res = crate::resource::track(p, &native.layout, native.stage, Some(&st)).ok();
//~ was
//    let res = crate::resource::track(p, &native.layout, native.stage, Some(&st)).ok();
//~ end
    let mut sites: Vec<Planned> = Vec::new();
    let mut walks: Vec<Vec<bool>> = Vec::new();
    let mut ranges: Vec<Option<Range>> = Vec::new();
    for (k, site) in entry.sites.iter().enumerate() {
        let at = |why: String| format!("site {k} (E {:#x}): {why}", site.entry);
        let w = check_site(site, p).map_err(at)?;
        meanings_check(site).map_err(at)?;
//~ ray tracing
        // (a ring of any length: each site names the next, the last the first)
        if site.pair == Some(k) || site.pair.is_some() && !ring(entry.sites, k).is_some_and(|r| r.len() > 1) {
            return Err(at("pair: the other sites do not lead back to this one".into()));
        }
//~ was
//        if let Some(m) = site.pair
//            && (m == k || entry.sites.get(m).is_none_or(|o| o.pair != Some(k)))
//        {
//            return Err(at("pair: the other site does not name this one".into()));
//        }
//~ end
        let range = match &site.body {
//~ ray tracing
            Some(body) => Some(check_body(site, body, p, &w).map_err(at)?),
            None => None,
        };
        if let Some(body) = site.body.as_ref().filter(|b| !b.own.is_empty()) {
            let res = res.as_mut().ok_or_else(|| at("body: first-lane reads in a program whose resources are not known".into()))?;
            own_reads(body, p, range.as_ref().expect("a body's"), &mut res.waterfall);
        }
//~ was
//            Some(body) => Some(check_body(site, body, p, &w).map_err(at)?),
//            None => None,
//        };
//~ end
        let vcc = match &range {
            Some(r) => vcc_keeper(p, &w, r).map_err(at)?,
            None => None,
        };
        walks.push(w);
        ranges.push(range.clone());
//~ ray tracing
//~ was
//        if site.body.is_some() && spare + u16::from(SPARES) > 256 {
//~ end
//~ ray tracing
//~ was
//            return Err("no spare VGPR for the queries".into());
//        }
//~ end
//~ ray tracing
        // (a site whose query gives no field has no register for one)
        let fields = match ring(entry.sites, k).and_then(|r| r.into_iter().min()) {
            Some(m) if m < k => sites[m].fields,
            _ if site.body.is_none() && !site.full() => 0,
            // (fields no load reads: the candidate's registers, which hold nothing past a loop)
            _ if ring(entry.sites, k).is_some_and(|r| r.iter().all(|&m| entry.sites[m].loads.is_empty())) => {
                spare as u8 + CANDIDATE_FIELDS
            }
            _ => {
                let first = free;
                free += u16::from(FIELD_REGS);
                // (and the matrix's, where a load after the ring reads a row)
                if ring_loads_rows(entry.sites, k) {
                    free += u16::from(MATRIX_REGS);
                }
                if free > 256 {
                    return Err("no spare VGPR for the queries".into());
                }
                first as u8
            }
        };
//~ was
//        let fields = match site.pair {
//            Some(m) if m < k => sites[m].fields,
//            _ => spare as u8 + COMMITTED_FIELDS,
//        };
//~ end
        let (e, x) = (block_at(p, site.entry).unwrap_or(0), block_at(p, site.exit).unwrap_or(0));
        sites.push(Planned {
            ordinal: first + k as u32,
            site,
            spare: spare as u8,
            fields,
            e,
            x,
            body: range,
            vcc,
        });
//~ ray tracing
    }
//~ was
//        spare += u16::from(SPARES);
//    }
//~ end
    // Two sites must not share blocks.
    for a in 0..walks.len() {
        for b in a + 1..walks.len() {
            if walks[a].iter().zip(&walks[b]).any(|(x, y)| *x && *y) {
                return Err(format!("sites {a} and {b}: the walks overlap"));
            }
        }
    }
    let ends: Vec<End> = entry
        .sites
        .iter()
        .zip(&ranges)
        .zip(&sites)
        .map(|((site, body), planned)| End {
            e: block_at(p, site.entry).unwrap_or(0),
            x: block_at(p, site.exit).unwrap_or(0),
            site,
            body: body.clone(),
            vcc_kept: planned.vcc.is_some(),
        })
        .collect();
    // EXEC at X as the query leaves it.
    for (k, (w, end)) in walks.iter().zip(&ends).enumerate() {
        if !exec_kept(p, w, end.e, end.x) {
            return Err(format!(
                "site {k} (E {:#x}): EXEC at X: X does not set it and the walk may leave it other than at E",
                end.site.entry
            ));
        }
    }
    if program_views(entry.sites).len() > usize::from(RTAS_VIEWS) {
        return Err(format!("more structure views than the {RTAS_VIEWS} structure slots"));
    }
    let mut lanes = Lanes::new(p, &st, res.as_ref())?;
    lanes.set_walks(&walks);
//~ ray tracing
    // (the tests of a triangle pointer's kind that hold the same for every triangle)
    lanes.settle(&kind_masks(p, entry.sites, &walks, &ranges));
//~ end
    let checked = lane_checks(entry, p, &mut lanes, &walks, &ends, &ranges);
    // (a condition built after the table of nodes filled up is wrong, and may have let a
    // check pass or fail)
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    checked?;
    Ok(Plan { sites })
}

/// The checks made on the lane conditions of `lanes`: check 4, the reads of the node pointers
/// a walk leaves, and [`memory_check`].
fn lane_checks(
    entry: &Entry,
    p: &Program,
    lanes: &mut Lanes,
    walks: &[Vec<bool>],
    ends: &[End],
    ranges: &[Option<Range>],
) -> Result<(), String> {
    // 4. What a walk defines (in a site with a body: its part outside the body) and a lane
    // may read after its X, with every walk a query: only its listed outputs; and what such
    // a walk defines and its body reads: only the candidate registers.
    // EXEC at X is the query's (checked above).
    // The code kept outside the walks runs on the substituted program, where the walks'
    // conditions no longer exist: its guards must not name them ([`Lanes::set_walks`] takes
    // them out of its reach).
    for b in 0..p.blocks.len() {
        if lanes.walk_of[b].is_some() || lanes.index[b] == usize::MAX {
            continue;
        }
        for i in 0..p.blocks[b].insts.len() {
            if let Some(g) = lanes.guards[b][i]
                && lanes.forget_walks(g) != g
            {
                return Err(format!(
                    "the code at {:#x} outside the walks runs under a condition a walk makes",
                    p.blocks[b].insts[i].machine.offset
                ));
            }
        }
    }
//~ ray tracing
    // (of the registers, those a walk writes)
    let theirs: HashSet<Reg> =
        walks.iter().zip(ends).flat_map(|(w, end)| walk_defs(p, w, end.body.as_ref(), end.vcc_kept)).collect();
    let (live, at_c) = lane_live_in(p, lanes, ends, &|_, r| !theirs.contains(&r))?;
//~ was
//    let (live, at_c) = lane_live_in(p, lanes, ends, &|_, _| false)?;
//~ end
    for (k, (w, end)) in walks.iter().zip(ends).enumerate() {
        let defined = walk_defs(p, w, end.body.as_ref(), end.vcc_kept);
        let x = x_reach(lanes, k, end.x);
        let read = live[end.x].iter().find(|(r, reads)| {
            **r != Reg::S(EXEC) && defined.contains(r) && !end.site.output(**r) && may_read(lanes, x, reads)
        });
//~ ray tracing
        if let Some((r, reads)) = read {
            let at: Vec<String> = reads.keys().take(3).map(|&b| p.blocks.get(b).map_or("any lane".into(), |b| format!("{:#x}", b.offset))).collect();
            return Err(format!(
                "site {k} (E {:#x}): live out: {r:?}, which the walk defines, may be read after X and is not listed (in {})",
                end.site.entry,
                at.join(", ")
            ));
        }
//~ was
//        if let Some((r, _)) = read {
//            return Err(format!(
//                "site {k} (E {:#x}): live out: {r:?}, which the walk defines, may be read after X and is not listed",
//                end.site.entry
//            ));
//        }
//~ end
        if let Some(range) = &end.body {
            let into = |r: &Reg, reads: &Reads| {
                *r != Reg::S(EXEC)
                    && defined.contains(r)
//~ ray tracing
                    && !end.site.candidate(*r)
                    // (the search ends at the first commit, so a body that runs finds a committed
                    // register as it was at E, and the loop writes it only after)
                    && !(end.site.output(*r) && end.site.flags & ACCEPT_FIRST_HIT_AND_END_SEARCH != 0)
//~ was
//                    && !end.site.candidate(*r)
//~ end
                    && reads.keys().any(|&b| b == ANYWHERE || range.blocks[b])
            };
            if let Some(r) = at_c[k].iter().find(|(r, reads)| into(r, reads)).map(|(r, _)| r) {
                return Err(format!(
                    "site {k} (E {:#x}): live into the body: {r:?}, which the walk defines, is read in the body and is not a candidate register",
                    end.site.entry
                ));
            }
        }
    }
    // A node pointer a walk leaves is read after X only by the committed-status test
    // and, in a program that lists field loads, by address arithmetic ([`memory_check`]
    // follows where that goes).
//~ ray tracing
    // (in any program: where none is listed, what the arithmetic makes may only end in the test)
//~ was
//    let fields = entry.sites.iter().any(|s| !s.loads.is_empty() || s.body.is_some());
//~ end
    let pointers: HashSet<Reg> = entry
        .sites
        .iter()
        .flat_map(|s| s.outputs.iter().filter(|o| o.1.pointer()).map(|o| Reg::V(o.0)))
        .collect();
    let skip = |inst: &Inst, r: Reg| {
        pointers.contains(&r)
//~ ray tracing
            && (status_test(inst, r) || data_sources(inst).is_some_and(|d| d.contains(&r)))
//~ was
//            && (status_test(inst, r) || fields && data_sources(inst).is_some_and(|d| d.contains(&r)))
//~ end
    };
    let other = lane_live_in(p, lanes, ends, &skip)?.0;
    for (k, end) in ends.iter().enumerate() {
        let site = end.site;
        let hit: Vec<Reg> = site.outputs.iter().filter(|o| o.1 == Meaning::Hit).map(|o| Reg::V(o.0)).collect();
        if hit.len() != 1 {
            return Err(format!("site {k} (E {:#x}): not exactly one hit output", site.entry));
        }
        if site.outputs.iter().filter(|o| o.1 == Meaning::CommittedTOrEntry).count() > 1 {
            return Err(format!("site {k} (E {:#x}): more than one committed-t output", site.entry));
        }
        let x = x_reach(lanes, k, end.x);
        for &(reg, meaning) in site.outputs.iter().filter(|o| o.1.pointer()) {
            if other[end.x].get(&Reg::V(reg)).is_some_and(|reads| may_read(lanes, x, reads)) {
                let what = if meaning == Meaning::Hit { "hit" } else { "instance" };
                return Err(format!(
                    "site {k} (E {:#x}): {what} output {:?} may be read after X other than by the committed-status test",
                    site.entry,
                    Reg::V(reg)
                ));
            }
        }
    }
    memory_check(entry, p, lanes, walks, ranges).map_err(|why| format!("structure memory: {why}"))
}

//~ ray tracing
/// The meanings a site may give: no candidate's t as an output; a body's candidate registers
/// no committed t, and exactly one candidate node pointer to the triangle. Each register
//~ was
///// The meanings a site may give: a site without a body only the hit, zero and the
///// committed t, and no field loads (its query gives no more); a body's candidate registers
///// no committed t, and exactly one candidate node pointer to the triangle. Each register
//~ end
/// has one meaning: no output twice, no candidate register twice, none both (an output
/// takes its value at E where the query misses, and the edge into the body writes the
/// candidate registers), and the decision register is no output (the body writes it). It
/// may be a candidate register: the body computes the decision from its candidates, and J
/// reads the value the body leaves at J ([`commit_check`]), whatever the register held at C.
fn meanings_check(site: &Site) -> Result<(), String> {
    use Meaning::*;
    let bad = match &site.body {
//~ ray tracing
        None if site.facing.is_some() => {
            if site.flags != FORCE_NON_OPAQUE || site.flags_of.is_some() {
                return Err("facing: a query that does not take every triangle as a candidate".into());
            }
            site.outputs.iter().find(|o| o.1 == T).map(|o| o.1)
        }
        Some(_) if site.facing.is_some() || site.every => return Err("facing: at a site with a body".into()),
        None => site.outputs.iter().find(|o| matches!(o.1, T | NearestOther)).map(|o| o.1),
//~ was
//        None => site.outputs.iter().find(|o| !matches!(o.1, Hit | Zero | CommittedTOrEntry)).map(|o| o.1),
//~ end
        Some(body) => site
            .outputs
            .iter()
            .find(|o| o.1 == T)
            .or_else(|| body.candidates.iter().find(|o| o.1 == CommittedTOrEntry))
            .map(|o| o.1),
    };
    if let Some(m) = bad {
        return Err(format!("meanings: {m:?} where this site cannot give it"));
    }
//~ ray tracing
//~ was
//    if site.body.is_none() && !site.loads.is_empty() {
//        return Err("meanings: field loads at a site without a candidate body".into());
//    }
//~ end
    let twice = |list: &[(u8, Meaning)]| list.iter().enumerate().any(|(i, a)| list[..i].iter().any(|b| b.0 == a.0));
    if twice(site.outputs) {
        return Err("meanings: an output listed twice".into());
    }
    if let Some(body) = &site.body {
        if twice(body.candidates) {
            return Err("meanings: a candidate register listed twice".into());
        }
        if let Some(c) = body.candidates.iter().find(|c| site.output(Reg::V(c.0))) {
            return Err(format!("meanings: v{} is both an output and a candidate register", c.0));
        }
        if site.output(Reg::V(body.decision)) {
            return Err("meanings: the decision register is an output".into());
        }
//~ ray tracing
        if body.candidates.iter().filter(|c| c.1 == Hit).count() != 1 {
            return Err("meanings: not exactly one candidate triangle pointer".into());
        }
        if body.scalars.iter().enumerate().any(|(i, a)| a.0 >= 106 || body.scalars[..i].iter().any(|b| b.0 == a.0)) {
            return Err("meanings: a scalar register that is none of a body's".into());
        }
//~ was
//        if body.candidates.iter().filter(|c| c.1 == Hit).count() != 1 {
//            return Err("meanings: not exactly one candidate triangle pointer".into());
//        }
//~ end
    }
    Ok(())
}

/// The instruction at `offset`, if exactly one has it: (block, index).
fn unique_inst(p: &Program, offset: usize) -> Option<(usize, usize)> {
    let mut at = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| block.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
        .filter(|(_, _, inst)| inst.machine.offset == offset)
        .map(|(b, i, _)| (b, i));
    let first = at.next()?;
    at.next().is_none().then_some(first)
}

/// The checks of a body: from C to J it is entered only at C and left only to J,
/// inside the walk; it holds no node test and no LDS access; it writes its decision
/// register and no output register. Its instructions.
fn check_body(site: &Site, body: &Body, p: &Program, w: &[bool]) -> Result<Range, String> {
    // (a block's first instruction may be one the IR drops, `s_nop`: then the block's start)
    let at = |o: usize| unique_inst(p, o).or_else(|| block_at(p, o).map(|b| (b, 0)));
    let c = at(body.c).ok_or("body: no single instruction or block at C")?;
    let j = at(body.j).ok_or("body: no single instruction or block at J")?;
    if !w[c.0] || !w[j.0] {
        return Err("body: C or J outside the walk".into());
    }
    if block_at(p, site.entry).is_some_and(|e| e == c.0 || e == j.0) {
        return Err("body: C or J in E's block".into());
    }
    let mut blocks = vec![false; p.blocks.len()];
    blocks[c.0] = true;
    if c.0 == j.0 {
        if j.1 <= c.1 {
            return Err("body: J before C in one block".into());
        }
    } else {
        let mut work: Vec<usize> = p.blocks[c.0].exit.successors().to_vec();
        while let Some(b) = work.pop() {
            if b == c.0 {
                return Err("body: a way back to C inside the body".into());
            }
            if !blocks[b] {
                blocks[b] = true;
                if b != j.0 {
                    work.extend(p.blocks[b].exit.successors());
                }
            }
        }
        if !blocks[j.0] {
            return Err("body: J is not reached from C".into());
        }
        for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| blocks[*b]) {
            if !w[b] {
                return Err("body: it leaves the walk".into());
            }
            if b != c.0 && block.preds.iter().any(|&q| !blocks[q]) {
                return Err("body: entered other than at C".into());
            }
        }
    }
    let range = Range { c, j, blocks };
    let r = &range;
    let insts = || {
        p.blocks.iter().enumerate().flat_map(move |(b, block)| {
            block.insts.iter().enumerate().filter(move |(i, _)| r.contains(b, *i)).map(|(_, inst)| inst)
        })
    };
    for inst in insts() {
        if inst.name().starts_with("image_bvh") {
            return Err(format!("body: a node test at {:#x}", inst.machine.offset));
        }
        if matches!(inst.fields, Fields::Ds { .. }) {
            return Err(format!("body: an LDS access at {:#x}", inst.machine.offset));
        }
//~ ray tracing
        // (on the host the lanes in a body need not share a candidate, as the console's
        // did: what the console does once for the wave's one instance is each lane's own)
        let own = body.own.contains(&inst.machine.offset);
        if matches!(inst.fields, Fields::Smem { .. }) && !own {
            return Err(format!("body: a scalar load at {:#x}", inst.machine.offset));
        }
        if across_lanes(inst) && !(own && inst.name() == "v_readfirstlane_b32") {
//~ was
//        // (on the host the lanes in a body need not share a candidate, as the console's
//        // did)
//        if matches!(inst.fields, Fields::Smem { .. }) {
//            return Err(format!("body: a scalar load at {:#x}", inst.machine.offset));
//        }
//        if across_lanes(inst) {
//~ end
            return Err(format!("body: a cross-lane operation at {:#x} ({})", inst.machine.offset, inst.name()));
        }
        if let Some(&(r, _)) = inst.writes.iter().find(|w| site.output(w.0)) {
            return Err(format!("body: it writes the output {r:?} at {:#x}", inst.machine.offset));
        }
    }
    if !insts().any(|i| i.write(Reg::V(body.decision)).is_some()) {
        return Err("body: it does not write its decision register".into());
    }
//~ ray tracing
    commit_check(body, p, &range)?;
    own_lanes(body, p, &range)?;
    Ok(range)
}

/// The first-lane reads and scalar loads of a body ([`Body::own`]). On the console they give
/// one value to the lanes that are in the body together, which take one instance at a time; on
/// the host each lane has a candidate of its own, and its own value. Which lanes of a wave are
/// in a body together is up to how their walks go, so a lane may as well be there alone, and
/// then the first lane's value is its own: the substitution gives each lane what the console
/// gives it so. (The compiler reads a first lane for what it knows to be of the instance, and in
/// loops over the lanes' values.)
///
/// What is made from such a read or load is nowhere a condition of the wave's (a scalar
/// compare, a lane mask, M0), and nothing outside the body reads it.
fn own_lanes(body: &Body, p: &Program, range: &Range) -> Result<(), String> {
    if body.own.is_empty() {
        return Ok(());
    }
    let mut own: HashSet<Value> = HashSet::new();
    for &o in body.own {
        let (b, i) = unique_inst(p, o).filter(|&(b, i)| range.contains(b, i)).ok_or_else(|| format!("body: no read of its own at {o:#x}"))?;
        let inst = &p.blocks[b].insts[i];
        let name = inst.name();
        if name != "v_readfirstlane_b32" && !name.starts_with("s_load_dword") && !name.starts_with("s_buffer_load_dword") {
            return Err(format!("body: {name} at {o:#x} is no first-lane read or scalar load"));
        }
        own.extend(inst.writes.iter().map(|w| w.1));
    }
    // What is made of them in scalar registers.
    let own = scalars_of(p, &own.into_iter().collect::<Vec<_>>());
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            let Some(&(r, _)) = inst.reads.iter().find(|r| own.contains(&r.1)) else { continue };
            let o = inst.machine.offset;
            if !range.contains(b, i) {
                return Err(format!("body: {r:?}, each lane's own, is read outside it at {o:#x}"));
            }
            let plain = match &inst.fields {
                Fields::Sop { .. } => {
                    let name = inst.name();
                    !["s_cmp", "s_bitcmp", "s_cbranch", "s_cselect", "s_cmov", "s_setreg", "s_movrel", "s_mov_b64", "s_wqm", "s_quadmask"]
                        .iter()
                        .any(|n| name.starts_with(n))
                        && !name.contains("saveexec")
                        && !name.contains("wrexec")
                        && inst.writes.iter().all(|w| matches!(w.0, Reg::Scc | Reg::S(0..106)))
                }
                Fields::Valu(_) => {
                    let name = inst.name();
                    !["v_readlane", "v_writelane", "v_permlane", "v_movrel", "v_mbcnt", "v_cndmask", "v_add_co_ci", "v_div_fmas"]
                        .iter()
                        .any(|n| name.starts_with(n))
                }
                Fields::Smem { .. } | Fields::Buffer { .. } | Fields::Image { .. } => true,
                _ => false,
            };
            if !plain {
                return Err(format!("body: {r:?}, each lane's own, is used by {} at {o:#x}", inst.name()));
            }
        }
    }
    Ok(())
}

/// The scalars made from `from`, itself among them, through scalar instructions and joins.
fn scalars_of(p: &Program, from: &[Value]) -> HashSet<Value> {
    let mut own: HashSet<Value> = from.iter().copied().collect();
    let scalar = |r: Reg| matches!(r, Reg::S(_) | Reg::Scc);
    let mut changed = true;
    while changed {
        changed = false;
        for block in &p.blocks {
            for ph in block.phis.iter().filter(|ph| scalar(ph.reg)) {
                if ph.args.iter().any(|a| own.contains(a)) {
                    changed |= own.insert(ph.value);
                }
            }
            for inst in block.insts.iter().filter(|i| matches!(i.fields, Fields::Sop { .. } | Fields::Smem { .. })) {
                if inst.reads.iter().any(|r| own.contains(&r.1)) {
                    for w in inst.writes.iter().filter(|w| w.0 != Reg::Scc || inst.name() == "s_add_u32") {
                        changed |= own.insert(w.1);
                    }
                }
            }
        }
    }
    own
}

/// The body's own reads and loads among what [`crate::resource`] proved of a program's: the
/// lowering gives each lane its own value for the one, and its own descriptor for the other.
fn own_reads(body: &Body, p: &Program, range: &Range, w: &mut crate::resource::Waterfall) {
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            if range.contains(b, i) && body.own.contains(&inst.machine.offset) {
                own_read(inst, (b, i), w);
            }
        }
    }
}

fn own_read(inst: &Inst, at: (usize, usize), w: &mut crate::resource::Waterfall) {
    if matches!(inst.fields, Fields::Smem { .. }) {
        w.loads.push(at);
    } else {
        w.reads.extend(inst.writes.iter().map(|w| w.1));
    }
}

/// [`crate::resource::track`] of a program with its queries: what its bodies read for each
/// lane on its own.
pub(crate) fn track_own(p: &Program, w: &mut crate::resource::Waterfall) {
    let own: BTreeSet<usize> = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| Synthetic::of(&i.machine).filter(|s| s.kind == Kind::Candidate))
        .filter_map(|s| site(s.site)?.body.as_ref())
        .flat_map(|b| b.own.iter().copied())
        .collect();
    if own.is_empty() {
        return;
    }
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            if own.contains(&inst.machine.offset) {
                own_read(inst, (b, i), w);
            }
        }
    }
}
//~ was
//    commit_check(body, p, &range)?;
//    Ok(range)
//}
//~ end

/// Whether `inst` makes a lane's value from other lanes': a cross-lane read (DPP, lane reads
/// and writes, permutes, a lane count), a lane mask turned into a number, a sample whose
/// level of detail comes from neighbouring lanes.
fn across_lanes(inst: &Inst) -> bool {
    let name = inst.name();
    match &inst.fields {
        Fields::Valu(v) => {
            v.dpp.is_some()
                || ["v_readlane", "v_readfirstlane", "v_writelane", "v_permlane", "v_mbcnt"].iter().any(|p| name.starts_with(p))
        }
        Fields::Sop { .. } => {
            ["s_bcnt", "s_ff0", "s_ff1", "s_flbit", "s_quadmask", "s_wqm", "s_bitreplicate"].iter().any(|p| name.starts_with(p))
        }
        Fields::Image { .. } => {
            let tokens: Vec<&str> = name.split('_').collect();
            (name.starts_with("image_sample") || name.starts_with("image_gather4"))
                && !tokens.iter().any(|t| matches!(*t, "l" | "lz" | "d" | "cd"))
        }
        _ => false,
    }
}

/// J: the walk after J takes the candidate's triangle pointer (its candidate
/// register of meaning [`Meaning::Hit`]) by a select whose lane mask is a compare of the
/// decision register's value at J with a constant, under J's EXEC; which side of the select
/// the candidate is on and the compare's kind give the values that commit, which must be the
/// table's. The candidate's pointer is the one the edge into the body gives: neither the body
/// nor the walk from J to the select writes it.
fn commit_check(body: &Body, p: &Program, range: &Range) -> Result<(), String> {
    let Some(&(cand, _)) = body.candidates.iter().find(|c| c.1 == Meaning::Hit) else {
        return Err("commit: no candidate triangle pointer".into());
    };
    let (jb, ji) = range.j;
    let insts = &p.blocks[jb].insts;
    let mut select = None;
    for (k, inst) in insts.iter().enumerate().skip(ji) {
        if inst.name() == "v_cndmask_b32"
            && let Fields::Valu(v) = &inst.fields
            && v.src[..2].iter().any(|s| *s == Operand::Vector { reg: cand, dwords: 1 })
        {
            select = Some((k, inst, v));
            break;
        }
        if inst.write(Reg::V(cand)).is_some() || inst.write(Reg::S(EXEC)).is_some() {
            return Err(format!("commit: J's block writes the candidate pointer or EXEC at {:#x} before its select", inst.machine.offset));
        }
    }
    let Some((k, select, v)) = select else {
        return Err("commit: no select of the candidate's triangle pointer in J's block from J on".into());
    };
    let plain = |v: &crate::gfx10::Valu| v.abs == 0 && v.neg == 0 && v.opsel == 0 && !v.clamp && v.omod == 0 && v.sdwa.is_none() && v.dpp.is_none();
    let this = Operand::Vector { reg: cand, dwords: 1 };
    if !plain(v) || v.src[0] == v.src[1] {
        return Err(format!("commit: the select at {:#x} is not a plain choice of the candidate's pointer", select.machine.offset));
    }
    // (true: the candidate where the mask is set)
    let on_set = v.src[1] == this;
    let mask = match v.src.get(2) {
        Some(&Operand::Scalar { code, .. }) => Reg::S(code),
        _ => Reg::S(crate::ir::VCC),
    };
    let m = select.read(mask).ok_or("commit: the select's mask is not read")?;
    let Some((cb, ci, cmp)) = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| block.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
        .find(|(_, _, inst)| inst.writes.iter().any(|w| w.1 == m))
    else {
        return Err(format!("commit: the mask of the select at {:#x} is not an instruction's", select.machine.offset));
    };
    let Fields::Valu(cv) = &cmp.fields else {
        return Err("commit: the select's mask is not a compare".into());
    };
    let eq = match cmp.name() {
        "v_cmp_eq_u32" | "v_cmp_eq_i32" => true,
        "v_cmp_ne_u32" | "v_cmp_ne_i32" => false,
        _ => return Err(format!("commit: the select's mask comes from {} at {:#x}, not an equality compare", cmp.name(), cmp.machine.offset)),
    };
    let d = Operand::Vector { reg: body.decision, dwords: 1 };
    let value = match &cv.src[..] {
        [a, c] | [c, a] if *a == d && plain(cv) => constant(c),
        _ => None,
    };
    let Some(value) = value else {
        return Err(format!("commit: the compare at {:#x} is not of the decision register with a constant", cmp.machine.offset));
    };
    // The decision register's value the compare reads is the one at J.
    let read = cmp.read(Reg::V(body.decision)).ok_or("commit: the compare does not read the decision register")?;
    let at_j = if (cb, ci) == range.j {
        true
    } else if cb == jb && ci > ji && ci < k {
        !insts[ji..ci].iter().any(|i| i.write(Reg::V(body.decision)).is_some())
    } else {
        range.contains(cb, ci) && body_value_at_j(p, range, Reg::V(body.decision)) == Some(read)
    };
    if !at_j {
        return Err(format!("commit: the compare at {:#x} does not read the decision register's value at J", cmp.machine.offset));
    }
    // (the candidate's pointer as the edge into the body gives it)
    if range_insts(p, range).any(|i| i.write(Reg::V(cand)).is_some()) {
        return Err("commit: the body writes the candidate's triangle pointer".into());
    }
    let commit = if eq == on_set { Commit::Eq(value) } else { Commit::Ne(value) };
    if commit != body.commit {
        return Err(format!("commit: the walk commits where the decision register is {commit:?}, the table says {:?}", body.commit));
    }
    Ok(())
}

/// The body's instructions.
fn range_insts<'a>(p: &'a Program, range: &'a Range) -> impl Iterator<Item = &'a Inst> + 'a {
    p.blocks.iter().enumerate().flat_map(move |(b, block)| {
        block.insts.iter().enumerate().filter(move |(i, _)| range.contains(b, *i)).map(|(_, inst)| inst)
    })
}

/// The registers a walk's blocks `w` define (phis and instruction writes). Where the site has
/// a body: those its part outside the body writes, and VCC, which the substituted loop's test
/// writes, unless the substitution keeps VCC around the loop (`vcc_kept`, [`vcc_keeper`]); not
/// the phis, which join what the body left with what came into E (a
/// register only the body writes holds what the body left).
fn walk_defs(p: &Program, w: &[bool], body: Option<&Range>, vcc_kept: bool) -> HashSet<Reg> {
    let mut defined = HashSet::new();
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
        if body.is_none() {
            defined.extend(block.phis.iter().map(|ph| ph.reg));
        }
        for (i, inst) in block.insts.iter().enumerate() {
            if body.is_none_or(|r| !r.contains(b, i)) {
                defined.extend(inst.writes.iter().map(|w| w.0));
            }
        }
    }
    if body.is_some() && !vcc_kept {
        defined.insert(Reg::S(crate::ir::VCC));
    }
    defined
}

/// For a site with a body whose walk, body included, never writes VCC: the scalar register K
/// that keeps VCC from E to X' around the substituted loop, whose test writes VCC
/// ([`body_loop`]); `None` where the walk writes VCC itself, and the loop's write is one more
/// write of a register the walk defines. K is the lowest SGPR (for wave64 the lowest even
/// pair) that the walk outside the body writes and the body neither reads nor writes.
/// This is sound: on the console VCC at X is VCC at E, and with the moves it is again; K is
/// a register the walk defines, so the live-out check already refuses any read of it after
/// X, and the body, which neither reads nor writes it, does not see or change it.
fn vcc_keeper(p: &Program, w: &[bool], range: &Range) -> Result<Option<u8>, String> {
    let n = 1 + u8::from(p.wave64);
    let vcc: Vec<Reg> = (0..n).map(|i| Reg::S(crate::ir::VCC + i)).collect();
    let walk = || {
        p.blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| w[*b])
            .flat_map(|(b, block)| block.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
    };
    if walk().any(|(_, _, inst)| vcc.iter().any(|&r| inst.write(r).is_some())) {
        return Ok(None);
    }
    if range_insts(p, range).any(|inst| vcc.iter().any(|&r| inst.read(r).is_some())) {
        return Err("VCC: the body reads VCC, which the substituted loop's test writes".into());
    }
    let written = |r: Reg| walk().any(|(b, i, inst)| !range.contains(b, i) && inst.write(r).is_some());
    let in_body = |r: Reg| range_insts(p, range).any(|inst| inst.read(r).is_some() || inst.write(r).is_some());
    (0..crate::ir::VCC)
        .step_by(usize::from(n))
        .find(|&k| (k..k + n).all(|r| written(Reg::S(r)) && !in_body(Reg::S(r))))
        .map(Some)
        .ok_or_else(|| "VCC: no scalar register the walk defines and the body leaves alone to keep VCC around the loop".into())
}

/// The highest VGPR any instruction names.
fn highest_vgpr(p: &Program) -> Option<u8> {
    p.blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .flat_map(|i| i.reads.iter().chain(&i.writes))
        .filter_map(|(r, _)| match r {
            Reg::V(v) => Some(*v),
            _ => None,
        })
        .max()
}

/// The one block at `offset` (copies of blocks share an offset: then none).
fn block_at(p: &Program, offset: usize) -> Option<usize> {
    let mut at = p.blocks.iter().enumerate().filter(|(_, b)| b.offset == offset).map(|(i, _)| i);
    let first = at.next()?;
    at.next().is_none().then_some(first)
}

/// The instruction at `offset`, with its block.
fn inst_at(p: &Program, offset: usize) -> Option<(usize, &Inst)> {
    p.blocks
        .iter()
        .enumerate()
        .find_map(|(b, block)| block.insts.iter().find(|i| i.machine.offset == offset).map(|i| (b, i)))
}

/// The registers of an operand (scalars and VGPRs only).
fn regs_of(op: &Operand) -> Vec<Reg> {
    match *op {
        Operand::Scalar { code, dwords } => (0..dwords).map(|k| Reg::S(code + k)).collect(),
        Operand::Vector { reg, dwords } => (0..dwords).map(|k| Reg::V(reg + k)).collect(),
        _ => Vec::new(),
    }
}

/// The VGPRs whose old value `inst` reads in the lanes it writes, as the lowering reads it:
/// an accumulator (`v_fmac_f32`, `v_mac_*`, `v_dot*c`), `v_writelane_b32` (the other lanes
/// keep theirs), and a write of part of a register (a 16-bit result, an SDWA destination
/// that keeps the other bits, a `_d16` load). [`crate::ir::operand_reads`] leaves them out.
fn old_reads(inst: &Inst) -> Vec<Reg> {
    let name = inst.name();
    let keeps = match &inst.fields {
        Fields::Valu(v) => {
            name.contains("mac_")
                || name.starts_with("v_dot") && name.contains("c_")
                || name == "v_writelane_b32"
                || match v.sdwa {
                    Some(s) => s.dst_sel < 6 && s.dst_unused == 2,
                    None => super::made::partial(name),
                }
        }
        _ => (name.contains("load") || name.contains("read")) && (name.ends_with("_d16") || name.ends_with("_d16_hi")),
    };
    if !keeps {
        return Vec::new();
    }
    inst.writes.iter().map(|w| w.0).filter(|r| matches!(r, Reg::V(_))).collect()
}

/// The registers `inst` reads as operands, with the old values of [`old_reads`].
fn reads_of(p: &Program, inst: &Inst) -> Vec<Reg> {
    let mut regs = crate::ir::operand_reads(p, inst);
    for r in old_reads(inst) {
        if !regs.contains(&r) {
            regs.push(r);
        }
    }
    regs
}

/// Checks 1 to 3, the ray and t min registers; the walk's blocks.
fn check_site(site: &Site, p: &Program) -> Result<Vec<bool>, String> {
    let e = block_at(p, site.entry).ok_or_else(|| "entry: no single block at E".to_string())?;
    let x = block_at(p, site.exit).ok_or_else(|| "exit: no single block at X".to_string())?;
    // W: reachable from E without passing X.
    let mut w = vec![false; p.blocks.len()];
    let mut work = vec![e];
    w[e] = true;
    let mut reaches_x = false;
    while let Some(b) = work.pop() {
        for s in p.blocks[b].exit.successors() {
            if s == x {
                reaches_x = true;
                continue;
            }
            if !w[s] {
                w[s] = true;
                work.push(s);
            }
        }
    }
    if !reaches_x {
        return Err("exit: X is not reached from E".into());
    }
    // 1. One entry, one exit. A block no path from the program's entry reaches has no edges
    // (an `s_nop` after a branch, falling into a loop head).
    let mut reached = vec![false; p.blocks.len()];
    for b in crate::ir::reverse_postorder(&p.blocks) {
        reached[b] = true;
    }
    if !reached[e] {
        return Err("entry: E is not reached from the program's entry".into());
    }
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
        if b != e && block.preds.iter().any(|&q| !w[q] && reached[q]) {
            return Err("one entry: an edge from outside enters the walk past E".into());
        }
        if block.exit.successors().iter().any(|&s| !w[s] && s != x) {
            return Err("one exit: an edge leaves the walk elsewhere than to X".into());
        }
    }
    let outside: Vec<usize> = p.blocks[e].preds.iter().copied().filter(|&q| !w[q] && reached[q]).collect();
    if outside.is_empty() {
        return Err("entry: E is not entered from outside the walk".into());
    }
    let walk = || p.blocks.iter().enumerate().filter(|(b, _)| w[*b]).flat_map(|(_, b)| b.insts.iter());
    // 2. The node tests: the listed ones, in the listed form.
    let tests: Vec<&Inst> = walk().filter(|i| i.name().starts_with("image_bvh")).collect();
    let (name, node_dwords) = match site.bottom {
        None => ("image_bvh64_intersect_ray", 2),
        Some(_) => ("image_bvh_intersect_ray", 1),
    };
    let listed: Vec<usize> = std::iter::once(site.test).chain(site.bottom).collect();
    if tests.len() != listed.len()
        || listed.iter().any(|&o| !tests.iter().any(|t| t.machine.offset == o && t.name() == name))
    {
        return Err(format!("node tests: not exactly the listed ones in the walk, as {name}"));
    }
    let test = tests.iter().find(|t| t.machine.offset == site.test).expect("found above");
    let Fields::Image { addr, .. } = &test.fields else {
        return Err("node tests: not an image instruction".into());
    };
    let regs: Vec<u8> = addr
        .iter()
        .flat_map(regs_of)
        .filter_map(|r| match r {
            Reg::V(v) => Some(v),
            _ => None,
        })
        .collect();
    if regs.len() != node_dwords + 10 || regs[node_dwords..node_dwords + 7] != site.ray {
        return Err("ray: the node test names other registers than the listed ones".into());
    }
    // T min from a register: one the walk does not write, read by the listed test in W.
    if let Tmin::Reg { reg, test } = site.tmin {
        if walk().any(|i| i.write(Reg::V(reg)).is_some()) {
            return Err("t min: the walk writes its register".into());
        }
        if !walk().any(|i| i.machine.offset == test && i.read(Reg::V(reg)).is_some()) {
            return Err("t min: the listed triangle test is not in the walk or does not read it".into());
        }
    }
//~ ray tracing
    // Flags and a mask from registers: ones the walk reads and does not write.
    for r in site.flags_of.iter().map(|f| f.0).chain(site.mask_of) {
        if !matches!(r, Reg::V(_) | Reg::S(0..106)) || walk().any(|i| i.write(r).is_some()) {
            return Err("ray flags or mask: the walk writes their register".into());
        }
        if !walk().any(|i| i.read(r).is_some()) {
            return Err("ray flags or mask: the walk does not read their register".into());
        }
    }
    // 3. No store, atomic or export in the walk; LDS writes are its stack, and the exchange
//~ was
//    // 3. No store, atomic or export in the walk; LDS writes are its stack, and the exchange
//~ end
    // that pops it (the top taken, the empty mark put) is the only LDS atomic allowed.
    for inst in walk() {
        let name = inst.name();
        let memory = matches!(
            inst.fields,
            Fields::Smem { .. } | Fields::Flat { .. } | Fields::Buffer { .. } | Fields::Image { .. }
        );
        if matches!(inst.fields, Fields::Exp { .. })
            || memory && (name.contains("store") || name.contains("atomic"))
            || name == "s_sendmsg"
        {
            return Err("side effects: the walk stores, exports or sends".into());
        }
        if let Fields::Ds { gds, .. } = inst.fields {
            let plain = ["ds_read", "ds_write", "ds_swizzle", "ds_permute", "ds_bpermute"]
                .iter()
                .any(|p| name.starts_with(p));
            if gds || !(plain || name == "ds_wrxchg_rtn_b32") {
                return Err(format!("side effects: the walk holds an LDS atomic ({name})"));
            }
        }
    }
    Ok(w)
}

/// Whether EXEC at X is EXEC at E, as the query leaves it: X's first instruction sets EXEC
/// from a register without reading it (check 4 then covers that register), or every edge
/// from the walk into X carries EXEC as it was at E. The latter by a must-analysis over W of
/// the registers that hold E's EXEC: a copy carries it, a save of EXEC carries its old value,
/// an AND or OR of two such registers is it again; any other write ends it.
fn exec_kept(p: &Program, w: &[bool], e: usize, x: usize) -> bool {
    let exec = Reg::S(EXEC);
    if let Some(first) = p.blocks[x].insts.first()
        && first.name() == "s_mov_b32"
        && first.write(exec).is_some()
        && first.read(exec).is_none()
    {
        return true;
    }
    let transfer = |held: &mut BTreeSet<Reg>, inst: &Inst| {
        let name = inst.name();
        let before = held.clone();
        let src: Vec<Vec<Reg>> = match &inst.fields {
            Fields::Sop { src, .. } => src.iter().map(regs_of).collect(),
            _ => Vec::new(),
        };
        let single = |k: usize| match src.get(k).map(Vec::as_slice) {
            Some(&[r]) => Some(r),
            _ => None,
        };
        let dst = match &inst.fields {
            Fields::Sop { dst: Some(d), .. } => match regs_of(d)[..] {
                [r] => Some(r),
                _ => None,
            },
            _ => None,
        };
        let carried = match name {
            "s_mov_b32" => single(0).is_some_and(|s| before.contains(&s)),
            "s_and_b32" | "s_or_b32" => {
                single(0).is_some_and(|s| before.contains(&s)) && single(1).is_some_and(|s| before.contains(&s))
            }
            _ if name.contains("saveexec") => before.contains(&exec),
            _ => false,
        };
        for (r, _) in &inst.writes {
            held.remove(r);
        }
        if carried && let Some(d) = dst {
            held.insert(d);
        }
    };
    let order = crate::ir::reverse_postorder(&p.blocks);
    // `None`: not reached yet (every register).
    let mut out: Vec<Option<BTreeSet<Reg>>> = vec![None; p.blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for &b in order.iter().filter(|&&b| w[b]) {
            let mut held: Option<BTreeSet<Reg>> = (b == e).then(|| BTreeSet::from([exec]));
            for &q in p.blocks[b].preds.iter().filter(|&&q| w[q]) {
                if let Some(o) = &out[q] {
                    held = Some(match held {
                        None => o.clone(),
                        Some(h) => h.intersection(o).copied().collect(),
                    });
                }
            }
            let Some(mut held) = held else { continue };
            for inst in &p.blocks[b].insts {
                transfer(&mut held, inst);
            }
            if out[b].as_ref() != Some(&held) {
                out[b] = Some(held);
                changed = true;
            }
        }
    }
    p.blocks[x]
        .preds
        .iter()
        .filter(|&&q| w[q])
        .all(|&q| out[q].as_ref().is_some_and(|o| o.contains(&exec)))
}

/// Whether `inst` reads `r` only as the committed-status test reads a node pointer: a
/// compare of it with 0 for equality, or its bit 2 (`r & 4`), which is 0 for a committed
/// pointer (a triangle's) and for the query's 1 alike. Either gives the same for the walk's
/// pointer and the query's value.
fn status_test(inst: &Inst, r: Reg) -> bool {
//~ ray tracing
    if let (Reg::S(code), Fields::Sop { src, .. }) = (r, &inst.fields) {
        // (a scalar pointer: the same test by the scalar unit)
        let this = Operand::Scalar { code, dwords: 1 };
        let c = Operand::Const(128);
        return matches!(inst.name(), "s_cmp_lg_u32" | "s_cmp_eq_u32" | "s_cmp_lg_i32" | "s_cmp_eq_i32")
            && (src[..] == [c, this] || src[..] == [this, c]);
    }
    let Reg::V(reg) = r else { return false };
    let Fields::Valu(v) = &inst.fields else { return false };
//~ was
//    let Reg::V(reg) = r else { return false };
//    let Fields::Valu(v) = &inst.fields else { return false };
//~ end
    if v.abs != 0 || v.neg != 0 || v.opsel != 0 || v.clamp || v.omod != 0 || v.sdwa.is_some() || v.dpp.is_some() {
        return false;
    }
    // (inline constants: code 128 + n is n)
    let constant = match inst.name() {
        "v_cmp_eq_u32" | "v_cmp_ne_u32" | "v_cmpx_eq_u32" | "v_cmpx_ne_u32" | "v_cmp_eq_i32" | "v_cmp_ne_i32"
        | "v_cmpx_eq_i32" | "v_cmpx_ne_i32" => 128,
        "v_and_b32" => 132,
        _ => return false,
    };
    let this = Operand::Vector { reg, dwords: 1 };
    let c = Operand::Const(constant);
    v.src[..] == [c, this] || v.src[..] == [this, c]
}

//~ ray tracing
/// The triangles' node pointers themselves that the walks leave, committed and candidate,
/// and the kept phis of nothing else (where the walks of a ring join).
fn hit_pointers(kept: &Kept) -> HashSet<Value> {
    let hit = |list: &[(u8, Meaning)]| -> Vec<Reg> { list.iter().filter(|o| o.1 == Meaning::Hit).map(|o| Reg::V(o.0)).collect() };
    let mut out: HashSet<Value> = kept
        .sites
        .iter()
        .enumerate()
        .flat_map(|(k, s)| {
            let mut regs = hit(s.outputs);
            regs.extend(s.body.iter().flat_map(|b| hit(b.candidates)));
            walk_values(kept.p, &kept.walks[k], kept.ranges[k].as_ref(), &regs)
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for &b in &kept.order {
            if !kept.phis(b) {
                continue;
            }
            for ph in &kept.p.blocks[b].phis {
                if !ph.args.is_empty() && ph.args.iter().all(|a| out.contains(a)) {
                    changed |= out.insert(ph.value);
                }
            }
        }
    }
    out
}

/// Where each value the kept code writes is written.
fn kept_defs(kept: &Kept) -> HashMap<Value, (usize, usize)> {
    kept.insts().flat_map(|(b, i, inst)| inst.writes.iter().map(move |w| (w.1, (b, i)))).collect()
}

/// The masks the kept compares that test a triangle pointer's kind write ([`kind_test`]),
/// each with what it holds where it runs (for [`Lanes::settle`]).
fn kind_masks(p: &Program, sites: &[Site], walks: &[Vec<bool>], ranges: &[Option<Range>]) -> Vec<(Value, bool)> {
    let order = crate::ir::reverse_postorder(&p.blocks);
    let kept = Kept { p, sites, walks, ranges, order };
    let (hits, def) = (hit_pointers(&kept), kept_defs(&kept));
    let mut out = Vec::new();
    for (_, _, inst) in kept.insts() {
        let Some(holds) = kind_test(p, inst, &def, &hits) else { continue };
        // (the lane atom of a compare names the low dword of the mask it writes)
        let mask = if inst.name().starts_with("v_cmpx") {
            inst.write(Reg::S(EXEC))
        } else {
            inst.writes.iter().find(|w| matches!(w.0, Reg::S(_))).map(|w| w.1)
        };
        out.extend(mask.map(|v| (v, holds)));
    }
    out
}

/// Where `inst` compares the kind of a triangle's node pointer (its `& 7`, of the pointer
/// itself, `hits`) with a constant and gives the same for every kind a triangle's pointer has
/// (0 to 3): what it gives. The same then for the query's 1 on a hit and 0 on a miss, so it
/// chooses nothing by the pointer. `def`: where each value is written.
fn kind_test(p: &Program, inst: &Inst, def: &HashMap<Value, (usize, usize)>, hits: &HashSet<Value>) -> Option<bool> {
    let Fields::Valu(v) = &inst.fields else { return None };
    let plain = |v: &crate::gfx10::Valu| {
        v.abs == 0 && v.neg == 0 && v.opsel == 0 && !v.clamp && v.omod == 0 && v.sdwa.is_none() && v.dpp.is_none()
    };
    if !plain(v) || v.src.len() != 2 {
        return None;
    }
    let name = inst.name();
    let test = name.strip_prefix("v_cmpx_").or_else(|| name.strip_prefix("v_cmp_"))?;
    // (a value written by `v_and_b32` of 7 and a triangle's pointer)
    let kind_of = |op: &Operand| -> bool {
        let Operand::Vector { reg, dwords: 1 } = *op else { return false };
        let Some(&(b, i)) = inst.read(Reg::V(reg)).and_then(|x| def.get(&x)) else { return false };
        let and = &p.blocks[b].insts[i];
        let Fields::Valu(a) = &and.fields else { return false };
        let pointer = |o: &Operand| match *o {
            Operand::Vector { reg, dwords: 1 } => and.read(Reg::V(reg)).is_some_and(|x| hits.contains(&x)),
            _ => false,
        };
        and.name() == "v_and_b32"
            && plain(a)
            && a.src.len() == 2
            && (constant(&a.src[0]) == Some(7) && pointer(&a.src[1]) || constant(&a.src[1]) == Some(7) && pointer(&a.src[0]))
    };
    let (first, c) = match (constant(&v.src[0]), constant(&v.src[1])) {
        (None, Some(c)) if kind_of(&v.src[0]) => (true, c),
        (Some(c), None) if kind_of(&v.src[1]) => (false, c),
        _ => return None,
    };
    let holds = |k: u32| -> Option<bool> {
        let (a, b) = if first { (k, c) } else { (c, k) };
        let (x, y) = (a as i32, b as i32);
        Some(match test {
            "eq_u32" | "eq_i32" => a == b,
            "ne_u32" | "ne_i32" => a != b,
            "gt_u32" => a > b,
            "ge_u32" => a >= b,
            "lt_u32" => a < b,
            "le_u32" => a <= b,
            "gt_i32" => x > y,
            "ge_i32" => x >= y,
            "lt_i32" => x < y,
            "le_i32" => x <= y,
            _ => return None,
        })
    };
    let all = (0..4).map(holds).collect::<Option<Vec<bool>>>()?;
    all.iter().all(|&h| h == all[0]).then_some(all[0])
}

//~ end
/// Why a check gave up: a condition outgrew the table of [`Bools`], after which every
/// condition built is wrong.
const TOO_LARGE: &str = "lane conditions too large";

/// The block of a read by an instruction that reads other lanes' registers ([`lane_live_in`]
/// follows one lane, and such a read sees another lane's value wherever that lane
/// is): no write on the reading lane's way ends it, and it always counts.
const ANYWHERE: usize = usize::MAX;

/// The reads that may see a register's value: per block holding such reads, the lanes in
/// which one of them still sees it ([`ANYWHERE`] for reads of other lanes' registers).
type Reads = BTreeMap<usize, Bool>;

/// Live registers with the reads that may see them.
type Live = BTreeMap<Reg, Reads>;

/// The program's lane conditions as the lowering emits it, on a copy of
/// the structuriser's booleans in which the checks build their own.
///
/// A condition names lanes by the structuriser's atoms, each a lane's bit of a mask that is a
/// function of one SSA value. Outside loops an atom has one value per lane, so conditions
/// about one lane at different places can be met together. A value defined in a loop has one
/// value per pass: a condition carried from one pass to another (over a back edge), or
/// between a pass and code outside the loop that does not see that pass (backwards to the
/// code before the loop, forwards to the code after it), forgets its atoms born in the loop.
/// It then holds for any value of them, so it takes in every lane it took in before: that
/// errs toward "live" and "derived", never away from them.
struct Lanes<'a> {
    p: &'a Program,
    b: Bools,
    /// Reverse-postorder index of each block (`usize::MAX`: not reached).
    index: Vec<usize>,
    /// Per block, in predecessor order (the order of its phis' arguments): the predecessor,
    /// and whether over its taken edge (the first successor).
    incoming: Vec<Vec<(usize, bool)>>,
    /// Per loop header: its loop's blocks, by reverse-postorder index.
    loops: HashMap<usize, Vec<bool>>,
    /// Per block: the headers of the loops holding it.
    within: Vec<Vec<usize>>,
    /// Per block: its mask joins, each its variable and what each predecessor brings.
    joins: Vec<Vec<(Bool, Vec<Bool>)>>,
    guards: Vec<Vec<Option<Bool>>>,
    reach: Vec<Bool>,
    /// Per block closed by a branch on a lane condition: when a lane takes it.
    when: Vec<Option<Bool>>,
    /// The block defining each value.
    defs: HashMap<Value, usize>,
    /// The first-lane reads of the proven per-lane resource loops: each lane's own value
    /// (`lower.rs`).
    own: HashSet<Value>,
    /// Per block: the site whose walk holds it.
    walk_of: Vec<Option<usize>>,
    /// Per site: its walk's blocks, by reverse-postorder index.
    walk_sets: Vec<Vec<bool>>,
}

impl<'a> Lanes<'a> {
    /// The conditions of `st`, the structurised `p`, with the compares of the per-lane
    /// resource loops that resource tracking proved (`res`) true in every lane: so
    /// `lower.rs` `valu` emits them, and each lane that enters such a loop runs its body once
    /// and leaves (its retry mask is empty).
    fn new(p: &'a Program, st: &Structured, res: Option<&crate::resource::Resources>) -> Result<Self, String> {
//~ ray tracing
        let mut b = st.bools.clone();
        // (dozens of walks in one program)
        b.allow(1 << 24);
//~ was
//        let mut b = st.bools.clone();
//~ end
        let mut proven = Vec::new();
        let mut own = HashSet::new();
        if let Some(res) = res {
            own.extend(res.waterfall.reads.iter().copied());
            for &(blk, i) in &res.waterfall.compares {
                let inst = &p.blocks[blk].insts[i];
                // (the lane atom of a compare names the low dword of the mask it writes)
                let mask = if inst.name().starts_with("v_cmpx") {
                    inst.write(Reg::S(EXEC))
                } else {
                    inst.writes.iter().find(|w| matches!(w.0, Reg::S(_))).map(|w| w.1)
                };
                if let Some(var) = mask.and_then(|v| b.var(Atom::Lane(v))) {
                    proven.push(var);
                }
            }
        }
        let lowered = |b: &mut Bools, x: Bool| proven.iter().fold(x, |x, &v| b.compose(x, v, Bool::TRUE));
        let guards = st
            .guards
            .iter()
            .map(|block| block.iter().map(|g| g.map(|g| lowered(&mut b, g))).collect())
            .collect();
        let reach = st.reach.iter().map(|&r| lowered(&mut b, r)).collect();
        let when = st
            .exits
            .iter()
            .map(|e| match *e {
                crate::structure::LaneExit::Branch { when, .. } => Some(lowered(&mut b, when)),
                _ => None,
            })
            .collect();
        let n = p.blocks.len();
        let mut defs = HashMap::new();
        for (blk, block) in p.blocks.iter().enumerate() {
            defs.extend(block.phis.iter().map(|ph| (ph.value, blk)));
            defs.extend(block.insts.iter().flat_map(|i| i.writes.iter()).map(|w| (w.1, blk)));
        }
        // (in the order of the joins' values: the same conditions from run to run)
        let mut masks: Vec<(&Value, &Vec<Bool>)> = st.phi_masks.iter().collect();
        masks.sort_unstable_by_key(|m| *m.0);
        let mut joins = vec![Vec::new(); n];
        for (id, brought) in masks {
            if let (Some(&blk), Some(var)) = (defs.get(id), b.var(Atom::Phi(*id))) {
                let brought = brought.iter().map(|&m| lowered(&mut b, m)).collect();
                joins[blk].push((var, brought));
            }
        }
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut index = vec![usize::MAX; n];
        for (i, &blk) in order.iter().enumerate() {
            index[blk] = i;
        }
        let mut incoming = vec![Vec::new(); n];
        for (q, block) in p.blocks.iter().enumerate() {
            for (k, s) in block.exit.successors().into_iter().enumerate() {
                incoming[s].push((q, k == 0));
            }
        }
        // Natural loops: each back edge's header with the blocks that reach the edge's
        // source without passing the header (the graph is reducible: `structure`).
        let mut loops: HashMap<usize, Vec<bool>> = HashMap::new();
        for &q in &order {
            for s in p.blocks[q].exit.successors() {
                if index[s] > index[q] {
                    continue;
                }
                let set = loops.entry(s).or_insert_with(|| vec![false; order.len()]);
                set[index[s]] = true;
                let mut work = vec![q];
                while let Some(x) = work.pop() {
                    if index[x] == usize::MAX || std::mem::replace(&mut set[index[x]], true) {
                        continue;
                    }
                    work.extend(p.blocks[x].preds.iter().copied());
                }
            }
        }
        let within = (0..n)
            .map(|blk| {
                let mut hs: Vec<usize> =
                    loops.iter().filter(|(_, set)| index[blk] != usize::MAX && set[index[blk]]).map(|(&h, _)| h).collect();
                hs.sort_unstable();
                hs
            })
            .collect();
        if b.overflowed() {
            return Err("lane conditions too large".into());
        }
        Ok(Lanes {
            p,
            b,
            index,
            incoming,
            loops,
            within,
            joins,
            guards,
            reach,
            when,
            defs,
            own,
            walk_of: vec![None; n],
            walk_sets: Vec::new(),
        })
    }

//~ ray tracing
    /// Takes the lane atoms of these masks (each a compare's, by the value of its low dword) as
    /// the value given with it in every lane, as [`Self::new`] takes the proven compares of
    /// the per-lane resource loops.
    fn settle(&mut self, masks: &[(Value, bool)]) {
        let vars: Vec<(Bool, Bool)> = masks
            .iter()
            .filter_map(|&(v, holds)| Some((self.b.var(Atom::Lane(v))?, if holds { Bool::TRUE } else { Bool::FALSE })))
            .collect();
        if vars.is_empty() {
            return;
        }
        let b = &mut self.b;
        let fold = |b: &mut Bools, x: Bool| vars.iter().fold(x, |x, &(v, k)| b.compose(x, v, k));
        for g in self.guards.iter_mut().flatten().flatten() {
            *g = fold(b, *g);
        }
        for r in &mut self.reach {
            *r = fold(b, *r);
        }
        for w in self.when.iter_mut().flatten() {
            *w = fold(b, *w);
        }
        for m in self.joins.iter_mut().flatten().flat_map(|j| j.1.iter_mut()) {
            *m = fold(b, *m);
        }
    }

//~ end
    /// The sites' walks (each the blocks of one).
    fn set_walks(&mut self, walks: &[Vec<bool>]) {
        let reached = self.index.iter().filter(|&&i| i != usize::MAX).count();
        self.walk_sets = walks
            .iter()
            .map(|w| {
                let mut set = vec![false; reached];
                for (blk, _) in w.iter().enumerate().filter(|(_, x)| **x) {
                    if self.index[blk] != usize::MAX {
                        set[self.index[blk]] = true;
                    }
                }
                set
            })
            .collect();
        for (k, w) in walks.iter().enumerate() {
            for (blk, _) in w.iter().enumerate().filter(|(_, x)| **x) {
                self.walk_of[blk] = Some(k);
            }
        }
        // Which lanes reach code kept outside the walks is said of the program as it is, in
        // part by the walks' conditions, which the substitution takes away: what is left
        // holds for any value of them (a block's reach only ever says which lanes may run it).
        for blk in 0..self.reach.len() {
            if self.walk_of[blk].is_none() {
                self.reach[blk] = self.forget_walks(self.reach[blk]);
            }
        }
    }

    /// `c` with the atoms born in any walk forgotten.
    fn forget_walks(&mut self, c: Bool) -> Bool {
        if c == Bool::FALSE || c == Bool::TRUE {
            return c;
        }
        let walks = &self.walk_sets;
        self.b.forget_where(c, &|i| walks.iter().any(|w| w.get(i).copied().unwrap_or(false)))
    }

    fn or(&mut self, a: Bool, c: Bool) -> Bool {
        self.b.or(a, c)
    }

    fn and(&mut self, a: Bool, c: Bool) -> Bool {
        self.b.and(a, c)
    }

    fn not(&mut self, a: Bool) -> Bool {
        self.b.not(a)
    }

    /// What holds in a lane that leaves block `q` over its taken edge (`taken`) or the other.
    fn edge(&mut self, q: usize, taken: bool) -> Bool {
        match (self.when[q], self.p.blocks[q].exit) {
            (Some(w), Exit::Branch { taken: t, not_taken: nt }) if t != nt => {
                if taken {
                    w
                } else {
                    self.b.not(w)
                }
            }
            _ => Bool::TRUE,
        }
    }

    /// `c` with the atoms born in the loops of `headers` forgotten.
    fn forget_loops(&mut self, c: Bool, headers: &[usize]) -> Bool {
        if headers.is_empty() || c == Bool::FALSE || c == Bool::TRUE {
            return c;
        }
        let loops = &self.loops;
        let inside = |h: &usize, i: usize| loops.get(h).is_some_and(|set| set.get(i).copied().unwrap_or(false));
        self.b.forget_where(c, &|i| headers.iter().any(|h| inside(h, i)))
    }

    /// `c` with the atoms born in site `k`'s walk, and in the loops of `headers`, forgotten.
    fn forget_walk(&mut self, c: Bool, k: usize, headers: &[usize]) -> Bool {
        if c == Bool::FALSE || c == Bool::TRUE {
            return c;
        }
        let (loops, walk) = (&self.loops, &self.walk_sets[k]);
        let inside = |h: &usize, i: usize| loops.get(h).is_some_and(|set| set.get(i).copied().unwrap_or(false));
        self.b.forget_where(c, &|i| walk.get(i).copied().unwrap_or(false) || headers.iter().any(|h| inside(h, i)))
    }

    /// The headers of the loops holding `from` or `also` and not `to`.
    fn left(&self, from: usize, also: Option<usize>, to: usize) -> Vec<usize> {
        let mut hs: Vec<usize> = self.within[from].iter().chain(also.map_or(&[][..], |d| &self.within[d][..])).copied().collect();
        hs.retain(|h| !self.within[to].contains(h));
        hs.sort_unstable();
        hs.dedup();
        hs
    }

    /// Backwards over the edge into block `s` from its `n`-th predecessor: of the lanes at
    /// that predecessor's end, those that go to `s` and for which `c` then holds at `s`.
    fn carry_back(&mut self, c: Bool, s: usize, n: usize) -> Bool {
        if c == Bool::FALSE {
            return c;
        }
        let (q, taken) = self.incoming[s][n];
        let c = if self.index[s] <= self.index[q] {
            // back to the previous pass
            self.forget_loops(c, &[s])
        } else {
            // A mask joined at `s` is, in a lane that comes from `q`, the one `q` brings.
            let mut c = c;
            for k in 0..self.joins[s].len() {
                let (var, f) = (self.joins[s][k].0, self.joins[s][k].1[n]);
                c = self.b.compose(c, var, f);
            }
            // into a loop's first pass from before it
            if self.loops.contains_key(&s) { self.forget_loops(c, &[s]) } else { c }
        };
        let e = self.edge(q, taken);
        self.b.and(c, e)
    }

    /// Forwards over the same edge: of the lanes at the predecessor's end in which `c` holds
    /// (about a value defined in block `d`), those that arrive at `s` over it.
    fn carry_fwd(&mut self, c: Bool, s: usize, n: usize, d: Option<usize>) -> Bool {
        if c == Bool::FALSE {
            return c;
        }
        let (q, taken) = self.incoming[s][n];
        // Out of a walk, which the query replaces: what the walk's code says is gone.
        if let Some(k) = self.walk_of[q].filter(|&k| self.walk_of[s] != Some(k)) {
            let out = self.left(q, d, s);
            return self.forget_walk(c, k, &out);
        }
        let e = self.edge(q, taken);
        let c = self.b.and(c, e);
        let reach = self.reach[q];
        let c = self.b.and(c, reach);
        if self.index[s] <= self.index[q] {
            // into the next pass
            return self.forget_loops(c, &[s]);
        }
        let out = self.left(q, d, s);
        let mut c = self.forget_loops(c, &out);
        for k in 0..self.joins[s].len() {
            let (var, f) = (self.joins[s][k].0, self.joins[s][k].1[n]);
            let differ = self.b.xor(var, f);
            let same = self.b.not(differ);
            c = self.b.and(c, same);
        }
        c
    }

    /// `c`, which says in which lanes value `v` is so, where block `u` reads `v`: out of the
    /// loops holding its definition and not `u`.
    fn at_use(&mut self, c: Bool, v: Value, u: usize) -> Bool {
        match self.defs.get(&v) {
            Some(&d) if c != Bool::FALSE => {
                let out = self.left(d, None, u);
                self.forget_loops(c, &out)
            }
            _ => c,
        }
    }

    /// Whether some lane can run instruction `i` of block `blk` with `c` holding.
    fn runs(&mut self, blk: usize, i: usize, c: Bool) -> bool {
        if c == Bool::FALSE {
            return false;
        }
        let mut all = vec![(self.reach[blk], true), (c, true)];
        all.extend(self.guards[blk][i].map(|g| (g, true)));
        self.b.meet(&all)
    }

    /// The lanes in which what `inst` writes to `r` (block `blk`, index `i`) carries what
    /// `of` follows, where its new value carries it in `new`: a vector write under a guard is
    /// a choice per lane, the new value in the guard's lanes and the old one in the others;
    /// a write that keeps part of the old value or adds into it ([`old_reads`]) carries the
    /// old value in every lane. Only lanes that reach the block hold what it writes.
    fn written(&mut self, of: &HashMap<Value, Bool>, inst: &Inst, blk: usize, i: usize, r: Reg, new: Bool) -> Bool {
        let old = |s: &mut Self| match inst.read(r).and_then(|v| of.get(&v).map(|&c| (v, c))) {
            Some((v, c)) => s.at_use(c, v, blk),
            None => Bool::FALSE,
        };
        let c = match self.guards[blk][i] {
            _ if old_reads(inst).contains(&r) => {
                let old = old(self);
                self.b.or(new, old)
            }
            Some(g) if matches!(r, Reg::V(_)) => {
                let old = old(self);
                let ran = self.b.and(g, new);
                let ng = self.b.not(g);
                let kept = self.b.and(ng, old);
                self.b.or(ran, kept)
            }
            _ => new,
        };
        let reach = self.reach[blk];
        self.b.and(c, reach)
    }

    /// The lanes in which the registers `data` that `inst` (in block `blk`) reads carry what
    /// `of` follows. An instruction that reads other lanes' registers carries it in every
    /// lane if any lane's does.
    fn sources(&mut self, of: &HashMap<Value, Bool>, inst: &Inst, blk: usize, data: &[Reg]) -> Bool {
        let mut c = Bool::FALSE;
        for &(r, v) in &inst.reads {
            if let Some(&x) = of.get(&v).filter(|_| data.contains(&r)) {
                let x = self.at_use(x, v, blk);
                c = self.b.or(c, x);
            }
        }
        if c != Bool::FALSE && other_lanes(inst, &self.own) { Bool::TRUE } else { c }
    }

    /// The registers among `operands` through which `inst` (in block `blk`) reads a value
    /// `of` gives, each with the lanes in which it does: the lanes `of` gives where `inst`
    /// reads its own lane's register, every lane where it reads other lanes' (a read
    /// across lanes is a read in any lane).
    fn used(&mut self, of: &HashMap<Value, Bool>, inst: &Inst, blk: usize, operands: &[Reg]) -> Vec<(Reg, Bool)> {
        let anywhere = other_lanes(inst, &self.own);
        let mut out = Vec::new();
        for &(r, v) in inst.reads.iter().filter(|(r, _)| operands.contains(r)) {
            if let Some(&c) = of.get(&v).filter(|&&c| c != Bool::FALSE) {
                out.push((r, if anywhere { Bool::TRUE } else { self.at_use(c, v, blk) }));
            }
        }
        out
    }

    /// The lanes in which phi `ph` of block `blk` carries what `of` follows.
    fn phi(&mut self, of: &HashMap<Value, Bool>, blk: usize, ph: &crate::ir::Phi) -> Bool {
        let mut c = Bool::FALSE;
        for (n, a) in ph.args.iter().enumerate() {
            if let Some(&x) = of.get(a) {
                let d = self.defs.get(a).copied();
                let x = self.carry_fwd(x, blk, n, d);
                c = self.b.or(c, x);
            }
        }
        c
    }
}

/// Whether `inst` reads other lanes' registers: a cross-lane read (`v_readlane`, a first-lane
/// read other than a proven per-lane resource loop's, which the lowering makes the lane's
/// own), DPP, a lane permute.
fn other_lanes(inst: &Inst, own: &HashSet<Value>) -> bool {
    let name = inst.name();
    match &inst.fields {
        Fields::Valu(v) => {
            v.dpp.is_some()
                || name.starts_with("v_readlane")
                || name.starts_with("v_permlane")
                || name.starts_with("v_readfirstlane") && !inst.writes.iter().any(|w| own.contains(&w.1))
        }
        Fields::Ds { .. } => matches!(name, "ds_swizzle_b32" | "ds_permute_b32" | "ds_bpermute_b32"),
        _ => false,
    }
}

/// `of` with the lanes `c` added to value `v`'s; whether that changed it.
fn raise(lanes: &mut Lanes, of: &mut HashMap<Value, Bool>, v: Value, c: Bool) -> bool {
    if c == Bool::FALSE {
        return false;
    }
    let old = of.get(&v).copied().unwrap_or(Bool::FALSE);
    let new = lanes.or(old, c);
    if new == old {
        return false;
    }
    of.insert(v, new);
    true
}

/// `r` read in block `at` in the lanes `c`, added to `live`.
fn add_read(lanes: &mut Lanes, live: &mut Live, r: Reg, at: usize, c: Bool) {
    if c == Bool::FALSE {
        return;
    }
    let e = live.entry(r).or_default().entry(at).or_insert(Bool::FALSE);
    *e = lanes.or(*e, c);
}

/// Registers live into each block as one lane runs the program with each walk (`walks`, with
/// its E, X, site and body in `ends`) a query: E reads the query's inputs and EXEC and goes to
/// the loop head P; P goes to X', which writes the outputs and goes to X, and where the site
/// has a body, to P', which writes the candidate registers and goes to the body's first
/// instruction C; the body's instruction before J goes back to P, and J reads the decision
/// register. Each read that keeps a register live carries the lanes in
/// which it still sees the value (at first the read's guard); a vector write under a guard
/// takes the guard's lanes out of them, and the read goes when none is left; any other write
/// ends it. Carried backwards over an edge, a read keeps the lanes that take the edge
/// ([`Lanes::carry_back`]). A read for which `skip` holds does not count. Each live register
/// comes with its reads ([`may_read`] judges them). Also, per site, what is live at its
/// body's C.
fn lane_live_in(
    p: &Program,
    lanes: &mut Lanes,
    ends: &[End],
    skip: &dyn Fn(&Inst, Reg) -> bool,
) -> Result<(Vec<Live>, Vec<Live>), String> {
    let successors = |lanes: &mut Lanes, live: &[Live], b: usize| -> Result<Live, String> {
        let edges = match p.blocks[b].exit {
            Exit::Jump(t) => vec![(t, true)],
            Exit::Branch { taken, not_taken } => vec![(taken, true), (not_taken, false)],
            Exit::End => Vec::new(),
            Exit::Indirect => return Err("live out: an indirect branch".into()),
        };
        let mut now = Live::new();
        for (s, taken) in edges {
            let n = lanes.incoming[s].iter().position(|&e| e == (b, taken)).expect("an edge is an incoming edge");
            for (r, reads) in &live[s] {
                for (&at, &c) in reads {
                    let c = if at == ANYWHERE { Bool::TRUE } else { lanes.carry_back(c, s, n) };
                    add_read(lanes, &mut now, *r, at, c);
                }
            }
        }
        Ok(now)
    };
    let guarded: Vec<bool> = ends.iter().map(|end| entry_guarded(p, &lanes.guards, end.e)).collect();
    // Live at the loop head P of site `k`, as E (from before the loop) and J (over its back
    // edge) see it: what X' and P' leave live, with what the walk's atoms said forgotten.
    let head = |lanes: &mut Lanes, live: &[Live], at_c: &[Live], k: usize| -> Live {
        let end = &ends[k];
        let mut now = live[end.x].clone();
        if !guarded[k] {
            now.retain(|r, _| !end.site.output(*r));
        }
        if end.body.is_some() {
            for (r, reads) in &at_c[k] {
                if guarded[k] || !end.site.candidate(*r) {
                    for (&at, &c) in reads {
                        add_read(lanes, &mut now, *r, at, c);
                    }
                }
            }
        }
        for reads in now.values_mut() {
            for (&at, c) in reads.iter_mut() {
                if at != ANYWHERE {
                    *c = lanes.forget_walk(*c, k, &[]);
                }
            }
        }
        now
    };
    let mut live: Vec<Live> = vec![Default::default(); p.blocks.len()];
    let mut at_c: Vec<Live> = vec![Default::default(); ends.len()];
    let mut changed = true;
    while changed {
        // (past an overflow the conditions are wrong and the loop need not end)
        if lanes.b.overflowed() {
            return Err(TOO_LARGE.into());
        }
        changed = false;
        for b in (0..p.blocks.len()).rev() {
            if let Some(k) = ends.iter().position(|end| end.e == b) {
                let mut now = head(lanes, &live, &at_c, k);
                for r in ends[k].site.inputs().into_iter().chain([Reg::S(EXEC)]) {
                    add_read(lanes, &mut now, r, b, Bool::TRUE);
                }
                if now != live[b] {
                    live[b] = now;
                    changed = true;
                }
                continue;
            }
            if let Some((k, range)) =
                ends.iter().enumerate().find_map(|(k, end)| end.body.as_ref().filter(|r| r.blocks[b]).map(|r| (k, r)))
            {
                let from = if b == range.c.0 { range.c.1 } else { 0 };
                let (to, mut now) = if b == range.j.0 {
                    let mut after = head(lanes, &live, &at_c, k);
                    let decision = ends[k].site.body.as_ref().map_or(0, |body| body.decision);
                    add_read(lanes, &mut after, Reg::V(decision), b, Bool::TRUE);
                    (range.j.1, after)
                } else {
                    (p.blocks[b].insts.len(), successors(lanes, &live, b)?)
                };
                backward(p, lanes, b, from..to, &mut now, skip);
                let into = if b == range.c.0 { &mut at_c[k] } else { &mut live[b] };
                if now != *into {
                    *into = now;
                    changed = true;
                }
                continue;
            }
            if lanes.walk_of[b].is_some() {
                continue;
            }
            let mut now = successors(lanes, &live, b)?;
            backward(p, lanes, b, 0..p.blocks[b].insts.len(), &mut now, skip);
            if now != live[b] {
                live[b] = now;
                changed = true;
            }
        }
    }
    Ok((live, at_c))
}

/// [`lane_live_in`] over the instructions `range` of block `b`, from `now` (live after them)
/// to live before them.
fn backward(
    p: &Program,
    lanes: &mut Lanes,
    b: usize,
    range: std::ops::Range<usize>,
    now: &mut Live,
    skip: &dyn Fn(&Inst, Reg) -> bool,
) {
    let block = &p.blocks[b];
    for k in range.rev() {
        let inst = &block.insts[k];
        let guard = lanes.guards[b][k];
        for (r, _) in &inst.writes {
            let Some(reads) = now.get_mut(r) else { continue };
            match guard {
                // Under a guard, only the guard's lanes have the old value ended.
                Some(g) if matches!(r, Reg::V(_)) => {
                    let ng = lanes.not(g);
                    for (&at, c) in reads.iter_mut() {
                        if at != ANYWHERE {
                            *c = lanes.and(*c, ng);
                        }
                    }
                    reads.retain(|_, c| *c != Bool::FALSE);
                }
                _ => reads.retain(|&at, _| at == ANYWHERE),
            }
            if reads.is_empty() {
                now.remove(r);
            }
        }
//~ ray tracing
        // (a lane read of a lane in EXEC here sees what that lane, which runs this too, has here:
        // the way back of that lane is followed as each lane's)
        let anywhere = other_lanes(inst, &lanes.own) && !reads_running(block, k);
        for r in reads_of(p, inst) {
//~ was
//        let anywhere = other_lanes(inst, &lanes.own);
//        for r in reads_of(p, inst) {
//~ end
            if skip(inst, r) {
                continue;
            }
            if anywhere && matches!(r, Reg::V(_)) {
                add_read(lanes, now, r, ANYWHERE, Bool::TRUE);
            } else {
                add_read(lanes, now, r, b, guard.unwrap_or(Bool::TRUE));
            }
        }
    }
}

//~ ray tracing
/// Whether the instruction at `i` of `block` reads the register of a lane in EXEC there: a
/// first-lane read, or a lane read whose lane is the first of a mask ANDed with that EXEC.
fn reads_running(block: &Block, i: usize) -> bool {
    let inst = &block.insts[i];
    let Fields::Valu(v) = &inst.fields else { return false };
    if inst.name() == "v_readfirstlane_b32" {
        return true;
    }
    if inst.name() != "v_readlane_b32" {
        return false;
    }
    let made = |op: Option<&Operand>, by: &Inst, name: &str| -> Option<usize> {
        let [r] = op.map(regs_of)?[..] else { return None };
        let v = by.read(r)?;
        block.insts[..i].iter().position(|x| x.name() == name && x.write(r) == Some(v))
    };
    let Some(first) = made(v.src.get(1), inst, "s_ff1_i32_b32") else { return false };
    let Fields::Sop { src, .. } = &block.insts[first].fields else { return false };
    let Some(mask) = made(src.first(), &block.insts[first], "s_and_b32") else { return false };
    let Fields::Sop { src, .. } = &block.insts[mask].fields else { return false };
    src.iter().any(|s| regs_of(s) == [Reg::S(EXEC)]) && block.insts[mask..i].iter().all(|x| x.write(Reg::S(EXEC)).is_none())
}

/// Whether one of `reads` may see a value a lane holds when it enters X: some lane can enter
//~ was
///// Whether one of `reads` may see a value a lane holds when it enters X: some lane can enter
//~ end
/// X (`x_reach`: what holds there, with what the walk and the loops around X say forgotten)
/// and the read's block with what is left of the read's condition holding.
fn may_read(lanes: &mut Lanes, x_reach: Bool, reads: &Reads) -> bool {
    reads.iter().any(|(&at, &c)| {
        at == ANYWHERE || {
            let r = lanes.reach[at];
            lanes.b.meet(&[(x_reach, true), (r, true), (c, true)])
        }
    })
}

/// What holds in every lane entering site `k`'s X (block `x`), for [`may_read`].
fn x_reach(lanes: &mut Lanes, k: usize, x: usize) -> Bool {
    let r = lanes.reach[x];
    let around = lanes.within[x].clone();
    lanes.forget_walk(r, k, &around)
}

/// Whether a lane may reach block `e` outside EXEC (the query would then keep its outputs'
/// old values in that lane): the guard of E's first vector instruction, if no instruction
/// before it writes EXEC; otherwise taken as guarded.
fn entry_guarded(p: &Program, guards: &[Vec<Option<Bool>>], e: usize) -> bool {
    for (k, inst) in p.blocks[e].insts.iter().enumerate() {
        if inst.write(Reg::S(EXEC)).is_some() || guards[e][k].is_some() {
            return true;
        }
        if !matches!(inst.fields, Fields::Sop { .. } | Fields::Sopp { .. } | Fields::Smem { .. }) {
            return false;
        }
    }
    true
}

/// The registers whose values an ALU instruction's results carry as data, which the
/// derivation of [`Kept::derive`] follows: its sources, except a compare's (its result is a lane
/// mask) and a select's condition. `None`: not an ALU instruction.
fn data_sources(inst: &Inst) -> Option<Vec<Reg>> {
    let name = inst.name();
    let src: &[Operand] = match &inst.fields {
        Fields::Valu(_) if name.starts_with("v_cmp") => return Some(Vec::new()),
        Fields::Valu(v) if name == "v_cndmask_b32" => &v.src[..v.src.len().min(2)],
        Fields::Valu(v) => &v.src,
//~ ray tracing
        Fields::Sop { .. } if name.starts_with("s_cmp") || name.starts_with("s_bitcmp") => return Some(Vec::new()),
        // (the carry of an address's low word)
        Fields::Sop { src, .. } if matches!(name, "s_addc_u32" | "s_subb_u32") => {
            return Some(src.iter().flat_map(regs_of).chain([Reg::Scc]).collect());
        }
//~ was
//        Fields::Sop { .. } if name.starts_with("s_cmp") || name.starts_with("s_bitcmp") => return Some(Vec::new()),
//~ end
        Fields::Sop { src, .. } => src,
        _ => return None,
    };
    Some(src.iter().flat_map(regs_of).collect())
}

/// One step of following `tainted` forward through `block` (phis, then ALU results per
/// [`data_sources`]); whether anything was added.
fn follow(block: &Block, tainted: &mut HashSet<Value>) -> bool {
    let mut changed = false;
    for ph in &block.phis {
        if !tainted.contains(&ph.value) && ph.args.iter().any(|a| tainted.contains(a)) {
            tainted.insert(ph.value);
            changed = true;
        }
    }
    for inst in &block.insts {
        let Some(data) = data_sources(inst) else { continue };
        if inst.reads.iter().any(|(r, v)| data.contains(r) && tainted.contains(v)) {
            for w in &inst.writes {
                changed |= tainted.insert(w.1);
            }
        }
    }
    changed
}

/// The values the view load at `offset` writes (its descriptor's four dwords).
fn view_words(p: &Program, offset: usize) -> Result<HashSet<Value>, String> {
    let (_, view) = inst_at(p, offset).ok_or_else(|| format!("no instruction at the view load {offset:#x}"))?;
    if view.name() != "s_load_dwordx4" {
        return Err(format!("the view load at {offset:#x} is not s_load_dwordx4"));
    }
    Ok(view.writes.iter().map(|w| w.1).collect())
}

/// A listed load: of a structure's root, or of a field of the committed hit
/// (after X) or of the candidate (inside a body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listed {
    Root,
    Committed(Field),
    Candidate(Field),
}

impl Listed {
    fn field(self) -> Option<Field> {
        match self {
            Listed::Root => None,
            Listed::Committed(f) | Listed::Candidate(f) => Some(f),
        }
    }
}

/// The listed loads of a program's sites: (offset, site, what).
fn listed_loads(sites: &[Site]) -> Vec<(usize, usize, Listed)> {
    let mut out = Vec::new();
    for (k, site) in sites.iter().enumerate() {
        out.extend(site.roots.iter().map(|&o| (o, k, Listed::Root)));
        out.extend(site.loads.iter().map(|&(o, f)| (o, k, Listed::Committed(f))));
        if let Some(body) = &site.body {
            out.extend(body.loads.iter().map(|&(o, f)| (o, k, Listed::Candidate(f))));
        }
    }
    out
}

/// The value of an integer constant operand.
fn constant(op: &Operand) -> Option<u32> {
    match *op {
        Operand::Const(c @ 128..=192) => Some(u32::from(c - 128)),
        Operand::Const(c @ 193..=208) => Some((192 - i32::from(c)) as u32),
        Operand::Literal(x) => Some(x),
        _ => None,
    }
}

/// The code a substitution keeps, for following values through it: everything outside the
/// walks, and the bodies; each walk taken as its query.
struct Kept<'a> {
    p: &'a Program,
    sites: &'a [Site],
    walks: &'a [Vec<bool>],
    ranges: &'a [Option<Range>],
    order: Vec<usize>,
}

impl Kept<'_> {
    fn inst(&self, b: usize, i: usize) -> bool {
        !self.walks.iter().any(|w| w[b]) || self.ranges.iter().flatten().any(|r| r.contains(b, i))
    }

    fn phis(&self, b: usize) -> bool {
        !self.walks.iter().any(|w| w[b]) || self.ranges.iter().flatten().any(|r| r.phis(b))
    }

    /// The kept instructions, with block and index.
    fn insts(&self) -> impl Iterator<Item = (usize, usize, &Inst)> + '_ {
        self.order.iter().flat_map(move |&b| {
            self.p.blocks[b].insts.iter().enumerate().filter(move |(i, _)| self.inst(b, *i)).map(move |(i, inst)| (b, i, inst))
        })
    }

    /// The values a walk, taken as its query, passes on: each value entering E (from outside
    /// the walk) in a register the query does not write reaches every write of that register
    /// in the walk, and so does, where the site has a body, the value the body leaves in it at
    /// J (the query's loop takes it round to the next pass and to X). A candidate register is
    /// not passed on: the query writes it before each pass of the body, which reads the
    /// candidate there, and check 4 finds that nothing reads it after X. With each value, the
    /// lanes in which a value it passes on carries what `of` follows.
    fn through(&self, lanes: &mut Lanes, of: &HashMap<Value, Bool>) -> Vec<(Value, Bool)> {
        let mut out = Vec::new();
        for (k, (site, w)) in self.sites.iter().zip(self.walks).enumerate() {
            let Some(e) = block_at(self.p, site.entry) else { continue };
            let block = &self.p.blocks[e];
            for ph in &block.phis {
                if !site.meaning(ph.reg).is_none_or(Meaning::reads_entry) || site.candidate(ph.reg) {
                    continue;
                }
                let mut c = Bool::FALSE;
                for (n, (q, a)) in block.preds.iter().zip(&ph.args).enumerate() {
                    if let Some(&x) = of.get(a).filter(|_| !w[*q]) {
                        let d = lanes.defs.get(a).copied();
                        let x = lanes.carry_fwd(x, e, n, d);
                        c = lanes.or(c, x);
                    }
                }
                // (round the query's loop from J: what the body's pass said is gone)
                if let Some(range) = &self.ranges[k]
                    && let Some(v) = body_value_at_j(self.p, range, ph.reg)
                    && let Some(&x) = of.get(&v)
                {
                    let x = lanes.forget_walk(x, k, &[]);
                    c = lanes.or(c, x);
                }
                if c == Bool::FALSE {
                    continue;
                }
                // (the walk's own values: a body's are its code's, which is kept)
                for (b, wb) in self.p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
                    if !self.phis(b) {
                        out.extend(wb.phis.iter().filter(|q| q.reg == ph.reg).map(|q| (q.value, c)));
                    }
                    let walk = wb.insts.iter().enumerate().filter(|(i, _)| !self.inst(b, *i));
                    out.extend(walk.filter_map(|(_, i)| i.write(ph.reg)).map(|v| (v, c)));
                }
            }
        }
        out
    }

    /// The lanes in which each value of the kept code derives from `seeds`,
    /// followed forward until nothing changes: through phis (over each edge, the lanes
    /// that take it), the data operands of ALU instructions ([`data_sources`]), the old value
    /// of a vector register written under a guard (in the lanes outside the guard,
    /// [`Lanes::written`]) and the walks ([`Self::through`]). Each condition errs toward
    /// "derived": it is the union of what every way to the value gives.
//~ ray tracing
    fn derive(&self, lanes: &mut Lanes, seeds: &HashSet<Value>) -> HashMap<Value, Bool> {
        self.derive_in(lanes, seeds.iter().map(|&v| (v, Bool::TRUE)).collect())
    }

    /// [`Self::derive`] from values each in the lanes given with it.
    fn derive_in(&self, lanes: &mut Lanes, seeds: HashMap<Value, Bool>) -> HashMap<Value, Bool> {
        let mut of = seeds;
//~ was
//    fn derive(&self, lanes: &mut Lanes, seeds: &HashSet<Value>) -> HashMap<Value, Bool> {
//        let mut of: HashMap<Value, Bool> = seeds.iter().map(|&v| (v, Bool::TRUE)).collect();
//~ end
        let mut changed = true;
        // (past an overflow the conditions are wrong and the loop need not end: the caller
        // fails on it)
        while changed && !lanes.b.overflowed() {
            changed = false;
            for &b in &self.order {
                let block = &self.p.blocks[b];
                if self.phis(b) {
                    for ph in &block.phis {
                        let c = lanes.phi(&of, b, ph);
                        changed |= raise(lanes, &mut of, ph.value, c);
                    }
                }
                for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| self.inst(b, *i)) {
                    let new = match data_sources(inst) {
                        Some(data) => lanes.sources(&of, inst, b, &data),
                        None => Bool::FALSE,
                    };
                    for &(r, w) in &inst.writes {
                        let c = lanes.written(&of, inst, b, i, r, new);
                        changed |= raise(lanes, &mut of, w, c);
                    }
                }
            }
            for (v, c) in self.through(lanes, &of) {
                changed |= raise(lanes, &mut of, v, c);
            }
        }
        of
    }

    /// Whether `inst` (block `b`, index `i`) reads as an operand a value `of` gives (a
    /// load's old destination value is not its address; its address register may be its
    /// destination), where some lane can run it so: in the lanes `of` gives, or in any lane
    /// for an instruction that reads other lanes' registers.
    fn reads(&self, lanes: &mut Lanes, of: &HashMap<Value, Bool>, b: usize, i: usize) -> bool {
        let inst = &self.p.blocks[b].insts[i];
        let operands = crate::ir::operand_reads(self.p, inst);
        let c = lanes.used(of, inst, b, &operands).iter().fold(Bool::FALSE, |u, &(_, c)| lanes.or(u, c));
        lanes.runs(b, i, c)
    }
}

/// The value register `r` holds at a body's J where the body wrote it on the way from C
/// (the value of a write or of a phi of the body's); `None` where it holds what entered C.
/// (A block without a phi of `r` has the same value of it from each predecessor.)
fn body_value_at_j(p: &Program, range: &Range, r: Reg) -> Option<Value> {
    let (mut b, mut end) = range.j;
    for _ in 0..p.blocks.len() {
        let from = if b == range.c.0 { range.c.1 } else { 0 };
        if let Some(v) = p.blocks[b].insts[from..end.max(from)].iter().rev().find_map(|i| i.write(r)) {
            return Some(v);
        }
        if !range.phis(b) {
            return None;
        }
        if let Some(ph) = p.blocks[b].phis.iter().find(|ph| ph.reg == r) {
            return Some(ph.value);
        }
        b = *p.blocks[b].preds.first()?;
        end = p.blocks[b].insts.len();
    }
    None
}

//~ ray tracing
/// The sites of a ring ([`Site::pair`]) share the registers their committed fields are in, which
/// hold those of the last one a lane ran. So no listed load after one of them may take its
/// address, in a lane that ran it, from what another left before it.
fn last_hits(
    kept: &Kept,
    lanes: &mut Lanes,
    at: &HashMap<usize, (usize, Listed, usize, usize)>,
    committed: &[HashSet<Value>],
) -> Result<(), String> {
    let p = kept.p;
    for k in 0..kept.sites.len() {
        let ring = ring(kept.sites, k).unwrap_or_default();
        if ring.len() < 2 || ring.iter().min() != Some(&k) {
            continue;
        }
        let mut loads: Vec<(usize, usize, usize, bool)> = at
            .iter()
            .filter_map(|(&o, &(s, what, b, i))| match what {
                Listed::Committed(f) if ring.contains(&s) => Some((o, b, i, f == Field::Base)),
                _ => None,
            })
            .collect();
        loads.sort_unstable();
        let mut seeds: HashSet<Value> = ring.iter().flat_map(|&m| committed[m].iter().copied()).collect();
        seeds.extend(loads.iter().filter(|l| l.3).map(|l| p.blocks[l.1].insts[l.2].writes[0].1));
        let made = kept.derive(lanes, &seeds);
        for &m in &ring {
            let w = &kept.walks[m];
            let (Some(e), Some(x)) = (block_at(p, kept.sites[m].entry), block_at(p, kept.sites[m].exit)) else { continue };
            let spread = |from: &[usize], next: &dyn Fn(usize) -> Vec<usize>| {
                let (mut seen, mut stack) = (vec![false; p.blocks.len()], from.to_vec());
                while let Some(b) = stack.pop() {
                    if !w[b] && !std::mem::replace(&mut seen[b], true) {
                        stack.extend(next(b));
                    }
                }
                seen
            };
            let before = spread(&p.blocks[e].preds, &|b| p.blocks[b].preds.clone());
            let after = spread(&[x], &|b| p.blocks[b].exit.successors().to_vec());
            // What is there before it, in the lanes that run it.
            let ran = lanes.reach[e];
            let mut there = HashMap::new();
            for (&v, &c) in &made {
                if lanes.defs.get(&v).is_some_and(|&d| before[d]) {
                    let c = lanes.b.and(c, ran);
                    if c != Bool::FALSE {
                        there.insert(v, c);
                    }
                }
            }
            let there = kept.derive_in(lanes, there);
            for &(o, b, i, _) in &loads {
                if after[b] && kept.reads(lanes, &there, b, i) {
                    return Err(format!("the load at {o:#x} may read an earlier walk's hit after the walk at {:#x}", kept.sites[m].entry));
                }
            }
        }
    }
    Ok(())
}

/// The values the part of a walk outside its body writes to the registers `regs`.
fn walk_values(p: &Program, w: &[bool], body: Option<&Range>, regs: &[Reg]) -> HashSet<Value> {
    let mut out = HashSet::new();
    let ours = |r: Reg| regs.contains(&r);
//~ was
///// The values the part of a walk outside its body writes to the registers `regs`.
//fn walk_values(p: &Program, w: &[bool], body: Option<&Range>, regs: &[u8]) -> HashSet<Value> {
//    let mut out = HashSet::new();
//    let ours = |r: Reg| matches!(r, Reg::V(v) if regs.contains(&v));
//~ end
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
        if body.is_none_or(|r| !r.phis(b)) {
            out.extend(block.phis.iter().filter(|ph| ours(ph.reg)).map(|ph| ph.value));
        }
        for (_, inst) in block.insts.iter().enumerate().filter(|(i, _)| body.is_none_or(|r| !r.contains(b, *i))) {
            out.extend(inst.writes.iter().filter(|w| ours(w.0)).map(|w| w.1));
        }
    }
    out
}

/// Whether `inst` reads one of `values` as an operand (a load's old destination value is
/// not its address; its address register may be its destination).
fn reads_any(p: &Program, inst: &Inst, values: &HashSet<Value>) -> bool {
    let operands = crate::ir::operand_reads(p, inst);
    inst.reads.iter().any(|&(r, v)| values.contains(&v) && operands.contains(&r))
}

/// The checks of the structure's memory:
/// - each site's walk starts from its listed view: in the 64-bit form the node test's node
///   address, in the 32-bit form its descriptor's base, derives from the view load's words;
/// - every memory access in the code kept (outside the walks, and the bodies) whose
///   address derives from a structure view, a node pointer a walk leaves, a candidate's node
///   pointer or a loaded base is a listed load: a root load, a `global_load_dword` or
///   `s_load_dword` outside the walks whose address comes from its own site's view; a
///   committed field load, a `global_load_dword` outside the walks whose address comes from
///   the committed pointers of its site or pair; a candidate field load, a
///   `global_load_dword` in its site's body whose address comes from the candidate's
///   pointers;
/// - a node pointer's value is read only by the committed-status test (the pointer itself,
///   not a value made from it), by address arithmetic, and by compares whose results only
///   choose between values (the condition of a select): what derives from it ends in
///   listed loads' addresses;
/// - a field load whose value has bits the query does not give ([`Field::unknown`]) is used
///   only by an AND with a constant, a right shift by a constant or a bit-field extract of
///   constants that drops them.
///
/// Derives: through phis and the data operands of ALU instructions (a compare's result and
/// a select's condition carry nothing), and a walk, taken as its query, passes on what
/// enters E in a register it does not give as an output.
fn memory_check(
    entry: &Entry,
    p: &Program,
    lanes: &mut Lanes,
    walks: &[Vec<bool>],
    ranges: &[Option<Range>],
) -> Result<(), String> {
    let sites = entry.sites;
    let inside = |b: usize| walks.iter().any(|w| w[b]);
    let order = crate::ir::reverse_postorder(&p.blocks);
    let kept = Kept { p, sites, walks, ranges, order: order.clone() };
    // The view each walk starts from.
    let mut views: Vec<HashSet<Value>> = Vec::new();
    for site in sites {
        let words = view_words(p, site.view)?;
        let mut from = words.clone();
        while order.iter().fold(false, |c, &b| follow(&p.blocks[b], &mut from) | c) {}
        let (_, test) = inst_at(p, site.test).expect("checked in check_site");
        let feeds = match (&test.fields, site.bottom) {
            (Fields::Image { addr, .. }, None) => {
                addr.iter().flat_map(regs_of).take(2).any(|r| test.read(r).is_some_and(|v| from.contains(&v)))
            }
            (Fields::Image { rsrc, .. }, Some(_)) => {
                regs_of(rsrc).first().is_some_and(|&r| test.read(r).is_some_and(|v| from.contains(&v)))
            }
            _ => false,
        };
        if !feeds {
            return Err(format!(
                "the node test at {:#x} does not take its nodes from the view loaded at {:#x}",
                site.test, site.view
            ));
        }
        views.push(words);
    }
    // The listed loads, each where and what it must be.
    let mut at: HashMap<usize, (usize, Listed, usize, usize)> = HashMap::new();
    for (o, k, what) in listed_loads(sites) {
        let (b, i) = unique_inst(p, o).ok_or_else(|| format!("no single instruction at the listed load {o:#x}"))?;
        let load = &p.blocks[b].insts[i];
//~ ray tracing
        let ok = match what {
            Listed::Root => !inside(b) && matches!(load.name(), "global_load_dword" | "s_load_dword"),
            Listed::Committed(f) => !inside(b) && load.name() == f.load_name(),
            // (a body's loads are of one dword: the query's candidate gives no corner or row)
            Listed::Candidate(f) => {
                ranges[k].as_ref().is_some_and(|r| r.contains(b, i)) && f.dwords() == 1 && load.name() == "global_load_dword"
            }
        };
        if !ok {
            return Err(match what {
                Listed::Root => format!("the root load at {o:#x} is not a global_load_dword or s_load_dword outside the walk"),
                Listed::Committed(f) => format!("the field load at {o:#x} is not a {} outside the walks", f.load_name()),
                Listed::Candidate(f) if f.dwords() > 1 => {
                    format!("the candidate's field load at {o:#x} reads {f:?}, which the query's candidate does not give")
                }
                Listed::Candidate(_) => format!("the candidate's field load at {o:#x} is not a global_load_dword in its body"),
            });
        }
        // (its VGPRs, one after another)
        let vgprs = |n: u8| {
            load.writes.len() == usize::from(n)
                && match load.writes[0].0 {
                    Reg::V(first) => (0..n).all(|k| load.writes[usize::from(k)].0 == Reg::V(first.wrapping_add(k))),
                    _ => false,
                }
        };
        if what.field().is_some_and(|f| !vgprs(f.dwords())) {
            return Err(format!("the field load at {o:#x} writes other than its VGPRs"));
        }
//~ was
//        let ok = match what {
//            Listed::Root => !inside(b) && matches!(load.name(), "global_load_dword" | "s_load_dword"),
//            Listed::Committed(_) => !inside(b) && load.name() == "global_load_dword",
//            Listed::Candidate(_) => {
//                ranges[k].as_ref().is_some_and(|r| r.contains(b, i)) && load.name() == "global_load_dword"
//            }
//        };
//        if !ok {
//            return Err(match what {
//                Listed::Root => format!("the root load at {o:#x} is not a global_load_dword or s_load_dword outside the walk"),
//                Listed::Committed(_) => format!("the field load at {o:#x} is not a global_load_dword outside the walks"),
//                Listed::Candidate(_) => format!("the candidate's field load at {o:#x} is not a global_load_dword in its body"),
//            });
//        }
//        if what != Listed::Root && !matches!(load.writes[..], [(Reg::V(_), _)]) {
//            return Err(format!("the field load at {o:#x} writes other than one VGPR"));
//        }
//~ end
        if at.insert(o, (k, what, b, i)).is_some() {
            return Err(format!("the load at {o:#x} is listed twice"));
        }
    }
    let loaded = |pick: &dyn Fn(usize, Listed) -> bool| -> HashSet<Value> {
        at.values().filter(|&&(k, what, _, _)| pick(k, what)).map(|&(_, _, b, i)| p.blocks[b].insts[i].writes[0].1).collect()
    };
    // The node pointers: those the walk's part outside the body leaves in the committed
    // outputs, and in the candidate registers.
//~ ray tracing
    let pointer_regs = |list: &[(u8, Meaning)]| -> Vec<Reg> { list.iter().filter(|o| o.1.pointer()).map(|o| Reg::V(o.0)).collect() };
//~ was
//    let pointer_regs = |list: &[(u8, Meaning)]| -> Vec<u8> { list.iter().filter(|o| o.1.pointer()).map(|o| o.0).collect() };
//~ end
    let committed: Vec<HashSet<Value>> = sites
        .iter()
        .enumerate()
        .map(|(k, s)| walk_values(p, &walks[k], ranges[k].as_ref(), &pointer_regs(s.outputs)))
        .collect();
    let candidate: Vec<HashSet<Value>> = sites
        .iter()
        .enumerate()
        .map(|(k, s)| {
//~ ray tracing
            let mut regs = s.body.as_ref().map_or_else(Vec::new, |b| pointer_regs(b.candidates));
            regs.extend(s.body.iter().flat_map(|b| b.scalars).map(|c| Reg::S(c.0)));
            walk_values(p, &walks[k], ranges[k].as_ref(), &regs)
        })
        .collect();
    // (of those, the scalars that are no pointer themselves)
    let words: HashSet<Value> = sites
        .iter()
        .enumerate()
        .flat_map(|(k, s)| {
            let regs: Vec<Reg> =
                s.body.iter().flat_map(|b| b.scalars).filter(|c| c.1 == Scalar::Address).map(|c| Reg::S(c.0)).collect();
            walk_values(p, &walks[k], ranges[k].as_ref(), &regs)
        })
        .collect();
//~ was
//            let regs = s.body.as_ref().map_or_else(Vec::new, |b| pointer_regs(b.candidates));
//            walk_values(p, &walks[k], ranges[k].as_ref(), &regs)
//        })
//        .collect();
//~ end
    let bases = loaded(&|_, what| what.field() == Some(Field::Base));
    // Every access through an address from the structures is listed: every one some lane
    // can run with its address so derived.
    let mut seeds: HashSet<Value> = views.iter().flatten().copied().collect();
    seeds.extend(committed.iter().flatten());
    seeds.extend(candidate.iter().flatten());
    seeds.extend(bases.iter());
    let tainted = kept.derive(lanes, &seeds);
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    for (b, i) in insts {
        let inst = &p.blocks[b].insts[i];
        if !kept.reads(lanes, &tainted, b, i) {
            continue;
        }
        let memory = matches!(
            inst.fields,
            Fields::Smem { .. } | Fields::Flat { .. } | Fields::Buffer { .. } | Fields::Image { .. } | Fields::Ds { .. }
        );
        if memory && !at.contains_key(&inst.machine.offset) {
            return Err(format!(
                "an unlisted access at {:#x} ({}) through an address from a structure view or a node pointer",
                inst.machine.offset,
                inst.name()
            ));
        }
        if matches!(inst.fields, Fields::Exp { .. }) {
            return Err(format!("an export at {:#x} of a structure address", inst.machine.offset));
        }
    }
    // Each listed load's address from its own site: a root from its view (followed outside
    // the walks), a field from its site's (or pair's) pointers and the bases loaded through
    // them.
//~ ray tracing
    let group = |k: usize| -> Vec<usize> { ring(sites, k).unwrap_or_else(|| vec![k]) };
//~ was
//    let group = |k: usize| -> Vec<usize> { std::iter::once(k).chain(sites[k].pair).collect() };
//~ end
//~ ray tracing
    let mut derived_from: HashMap<(bool, usize), HashMap<Value, Bool>> = HashMap::new();
    for (&o, &(k, what, b, i)) in &at {
        let (from, whose) = match what {
//~ was
//    for (&o, &(k, what, b, i)) in &at {
//        let (from, whose) = match what {
//~ end
            Listed::Root => (views[k].clone(), "view"),
            Listed::Committed(_) => {
                let g = group(k);
                let mut from: HashSet<Value> = g.iter().flat_map(|&s| committed[s].iter().copied()).collect();
                from.extend(loaded(&|s, w| g.contains(&s) && w == Listed::Committed(Field::Base)));
                (from, "committed pointers")
            }
            Listed::Candidate(_) => {
                let mut from = candidate[k].clone();
                from.extend(loaded(&|s, w| s == k && w == Listed::Candidate(Field::Base)));
                (from, "candidate's pointers")
            }
        };
        let derived = if what == Listed::Root {
            let mut from = from;
            while order.iter().filter(|&&b| !inside(b)).fold(false, |c, &b| follow(&p.blocks[b], &mut from) | c) {}
            reads_any(p, &p.blocks[b].insts[i], &from)
        } else {
//~ ray tracing
            // (the same for every load of one site, or of one ring)
            let body = matches!(what, Listed::Candidate(_));
            let of = (body, if body { k } else { group(k).into_iter().min().unwrap_or(k) });
            let from = &*derived_from.entry(of).or_insert_with(|| kept.derive(lanes, &from));
            kept.reads(lanes, from, b, i)
//~ was
//            let from = kept.derive(lanes, &from);
//            kept.reads(lanes, &from, b, i)
//~ end
        };
        if !derived {
            return Err(match what {
                Listed::Root => format!("the root load at {o:#x} does not take its address from its site's view"),
                _ => format!("the load at {o:#x} does not take its address from its site's {whose}"),
            });
        }
    }
//~ ray tracing
    last_hits(&kept, lanes, &at, &committed)?;
    pointer_uses(p, &kept, lanes, &at, &committed, &candidate, &bases, &words)?;
//~ was
//    pointer_uses(p, &kept, lanes, &at, &committed, &candidate, &bases)?;
//~ end
    unknown_bits(p, &kept, lanes, &at)
}

/// The uses of the node pointers' values (committed and candidate) and of the bases loaded
/// through them ([`memory_check`]). What derives from them is followed by [`Kept::derive`],
/// each value with the lanes in which it does; a use counts only if
/// some lane can run it with that condition holding.
fn pointer_uses(
    p: &Program,
    kept: &Kept,
    lanes: &mut Lanes,
    at: &HashMap<usize, (usize, Listed, usize, usize)>,
    committed: &[HashSet<Value>],
    candidate: &[HashSet<Value>],
//~ ray tracing
    bases: &HashSet<Value>,
    words: &HashSet<Value>,
) -> Result<(), String> {
//~ was
//    bases: &HashSet<Value>,
//) -> Result<(), String> {
//~ end
    // Values made from a pointer; those that are not the pointer itself (a copy, or a join
    // with values not made from one); compare results that only choose. Each with its lanes.
    let mut made: HashMap<Value, Bool> =
        committed.iter().chain(candidate).flatten().chain(bases).map(|&v| (v, Bool::TRUE)).collect();
//~ ray tracing
    let mut inexact: HashMap<Value, Bool> = bases.iter().chain(words).map(|&v| (v, Bool::TRUE)).collect();
//~ was
//    let mut inexact: HashMap<Value, Bool> = bases.iter().map(|&v| (v, Bool::TRUE)).collect();
//~ end
    let mut chooser: HashMap<Value, Bool> = HashMap::new();
    let compare = |inst: &Inst| inst.name().starts_with("v_cmp") || inst.name().starts_with("s_cmp") || inst.name().starts_with("s_bitcmp");
    let select_condition = |inst: &Inst, r: Reg| {
        inst.name() == "v_cndmask_b32" && data_sources(inst).is_some_and(|d| !d.contains(&r))
    };
//~ ray tracing
    // (for the tests of a triangle pointer's kind, [`kind_test`])
    let (hits, def) = (hit_pointers(kept), kept_defs(kept));
//~ end
    let union = |lanes: &mut Lanes, all: &[(Reg, Bool)]| all.iter().fold(Bool::FALSE, |u, &(_, c)| lanes.or(u, c));
    let mut changed = true;
    while changed && !lanes.b.overflowed() {
        changed = false;
        for &b in &kept.order {
            let block = &p.blocks[b];
            if kept.phis(b) {
                for ph in &block.phis {
                    let c = lanes.phi(&made, b, ph);
                    changed |= raise(lanes, &mut made, ph.value, c);
                    let c = lanes.phi(&inexact, b, ph);
                    changed |= raise(lanes, &mut inexact, ph.value, c);
                    // (a mask joined from a chooser's lanes chooses in them)
                    let c = lanes.phi(&chooser, b, ph);
                    changed |= raise(lanes, &mut chooser, ph.value, c);
                }
            }
            for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| kept.inst(b, *i)) {
                let operands = reads_of(p, inst);
                let read = lanes.used(&made, inst, b, &operands);
                let conditions: Vec<(Reg, Bool)> =
                    lanes.used(&chooser, inst, b, &operands).into_iter().filter(|&(r, _)| select_condition(inst, r)).collect();
                let chosen = union(lanes, &conditions);
                let (mut new_made, mut new_inexact) = (Bool::FALSE, Bool::FALSE);
//~ ray tracing
                if !read.is_empty()
                    && compare(inst)
                    && !read.iter().all(|&(r, _)| status_test(inst, r))
                    && kind_test(p, inst, &def, &hits).is_none()
                {
//~ was
//                if !read.is_empty() && compare(inst) && !read.iter().all(|&(r, _)| status_test(inst, r)) {
//~ end
                    // (a compare's lane bit, where it runs)
                    let c = union(lanes, &read);
                    let c = match lanes.guards[b][i] {
                        Some(g) => lanes.and(g, c),
                        None => c,
                    };
                    for w in &inst.writes {
                        changed |= raise(lanes, &mut chooser, w.1, c);
                    }
                } else if read.iter().any(|&(r, _)| !status_test(inst, r))
                    && data_sources(inst).is_some_and(|d| read.iter().any(|(r, _)| d.contains(r)))
                    || chosen != Bool::FALSE
                {
                    // (a copy of the pointer itself is the pointer)
                    let copy = inst.name() == "v_mov_b32"
                        && matches!(inst.fields, Fields::Valu(ref v) if v.sdwa.is_none() && v.dpp.is_none());
                    let all = union(lanes, &read);
                    new_made = lanes.or(all, chosen);
                    let not_itself = if copy {
                        let from = lanes.used(&inexact, inst, b, &operands);
                        union(lanes, &from)
                    } else {
                        all
                    };
                    new_inexact = lanes.or(not_itself, chosen);
                }
                // (a guarded write keeps the old value in the other lanes, made or not)
                for &(r, w) in &inst.writes {
                    let c = lanes.written(&made, inst, b, i, r, new_made);
                    changed |= raise(lanes, &mut made, w, c);
                    let c = lanes.written(&inexact, inst, b, i, r, new_inexact);
                    changed |= raise(lanes, &mut inexact, w, c);
                }
            }
        }
        for (v, c) in kept.through(lanes, &made) {
            changed |= raise(lanes, &mut made, v, c);
        }
        for (v, c) in kept.through(lanes, &inexact) {
            changed |= raise(lanes, &mut inexact, v, c);
        }
        for (v, c) in kept.through(lanes, &chooser) {
            changed |= raise(lanes, &mut chooser, v, c);
        }
    }
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    for (b, i) in insts {
        let inst = &p.blocks[b].insts[i];
        let operands = reads_of(p, inst);
        let o = inst.machine.offset;
        for (r, c) in lanes.used(&chooser, inst, b, &operands) {
            if !select_condition(inst, r) && lanes.runs(b, i, c) {
                return Err(format!(
                    "a compare of a node pointer's value chooses other than between values: {r:?} at {o:#x} ({})",
                    inst.name()
                ));
            }
        }
        for (r, c) in lanes.used(&made, inst, b, &operands) {
            if !lanes.runs(b, i, c) {
                continue;
            }
            let ok = if status_test(inst, r) {
                let c = lanes.used(&inexact, inst, b, &[r]).first().map_or(Bool::FALSE, |u| u.1);
                !lanes.runs(b, i, c)
            } else {
                compare(inst)
                    || data_sources(inst).is_some_and(|d| d.contains(&r))
                    || at.get(&o).is_some_and(|&(_, what, _, _)| what != Listed::Root)
            };
            if !ok {
                return Err(format!(
                    "a node pointer's value is used other than by the status test or as a listed load's address: {r:?} at {o:#x} ({})",
                    inst.name()
                ));
            }
        }
    }
    Ok(())
}

/// [`memory_check`]'s last item: no use of a field load keeps bits the query does not give.
///
/// The loaded value is followed as it is, with the lanes in which each value holds it (the
/// load's own value where the load runs): into phis and, in the lanes outside its guard,
/// through a vector write under a guard (the old value kept), and through the walks
/// ([`Kept::through`]); not through any instruction that computes from it, each of which is
/// a use. A use counts where some lane can run it with the value there.
fn unknown_bits(
    p: &Program,
    kept: &Kept,
    lanes: &mut Lanes,
    at: &HashMap<usize, (usize, Listed, usize, usize)>,
) -> Result<(), String> {
//~ ray tracing
    let mut loads: Vec<(usize, Listed, usize, usize, u32)> = at
        .iter()
        .filter_map(|(&o, &(_, what, b, i))| Some((o, what, b, i, what.field()?.unknown())))
        .collect();
    loads.sort_unstable_by_key(|l| l.0);
//~ was
//    let mut loads: Vec<(usize, Listed, usize, usize)> = at.iter().map(|(&o, &(_, what, b, i))| (o, what, b, i)).collect();
//    loads.sort_unstable_by_key(|l| l.0);
//~ end
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
//~ ray tracing
    // (a sum with such a value, which then is not known from the lowest of those bits on, is
    // followed on as the load is)
    let mut followed: HashSet<(usize, usize, usize, u32)> = HashSet::new();
    while let Some((o, what, b, i, unknown)) = loads.pop() {
        let Some(field) = what.field() else { continue };
        if !followed.insert((o, b, i, unknown)) {
            continue;
        }
        if unknown == 0 {
//~ was
//    for (o, what, b, i) in loads {
//        let Some(field) = what.field() else { continue };
//        let unknown = field.unknown();
//        if unknown == 0 {
//~ end
            continue;
        }
        // (the load's own value holds the field where it runs; elsewhere its old value)
        let mut holds: HashMap<Value, Bool> = HashMap::new();
        let mut changed = true;
        while changed && !lanes.b.overflowed() {
            changed = false;
            for &blk in &kept.order {
                let block = &p.blocks[blk];
                if kept.phis(blk) {
                    for ph in &block.phis {
                        let c = lanes.phi(&holds, blk, ph);
                        changed |= raise(lanes, &mut holds, ph.value, c);
                    }
                }
                for (k, inst) in block.insts.iter().enumerate().filter(|(k, _)| kept.inst(blk, *k)) {
                    let new = if (blk, k) == (b, i) { Bool::TRUE } else { Bool::FALSE };
                    for &(r, w) in &inst.writes {
                        let c = lanes.written(&holds, inst, blk, k, r, new);
                        changed |= raise(lanes, &mut holds, w, c);
                    }
                }
            }
            for (v, c) in kept.through(lanes, &holds) {
                changed |= raise(lanes, &mut holds, v, c);
            }
        }
        if lanes.b.overflowed() {
            return Err(TOO_LARGE.into());
        }
        for &(blk, k) in &insts {
//~ ray tracing
            let at_k = k;
            let inst = &p.blocks[blk].insts[k];
            let operands = reads_of(p, inst);
            let mut read = Vec::new();
//~ was
//            let inst = &p.blocks[blk].insts[k];
//            let operands = reads_of(p, inst);
//            let mut read = Vec::new();
//~ end
            for (r, c) in lanes.used(&holds, inst, blk, &operands) {
                if lanes.runs(blk, k, c) {
                    read.push(r);
                }
            }
            for r in read {
                let Fields::Valu(valu) = &inst.fields else {
                    return Err(format!("the field load at {o:#x} ({field:?}) is read at {:#x} other than by an ALU instruction", inst.machine.offset));
                };
                let this = |op: &Operand| regs_of(op).first() == Some(&r);
                let plain = valu.abs == 0 && valu.neg == 0 && valu.opsel == 0 && valu.sdwa.is_none() && valu.dpp.is_none();
                let k = |n: usize| valu.src.get(n).and_then(constant);
                let drops = plain
                    && match (inst.name(), &valu.src[..]) {
                        ("v_and_b32", [a, c]) if this(a) => constant(c).is_some_and(|c| c & unknown == 0),
                        ("v_and_b32", [c, a]) if this(a) => constant(c).is_some_and(|c| c & unknown == 0),
//~ ray tracing
                        // (a right shift that keeps some of them: its value followed on as the
                        // load's is, with them shifted)
                        ("v_lshrrev_b32", [_, a]) if this(a) && k(0).is_some_and(|s| s < 32 && unknown >> s != 0) => {
                            let s = k(0).unwrap_or(0);
                            loads.push((o, what, blk, at_k, unknown >> s));
                            true
                        }
//~ end
                        ("v_lshrrev_b32", [_, a]) if this(a) => k(0).is_some_and(|s| s < 32 && unknown >> s == 0),
                        ("v_bfe_u32", [a, _, _]) if this(a) => match (k(1), k(2)) {
                            (Some(off), Some(width)) if off < 32 && width < 32 => (unknown >> off) & ((1u32 << width) - 1) == 0,
                            _ => false,
                        },
//~ ray tracing
                        // (bits above the sum's own unknown ones only: carries go up)
                        ("v_add_nc_u32", [_, _]) => {
                            loads.push((o, what, blk, at_k, u32::MAX << unknown.trailing_zeros()));
                            true
                        }
                        _ => false,
                    };
                if !drops {
//~ was
//                        _ => false,
//                    };
//                if !drops {
//~ end
                    return Err(format!(
                        "the field load at {o:#x} ({field:?}): its use at {:#x} ({}) may keep bits the query does not give",
                        inst.machine.offset,
                        inst.name()
                    ));
                }
            }
        }
    }
    Ok(())
}

/// `p` with the substitution [`plan`] verified on it, in SSA form anew.
pub(crate) fn apply(plan: &Plan, p: &Program) -> Result<Program, ShaderError> {
    crate::ir::rebuilt(p, |blocks| edit(plan, blocks, p.wave64, p.vgprs))
}

/// [`apply`] on the blocks without phis (registers named, values renamed afterwards).
fn edit(plan: &Plan, blocks: &mut Vec<Block>, wave64: bool, vgprs: u16) -> Result<(), &'static str> {
    let find = |blocks: &[Block], offset: usize| blocks.iter().position(|b| b.offset == offset);
    for planned in &plan.sites {
        let site = planned.site;
        let e = find(blocks, site.entry).ok_or("E")?;
        let x = find(blocks, site.exit).ok_or("X")?;
        if let Some(range) = &planned.body {
            for &r in site.roots {
                replace_load(blocks, r, Source::Const(1), wave64, vgprs)?;
            }
            body_loop(planned, range, blocks, wave64, vgprs)?;
            init(planned, blocks, wave64);
        } else {
//~ ray tracing
            for &(o, field) in site.loads {
                replace_field(blocks, planned, o, field, false, wave64, vgprs)?;
            }
            if site.full() {
                init(planned, blocks, wave64);
            }
            let q = planned.synthetic(Kind::Query);
//~ was
//            let q = planned.synthetic(Kind::Query);
//~ end
            blocks[e].insts = vec![q.inst(site.entry, wave64)];
            blocks[e].exit = Exit::Jump(x);
            for &r in site.roots {
                replace_load(blocks, r, Source::Const(1), wave64, vgprs)?;
            }
        }
    }
    drop_unreachable(blocks);
    Ok(())
}

/// The spare registers of a site 0 at the program's start.
fn init(planned: &Planned, blocks: &mut [Block], wave64: bool) {
    let i = planned.synthetic(Kind::Init);
    let start = blocks[0].offset;
    blocks[0].insts.insert(0, i.inst(start, wave64));
}

/// What a listed load becomes.
#[derive(Clone, Copy)]
enum Source {
    Const(u8),
    Reg(u8),
//~ ray tracing
    /// A constant beyond the inline ones.
    Literal(u32),
//~ end
}
//~ ray tracing

/// The listed load of `field` at `offset` (of the candidate's, where `candidate`) replaced by
/// what the query gives for it: a copy of its field register or of its constant, or a
/// [`Kind::Load`] of the committed hit's.
fn replace_field(
    blocks: &mut [Block],
    planned: &Planned,
    offset: usize,
    field: Field,
    candidate: bool,
    wave64: bool,
    vgprs: u16,
) -> Result<(), &'static str> {
    let first = if candidate { planned.spare + CANDIDATE_FIELDS } else { planned.fields };
    let from = match (field.slot(), field.constant()) {
        (Some(k), _) => Source::Reg(first + k),
        (None, Some(k)) if k <= 64 => Source::Const(k as u8),
        (None, Some(k)) => Source::Literal(k),
        (None, None) if candidate => return Err("a candidate's field the query does not give"),
        (None, None) => {
            let mut found = false;
            for block in blocks.iter_mut() {
                for inst in block.insts.iter_mut().filter(|i| i.machine.offset == offset) {
                    let Some(&(Reg::V(dst), _)) = inst.writes.first() else { return Err("listed load destination") };
                    let s = Synthetic { load: Some((field, dst)), ..planned.synthetic(Kind::Load) };
                    *inst = s.inst(offset, wave64);
                    found = true;
                }
            }
            return if found { Ok(()) } else { Err("listed load") };
        }
    };
    replace_load(blocks, offset, from, wave64, vgprs)
}
//~ end

/// The listed load at `offset` (in every block holding it) replaced by a copy of `from`
/// into its destination: `v_mov_b32` or `s_mov_b32`.
fn replace_load(blocks: &mut [Block], offset: usize, from: Source, wave64: bool, vgprs: u16) -> Result<(), &'static str> {
    let mut found = false;
    for block in blocks.iter_mut() {
        for inst in block.insts.iter_mut().filter(|i| i.machine.offset == offset) {
            found = true;
//~ ray tracing
            let src = match from {
                // (inline constants 0 to 64 are codes 128 to 192)
                Source::Const(k) if k <= 64 => 128 + u32::from(k),
                Source::Reg(v) => 256 + u32::from(v),
                // (a literal: code 255, the word after the instruction's)
                Source::Literal(_) => 255,
                Source::Const(_) => return Err("listed load replacement"),
            };
            let literal: Vec<u32> = match from {
                Source::Literal(k) => vec![k],
                _ => Vec::new(),
            };
            let machine = match (inst.writes.first().map(|w| w.0), from) {
                // v_mov_b32 v<dst>, src
                (Some(Reg::V(dst)), _) => Instruction {
                    offset,
                    encoding: Encoding::Vop1,
                    opcode: 1,
                    words: [vec![0x7E00_0000 | u32::from(dst) << 17 | 1 << 9 | src], literal].concat(),
                },
                // s_mov_b32 s<dst>, constant
                (Some(Reg::S(dst)), Source::Const(_) | Source::Literal(_)) if dst < 106 => Instruction {
                    offset,
                    encoding: Encoding::Sop1,
                    opcode: 3,
                    words: [vec![0xBE80_0000 | u32::from(dst) << 16 | 3 << 8 | src], literal].concat(),
                },
                _ => return Err("listed load destination"),
            };
//~ was
//            let src = match from {
//                // (inline constants 0 to 64 are codes 128 to 192)
//                Source::Const(k) if k <= 64 => 128 + u32::from(k),
//                Source::Reg(v) => 256 + u32::from(v),
//                Source::Const(_) => return Err("listed load replacement"),
//            };
//            let machine = match (inst.writes.first().map(|w| w.0), from) {
//                // v_mov_b32 v<dst>, src
//                (Some(Reg::V(dst)), _) => Instruction {
//                    offset,
//                    encoding: Encoding::Vop1,
//                    opcode: 1,
//                    words: vec![0x7E00_0000 | u32::from(dst) << 17 | 1 << 9 | src],
//                },
//                // s_mov_b32 s<dst>, constant
//                (Some(Reg::S(dst)), Source::Const(_)) if dst < 106 => Instruction {
//                    offset,
//                    encoding: Encoding::Sop1,
//                    opcode: 3,
//                    words: vec![0xBE80_0000 | u32::from(dst) << 16 | 3 << 8 | src],
//                },
//                _ => return Err("listed load destination"),
//            };
//~ end
            *inst = crate::ir::inst_of(machine, wave64, vgprs)
                .map_err(|_| "listed load replacement")?
                .ok_or("listed load replacement")?;
        }
    }
    if found { Ok(()) } else { Err("listed load") }
}

/// An instruction we encode, checked to decode as `name`.
fn encoded(words: Vec<u32>, encoding: Encoding, opcode: u16, name: &str, offset: usize, wave64: bool, vgprs: u16) -> Result<Inst, &'static str> {
    let machine = Instruction { offset, encoding, opcode, words };
    let inst = crate::ir::inst_of(machine, wave64, vgprs).map_err(|_| "an instruction the substitution encodes")?.ok_or("an instruction the substitution encodes")?;
    if inst.name() != name {
        return Err("an instruction the substitution encodes decodes otherwise");
    }
    Ok(inst)
}

/// The substitution of a site with a candidate body: E traces the ray and goes to
/// the loop head P; P steps the query and, where it has a candidate, goes to P' (the
/// candidate's registers) and the body from C; the body goes from J to the commit and back
/// to P; where the query is done, P goes to X' (the committed hit's registers) and X. The
/// listed field loads become copies of the field registers.
fn body_loop(planned: &Planned, range: &Range, blocks: &mut Vec<Block>, wave64: bool, vgprs: u16) -> Result<(), &'static str> {
    let site = planned.site;
    let body = site.body.as_ref().ok_or("body")?;
    let (e, x) = (planned.e, planned.x);
    let s = planned.synthetic(Kind::Candidate);
//~ ray tracing
    for &(o, field) in site.loads {
        replace_field(blocks, planned, o, field, false, wave64, vgprs)?;
    }
    for &(o, field) in body.loads {
        replace_field(blocks, planned, o, field, true, wave64, vgprs)?;
    }
//~ was
//    for &(o, field) in site.loads {
//        let from = field.slot().map_or(Source::Const(0), |k| Source::Reg(planned.fields + k));
//        replace_load(blocks, o, from, wave64, vgprs)?;
//    }
//    for &(o, field) in body.loads {
//        let from = field.slot().map_or(Source::Const(0), |k| Source::Reg(s.spare + CANDIDATE_FIELDS + k));
//        replace_load(blocks, o, from, wave64, vgprs)?;
//    }
//~ end
    let n = blocks.len();
    let (head, cand, commit, out) = (n, n + 1, n + 2, n + 3);
    let block = |offset: usize, insts: Vec<Inst>, exit: Exit| Block { offset, preds: Vec::new(), phis: Vec::new(), insts, exit };
    // The body from C to J.
    let (c, j) = (range.c, range.j);
    let into = if c.1 == 0 {
        c.0
    } else {
        let end = if c.0 == j.0 { j.1 } else { blocks[c.0].insts.len() };
        let tail = blocks[c.0].insts[c.1..end].to_vec();
        let exit = if c.0 == j.0 { Exit::Jump(commit) } else { blocks[c.0].exit };
        blocks.push(block(body.c, tail, exit));
        n + 4
    };
    if c.1 == 0 || c.0 != j.0 {
        blocks[j.0].insts.truncate(j.1);
        blocks[j.0].exit = Exit::Jump(commit);
    }
    // E, P, P', the commit and X'; where the walk never writes VCC, K keeps it from E to X'
    // (s_mov_b32 / s_mov_b64 s<K>, vcc at E, and back at X').
    let (op, name) = if wave64 { (4, "s_mov_b64") } else { (3, "s_mov_b32") };
    let vcc = u32::from(crate::ir::VCC);
    let mov = |dst: u32, src: u32, offset: usize| {
        encoded(vec![0xBE80_0000 | dst << 16 | op << 8 | src], Encoding::Sop1, op as u16, name, offset, wave64, vgprs)
    };
    let (save, restore) = match planned.vcc {
        Some(k) => (vec![mov(u32::from(k), vcc, site.entry)?], vec![mov(vcc, u32::from(k), site.exit)?]),
        None => (Vec::new(), Vec::new()),
    };
    blocks[e].insts = vec![planned.synthetic(Kind::Trace).inst(site.entry, wave64)];
    blocks[e].insts.extend(save);
    blocks[e].exit = Exit::Jump(head);
    let flag = u32::from(planned.synthetic(Kind::Proceed).spare + PROCEED);
    // v_cmp_ne_u32_e32 vcc, 0, v<flag>; s_cbranch_vccz (to X')
    let test = encoded(vec![0x7C00_0000 | 0xC5 << 17 | flag << 9 | 128], Encoding::Vopc, 0xC5, "v_cmp_ne_u32", site.entry, wave64, vgprs)?;
    let branch = encoded(vec![0xBF80_0000 | 6 << 16], Encoding::Sopp, 6, "s_cbranch_vccz", site.entry, wave64, vgprs)?;
//~ ray tracing
    let proceed = planned.synthetic(Kind::Proceed).inst(site.entry, wave64);
    let mut candidate = vec![s.inst(body.c, wave64)];
    for &(r, what) in body.scalars {
        // s_mov_b32 s<r>, constant
        let word = 0xBE80_0000 | u32::from(r) << 16 | 3 << 8 | 128 + u32::from(what == Scalar::Pointer);
        candidate.push(encoded(vec![word], Encoding::Sop1, 3, "s_mov_b32", body.c, wave64, vgprs)?);
    }
//~ was
//    let proceed = planned.synthetic(Kind::Proceed).inst(site.entry, wave64);
//~ end
    let mut added = vec![
        block(site.entry, vec![proceed, test, branch], Exit::Branch { taken: out, not_taken: cand }),
//~ ray tracing
        block(body.c, candidate, Exit::Jump(into)),
//~ was
//        block(body.c, vec![s.inst(body.c, wave64)], Exit::Jump(into)),
//~ end
        block(body.j, vec![planned.synthetic(Kind::Commit).inst(body.j, wave64)], Exit::Jump(head)),
        block(site.exit, [vec![planned.synthetic(Kind::Committed).inst(site.exit, wave64)], restore].concat(), Exit::Jump(x)),
    ];
    // (C's tail, if C was inside its block, after them)
    let tail: Vec<Block> = blocks.drain(n..).collect();
    blocks.append(&mut added);
    blocks.extend(tail);
    Ok(())
}

/// Removes the blocks no longer reached from the entry, keeping the others in order.
fn drop_unreachable(blocks: &mut Vec<Block>) {
    let mut seen = vec![false; blocks.len()];
    let mut work = vec![0];
    seen[0] = true;
    while let Some(b) = work.pop() {
        for s in blocks[b].exit.successors() {
            if !seen[s] {
                seen[s] = true;
                work.push(s);
            }
        }
    }
    let mut new = vec![usize::MAX; blocks.len()];
    let mut n = 0;
    for (b, &s) in seen.iter().enumerate() {
        if s {
            new[b] = n;
            n += 1;
        }
    }
    let old = std::mem::take(blocks);
    for (b, mut block) in old.into_iter().enumerate() {
        if !seen[b] {
            continue;
        }
        block.exit = match block.exit {
            Exit::Jump(t) => Exit::Jump(new[t]),
            Exit::Branch { taken, not_taken } => Exit::Branch { taken: new[taken], not_taken: new[not_taken] },
            other => other,
        };
        blocks.push(block);
    }
}

/// `p`, the program in `c`, with its sites substituted when it is listed and every check
/// passes; the outcome is logged by program.
pub fn substituted(c: &crate::Container, native: &crate::NativeProgram, p: &Program) -> Option<Program> {
    let _zone = larp_tracy::zone!("shader: ray-query sites");
    let hash = super::by_hash::hash(c);
    match plan(hash, native, p)? {
        Err(why) => {
            note(hash, &format!("translated with its walks: {why}"));
            None
        }
        Ok(plan) => match apply(&plan, p) {
            Ok(q) if !loops_kept(native, p, &q) => {
                note(hash, "translated with its walks: a per-lane resource loop proven on the program is not proven with the queries");
                None
            }
            Ok(q) => {
                note(hash, &format!("{} sites as host ray queries, {}", plan.len(), plan.mode()));
                Some(q)
            }
            Err(e) => {
                note(hash, &format!("translated with its walks: the substitution: {e}"));
                None
            }
        },
    }
}

/// Whether every per-lane resource loop whose compare resource tracking proves on `p`, as
/// [`plan`] took it, is proven on `q`, `p` with its sites substituted,
/// which is the program the lowering emits. Copies of a block share their instructions'
/// offsets and need not be proven alike, so every instruction of `q` at the offset of a
/// compare proven on `p` must be proven on `q`.
fn loops_kept(native: &crate::NativeProgram, p: &Program, q: &Program) -> bool {
    let proven = |p: &Program| -> Option<BTreeSet<(usize, usize)>> {
        let st = crate::structure::structure(p).ok()?;
        let res = crate::resource::track(p, &native.layout, native.stage, Some(&st)).ok()?;
        Some(res.waterfall.compares.iter().copied().collect())
    };
    let Some(before) = proven(p) else { return true };
    let offsets: BTreeSet<usize> = before.iter().map(|&(b, i)| p.blocks[b].insts[i].machine.offset).collect();
    let Some(after) = proven(q) else { return offsets.is_empty() };
    q.blocks.iter().enumerate().all(|(b, block)| {
        block
            .insts
            .iter()
            .enumerate()
            .all(|(i, inst)| !offsets.contains(&inst.machine.offset) || after.contains(&(b, i)))
    })
}

/// One line about program `hash` in the log.
pub(crate) fn note(hash: u64, what: &str) {
    eprintln!("RT-HOST {hash:016x}: {what}");
//~ ray tracing
    NOTED.lock().unwrap_or_else(|e| e.into_inner()).insert(hash, what.to_owned());
}

/// The last line about each program ([`note`]).
static NOTED: std::sync::Mutex<BTreeMap<u64, String>> = std::sync::Mutex::new(BTreeMap::new());

/// Dwords of each record [`probe`]'s program writes.
pub const PROBE_DWORDS: u32 = super::lower::PROBE_DWORDS;

/// The DXIL of a compute program of ours for the card's test of the queries (`larp-gpu`
/// `rt`): the pieces of a site whose hit's corners and rows are loaded, alone (the trace,
/// the committed hit, the corners from the positions' pool of `pool_bytes`, the matrix), not
/// validated. Its bindings: the rays at `t1`, the records at `u2`, the structure at
/// `t<SLOT_RTAS>`, the pool and the instance array at `u<SLOT_POOL>` and `u<SLOT_INSTANCES>`,
/// all in `ROOT_CBV_SPACE`.
pub fn probe(pool_bytes: u32) -> Vec<u8> {
    super::lower::ray_probe(pool_bytes)
}

/// Why program `hash` was translated with its walks in this run, as the log said ([`note`]);
/// `None` if it was not translated in this run, or not with its walks.
pub fn why(hash: u64) -> Option<String> {
    let noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted.get(&hash)?.strip_prefix("translated with its walks: ").map(str::to_owned)
//~ end
}

