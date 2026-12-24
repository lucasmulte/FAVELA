//! FAVELA (22/12, s28-demora): [`EARLY`], reads taken up out of the branches that hold them back
//! ([`Module::early_reads`], `LARP_EARLY_READS`). Licensed under GPL-3.0-or-later (see LICENSE).
//!
//! A small dispatch leaves the card almost empty: its time is one group's, from the first
//! instruction to the last, and much of that is reads waited for one after another. Some wait
//! for each other's data. Others stand in a row only because the code has a branch between
//! them: a wave starts the reads of a block when it gets there, and it gets there when the
//! branch above has its condition, itself often made of a read. Such a read goes up here, with
//! the arithmetic of its address, to the first block where it starts well sooner, and is on its
//! way while the branch still waits. (A mesh group is nearly as alone, its outputs leave room for
//! few at a time: `LARP_EARLY_READS_MESH`.)
//!
//! Exact by construction:
//! - Only reads through read-only views move, and none past a store, an atomic or a barrier
//!   that may change what it reads (in a program that stores to no buffer nothing changes one,
//!   [`FIXED`]'s rule; a read of a texture passes no store at all).
//! - Read `i` of block `b` goes up to block `d` when every lane that runs `d` goes on to run `b`
//!   before it leaves the program or runs `d` again ([`Walk::runs_next`]; that `b` post-dominates
//!   `d` is not enough, a loop's `continue` may leave `b` out this time round): the same reads,
//!   sooner.
//! - With [`EARLY_UNIFORM`] a read of a branch that may not be taken goes up too (nothing looks at
//!   what it read then), if it is harmless: of a buffer, through a view of the heap (which its
//!   descriptor bounds; never a root view, which nothing does) that the same lane reads for
//!   certain in another place, so that no view is read which the program as made would not
//!   read; at a whole dword, under the bound the lowering keeps every offset below; and at one
//!   place for the whole group. [`EARLY_LANES`] does without that last condition.
//! - The lanes of the new block may be more than those of the old, so a view picked by an index
//!   without the non-uniform mark moves only if the index is one for the group ([`Walk::one`]).
//! - What goes up with a read computes the same bits wherever it runs: integer arithmetic
//!   that cannot trap, casts, comparisons and selects; handles and constant buffer rows where
//!   they are run anyway. No float arithmetic: an address has next to none, and left where it is
//!   nothing rests on what a driver makes of a product and a sum it finds in one block (it may
//!   fuse them only where they say `fast`, `LARP_FAST_MATH=3`).
//!
//! Where a read goes, and whether it is worth it, a rough clock says ([`Walk::block`]: a wave runs
//! its blocks in order and leaves one when the last of its instructions has its operands). Where
//! the clock is wrong the program loses time, never what it computes.

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use super::*;

/// The rough wait for a read's data, in cycles, as traced on the card this was made for:
/// through a view of the heap or the host's lists of view slots (the texture path), through
/// any other root view (global memory), and an atomic's.
const FAR: u32 = 351;
const NEAR: u32 = 154;
const ATOMIC: u32 = 500;
/// The fewest cycles sooner that a read goes up for.
const WORTH: u32 = 100;
/// The most dwords read early that wait for their use in one block (each holds a register).
const HELD_MOST: u32 = 64;
/// The most instructions of its address that go up with a read.
const CHAIN_MOST: usize = 64;
/// The bounds the lowering keeps a raw read's byte offset and a typed read's element under
/// (`Shader::op_inner`): past them the access is not bounded on every host.
const OFFSET_MOST: u32 = 0x7fff_ffc0;
const ELEMENT_MOST: u32 = 0x07ff_ffff;

/// What [`Module::early_reads`] did since the process started, in the translations made in this
/// run: programs changed, reads that went up and are made anyway, reads that went up out of a
/// branch that may not be taken, and instructions of their addresses that went with them.
static DONE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

#[cfg(test)]
thread_local! {
    /// [`DONE`] of this thread alone (the tests run side by side).
    static TEST_DONE: std::cell::Cell<[u64; 4]> = const { std::cell::Cell::new([0; 4]) };
}

/// See [`DONE`].
pub(crate) fn early_done() -> [u64; 4] {
    std::array::from_fn(|n| DONE[n].load(Relaxed))
}

/// [`early_done`] of this thread alone.
#[cfg(test)]
pub(crate) fn thread_early_done() -> [u64; 4] {
    TEST_DONE.with(std::cell::Cell::get)
}

/// A function's name without the `dx.op.` it starts with.
fn short(name: &str) -> &str {
    name.strip_prefix("dx.op.").unwrap_or(name)
}

/// What an instruction, or the code of a block, keeps from going up past it: reads of buffers,
/// reads of textures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Stops {
    buffers: bool,
    textures: bool,
}

impl Stops {
    fn add(&mut self, other: Stops) {
        self.buffers |= other.buffers;
        self.textures |= other.textures;
    }

    /// Whether `read` may not pass.
    fn hold(self, read: &Read) -> bool {
        if read.texture { self.textures } else { self.buffers }
    }
}

/// Where a handle's descriptor is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A register of the root signature, of this class (0: a read-only view).
    Register(u64),
    /// The heap: the index, and whether it is marked as one that may differ between lanes.
    Heap(V, bool),
}

/// A read that may go up ([`Module::early_read`]).
#[derive(Debug, Clone, Copy)]
struct Read {
    texture: bool,
    place: Place,
    /// The properties its view is annotated with (a constant: the kind, the format, the stride).
    props: V,
    sampler: Option<Place>,
}

/// The way from a block to one it dominates ([`Walk::between`]).
struct Between {
    /// Every block a value made in the first is kept in until the other uses it, the first among
    /// them, and the other only where a way goes round through it again.
    blocks: Vec<usize>,
    /// What the code of those blocks but the first stops.
    stops: Stops,
}

impl Module {
    /// [`EARLY`], [`EARLY_UNIFORM`] and [`EARLY_LANES`]: takes reads up out of the branches that
    /// hold them back (see the module's documentation). Returns how many went.
    pub(super) fn early_reads(&mut self, passes: u32) -> usize {
        if self.blocks.len() < 2 {
            return 0;
        }
        let (bodies, [anyway, guessed, with]) = {
            let mut walk = Walk::new(self, passes);
            walk.run();
            (walk.bodies(), walk.done)
        };
        if anyway + guessed == 0 {
            return 0;
        }
        for (b, body) in bodies {
            self.blocks[b].body = body;
        }
        let made = [1, anyway, guessed, with];
        for (total, n) in DONE.iter().zip(made) {
            total.fetch_add(n, Relaxed);
        }
        #[cfg(test)]
        TEST_DONE.with(|t| {
            let before = t.get();
            t.set(std::array::from_fn(|n| before[n] + made[n]));
        });
        (anyway + guessed) as usize
    }

    /// Where the descriptor of handle `h` is and the properties it is annotated with, of a
    /// handle as the lowering makes them: `annotateHandle` of a handle from the heap or a
    /// register.
    fn handle_place(&self, h: V) -> Option<(Place, V)> {
        let Some(("dx.op.annotateHandle", annotated)) = self.call_of(h) else {
            return None;
        };
        let props = *annotated.get(2)?;
        let place = match self.annotated_call(h)? {
            ("dx.op.createHandleFromHeap", made) => {
                let (_, own) = self.int_k(*made.get(3)?)?;
                Place::Heap(*made.get(1)?, own != 0)
            }
            ("dx.op.createHandleFromBinding", made) => Place::Register(self.field(*made.get(1)?, 3)?),
            _ => return None,
        };
        Some((place, props))
    }

    /// Integer field `n` of the constant struct `v`.
    fn field(&self, v: V, n: usize) -> Option<u64> {
        let V::Const(at) = v else { return None };
        let Const::Aggregate(fields) = &self.consts[at as usize].1 else {
            return None;
        };
        match self.consts[*fields.get(n)? as usize].1 {
            Const::Int(x) => Some(x as u64 & 0xffff_ffff),
            _ => None,
        }
    }

    /// The read `i` makes, if it is one that may go up: of a buffer or a texture through a
    /// read-only view, at a place and level its operands give (no derivatives of its own).
    fn early_read(&self, i: u32) -> Option<Read> {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        let name = short(&self.funcs[*f as usize].name);
        let starts = |all: &[&str]| all.iter().any(|&s| name.starts_with(s));
        let buffer = starts(&["rawBufferLoad.", "bufferLoad."]);
        let sampled = starts(&[
            "sampleLevel.",
            "sampleGrad.",
            "sampleCmpLevelZero.",
            "textureGather.",
            "textureGatherCmp.",
        ]);
        if !buffer && !sampled && !starts(&["textureLoad."]) {
            return None;
        }
        let (place, props) = self.handle_place(*args.get(1)?)?;
        // (bit 12 of the properties: a writable view)
        if matches!(place, Place::Register(class) if class != 0) || self.field(props, 0)? & 0x1000 != 0 {
            return None;
        }
        let sampler = if sampled { Some(self.handle_place(*args.get(2)?)?.0) } else { None };
        Some(Read { texture: !buffer, place, props, sampler })
    }

    /// The rough wait for the result of instruction `i`: [`FAR`], [`NEAR`], [`ATOMIC`] or none.
    fn read_wait(&self, i: u32) -> u32 {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return 0;
        };
        let name = short(&self.funcs[*f as usize].name);
        let starts = |all: &[&str]| all.iter().any(|&s| name.starts_with(s));
        if starts(&["rawBufferLoad", "bufferLoad"]) {
            let heap = args
                .get(1)
                .and_then(|&h| self.annotated_call(h))
                .is_some_and(|(made, _)| made == "dx.op.createHandleFromHeap");
            if heap || self.host_slot_read(i, &[SLOT_TABLES]) { FAR } else { NEAR }
        } else if starts(&["textureLoad", "sample", "textureGather", "getDimensions", "calculateLOD"]) {
            FAR
        } else if starts(&["atomic"]) {
            ATOMIC
        } else {
            0
        }
    }

    /// Whether `i` is a call that computes on its operands and nothing else (a derivative reads
    /// other lanes).
    fn plain_call(&self, i: u32) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let func = &self.funcs[*f as usize];
        let name = short(&func.name);
        let derivative = name.starts_with("unary.")
            && args.first().and_then(|&op| self.int_k(op)).is_none_or(|(_, op)| (83..=86).contains(&op));
        effect(func) == Effect::Pure && Self::is_speculatable_pure_call(name) && !derivative
    }

    /// Whether a buffer read with operands `args` touches nothing but its view whatever the
    /// address turns out to be, the view being a bounded one: a whole dword, under the
    /// lowering's bound ([`OFFSET_MOST`], [`ELEMENT_MOST`]).
    fn harmless_place(&self, args: &[V]) -> bool {
        let (Some(&at), Some(&within)) = (args.get(2), args.get(3)) else {
            return false;
        };
        let most = |k: u32| self.known_u32_max(at, 16) <= k;
        match args.len() {
            // bufferLoad(68, view, element, unused)
            4 => most(ELEMENT_MOST),
            // rawBufferLoad(139, view, byte or record, byte of the record or unused, mask, align)
            6 => {
                let bytes = if self.is_undef(within) { at } else { within };
                most(OFFSET_MOST)
                    && self.int_k(args[5]).is_some_and(|(_, align)| align <= 4)
                    && self.whole_dwords(bytes, 12)
            }
            _ => false,
        }
    }

    /// Whether the byte offset `v` is a multiple of 4: [`Module::known_align`], and through what
    /// else the lowering makes offsets of (a value read back as an integer, the host's shifts of
    /// its raw views).
    fn whole_dwords(&self, v: V, depth: u32) -> bool {
        if self.known_align(v, 4) >= 4 {
            return true;
        }
        let (V::Inst(i), Some(next)) = (v, depth.checked_sub(1)) else {
            return false;
        };
        let both = |a: V, b: V| self.whole_dwords(a, next) && self.whole_dwords(b, next);
        match &self.insts[i as usize].op {
            Op::Cast(Cast::Bitcast, x) => self.whole_dwords(*x, next),
            // (0, 4, 8 or 12: `SLOT_SHIFTS`)
            Op::Extract(V::Inst(read), _) => self.host_slot_read(*read, &[SLOT_SHIFTS]),
            Op::Select(_, a, b) | Op::Bin(Bin::Add | Bin::Sub | Bin::Or | Bin::Xor, a, b) => both(*a, *b),
            Op::Bin(Bin::And, a, b) => self.whole_dwords(*a, next) || self.whole_dwords(*b, next),
            // (UMax, UMin)
            Op::Call(f, args)
                if self.funcs[*f as usize].name == "dx.op.binary.i32"
                    && args.len() == 3
                    && matches!(self.int_k(args[0]), Some((_, 39 | 40))) =>
            {
                both(args[1], args[2])
            }
            _ => false,
        }
    }
}

/// One walk over a program: what is known of it as made, where its instructions are as the
/// reads go up, and the clock.
struct Walk<'a> {
    m: &'a Module,
    passes: u32,
    effects: Vec<Effect>,
    tree: Tree,
    /// Whether the program stores to a buffer.
    stores: bool,
    /// Per block: its place in the tree's order.
    number: Vec<usize>,
    /// Per block: the headers of the loops it is in.
    loops: Vec<Vec<usize>>,
    /// Per block: what its code stops.
    stops: Vec<Stops>,
    /// Per instruction: the block it is in now, and its place in the order of the program as made.
    home: Vec<usize>,
    nth: Vec<usize>,
    /// Per instruction: the first one that computes the same value ([`Walk::numbered`]).
    same: Vec<V>,
    /// Per instruction: whether it has one value for the whole group, whenever it is run.
    one: Vec<bool>,
    /// Per instruction: the parts of its result that something takes.
    taken: Vec<u32>,
    /// The blocks that read a buffer view of the heap, by its index (the first one like it) and
    /// its properties.
    viewed_in: HashMap<(V, V), Vec<usize>>,
    /// The clock: when an instruction's result is there, when a block starts and when its last
    /// instruction has its operands.
    ready: Vec<u32>,
    start: Vec<u32>,
    end: Vec<u32>,
    /// Per block: the dwords read early that wait there for their use.
    held: Vec<u32>,
    /// The ways to the block at hand, by the block they start from.
    between: HashMap<usize, Rc<Between>>,
    /// What [`Walk::runs_next`] and [`Walk::reads_view`] found.
    next: HashMap<(usize, usize), bool>,
    sure_view: HashMap<(V, V, usize), bool>,
    /// The instructions that went up, in turn (one may go twice).
    went: Vec<u32>,
    /// Reads made anyway, reads of branches that may not be taken, and what went with them.
    done: [u64; 3],
}

impl<'a> Walk<'a> {
    fn new(m: &'a Module, passes: u32) -> Self {
        let (blocks, insts) = (m.blocks.len(), m.insts.len());
        let tree = m.dominator_tree();
        let mut number = vec![usize::MAX; blocks];
        for (n, &b) in tree.order.iter().enumerate() {
            number[b] = n;
        }
        let mut walk = Walk {
            m,
            passes,
            effects: m.effects(),
            tree,
            stores: m.stores_to_buffers(),
            number,
            loops: vec![Vec::new(); blocks],
            stops: vec![Stops::default(); blocks],
            home: vec![usize::MAX; insts],
            nth: vec![0; insts],
            same: (0..insts as u32).map(V::Inst).collect(),
            one: vec![false; insts],
            taken: vec![0; insts],
            viewed_in: HashMap::new(),
            ready: vec![0; insts],
            start: vec![0; blocks],
            end: vec![0; blocks],
            held: vec![0; blocks],
            between: HashMap::new(),
            next: HashMap::new(),
            sure_view: HashMap::new(),
            went: Vec::new(),
            done: [0; 3],
        };
        walk.note_loops();
        walk.note_code();
        walk
    }

    /// The natural loops each block is in.
    fn note_loops(&mut self) {
        let m = self.m;
        let mut bodies: BTreeMap<usize, Vec<bool>> = BTreeMap::new();
        for &tail in &self.tree.order {
            for &header in successors(m.blocks[tail].term).iter() {
                if !dominates(&self.tree.idom, header, tail) {
                    continue;
                }
                let body = bodies.entry(header).or_insert_with(|| vec![false; m.blocks.len()]);
                body[header] = true;
                let mut stack = vec![tail];
                while let Some(b) = stack.pop() {
                    if !std::mem::replace(&mut body[b], true) {
                        stack.extend(self.tree.preds[b].iter().copied());
                    }
                }
            }
        }
        for (header, body) in bodies {
            for (b, _) in body.iter().enumerate().filter(|x| *x.1) {
                self.loops[b].push(header);
            }
        }
    }

    /// Everything a walk notes of the program as made, block after block: what an operand is
    /// has been noted before the instruction that takes it (but a join's).
    fn note_code(&mut self) {
        let m = self.m;
        let mut first: HashMap<Key, V> = HashMap::new();
        let mut nth = 0;
        for n in 0..self.tree.order.len() {
            let b = self.tree.order[n];
            for &i in m.blocks[b].phis.iter().chain(&m.blocks[b].body) {
                let at = i as usize;
                self.home[at] = b;
                self.nth[at] = nth;
                nth += 1;
                if let Op::Extract(V::Inst(from), part) = m.insts[at].op {
                    self.taken[from as usize] |= 1 << part.min(31);
                }
                let stops = self.stops_of(i);
                self.stops[b].add(stops);
                self.one[at] = self.is_one(i);
                if (m.class(&self.effects, i) == Effect::Pure || m.host_table_read(i))
                    && let Some(key) = self.numbered(i)
                {
                    self.same[at] = *first.entry(key).or_insert(V::Inst(i));
                }
                if let Some(read) = m.early_read(i)
                    && !read.texture
                    && let Place::Heap(index, _) = read.place
                {
                    let view = (self.first_like(index), read.props);
                    let blocks = self.viewed_in.entry(view).or_default();
                    if blocks.last() != Some(&b) {
                        blocks.push(b);
                    }
                }
            }
        }
    }

    fn first_like(&self, v: V) -> V {
        match v {
            V::Inst(i) => self.same[i as usize],
            _ => v,
        }
    }

    /// Whether `v` has one value for the whole group ([`Walk::one`]).
    fn one_value(&self, v: V) -> bool {
        match v {
            V::Inst(i) => self.one[i as usize],
            _ => true,
        }
    }

    /// [`Module::key`] of `i` with each operand as the first instruction like it: two
    /// instructions with one key compute the same value, wherever they are, if the joins and
    /// reads they are made of are the same.
    fn numbered(&self, i: u32) -> Option<Key> {
        let like = |v: V| self.first_like(v);
        Some(match self.m.key(i)? {
            Key::Bin(op, flags, a, b) => {
                let (a, b) = (like(a), like(b));
                // (whichever way round, as `key` has the operands it was given)
                let turns = self.m.int_bits(self.m.insts[i as usize].ty).is_some()
                    && [Bin::Add, Bin::Mul, Bin::And, Bin::Or, Bin::Xor].iter().any(|&x| x as u8 == op);
                if turns && b < a { Key::Bin(op, flags, b, a) } else { Key::Bin(op, flags, a, b) }
            }
            Key::Cast(op, ty, v) => Key::Cast(op, ty, like(v)),
            Key::Cmp(p, a, b) => Key::Cmp(p, like(a), like(b)),
            Key::Select(c, t, f) => Key::Select(like(c), like(t), like(f)),
            Key::Extract(v, n) => Key::Extract(like(v), n),
            Key::Call(f, args) => Key::Call(f, args.into_iter().map(like).collect()),
            Key::Gep(ty, p, at) => Key::Gep(ty, like(p), at.into_iter().map(like).collect()),
            Key::Load(p) => Key::Load(like(p)),
        })
    }

    /// Whether `i` gives one value in every lane of the group, whenever each runs it: made of
    /// constants, the group's number, constant buffers and buffers the program cannot change, by
    /// arithmetic. Not a join (it says which way a lane came) nor a lane operation (which lanes
    /// were there).
    fn is_one(&self, i: u32) -> bool {
        let m = self.m;
        let mut one = true;
        for_each_operand(&m.insts[i as usize].op, |v| one &= self.one_value(v));
        one && match &m.insts[i as usize].op {
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, _) => {
                let name = short(&m.funcs[*f as usize].name);
                name.starts_with("groupId.")
                    || name.starts_with("cbufferLoadLegacy")
                    || matches!(name, "createHandleFromHeap" | "createHandleFromBinding" | "annotateHandle")
                    || m.plain_call(i)
                    || (m.fixed_read(i, !self.stores) && m.early_read(i).is_some())
            }
            _ => false,
        }
    }

    /// What instruction `i` stops: a store, an atomic, a barrier or a call with an effect this
    /// does not know every read of a texture, and every read of a buffer in a program that
    /// stores to one. (A texture store changes no buffer, a ray query nothing a view shows, and
    /// group memory is in no view.)
    fn stops_of(&self, i: u32) -> Stops {
        let Op::Call(f, _) = &self.m.insts[i as usize].op else {
            return Stops::default();
        };
        let name = short(&self.m.funcs[*f as usize].name);
        if self.effects[*f as usize] != Effect::Writes
            || name.starts_with("rayQuery_")
            || name == "allocateRayQuery"
        {
            return Stops::default();
        }
        Stops {
            buffers: self.stores && !name.starts_with("textureStore"),
            textures: true,
        }
    }

    /// The way from block `d` to the block at hand, `b`, which it dominates.
    fn between(&mut self, d: usize, b: usize) -> Rc<Between> {
        if let Some(way) = self.between.get(&d) {
            return Rc::clone(way);
        }
        let mut seen = vec![false; self.m.blocks.len()];
        seen[d] = true;
        let mut way = Between { blocks: vec![d], stops: Stops::default() };
        let mut stack = self.tree.preds[b].clone();
        while let Some(x) = stack.pop() {
            if std::mem::replace(&mut seen[x], true) {
                continue;
            }
            way.blocks.push(x);
            way.stops.add(self.stops[x]);
            stack.extend(self.tree.preds[x].iter().copied());
        }
        let way = Rc::new(way);
        self.between.insert(d, Rc::clone(&way));
        way
    }

    /// Whether every way on from block `d` comes to a `goal` before it leaves the program or
    /// comes back to `d`.
    fn leads(&self, d: usize, goal: impl Fn(usize) -> bool) -> bool {
        let mut stack = successors(self.m.blocks[d].term).to_vec();
        if stack.is_empty() {
            return false;
        }
        let mut seen = vec![false; self.m.blocks.len()];
        while let Some(x) = stack.pop() {
            if goal(x) || std::mem::replace(&mut seen[x], true) {
                continue;
            }
            let next = successors(self.m.blocks[x].term);
            if x == d || next.is_empty() {
                return false;
            }
            stack.extend(next.iter().copied());
        }
        true
    }

    /// Whether every lane that runs `d` runs `b`, which `d` dominates, before it leaves the
    /// program or runs `d` again.
    fn runs_next(&mut self, d: usize, b: usize) -> bool {
        if let Some(&runs) = self.next.get(&(d, b)) {
            return runs;
        }
        let runs = self.leads(d, |x| x == b);
        self.next.insert((d, b), runs);
        runs
    }

    /// Whether every lane that runs `d` reads the buffer view of the heap at `index`, of the
    /// properties `props`, somewhere: above `d` or in it, or on every way on from it. (Only in
    /// blocks above `d` or below it in the tree, where the index is still the one it is at `d`.)
    fn reads_view(&mut self, d: usize, index: V, props: V) -> bool {
        let index = self.first_like(index);
        if let Some(&sure) = self.sure_view.get(&(index, props, d)) {
            return sure;
        }
        let idom = &self.tree.idom;
        let sure = self.viewed_in.get(&(index, props)).is_some_and(|blocks| {
            blocks.iter().any(|&a| dominates(idom, a, d))
                || self.leads(d, |x| blocks.contains(&x) && dominates(idom, d, x))
        });
        self.sure_view.insert((index, props, d), sure);
        sure
    }

    /// Whether more lanes than now may take the descriptor at `place`.
    fn one_place(&self, place: Place) -> bool {
        match place {
            Place::Register(_) => true,
            Place::Heap(index, own) => own || self.one_value(index),
        }
    }

    /// Whether read `i` may be made by lanes that may never come to its block, its view read by
    /// them anyway ([`Walk::reads_view`]): see the module's documentation.
    fn harmless(&self, i: u32, read: &Read) -> bool {
        let Op::Call(_, args) = &self.m.insts[i as usize].op else {
            return false;
        };
        self.passes & EARLY_UNIFORM != 0
            && !read.texture
            && matches!(read.place, Place::Heap(..))
            && (self.passes & EARLY_LANES != 0 || args[2..].iter().all(|&a| self.one_value(a)))
            && self.m.harmless_place(args)
    }

    /// Whether instruction `j` may go up with a read of its result. `sure`: the lanes of the new
    /// block run it anyway; `own`: it is the handle of the read itself.
    fn may_go(&self, j: u32, sure: bool, own: bool) -> bool {
        let m = self.m;
        let inst = &m.insts[j as usize];
        let integer = m.int_bits(inst.ty).is_some();
        match &inst.op {
            Op::Bin(op, ..) => integer && !matches!(op, Bin::UDiv | Bin::URem | Bin::SDiv),
            Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, args) => match short(&m.funcs[*f as usize].name) {
                "createHandleFromHeap" | "createHandleFromBinding" | "annotateHandle" => sure || own,
                name if name.starts_with("cbufferLoadLegacy") => {
                    let Some(&h) = args.get(1) else { return false };
                    // Of the host's own buffers, always bound, at a place inside them; or a row
                    // read anyway.
                    let host = m.cbv_binding_space(h) == Some(USER_DATA_SPACE) || m.list_block_handle(h);
                    (host && args.get(2).is_some_and(|&row| m.int_k(row).is_some()))
                        || (sure && m.handle_place(h).is_some_and(|(place, _)| self.one_place(place)))
                }
                _ => integer && m.plain_call(j),
            },
            _ => false,
        }
    }

    /// What must go up to `d` with read `i` for its operands to be there, and when what that is
    /// made of is ready. `None` if some of it may not go.
    fn chain(&self, i: u32, d: usize, sure: bool) -> Option<(Vec<u32>, u32)> {
        let m = self.m;
        let Op::Call(_, args) = &m.insts[i as usize].op else {
            return None;
        };
        let handle = *args.get(1)?;
        let made = m.call_of(handle).and_then(|(_, annotated)| annotated.get(1).copied());
        let (mut with, mut ready) = (Vec::new(), 0u32);
        let mut seen = HashSet::new();
        let mut stack = args.clone();
        while let Some(v) = stack.pop() {
            let V::Inst(j) = v else { continue };
            if !seen.insert(j) {
                continue;
            }
            if dominates(&self.tree.idom, self.home[j as usize], d) {
                ready = ready.max(self.ready[j as usize]);
                continue;
            }
            let own = v == handle || Some(v) == made;
            if with.len() == CHAIN_MOST || !self.may_go(j, sure, own) {
                return None;
            }
            with.push(j);
            for_each_operand(&m.insts[j as usize].op, |v| stack.push(v));
        }
        Some((with, ready))
    }

    /// Takes read `i` of block `b` up to the first block above that will do, if one will.
    /// `passed`: what the code before it in `b` stops; `now`: when it starts where it is.
    fn take_up(&mut self, i: u32, b: usize, above: &[usize], passed: Stops, now: u32) -> bool {
        let Some(read) = self.m.early_read(i) else {
            return false;
        };
        if passed.hold(&read) || !self.one_place(read.place) || !read.sampler.is_none_or(|s| self.one_place(s)) {
            return false;
        }
        let width = self.taken[i as usize].count_ones().max(1);
        let mut harmless = None;
        for &d in above {
            if now < self.start[d] + WORTH {
                // (and no block further down starts sooner)
                break;
            }
            // Not into a loop it is not in: it would be read every time round.
            if !self.loops[d].iter().all(|h| self.loops[b].contains(h)) {
                continue;
            }
            let way = self.between(d, b);
            if way.stops.hold(&read) {
                continue;
            }
            let sure = self.runs_next(d, b);
            if !sure {
                let Place::Heap(index, _) = read.place else { continue };
                let harmless = *harmless.get_or_insert_with(|| self.harmless(i, &read));
                if !harmless || !self.reads_view(d, index, read.props) {
                    continue;
                }
            }
            let Some((with, ready)) = self.chain(i, d, sure) else {
                continue;
            };
            let then = ready.max(self.start[d]);
            // Not where the block would wait for the read's operands, longer than it does.
            if ready > self.end[d] || now < then + WORTH {
                continue;
            }
            if way.blocks.iter().any(|&x| self.held[x] + width > HELD_MOST) {
                continue;
            }
            for &x in &way.blocks {
                self.held[x] += width;
            }
            for &j in &with {
                self.home[j as usize] = d;
                self.ready[j as usize] = then;
            }
            self.home[i as usize] = d;
            self.ready[i as usize] = then + self.m.read_wait(i);
            self.done[usize::from(!sure)] += 1;
            self.done[2] += with.len() as u64;
            self.went.extend(with);
            self.went.push(i);
            return true;
        }
        false
    }

    /// When the operands of `i` are there.
    fn operands_ready(&self, i: u32) -> u32 {
        let mut ready = 0u32;
        for_each_operand(&self.m.insts[i as usize].op, |v| {
            if let V::Inst(o) = v {
                ready = ready.max(self.ready[o as usize]);
            }
        });
        ready
    }

    /// Runs the clock through block `b`: it starts when the blocks before it have ended, each of
    /// its instructions when its operands are there, and it ends when the last has started (its
    /// branch too). Its reads that would start well sooner above go up ([`Walk::take_up`]).
    fn block(&mut self, b: usize) {
        let m = self.m;
        let start = self.tree.preds[b]
            .iter()
            .filter(|&&p| self.number[p] < self.number[b])
            .map(|&p| self.end[p])
            .max()
            .unwrap_or(0);
        self.start[b] = start;
        self.between.clear();
        let mut above = Vec::new();
        let mut x = b;
        while x != 0 {
            x = self.tree.idom[x];
            above.push(x);
        }
        above.reverse();
        for &p in &m.blocks[b].phis {
            self.ready[p as usize] = self.operands_ready(p).max(start);
        }
        let mut end = start;
        let mut passed = Stops::default();
        for &i in &m.blocks[b].body {
            if self.home[i as usize] != b {
                // It went up with a read.
                continue;
            }
            let now = self.operands_ready(i).max(start);
            if self.take_up(i, b, &above, passed, now) {
                continue;
            }
            passed.add(self.stops_of(i));
            self.ready[i as usize] = now + m.read_wait(i);
            end = end.max(now);
        }
        if let Some(Term::CondBr(V::Inst(c), ..)) = m.blocks[b].term {
            end = end.max(self.ready[c as usize]);
        }
        self.end[b] = end;
    }

    fn run(&mut self) {
        for n in 0..self.tree.order.len() {
            self.block(self.tree.order[n]);
        }
    }

    /// The code of every block that changes: without what went up out of it, and with what came,
    /// each instruction at the first place past what it is made of and, a read, past what it may
    /// not pass.
    fn bodies(&self) -> Vec<(usize, Vec<u32>)> {
        let m = self.m;
        let mut came: Vec<Vec<u32>> = vec![Vec::new(); m.blocks.len()];
        let mut seen = HashSet::new();
        for &i in &self.went {
            if seen.insert(i) {
                came[self.home[i as usize]].push(i);
            }
        }
        // Per instruction of the block at hand: how many of those that were in it are before it.
        let mut after = vec![0usize; m.insts.len()];
        let mut out = Vec::new();
        for &b in &self.tree.order {
            let old = &m.blocks[b].body;
            let body: Vec<u32> = old.iter().copied().filter(|&i| self.home[i as usize] == b).collect();
            let mut news = std::mem::take(&mut came[b]);
            if news.is_empty() && body.len() == old.len() {
                continue;
            }
            // (in the order of the program as made, what one is made of comes before it)
            news.sort_unstable_by_key(|&i| self.nth[i as usize]);
            let (mut buffers, mut textures) = (0usize, 0usize);
            for (n, &i) in body.iter().enumerate() {
                after[i as usize] = n + 1;
                let stops = self.stops_of(i);
                if stops.buffers {
                    buffers = n + 1;
                }
                if stops.textures {
                    textures = n + 1;
                }
            }
            for &i in &news {
                let mut at = match m.early_read(i) {
                    Some(read) if read.texture => textures,
                    Some(_) => buffers,
                    None => 0,
                };
                for_each_operand(&m.insts[i as usize].op, |v| {
                    if let V::Inst(o) = v
                        && self.home[o as usize] == b
                    {
                        at = at.max(after[o as usize]);
                    }
                });
                after[i as usize] = at;
            }
            news.sort_by_key(|&i| after[i as usize]);
            let mut all = Vec::with_capacity(body.len() + news.len());
            let mut news = news.into_iter().peekable();
            for n in 0..=body.len() {
                while let Some(i) = news.next_if(|&i| after[i as usize] <= n) {
                    all.push(i);
                }
                all.extend(body.get(n));
            }
            out.push((b, all));
        }
        out
    }
}
