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
    /// A candidate's alone: a constant the walk has put in the register at every entry of the
    /// body, whatever the candidate (its code before the body's first instruction sets it).
    Const(u32),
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
    /// Where the view load reads: a fixed place, or a place the code computes ([`ViewAt`]).
    pub view_at: ViewAt,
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

/// Whether [`trace_on_host`] was asked for, and this thread does not keep the walks
/// ([`keeping_walks`]).
pub fn on_host() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON_HOST.with(|c| c.get()) {
        return on && !KEEP_WALKS.get();
    }
    ON_HOST.load(std::sync::atomic::Ordering::Relaxed) && !KEEP_WALKS.get()
}

thread_local! {
    /// This thread translates with the walks kept, though walks are queries ([`keeping_walks`]).
    static KEEP_WALKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Lane conditions with the room of a program of many walks ran out of it on this thread
    /// ([`take_room_ran_out`]).
    static ROOM_RAN_OUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`trace_on_host`]'s switch, whatever the global says.
    static TEST_ON_HOST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`trace_on_host`]'s switch as `on` on this thread, whatever the global says.
#[cfg(test)]
pub(crate) fn with_on_host<R>(on: bool, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&TEST_ON_HOST, Some(on), f)
}

/// `f`, with every program it translates on this thread translated with its walks kept (no
/// [`plan`], so no `find`) and keyed as where walks are kept ([`feed`]): [`on_host`] is false
/// on this thread alone while it runs (put back on a panic too). For the host pipeline a
/// program with a walk runs with while a worker makes the one with its queries.
pub fn keeping_walks<R>(f: impl FnOnce() -> R) -> R {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            KEEP_WALKS.set(self.0);
        }
    }
    let _back = Back(KEEP_WALKS.replace(true));
    f()
}

/// Whether, since the last call on this thread or the start of the last translation there
/// (`crate::emit::translate` clears it: a wave32 retry's is its own), lane conditions with
/// the room of a program of many walks ([`MANY_WALKS`]: `LARP_RT_LANES_SECONDS`,
/// `LARP_RT_LANES_MB`) ran out of it there; clears it. A translation after which it is true may have been made with the walks
/// for want of time or memory, which another run may have: it is not to be kept.
pub fn take_room_ran_out() -> bool {
    ROOM_RAN_OUT.replace(false)
}

/// The room asked for the lane conditions of a program of many walks: `LARP_RT_LANES_SECONDS`
/// and `LARP_RT_LANES_MB`, as this run reads them (keyed in [`feed`] for every program with a
/// walk). A translation that fell back to its walks past that room is so with this room only.
pub fn lanes_room() -> (u64, u64) {
    room_asked()
}

/// Whether this thread translates with the walks kept ([`keeping_walks`]).
pub fn keeps_walks() -> bool {
    KEEP_WALKS.get()
}

/// Notes ([`note`], what [`why`] says) that the program in `container` runs with its walks
/// because its queries fell back past `room` (seconds, MB: [`lanes_room`]) in an earlier run,
/// as the shader cache's marker says: nothing translates its queries in this run to say why.
/// Anything but a container: nothing.
pub fn note_fell_back(container: &[u8], room: (u64, u64)) {
    if let Ok(c) = crate::Container::parse(container) {
        note_fell_back_of(super::by_hash::hash(&c), room);
    }
}

/// [`note_fell_back`] of program `hash`.
fn note_fell_back_of(hash: u64, (seconds, mb): (u64, u64)) {
    note(
        hash,
        &format!(
            "translated with its walks: fell back past the limits ({seconds} s, {mb} MB) in an earlier run, \
             marked in the shader cache (another LARP_RT_LANES_SECONDS or LARP_RT_LANES_MB tries its queries again)"
        ),
    );
}

/// Notes on this thread ([`take_room_ran_out`]) lane conditions that `overflowed` with
/// `room`, where that room is the one with a time (many walks); those of fewer walks
/// overflow by [`NODES`] alone, as in any run, and are not noted.
fn note_room(overflowed: bool, room: Room) {
    if overflowed && room.time.is_some() {
        ROOM_RAN_OUT.set(true);
    }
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
    walks_in(code, walks_decoded())
}

/// [`walks`], by the words alone or, with `decoded`, by the instructions too.
fn walks_in(code: &[u8], decoded: bool) -> bool {
    // MIMG: opcodes 230 (`image_bvh_intersect_ray`) and 231 (`image_bvh64_intersect_ray`).
    // (a constant that looks like one only gives a program without a walk a key of its own)
    let looks = code.chunks_exact(4).any(|w| {
        let w = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        w >> 26 == 0x3C && matches!(w >> 18 & 0x7F | (w & 1) << 7, 230 | 231)
    });
    // (code that does not decode: as its words say)
    looks && (!decoded || crate::gfx10::decode(code).map_or(true, |all| all.iter().any(|i| i.name().is_some_and(|n| n.starts_with("image_bvh")))))
}

/// `LARP_RT_WALKS_DECODED=1` (FAVELA 23/12; off unless set): a program whose words hold what
/// looks like a node test is a program with a walk only if one of its instructions, decoded,
/// is one. By the words alone a literal can pass for it: the title's G-buffer pixel
/// 74d016634e50b80e has one in the `v_nop` its code begins with and not one ray, and so it is
/// counted in every run as the one ray program that is not on the RT Cores ("13 de 14",
/// `EMULADO: translated before this run`), keyed apart with the host's rays, and made as a
/// walker's pipeline is (report rt-lacunas-2026-12-16). A program with a walk is one with or
/// without this, so its key does not have it; the false one's key becomes the one it has
/// without the host's rays.
fn walks_decoded() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| matches!(std::env::var("LARP_RT_WALKS_DECODED").ok().as_deref().map(str::trim), Some("1" | "on" | "true" | "yes")))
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
/// Where a site's structure view load reads ([`Site::view_at`]): a place of its base the load
/// names (`Table`: what [`plan`] asks of a view in a table), or one the code computes, the
/// load's `soffset` SGPR `index` added to the base (`Heap`: [`plan`] takes it where the base
/// is the view heap's, `RootType::ResourceHeap`, the heap slot being that address over 32).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewAt {
    Table,
    Heap { index: u8 },
}

/// `RootType::Other` code: a query of the program traces a structure picked from the view heap
/// ([`ViewAt::Heap`]); the host keeps the structure views of the heap's slots its own top
/// levels (`larp-gpu` `rt::heap_structures`). The shader does not read the dword.
pub const USER_RTAS_HEAP: u32 = 0x10C;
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
        // (a view picked from the heap takes no slot: the query makes its handle from the heap)
        if s.view_at == ViewAt::Table && !views.contains(&s.same) {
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
            // (and the marked parts of these, which only a program with queries reaches: the
            // other keys see the files without them, [`crate::without_marked`])
            include_str!("lower.rs"),
            include_str!("alike.rs"),
            // (the loops that count to a literal, which the plan follows pass by pass)
            include_str!("counted.rs"),
            // (the table of lane conditions: its room, [`Room`])
            include_str!("../structure.rs"),
        ] {
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        *hash.finalize().as_bytes()
    });
    f.u64(8);
    f.list(sources, |f, &b| f.u8(b));
    // whether sites with a structure view from the heap are translated ([`heap_on`])
    f.u8(u8::from(heap_on()));
    // where a structure picked from the heap past the title's slots is traced
    // ([`empty_structure_slot`])
    f.u32(empty_structure_slot());
    // the room of the lane conditions of a program of many walks ([`room_asked`]; keyed for
    // every program with a walk, as counting its walks here would take a `find`)
    let (seconds, mb) = room_asked();
    f.u64(seconds);
    f.u64(mb);
    // whether that room's time is the thread's own ([`lanes_clock_thread`]); fed only when it
    // is, so that every key made before there was the choice is the one it was
    if lanes_clock_thread() {
        f.u8(1);
    }
    // whether a sample's level of detail is judged by the host's rule ([`lod_host`])
    f.u8(u8::from(lod_host()));
    // whether reads across lanes of a walk's count are repaired by replay ([`repair_on`])
    f.u8(u8::from(repair_on()));
    // whether a t min from a register is clamped to +0 ([`tmin_clamp_on`])
    f.u8(u8::from(tmin_clamp_on()));
    true
}

/// `LARP_RT_LOD_HOST`, on by default (`0` or `off` turns it off; `false` and `no` too): two
/// reads across lanes of what a lane of the walk left, where that lane failed a test of its own
/// after X (so skipped the write that would end the read), are taken as the host takes them:
/// - a sample whose level of detail comes from its quad's other lanes (`image_sample` /
///   `image_gather4` without `l`, `lz`, `d`, `cd`), as a read of its own lanes only, not as a
///   read across lanes (so of the walk's scratch, or of any register it defines);
/// - a read across lanes (a DPP move, a lane permute, a sample) of an output the query gives
///   as 0 (the walk's count, [`Meaning::Zero`]), which [`lane_checks`] refuses without it.
///
/// On by default by the orchestrator's decision (10/12). In the lanes of a quad that failed a
/// per-lane test after the walk, an implicit-level sample (of the walk's scratch or count) or a
/// read across lanes (a DPP move, a lane permute) of the walk's count (a DPP read of the
/// scratch stays refused, on or off) sees what the host leaves there (the value at E, or 0 for
/// a count) instead of the walk's leftover the console leaves there: a value the title leaves
/// undefined, which the emulator cannot reproduce (the engine builds no console-format BVH, so
/// no walk of the console's runs to leave it). Measured on the synthetic card test (09/12,
/// `quad_reads_on_the_card`, an RTX 5090 Laptop): in those lanes the samples (of the walk's
/// scratch, of the count) took level 4 where the reference took level 6, the console's, and a
/// DPP read of the count gave 0 where the reference gave 1.0; every lane the title defines is
/// bit for bit the reference's. Programs it accepts (09/12, with [`heap_on`] too: their views
/// come from the view heap, so without it they are refused before this is asked; with it alone
/// they are refused for the reads above): 0e64f14f, 96ccb14e (samples of the scratch),
/// dbdbf362, 002e93a6 (reads of the count across lanes). Keyed in [`feed`].
///
/// Not of its reach: a value a walk writes by lane (`v_writelane`) in a lane outside E's EXEC,
/// which neither host translation writes, so that the queries read there what the reference
/// reads (the card's `DppOutside`, afeea48b's case: alike in both in every lane). That is
/// accepted without the switch ([`Lanes::covers`]).
pub(crate) fn lod_host() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_RT_LOD_HOST.with(|c| c.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switched_on(std::env::var("LARP_RT_LOD_HOST").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`lod_host`], whatever the environment says.
    pub(crate) static TEST_RT_LOD_HOST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_RT_HEAP`, on by default (`0` or `off` turns it off; `false` and `no` too): sites
/// whose structure view is picked from the view heap ([`ViewAt::Heap`]) are translated as host
/// ray queries on the heap's structure, and an index at or past the end of the title's slots
/// traces the empty top level the host keeps at [`empty_structure_slot`] (a miss). On by
/// default since the synthetic card test (09-10/12, `heap_sites_trace_on_the_card`, an RTX 5090
/// Laptop) matched the f64 reference and the table twin bit for bit. Off, such a program is
/// refused as before (its dispatches are dropped). Keyed in [`feed`], so only programs with
/// walks see it.
pub(crate) fn heap_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_RT_HEAP.with(|c| c.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switched_on(std::env::var("LARP_RT_HEAP").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`heap_on`], whatever the environment says.
    pub(crate) static TEST_RT_HEAP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// A switch that is on by default ([`heap_on`], [`lod_host`]), as its variable says: off for
/// `0`, `off`, `false` or `no` (case and spaces aside), on for anything else or none.
fn switched_on(value: Option<&str>) -> bool {
    !value.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

/// The view-heap slot that holds, for good, a structure view of the host's empty top level
/// (`larp-gpu` `descriptor/host.rs`: one of its dynamic slots, reserved, written once the
/// host's ray-tracing side is ready; until then the dispatches of programs that pick a
/// structure from the heap are dropped). A query on a structure picked from the heap at an
/// index at or past the end of the title's slots ([`crate::emit::view_title_limit`]; or of
/// the heap, [`crate::emit::view_heap_limit`]) traces it (`rayquery.rs` `heap_rtas`):
/// a miss, where the lowering's clamp would send it to the null `Texture2D` view that ends the
/// title's slots, which a query reads as no structure (undefined: a device removal or a hang).
/// The host tells it with the limits, before the first program is translated; 0: not told,
/// and a program that picks a structure from the heap under a limit is refused. Keyed in
/// [`feed`].
static EMPTY_STRUCTURE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// See [`EMPTY_STRUCTURE`].
pub fn set_empty_structure_slot(slot: u32) {
    EMPTY_STRUCTURE.store(slot, std::sync::atomic::Ordering::Relaxed);
}

/// See [`EMPTY_STRUCTURE`].
pub fn empty_structure_slot() -> u32 {
    EMPTY_STRUCTURE.load(std::sync::atomic::Ordering::Relaxed)
}

/// `LARP_RT_REPAIR=1`: a read across lanes after X of an output the query gives as 0 (the
/// walk's count, [`Meaning::Zero`]), which [`lane_checks`] refuses without it, is accepted where
/// the plan proves that replaying the walk at the read gives there what the walk left
/// ([`repair`]): each such read then sees, in every lane, the reference's value. It takes
/// precedence over [`lod_host`] (with it, such reads are reads across lanes again). Off by
/// default until a card test shows the reads equal to the reference and to the console in
/// the lanes at quad edges. Keyed in [`feed`].
pub(crate) fn repair_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_RT_REPAIR.with(|c| c.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("LARP_RT_REPAIR").ok().as_deref().map(str::trim),
            Some("1" | "on" | "true" | "yes")
        )
    })
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`repair_on`], whatever the environment says.
    pub(crate) static TEST_RT_REPAIR: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_RT_TMIN_CLAMP=1` (`on`, `true`, `yes` too), off by default: a site's t min from a
/// register ([`Tmin::Reg`]) is traced and compared as +0 where it is below +0 (-0, negative,
/// a negative denormal), at run time, as larpcity/larp 67f33f4 (#3586) does for every t min:
/// D3D12 wants 0 <= TMin <= TMax, where the console's walk takes t in [t min, t max] with
/// whatever t min the register holds. Off, the register's t min is traced as it is, in the code
/// there was before (the census of the title's walks: 291 register t mins of 370 sites, none
/// provably negative; 02737aba's, an f16 from a buffer, unknown). A constant t min is made +0
/// where it is -0 or below +0, on or off (a NaN: the ray stays invalid), `rayquery.rs`
/// `TminClamp`; the census saw none such (every constant t min +0). Keyed in [`feed`].
pub(crate) fn tmin_clamp_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_RT_TMIN_CLAMP.with(|c| c.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("LARP_RT_TMIN_CLAMP").ok().as_deref().map(str::trim),
            Some("1" | "on" | "true" | "yes")
        )
    })
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`tmin_clamp_on`], whatever the environment says.
    pub(crate) static TEST_RT_TMIN_CLAMP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// The programs of the sun's traced shadows ([`leaf_shadow`]): the title's
/// `RTShadowTrace32TemporalHQ` and its kin, whose bodies take a triangle without its texture.
const LEAF_SHADOWS: [u64; 4] = [0x7ec1_22fc_9eed_f367, 0x693d_1d78_7d4a_22eb, 0xffd9_788b_a9fe_c033, 0xfb51_5ca9_5d69_4c18];

/// `LARP_LEAF_SHADOW=1` (`on`, `true`, `yes` too), off by default: in the programs of
/// [`LEAF_SHADOWS`], a triangle of a cut-out material the body takes without reading a texture
/// is tested against the material's own texture and threshold first (`rayquery.rs`
/// `Lower::leaf_test`), and the sun goes through its holes: a palm's leaves then cast leaves,
/// where they cast one solid blot. No ray, no size and no reach changes. Off, the code is the
/// one there was before. Keyed in [`feed_leaves`], for those programs alone.
fn leaf_shadow_on() -> bool {
    #[cfg(test)]
    if let Some(also) = TEST_LEAF_SHADOW.with(|c| c.get()) {
        return also.is_some();
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("LARP_LEAF_SHADOW").ok().as_deref().map(str::trim),
            Some("1" | "on" | "true" | "yes")
        )
    })
}

/// Whether the program with this hash is one of [`LEAF_SHADOWS`] with the switch on.
fn leaves_tested(hash: u64) -> bool {
    #[cfg(test)]
    if TEST_LEAF_SHADOW.with(|c| c.get()) == Some(Some(hash)) {
        return true;
    }
    leaf_shadow_on() && LEAF_SHADOWS.contains(&hash)
}

/// Whether the cut-outs of the site with ordinal `n` are tested ([`leaf_shadow_on`]).
pub(crate) fn leaf_shadow(n: u32) -> bool {
    leaf_shadow_on() && program_of(n).is_some_and(|e| leaves_tested(e.hash))
}

/// Of [`crate::emit::rules_for`], after [`feed`]: a program of [`LEAF_SHADOWS`] with the switch
/// on has a key of its own, and every other the key it had.
pub(super) fn feed_leaves(hash: u64, f: &mut super::by_hash::Feed) {
    if on_host() && leaves_tested(hash) {
        f.u64(46);
    }
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread, whatever the environment says: [`leaf_shadow_on`] off
    /// (`Some(None)`), or on (`Some(Some(hash))`, with one more program than [`LEAF_SHADOWS`]).
    pub(crate) static TEST_LEAF_SHADOW: std::cell::Cell<Option<Option<u64>>> = const { std::cell::Cell::new(None) };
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
    /// A read repaired by replay ([`repair`]): in every lane, VGPR b := VGPR a (the walk's
    /// state at E kept, or put back for the copy).
    Keep,
    /// Before such a read: SCC := whether some lane the read takes (the quad of a lane it runs
    /// in, for a quad read, b = 0; any lane, b = 1) holds the query's value of the register
    /// (shadow VGPR a not 0). The same in every lane of the wave.
    Need,
    /// After the copy: in every lane, VGPR a := VGPR b where the shadow VGPR c is not 0; the
    /// shadow 0.
    Patch,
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
    /// The three registers of a [`Kind::Keep`], [`Kind::Need`] or [`Kind::Patch`] (a, b, c).
    pub regs: Option<[u8; 3]>,
}

const KINDS: [Kind; 11] = [
    Kind::Query,
    Kind::Init,
    Kind::Trace,
    Kind::Proceed,
    Kind::Candidate,
    Kind::Commit,
    Kind::Committed,
    Kind::Load,
    Kind::Keep,
    Kind::Need,
    Kind::Patch,
];

impl Synthetic {
    /// The synthetic instruction `inst` is, if it is one.
    pub(crate) fn of(inst: &Instruction) -> Option<Synthetic> {
        let w = &inst.words;
        if !matches!(w.len(), 6 | 8 | 9) || w[0] != VNOP || w[1] != MARK {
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
        let regs = match w.len() {
            9 => Some([u8::try_from(w[6]).ok()?, u8::try_from(w[7]).ok()?, u8::try_from(w[8]).ok()?]),
            _ => None,
        };
        if matches!(kind, Kind::Keep | Kind::Need | Kind::Patch) != regs.is_some() {
            return None;
        }
        Some(Synthetic { kind, site: w[3], spare: w[4] as u8, fields: w[5] as u8, load, regs })
    }

    fn machine(self, offset: usize) -> Instruction {
        let kind = KINDS.iter().position(|&k| k == self.kind).expect("listed") as u32;
        let mut words = vec![VNOP, MARK, kind, self.site, u32::from(self.spare), u32::from(self.fields)];
        if let Some((field, dst)) = self.load {
            words.extend([field.code(), u32::from(dst)]);
        }
        if let Some(regs) = self.regs {
            words.extend(regs.map(u32::from));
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
//~ ray tracing
        // (a step of a repair: of its registers alone, each written in every lane, so none
        // read for the lanes that keep it)
        if let Some([a, b, c]) = self.regs {
            let exec = (0..lanes).map(|i| Reg::S(EXEC + i));
            return match self.kind {
                Kind::Keep => (vec![Reg::V(a)], vec![Reg::V(b)]),
                Kind::Need => (std::iter::once(Reg::V(a)).chain(exec).collect(), vec![Reg::Scc]),
                Kind::Patch => (dedup(vec![Reg::V(a), Reg::V(b), Reg::V(c)]), vec![Reg::V(a), Reg::V(c)]),
                _ => (Vec::new(), Vec::new()),
            };
        }
//~ end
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
            Kind::Keep | Kind::Need | Kind::Patch => (Vec::new(), Vec::new()),
//~ end
        };
        (dedup(reads), writes)
    }

    /// [`crate::ir::operand_reads`]: its reads without the old value of a register it
    /// only writes.
    pub(crate) fn operand_reads(self, lanes: u8) -> Vec<Reg> {
//~ ray tracing
        if self.regs.is_some() {
            return self.effects(lanes).0;
        }
//~ end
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
            Kind::Keep | Kind::Need | Kind::Patch => Vec::new(),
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
        Synthetic { kind, site: self.ordinal, spare: self.spare, fields: self.fields, load: None, regs: None }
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
//~ ray tracing
    /// The instructions (by offset) that only take a structure view picked from the heap to the
    /// walks and the root loads ([`heap_views`]): the substitution drops them.
    dead: Vec<usize>,
    /// The reads across lanes of a walk's count repaired by replay ([`repair`]).
    repairs: Vec<repair::Repair>,
//~ end
}

impl Plan {
    /// Sites substituted.
    pub(crate) fn len(&self) -> usize {
        self.sites.len()
    }

    /// How the sites are substituted, for the log line.
//~ ray tracing
    fn mode(&self) -> String {
        let walks = if counted() && self.sites.iter().any(|s| s.site.body.is_some()) {
            "in place of the walks (with candidate bodies; counted)"
        } else {
            "in place of the walks"
        };
        match self.repairs.iter().map(|r| r.reads.len()).sum::<usize>() {
            0 => walks.to_owned(),
            n => format!("{walks}, {n} reads repaired by replay"),
        }
    }
//~ was
//    fn mode(&self) -> &'static str {
//        if counted() && self.sites.iter().any(|s| s.site.body.is_some()) {
//            "in place of the walks (with candidate bodies; counted)"
//        } else {
//            "in place of the walks"
//        }
//    }
//~ end
}

/// The sites of the program with this hash, checked against `p` (the program as decoded,
/// without substitution, whose resources `native` describes): `None` when the program is not
/// listed; otherwise the plan, or the name of the first check that failed.
pub(crate) fn plan(hash: u64, native: &crate::NativeProgram, p: &Program) -> Option<Result<Plan, String>> {
//~ ray tracing
    if !on_host() || p.blocks.iter().all(|b| b.insts.iter().all(|i| !i.name().starts_with("image_bvh"))) {
        return None;
    }
    // (find's lane conditions and the plan's share one time, [`Room`])
    let _begun = Begun::now();
    let planned = found(hash, p)?.and_then(|entry| check_all(entry, native, p));
    say_plan_time(hash);
    Some(planned)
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
//~ ray tracing
//~ was
//    if p.wave64 {
//        return Err("a wave64 program (the sites are read for wave32)".into());
//    }
//~ end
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
//~ ray tracing
    let mut lanes = Lanes::new(p, &st, res.as_ref(), walks.len())?;
//~ was
//    let mut lanes = Lanes::new(p, &st, res.as_ref())?;
//~ end
    lanes.set_walks(&walks);
//~ ray tracing
    // (the tests of a triangle pointer's kind that hold the same for every triangle)
    let masks: Vec<(Value, Bool)> = kind_masks(p, entry.sites, &walks, &ranges, &lanes.guards)
        .into_iter()
        .map(|(v, holds)| (v, if holds { Bool::TRUE } else { Bool::FALSE }))
        .collect();
    lanes.settle(&masks);
    // (the compares of a flag register with the literal the title marks lanes by)
    let masks = flag_masks(p, entry.sites, &walks, &ranges, &mut lanes);
    lanes.settle(&masks);
    // (the structure views picked from the heap, and what only takes them to the walks)
    let dead = heap_views(entry, native, p, res.as_ref(), &mut lanes, &walks, &ranges);
    #[cfg(test)]
    if tests::shown() && entry.sites.iter().any(|s| s.view_at != ViewAt::Table) {
        println!("heap views (what goes with them): {dead:x?}");
    }
    if lanes.b.overflowed() {
        return Err(lanes.too_large());
    }
    let dead = dead?;
//~ end
    let checked = lane_checks(entry, p, &mut lanes, &walks, &ends, &ranges);
    // (a condition built after the table of nodes filled up is wrong, and may have let a
    // check pass or fail)
    if lanes.b.overflowed() {
//~ ray tracing
        return Err(lanes.too_large());
//~ was
//        return Err(TOO_LARGE.into());
//~ end
    }
    checked?;
//~ ray tracing
    // (the reads across lanes of a walk's count that [`lane_checks`] left to be repaired)
    let wanted = std::mem::take(&mut lanes.repair);
    let mut repairs = Vec::new();
    if !wanted.is_empty() {
        let all = super::lower::all_lane_blocks(&st);
        let threads = match &native.io {
            crate::native::StageIo::Cs(cs) => Some(cs.threads),
            _ => None,
        };
        for (k, r) in wanted {
            let site = &entry.sites[k];
            let planned =
                repair::plan(entry, p, &mut lanes, &walks, &ends, &ranges, all.as_deref(), threads, k, r, sites[k].ordinal);
            if lanes.b.overflowed() {
                return Err(TOO_LARGE.into());
            }
            repairs.push(planned.map_err(|why| {
                format!(
                    "site {k} (E {:#x}): live out: {r:?}, an output the query gives as 0 (the walk's count), may be read across lanes after X (in any lane); not repaired: {why}",
                    site.entry
                )
            })?);
        }
        repair::allocate(p, &mut free, &mut repairs)?;
    }
    // (a copy of a walk takes the view the walk took: what only took it there stays)
    let dead = if repairs.is_empty() { dead } else { Vec::new() };
    Ok(Plan { sites, dead, repairs })
//~ was
//    Ok(Plan { sites })
//~ end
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
    // (the walks whose values a read across lanes may see, where no branch outside the walks
    // tests a walk's mask and no walk widens EXEC past its E's: [`Lanes::covers`])
    let mut tests = false;
    for q in 0..p.blocks.len() {
        if let Some(w) = lanes.when[q].filter(|_| lanes.walk_of[q].is_none() && lanes.index[q] != usize::MAX) {
            tests |= lanes.forget_walks(w) != w;
        }
    }
    for (w, end) in walks.iter().zip(ends) {
        match walk_outside(p, w, end.e) {
            // (what it writes by lane outside E's EXEC ends no read less: [`Lanes::covers`])
            #[cfg(test)]
            Ok(by_lane) if tests::shown() && !by_lane.is_empty() => {
                println!("site at E {:#x}: written by lane, maybe outside E's EXEC: {by_lane:?}", end.site.entry);
            }
            Ok(_) => {}
            Err(_) => tests = true,
        }
    }
    lanes.seen = match tests {
        true => Vec::new(),
        false => walks
            .iter()
            .zip(ends)
            .map(|(w, end)| {
                let mut after = vec![false; p.blocks.len()];
                let mut work = vec![end.x];
                while let Some(q) = work.pop() {
                    if !std::mem::replace(&mut after[q], true) {
                        work.extend(p.blocks[q].exit.successors());
                    }
                }
                (end.e, end.x, walk_defs(p, w, end.body.as_ref(), end.vcc_kept), after)
            })
            .collect(),
    };
    lanes.covered.clear();
    let (live, at_c) = lane_live_in(p, lanes, ends, &|_, r| !theirs.contains(&r))?;
//~ was
//    let (live, at_c) = lane_live_in(p, lanes, ends, &|_, _| false)?;
//~ end
    for (k, (w, end)) in walks.iter().zip(ends).enumerate() {
        let defined = walk_defs(p, w, end.body.as_ref(), end.vcc_kept);
        let x = x_reach(lanes, k, end.x);
        let read = live[end.x].iter().find(|(r, reads)| {
//~ ray tracing
            **r != Reg::S(EXEC)
                && !(p.wave64 && **r == Reg::S(EXEC + 1))
                && defined.contains(r)
                && !end.site.output(**r)
                && may_read(lanes, x, reads)
                // (unless nothing sees what the walk leaves in it: [`stale_unobserved`])
                && !stale_unobserved(entry, p, lanes, walks, ranges, k, **r)
//~ was
//            **r != Reg::S(EXEC) && defined.contains(r) && !end.site.output(**r) && may_read(lanes, x, reads)
//~ end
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
//~ ray tracing
        // An output the query gives as 0 (the walk's count, [`Meaning::Zero`]) is listed, so the
        // check above lets every read of it after X be. But a read of it across lanes that no
        // write ends ([`Lanes::covers`]: a write in every lane that ran the walk), where a lane of
        // the quad that ran the walk skipped its own write after X, sees there the walk's count
        // (on the console, and in the reference of the walks emulated on the host) and 0 from the
        // query: refused, unless with [`lod_host`]. Per-lane reads keep the exemption (an
        // `ANYWHERE` read is one that [`may_read`] always takes as possible).
        //
        // What a walk writes by lane outside E's EXEC ([`walk_outside`]) keeps no such read: a
        // read that reaches X here may see a lane of the walk. Where every lane of the walk wrote
        // the count after X (afeea48b's v8), the lanes that may differ are those outside E's EXEC,
        // where the host writes in neither translation ([`Lanes::covers`]): accepted.
        //
        // With [`repair_on`] such reads are left to [`repair`] (which [`check_all`] asks), and
        // [`lod_host`] does not take them as a lane's own.
        if !(lod_host() && !repair_on()) {
            let zero: Vec<Reg> = live[end.x]
                .iter()
                .filter(|(r, reads)| end.site.meaning(**r) == Some(Meaning::Zero) && reads.contains_key(&ANYWHERE))
                .map(|(r, _)| *r)
                .collect();
            if let Some(r) = zero.first() {
                if !repair_on() {
                    return Err(format!(
                        "site {k} (E {:#x}): live out: {r:?}, an output the query gives as 0 (the walk's count), may be read across lanes after X (in any lane)",
                        end.site.entry
                    ));
                }
                lanes.repair.extend(zero.iter().map(|&r| (k, r)));
            }
        }
//~ end
        if let Some(range) = &end.body {
            let into = |r: &Reg, reads: &Reads| {
                *r != Reg::S(EXEC)
//~ ray tracing
                    && !(p.wave64 && *r == Reg::S(EXEC + 1))
//~ end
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
        None => site.outputs.iter().find(|o| matches!(o.1, T | NearestOther | Const(_))).map(|o| o.1),
//~ was
//        None => site.outputs.iter().find(|o| !matches!(o.1, Hit | Zero | CommittedTOrEntry)).map(|o| o.1),
//~ end
        Some(body) => site
            .outputs
            .iter()
            .find(|o| matches!(o.1, T | Const(_)))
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
    // (a copy of a walk, body and all, reads as the walk reads: [`repair`])
    let replay = replay_blocks(p);
    for (b, block) in p.blocks.iter().enumerate() {
        if replay[b] {
            continue;
        }
        for (i, inst) in block.insts.iter().enumerate() {
            if own.contains(&inst.machine.offset) {
                own_read(inst, (b, i), w);
            }
        }
    }
}

/// The blocks of the copies of walks a repair runs ([`repair`]): from the edge a
/// [`Kind::Need`]'s branch does not take, up to the block of the [`Kind::Patch`].
fn replay_blocks(p: &Program) -> Vec<bool> {
    let mut out = vec![false; p.blocks.len()];
    let patch = |b: usize| p.blocks[b].insts.iter().any(|i| Synthetic::of(&i.machine).is_some_and(|s| s.kind == Kind::Patch));
    let mut work = Vec::new();
    for block in &p.blocks {
        let n = block.insts.len();
        if n >= 2
            && Synthetic::of(&block.insts[n - 2].machine).is_some_and(|s| s.kind == Kind::Need)
            && let Exit::Branch { not_taken, .. } = block.exit
        {
            work.push(not_taken);
        }
    }
    while let Some(b) = work.pop() {
        if out[b] || patch(b) {
            continue;
        }
        out[b] = true;
        work.extend(p.blocks[b].exit.successors());
    }
    out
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
//~ ray tracing
        if inst.write(Reg::V(cand)).is_some() || writes_exec(p, inst) {
//~ was
//        if inst.write(Reg::V(cand)).is_some() || inst.write(Reg::S(EXEC)).is_some() {
//~ end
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

//~ ray tracing
/// Whether EXEC at X is EXEC at E, as the query leaves it: X's first instruction sets EXEC
/// from a register without reading it (check 4 then covers that register), or every edge
/// from the walk into X carries EXEC as it was at E. The latter by a must-analysis over W of
/// the registers that hold E's EXEC: a copy carries it, a save of EXEC carries its old value,
/// an AND or OR of two such registers is it again; any other write ends it.
///
/// In a wave64 program EXEC is the pair from `S(EXEC)` on, and so is each mask that holds it:
/// a pair named by its low register, carried by the 64-bit forms only; a write of either dword
/// of a pair ends it.
fn exec_kept(p: &Program, w: &[bool], e: usize, x: usize) -> bool {
    let exec = Reg::S(EXEC);
    let (mov, and, or) = if p.wave64 { ("s_mov_b64", "s_and_b64", "s_or_b64") } else { ("s_mov_b32", "s_and_b32", "s_or_b32") };
    if let Some(first) = p.blocks[x].insts.first()
        && first.name() == mov
        && first.write(exec).is_some()
        && first.read(exec).is_none()
        && !(p.wave64 && first.read(Reg::S(EXEC + 1)).is_some())
    {
        return true;
    }
    // (a register, or a wave64 program's pair by its low register)
    let n = 1 + usize::from(p.wave64);
    let one = |regs: &[Reg]| match *regs {
        [r] if n == 1 => Some(r),
        [Reg::S(a), Reg::S(b)] if n == 2 && b == a + 1 => Some(Reg::S(a)),
        _ => None,
    };
    let transfer = |held: &mut BTreeSet<Reg>, inst: &Inst| {
        let name = inst.name();
        let before = held.clone();
        let src: Vec<Vec<Reg>> = match &inst.fields {
            Fields::Sop { src, .. } => src.iter().map(regs_of).collect(),
            _ => Vec::new(),
        };
        let single = |k: usize| src.get(k).and_then(|r| one(r));
        let dst = match &inst.fields {
            Fields::Sop { dst: Some(d), .. } => one(&regs_of(d)),
            _ => None,
        };
        let carried = match name {
            _ if name == mov => single(0).is_some_and(|s| before.contains(&s)),
            _ if name == and || name == or => {
                single(0).is_some_and(|s| before.contains(&s)) && single(1).is_some_and(|s| before.contains(&s))
            }
            _ if name.contains("saveexec") => before.contains(&exec),
            _ => false,
        };
        for (r, _) in &inst.writes {
            held.remove(r);
            // (the pair whose high dword this is)
            if let Reg::S(s @ 1..) = *r
                && p.wave64
            {
                held.remove(&Reg::S(s - 1));
            }
        }
        if carried && let Some(d) = dst {
            held.insert(d);
        }
    };
//~ was
///// Whether EXEC at X is EXEC at E, as the query leaves it: X's first instruction sets EXEC
///// from a register without reading it (check 4 then covers that register), or every edge
///// from the walk into X carries EXEC as it was at E. The latter by a must-analysis over W of
///// the registers that hold E's EXEC: a copy carries it, a save of EXEC carries its old value,
///// an AND or OR of two such registers is it again; any other write ends it.
//fn exec_kept(p: &Program, w: &[bool], e: usize, x: usize) -> bool {
//    let exec = Reg::S(EXEC);
//    if let Some(first) = p.blocks[x].insts.first()
//        && first.name() == "s_mov_b32"
//        && first.write(exec).is_some()
//        && first.read(exec).is_none()
//    {
//        return true;
//    }
//    let transfer = |held: &mut BTreeSet<Reg>, inst: &Inst| {
//        let name = inst.name();
//        let before = held.clone();
//        let src: Vec<Vec<Reg>> = match &inst.fields {
//            Fields::Sop { src, .. } => src.iter().map(regs_of).collect(),
//            _ => Vec::new(),
//        };
//        let single = |k: usize| match src.get(k).map(Vec::as_slice) {
//            Some(&[r]) => Some(r),
//            _ => None,
//        };
//        let dst = match &inst.fields {
//            Fields::Sop { dst: Some(d), .. } => match regs_of(d)[..] {
//                [r] => Some(r),
//                _ => None,
//            },
//            _ => None,
//        };
//        let carried = match name {
//            "s_mov_b32" => single(0).is_some_and(|s| before.contains(&s)),
//            "s_and_b32" | "s_or_b32" => {
//                single(0).is_some_and(|s| before.contains(&s)) && single(1).is_some_and(|s| before.contains(&s))
//            }
//            _ if name.contains("saveexec") => before.contains(&exec),
//            _ => false,
//        };
//        for (r, _) in &inst.writes {
//            held.remove(r);
//        }
//        if carried && let Some(d) = dst {
//            held.insert(d);
//        }
//    };
//~ end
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
//~ ray tracing

/// The registers the walk `w` (from E's block `e`) may write in a lane outside EXEC at E: those
/// a `v_writelane` writes (its lane whatever EXEC is; told for the tests' `LARP_TEST_SHOW` only,
/// as no check asks it now: [`Lanes::covers`]); or `Err` with the offset of a write of
/// EXEC not proven a subset of EXEC at E (then any). By a must-analysis over W of the SGPRs
/// (dword by dword) that hold a subset of a dword of E's EXEC: EXEC itself at E; a copy of one;
/// an AND with one; an AND-NOT of one by anything; an OR, XOR or select of two of the same
/// dword; the old EXEC a save keeps; the new EXEC of a save that ANDs (or ORs, XORs) it as these
/// do; a compare's lanes (a `v_cmpx` EXEC, a `v_cmp` mask: never a lane outside EXEC); a
/// constant 0. Any other write ends it, and a write of EXEC whose dword is not then such a subset of the same dword of E's
/// EXEC widens it ([`Lanes::covers`] assumes no lane outside E's EXEC runs the walk; what the
/// walk writes by lane there, the console writes and the host does not).
fn walk_outside(p: &Program, w: &[bool], e: usize) -> Result<HashSet<Reg>, usize> {
    let words = 1 + usize::from(p.wave64);
    // (per SGPR: the dword of E's EXEC it is a subset of)
    type Held = BTreeMap<Reg, u8>;
    let start: Held = (0..words).map(|k| (Reg::S(EXEC + k as u8), k as u8)).collect();
    let mut lane_writes: HashSet<Reg> = HashSet::new();
    // `Err`: the offset of a write that widens EXEC.
    let mut transfer = |held: &mut Held, inst: &Inst| -> Result<(), usize> {
        let name = inst.name();
        let at = inst.machine.offset;
        if name.starts_with("v_writelane") {
            lane_writes.extend(inst.writes.iter().map(|w| w.0));
        }
        let before = held.clone();
        // (dword `j` of operand `op` is a subset of dword `k` of E's EXEC)
        let sub = |op: Option<&Operand>, j: usize, k: u8| match op {
            Some(Operand::Const(128)) => true,
            Some(op) => regs_of(op).get(j).is_some_and(|r| before.get(r) == Some(&k)),
            None => false,
        };
        let exec_sub = |j: usize, k: u8| before.get(&Reg::S(EXEC + j as u8)) == Some(&k);
        let mut made: Vec<(Reg, u8)> = Vec::new();
        match &inst.fields {
            Fields::Sop { dst, src, .. } => {
                let width = if name.ends_with("_b64") { 2 } else { 1 };
                let op = name.trim_end_matches("_b64").trim_end_matches("_b32");
                let (s0, s1) = (src.first(), src.get(1));
                for j in 0..width {
                    for k in 0..words as u8 {
                        let into = match op {
                            "s_mov" => sub(s0, j, k),
                            "s_and" => sub(s0, j, k) || sub(s1, j, k),
                            "s_andn2" => sub(s0, j, k),
                            "s_or" | "s_xor" | "s_cselect" => sub(s0, j, k) && sub(s1, j, k),
                            _ if op.ends_with("_saveexec") => exec_sub(j, k),
                            "s_andn1_wrexec" => exec_sub(j, k),
                            "s_andn2_wrexec" => sub(s0, j, k),
                            _ => false,
                        };
                        if into && let Some(d) = dst.as_ref().and_then(|d| regs_of(d).get(j).copied()) {
                            made.push((d, k));
                        }
                        let new_exec = match op {
                            "s_and_saveexec" => exec_sub(j, k) || sub(s0, j, k),
                            "s_andn1_saveexec" | "s_andn1_wrexec" => exec_sub(j, k),
                            "s_andn2_saveexec" | "s_andn2_wrexec" => sub(s0, j, k),
                            "s_or_saveexec" | "s_xor_saveexec" => exec_sub(j, k) && sub(s0, j, k),
                            _ => false,
                        };
                        if new_exec {
                            made.push((Reg::S(EXEC + j as u8), k));
                        }
                    }
                }
            }
            Fields::Valu(_) if name.starts_with("v_cmp") => {
                // (the mask's dword `j`, EXEC's or another pair's: of the lanes of EXEC's
                // dword `j`)
                let is_exec = |s: u8| (EXEC..EXEC + words as u8).contains(&s);
                let mut other: Vec<u8> =
                    inst.writes.iter().filter_map(|w| match w.0 {
                        Reg::S(s) if !is_exec(s) => Some(s),
                        _ => None,
                    }).collect();
                other.sort_unstable();
                other.dedup();
                for &(r, _) in &inst.writes {
                    let j = match r {
                        Reg::S(s) if is_exec(s) => usize::from(s - EXEC),
                        Reg::S(s) => other.iter().position(|&o| o == s).unwrap_or(usize::MAX),
                        _ => continue,
                    };
                    if j < words && let Some(&k) = before.get(&Reg::S(EXEC + j as u8)) {
                        made.push((r, k));
                    }
                }
            }
            _ => {}
        }
        for (r, _) in &inst.writes {
            held.remove(r);
        }
        for (r, k) in made {
            held.insert(r, k);
        }
        for j in 0..words {
            let r = Reg::S(EXEC + j as u8);
            if inst.write(r).is_some() && held.get(&r) != Some(&(j as u8)) {
                return Err(at);
            }
        }
        Ok(())
    };
    let order = crate::ir::reverse_postorder(&p.blocks);
    // `None`: not reached yet (every register).
    let mut out: Vec<Option<Held>> = vec![None; p.blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for &b in order.iter().filter(|&&b| w[b]) {
            let mut held: Option<Held> = (b == e).then(|| start.clone());
            for &q in p.blocks[b].preds.iter().filter(|&&q| w[q]) {
                if let Some(o) = &out[q] {
                    held = Some(match held {
                        None => o.clone(),
                        Some(h) => h.into_iter().filter(|(r, k)| o.get(r) == Some(k)).collect(),
                    });
                }
            }
            let Some(mut held) = held else { continue };
            for inst in &p.blocks[b].insts {
                transfer(&mut held, inst)?;
            }
            if out[b].as_ref() != Some(&held) {
                out[b] = Some(held);
                changed = true;
            }
        }
    }
    Ok(lane_writes)
}

/// Whether `inst` writes each of its VGPRs whole in every lane EXEC holds: not a write that
/// may keep another lane's old value (DPP, whose row and bank masks or out-of-range and
/// inactive source lanes leave lanes unwritten; `v_permlane*`, likewise; `v_writelane`, one
/// lane), nor one of a register M0 picks (`v_movrel*`, `v_swaprel*`: the IR lists every VGPR
/// from the base up as written, and one is). Parts and accumulators are [`old_reads`].
fn full_write(inst: &Inst) -> bool {
    let name = inst.name();
    !matches!(&inst.fields, Fields::Valu(v) if v.dpp.is_some())
        && !["v_permlane", "v_writelane", "v_movrel", "v_swaprel"].iter().any(|n| name.starts_with(n))
}
//~ end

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
/// The values that hold, in every lane, a triangle's node pointer itself that a walk leaves
/// (committed or candidate) or 0, which is what such a pointer is on a miss: the walks' own,
/// and of the kept code the phis of such values, the plain copies of one (`v_mov_b32`), the
/// plain moves of a literal 0 and the plain selects between two (`v_cndmask_b32`). A write
/// under a guard (`guards`) keeps the register's old value in the other lanes, which then
/// has to be one too. The largest such set: the title keeps the nearest hit of several
/// walks round a loop, and the loop's phis hold one if what enters and what goes round do.
fn hit_pointers(kept: &Kept, guards: &[Vec<Option<Bool>>]) -> HashSet<Value> {
    let hit = |list: &[(u8, Meaning)]| -> Vec<Reg> { list.iter().filter(|o| o.1 == Meaning::Hit).map(|o| Reg::V(o.0)).collect() };
    let base: HashSet<Value> = kept
        .sites
        .iter()
        .enumerate()
        .flat_map(|(k, s)| {
            let mut regs = hit(s.outputs);
            regs.extend(s.body.iter().flat_map(|b| hit(b.candidates)));
            walk_values(kept.p, &kept.walks[k], kept.ranges[k].as_ref(), &regs)
        })
        .collect();
    // What each other value needs to be one: every value listed.
    let mut needs: HashMap<Value, Vec<Value>> = HashMap::new();
    for &b in &kept.order {
        if !kept.phis(b) {
            continue;
        }
        for ph in kept.p.blocks[b].phis.iter().filter(|ph| !ph.args.is_empty()) {
            needs.insert(ph.value, ph.args.clone());
        }
    }
    for (b, i, inst) in kept.insts() {
        let Fields::Valu(v) = &inst.fields else { continue };
        let plain = v.abs == 0 && v.neg == 0 && v.opsel == 0 && !v.clamp && v.omod == 0 && v.sdwa.is_none() && v.dpp.is_none();
        let [(Reg::V(to), value)] = inst.writes[..] else { continue };
        let data = match (inst.name(), v.src.len()) {
            ("v_mov_b32", 1) => &v.src[..1],
            ("v_cndmask_b32", 3) => &v.src[..2],
            _ => continue,
        };
        // (a literal 0 needs nothing; a register, its value)
        let of = |op: &Operand| -> Option<Option<Value>> {
            match *op {
                Operand::Vector { reg, dwords: 1 } => inst.read(Reg::V(reg)).map(Some),
                _ => (constant(op) == Some(0)).then_some(None),
            }
        };
        let Some(mut need) = data.iter().map(of).collect::<Option<Vec<Option<Value>>>>() else { continue };
        if !plain {
            continue;
        }
        if guards[b][i].is_some() {
            let Some(old) = inst.read(Reg::V(to)) else { continue };
            need.push(Some(old));
        }
        needs.insert(value, need.into_iter().flatten().collect());
    }
    let mut out: HashSet<Value> = base.iter().copied().chain(needs.keys().copied()).collect();
    loop {
        let gone: Vec<Value> = needs
            .iter()
            .filter(|&(v, need)| out.contains(v) && !base.contains(v) && !need.iter().all(|n| out.contains(n)))
            .map(|(&v, _)| v)
            .collect();
        if gone.is_empty() {
            break;
        }
        for v in gone {
            out.remove(&v);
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
fn kind_masks(
    p: &Program,
    sites: &[Site],
    walks: &[Vec<bool>],
    ranges: &[Option<Range>],
    guards: &[Vec<Option<Bool>>],
) -> Vec<(Value, bool)> {
    let order = crate::ir::reverse_postorder(&p.blocks);
    let kept = Kept { p, sites, walks, ranges, order };
    let (hits, def) = (hit_pointers(&kept, guards), kept_defs(&kept));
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

/// The masks the kept compares of a flag register write, each with the lanes in which it holds
/// (for [`Lanes::settle`]). The title marks lanes by a register: a literal under one mask,
/// another literal `c` under a narrower one, and later, back under the first, a compare with
/// `c` whose mask is then the narrower one again. The lane conditions take a compare's mask as
/// a variable of its own, and what the narrower mask alone ran then looks as if any lane of
/// the first could read it.
///
/// For a compare (`eq`, `ne`) outside every loop of a VGPR with a literal `c`: followed over the
/// kept code ([`Kept::follow`]), the lanes in which the register may hold a `c` that a plain
/// `v_mov_b32` of the literal outside every loop put there, those in which it may hold another
/// literal so put, and those in which it may hold anything (any other write, and every value
/// the kept code does not write: it may be `c` too). A guarded write keeps the old value in the
/// other lanes ([`Lanes::written`]). Where no lane that runs the compare may hold anything, and
/// none is in both of the others, it gives the first (`ne`: its complement) in every lane that runs it,
/// and 0 in the others. Not in a wave64 program.
fn flag_masks(p: &Program, sites: &[Site], walks: &[Vec<bool>], ranges: &[Option<Range>], lanes: &mut Lanes) -> Vec<(Value, Bool)> {
    // (a wave64 mask is a pair of dwords, which this does not follow)
    if p.wave64 {
        return Vec::new();
    }
    let order = crate::ir::reverse_postorder(&p.blocks);
    let kept = Kept { p, sites, walks, ranges, order };
    let plain = |v: &crate::gfx10::Valu| {
        v.abs == 0 && v.neg == 0 && v.opsel == 0 && !v.clamp && v.omod == 0 && v.sdwa.is_none() && v.dpp.is_none()
    };
    let register = |op: &Operand| match *op {
        Operand::Vector { reg, dwords: 1 } => Some(reg),
        _ => None,
    };
    // (block, index, register, literal, whether it tests for equal, the mask's value)
    let mut tests: Vec<(usize, usize, u8, u32, bool, Value)> = Vec::new();
    for (b, i, inst) in kept.insts() {
        let Fields::Valu(v) = &inst.fields else { continue };
        if !lanes.within[b].is_empty() || !plain(v) || v.src.len() != 2 {
            continue;
        }
        let name = inst.name();
        let equal = match name.strip_prefix("v_cmpx_").or_else(|| name.strip_prefix("v_cmp_")) {
            Some("eq_u32" | "eq_i32") => true,
            Some("ne_u32" | "ne_i32") => false,
            _ => continue,
        };
        let (c, reg) = match (constant(&v.src[0]), register(&v.src[1]), constant(&v.src[1]), register(&v.src[0])) {
            (Some(c), Some(r), _, _) | (_, _, Some(c), Some(r)) => (c, r),
            _ => continue,
        };
        let mask = if name.starts_with("v_cmpx") {
            inst.write(Reg::S(EXEC))
        } else {
            inst.writes.iter().find(|w| matches!(w.0, Reg::S(_))).map(|w| w.1)
        };
        if let Some(mask) = mask {
            tests.push((b, i, reg, c, equal, mask));
        }
    }
    // (the literal a plain move outside every loop puts in the register)
    let literal = |within: &[Vec<usize>], b: usize, inst: &Inst, reg: u8| -> Option<u32> {
        let Fields::Valu(v) = &inst.fields else { return None };
        let moves = within[b].is_empty()
            && inst.name() == "v_mov_b32"
            && plain(v)
            && v.src.len() == 1
            && matches!(inst.writes[..], [(Reg::V(to), _)] if to == reg);
        v.src.first().and_then(constant).filter(|_| moves)
    };
    let marks = |within: &[Vec<usize>], b: usize, inst: &Inst, reg: u8, c: u32| literal(within, b, inst, reg) == Some(c);
    // Every value the kept code reads and does not write: anything.
    let mut defined: HashSet<Value> = kept.insts().flat_map(|(_, _, inst)| inst.writes.iter().map(|w| w.1)).collect();
    let phis = || kept.order.iter().filter(|&&b| kept.phis(b)).flat_map(|&b| p.blocks[b].phis.iter());
    defined.extend(phis().map(|ph| ph.value));
    let read = kept.insts().flat_map(|(_, _, inst)| inst.reads.iter().map(|r| r.1)).chain(phis().flat_map(|ph| ph.args.iter().copied()));
    let outside: HashMap<Value, Bool> = read.filter(|v| !defined.contains(v)).map(|v| (v, Bool::TRUE)).collect();
    let mut keys: Vec<(u8, u32)> = tests.iter().map(|t| (t.2, t.3)).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut out = Vec::new();
    for (reg, c) in keys {
        let within = lanes.within.clone();
        if !kept.insts().any(|(b, _, inst)| marks(&within, b, inst, reg, c)) {
            continue;
        }
        // (the literal `c`; another literal; anything)
        let mut step = |lanes: &mut Lanes, of: &[HashMap<Value, Bool>; 3], b: usize, i: usize, inst: &Inst, _: Option<&[Reg]>| -> Vec<[Bool; 3]> {
            let put = literal(&within, b, inst, reg);
            inst.writes
                .iter()
                .map(|&(r, _)| {
                    let new = match put.filter(|_| r == Reg::V(reg)) {
                        Some(k) if k == c => [Bool::TRUE, Bool::FALSE, Bool::FALSE],
                        Some(_) => [Bool::FALSE, Bool::TRUE, Bool::FALSE],
                        None => [Bool::FALSE, Bool::FALSE, Bool::TRUE],
                    };
                    [0, 1, 2].map(|k| lanes.written(&of[k], inst, b, i, r, new[k]))
                })
                .collect()
        };
        let [is, other, any] = kept.follow(lanes, [HashMap::new(), HashMap::new(), outside.clone()], false, &mut step);
        if lanes.b.overflowed() {
            return Vec::new();
        }
        for &(b, i, r, _, equal, mask) in tests.iter().filter(|t| (t.2, t.3) == (reg, c)) {
            let inst = &p.blocks[b].insts[i];
            let held = |lanes: &mut Lanes, of: &Passed| lanes.used(of.at(b), inst, b, &[Reg::V(r)]).first().map_or(Bool::FALSE, |u| u.1);
            let (is, other, any) = (held(lanes, &is), held(lanes, &other), held(lanes, &any));
            let both = lanes.and(is, other);
            if is == Bool::FALSE || lanes.runs(b, i, both) || lanes.runs(b, i, any) {
                continue;
            }
            // (the mask is 0 in a lane that does not run the compare)
            let holds = if equal { is } else { lanes.not(is) };
            let ran = match lanes.guards[b][i] {
                Some(g) => lanes.and(g, lanes.reach[b]),
                None => lanes.reach[b],
            };
            out.push((mask, lanes.and(holds, ran)));
        }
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
//~ ray tracing

/// Walks from which a program's lane conditions have more room than [`NODES`], for a while
/// ([`room`]): the title's programs of 36 walks (fb515ca9's `find` builds some 23M nodes).
const MANY_WALKS: usize = 36;

/// Nodes the lane conditions of a program with fewer walks than [`MANY_WALKS`] may have.
const NODES: usize = 1 << 24;

/// What a node of the lane conditions costs, with its share of the unique table and of the memo
/// of results, and the old and new tables side by side while one grows: fb515ca9's `find`
/// (09/12/2026, offline) built 23.06M nodes with 34.3M results kept, about 2.07 GB at its end
/// and 2.79 GB of peak commit for the whole process, some 121 bytes a node; the rest a margin
/// for a program whose memo keeps more results a node, up to [`RESULTS_A_NODE`].
const NODE_BYTES: u64 = 160;

/// Results the memo of lane conditions with more room than [`NODES`] keeps at most, a node of
/// the room (fb515ca9's `find` keeps some 1.5 a node; more and the memo starts anew, which
/// costs time, not other nodes): so the megabytes asked bound the memo too.
const RESULTS_A_NODE: usize = 2;

/// Of a program's lane conditions: the nodes they may have, and for how long they may take
/// more than [`NODES`] (from the start of the program's [`plan`], or from the making of their
/// [`Lanes`] outside one); past either they are too large ([`TOO_LARGE`]), and the program is
/// translated with its walks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Room {
    nodes: usize,
    time: Option<std::time::Duration>,
}

/// When a [`plan`] began: by the clock, and by the time its thread had run until then
/// (`crate::structure::thread_time`; `None` where that cannot be asked).
type Start = (std::time::Instant, Option<std::time::Duration>);

/// [`Start`], now.
fn start_now() -> Start {
    (std::time::Instant::now(), crate::structure::thread_time())
}

thread_local! {
    /// When the [`plan`] this thread is making began, while it makes one: its lane conditions
    /// (`find`'s and the plan's) share one [`Room::time`].
    static BEGUN: std::cell::Cell<Option<Start>> = const { std::cell::Cell::new(None) };
}

/// Marks a [`plan`] begun on this thread ([`BEGUN`]) until it is dropped.
struct Begun(Option<Start>);

impl Begun {
    fn now() -> Self {
        Begun(BEGUN.replace(Some(start_now())))
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        BEGUN.set(self.0);
    }
}

/// The deadline of lane conditions of `room` made now ([`Room::time`]): `None`, none (also
/// when it is past what an instant holds). By the clock, or with `LARP_RT_LANES_CLOCK=thread`
/// by the thread's own time ([`lanes_clock_thread`]) where that can be asked.
fn deadline(room: Room) -> Option<crate::structure::Deadline> {
    deadline_from(BEGUN.get().unwrap_or_else(start_now), room.time?, lanes_clock_thread())
}

/// [`deadline`] of lane conditions that may take `time` from `begun`, by the thread's own time
/// (`thread`) or by the clock.
fn deadline_from(begun: Start, time: std::time::Duration, thread: bool) -> Option<crate::structure::Deadline> {
    use crate::structure::Deadline;
    match begun {
        (_, Some(ran)) if thread => ran.checked_add(time).map(Deadline::Thread),
        (at, _) => at.checked_add(time).map(Deadline::Clock),
    }
}

/// A [`plan`] that took this long by the clock says how long it took ([`say_plan_time`]): the
/// programs of many walks do (some 35 to 65 s each in the preparations read on 23/12), and
/// few others.
const PLAN_TIME_SAID_FROM: std::time::Duration = std::time::Duration::from_secs(10);

/// Says in the log, once the [`plan`] this thread is making ([`BEGUN`]) is made or refused,
/// how long it took by the clock and of its thread's own time, where that is
/// [`PLAN_TIME_SAID_FROM`] or more: what [`Room::time`] is to be judged by on the machine at
/// hand (the log said only whether the time ran out, never by how much it fit).
fn say_plan_time(hash: u64) {
    let Some((at, ran)) = BEGUN.get() else { return };
    let clock = at.elapsed();
    if clock < PLAN_TIME_SAID_FROM {
        return;
    }
    let thread = ran.zip(crate::structure::thread_time()).map(|(before, now)| now.saturating_sub(before));
    eprintln!("{}", plan_time_said(hash, clock, thread, room_asked().0, lanes_clock_thread()));
}

/// What [`say_plan_time`] says of program `hash`: `clock` and `thread` the time its plan took,
/// `seconds` what the lane conditions of a program of many walks may take, of the thread's own
/// time (`by_thread`) or of the clock. Pure, for testing.
fn plan_time_said(
    hash: u64,
    clock: std::time::Duration,
    thread: Option<std::time::Duration>,
    seconds: u64,
    by_thread: bool,
) -> String {
    let thread = match thread {
        Some(t) => format!("{:.1} s of its thread's own time", t.as_secs_f64()),
        None => "its thread's own time not known".to_string(),
    };
    format!(
        "RT-PLAN {hash:016x}: planned in {:.1} s of the clock, {thread} (the lane conditions of {MANY_WALKS} walks or more \
         may take {seconds} s of {}: LARP_RT_LANES_SECONDS, LARP_RT_LANES_CLOCK)",
        clock.as_secs_f64(),
        if by_thread { "their thread's own time" } else { "the clock" }
    )
}

/// [`TOO_LARGE`], with which of the room ran out where it was more than [`NODES`] ([`room`]):
/// `b`, the lane conditions of a program with `walks` walks.
fn too_large(b: &crate::structure::Bools, walks: usize) -> String {
    note_room(b.overflowed(), room(walks));
    let (seconds, mb) = room_asked();
    match room(walks) {
        Room { time: None, .. } => TOO_LARGE.into(),
        Room { nodes, .. } if b.late() => format!(
            "{TOO_LARGE}: past the {seconds} s they may take ({walks} walks, {} of {nodes} nodes; LARP_RT_LANES_SECONDS{})",
            b.size(),
            if lanes_clock_thread() { ", of the thread's own time: LARP_RT_LANES_CLOCK=thread" } else { "" }
        ),
        Room { nodes, .. } => {
            format!("{TOO_LARGE}: past the {nodes} nodes they may have ({walks} walks, {mb} MB; LARP_RT_LANES_MB)")
        }
    }
}

/// [`room_for`] `walks` with the room asked for ([`room_asked`]).
fn room(walks: usize) -> Room {
    let (seconds, mb) = room_asked();
    room_for(walks, seconds, mb)
}

/// The room of the lane conditions of a program with `walks` walks: [`NODES`] and no deadline,
/// as before, below [`MANY_WALKS`] (or with `seconds` or `mb` 0); from it on, the nodes `mb`
/// megabytes hold ([`NODE_BYTES`]), never fewer than [`NODES`], with `seconds` for those past
/// [`NODES`].
fn room_for(walks: usize, seconds: u64, mb: u64) -> Room {
    if walks < MANY_WALKS || seconds == 0 || mb == 0 {
        return Room { nodes: NODES, time: None };
    }
    let nodes = mb.saturating_mul(1 << 20) / NODE_BYTES;
    Room {
        nodes: usize::try_from(nodes).unwrap_or(usize::MAX).clamp(NODES, u32::MAX as usize),
        time: Some(std::time::Duration::from_secs(seconds)),
    }
}

/// `LARP_RT_LANES_SECONDS` (60 unless set; 180 unless set with `LARP_RT_LANES_CLOCK=thread`)
/// and `LARP_RT_LANES_MB` (4096): the room of the lane conditions of a program of
/// [`MANY_WALKS`] or more ([`room_for`]; 0 in either: as below it). Keyed in [`feed`].
fn room_asked() -> (u64, u64) {
    static ASKED: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| {
        let read = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(or);
        (read("LARP_RT_LANES_SECONDS", seconds_by_default(lanes_clock_thread())), read("LARP_RT_LANES_MB", 4096))
    })
}

/// The seconds of [`room_asked`] where none are asked: 60 of the clock, as since 09/12; of the
/// thread's own time ([`lanes_clock_thread`]) 180. The 60 are a narrow fit on the machine they
/// were chosen on (a Core Ultra 9 290HX, 8 fast cores and 16 slower ones): of eight
/// preparations read on 23/12, fb515ca9 planned within them in six and in two had not made
/// its first 16.8M nodes by then (of some 23M), which is at least 1.4 times slower, with the
/// two other programs of 36 walks planned beside it in each. A thread's own time does not
/// count what it waits for a core, and it still takes more of it on a slower core or
/// processor for the same nodes: hence three times as much.
fn seconds_by_default(thread: bool) -> u64 {
    if thread { 180 } else { 60 }
}

/// `LARP_RT_LANES_CLOCK=thread` (FAVELA 23/12; off unless set, `wall` or anything else: the
/// clock, as before): the time the lane conditions of a program of many walks may take
/// ([`Room::time`]) is counted of the thread that makes them, not of the clock, and is 180
/// seconds where none are asked ([`seconds_by_default`]). The clock also counts what the
/// thread waits while others have the processor, and those lane conditions are made while the
/// rest of the title's programs are translated beside them, and the title runs: by it one
/// program got its queries in some preparations and its walks in others on one machine
/// (fb515ca9: two of eight; twelve later runs then took its walks by the shader cache's
/// marker), and with the walks its rays meet nothing. Keyed in [`feed`], as the room: a
/// translation marked as fallen back by the clock is tried again.
fn lanes_clock_thread() -> bool {
    static THREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *THREAD.get_or_init(|| parse_lanes_clock(std::env::var("LARP_RT_LANES_CLOCK").ok().as_deref()))
}

/// `LARP_RT_LANES_CLOCK`'s value: the thread's own time for `thread` alone. Pure, for testing.
fn parse_lanes_clock(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("thread"))
}

//~ end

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
//~ ray tracing
    /// Per site whose walk a cross-lane read may see the values of ([`Self::covers`]): its E
    /// and X blocks, the registers its walk defines and the blocks a way leads to from X; set
    /// by [`lane_checks`].
    seen: Vec<(usize, usize, HashSet<Reg>, Vec<bool>)>,
    /// [`Self::covers`]' answers by (block, instruction, register).
    covered: HashMap<(usize, usize, Reg), bool>,
    /// [`Self::exec_covers`]' answers by (block, instruction, site, the site's E), and what it
    /// chases by, made once: each block's immediate dominator, and the place in its block of
    /// the instruction making each value ([`made_at`]).
    exec_covered: HashMap<(usize, usize, usize, usize), bool>,
    idom: std::cell::OnceCell<Vec<usize>>,
    made_at: std::cell::OnceCell<HashMap<Value, usize>>,
    /// Its room ([`room`]): with a time for a program of many walks, whose overflow is
    /// noted when it is dropped ([`note_room`]).
    room: Room,
    /// The outputs of the walks' counts read across lanes after X that [`lane_checks`] leaves
    /// to [`repair`] ([`repair_on`]): (site, register).
    repair: Vec<(usize, Reg)>,
//~ end
}

//~ ray tracing
impl Drop for Lanes<'_> {
    /// Lane conditions that overflowed the room of a program of many walks, however the
    /// check that made them ends (some say only [`TOO_LARGE`]): noted ([`take_room_ran_out`]).
    fn drop(&mut self) {
        note_room(self.b.overflowed(), self.room);
    }
}

//~ end
impl<'a> Lanes<'a> {
    /// The conditions of `st`, the structurised `p`, with the compares of the per-lane
    /// resource loops that resource tracking proved (`res`) true in every lane: so
    /// `lower.rs` `valu` emits them, and each lane that enters such a loop runs its body once
    /// and leaves (its retry mask is empty).
//~ ray tracing
    /// `walks`: the program's walks, which give the table its room ([`room`]).
    fn new(p: &'a Program, st: &Structured, res: Option<&crate::resource::Resources>, walks: usize) -> Result<Self, String> {
        let mut b = st.bools.clone();
        // (dozens of walks in one program; from [`MANY_WALKS`] on, more for a while)
        let room = room(walks);
        b.allow(room.nodes);
        if room.nodes > NODES {
            b.remember(room.nodes.saturating_mul(RESULTS_A_NODE));
        }
        if let Some(at) = deadline(room) {
            b.until(at, NODES);
        }
//~ was
//    fn new(p: &'a Program, st: &Structured, res: Option<&crate::resource::Resources>) -> Result<Self, String> {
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
//~ ray tracing
            return Err(too_large(&b, walks));
//~ was
//            return Err("lane conditions too large".into());
//~ end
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
//~ ray tracing
            seen: Vec::new(),
            covered: HashMap::new(),
            exec_covered: HashMap::new(),
            idom: std::cell::OnceCell::new(),
            made_at: std::cell::OnceCell::new(),
            room,
            repair: Vec::new(),
//~ end
        })
    }

//~ ray tracing
    /// Takes the lane atoms of these masks (each a compare's, by the value of its low dword) as
    /// the value given with it in every lane, as [`Self::new`] takes the proven compares of
    /// the per-lane resource loops.
    fn settle(&mut self, masks: &[(Value, Bool)]) {
        let vars: Vec<(Bool, Bool)> = masks.iter().filter_map(|&(v, holds)| Some((self.b.var(Atom::Lane(v))?, holds))).collect();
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

    /// Whether the write of VGPR `r` by instruction `i` of block `b` ends a read of `r` across
    /// lanes ([`ANYWHERE`]) for every walk whose value of `r` such a read could see: then in a
    /// lane that ran such a walk the read sees what this write or a later one left, and in any
    /// other lane the walks did not change `r` on the host (no walk widens EXEC past its E's:
    /// [`walk_outside`], which [`lane_checks`] asks before it sets [`Self::seen`]).
    ///
    /// A walk may still write `r` by lane (`v_writelane`) in a lane outside EXEC at its E: the
    /// console's walk does, neither host translation does. `lower.rs` lowers `v_writelane_b32` to
    /// a select in each invocation that runs it (the lane given takes the scalar, the others keep
    /// their value), and no invocation outside EXEC at E runs the walk: so the walks emulated on
    /// the host (the reference) leave such a lane as it was at E, as the query does. Such a write
    /// keeps no read: where the write here ends the read in every lane of the walk, the queries
    /// read in every lane what the reference reads. The card says so (09/12,
    /// `quad_reads_on_the_card`'s `DppOutside`, afeea48b's case: a DPP read after X of a count the
    /// walk wrote by lane outside E's EXEC, written at X in every lane of the walk, was alike in
    /// both in every lane). There the console reads the walk's spill, in a lane that is no lane of
    /// the walk (a value the title leaves undefined). A read of `r` in its own lane, there, is no
    /// read across lanes and is not judged here (and is alike in both translations too). "EXEC
    /// at E" is the lanes the host runs there, in both translations: a pixel program's helper
    /// lanes count as live on the host (`structure.rs`), so one the console's exact mode leaves
    /// out runs E, the walk (or the query) and the write here alike, a lane of the walk as any.
    /// A lane of E's EXEC that has left the walk's EXEC when the walk writes it by lane (the
    /// console writes it, the host does not) is a lane of the walk: it needs the write here as
    /// any other does.
    ///
    /// For each site whose walk defines `r` (one at least) and from whose X a way leads to the
    /// block (the read the write ends is then read before it only where such a way passes):
    /// - the block is outside every walk, not before X in reverse postorder (in one pass of the
    ///   loops around both, no way leads from it back to X), and every loop holding it holds X;
    /// - every lane that may enter E (its reach, with the walk's atoms forgotten) enters the
    ///   block, whatever the value of each atom, and runs the write (its guard holds);
    /// - the write is of all of `r` in every lane its guard holds ([`full_write`]).
    ///
    /// When X is in a loop the block is not in, a lane may run the walk in several passes and the
    /// block once, after the last: the loop's atoms in E's reach then take their value in the
    /// pass that ran the walk, and in the block's the value of the last pass. That still holds:
    /// the block's reach carries the condition of the loop's exit edge, so "every lane that
    /// entered E enters the block, whatever the atoms" asks that the pass that ran the walk be
    /// the lane's last (else the implication fails for the atoms' values of a pass that goes
    /// round again, and the write ends nothing). Where it holds, the walk's last values are
    /// what the write overwrites.
    ///
    /// The second asks where a lane surely enters the block, and a block's reach says where a
    /// lane may: it is exact where it does not name a walk's atoms. The structuriser joins the
    /// forward edges, and a loop header's forgetting drops only what its back edge adds to
    /// what came from before the loop (a lane in a later pass was in the first), each atom
    /// then being the lane's value of its mask as it last wrote it. [`Self::set_walks`] forgot
    /// the walks' atoms outside them, and that is still exact: every lane that enters a walk's
    /// E leaves at its X ([`exec_kept`]), so what the ways through a walk say comes to E's
    /// reach, as long as no condition outside the walks names a walk's atom ([`lane_checks`]
    /// sets [`Self::seen`] only then). A write of part of `r`, or that adds into it, keeps the
    /// old value and ends nothing.
    ///
    /// Where the second does not hold (a lane's way to the block names conditions born after X:
    /// a scalar branch the structuriser takes per lane, a loop's exits), the console's EXEC may
    /// still say it: [`Self::exec_covers`], per site, in its place. And a site whose value of
    /// `r` an earlier write already ended in every lane that ran its walk, on every way from its
    /// X to the block, asks nothing of this write ([`Self::ended_before`]).
    fn covers(&mut self, b: usize, i: usize, r: Reg) -> bool {
        if let Some(&known) = self.covered.get(&(b, i, r)) {
            return known;
        }
        let p = self.p;
        let inst = &p.blocks[b].insts[i];
        let mut covers = matches!(r, Reg::V(_))
            && self.walk_of[b].is_none()
            && self.index[b] != usize::MAX
            && !old_reads(inst).contains(&r)
            && full_write(inst)
            && self.seen.iter().any(|s| s.2.contains(&r));
        for s in 0..self.seen.len() {
            if !covers {
                break;
            }
            if !self.seen[s].2.contains(&r) || !self.seen[s].3[b] {
                continue;
            }
            covers = self.covers_site(b, i, s) || self.ended_before(b, r, s);
        }
        self.covered.insert((b, i, r), covers);
        covers
    }

    /// [`Self::covers`] for one site `s` that a way leads to block `b` from: whether the write
    /// `i` there (a whole write of a register the walk defines, kept code) runs in every lane
    /// that may have run the walk, after it.
    fn covers_site(&mut self, b: usize, i: usize, s: usize) -> bool {
        let (e, x) = (self.seen[s].0, self.seen[s].1);
        if self.index[x] == usize::MAX
            || self.index[b] < self.index[x]
            || !self.within[b].iter().all(|h| self.within[x].contains(h))
        {
            return false;
        }
        let ran = self.reach[e];
        let ran = self.forget_walk(ran, s, &[]);
        let runs = match self.guards[b][i] {
            Some(g) => self.b.and(self.reach[b], g),
            None => self.reach[b],
        };
        !self.b.meet(&[(ran, true), (runs, false)]) || {
            // (one answer for every register the instruction writes)
            let key = (b, i, s, e);
            match self.exec_covered.get(&key) {
                Some(&known) => known,
                None => {
                    let known = self.exec_covers(b, i, s);
                    self.exec_covered.insert(key, known);
                    known
                }
            }
        }
    }

    /// Whether what site `s`'s walk leaves in `r` is gone from every lane before block `b`
    /// (which a way from its X leads to): a block `d` (not `b`) every way from X to `b` passes
    /// holds a write of `r` that [`Self::covers_site`] says runs, whole, in every lane that may
    /// have run the walk. A lane then has the walk's value again only by running it again, and
    /// from that X too every way to `b` passes `d`. So a write in `b` that does not run in every
    /// such lane (fb515ca9: site 3's X 0x6c10, which the lanes of site 0 in the THEN arm of the
    /// if/else at 0x5870 skip, after 0x2db8 overwrote V25 in all of them) is not asked to.
    fn ended_before(&mut self, b: usize, r: Reg, s: usize) -> bool {
        let p = self.p;
        let x = self.seen[s].1;
        let ends = |inst: &Inst| inst.write(r).is_some() && !old_reads(inst).contains(&r) && full_write(inst);
        for d in 0..p.blocks.len() {
            if d == b
                || !self.seen[s].3[d]
                || self.walk_of[d].is_some()
                || self.index[d] == usize::MAX
                || !p.blocks[d].insts.iter().any(ends)
            {
                continue;
            }
            // (from X, with `d` taken out, no way reaches `b`)
            let mut past = vec![false; p.blocks.len()];
            let mut work = if x == d { Vec::new() } else { vec![x] };
            let mut around = false;
            while let Some(q) = work.pop() {
                if q == b {
                    around = true;
                    break;
                }
                if !std::mem::replace(&mut past[q], true) {
                    work.extend(p.blocks[q].exit.successors().into_iter().filter(|&n| n != d));
                }
            }
            if around {
                continue;
            }
            for k in 0..p.blocks[d].insts.len() {
                if ends(&p.blocks[d].insts[k]) && self.covers_site(d, k, s) {
                    return true;
                }
            }
        }
        false
    }

    /// Whether every lane that may have run site `s`'s walk (from [`Self::seen`]) runs
    /// instruction `i` of block `b`, by the console's EXEC values alone: for each dword of EXEC
    /// (two in a wave64 program, each by itself) a mask value T such that
    /// 1. EXEC as the instruction reads it holds every lane of T ([`mask_holds`]);
    /// 2. every value of EXEC that enters the walk's E from outside the walk holds no lane T does
    ///    not ([`mask_within`]): a lane runs the walk only where EXEC at E holds it ([`walk_outside`]
    ///    proved that the walk widens it nowhere; what it writes by lane outside it, the host does
    ///    not: [`Self::covers`]);
    /// 3. T is one value for E and the block: no loop holding E or the block holds its making
    ///    (so a lane of an earlier pass's T cannot have run the walk and missed the write).
    ///
    /// Then in every pass every lane of EXEC at E is one of T and of EXEC at the write; with
    /// [`Self::covers`]' other conditions (no way back from the block to X in one pass, a whole
    /// write in every lane EXEC holds) no lane left with the walk's value of the register reaches
    /// a read past the write. Scalar branches, loop exits and the structuriser's per-lane view of
    /// them do not come into it: a branch that skips the block is an edge the read is carried over.
    /// The candidates for T are the values the chase up from the write's EXEC ([`mask_holds`])
    /// passes, of those that each value entering E may reach ([`mask_within`]): [`covering_mask`].
    fn exec_covers(&self, b: usize, i: usize, s: usize) -> bool {
        let p = self.p;
        let inst = &p.blocks[b].insts[i];
        let e = self.seen[s].0;
        let Some(walk_set) = self.walk_sets.get(s) else { return false };
        let walk: Vec<bool> =
            (0..p.blocks.len()).map(|q| self.index[q] != usize::MAX && walk_set.get(self.index[q]).copied().unwrap_or(false)).collect();
        let idom = self.idom.get_or_init(|| crate::ir::idoms(&p.blocks, &crate::ir::reverse_postorder(&p.blocks), &self.index));
        let at = self.made_at.get_or_init(|| made_at(p));
        let m = Masks { p, defs: &self.defs, at, loops: &self.loops, index: &self.index };
        (0..1 + usize::from(p.wave64)).all(|j| {
            let exec = Reg::S(EXEC + j as u8);
            inst.read(exec).is_some_and(|here| covering_mask(&m, &self.within, e, b, here, &value_into(p, idom, &walk, e, exec)).is_some())
        })
    }

//~ end
//~ ray tracing
    /// Why the lane conditions overflowed ([`too_large`]).
    fn too_large(&self) -> String {
        too_large(&self.b, self.walk_sets.len())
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
//~ ray tracing
        // (a sample whose level of detail the quad's other lanes give: their coordinates, in
        // lanes that run it or not; not with [`lod_host`])
        Fields::Image { .. } => across_lanes(inst) && !(lod_host() && !repair_on()),
//~ end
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
//~ ray tracing
                for r in ends[k].site.inputs().into_iter().chain([Reg::S(EXEC)]).chain(p.wave64.then_some(Reg::S(EXEC + 1))) {
//~ was
//                for r in ends[k].site.inputs().into_iter().chain([Reg::S(EXEC)]) {
//~ end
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
//~ ray tracing
            // (a write every lane that ran a walk defining the register runs ends a read across
            // lanes too)
            if reads.contains_key(&ANYWHERE) && lanes.covers(b, k, *r) {
                reads.remove(&ANYWHERE);
            }
//~ end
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
        let anywhere = other_lanes(inst, &lanes.own) && !reads_running(p.wave64, block, k);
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
/// first-lane read, or a lane read whose lane is the first of a mask ANDed with that EXEC (in
/// a wave64 program, `wave64`, also of a pair ANDed with the EXEC pair).
fn reads_running(wave64: bool, block: &Block, i: usize) -> bool {
    let inst = &block.insts[i];
    let Fields::Valu(v) = &inst.fields else { return false };
    if inst.name() == "v_readfirstlane_b32" {
        return true;
    }
    if inst.name() != "v_readlane_b32" {
        return false;
    }
    // (`n` dwords of the operand, each the value the one instruction writes)
    let made = |op: Option<&Operand>, by: &Inst, name: &str, n: usize| -> Option<usize> {
        let regs = op.map(regs_of)?;
        if regs.len() != n {
            return None;
        }
        let vs: Vec<Value> = regs.iter().map(|&r| by.read(r)).collect::<Option<_>>()?;
        block.insts[..i].iter().position(|x| x.name() == name && regs.iter().zip(&vs).all(|(&r, &v)| x.write(r) == Some(v)))
    };
    // (a wave64 program's: the first lane of the pair ANDed with the EXEC pair; in a wave32
    // program the high dword of the EXEC pair is no lane's)
    let (first, wide) = match made(v.src.get(1), inst, "s_ff1_i32_b32", 1) {
        Some(f) => (f, false),
        None if wave64 => match made(v.src.get(1), inst, "s_ff1_i32_b64", 1) {
            Some(f) => (f, true),
            None => return false,
        },
        None => return false,
    };
    let Fields::Sop { src, .. } = &block.insts[first].fields else { return false };
    let (and, n) = if wide { ("s_and_b64", 2) } else { ("s_and_b32", 1) };
    let Some(mask) = made(src.first(), &block.insts[first], and, n) else { return false };
    let Fields::Sop { src, .. } = &block.insts[mask].fields else { return false };
    let exec: &[Reg] = if wide { &[Reg::S(EXEC), Reg::S(EXEC + 1)] } else { &[Reg::S(EXEC)] };
    src.iter().any(|s| regs_of(s) == exec)
        && block.insts[mask..i].iter().all(|x| x.write(Reg::S(EXEC)).is_none() && !(wide && x.write(Reg::S(EXEC + 1)).is_some()))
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
//~ ray tracing
        if writes_exec(p, inst) || guards[e][k].is_some() {
//~ was
//        if inst.write(Reg::S(EXEC)).is_some() || guards[e][k].is_some() {
//~ end
            return true;
        }
        if !matches!(inst.fields, Fields::Sop { .. } | Fields::Sopp { .. } | Fields::Smem { .. }) {
            return false;
        }
    }
    true
}
//~ ray tracing

/// Whether `inst` writes EXEC: its dword, or in a wave64 program either dword of the pair (a
/// 32-bit write of the high dword alone, `s_mov_b32 exec_hi, ...`, writes EXEC too).
fn writes_exec(p: &Program, inst: &Inst) -> bool {
    inst.write(Reg::S(EXEC)).is_some() || p.wave64 && inst.write(Reg::S(EXEC + 1)).is_some()
}
//~ end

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
//~ ray tracing

/// The sites whose structure view is picked from the view heap ([`ViewAt::Heap`]): checked, and
/// what only takes the view's words to the walks and the root loads, which the substitution
/// drops (by offset). A query makes such a view's handle from the view load's own operands at E
/// ([`crate::emit`] `rayquery`), and the lowering then finds nothing that reads its words: no
/// value is made up for them. For each such site:
/// - the program's resources are tracked, and the load's base is the `ResourceHeap` parameter;
/// - the load is one instruction outside every walk, and its block dominates E;
/// - no listed load of its ring reads a corner (no instance array is bound for such a view).
///
/// Then over the code the substitution keeps ([`Kept`]): the values derived from the words of
/// the view loads and of the other loads from their places (the same address, in every lane
/// where any), and D, the kept instructions that write a derived value. Each instruction of D
/// is an ALU instruction (no memory access, no export) that does not write EXEC, and every
/// copy of it is in D; every kept instruction that reads a derived value or a value D writes
/// (as an operand, or as the old value it keeps of a part, [`reads_of`]) is in D, one of those
/// loads or a listed load (its address: the substitution replaces it);
/// and no query reads at its E a register that holds such a value there. D, and those loads
/// but the sites' own view loads, then do nothing the substituted program sees.
fn heap_views(
    entry: &Entry,
    native: &crate::NativeProgram,
    p: &Program,
    res: Option<&crate::resource::Resources>,
    lanes: &mut Lanes,
    walks: &[Vec<bool>],
    ranges: &[Option<Range>],
) -> Result<Vec<usize>, String> {
    let sites = entry.sites;
    let heap: Vec<usize> = (0..sites.len()).filter(|&k| sites[k].view_at != ViewAt::Table).collect();
    if heap.is_empty() {
        return Ok(Vec::new());
    }
    if !heap_on() {
        return Err(format!(
            "site {}: a structure view picked from the heap (off: LARP_RT_HEAP=0 turned it off)",
            heap[0]
        ));
    }
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (i, &b) in order.iter().enumerate() {
        index[b] = i;
    }
    let idom = crate::ir::idoms(&p.blocks, &order, &index);
    let dominates = |a: usize, mut b: usize| loop {
        if a == b {
            return true;
        }
        if index[b] == usize::MAX || idom[b] == b || idom[b] == usize::MAX {
            return false;
        }
        b = idom[b];
    };
    let inside = |b: usize| walks.iter().any(|w| w[b]);
    let name = |b: usize, i: usize| p.blocks[b].insts[i].name();
    let mut views: Vec<(usize, usize)> = Vec::new();
    let mut loads: HashSet<(usize, usize)> = HashSet::new();
    let mut seeds: HashSet<Value> = HashSet::new();
    for &k in &heap {
        let site = &sites[k];
        let at = |why: &str| format!("site {k} (E {:#x}): {why}", site.entry);
        let res = res.ok_or_else(|| at("a structure view picked from the heap in a program whose resources are not tracked"))?;
        let (b, i) = unique_inst(p, site.view).ok_or_else(|| at("no single instruction at the structure view load"))?;
        let load = &p.blocks[b].insts[i];
        if load.name() != "s_load_dwordx4" {
            return Err(at("the structure view load is not s_load_dwordx4"));
        }
        let a = res
            .scalar
            .iter()
            .find(|(s, _)| *s == (b, i))
            .map(|(_, a)| *a)
            .ok_or_else(|| at("a structure view at a place not tracked"))?;
        if native.layout.get(a.param).map(|r| r.root) != Some(crate::native::RootType::ResourceHeap) {
            return Err(at("a structure view at a place of a table the code computes"));
        }
        // (the heap's slots are 32 bytes: the slot holding a byte past a slot's start is not a
        // view the title put there; as the table's `view_address` asks)
        if a.offset % 32 != 0 {
            return Err(at("a structure view picked from the heap not at the start of a slot"));
        }
        let e = block_at(p, site.entry).ok_or_else(|| at("no block at E"))?;
        if inside(b) || !dominates(b, e) {
            return Err(at("the structure view picked from the heap is not loaded before E on every way to it"));
        }
        let ring = ring(sites, k).unwrap_or_else(|| vec![k]);
        let vertex = |l: &(usize, Field)| matches!(l.1, Field::Vertex(_));
        if ring.iter().any(|&m| {
            sites[m].loads.iter().any(vertex) || sites[m].body.as_ref().is_some_and(|body| body.loads.iter().any(vertex))
        }) {
            return Err(at("a corner of the hit's triangle read through a structure view picked from the heap"));
        }
        views.push((b, i));
        for &(s, x) in &res.scalar {
            if x == a && name(s.0, s.1) == "s_load_dwordx4" {
                loads.insert(s);
                seeds.extend(p.blocks[s.0].insts[s.1].writes.iter().map(|w| w.1));
            }
        }
    }
    let kept = Kept { p, sites, walks, ranges, order: order.clone() };
    let of = kept.derive(lanes, &seeds);
    let derived: HashSet<Value> = of.iter().filter(|(_, c)| **c != Bool::FALSE).map(|(v, _)| *v).collect();
    let listed: HashSet<usize> = listed_loads(sites).into_iter().map(|l| l.0).collect();
    let mut d: HashSet<(usize, usize)> = HashSet::new();
    for (b, i, inst) in kept.insts() {
        if !loads.contains(&(b, i)) && inst.writes.iter().any(|w| derived.contains(&w.1)) {
            d.insert((b, i));
        }
    }
    let mut taken = derived.clone();
    for &(b, i) in &d {
        let inst = &p.blocks[b].insts[i];
        let at = format!("{:#x} ({})", inst.machine.offset, inst.name());
        if data_sources(inst).is_none() || writes_exec(p, inst) || listed.contains(&inst.machine.offset) {
            return Err(format!("the structure view picked from the heap is read as data at {at}"));
        }
        taken.extend(inst.writes.iter().map(|w| w.1));
    }
    for (b, i, inst) in kept.insts() {
        if d.contains(&(b, i)) || loads.contains(&(b, i)) || listed.contains(&inst.machine.offset) {
            continue;
        }
        if reads_of(p, inst).into_iter().any(|r| inst.read(r).is_some_and(|v| taken.contains(&v))) {
            return Err(format!(
                "the structure view picked from the heap is read as data at {:#x} ({})",
                inst.machine.offset,
                inst.name()
            ));
        }
    }
    // (what the queries read at E)
    for (k, site) in sites.iter().enumerate() {
        let Some(e) = block_at(p, site.entry) else { continue };
        for r in site.inputs() {
            if value_into(p, &idom, &walks[k], e, r).iter().any(|v| taken.contains(v)) {
                return Err(format!(
                    "site {k} (E {:#x}): the query reads {r:?}, which holds what the structure view picked from the heap makes",
                    site.entry
                ));
            }
        }
    }
    let dead: HashSet<(usize, usize)> =
        d.into_iter().chain(loads.into_iter().filter(|&(b, i)| !views.contains(&(b, i)) && kept.inst(b, i))).collect();
    let offsets: HashSet<usize> = dead.iter().map(|&(b, i)| p.blocks[b].insts[i].machine.offset).collect();
    // (a block's copies share its offsets: each kept copy goes, or none)
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            if offsets.contains(&inst.machine.offset) && !dead.contains(&(b, i)) && index[b] != usize::MAX && kept.inst(b, i) {
                return Err(format!(
                    "the structure view picked from the heap is read at {:#x} ({}), and a copy of it is not",
                    inst.machine.offset,
                    inst.name()
                ));
            }
        }
    }
    let mut offsets: Vec<usize> = offsets.into_iter().collect();
    offsets.sort_unstable();
    Ok(offsets)
}

/// The values of `r` that enter block `b` from outside the blocks `w`: of its phi, those that
/// come from outside `w`, or the value at the end of the nearest dominator that writes it.
fn value_into(p: &Program, idom: &[usize], w: &[bool], b: usize, r: Reg) -> Vec<Value> {
    if let Some(ph) = p.blocks[b].phis.iter().find(|ph| ph.reg == r) {
        return ph.args.iter().zip(&p.blocks[b].preds).filter(|(_, q)| !w[**q]).map(|(a, _)| *a).collect();
    }
    let mut d = b;
    for _ in 0..p.blocks.len() {
        if idom[d] == d || idom[d] == usize::MAX {
            break;
        }
        d = idom[d];
        if let Some(v) = p.blocks[d].insts.iter().rev().find_map(|i| i.write(r)) {
            return vec![v];
        }
        if let Some(ph) = p.blocks[d].phis.iter().find(|ph| ph.reg == r) {
            return vec![ph.value];
        }
    }
    Vec::new()
}

/// A loop [`Kept::derive_passes`] follows pass by pass: one that counts to a literal
/// ([`super::counted::Counted::count`]) in at most [`UNROLLED`] passes, holds no other loop and
/// no walk, and is left only from the block of its back edge. Its blocks in reverse
/// postorder, and per block of the program whether it is one of them.
struct Unrolled {
    header: usize,
    blocks: Vec<usize>,
    inside: Vec<bool>,
    count: super::counted::Count,
}

/// The most passes a loop is followed pass by pass for ([`Unrolled`]).
const UNROLLED: u32 = 16;

/// What [`Kept::derive_passes`] says: the lanes each value derives in as the code outside the
/// loops it followed pass by pass sees it (`of`: a value of such a loop as its last pass leaves
/// it), and as their own code does (`inside`: as any pass leaves it); per block, whether it is
/// in such a loop.
///
/// `inside` ORs conditions of different passes over the same atoms of the loop's code: it says
/// only that some lane in some pass may hold the value (fit for [`Lanes::runs`], `reads`,
/// `meet`), never that every lane of a pass does (no [`Lanes::covers`], no implication).
struct Passed {
    of: HashMap<Value, Bool>,
    inside: HashMap<Value, Bool>,
    looped: Vec<bool>,
    /// The loops so followed: each header's offset and passes.
    loops: Vec<(usize, u32)>,
}

impl Passed {
    /// What each value derives in, as an instruction of block `b` reads it.
    fn at(&self, b: usize) -> &HashMap<Value, Bool> {
        if self.looped.get(b).copied().unwrap_or(false) { &self.inside } else { &self.of }
    }
}

/// Where each value is made: by an instruction (block, index), or by a join (block, phi).
struct Made {
    at: HashMap<Value, (usize, usize)>,
    joins: HashMap<Value, (usize, usize)>,
}

impl Made {
    fn of(p: &Program) -> Self {
        let (mut at, mut joins) = (HashMap::new(), HashMap::new());
        for (b, block) in p.blocks.iter().enumerate() {
            joins.extend(block.phis.iter().enumerate().map(|(k, ph)| (ph.value, (b, k))));
            for (i, inst) in block.insts.iter().enumerate() {
                at.extend(inst.writes.iter().map(|w| (w.1, (b, i))));
            }
        }
        Made { at, joins }
    }
}

impl Kept<'_> {
    /// The loops [`Self::derive_passes`] follows pass by pass ([`Unrolled`]).
    fn unrolled(&self, lanes: &Lanes, counted: &super::counted::Counted) -> Vec<Unrolled> {
        let p = self.p;
        let n = p.blocks.len();
        let mut headers: Vec<usize> = lanes.loops.keys().copied().collect();
        headers.sort_unstable();
        let mut out = Vec::new();
        for &h in &headers {
            let set = &lanes.loops[&h];
            let inside: Vec<bool> = (0..n).map(|b| lanes.index[b] != usize::MAX && set[lanes.index[b]]).collect();
            if headers.iter().any(|&g| g != h && inside[g]) || (0..n).any(|b| inside[b] && self.walks.iter().any(|w| w[b])) {
                continue;
            }
            let back = |q: usize| lanes.index[q] != usize::MAX && lanes.index[h] <= lanes.index[q];
            let Some(count) = counted.count(h, back) else { continue };
            if count.passes == 0 || count.passes > UNROLLED {
                continue;
            }
            let Some(&latch) = p.blocks[h].preds.iter().find(|&&q| back(q)) else { continue };
            let closed = (0..n).filter(|&b| inside[b]).all(|b| {
                matches!(p.blocks[b].exit, Exit::Jump(_) | Exit::Branch { .. })
                    && (b == latch || p.blocks[b].exit.successors().iter().all(|&s| inside[s]))
            });
            if !closed {
                continue;
            }
            let blocks = self.order.iter().copied().filter(|&b| inside[b]).collect();
            out.push(Unrolled { header: h, blocks, inside, count });
        }
        out
    }

    /// [`Self::derive_in`] from `seeds`, with each loop of [`Self::unrolled`] followed pass by
    /// pass ([`Self::follow`]).
    fn derive_passes(&self, lanes: &mut Lanes, seeds: HashMap<Value, Bool>) -> Passed {
        let mut step = |lanes: &mut Lanes, of: &[HashMap<Value, Bool>; 1], b: usize, i: usize, inst: &Inst, picked: Option<&[Reg]>| -> Vec<[Bool; 1]> {
            let new = match picked.map(<[Reg]>::to_vec).or_else(|| data_sources(inst)) {
                Some(data) => lanes.sources(&of[0], inst, b, &data),
                None => Bool::FALSE,
            };
            inst.writes.iter().map(|&(r, _)| [lanes.written(&of[0], inst, b, i, r, new)]).collect()
        };
        let [passed] = self.follow(lanes, [seeds], true, &mut step);
        passed
    }

    /// Derivations followed together over the kept code from `seeds`, each value with the lanes
    /// in which it derives, until nothing changes, as [`Self::derive_in`] follows one: through the
    /// phis of the kept code ([`Lanes::phi`]), what `step` says each kept instruction's writes
    /// carry (given the derivations as they are and, for a select whose mask the pass says, the
    /// data it takes), and the walks ([`Self::through`]).
    ///
    /// With `passes`, each loop of [`Self::unrolled`] pass by pass: its header's joins take what
    /// enters the loop in the first pass and what the pass before left in each other, and in
    /// each pass a select whose mask that pass makes the same in every lane it runs in takes only
    /// the operand it selects ([`Pass::selected`]). The code after such a loop sees what its last
    /// pass leaves (a lane leaves it only from the block of its back edge, whose branch on the
    /// count the whole wave takes after the passes the count says), its own code what any pass
    /// leaves ([`Passed`]). Without, every value as [`Self::derive_in`] has it.
    fn follow<const N: usize>(
        &self,
        lanes: &mut Lanes,
        seeds: [HashMap<Value, Bool>; N],
        passes: bool,
        step: &mut Step<'_, N>,
    ) -> [Passed; N] {
        let p = self.p;
        let counted = super::counted::Counted::new(p);
        let loops = if passes { self.unrolled(lanes, &counted) } else { Vec::new() };
        let made = if loops.is_empty() { Made { at: HashMap::new(), joins: HashMap::new() } } else { Made::of(p) };
        let heads: HashSet<usize> = lanes.loops.keys().copied().collect();
        let mut of_loop: Vec<Option<usize>> = vec![None; p.blocks.len()];
        for (l, u) in loops.iter().enumerate() {
            for &b in &u.blocks {
                of_loop[b] = Some(l);
            }
        }
        let mut of = seeds.clone();
        let mut inside: [HashMap<Value, Bool>; N] = std::array::from_fn(|_| HashMap::new());
        let mut changed = true;
        // (past an overflow the conditions are wrong and the loop need not end: the caller
        // fails on it)
        while changed && !lanes.b.overflowed() {
            changed = false;
            for &b in &self.order {
                match of_loop[b] {
                    Some(l) if loops[l].header == b => {
                        let pass = Pass { kept: self, counted: &counted, made: &made, heads: &heads, u: &loops[l], seeds: &seeds };
                        changed |= pass.unroll(lanes, &mut of, &mut inside, step);
                        continue;
                    }
                    Some(_) => continue,
                    None => {}
                }
                let block = &p.blocks[b];
                if self.phis(b) {
                    for ph in &block.phis {
                        for m in of.iter_mut() {
                            let c = lanes.phi(m, b, ph);
                            changed |= raise(lanes, m, ph.value, c);
                        }
                    }
                }
                for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| self.inst(b, *i)) {
                    let carried = step(lanes, &of, b, i, inst, None);
                    for (&(_, w), cs) in inst.writes.iter().zip(carried) {
                        for (m, c) in of.iter_mut().zip(cs) {
                            changed |= raise(lanes, m, w, c);
                        }
                    }
                }
            }
            for m in of.iter_mut() {
                for (v, c) in self.through(lanes, m) {
                    changed |= raise(lanes, m, v, c);
                }
            }
        }
        let looped: Vec<bool> = of_loop.iter().map(Option::is_some).collect();
        let followed: Vec<(usize, u32)> = loops.iter().map(|u| (p.blocks[u.header].offset, u.count.passes)).collect();
        // (`inside`: each value's lanes in any pass ORed with those after the last, not put in
        // their place)
        let mut out = Vec::with_capacity(N);
        for (of, inside) in of.into_iter().zip(inside) {
            let mut all = of.clone();
            for (v, c) in inside {
                raise(lanes, &mut all, v, c);
            }
            out.push(Passed { of, inside: all, looped: looped.clone(), loops: followed.clone() });
        }
        let mut out = out.into_iter();
        std::array::from_fn(|_| out.next().expect("one each"))
    }
}

/// What an instruction's writes carry of derivations followed together ([`Kept::follow`]):
/// given the derivations where it runs (block, index, instruction) and, for a select whose
/// mask the pass says, the data it takes, per value it writes (in the order of its writes) the
/// lanes in which it carries each.
type Step<'s, const N: usize> =
    dyn FnMut(&mut Lanes, &[HashMap<Value, Bool>; N], usize, usize, &Inst, Option<&[Reg]>) -> Vec<[Bool; N]> + 's;

/// One loop of [`Kept::follow`], with what it follows the loop by.
struct Pass<'a, 'k, const N: usize> {
    kept: &'a Kept<'k>,
    counted: &'a super::counted::Counted<'k>,
    made: &'a Made,
    heads: &'a HashSet<usize>,
    u: &'a Unrolled,
    seeds: &'a [HashMap<Value, Bool>; N],
}

impl<const N: usize> Pass<'_, '_, N> {
    /// One round over the loop from `of` (what enters it): its passes one after another, each
    /// value of the loop as each pass leaves it (a seed in every lane it was seeded in). `of`
    /// takes what the last pass leaves, `inside` what any pass does; whether either grew.
    fn unroll(
        &self,
        lanes: &mut Lanes,
        of: &mut [HashMap<Value, Bool>; N],
        inside: &mut [HashMap<Value, Bool>; N],
        step: &mut Step<'_, N>,
    ) -> bool {
        let p = self.kept.p;
        let (u, h) = (self.u, self.u.header);
        let mut view = of.clone();
        let mut any: [HashMap<Value, Bool>; N] = std::array::from_fn(|_| HashMap::new());
        let seeds = self.seeds;
        let set = |lanes: &mut Lanes, view: &mut [HashMap<Value, Bool>; N], any: &mut [HashMap<Value, Bool>; N], m: usize, v: Value, c: Bool| {
            let c = match seeds[m].get(&v) {
                Some(&s) => lanes.or(c, s),
                None => c,
            };
            let was = any[m].get(&v).copied().unwrap_or(Bool::FALSE);
            let now = lanes.or(was, c);
            any[m].insert(v, now);
            view[m].insert(v, c);
        };
        for n in 0..u.count.passes {
            // (the header's joins: from before the loop in the first pass, over the back edge
            // from the pass before in the others)
            let block = &p.blocks[h];
            let mut joined = Vec::new();
            for ph in &block.phis {
                for m in 0..N {
                    let mut c = Bool::FALSE;
                    for (a, arg) in ph.args.iter().enumerate() {
                        let (q, _) = lanes.incoming[h][a];
                        if u.inside[q] != (n > 0) {
                            continue;
                        }
                        if let Some(&x) = view[m].get(arg) {
                            let d = lanes.defs.get(arg).copied();
                            let x = lanes.carry_fwd(x, h, a, d);
                            c = lanes.or(c, x);
                        }
                    }
                    joined.push((m, ph.value, c));
                }
            }
            for (m, v, c) in joined {
                set(lanes, &mut view, &mut any, m, v, c);
            }
            for &b in &u.blocks {
                if b != h {
                    for ph in &p.blocks[b].phis {
                        for m in 0..N {
                            let c = lanes.phi(&view[m], b, ph);
                            set(lanes, &mut view, &mut any, m, ph.value, c);
                        }
                    }
                }
                for (i, inst) in p.blocks[b].insts.iter().enumerate() {
                    let picked = self.selected(inst, n);
                    let carried = step(lanes, &view, b, i, inst, picked.as_deref());
                    for (&(_, w), cs) in inst.writes.iter().zip(carried) {
                        for (m, c) in cs.into_iter().enumerate() {
                            set(lanes, &mut view, &mut any, m, w, c);
                        }
                    }
                }
            }
        }
        let mut changed = false;
        for m in 0..N {
            for (&v, &c) in &any[m] {
                let last = view[m].get(&v).copied().unwrap_or(Bool::FALSE);
                changed |= raise(lanes, &mut of[m], v, last);
                changed |= raise(lanes, &mut inside[m], v, c);
            }
        }
        changed
    }

    /// In pass `n`, the data `inst` takes, where it is a select (`v_cndmask_b32`, of a wave32
    /// program) whose mask the pass makes the same for every lane the select runs in: a mask
    /// an `s_cselect_b32` of the loop makes (through plain copies) of EXEC, -1 or 0 on an SCC
    /// whose value in that pass the count says ([`super::counted::Counted::scc_in_pass`]); where
    /// it picks EXEC, EXEC at the select holding no lane EXEC at the `s_cselect_b32` does not
    /// ([`exec_within`]). Then every lane the select runs in takes its second operand where the
    /// mask is EXEC or -1, its first where it is 0. `None`: any other instruction, or a mask not
    /// known so (the select then takes both, [`data_sources`]).
    fn selected(&self, inst: &Inst, n: u32) -> Option<Vec<Reg>> {
        let p = self.kept.p;
        let Fields::Valu(v) = &inst.fields else { return None };
        if p.wave64 || inst.name() != "v_cndmask_b32" || v.dpp.is_some() || v.sdwa.is_some() || v.src.len() != 3 {
            return None;
        }
        let [mask] = regs_of(&v.src[2])[..] else { return None };
        let mut at = *self.made.at.get(&inst.read(mask)?)?;
        for _ in 0..8 {
            let copy = &p.blocks[at.0].insts[at.1];
            match (&copy.fields, copy.name()) {
                (Fields::Sop { src, .. }, "s_mov_b32") => match src.as_slice() {
                    [Operand::Scalar { code, dwords: 1 }] if *code != EXEC => {
                        at = *self.made.at.get(&copy.read(Reg::S(*code))?)?;
                    }
                    _ => break,
                },
                _ => break,
            }
        }
        let sel = &p.blocks[at.0].insts[at.1];
        let Fields::Sop { src, .. } = &sel.fields else { return None };
        if sel.name() != "s_cselect_b32" || !self.u.inside[at.0] || src.len() != 2 {
            return None;
        }
        let on = self.counted.scc_in_pass(&self.u.count, sel.read(Reg::Scc)?, n)?;
        let all = match src[if on { 0 } else { 1 }] {
            Operand::Const(128) | Operand::Literal(0) => false,
            Operand::Const(193) | Operand::Literal(u32::MAX) => true,
            Operand::Scalar { code: EXEC, dwords: 1 } => {
                let (here, there) = (inst.read(Reg::S(EXEC))?, sel.read(Reg::S(EXEC))?);
                if !exec_within(p, self.made, self.heads, here, there, &mut 256) {
                    return None;
                }
                true
            }
            _ => return None,
        };
        Some(regs_of(&v.src[usize::from(all)]))
    }
}

/// Whether the lane mask value `v` (a dword of EXEC or of a mask, wave32) holds no lane value
/// `target` does not: it is `target`; a copy of one that holds none; an AND with one; an
/// AND-NOT of one; a select of two such or 0; 0; the old EXEC a save keeps, or the new EXEC of a
/// save that ANDs EXEC with one or with what is not in one; a compare's (a `v_cmpx` EXEC, a
/// `v_cmp` mask: no lane outside EXEC) where EXEC holds none; a join, not a loop's header (one
/// value per pass), of such ones only. Each value then is one of the same pass of a loop as `v`.
/// `budget`: the values looked at, at most.
fn exec_within(p: &Program, made: &Made, heads: &HashSet<usize>, v: Value, target: Value, budget: &mut u32) -> bool {
    if v == target {
        return true;
    }
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    // (each: `Some(None)` a zero, `Some(Some(x))` a value, `None` anything else)
    let (all, args): (bool, Vec<Option<Option<Value>>>) = if let Some(&(b, k)) = made.joins.get(&v) {
        let ph = &p.blocks[b].phis[k];
        if heads.contains(&b) || ph.args.is_empty() {
            return false;
        }
        (true, ph.args.iter().map(|&a| Some(Some(a))).collect())
    } else {
        let Some(&(b, i)) = made.at.get(&v) else { return false };
        let inst = &p.blocks[b].insts[i];
        if !inst.writes.iter().any(|w| w.1 == v && matches!(w.0, Reg::S(_))) {
            return false;
        }
        let name = inst.name();
        let old = inst.read(Reg::S(EXEC)).map(Some);
        let to_exec = inst.write(Reg::S(EXEC)) == Some(v);
        match &inst.fields {
            Fields::Sop { src, .. } => {
                let arg = |k: usize| match src.get(k) {
                    Some(Operand::Const(128) | Operand::Literal(0)) => Some(None),
                    Some(&Operand::Scalar { code, dwords: 1 }) => inst.read(Reg::S(code)).map(Some),
                    _ => None,
                };
                match name {
                    "s_mov_b32" => (false, vec![arg(0)]),
                    "s_and_b32" => (false, vec![arg(0), arg(1)]),
                    "s_andn2_b32" => (false, vec![arg(0)]),
                    "s_cselect_b32" => (true, vec![arg(0), arg(1)]),
                    "s_and_saveexec_b32" if to_exec => (false, vec![old, arg(0)]),
                    "s_andn1_saveexec_b32" if to_exec => (false, vec![old]),
                    "s_andn2_saveexec_b32" if to_exec => (false, vec![arg(0)]),
                    _ if name.ends_with("saveexec_b32") && !to_exec => (false, vec![old]),
                    _ => return false,
                }
            }
            Fields::Valu(_) if name.starts_with("v_cmp") => (false, vec![old]),
            _ => return false,
        }
    };
    let mut ok = |a: Option<Option<Value>>| match a {
        Some(None) => true,
        Some(Some(x)) => exec_within(p, made, heads, x, target, budget),
        None => false,
    };
    if all { args.into_iter().all(&mut ok) } else { args.into_iter().any(&mut ok) }
}

/// The mask value T of [`Lanes::exec_covers`] for one dword of EXEC, if there is one: `here`
/// that dword as the write in block `b` reads it, `into` its values entering the walk's E
/// (block `e`) from outside the walk, `within` the headers of the loops holding each block.
/// T is one of the values the chase up from `here` passes ([`mask_reach`]) that each value
/// of `into` may reach down its operands (only those can hold it within T), such that
/// 3. no loop holding E or `b` holds its making (one value for both, in every pass);
/// 1. `here` holds every lane of it ([`mask_holds`]);
/// 2. every value of `into` holds no lane it does not ([`mask_within`]).
fn covering_mask(m: &Masks, within: &[Vec<usize>], e: usize, b: usize, here: Value, into: &[Value]) -> Option<Value> {
    let (first, rest) = into.split_first()?;
    let mut reach: HashSet<Value> = mask_reach(m, *first, false).into_iter().collect();
    for &v in rest {
        let r: HashSet<Value> = mask_reach(m, v, false).into_iter().collect();
        reach.retain(|x| r.contains(x));
    }
    let outer = |d: usize| within[d].iter().any(|h| within[e].contains(h) || within[b].contains(h));
    mask_reach(m, here, true).into_iter().filter(|t| reach.contains(t)).find(|&t| {
        !m.defs.get(&t).is_some_and(|&d| outer(d))
            && mask_holds(m, here, t, &mut Vec::new(), &mut 256)
            && into.iter().all(|&v| mask_within(m, v, t, &mut Vec::new(), &mut 256))
    })
}

/// The place in its block of the instruction making each value an instruction makes.
fn made_at(p: &Program) -> HashMap<Value, usize> {
    p.blocks
        .iter()
        .flat_map(|block| block.insts.iter().enumerate().flat_map(|(i, inst)| inst.writes.iter().map(move |w| (w.1, i))))
        .collect()
}

/// What [`mask_holds`] and [`mask_within`] chase lane masks by: the program, the block making
/// each value, the place in it of the instruction making it ([`made_at`]), the loops (each
/// header's blocks by reverse-postorder index) and each block's reverse-postorder index
/// (`usize::MAX`: not reached), as [`Lanes`] has them.
struct Masks<'m> {
    p: &'m Program,
    defs: &'m HashMap<Value, usize>,
    at: &'m HashMap<Value, usize>,
    loops: &'m HashMap<usize, Vec<bool>>,
    index: &'m [usize],
}

/// A dword operand of a mask instruction: 0, all lanes, a value, or anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaskOperand {
    Zero,
    Ones,
    Of(Value),
    Other,
}

/// How a mask value (one dword of an SGPR, EXEC's or another's) is made.
enum MaskMade {
    /// A join: its block and arguments.
    Join(usize, Vec<Value>),
    /// A write by a scalar instruction (`op` its name without `_b32` or `_b64`) or a compare
    /// (`op` "v_cmp"): the same dword of each source, the same dword of EXEC as the instruction
    /// reads it (`old`), and whether this is the EXEC a save or write of EXEC sets (not its
    /// destination).
    Op { op: &'static str, src: Vec<MaskOperand>, old: Option<Value>, exec: bool },
}

/// How mask value `v` is made, where it is an SGPR dword's: [`MaskMade`].
fn mask_made_of(m: &Masks, v: Value) -> Option<MaskMade> {
    let p = m.p;
    let &blk = m.defs.get(&v)?;
    let block = p.blocks.get(blk)?;
    if let Some(ph) = block.phis.iter().find(|ph| ph.value == v) {
        return matches!(ph.reg, Reg::S(_)).then(|| MaskMade::Join(blk, ph.args.clone()));
    }
    let inst = block.insts.get(*m.at.get(&v)?)?;
    let &(r, _) = inst.writes.iter().find(|w| w.1 == v)?;
    let Reg::S(code) = r else { return None };
    let words = 1 + usize::from(p.wave64);
    let exec_dword = (EXEC..EXEC + words as u8).contains(&code).then(|| usize::from(code - EXEC));
    let name = inst.name();
    let old = |pos: usize| (pos < words).then(|| inst.read(Reg::S(EXEC + pos as u8))).flatten();
    match &inst.fields {
        Fields::Sop { dst, src, .. } => {
            let b64 = name.ends_with("_b64");
            let op = name.trim_end_matches("_b64").trim_end_matches("_b32");
            let to = dst.as_ref().map(regs_of).unwrap_or_default();
            let (pos, exec) = match to.iter().position(|&d| d == r) {
                Some(pos) => (pos, false),
                None => match exec_dword {
                    Some(j) if op.ends_with("_saveexec") || op.ends_with("_wrexec") => (j, true),
                    _ => return None,
                },
            };
            let operand = |o: &Operand| match *o {
                Operand::Const(128) | Operand::Literal(0) => MaskOperand::Zero,
                // (-1 inline is -1 in both dwords of a 64-bit operand; a literal only in a 32-bit one)
                Operand::Const(193) => MaskOperand::Ones,
                Operand::Literal(u32::MAX) if !b64 => MaskOperand::Ones,
                Operand::Scalar { .. } => regs_of(o).get(pos).and_then(|&s| inst.read(s)).map_or(MaskOperand::Other, MaskOperand::Of),
                _ => MaskOperand::Other,
            };
            Some(MaskMade::Op { op, src: src.iter().map(operand).collect(), old: old(pos), exec })
        }
        Fields::Valu(_) if name.starts_with("v_cmp") => {
            // (the mask's dword: EXEC's, or of another pair the place among its registers)
            let pos = match exec_dword {
                Some(j) => j,
                None => {
                    let mut other: Vec<u8> = inst
                        .writes
                        .iter()
                        .filter_map(|w| match w.0 {
                            Reg::S(s) if !(EXEC..EXEC + words as u8).contains(&s) => Some(s),
                            _ => None,
                        })
                        .collect();
                    other.sort_unstable();
                    other.dedup();
                    other.iter().position(|&o| o == code)?
                }
            };
            Some(MaskMade::Op { op: "v_cmp", src: Vec::new(), old: old(pos), exec: false })
        }
        _ => None,
    }
}

/// [`mask_holds`] or [`mask_within`] (`holds`) of a join `v` of block `blk` and `args`: of
/// every argument. A loop header's join only where `t` is made outside the loop (one value in
/// all its passes), and then taken to hold where the chase comes back to it (`open`): by
/// induction over the passes, the first pass's from before the loop, each other's from what
/// the pass before left.
#[allow(clippy::too_many_arguments)]
fn mask_join(m: &Masks, blk: usize, v: Value, args: &[Value], t: Value, holds: bool, open: &mut Vec<Value>, budget: &mut u32) -> bool {
    if args.is_empty() {
        return false;
    }
    let chase = |a: Value, open: &mut Vec<Value>, budget: &mut u32| {
        if holds { mask_holds(m, a, t, open, budget) } else { mask_within(m, a, t, open, budget) }
    };
    match m.loops.get(&blk) {
        Some(set) => {
            if open.contains(&v) {
                return true;
            }
            let inside = |d: usize| m.index.get(d).is_some_and(|&k| k != usize::MAX && set.get(k).copied().unwrap_or(false));
            if m.defs.get(&t).is_some_and(|&d| inside(d)) {
                return false;
            }
            open.push(v);
            let ok = args.iter().all(|&a| chase(a, open, budget));
            open.pop();
            ok
        }
        None => args.iter().all(|&a| chase(a, open, budget)),
    }
}

/// Whether mask value `v` holds every lane `t` holds (`v` ⊇ `t`, bit by bit, of one dword
/// each): it is `t`; a copy of one that does (`s_mov` to EXEC or to an SGPR, of the same
/// dword); the old EXEC a save of EXEC keeps (the same value); an OR with one, the EXEC of
/// `s_or_saveexec` of one (the old or the source); a whole-quad mask of one (`s_wqm`: quads lie
/// within a dword); a select of two; -1; a join of such ones only ([`mask_join`]). `open`: the
/// loop headers' joins taken to hold; `budget`: the values looked at, at most.
fn mask_holds(m: &Masks, v: Value, t: Value, open: &mut Vec<Value>, budget: &mut u32) -> bool {
    if v == t {
        return true;
    }
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    let Some(made) = mask_made_of(m, v) else { return false };
    let (op, src, old, exec) = match made {
        MaskMade::Join(blk, args) => return mask_join(m, blk, v, &args, t, true, open, budget),
        MaskMade::Op { op, src, old, exec } => (op, src, old, exec),
    };
    let of = |o: Option<&MaskOperand>, open: &mut Vec<Value>, budget: &mut u32| match o {
        Some(MaskOperand::Ones) => true,
        Some(&MaskOperand::Of(x)) => mask_holds(m, x, t, open, budget),
        _ => false,
    };
    let old_holds = |open: &mut Vec<Value>, budget: &mut u32| old.is_some_and(|o| mask_holds(m, o, t, open, budget));
    match op {
        _ if !exec && op.ends_with("_saveexec") => old_holds(open, budget),
        "s_mov" | "s_wqm" if !exec => of(src.first(), open, budget),
        "s_or" if !exec => of(src.first(), open, budget) || of(src.get(1), open, budget),
        "s_cselect" if !exec => of(src.first(), open, budget) && of(src.get(1), open, budget),
        "s_or_saveexec" if exec => old_holds(open, budget) || of(src.first(), open, budget),
        _ => false,
    }
}

/// Whether mask value `v` holds no lane `t` does not (`v` ⊆ `t`, bit by bit, of one dword
/// each), as [`exec_within`] has it for any dword and with what [`walk_outside`] trusts: it is
/// `t`; a copy of one; an AND with one; an AND-NOT of one; an OR, XOR or select of two such or
/// 0; the old EXEC a save keeps; the EXEC of a save that ANDs (or ORs, XORs) it as these do, or
/// of `s_andn1_wrexec` (the old) and `s_andn2_wrexec` (the source); a compare's lanes (a
/// `v_cmpx` EXEC, a `v_cmp` mask: none outside EXEC) where EXEC holds none; 0; a join of such
/// ones only ([`mask_join`]).
fn mask_within(m: &Masks, v: Value, t: Value, open: &mut Vec<Value>, budget: &mut u32) -> bool {
    if v == t {
        return true;
    }
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    let Some(made) = mask_made_of(m, v) else { return false };
    let (op, src, old, exec) = match made {
        MaskMade::Join(blk, args) => return mask_join(m, blk, v, &args, t, false, open, budget),
        MaskMade::Op { op, src, old, exec } => (op, src, old, exec),
    };
    let of = |o: Option<&MaskOperand>, open: &mut Vec<Value>, budget: &mut u32| match o {
        Some(MaskOperand::Zero) => true,
        Some(&MaskOperand::Of(x)) => mask_within(m, x, t, open, budget),
        _ => false,
    };
    let old_within = |open: &mut Vec<Value>, budget: &mut u32| old.is_some_and(|o| mask_within(m, o, t, open, budget));
    match op {
        "v_cmp" => old_within(open, budget),
        "s_andn1_wrexec" => old_within(open, budget),
        "s_andn2_wrexec" => of(src.first(), open, budget),
        _ if !exec && op.ends_with("_saveexec") => old_within(open, budget),
        "s_mov" if !exec => of(src.first(), open, budget),
        "s_and" if !exec => of(src.first(), open, budget) || of(src.get(1), open, budget),
        "s_andn2" if !exec => of(src.first(), open, budget),
        "s_or" | "s_xor" | "s_cselect" if !exec => of(src.first(), open, budget) && of(src.get(1), open, budget),
        "s_and_saveexec" if exec => old_within(open, budget) || of(src.first(), open, budget),
        "s_andn1_saveexec" if exec => old_within(open, budget),
        "s_andn2_saveexec" if exec => of(src.first(), open, budget),
        "s_or_saveexec" | "s_xor_saveexec" if exec => old_within(open, budget) && of(src.first(), open, budget),
        _ => false,
    }
}

/// The values the chase of [`mask_holds`] (`holds`) or of [`mask_within`] from `v` may pass,
/// `v` first, each once, nearest first; at most 256.
fn mask_reach(m: &Masks, v: Value, holds: bool) -> Vec<Value> {
    let mut out = vec![v];
    let mut k = 0;
    while k < out.len() && out.len() < 256 {
        let next: Vec<Value> = match mask_made_of(m, out[k]) {
            Some(MaskMade::Join(_, args)) => args,
            Some(MaskMade::Op { op, src, old, exec }) => {
                let src: Vec<Value> = src
                    .iter()
                    .filter_map(|o| match *o {
                        MaskOperand::Of(x) => Some(x),
                        _ => None,
                    })
                    .collect();
                let first: Vec<Value> = src.iter().copied().take(1).collect();
                let old: Vec<Value> = old.into_iter().collect();
                match (holds, op) {
                    (_, _) if !exec && op.ends_with("_saveexec") => old,
                    (true, "s_mov" | "s_wqm" | "s_or" | "s_cselect") if !exec => src,
                    (true, "s_or_saveexec") if exec => [old, first].concat(),
                    (true, _) => Vec::new(),
                    (false, "v_cmp" | "s_andn1_wrexec" | "s_andn1_saveexec") => old,
                    (false, "s_andn2_wrexec" | "s_andn2_saveexec") => first,
                    (false, "s_mov" | "s_and" | "s_andn2" | "s_or" | "s_xor" | "s_cselect") if !exec => src,
                    (false, "s_and_saveexec" | "s_or_saveexec" | "s_xor_saveexec") if exec => [old, first].concat(),
                    (false, _) => Vec::new(),
                }
            }
            None => Vec::new(),
        };
        for x in next {
            if !out.contains(&x) {
                out.push(x);
            }
        }
        k += 1;
    }
    out.truncate(256);
    out
}

/// Whether what site `k`'s walk leaves in register `r`, which a lane may read after X
/// ([`lane_checks`] asks only where it would refuse `r` as live out), is never seen. The query
/// leaves `r` as it was at E (or, a candidate register, as its last candidate or the body left
/// it): where nothing sees what the walk leaves, nothing sees that. Followed forward from the
/// value of `r` entering X (the walk is left only to X; what the walk leaves in a register its
/// body reads, the body sees only as a candidate's, which the query gives, or check 4 refuses it)
/// through the kept code ([`Kept::derive_passes`]):
/// - a kept instruction some lane runs with one of its operands so derived is a plain move
///   (`v_mov_b32` of its lane's own register, `s_mov_b32`) or a select (`v_cndmask_b32`) that
///   reads it as a value to choose, not as its mask; neither writes EXEC (what each writes is
///   followed further);
/// - no instruction that reads other lanes' registers reads a register some value of which so
///   derives in any lane (a lane that did not run a write holds what it held before, which
///   another lane's read sees); but a first-lane read where EXEC holds a lane ([`exec_holds`]:
///   past an `s_cbranch_execz`), which reads a lane that runs it, is as the first point (where
///   EXEC is empty `v_readfirstlane_b32` reads lane 0, which may not have run a write);
/// - no query reads such a value at its E (its inputs), and none at J (the decision register);
/// - no query whose E a lane may reach outside EXEC ([`entry_guarded`]) is entered with such a
///   value in an output it does not read at E (the query keeps it in that lane, and
///   [`Kept::through`] does not follow it into what the walk leaves there).
fn stale_unobserved(
    entry: &Entry,
    p: &Program,
    lanes: &mut Lanes,
    walks: &[Vec<bool>],
    ranges: &[Option<Range>],
    k: usize,
    r: Reg,
) -> bool {
    let seen = stale_seen(entry, p, lanes, walks, ranges, k, r);
    #[cfg(test)]
    if tests::shown()
        && let Some(why) = &seen
    {
        println!("site {k}: what the walk leaves in {r:?} may be seen: {why}");
    }
    seen.is_none()
}

/// [`stale_unobserved`]: where what the walk leaves may be seen, where.
fn stale_seen(
    entry: &Entry,
    p: &Program,
    lanes: &mut Lanes,
    walks: &[Vec<bool>],
    ranges: &[Option<Range>],
    k: usize,
    r: Reg,
) -> Option<String> {
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (i, &b) in order.iter().enumerate() {
        index[b] = i;
    }
    let idom = crate::ir::idoms(&p.blocks, &order, &index);
    let Some(x) = block_at(p, entry.sites[k].exit) else { return Some("no block at X".into()) };
    // (the value entering X: X's join of it, or the one the nearest block above X leaves)
    let into = match p.blocks[x].phis.iter().find(|ph| ph.reg == r) {
        Some(ph) => vec![ph.value],
        None => value_into(p, &idom, &vec![false; p.blocks.len()], x, r),
    };
    if into.is_empty() {
        return Some("no value entering X".into());
    }
    let seeds: HashMap<Value, Bool> = into.into_iter().map(|v| (v, Bool::TRUE)).collect();
    let kept = Kept { p, sites: entry.sites, walks, ranges, order };
    let passed = kept.derive_passes(lanes, seeds);
    if lanes.b.overflowed() {
        return Some(TOO_LARGE.into());
    }
    #[cfg(test)]
    if tests::shown() {
        println!("site {k}, {r:?}: loops followed pass by pass (header, passes): {:x?}", passed.loops);
    }
    let derived = |v: &Value| passed.inside.get(v).is_some_and(|&c| c != Bool::FALSE);
    let mut regs: HashSet<Reg> = HashSet::new();
    for block in &p.blocks {
        regs.extend(block.phis.iter().filter(|ph| derived(&ph.value)).map(|ph| ph.reg));
        regs.extend(block.insts.iter().flat_map(|i| i.writes.iter()).filter(|w| derived(&w.1)).map(|w| w.0));
    }
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    for (b, i) in insts {
        let inst = &p.blocks[b].insts[i];
        let operands = reads_of(p, inst);
        // (a first-lane read where EXEC holds a lane sees what that lane, which runs it, has: as
        // any read; not [`reads_running`] alone, which takes EXEC to hold one)
        let first = inst.name() == "v_readfirstlane_b32" && exec_holds(p, b, i);
        if other_lanes(inst, &lanes.own) && !first {
            if operands.iter().any(|o| regs.contains(o)) {
                return Some(format!("read across lanes at {:#x} ({})", inst.machine.offset, inst.name()));
            }
            continue;
        }
        for (o, c) in lanes.used(passed.at(b), inst, b, &operands) {
            if lanes.runs(b, i, c) && !passes_along(p, inst, o) {
                return Some(format!("{o:?} read at {:#x} ({})", inst.machine.offset, inst.name()));
            }
        }
    }
    for (m, site) in entry.sites.iter().enumerate() {
        let Some(e) = block_at(p, site.entry) else { return Some(format!("site {m}: no block at E")) };
        let read = |v: &Value| passed.of.get(v).is_some_and(|&c| c != Bool::FALSE);
        if site.inputs().into_iter().any(|i| value_into(p, &idom, &walks[m], e, i).iter().any(read)) {
            return Some(format!("an input of the query of site {m}"));
        }
        if site.body.as_ref().is_some_and(|body| regs.contains(&Reg::V(body.decision))) {
            return Some(format!("the decision register of site {m}"));
        }
        // (a lane outside EXEC at E keeps an output's old value, which [`Kept::through`] does not
        // follow where the query does not read it at E)
        if entry_guarded(p, &lanes.guards, e)
            && let Some(o) = site
                .outputs
                .iter()
                .filter(|o| !o.1.reads_entry())
                .map(|o| Reg::V(o.0))
                .find(|&o| value_into(p, &idom, &walks[m], e, o).iter().any(read))
        {
            return Some(format!("output {o:?} of site {m}, which its query keeps in a lane outside EXEC at E"));
        }
    }
    None
}

/// Whether EXEC holds a lane at the instruction at `i` of block `b`: nothing before it in its
/// block writes EXEC, and the block is entered only from an `s_cbranch_execz` not taken (or an
/// `s_cbranch_execnz` taken), up a chain of blocks of one predecessor each that write no EXEC.
fn exec_holds(p: &Program, b: usize, i: usize) -> bool {
    if p.blocks[b].insts[..i].iter().any(|x| writes_exec(p, x)) {
        return false;
    }
    let mut at = b;
    for _ in 0..p.blocks.len() {
        let [q] = p.blocks[at].preds[..] else { return false };
        let from = &p.blocks[q];
        if let Exit::Branch { taken, not_taken } = from.exit
            && taken != not_taken
        {
            match from.insts.last().map(Inst::name) {
                Some("s_cbranch_execz") => return not_taken == at,
                Some("s_cbranch_execnz") => return taken == at,
                _ => {}
            }
        }
        if from.insts.iter().any(|x| writes_exec(p, x)) {
            return false;
        }
        at = q;
    }
    false
}

/// Whether `inst` reading register `r` only takes its value on into what it writes: a plain
/// move of it (`v_mov_b32`, `s_mov_b32`), or a select (`v_cndmask_b32`) that reads it as a
/// value to choose and not as its mask; one that does not write EXEC.
fn passes_along(p: &Program, inst: &Inst, r: Reg) -> bool {
    if writes_exec(p, inst) {
        return false;
    }
    let has = |op: Option<&Operand>| op.is_some_and(|o| regs_of(o).contains(&r));
    match &inst.fields {
        Fields::Valu(v) => match inst.name() {
            "v_mov_b32" => has(v.src.first()),
            "v_cndmask_b32" => v.src.len() == 3 && (has(v.src.first()) || has(v.src.get(1))) && !has(v.src.get(2)),
            _ => false,
        },
        Fields::Sop { src, .. } => inst.name() == "s_mov_b32" && has(src.first()),
        _ => false,
    }
}
//~ end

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
//~ ray tracing
    let tainted = kept.derive(lanes, &seeds);
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    // (`of` as the code outside the loops `looped` marks reads it, `inside` as theirs does)
    let unlisted = |lanes: &mut Lanes, of: &HashMap<Value, Bool>, inside: &HashMap<Value, Bool>, looped: &[bool]| {
        for &(b, i) in &insts {
            let inst = &p.blocks[b].insts[i];
            if !kept.reads(lanes, if looped.get(b) == Some(&true) { inside } else { of }, b, i) {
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
        Ok(())
    };
    // (where that refuses, again with the loops that count to a literal followed pass by pass:
    // [`Kept::derive_passes`])
    if unlisted(lanes, &tainted, &tainted, &[]).is_err() {
        let passed = kept.derive_passes(lanes, seeds.iter().map(|&v| (v, Bool::TRUE)).collect());
        if lanes.b.overflowed() {
            return Err(TOO_LARGE.into());
        }
        unlisted(lanes, &passed.of, &passed.inside, &passed.looped)?;
    }
//~ was
//    let tainted = kept.derive(lanes, &seeds);
//    if lanes.b.overflowed() {
//        return Err(TOO_LARGE.into());
//    }
//    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
//    for (b, i) in insts {
//        let inst = &p.blocks[b].insts[i];
//        if !kept.reads(lanes, &tainted, b, i) {
//            continue;
//        }
//        let memory = matches!(
//            inst.fields,
//            Fields::Smem { .. } | Fields::Flat { .. } | Fields::Buffer { .. } | Fields::Image { .. } | Fields::Ds { .. }
//        );
//        if memory && !at.contains_key(&inst.machine.offset) {
//            return Err(format!(
//                "an unlisted access at {:#x} ({}) through an address from a structure view or a node pointer",
//                inst.machine.offset,
//                inst.name()
//            ));
//        }
//        if matches!(inst.fields, Fields::Exp { .. }) {
//            return Err(format!("an export at {:#x} of a structure address", inst.machine.offset));
//        }
//    }
//~ end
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
//~ ray tracing
fn pointer_uses(
    p: &Program,
    kept: &Kept,
    lanes: &mut Lanes,
    at: &HashMap<usize, (usize, Listed, usize, usize)>,
    committed: &[HashSet<Value>],
    candidate: &[HashSet<Value>],
    bases: &HashSet<Value>,
    words: &HashSet<Value>,
) -> Result<(), String> {
    let first = pointer_uses_by(p, kept, lanes, at, committed, candidate, bases, words, false);
    match first {
        // (where that refuses, again with the loops that count to a literal followed pass by
        // pass: [`Kept::follow`])
        Err(_) if !lanes.b.overflowed() => pointer_uses_by(p, kept, lanes, at, committed, candidate, bases, words, true),
        _ => first,
    }
}

/// [`pointer_uses`], with the loops that count to a literal followed pass by pass where
/// `passes` says so ([`Kept::follow`]).
#[allow(clippy::too_many_arguments)]
fn pointer_uses_by(
    p: &Program,
    kept: &Kept,
    lanes: &mut Lanes,
    at: &HashMap<usize, (usize, Listed, usize, usize)>,
    committed: &[HashSet<Value>],
    candidate: &[HashSet<Value>],
    bases: &HashSet<Value>,
    words: &HashSet<Value>,
    passes: bool,
) -> Result<(), String> {
    // Values made from a pointer; those that are not the pointer itself (a copy, or a join
    // with values not made from one); compare results that only choose. Each with its lanes.
    let made: HashMap<Value, Bool> =
        committed.iter().chain(candidate).flatten().chain(bases).map(|&v| (v, Bool::TRUE)).collect();
    let inexact: HashMap<Value, Bool> = bases.iter().chain(words).map(|&v| (v, Bool::TRUE)).collect();
    let chooser: HashMap<Value, Bool> = HashMap::new();
    let compare = |inst: &Inst| inst.name().starts_with("v_cmp") || inst.name().starts_with("s_cmp") || inst.name().starts_with("s_bitcmp");
    let select_condition = |inst: &Inst, r: Reg| {
        inst.name() == "v_cndmask_b32" && data_sources(inst).is_some_and(|d| !d.contains(&r))
    };
    // (for the tests of a triangle pointer's kind, [`kind_test`])
    let (hits, def) = (hit_pointers(kept, &lanes.guards), kept_defs(kept));
    let union = |lanes: &mut Lanes, all: &[(Reg, Bool)]| all.iter().fold(Bool::FALSE, |u, &(_, c)| lanes.or(u, c));
    let mut step = |lanes: &mut Lanes,
                    maps: &[HashMap<Value, Bool>; 3],
                    b: usize,
                    i: usize,
                    inst: &Inst,
                    picked: Option<&[Reg]>|
     -> Vec<[Bool; 3]> {
        let [made, inexact, chooser] = maps;
        let operands = reads_of(p, inst);
        let mut read = lanes.used(made, inst, b, &operands);
        // (a select whose mask the pass says does not read the operand it does not select)
        if let Some(picked) = picked {
            let unpicked: Vec<Reg> = data_sources(inst).unwrap_or_default().into_iter().filter(|r| !picked.contains(r)).collect();
            read.retain(|(r, _)| !unpicked.contains(r));
        }
        let conditions: Vec<(Reg, Bool)> =
            lanes.used(chooser, inst, b, &operands).into_iter().filter(|&(r, _)| select_condition(inst, r)).collect();
        let chosen = union(lanes, &conditions);
        let (mut new_made, mut new_inexact, mut new_chooser) = (Bool::FALSE, Bool::FALSE, Bool::FALSE);
        if !read.is_empty()
            && compare(inst)
            && !read.iter().all(|&(r, _)| status_test(inst, r))
            && kind_test(p, inst, &def, &hits).is_none()
        {
            // (a compare's lane bit, where it runs)
            let c = union(lanes, &read);
            new_chooser = match lanes.guards[b][i] {
                Some(g) => lanes.and(g, c),
                None => c,
            };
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
                let from = lanes.used(inexact, inst, b, &operands);
                union(lanes, &from)
            } else {
                all
            };
            new_inexact = lanes.or(not_itself, chosen);
        }
        // (a guarded write keeps the old value in the other lanes, made or not)
        inst.writes
            .iter()
            .map(|&(r, _)| {
                [lanes.written(made, inst, b, i, r, new_made), lanes.written(inexact, inst, b, i, r, new_inexact), new_chooser]
            })
            .collect()
    };
    let [made, inexact, chooser] = kept.follow(lanes, [made, inexact, chooser], passes, &mut step);
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    for (b, i) in insts {
        let inst = &p.blocks[b].insts[i];
        let operands = reads_of(p, inst);
        let o = inst.machine.offset;
        for (r, c) in lanes.used(chooser.at(b), inst, b, &operands) {
            if !select_condition(inst, r) && lanes.runs(b, i, c) {
                return Err(format!(
                    "a compare of a node pointer's value chooses other than between values: {r:?} at {o:#x} ({})",
                    inst.name()
                ));
            }
        }
        for (r, c) in lanes.used(made.at(b), inst, b, &operands) {
            if !lanes.runs(b, i, c) {
                continue;
            }
            let ok = if status_test(inst, r) {
                let c = lanes.used(inexact.at(b), inst, b, &[r]).first().map_or(Bool::FALSE, |u| u.1);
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
//~ was
//fn pointer_uses(
//    p: &Program,
//    kept: &Kept,
//    lanes: &mut Lanes,
//    at: &HashMap<usize, (usize, Listed, usize, usize)>,
//    committed: &[HashSet<Value>],
//    candidate: &[HashSet<Value>],
//    bases: &HashSet<Value>,
//) -> Result<(), String> {
//    // Values made from a pointer; those that are not the pointer itself (a copy, or a join
//    // with values not made from one); compare results that only choose. Each with its lanes.
//    let mut made: HashMap<Value, Bool> =
//        committed.iter().chain(candidate).flatten().chain(bases).map(|&v| (v, Bool::TRUE)).collect();
//    let mut inexact: HashMap<Value, Bool> = bases.iter().map(|&v| (v, Bool::TRUE)).collect();
//    let mut chooser: HashMap<Value, Bool> = HashMap::new();
//    let compare = |inst: &Inst| inst.name().starts_with("v_cmp") || inst.name().starts_with("s_cmp") || inst.name().starts_with("s_bitcmp");
//    let select_condition = |inst: &Inst, r: Reg| {
//        inst.name() == "v_cndmask_b32" && data_sources(inst).is_some_and(|d| !d.contains(&r))
//    };
//    let union = |lanes: &mut Lanes, all: &[(Reg, Bool)]| all.iter().fold(Bool::FALSE, |u, &(_, c)| lanes.or(u, c));
//    let mut changed = true;
//    while changed && !lanes.b.overflowed() {
//        changed = false;
//        for &b in &kept.order {
//            let block = &p.blocks[b];
//            if kept.phis(b) {
//                for ph in &block.phis {
//                    let c = lanes.phi(&made, b, ph);
//                    changed |= raise(lanes, &mut made, ph.value, c);
//                    let c = lanes.phi(&inexact, b, ph);
//                    changed |= raise(lanes, &mut inexact, ph.value, c);
//                    // (a mask joined from a chooser's lanes chooses in them)
//                    let c = lanes.phi(&chooser, b, ph);
//                    changed |= raise(lanes, &mut chooser, ph.value, c);
//                }
//            }
//            for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| kept.inst(b, *i)) {
//                let operands = reads_of(p, inst);
//                let read = lanes.used(&made, inst, b, &operands);
//                let conditions: Vec<(Reg, Bool)> =
//                    lanes.used(&chooser, inst, b, &operands).into_iter().filter(|&(r, _)| select_condition(inst, r)).collect();
//                let chosen = union(lanes, &conditions);
//                let (mut new_made, mut new_inexact) = (Bool::FALSE, Bool::FALSE);
//                if !read.is_empty() && compare(inst) && !read.iter().all(|&(r, _)| status_test(inst, r)) {
//                    // (a compare's lane bit, where it runs)
//                    let c = union(lanes, &read);
//                    let c = match lanes.guards[b][i] {
//                        Some(g) => lanes.and(g, c),
//                        None => c,
//                    };
//                    for w in &inst.writes {
//                        changed |= raise(lanes, &mut chooser, w.1, c);
//                    }
//                } else if read.iter().any(|&(r, _)| !status_test(inst, r))
//                    && data_sources(inst).is_some_and(|d| read.iter().any(|(r, _)| d.contains(r)))
//                    || chosen != Bool::FALSE
//                {
//                    // (a copy of the pointer itself is the pointer)
//                    let copy = inst.name() == "v_mov_b32"
//                        && matches!(inst.fields, Fields::Valu(ref v) if v.sdwa.is_none() && v.dpp.is_none());
//                    let all = union(lanes, &read);
//                    new_made = lanes.or(all, chosen);
//                    let not_itself = if copy {
//                        let from = lanes.used(&inexact, inst, b, &operands);
//                        union(lanes, &from)
//                    } else {
//                        all
//                    };
//                    new_inexact = lanes.or(not_itself, chosen);
//                }
//                // (a guarded write keeps the old value in the other lanes, made or not)
//                for &(r, w) in &inst.writes {
//                    let c = lanes.written(&made, inst, b, i, r, new_made);
//                    changed |= raise(lanes, &mut made, w, c);
//                    let c = lanes.written(&inexact, inst, b, i, r, new_inexact);
//                    changed |= raise(lanes, &mut inexact, w, c);
//                }
//            }
//        }
//        for (v, c) in kept.through(lanes, &made) {
//            changed |= raise(lanes, &mut made, v, c);
//        }
//        for (v, c) in kept.through(lanes, &inexact) {
//            changed |= raise(lanes, &mut inexact, v, c);
//        }
//        for (v, c) in kept.through(lanes, &chooser) {
//            changed |= raise(lanes, &mut chooser, v, c);
//        }
//    }
//    if lanes.b.overflowed() {
//        return Err(TOO_LARGE.into());
//    }
//    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
//    for (b, i) in insts {
//        let inst = &p.blocks[b].insts[i];
//        let operands = reads_of(p, inst);
//        let o = inst.machine.offset;
//        for (r, c) in lanes.used(&chooser, inst, b, &operands) {
//            if !select_condition(inst, r) && lanes.runs(b, i, c) {
//                return Err(format!(
//                    "a compare of a node pointer's value chooses other than between values: {r:?} at {o:#x} ({})",
//                    inst.name()
//                ));
//            }
//        }
//        for (r, c) in lanes.used(&made, inst, b, &operands) {
//            if !lanes.runs(b, i, c) {
//                continue;
//            }
//            let ok = if status_test(inst, r) {
//                let c = lanes.used(&inexact, inst, b, &[r]).first().map_or(Bool::FALSE, |u| u.1);
//                !lanes.runs(b, i, c)
//            } else {
//                compare(inst)
//                    || data_sources(inst).is_some_and(|d| d.contains(&r))
//                    || at.get(&o).is_some_and(|&(_, what, _, _)| what != Listed::Root)
//            };
//            if !ok {
//                return Err(format!(
//                    "a node pointer's value is used other than by the status test or as a listed load's address: {r:?} at {o:#x} ({})",
//                    inst.name()
//                ));
//            }
//        }
//    }
//    Ok(())
//}
//~ end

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
//~ ray tracing
    // (the walks as decoded, which the repairs copy: [`repair`])
    let pristine: Vec<Block> = if plan.repairs.is_empty() { Vec::new() } else { blocks.clone() };
//~ end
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
//~ ray tracing
    // (what only took a view picked from the heap to the walks and the roots: [`heap_views`])
    if !plan.dead.is_empty() {
        for block in blocks.iter_mut() {
            block.insts.retain(|i| Synthetic::of(&i.machine).is_some() || !plan.dead.contains(&i.machine.offset));
        }
    }
    // (the reads repaired by replay)
    if !plan.repairs.is_empty() {
        repair::insert(plan, &pristine, blocks, vgprs)?;
    }
//~ end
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
//~ ray tracing

/// Tests of [`keeping_walks`] and [`take_room_ran_out`], on this thread's switch alone
/// ([`TEST_ON_HOST`]): no test that holds the global one is disturbed.
#[cfg(test)]
mod keeping_walks_tests {
    use super::*;

    /// [`on_host`] on this thread as `on` says while it lives; as before after (a panic too).
    struct OnHere(Option<bool>);

    impl OnHere {
        fn new(on: bool) -> Self {
            OnHere(TEST_ON_HOST.replace(Some(on)))
        }
    }

    impl Drop for OnHere {
        fn drop(&mut self) {
            TEST_ON_HOST.set(self.0);
        }
    }

    #[test]
    fn keeping_walks_hides_the_switch_on_this_thread_only() {
        let _on = OnHere::new(true);
        assert!(on_host());
        assert!(!keeps_walks());
        let inside = keeping_walks(|| {
            assert!(keeps_walks());
            // (another thread, with the switch on, does not keep the walks)
            let other = std::thread::spawn(|| {
                let _on = OnHere::new(true);
                on_host()
            })
            .join()
            .expect("the other thread");
            assert!(other);
            // (nested, and back to kept after the inner one)
            keeping_walks(|| assert!(!on_host()));
            on_host()
        });
        assert!(!inside);
        assert!(on_host() && !keeps_walks());
        // (put back on a panic too)
        let panicked = std::panic::catch_unwind(|| keeping_walks(|| panic!("a translation that panics")));
        assert!(panicked.is_err());
        assert!(on_host());
        // (and with the switch off it stays off)
        let _off = OnHere::new(false);
        assert!(!keeping_walks(on_host));
        assert!(!on_host());
    }

    /// A translation says it has no queries unless it made them, whatever the one before it
    /// on this thread said ([`crate::emit::with_queries`]: a fallback to the walks past the
    /// room is told from one with its queries by it), nor a room run out that it did not run
    /// out itself (a wave32 retry after a first try that did, `crate::emit::translate`); the
    /// room it fell back past is the one keyed ([`lanes_room`]).
    #[test]
    fn a_translation_says_it_has_no_queries_unless_it_made_them() {
        super::super::QUERIES.set(true);
        note_room(true, room_for(MANY_WALKS, 60, 4096));
        assert!(crate::emit::with_queries());
        assert!(crate::emit::translate(b"not a container").is_err());
        assert!(!crate::emit::with_queries(), "set back at its start");
        assert!(!take_room_ran_out(), "cleared at its start");
        assert_eq!(lanes_room(), room_asked());
    }

    /// What a program honoured by the shader cache's marker says of why it keeps its walks
    /// ([`note_fell_back`]; `larp-gpu` `rt::ray_program` logs it).
    #[test]
    fn a_marked_fallback_says_why() {
        let hash = 0xFE11_BAC0_0000_0001;
        note_fell_back_of(hash, (60, 4096));
        let why = why(hash).expect("noted as translated with its walks");
        assert!(why.starts_with("fell back past the limits (60 s, 4096 MB) in an earlier run"), "{why}");
        // (anything but a container: nothing, no panic)
        note_fell_back(b"not a container", (60, 4096));
    }

    #[test]
    fn the_room_ran_out_only_where_it_had_a_time() {
        let _ = take_room_ran_out();
        let many = room_for(MANY_WALKS, 60, 4096);
        let few = room_for(MANY_WALKS - 1, 60, 4096);
        assert!(many.time.is_some() && few.time.is_none());
        // (0 in either setting: the room of few walks)
        assert!(room_for(MANY_WALKS, 0, 4096).time.is_none() && room_for(MANY_WALKS, 60, 0).time.is_none());
        note_room(true, few);
        assert!(!take_room_ran_out(), "the nodes of few walks are the same in every run: kept");
        note_room(false, many);
        assert!(!take_room_ran_out(), "within its room");
        note_room(true, many);
        // (on this thread only)
        assert!(!std::thread::spawn(take_room_ran_out).join().expect("the other thread"));
        assert!(take_room_ran_out());
        assert!(!take_room_ran_out(), "taken once");
    }

    /// `LARP_RT_LANES_CLOCK`: the thread's own time for `thread` alone, and then three times
    /// the seconds where none are asked.
    #[test]
    fn the_lanes_clock_is_the_threads_only_when_asked() {
        for off in [None, Some(""), Some("wall"), Some("0"), Some("1"), Some("on"), Some("threads")] {
            assert!(!parse_lanes_clock(off), "{off:?}");
        }
        for on in ["thread", " Thread ", "THREAD"] {
            assert!(parse_lanes_clock(Some(on)), "{on:?}");
        }
        assert_eq!((seconds_by_default(false), seconds_by_default(true)), (60, 180));
        // (in this run, where nothing asks: the clock, and the room as it was)
        if std::env::var_os("LARP_RT_LANES_CLOCK").is_none() && std::env::var_os("LARP_RT_LANES_SECONDS").is_none() {
            assert!(!lanes_clock_thread());
            assert_eq!(room_asked().0, 60);
        }
    }

    /// The deadline of lane conditions is of the thread's own time only where that is asked and
    /// the thread's time was read when the plan began; of the clock otherwise.
    #[test]
    fn a_deadline_is_of_the_threads_time_only_where_asked_and_known() {
        use crate::structure::Deadline;
        use std::time::{Duration, Instant};
        let at = Instant::now();
        let ran = Duration::from_millis(1500);
        let time = Duration::from_secs(60);
        assert_eq!(deadline_from((at, Some(ran)), time, true), Some(Deadline::Thread(ran + time)));
        assert_eq!(deadline_from((at, Some(ran)), time, false), Some(Deadline::Clock(at + time)));
        assert_eq!(deadline_from((at, None), time, true), Some(Deadline::Clock(at + time)), "its time not known: the clock");
        // (past what a duration holds: none, as with the clock)
        assert_eq!(deadline_from((at, Some(Duration::MAX)), time, true), None);
    }

    /// What the log says of the time a plan took ([`plan_time_said`]).
    #[test]
    fn a_plans_time_is_said() {
        use std::time::Duration;
        let said = plan_time_said(
            0xFB51_5CA9_5D69_4C18,
            Duration::from_millis(52_340),
            Some(Duration::from_millis(49_810)),
            60,
            false,
        );
        assert_eq!(
            said,
            "RT-PLAN fb515ca95d694c18: planned in 52.3 s of the clock, 49.8 s of its thread's own time (the lane \
             conditions of 36 walks or more may take 60 s of the clock: LARP_RT_LANES_SECONDS, LARP_RT_LANES_CLOCK)"
        );
        let said = plan_time_said(1, Duration::from_secs(12), None, 180, true);
        assert!(
            said.starts_with("RT-PLAN 0000000000000001: planned in 12.0 s of the clock, its thread's own time not known ("),
            "{said}"
        );
        assert!(said.contains("may take 180 s of their thread's own time"), "{said}");
    }

    /// Lane conditions made with the room of a program of many walks that overflow it are
    /// noted however the check that made them ends: said too large ([`too_large`]), or
    /// dropped with only [`TOO_LARGE`] said ([`Lanes`]' drop). With the room of fewer walks,
    /// or within the room, not.
    #[test]
    fn lanes_past_their_room_are_noted() {
        use crate::structure::Bool;
        // v_cmp_gt_u32 vcc_lo, 4, v0; s_cbranch_vccz +1; s_mov_b32 s30, 1; the same with 5
        // and v1, and s31; s_endpgm: two lane conditions of their own.
        let words: [u32; 7] = [
            0x7C00_0000 | 0xC4 << 17 | (128 + 4),
            0xBF86_0001,
            0xBE80_0000 | 30 << 16 | 0x03 << 8 | 129,
            0x7C00_0000 | 0xC4 << 17 | 1 << 9 | (128 + 5),
            0xBF86_0001,
            0xBE80_0000 | 31 << 16 | 0x03 << 8 | 129,
            0xBF81_0000,
        ];
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let p = crate::ir::build(&code, false, 64).expect("a program");
        let st = crate::structure::structure(&p).expect("structured");
        let conds: Vec<Bool> = st
            .reach
            .iter()
            .copied()
            .chain(st.guards.iter().flatten().flatten().copied())
            .filter(|&x| x != Bool::TRUE && x != Bool::FALSE)
            .collect();
        assert!(!conds.is_empty(), "lane conditions to build on");
        // (no room for one node more, and nodes asked for)
        let overflow = |lanes: &mut Lanes| {
            let size = lanes.b.size();
            lanes.b.allow(size);
            for &x in &conds {
                let _ = lanes.b.not(x);
                for &y in &conds {
                    let _ = lanes.b.xor(x, y);
                    let _ = lanes.b.and(x, y);
                    let _ = lanes.b.or(x, y);
                }
            }
            assert!(lanes.b.overflowed(), "a node past the room from {conds:?}");
        };
        let room_of_many = room(MANY_WALKS);
        assert!(room_of_many.time.is_some(), "LARP_RT_LANES_SECONDS and LARP_RT_LANES_MB as by default");
        let _ = take_room_ran_out();

        // Dropped, overflowed: noted with the room of many walks, not of fewer.
        for (walks, noted) in [(MANY_WALKS - 1, false), (MANY_WALKS, true)] {
            let mut lanes = Lanes::new(&p, &st, None, walks).expect("lane conditions");
            overflow(&mut lanes);
            drop(lanes);
            assert_eq!(take_room_ran_out(), noted, "{walks} walks, dropped");
        }
        // Said too large: noted then (and again when dropped).
        let mut lanes = Lanes::new(&p, &st, None, MANY_WALKS).expect("lane conditions");
        overflow(&mut lanes);
        assert!(too_large(&lanes.b, MANY_WALKS).starts_with(TOO_LARGE));
        assert!(take_room_ran_out(), "said too large");
        drop(lanes);
        assert!(take_room_ran_out(), "dropped");
        // Within its room: nothing noted.
        let lanes = Lanes::new(&p, &st, None, MANY_WALKS).expect("lane conditions");
        assert!(!lanes.b.overflowed());
        drop(lanes);
        assert!(!take_room_ran_out(), "within its room");
    }
}
//~ end

//~ ray tracing

/// The reads across lanes, after X, of an output the query gives as 0 (the walk's count,
/// [`Meaning::Zero`]), repaired by replay ([`repair_on`]).
///
/// On the console a lane that ran the walk holds the walk's count at X, and a read of it from
/// another lane (a DPP move, a sample's derivatives) sees that count where the lane skipped
/// its own write after X; the query gives 0 there. The plan accepts such a read where the
/// replay below is proven to give, in every lane the read takes, the reference's value:
///
/// - P0: only the register itself is stale at the read (no value made from it is read across
///   lanes elsewhere); P1: one value of EXEC enters E (none made in a loop around it), and the
///   register is no other walk's; every kept write of it writes whole lanes;
/// - P2: no store, atomic or message between X and a read, and no kept LDS write before a
///   read; the walk's LDS addresses made of constants, in a group of one wave; P3: what the
///   walk reads as it enters E is known (registers, a root load's value) and is the same in
///   both translations ([`Kept::derive`] from what differs); P4: the walk is deterministic;
/// - P5: each read is in a block every lane runs; P6: a wave32 program.
///
/// The substitution then keeps E's state (a copy of each input, every lane of each VGPR),
/// marks in a shadow register the lanes the query left the count in (cleared by each kept
/// write of it), and before each read asks whether some lane the read takes (its quad, for a
/// quad read; the wave otherwise) is stale; if so, it runs a copy of the walk, every register
/// renamed into spare ones, from the kept state with E's EXEC, and puts the copy's count into
/// the stale lanes ([`Kind::Keep`], [`Kind::Need`], [`Kind::Patch`]).
mod repair {
    use super::*;
    use crate::gfx10::Dpp;
    use crate::ir::{M0, PARKED, VCC};

    /// At most this many reads repaired in a program: each is one more walk in its DXIL.
    const READS_MAX: usize = 4;

    /// The scalar codes a copy keeps as they are: VCC, M0, null and EXEC, which encodings name
    /// without a field (VOPC e32, `v_cndmask_b32` e32, `s_cbranch_vcc*`).
    const FIXED: [u8; 6] = [VCC, VCC + 1, M0, 125, EXEC, EXEC + 1];

    /// The lanes a read takes a register from: its quad (a quad permutation, a sample's
    /// derivatives, a quad swizzle) or any lane of the wave.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Scope {
        Quad,
        Wave,
    }

    /// A read to repair: its offset, its lanes, its name and its place in the program as decoded.
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct ReadAt {
        pub(crate) offset: usize,
        pub(crate) scope: Scope,
        name: &'static str,
        b: usize,
        i: usize,
    }

    /// What the walk reads as it enters E from outside it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Input {
        V(u8),
        S(u8),
        /// The SGPRs a root load writes (which the substitution makes 1): the load's offset, its
        /// first register and its dwords.
        Root { load: usize, reg: u8, dwords: u8 },
    }

    /// Registers renamed by ranges: (first, its new name, count).
    #[derive(Debug, Clone, Default)]
    pub(crate) struct RegMap {
        pub(crate) v: Vec<(u8, u8, u8)>,
        pub(crate) s: Vec<(u8, u8, u8)>,
    }

    impl RegMap {
        fn find(list: &[(u8, u8, u8)], r: u8, n: u8) -> Option<u8> {
            list.iter()
                .find(|&&(from, _, len)| r >= from && u16::from(r) + u16::from(n) <= u16::from(from) + u16::from(len))
                .map(|&(from, to, _)| to + (r - from))
        }

        pub(crate) fn v(&self, r: u8, n: u8) -> Option<u8> {
            Self::find(&self.v, r, n)
        }

        /// A scalar range: as it is where every dword is a fixed code ([`FIXED`]).
        pub(crate) fn s(&self, c: u8, n: u8) -> Option<u8> {
            let fixed = (0..n).filter(|&k| FIXED.contains(&c.wrapping_add(k))).count();
            match fixed {
                0 => Self::find(&self.s, c, n),
                f if f == usize::from(n) => Some(c),
                _ => None,
            }
        }

        fn reg(&self, r: Reg) -> Option<Reg> {
            match r {
                Reg::V(v) => self.v(v, 1).map(Reg::V),
                Reg::S(c) => self.s(c, 1).map(Reg::S),
                Reg::Scc => Some(Reg::Scc),
            }
        }
    }

    /// One register a walk leaves stale, repaired at each of its reads across lanes.
    #[derive(Debug, Clone)]
    pub(crate) struct Repair {
        /// The site, by its place among the program's (for the tests) and by its ordinal.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) k: usize,
        pub(crate) ordinal: u32,
        /// The register (a VGPR).
        pub(crate) reg: u8,
        pub(crate) reads: Vec<ReadAt>,
        pub(crate) inputs: Vec<Input>,
        /// The walk's blocks, its E and X blocks (in the program as decoded), E's offset.
        walk: Vec<bool>,
        e: usize,
        x: usize,
        entry: usize,
        /// The fixed codes the walk writes that are live at a read; whether SCC is.
        fixed: Vec<u8>,
        scc: bool,
        /// Where E's state is kept: each VGPR input, each scalar input and each root load's
        /// registers.
        pub(crate) kept: RegMap,
        /// Where each root load's duplicate puts its registers.
        roots: RegMap,
        /// The copy's names of every register the walk names.
        pub(crate) work: RegMap,
        /// 1 in a lane that holds what the query left in the register, else 0.
        pub(crate) shadow: u8,
        /// EXEC at E, EXEC at the read, the fixed codes and SCC at the read.
        exec_e: u8,
        exec_save: u8,
        saves: Vec<(u8, u8)>,
        scc_save: Option<u8>,
    }

    /// Whether `inst` reads or writes title memory or sends a message.
    fn stores(inst: &Inst) -> bool {
        let name = inst.name();
        matches!(inst.fields, Fields::Smem { .. } | Fields::Flat { .. } | Fields::Buffer { .. } | Fields::Image { .. })
            && (name.contains("store") || name.contains("atomic"))
            || name.starts_with("s_sendmsg")
    }

    /// Whether `inst` writes LDS.
    fn writes_lds(inst: &Inst) -> bool {
        matches!(inst.fields, Fields::Ds { .. }) && !touches_no_lds(inst) && !inst.name().starts_with("ds_read")
    }

    /// A DS instruction that moves values between lanes and reads or writes no LDS.
    fn touches_no_lds(inst: &Inst) -> bool {
        matches!(inst.name(), "ds_swizzle_b32" | "ds_permute_b32" | "ds_bpermute_b32")
    }

    /// The lanes a read across lanes takes its register from.
    fn scope_of(inst: &Inst) -> Scope {
        match &inst.fields {
            Fields::Valu(v) => match v.dpp {
                Some(Dpp::Row { ctrl: 0..=0xFF, .. }) => Scope::Quad,
                _ => Scope::Wave,
            },
            Fields::Image { .. } => Scope::Quad,
            // (a swizzle's quad mode: bit 15 of its offset)
            Fields::Ds { offset1, .. } if inst.name() == "ds_swizzle_b32" && offset1 & 0x80 != 0 => Scope::Quad,
            _ => Scope::Wave,
        }
    }

    /// Whether `reg`'s value after the instruction at `i` of block `b` (that one included) may be
    /// read: a way from there reads it before any write (into a walk: taken as read).
    fn live_from(p: &Program, walks: &[Vec<bool>], b: usize, i: usize, reg: Reg) -> bool {
        let scan = |insts: &[Inst]| -> Option<bool> {
            for inst in insts {
                if inst.read(reg).is_some() {
                    return Some(true);
                }
                if inst.write(reg).is_some() {
                    return Some(false);
                }
            }
            None
        };
        if let Some(live) = scan(&p.blocks[b].insts[i..]) {
            return live;
        }
        let mut seen = vec![false; p.blocks.len()];
        let mut work: Vec<usize> = p.blocks[b].exit.successors().into_iter().collect();
        if matches!(p.blocks[b].exit, Exit::Indirect) {
            return true;
        }
        while let Some(q) = work.pop() {
            if std::mem::replace(&mut seen[q], true) {
                continue;
            }
            if walks.iter().any(|w| w[q]) || matches!(p.blocks[q].exit, Exit::Indirect) {
                return true;
            }
            match scan(&p.blocks[q].insts) {
                Some(true) => return true,
                Some(false) => {}
                None => work.extend(p.blocks[q].exit.successors()),
            }
        }
        false
    }

    /// Whether `reg` holds a value at the instruction at `i` of block `b`: one a write before it
    /// gives, or a join, or a block above.
    fn has_value(p: &Program, idom: &[usize], b: usize, i: usize, reg: Reg) -> bool {
        p.blocks[b].insts[..i].iter().any(|x| x.write(reg).is_some())
            || p.blocks[b].phis.iter().any(|ph| ph.reg == reg)
            || !value_into(p, idom, &vec![false; p.blocks.len()], b, reg).is_empty()
    }

    /// The root load whose registers hold the value of `reg` entering E (`w` the walk): its
    /// offset, first register and dwords.
    fn root_load(p: &Program, idom: &[usize], w: &[bool], e: usize, reg: Reg, roots: &[usize]) -> Option<(usize, u8, u8)> {
        let vals = value_into(p, idom, w, e, reg);
        if vals.is_empty() {
            return None;
        }
        roots.iter().find_map(|&o| {
            let (_, inst) = inst_at(p, o)?;
            let write = inst.write(reg)?;
            if !vals.iter().all(|&v| v == write) {
                return None;
            }
            match inst.fields {
                Fields::Smem { data: Some(Operand::Scalar { code, dwords }), .. } => Some((o, code, dwords)),
                _ => Some((o, 0, 0)),
            }
        })
    }

    /// Every register operand of `fields`.
    fn operands(fields: &Fields) -> Vec<Operand> {
        let mut out = Vec::new();
        match fields {
            Fields::Sop { dst, src, .. } => out.extend(dst.iter().chain(src).copied()),
            Fields::Sopp { .. } => {}
            Fields::Smem { data, base, soffset, .. } => out.extend(data.iter().chain([base, soffset]).copied()),
            Fields::Valu(v) => out.extend(v.dst.iter().chain(&v.carry).chain(&v.src).copied()),
            Fields::Vintrp { dst, src, attr } => out.extend([*dst, *src, *attr]),
            Fields::Ds { dst, addr, data, .. } => out.extend(dst.iter().chain(addr).chain(data).copied()),
            Fields::Buffer { data, addr, rsrc, soffset, .. } => out.extend(data.iter().chain([addr, rsrc, soffset]).copied()),
            Fields::Image { data, addr, rsrc, sampler, .. } => {
                out.extend(std::iter::once(data).chain(addr).chain([rsrc]).chain(sampler).copied())
            }
            Fields::Flat { dst, addr, data, saddr, .. } => out.extend(dst.iter().chain(addr).chain(data).chain(saddr).copied()),
            Fields::Exp { src, .. } => out.extend(src.iter().flatten().copied()),
        }
        out
    }

    /// The instructions of the blocks `w`.
    fn walk_insts<'p>(p: &'p Program, w: &'p [bool]) -> impl Iterator<Item = (usize, usize, &'p Inst)> + 'p {
        p.blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| w[*b])
            .flat_map(|(b, block)| block.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
    }

    /// The first and the count of the VGPRs the walk names.
    fn vgpr_span(p: &Program, w: &[bool]) -> Option<(u8, u8)> {
        let mut regs: Vec<u16> = Vec::new();
        for (_, _, inst) in walk_insts(p, w) {
            regs.extend(inst.reads.iter().chain(&inst.writes).filter_map(|r| match r.0 {
                Reg::V(v) => Some(u16::from(v)),
                _ => None,
            }));
            for o in operands(&inst.fields) {
                if let Operand::Vector { reg, dwords } = o {
                    regs.extend(u16::from(reg)..u16::from(reg) + u16::from(dwords));
                }
            }
        }
        let (lo, hi) = (*regs.iter().min()?, *regs.iter().max()?);
        Some((lo as u8, u8::try_from(hi - lo + 1).ok()?))
    }

    /// The scalar ranges the walk names (each a range some operand names, overlapping ones
    /// merged), fixed codes ([`FIXED`]) aside: (first, count).
    fn sgpr_ranges(p: &Program, w: &[bool]) -> Vec<(u8, u8)> {
        let mut ranges: Vec<(u16, u16)> = Vec::new();
        for (_, _, inst) in walk_insts(p, w) {
            for r in inst.reads.iter().chain(&inst.writes) {
                if let Reg::S(c) = r.0
                    && !FIXED.contains(&c)
                {
                    ranges.push((u16::from(c), u16::from(c) + 1));
                }
            }
            for o in operands(&inst.fields) {
                if let Operand::Scalar { code, dwords } = o
                    && !FIXED.contains(&code)
                {
                    ranges.push((u16::from(code), u16::from(code) + u16::from(dwords)));
                }
            }
        }
        ranges.sort_unstable();
        let mut merged: Vec<(u16, u16)> = Vec::new();
        for (a, b) in ranges {
            match merged.last_mut() {
                Some(last) if a < last.1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        merged.into_iter().map(|(a, b)| (a as u8, (b - a) as u8)).collect()
    }

    /// Checks P0 to P6 for the reads across lanes of `r`, an output of site `k` the query gives
    /// as 0, after its X; what the repair needs (registers are given by [`allocate`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan(
        entry: &Entry,
        p: &Program,
        lanes: &mut Lanes,
        walks: &[Vec<bool>],
        ends: &[End],
        ranges: &[Option<Range>],
        all: Option<&[bool]>,
        threads: Option<[u32; 3]>,
        k: usize,
        r: Reg,
        ordinal: u32,
    ) -> Result<Repair, String> {
        let Reg::V(rv) = r else { return Err("not a VGPR".into()) };
        if p.wave64 {
            return Err("P6: a wave64 program".into());
        }
        // (a pixel program's helper lanes run the walk on the console, but the host's wave
        // operations the ask is made of leave them out: no stage but compute, for now)
        let Some(threads) = threads else {
            return Err("P6: not a compute program (the ask would leave out a pixel quad's helper lanes)".into());
        };
        let n = p.blocks.len();
        let (w, end) = (&walks[k], &ends[k]);
        let (e, x, site) = (end.e, end.x, end.site);
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut index = vec![usize::MAX; n];
        for (j, &b) in order.iter().enumerate() {
            index[b] = j;
        }
        let idom = crate::ir::idoms(&p.blocks, &order, &index);
        let none = vec![false; n];
        let walk_of = |b: usize| walks.iter().position(|w| w[b]);
        // The blocks a way from X reaches, each walk on the way taken as its query.
        let mut after = vec![false; n];
        let mut seen = vec![false; n];
        let mut crossed = vec![false; walks.len()];
        let mut work = vec![x];
        while let Some(b) = work.pop() {
            if std::mem::replace(&mut seen[b], true) {
                continue;
            }
            match walk_of(b) {
                Some(m) => {
                    crossed[m] = true;
                    work.push(ends[m].x);
                }
                None => {
                    after[b] = true;
                    work.extend(p.blocks[b].exit.successors());
                }
            }
        }
        // The reads across lanes of the register there.
        let mut reads = Vec::new();
        for b in (0..n).filter(|&b| after[b]) {
            for (i, inst) in p.blocks[b].insts.iter().enumerate() {
                if !other_lanes(inst, &lanes.own) || reads_running(p.wave64, &p.blocks[b], i) || !reads_of(p, inst).contains(&r) {
                    continue;
                }
                let offset = inst.machine.offset;
                if unique_inst(p, offset).is_none() {
                    return Err(format!("the read at {offset:#x} is in more than one place"));
                }
                reads.push(ReadAt { offset, scope: scope_of(inst), name: inst.name(), b, i });
            }
        }
        if reads.is_empty() {
            return Err("no read across lanes of the register after X".into());
        }
        if reads.len() > READS_MAX {
            return Err(format!("more than {READS_MAX} reads to repair"));
        }
        // P5: each read in a block every lane runs (the replay there runs on E's EXEC exactly).
        // (where the tests show what they find, the other checks go on, and this one is said
        // last: what else keeps the read from being repaired)
        #[allow(unused_mut)]
        let mut later: Option<String> = None;
        for rd in &reads {
            if !all.is_some_and(|a| a.get(rd.b).copied().unwrap_or(false)) {
                let why = format!(
                    "P5: the read at {:#x} is in a block not every lane runs (the replay and the read would see different lanes)",
                    rd.offset
                );
                #[cfg(test)]
                if tests::shown() {
                    println!("site {k}, {r:?}: {why} (shown: the other checks go on)");
                    later.get_or_insert(why);
                    continue;
                }
                return Err(why);
            }
        }
        // (and E in a block every lane runs: each host lane keeps E's state there, which the
        // copy, run by every lane, starts from, EXEC_E and the scalars the same in each)
        if !all.is_some_and(|a| a.get(e).copied().unwrap_or(false)) {
            let why = "P5: E is in a block not every lane runs (the lanes that skip it would keep no state for the copy)".to_string();
            #[cfg(test)]
            let shown = tests::shown();
            #[cfg(not(test))]
            let shown = false;
            if !shown {
                return Err(why);
            }
            println!("site {k}, {r:?}: {why} (shown: the other checks go on)");
            later.get_or_insert(why);
        }
        let kept = Kept { p, sites: entry.sites, walks, ranges, order: order.clone() };
        // P0: no value made from the register (but itself, at a listed read) read across lanes.
        let into = match p.blocks[x].phis.iter().find(|ph| ph.reg == r) {
            Some(ph) => vec![ph.value],
            None => value_into(p, &idom, &none, x, r),
        };
        if into.is_empty() {
            return Err("no value of the register entering X".into());
        }
        let of = kept.derive(lanes, &into.into_iter().collect::<HashSet<Value>>());
        let made = |v: Value| of.get(&v).is_some_and(|&c| c != Bool::FALSE);
        let listed: HashSet<usize> = reads.iter().map(|rd| rd.offset).collect();
        for (b, i, inst) in kept.insts() {
            if !other_lanes(inst, &lanes.own) || reads_running(p.wave64, &p.blocks[b], i) {
                continue;
            }
            let mine = listed.contains(&inst.machine.offset);
            if reads_of(p, inst).into_iter().any(|o| !(mine && o == r) && inst.read(o).is_some_and(made)) {
                return Err(format!(
                    "P0: a value made from the count is read across lanes at {:#x} ({})",
                    inst.machine.offset,
                    inst.name()
                ));
            }
        }
        // Another writer: a query that gives the register as its count too (its write ends
        // this shadow, as every kept write does, in the lanes it writes, and its own repair, if
        // a read needs one, replays its walk there: P3 refuses that repair where the count
        // enters its E from this walk); no other walk that writes the register otherwise runs
        // after X (one that runs before E gives it no value E reads: P3 below; and what such a
        // walk leaves in it is read across lanes nowhere after its X: check 4). Every kept
        // write of the register writes whole lanes (the shadow's clear after it is then exact).
        for (m, other) in ends.iter().enumerate().filter(|(m, _)| *m != k) {
            if other.site.output(r) {
                if other.site.meaning(r) != Some(Meaning::Zero) {
                    return Err(format!("P1: the register is an output of site {m} too, of another meaning"));
                }
            } else if crossed[m] && walk_defs(p, &walks[m], other.body.as_ref(), other.vcc_kept).contains(&r) {
                return Err(format!("P1: the register is site {m}'s walk's too, and that walk may run after X"));
            }
        }
        // (where the shadow may be 1: in what X leads to, the bodies of the walks on the way
        // included; it is 0 everywhere else. A kept write ends the shadow in the lanes it runs
        // in, which is exact only where what it leaves is not made of what the walk left: so
        // no lane that runs it reads as an operand the count or a value made of it (a
        // `v_cndmask` keeping it, an add into it, a copy of it back), nor keeps, by a write of
        // part of the register, an accumulator or one that leaves lanes unwritten, the old
        // value where that is the count; one by lane, whose lane may be outside EXEC, nowhere.
        // Then the register at a listed read holds the walk's value where the shadow is 1 and
        // one not made of it where it is 0, which is what lets P0 pass the listed reads.)
        let reached = |b: usize| after[b] || walks.iter().enumerate().any(|(m, w)| crossed[m] && w[b]);
        for (b, i, inst) in kept.insts().filter(|(b, _, _)| reached(*b)) {
            if inst.write(r).is_none() {
                continue;
            }
            let by_lane = ["v_writelane", "v_movrel", "v_swaprel"].iter().any(|n| inst.name().starts_with(n));
            let mut from = reads_of(p, inst);
            if (!full_write(inst) || old_reads(inst).contains(&r)) && !from.contains(&r) {
                from.push(r);
            }
            let stale = lanes.used(&of, inst, b, &from).into_iter().fold(Bool::FALSE, |u, (_, c)| lanes.or(u, c));
            if by_lane || lanes.runs(b, i, stale) {
                return Err(format!(
                    "a kept write of the register that keeps lanes' old values or makes its value of the count at {:#x} ({})",
                    inst.machine.offset,
                    inst.name()
                ));
            }
        }
        // P1: E in a loop of its own only, or EXEC at E made outside every loop around it.
        let outer: Vec<usize> = lanes.within[e].iter().copied().filter(|&h| !w[h]).collect();
        if !outer.is_empty() {
            let vals = value_into(p, &idom, w, e, Reg::S(EXEC));
            let [v] = vals[..] else { return Err("P1: EXEC enters E as more than one value".into()) };
            let d = *lanes.defs.get(&v).ok_or("P1: EXEC at E has no definition")?;
            let at = lanes.index[d];
            if at == usize::MAX || outer.iter().any(|h| lanes.loops.get(h).is_some_and(|l| l[at])) {
                return Err("P1: EXEC at E is made inside a loop around E (lanes may differ by pass)".into());
            }
        }
        // P3: what the walk reads as it enters E: a liveness over its blocks (a VGPR write ends
        // its old value only where every lane runs it whole).
        let wblocks: Vec<usize> = order.iter().copied().filter(|&b| w[b]).collect();
        let mut live_in: HashMap<usize, BTreeSet<Reg>> = HashMap::new();
        loop {
            let mut changed = false;
            for &b in wblocks.iter().rev() {
                let mut live: BTreeSet<Reg> = BTreeSet::new();
                for s in p.blocks[b].exit.successors() {
                    if w[s] {
                        live.extend(live_in.get(&s).into_iter().flatten().copied());
                    }
                }
                for (i, inst) in p.blocks[b].insts.iter().enumerate().rev() {
                    let guarded = lanes.guards[b][i].is_some();
                    let old = old_reads(inst);
                    for &(reg, _) in &inst.writes {
                        if !matches!(reg, Reg::V(_)) || !guarded && full_write(inst) && !old.contains(&reg) {
                            live.remove(&reg);
                        }
                    }
                    live.extend(reads_of(p, inst));
                }
                if live_in.get(&b) != Some(&live) {
                    live_in.insert(b, live);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut ins: BTreeSet<Reg> = live_in.remove(&e).unwrap_or_default();
        ins.insert(r);
        let mut inputs = Vec::new();
        let mut rooted: HashSet<u8> = HashSet::new();
        for &reg in &ins {
            match reg {
                Reg::S(c) if c == EXEC || c == EXEC + 1 || c == 125 => {}
                Reg::S(c) if c == VCC || c == VCC + 1 || c == M0 => {
                    return Err(format!("P3: the walk reads {reg:?} as it enters E"));
                }
                Reg::Scc => return Err("P3: the walk reads SCC as it enters E".into()),
                Reg::V(v) => {
                    if root_load(p, &idom, w, e, reg, site.roots).is_some() {
                        return Err(format!("P3: input {reg:?} of the walk is a root load's"));
                    }
                    inputs.push(Input::V(v));
                }
                Reg::S(c) if rooted.contains(&c) => {}
                Reg::S(c) => match root_load(p, &idom, w, e, reg, site.roots) {
                    Some((load, first, dwords)) if dwords > 0 && (first..first + dwords).contains(&c) => {
                        rooted.extend(first..first + dwords);
                        inputs.push(Input::Root { load, reg: first, dwords });
                    }
                    Some(_) => return Err(format!("P3: input {reg:?} of the walk is a root load's, not into scalars")),
                    None => inputs.push(Input::S(c)),
                },
            }
        }
        // What may differ between the queries and the walks: what a walk defines (but the
        // outputs the query gives as the walk does), the listed loads whose words the
        // substitution makes constants, the root loads.
        let same = |m: Meaning| {
            matches!(
                m,
                Meaning::CommittedTOrEntry | Meaning::T | Meaning::HitKind | Meaning::BaryI | Meaning::BaryJ | Meaning::NearestOther
            )
        };
        let mut seeds: HashSet<Value> = HashSet::new();
        for (other, wm) in ends.iter().zip(walks) {
            let keep = |reg: Reg| other.site.meaning(reg).is_some_and(same);
            for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| wm[*b]) {
                if !kept.phis(b) {
                    seeds.extend(block.phis.iter().filter(|ph| !keep(ph.reg)).map(|ph| ph.value));
                }
                for (_, inst) in block.insts.iter().enumerate().filter(|(i, _)| !kept.inst(b, *i)) {
                    seeds.extend(inst.writes.iter().filter(|w| !keep(w.0)).map(|w| w.1));
                }
            }
        }
        for (o, _, what) in listed_loads(entry.sites) {
            if what.field().is_none_or(|f| f.constant().is_some() || f == Field::Base) {
                for inst in p.blocks.iter().flat_map(|b| &b.insts).filter(|i| i.machine.offset == o) {
                    seeds.extend(inst.writes.iter().map(|w| w.1));
                }
            }
        }
        let differ = kept.derive(lanes, &seeds);
        let differs = |v: &Value| differ.get(v).is_some_and(|&c| c != Bool::FALSE);
        for inp in &inputs {
            let reg = match *inp {
                Input::V(v) => Reg::V(v),
                Input::S(c) => Reg::S(c),
                Input::Root { .. } => continue,
            };
            if value_into(p, &idom, w, e, reg).iter().any(differs) {
                return Err(format!("P3: input {reg:?} of the walk may differ at E between the queries and the walks"));
            }
        }
        if value_into(p, &idom, w, e, Reg::S(EXEC)).iter().any(differs) {
            return Err("P3: EXEC at E may differ between the queries and the walks".into());
        }
        // P2: no store, atomic or message, and no change of the float mode, between X and a
        // read: in the blocks after X from which a read is reached (in a read's block, before
        // its last read, but where a read is reached again).
        let read_blocks: BTreeSet<usize> = reads.iter().map(|rd| rd.b).collect();
        let last_read = |b: usize| reads.iter().filter(|rd| rd.b == b).map(|rd| rd.i).max().unwrap_or(0);
        let mut reaches = vec![false; n];
        let mut entered = vec![false; walks.len()];
        let mut work: Vec<usize> = read_blocks.iter().flat_map(|&b| p.blocks[b].preds.iter().copied()).collect();
        while let Some(b) = work.pop() {
            if let Some(m) = walk_of(b) {
                if !std::mem::replace(&mut entered[m], true) {
                    work.extend(p.blocks[ends[m].e].preds.iter().copied().filter(|&q| !walks[m][q]));
                }
                continue;
            }
            if !after[b] || std::mem::replace(&mut reaches[b], true) {
                continue;
            }
            work.extend(p.blocks[b].preds.iter().copied());
        }
        for b in (0..n).filter(|&b| after[b]) {
            let upto = if reaches[b] {
                p.blocks[b].insts.len()
            } else if read_blocks.contains(&b) {
                last_read(b)
            } else {
                0
            };
            for inst in &p.blocks[b].insts[..upto] {
                let name = inst.name();
                if stores(inst) {
                    let why = format!("P2: a store, atomic or message between E and a read at {:#x} ({name})", inst.machine.offset);
                    #[cfg(test)]
                    if tests::shown() {
                        println!("site {k}, {r:?}: {why} (shown: the other checks go on)");
                        later.get_or_insert(why);
                        continue;
                    }
                    return Err(why);
                }
                if matches!(name, "s_round_mode" | "s_denorm_mode") || name.starts_with("s_setreg") {
                    return Err(format!("P4: the float mode changes between E and a read at {:#x} ({name})", inst.machine.offset));
                }
            }
        }
        // P2, the walks: the copy runs the walk's code again (its body's stores a second
        // time, its loads after them), and the kept code of a walk on the way from X to a read
        // (a body) runs between the two: no store, atomic or message in either, nor a change
        // of the float mode in the latter. (Wherever it is in such a body: no finer order.)
        for (m, wm) in walks.iter().enumerate() {
            let own = m == k;
            if !own && !crossed[m] {
                continue;
            }
            for (b, i, inst) in walk_insts(p, wm) {
                let name = inst.name();
                if stores(inst) && (own || kept.inst(b, i)) {
                    return Err(format!(
                        "P2: a store, atomic or message in {} at {:#x} ({name})",
                        if own { "the walk (the copy would run it again)" } else { "a walk between X and a read" },
                        inst.machine.offset
                    ));
                }
                let mode = matches!(name, "s_round_mode" | "s_denorm_mode") || name.starts_with("s_setreg");
                if mode && (own || kept.inst(b, i)) {
                    return Err(format!("P4: the float mode changes in a walk at {:#x} ({name})", inst.machine.offset));
                }
            }
        }
        // P2, LDS: no kept LDS write before a read (on any way to it); the walk's LDS
        // addresses made of constants and of its own values; a group of one wave.
        let mut before = vec![false; n];
        let mut work: Vec<usize> = read_blocks.iter().flat_map(|&b| p.blocks[b].preds.iter().copied()).collect();
        while let Some(b) = work.pop() {
            if !std::mem::replace(&mut before[b], true) {
                work.extend(p.blocks[b].preds.iter().copied());
            }
        }
        for (b, i, inst) in kept.insts() {
            let counts = before[b] || read_blocks.contains(&b) && i < last_read(b);
            if counts && writes_lds(inst) {
                return Err(format!(
                    "P2: LDS the kept code writes before a read at {:#x} (the replay would need a private region)",
                    inst.machine.offset
                ));
            }
        }
        let lds: Vec<(usize, usize)> = walk_insts(p, w)
            .filter(|(_, _, inst)| matches!(inst.fields, Fields::Ds { .. }) && !touches_no_lds(inst))
            .map(|(b, i, _)| (b, i))
            .collect();
        // (a read of LDS in the copy sees what the copy wrote there only where the walk reads
        // nothing but what its own run wrote, a stack it pops only what it pushed onto: that is
        // not proved; a slot another walk wrote before E, in the reference, holds something
        // else at the read, where that walk was a query. Until it is, or the card's LDS-poison
        // probe shows it of the title's walks: no walk that reads LDS.)
        if let Some(&(b, i)) = lds.iter().find(|&&(b, i)| matches!(p.blocks[b].insts[i].fields, Fields::Ds { dst: Some(_), .. })) {
            let inst = &p.blocks[b].insts[i];
            return Err(format!(
                "P2: the walk reads LDS at {:#x} ({}): that it reads only what its own run wrote is not proved",
                inst.machine.offset,
                inst.name()
            ));
        }
        if !lds.is_empty() {
            if threads.iter().product::<u32>() > 32 {
                return Err("P2: LDS in the walk of a group of more than one wave".into());
            }
            let defined: HashSet<Value> = walk_insts(p, w)
                .flat_map(|(_, _, inst)| inst.writes.iter().map(|w| w.1))
                .chain(wblocks.iter().flat_map(|&b| p.blocks[b].phis.iter().map(|ph| ph.value)))
                .collect();
            // (a value from outside the walk: a move of a constant, or the lane's index, a
            // `v_mbcnt` of constants, which a lane's stack in LDS is placed by: each the same at
            // E and at a read)
            let constant = |v: Value| {
                let known = |op: &Operand| matches!(op, Operand::Const(_) | Operand::Literal(_));
                lanes.defs.get(&v).is_some_and(|&b| {
                    p.blocks[b].insts.iter().any(|inst| {
                        inst.writes.iter().any(|w| w.1 == v)
                            && match (inst.name(), &inst.fields) {
                                ("s_mov_b32", Fields::Sop { src, .. }) => src.first().is_some_and(known),
                                ("v_mov_b32", Fields::Valu(vv)) => vv.dpp.is_none() && vv.src.first().is_some_and(known),
                                (name, Fields::Valu(vv)) if name.starts_with("v_mbcnt") => {
                                    vv.dpp.is_none() && vv.sdwa.is_none() && vv.src.iter().all(known)
                                }
                                _ => false,
                            }
                    })
                })
            };
            let mut tainted: HashSet<Value> = HashSet::new();
            let bad = |t: &HashSet<Value>, v: Value| t.contains(&v) || !defined.contains(&v) && !constant(v);
            loop {
                let mut changed = false;
                for &b in &wblocks {
                    for ph in &p.blocks[b].phis {
                        if !tainted.contains(&ph.value) && ph.args.iter().any(|&a| bad(&tainted, a)) {
                            tainted.insert(ph.value);
                            changed = true;
                        }
                    }
                    for inst in &p.blocks[b].insts {
                        // (its operands and the old values it keeps a part of, not EXEC)
                        let from = reads_of(p, inst)
                            .into_iter()
                            .filter(|r| !matches!(r, Reg::S(EXEC) | Reg::S(127)))
                            .any(|r| inst.read(r).is_some_and(|v| bad(&tainted, v)));
                        if from {
                            for w in &inst.writes {
                                changed |= tainted.insert(w.1);
                            }
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
            for &(b, i) in &lds {
                let inst = &p.blocks[b].insts[i];
                let Fields::Ds { addr, .. } = &inst.fields else { continue };
                let tainted_addr = addr.iter().flat_map(regs_of).any(|reg| inst.read(reg).is_some_and(|v| bad(&tainted, v)));
                if tainted_addr {
                    return Err(format!(
                        "P2: an LDS address of the walk is not made of constants at {:#x} ({})",
                        inst.machine.offset,
                        inst.name()
                    ));
                }
            }
        }
        // P4: a deterministic walk.
        for (_, _, inst) in walk_insts(p, w) {
            let name = inst.name();
            let mode = name == "s_getreg_b32" && !matches!(inst.fields, Fields::Sop { imm: Some(imm), .. } if imm & 0x3F == 1);
            if matches!(name, "s_memtime" | "s_memrealtime" | "s_ttracedata")
                || mode
                || name.starts_with("s_sendmsg")
                || name.starts_with("s_dcache")
                || name.contains("atomic")
                || matches!(inst.fields, Fields::Ds { .. }) && name.contains("_rtn") && name != "ds_wrxchg_rtn_b32"
                || name.starts_with("ds_gws")
                || matches!(name, "ds_append" | "ds_consume" | "ds_ordered_count")
            {
                return Err(format!("P4: the walk is not deterministic at {:#x} ({name})", inst.machine.offset));
            }
            // (the copy runs only in the waves that need it: a barrier there, in a group of
            // more than one wave, the others would never meet)
            if name == "s_barrier" && threads.iter().product::<u32>() > 32 {
                return Err(format!("P4: a barrier in the walk of a group of more than one wave at {:#x}", inst.machine.offset));
            }
        }
        // The fixed codes the walk writes, and SCC (the ask writes it), live at a read.
        let written: HashSet<Reg> = walk_insts(p, w).flat_map(|(_, _, inst)| inst.writes.iter().map(|w| w.0)).collect();
        let mut fixed = Vec::new();
        let mut scc = false;
        for rd in &reads {
            for reg in [Reg::S(VCC), Reg::S(VCC + 1), Reg::S(M0), Reg::Scc] {
                let ours = reg == Reg::Scc || written.contains(&reg);
                if !ours || !live_from(p, walks, rd.b, rd.i, reg) {
                    continue;
                }
                if !has_value(p, &idom, rd.b, rd.i, reg) {
                    return Err(format!("{reg:?} is read after a read at {:#x} and holds no value there", rd.offset));
                }
                match reg {
                    Reg::Scc => scc = true,
                    Reg::S(c) if !fixed.contains(&c) => fixed.push(c),
                    _ => {}
                }
            }
        }
        #[cfg(test)]
        if tests::shown() {
            let v = inputs.iter().filter(|i| matches!(i, Input::V(_))).count();
            println!(
                "site {k}, {r:?}: the other checks pass: {} reads {:x?}, {} inputs ({v} VGPRs), the walk's VGPRs {:?} (first, count), its scalar ranges {:?}, fixed codes kept {fixed:?}, SCC kept {scc}",
                reads.len(),
                reads.iter().map(|rd| rd.offset).collect::<Vec<_>>(),
                inputs.len(),
                vgpr_span(p, w),
                sgpr_ranges(p, w)
            );
        }
        if let Some(why) = later {
            return Err(why);
        }
        Ok(Repair {
            k,
            ordinal,
            reg: rv,
            reads,
            inputs,
            walk: w.clone(),
            e,
            x,
            entry: site.entry,
            fixed,
            scc,
            kept: RegMap::default(),
            roots: RegMap::default(),
            work: RegMap::default(),
            shadow: 0,
            exec_e: 0,
            exec_save: 0,
            saves: Vec::new(),
            scc_save: None,
        })
    }

    /// The spare registers of the repairs: from `free` up, the shadows and the VGPRs kept from
    /// E, then one block every copy names its VGPRs in; scalar codes past the machine's
    /// ([`PARKED`]) the program does not name, for the scalars kept from E and the copies'.
    pub(super) fn allocate(p: &Program, free: &mut u16, repairs: &mut [Repair]) -> Result<(), String> {
        let mut take_v = |n: u16| -> Result<u8, String> {
            let at = *free;
            *free += n;
            if *free > 256 { Err("no spare VGPR for the replay".into()) } else { Ok(at as u8) }
        };
        for rep in repairs.iter_mut() {
            rep.shadow = take_v(1)?;
            for inp in rep.inputs.clone() {
                if let Input::V(v) = inp {
                    let to = take_v(1)?;
                    rep.kept.v.push((v, to, 1));
                }
            }
        }
        let spans: Vec<(u8, u8)> =
            repairs.iter().map(|rep| vgpr_span(p, &rep.walk)).collect::<Option<_>>().ok_or("a walk that names no VGPR")?;
        let len = spans.iter().map(|s| u16::from(s.1)).max().unwrap_or(0);
        let base = take_v(len)?;
        for (rep, &(lo, n)) in repairs.iter_mut().zip(&spans) {
            rep.work.v = vec![(lo, base, n)];
        }
        // The scalar codes: those the program names are taken.
        let mut used = [false; 256];
        used[..usize::from(PARKED)].iter_mut().for_each(|u| *u = true);
        used[255] = true;
        for block in &p.blocks {
            for ph in &block.phis {
                if let Reg::S(c) = ph.reg {
                    used[usize::from(c)] = true;
                }
            }
            for inst in &block.insts {
                for r in inst.reads.iter().chain(&inst.writes) {
                    if let Reg::S(c) = r.0 {
                        used[usize::from(c)] = true;
                    }
                }
                for o in operands(&inst.fields) {
                    if let Operand::Scalar { code, dwords } = o {
                        for c in u16::from(code)..(u16::from(code) + u16::from(dwords)).min(256) {
                            used[usize::from(c)] = true;
                        }
                    }
                }
            }
        }
        fn take(used: &mut [bool; 256], n: u8, align: u8) -> Option<u8> {
            let n = usize::from(n.max(1));
            let align = usize::from(align.max(1));
            let first = (usize::from(PARKED)..256).step_by(align).find(|&c| c + n <= 256 && used[c..c + n].iter().all(|u| !u))?;
            used[first..first + n].iter_mut().for_each(|u| *u = true);
            Some(first as u8)
        }
        let no_s = || "no spare scalar codes for the replay".to_string();
        for rep in repairs.iter_mut() {
            rep.exec_e = take(&mut used, 1, 1).ok_or_else(no_s)?;
            for inp in rep.inputs.clone() {
                match inp {
                    Input::S(c) => {
                        let to = take(&mut used, 1, 1).ok_or_else(no_s)?;
                        rep.kept.s.push((c, to, 1));
                    }
                    Input::Root { reg, dwords, .. } => {
                        let tmp = take(&mut used, dwords, 1).ok_or_else(no_s)?;
                        let to = take(&mut used, dwords, 1).ok_or_else(no_s)?;
                        rep.roots.s.push((reg, tmp, dwords));
                        rep.kept.s.push((reg, to, dwords));
                    }
                    Input::V(_) => {}
                }
            }
        }
        // (shared: the copies never run one inside another)
        let exec_save = take(&mut used, 1, 1).ok_or_else(no_s)?;
        let scc_save = match repairs.iter().any(|rep| rep.scc) {
            true => Some(take(&mut used, 1, 1).ok_or_else(no_s)?),
            false => None,
        };
        let mut fixed: Vec<u8> = repairs.iter().flat_map(|rep| rep.fixed.iter().copied()).collect();
        fixed.sort_unstable();
        fixed.dedup();
        let mut saves = Vec::new();
        for c in fixed {
            saves.push((c, take(&mut used, 1, 1).ok_or_else(no_s)?));
        }
        for rep in repairs.iter_mut() {
            rep.exec_save = exec_save;
            rep.scc_save = scc_save;
            rep.saves = saves.clone();
            let mut mine = used;
            for (first, count) in sgpr_ranges(p, &rep.walk) {
                let align = if count >= 4 { 4 } else if count >= 2 { 2 } else { 1 };
                let to = take(&mut mine, count, align).ok_or_else(no_s)?;
                rep.work.s.push((first, to, count));
            }
        }
        Ok(())
    }

    /// `inst` with every register renamed by `m` (its fields, its reads and its writes; the
    /// machine words, which give its name, its offset and its constants, as they are).
    fn renamed(inst: &Inst, m: &RegMap) -> Result<Inst, &'static str> {
        const WHY: &str = "a register of the walk the replay does not rename";
        if Synthetic::of(&inst.machine).is_some() {
            return Err("a synthetic instruction in a walk");
        }
        let each = |o: &mut Operand| -> Result<(), &'static str> {
            match *o {
                Operand::Scalar { code, dwords } if code != crate::gfx10::NULL => {
                    *o = Operand::Scalar { code: m.s(code, dwords).ok_or(WHY)?, dwords };
                }
                Operand::Vector { reg, dwords } => *o = Operand::Vector { reg: m.v(reg, dwords).ok_or(WHY)?, dwords },
                _ => {}
            }
            Ok(())
        };
        let mut fields = inst.fields.clone();
        match &mut fields {
            Fields::Sop { dst, src, .. } => {
                for o in dst.iter_mut().chain(src.iter_mut()) {
                    each(o)?;
                }
            }
            Fields::Sopp { .. } => {}
            Fields::Smem { data, base, soffset, .. } => {
                for o in data.iter_mut().chain([base, soffset]) {
                    each(o)?;
                }
            }
            Fields::Valu(v) => {
                for o in v.dst.iter_mut().chain(v.carry.iter_mut()).chain(v.src.iter_mut()) {
                    each(o)?;
                }
            }
            Fields::Ds { dst, addr, data, .. } => {
                for o in dst.iter_mut().chain(addr.iter_mut()).chain(data.iter_mut()) {
                    each(o)?;
                }
            }
            Fields::Buffer { data, addr, rsrc, soffset, .. } => {
                for o in data.iter_mut().chain([addr, rsrc, soffset]) {
                    each(o)?;
                }
            }
            Fields::Image { data, addr, rsrc, sampler, .. } => {
                for o in std::iter::once(data).chain(addr.iter_mut()).chain([rsrc]).chain(sampler.iter_mut()) {
                    each(o)?;
                }
            }
            Fields::Flat { dst, addr, data, saddr, .. } => {
                for o in dst.iter_mut().chain(addr.iter_mut()).chain(data.iter_mut()).chain(saddr.iter_mut()) {
                    each(o)?;
                }
            }
            Fields::Vintrp { .. } | Fields::Exp { .. } => return Err("an encoding the replay does not rename"),
        }
        let reg = |(r, v): &(Reg, Value)| m.reg(*r).map(|r| (r, *v)).ok_or(WHY);
        let reads = inst.reads.iter().map(reg).collect::<Result<Vec<_>, _>>()?;
        let writes = inst.writes.iter().map(reg).collect::<Result<Vec<_>, _>>()?;
        Ok(Inst { machine: inst.machine.clone(), fields, reads, writes })
    }

    /// A scalar code's field in a machine word: past the machine's codes, s0 stands for it (as
    /// `crate::ir`'s parked scalars), and the IR's fields hold the code.
    fn field(c: u8) -> u32 {
        if c >= PARKED { 0 } else { u32::from(c) }
    }

    fn scalar(code: u8) -> Operand {
        Operand::Scalar { code, dwords: 1 }
    }

    /// `s_mov_b32 s<dst>, s<src>`.
    fn smov(dst: u8, src: u8, offset: usize, vgprs: u16) -> Result<Inst, &'static str> {
        let mut inst = encoded(vec![0xBE80_0000 | field(dst) << 16 | 3 << 8 | field(src)], Encoding::Sop1, 3, "s_mov_b32", offset, false, vgprs)?;
        inst.fields = Fields::Sop { dst: Some(scalar(dst)), src: vec![scalar(src)], imm: None };
        inst.reads = vec![(Reg::S(src), crate::ir::NONE)];
        inst.writes = vec![(Reg::S(dst), crate::ir::NONE)];
        Ok(inst)
    }

    /// `s_cselect_b32 s<dst>, 1, 0`: SCC kept as a number.
    fn cselect(dst: u8, offset: usize, vgprs: u16) -> Result<Inst, &'static str> {
        let word = 0x8000_0000 | 10 << 23 | field(dst) << 16 | 128 << 8 | 129;
        let mut inst = encoded(vec![word], Encoding::Sop2, 10, "s_cselect_b32", offset, false, vgprs)?;
        inst.fields = Fields::Sop { dst: Some(scalar(dst)), src: vec![Operand::Const(129), Operand::Const(128)], imm: None };
        inst.reads = vec![(Reg::Scc, crate::ir::NONE)];
        inst.writes = vec![(Reg::S(dst), crate::ir::NONE)];
        Ok(inst)
    }

    /// `s_cmp_lg_u32 s<src>, 0`: SCC back from the number.
    fn cmp_lg(src: u8, offset: usize, vgprs: u16) -> Result<Inst, &'static str> {
        let word = 0xBF00_0000 | 7 << 16 | 128 << 8 | field(src);
        let mut inst = encoded(vec![word], Encoding::Sopc, 7, "s_cmp_lg_u32", offset, false, vgprs)?;
        inst.fields = Fields::Sop { dst: None, src: vec![scalar(src), Operand::Const(128)], imm: None };
        inst.reads = vec![(Reg::S(src), crate::ir::NONE)];
        inst.writes = vec![(Reg::Scc, crate::ir::NONE)];
        Ok(inst)
    }

    /// `v_mov_b32 v<dst>, <inline constant code>`.
    fn vmov(dst: u8, code: u32, offset: usize, vgprs: u16) -> Result<Inst, &'static str> {
        encoded(vec![0x7E00_0000 | u32::from(dst) << 17 | 1 << 9 | code], Encoding::Vop1, 1, "v_mov_b32", offset, false, vgprs)
    }

    pub(super) fn step(kind: Kind, ordinal: u32, regs: [u8; 3], offset: usize) -> Inst {
        Synthetic { kind, site: ordinal, spare: 0, fields: 0, load: None, regs: Some(regs) }.inst(offset, false)
    }

    /// Whether the shadow of the repair of register `r` of site `ordinal` is cleared after
    /// `inst`: a kept write of the register, but not one of its site's own steps (its query
    /// leaves the register, and the shadow says so), nor a repair's step (another's patch
    /// writes it only where that one's shadow is 1, where this one's is 0).
    pub(super) fn clears(inst: &Inst, ordinal: u32, r: Reg) -> bool {
        let synthetic = Synthetic::of(&inst.machine);
        let own = synthetic.is_some_and(|s| s.site == ordinal);
        let step = synthetic.is_some_and(|s| s.regs.is_some());
        !own && !step && inst.write(r).is_some()
    }

    /// The repairs of `plan` put into `blocks` (substituted, the walks' blocks not yet dropped);
    /// `pristine`, the blocks as decoded, whose walks the copies are made of.
    pub(super) fn insert(plan: &Plan, pristine: &[Block], blocks: &mut Vec<Block>, vgprs: u16) -> Result<(), &'static str> {
        const KEPT: &str = "a register the repair keeps without a place";
        for rep in &plan.repairs {
            let r = Reg::V(rep.reg);
            // The shadow: 0 at the start; 0 after each kept write of the register. (Not after
            // its site's own steps, nor after another repair's: a patch writes the register only
            // where that repair's shadow is 1, and the shadows of one register are 1 in no lane
            // together, each query clearing the others' as a kept write.)
            let start = blocks[0].offset;
            blocks[0].insts.insert(0, vmov(rep.shadow, 128, start, vgprs)?);
            for block in blocks.iter_mut() {
                let mut out = Vec::with_capacity(block.insts.len());
                for inst in std::mem::take(&mut block.insts) {
                    let clears = clears(&inst, rep.ordinal, r);
                    let offset = inst.machine.offset;
                    out.push(inst);
                    if clears {
                        out.push(vmov(rep.shadow, 128, offset, vgprs)?);
                    }
                }
                block.insts = out;
            }
            // E: its state kept (EXEC, each input), and the shadow 1 in E's lanes, which the
            // walk ran in: where the query leaves the register (a body's, at X', which no kept
            // write of the register comes before: `check_body`), and where a body's X' runs in
            // fewer lanes than E, the register as it was at E, which the copy gives back there
            // as the walk left it.
            let e = blocks.iter().position(|b| b.offset == rep.entry).ok_or("E")?;
            let at = blocks[e]
                .insts
                .iter()
                .position(|i| Synthetic::of(&i.machine).is_some_and(|s| s.site == rep.ordinal && matches!(s.kind, Kind::Query | Kind::Trace)))
                .ok_or("E's query")?;
            let mut keep = vec![smov(rep.exec_e, EXEC, rep.entry, vgprs)?];
            for &inp in &rep.inputs {
                match inp {
                    Input::S(c) => keep.push(smov(rep.kept.s(c, 1).ok_or(KEPT)?, c, rep.entry, vgprs)?),
                    Input::Root { reg, dwords, .. } => {
                        for q in 0..dwords {
                            let (to, from) = (rep.kept.s(reg + q, 1).ok_or(KEPT)?, rep.roots.s(reg + q, 1).ok_or(KEPT)?);
                            keep.push(smov(to, from, rep.entry, vgprs)?);
                        }
                    }
                    Input::V(v) => keep.push(step(Kind::Keep, rep.ordinal, [v, rep.kept.v(v, 1).ok_or(KEPT)?, 0], rep.entry)),
                }
            }
            let n = keep.len();
            let _ = blocks[e].insts.splice(at..at, keep);
            blocks[e].insts.insert(at + n + 1, vmov(rep.shadow, 129, rep.entry, vgprs)?);
            // Each root load again, into registers of the repair's, before the constant that
            // stands for it.
            for &inp in &rep.inputs {
                let Input::Root { load, reg, dwords } = inp else { continue };
                let orig = pristine.iter().flat_map(|b| &b.insts).find(|i| i.machine.offset == load).ok_or("a root load")?;
                let tmp = rep.roots.s(reg, dwords).ok_or(KEPT)?;
                let mut dup = orig.clone();
                let Fields::Smem { data: Some(Operand::Scalar { code, .. }), .. } = &mut dup.fields else { return Err("a root load") };
                *code = tmp;
                for w in &mut dup.writes {
                    if let Reg::S(c) = w.0 {
                        w.0 = Reg::S(c - reg + tmp);
                    }
                }
                let mut put = 0;
                for block in blocks.iter_mut() {
                    let mut j = 0;
                    while j < block.insts.len() {
                        if block.insts[j].machine.offset == load && Synthetic::of(&block.insts[j].machine).is_none() {
                            block.insts.insert(j, dup.clone());
                            put += 1;
                            j += 1;
                        }
                        j += 1;
                    }
                }
                // (a root load not kept where it was would leave its kept registers unwritten)
                if put == 0 {
                    return Err("a root load whose place the substitution left");
                }
            }
            // At each read: ask; where some lane the read takes is stale, the copy, then the
            // stale lanes patched.
            let walk_blocks: Vec<usize> = (0..pristine.len()).filter(|&b| rep.walk[b]).collect();
            for rd in &rep.reads {
                let found: Vec<(usize, usize)> = blocks
                    .iter()
                    .enumerate()
                    .flat_map(|(b, block)| {
                        block.insts.iter().enumerate().filter(|(_, i)| i.machine.offset == rd.offset && i.name() == rd.name).map(move |(i, _)| (b, i))
                    })
                    .collect();
                let [(bq, iq)] = found[..] else { return Err("a read to repair not in one place") };
                let o = rd.offset;
                let base = blocks.len();
                let (pro, epi, post) = (base, base + 1 + walk_blocks.len(), base + 2 + walk_blocks.len());
                let map = |b: usize| -> Result<usize, &'static str> {
                    if b == rep.x {
                        Ok(epi)
                    } else {
                        walk_blocks.binary_search(&b).map(|j| base + 1 + j).map_err(|_| "an edge out of the walk")
                    }
                };
                let tail = blocks[bq].insts.split_off(iq);
                let exit = blocks[bq].exit;
                if let Some(s) = rep.scc_save {
                    blocks[bq].insts.push(cselect(s, o, vgprs)?);
                }
                let scope = u8::from(rd.scope == Scope::Wave);
                blocks[bq].insts.push(step(Kind::Need, rep.ordinal, [rep.shadow, scope, 0], o));
                blocks[bq].insts.push(encoded(vec![0xBF84_0000], Encoding::Sopp, 4, "s_cbranch_scc0", o, false, vgprs)?);
                blocks[bq].exit = Exit::Branch { taken: post, not_taken: pro };
                let block = |insts: Vec<Inst>, exit: Exit| Block { offset: o, preds: Vec::new(), phis: Vec::new(), insts, exit };
                let mut into = vec![smov(rep.exec_save, EXEC, o, vgprs)?];
                for &(c, s) in &rep.saves {
                    into.push(smov(s, c, o, vgprs)?);
                }
                into.push(smov(EXEC, rep.exec_e, o, vgprs)?);
                for &inp in &rep.inputs {
                    match inp {
                        Input::S(c) => into.push(smov(rep.work.s(c, 1).ok_or(KEPT)?, rep.kept.s(c, 1).ok_or(KEPT)?, o, vgprs)?),
                        Input::Root { reg, dwords, .. } => {
                            for q in 0..dwords {
                                into.push(smov(rep.work.s(reg + q, 1).ok_or(KEPT)?, rep.kept.s(reg + q, 1).ok_or(KEPT)?, o, vgprs)?);
                            }
                        }
                        Input::V(v) => into.push(step(Kind::Keep, rep.ordinal, [rep.kept.v(v, 1).ok_or(KEPT)?, rep.work.v(v, 1).ok_or(KEPT)?, 0], o)),
                    }
                }
                blocks.push(block(into, Exit::Jump(map(rep.e)?)));
                for &b in &walk_blocks {
                    let src = &pristine[b];
                    let insts = src.insts.iter().map(|i| renamed(i, &rep.work)).collect::<Result<Vec<_>, _>>()?;
                    let exit = match src.exit {
                        Exit::Jump(t) => Exit::Jump(map(t)?),
                        Exit::Branch { taken, not_taken } => Exit::Branch { taken: map(taken)?, not_taken: map(not_taken)? },
                        Exit::End | Exit::Indirect => return Err("a walk that leaves the program"),
                    };
                    blocks.push(Block { offset: src.offset, preds: Vec::new(), phis: Vec::new(), insts, exit });
                }
                let mut out = vec![smov(EXEC, rep.exec_save, o, vgprs)?];
                for &(c, s) in &rep.saves {
                    out.push(smov(c, s, o, vgprs)?);
                }
                out.push(step(Kind::Patch, rep.ordinal, [rep.reg, rep.work.v(rep.reg, 1).ok_or(KEPT)?, rep.shadow], o));
                blocks.push(block(out, Exit::Jump(post)));
                let mut back = Vec::new();
                if let Some(s) = rep.scc_save {
                    back.push(cmp_lg(s, o, vgprs)?);
                }
                back.extend(tail);
                blocks.push(block(back, exit));
            }
        }
        Ok(())
    }
}
//~ end
