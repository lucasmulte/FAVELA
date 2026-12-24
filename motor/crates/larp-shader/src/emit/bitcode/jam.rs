//! The fold's jam (FAVELA 22/12, s28-jam; `LARP_MESH_FOLD_JAM`, off by default): a mesh
//! program written for groups of 64 or 128 threads, rewritten so that every thread carries two
//! of those lanes, for a host whose waves have 32.
//!
//! The fold to one wave of 32 ([`Module::fold_mesh_wave32`]) runs the waves of the group one
//! after the other: a program of 128 lanes goes round its body four times, and every pass waits
//! for its own chain of memory reads (list, shift, descriptor, data). The jam lays two passes
//! side by side in the same thread: host lane `n` carries lane `n` ("the first") and lane
//! `n + 32` ("the second"). Their reads go out together and are waited for together, and what
//! no lane has of its own (constants, tables, lists read at uniform places) is computed once
//! for both. The result is an ordinary mesh program of half the threads: the fold takes it from
//! there, with half the passes. One of 128 lanes may be jammed again: four lanes to a thread and
//! no pass left to repeat.
//!
//! What the program must be is what the fold asks (no barrier, no shared memory, no exchange
//! between lanes but `waveReadLaneFirst`, no store but the outputs) with one way out.
//!
//! How each piece is carried:
//! - A value that depends on the thread's index, by its operands or by the way taken, *varies*
//!   and is computed once per lane, the two one after the other. Anything else is computed once.
//! - A branch on a value that does not vary stays: both lanes go the same way.
//! - A branch on a value that varies is run for the thread when either lane takes it. While one
//!   of the lanes is idle it repeats the other: every value the blocks behind the branch need
//!   from outside is, for the idle lane, the working lane's ([`Jam::wanted`]). So nothing is
//!   read at a place no lane would have read, no division is made that no lane would have made,
//!   an output stored twice is stored with the same value at the same place, and a branch
//!   inside sees two lanes that agree. Where the ways meet each lane picks its own side's value.
//! - A loop whose lanes leave on their own turns goes on while either lane does; the lane that
//!   is done repeats its last turn, whose values (and whose decision to leave) come out the
//!   same, since nothing in the program changes what it reads.
//! - The output counts are the group's: values that do not vary; or, for the fold under the
//!   program's own counts (`LARP_MESH_COUNTS_FOLD`), the ones thread 0 computes, which are those
//!   of the first lane.
//! - `waveReadLaneFirst` of a value that varies is asked once per lane: the first lanes of the
//!   threads are one wave of the program and the second lanes another. Inside a branch or a loop
//!   the threads of the wave take differently it is refused (the first thread there need not
//!   carry a working lane), except in the loops [`Module::first_lane_loops_once`] takes out.
//!
//! The control flow is first brought to the shapes above without changing what it computes:
//! each such branch gets a meeting block of its own ([`Module::own_join`]), a block two branches
//! share is copied ([`Module::own_copy`]), and a loop gets one block that decides
//! ([`Module::one_bottom`]). Anything else is refused with its reason and the program is left as
//! it was, byte for byte.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use super::{Bin, Inst, Module, Op, Term, Ty, TypeDef, V, for_each_operand, map_operands, opt, pairs, pred, successors};

type Why = &'static str;

// `dx.op` codes.
const THREAD_ID: i64 = 93;
const THREAD_ID_IN_GROUP: i64 = 95;
const FLAT_THREAD_ID: i64 = 96;
const FIRST_LANE: i64 = 118;
const COUNTS: i64 = 168;
const INDICES: i64 = 169;

const NOT_A_FOLD: Why = "fold jam: not a program the fold takes";
const LEAVES: Why = "fold jam: lanes that end the program on their own";
const TANGLED: Why = "fold jam: control flow with no plain shape";
const EXITS: Why = "fold jam: a per-lane loop left to places that do not meet";
const SHARED: Why = "fold jam: branches that share too much code to copy";
const FIRST: Why = "fold jam: a first-lane read inside a per-lane branch";
const OWN_COUNTS: Why = "fold jam: output counts of a lane's own";
const MALFORMED: Why = "fold jam: the rewritten program is not well formed";

/// The most instructions [`Module::own_copy`] copies at a time.
const COPY_LIMIT: usize = 256;
/// The most changes made to the control flow.
const FIXES: usize = 400;

/// What the rewrite did (for the counters and the tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Jammed {
    /// Memory reads done once for the two lanes, and once for each.
    pub once: u32,
    pub each: u32,
    /// Per-lane branches and per-lane loops.
    pub forks: u32,
    pub turns: u32,
    /// Values an idle lane takes from the working one.
    pub taken: u32,
    /// First-lane loops that now run once ([`Module::first_lane_loops_once`]).
    pub loops_once: u32,
}

/// A change the control flow needs before the two lanes can be laid side by side.
enum Fix {
    No(Why),
    /// The branch's lanes meet in a block others reach too: (head, join, the blocks between).
    Join(usize, usize, HashSet<usize>),
    /// These blocks are reached both from inside a branch and from elsewhere: a copy of them
    /// for the edges named (from, to). With the block where the branch's lanes meet.
    Copy(HashSet<usize>, usize, HashSet<(usize, usize)>),
    /// The loop with this header has no single block that decides.
    Bottom(usize),
}

/// A per-lane branch: where its lanes meet, and the blocks of its two sides (those of the
/// branches inside them too), in reverse postorder.
struct Fork {
    join: usize,
    sides: [Vec<usize>; 2],
}

/// A per-lane loop, by the block that decides: its header, and whether the branch goes round
/// when its condition holds.
#[derive(Clone, Copy)]
struct Turn {
    head: usize,
    round: bool,
}

struct Shape {
    order: Vec<usize>,
    /// Per instruction: whether the thread's two lanes may hold different values.
    var: Vec<bool>,
    forks: HashMap<usize, Fork>,
    turns: HashMap<usize, Turn>,
    /// Per block: the innermost per-lane branch (its head and side) that holds it.
    level: Vec<Option<(usize, usize)>>,
    /// Per instruction: its block and its place in the program.
    home: Vec<usize>,
    seq: Vec<u32>,
}

/// The values the blocks of one side (or of the whole program) see.
struct Scope {
    up: Option<usize>,
    map: HashMap<u32, [V; 2]>,
}

struct Jam<'m> {
    m: &'m mut Module,
    s: Shape,
    /// The instructions before the rewrite.
    was: Vec<Inst>,
    effects: Vec<opt::Effect>,
    joins: HashSet<usize>,
    /// The joins at the top of each per-lane loop's header.
    heads: HashMap<usize, Vec<u32>>,
    scopes: Vec<Scope>,
    /// Joins whose operands are named when every block is done: (the join made, its lane, its
    /// scope, the join it came from).
    later: Vec<(u32, usize, usize, u32)>,
    /// What goes round a per-lane loop, by the header's join and lane, and from which block.
    round: HashMap<(u32, usize), (V, usize)>,
    tid: u32,
    threads: u32,
    /// The counts asked for, where each lane has its own: the first lane's for both.
    own_counts: Vec<u32>,
    /// A value was asked for that no block before had made.
    lost: Cell<bool>,
    done: Jammed,
}

impl Module {
    /// Rewrites the mesh program of `threads` threads (64 or 128) into one of half of them, each
    /// carrying two lanes (see the module notes). `counted`: the counts are the ones thread 0
    /// computes (`LARP_MESH_COUNTS_FOLD`: the fold takes them from there). Refused, the module
    /// is what it was.
    pub(crate) fn jam_mesh_lanes(&mut self, threads: u32, counted: bool) -> Result<Jammed, Why> {
        let was = self.clone();
        let done = self.jam(threads, counted);
        if done.is_err() {
            *self = was;
        } else {
            self.lanes_a_thread = self.lanes_a_thread.max(1) * 2;
        }
        done
    }

    fn jam(&mut self, threads: u32, counted: bool) -> Result<Jammed, Why> {
        if threads != 64 && threads != 128 {
            return Err(NOT_A_FOLD);
        }
        let tid = self.jam_index()?;
        self.extracts_by_their_call();
        let loops_once = self.first_lane_loops_once();
        if loops_once > 0 {
            // (the compares that now hold, and what they chose between)
            self.optimise(opt::FOLD | opt::DEAD);
        }
        let grown = self.insts.len() * 2 + 1024;
        let mut fixes = 0;
        let shape = loop {
            if fixes == FIXES || self.insts.len() > grown {
                return Err(TANGLED);
            }
            fixes += 1;
            match self.jam_shape(tid, counted) {
                Ok(shape) => break shape,
                Err(Fix::No(why)) => return Err(why),
                Err(Fix::Join(head, join, inside)) => self.own_join(head, join, &inside),
                Err(Fix::Copy(shared, join, edges)) => self.own_copy(&shared, join, &edges)?,
                Err(Fix::Bottom(head)) => self.one_bottom(head)?,
            }
        };
        let joins = shape.forks.values().map(|f| f.join).collect();
        let heads = shape.turns.values().map(|t| (t.head, self.blocks[t.head].phis.clone())).collect();
        let done = Jammed {
            forks: shape.forks.len() as u32,
            turns: shape.turns.len() as u32,
            loops_once,
            ..Jammed::default()
        };
        let (was, effects) = (self.insts.clone(), self.effects());
        let own_counts = self.asked_counts().into_iter().filter(|&i| i != tid && shape.var[i as usize]).collect();
        let mut j = Jam {
            m: self,
            s: shape,
            was,
            effects,
            joins,
            heads,
            scopes: vec![Scope { up: None, map: HashMap::new() }],
            later: Vec::new(),
            round: HashMap::new(),
            tid,
            threads,
            own_counts,
            lost: Cell::new(false),
            done,
        };
        j.level(None, 0);
        j.settle();
        let (lost, done) = (j.lost.get(), j.done);
        if lost || self.well_formed().is_err() {
            return Err(MALFORMED);
        }
        self.optimise(opt::DEAD);
        Ok(done)
    }

    /// The conditions the fold has ([`Module::fold_mesh_wave32_how`]), with one way out of the
    /// program; and its thread index, read once at the top of the entry block.
    fn jam_index(&mut self) -> Result<u32, Why> {
        if self.blocks.is_empty() || !self.blocks[0].phis.is_empty() || self.globals.iter().any(|g| g.init.is_none()) {
            return Err(NOT_A_FOLD);
        }
        let n = self.blocks.len();
        let reached = self.reached();
        let effects = self.effects();
        let (mut tids, mut counts, mut ends) = (Vec::new(), 0, 0);
        for b in (0..n).filter(|&b| reached[b]) {
            if successors(self.blocks[b].term).contains(&0) {
                return Err(NOT_A_FOLD);
            }
            ends += u32::from(matches!(self.blocks[b].term, Some(Term::Ret)));
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                let args = match &self.insts[i as usize].op {
                    Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return Err(NOT_A_FOLD),
                    Op::Call(_, args) => args,
                    _ => continue,
                };
                let code = self.dx_code(i);
                match self.class(&effects, i) {
                    opt::Effect::Lanes if code != Some(FIRST_LANE) => return Err(NOT_A_FOLD),
                    opt::Effect::Writes if !self.mesh_output(i) => return Err(NOT_A_FOLD),
                    _ => {}
                }
                match code {
                    Some(THREAD_ID) => return Err(NOT_A_FOLD),
                    Some(THREAD_ID_IN_GROUP) if args.get(1).and_then(|&a| self.int_value(a)) != Some(0) => {
                        return Err(NOT_A_FOLD);
                    }
                    Some(THREAD_ID_IN_GROUP | FLAT_THREAD_ID) => tids.push(i),
                    Some(COUNTS) => counts += 1,
                    _ => {}
                }
            }
        }
        if ends != 1 {
            return Err(LEAVES);
        }
        if counts != 1 || tids.is_empty() {
            return Err(NOT_A_FOLD);
        }
        // blocks nothing reaches, and what the joins say of them
        for b in 0..n {
            if !reached[b] {
                self.blocks[b].phis.clear();
                self.blocks[b].body.clear();
                self.blocks[b].term = Some(Term::Ret);
            }
        }
        for b in 0..n {
            for p in self.blocks[b].phis.clone() {
                if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                    inc.retain(|x| reached[x.1]);
                }
            }
        }
        let tid = tids[0];
        let all: HashSet<u32> = tids.iter().copied().collect();
        for blk in &mut self.blocks {
            blk.body.retain(|i| !all.contains(i));
        }
        self.blocks[0].body.insert(0, tid);
        for inst in &mut self.insts {
            map_operands(&mut inst.op, |v| {
                if matches!(*v, V::Inst(x) if all.contains(&x)) {
                    *v = V::Inst(tid);
                }
            });
        }
        Ok(tid)
    }

    /// The instructions the output counts are the values of.
    fn asked_counts(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for &i in self.blocks.iter().flat_map(|blk| &blk.body) {
            if self.dx_code(i) == Some(COUNTS)
                && let Op::Call(_, args) = &self.insts[i as usize].op
            {
                out.extend(args.iter().filter_map(|&a| match a {
                    V::Inst(x) => Some(x),
                    _ => None,
                }));
            }
        }
        out
    }

    /// Whether call `i` is one of the mesh outputs the fold lets through.
    fn mesh_output(&self, i: u32) -> bool {
        let Op::Call(f, _) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        let short = name.strip_prefix("dx.op.").unwrap_or(name);
        matches!(self.dx_code(i), Some(COUNTS | INDICES))
            || short.starts_with("storeVertexOutput")
            || short.starts_with("storePrimitiveOutput")
    }

    /// Each field taken out of a call's result, right behind the call: results stay in their
    /// block, and only plain numbers go from one block to another.
    pub(super) fn extracts_by_their_call(&mut self) {
        let mut home = vec![usize::MAX; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            for &i in &blk.body {
                home[i as usize] = b;
            }
        }
        let insts = &self.insts;
        let mut moved: HashMap<u32, Vec<u32>> = HashMap::new();
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            blk.body.retain(|&i| match insts[i as usize].op {
                // (a call's result, which stands in some block's body)
                Op::Extract(V::Inst(a), _) if home[a as usize] != b && home[a as usize] != usize::MAX => {
                    moved.entry(a).or_default().push(i);
                    false
                }
                _ => true,
            });
        }
        if moved.is_empty() {
            return;
        }
        for blk in &mut self.blocks {
            if !blk.body.iter().any(|i| moved.contains_key(i)) {
                continue;
            }
            let mut body = Vec::with_capacity(blk.body.len() + 4);
            for &i in &blk.body {
                body.push(i);
                if let Some(fields) = moved.get(&i) {
                    body.extend_from_slice(fields);
                }
            }
            blk.body = body;
        }
    }

    /// Whether `a` and `b` are the same value by the way they are computed, `as_own` saying
    /// which instructions stand for another value.
    fn same_value(&self, a: V, b: V, as_own: &HashMap<u32, V>, depth: u32) -> bool {
        let own = |v: V| match v {
            V::Inst(i) => as_own.get(&i).copied().unwrap_or(v),
            _ => v,
        };
        let (a, b) = (own(a), own(b));
        if a == b {
            return true;
        }
        let (V::Inst(x), V::Inst(y)) = (a, b) else {
            return false;
        };
        if depth == 0 || self.insts[x as usize].ty != self.insts[y as usize].ty {
            return false;
        }
        let same = |p: V, q: V| self.same_value(p, q, as_own, depth - 1);
        match (&self.insts[x as usize].op, &self.insts[y as usize].op) {
            (Op::Bin(o, a, b), Op::Bin(p, c, d)) => o == p && same(*a, *c) && same(*b, *d),
            (Op::Cast(o, a), Op::Cast(p, c)) => o == p && same(*a, *c),
            (Op::Cmp(o, a, b), Op::Cmp(p, c, d)) => o == p && same(*a, *c) && same(*b, *d),
            (Op::Select(a, b, c), Op::Select(d, e, f)) => same(*a, *d) && same(*b, *e) && same(*c, *f),
            _ => false,
        }
    }

    /// A loop of one block in which every lane waits for the turn that reads its own value from
    /// the first lane (the console's way to use a scalar register that the lanes disagree on):
    /// each turn serves the lanes whose value is the first lane's, and they leave. A lane's
    /// results are those of its own turn, where the first lane's value is its own, and until
    /// then it keeps what it came with. So once round with each lane's own value gives every
    /// lane the same results, and the loop, its first-lane reads and its compares go.
    ///
    /// Taken only where that is plain: the first-lane reads are of values from outside the loop;
    /// the lanes leave exactly when every compare holds (the cap on the turns, 65 or more, is
    /// never met: a wave of 32 has at most 32 values, and each turn serves one); what goes round
    /// stays as it is on a turn that is not the lane's own; and what is computed from the first
    /// lane's value, other than the compares, is asked of a value compared with the lane's own
    /// as it is, and makes no descriptor. Returns how many loops went. Also asked of any program
    /// by itself (`LARP_FIRST_LANE_ONCE`, `Shader::finish`).
    pub(crate) fn first_lane_loops_once(&mut self) -> u32 {
        let mut gone = 0;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else { continue };
            if t == f || (t != b && f != b) {
                continue;
            }
            if self.first_lane_loop_once(b, c, t == b) {
                self.blocks[b].term = Some(Term::Br(if t == b { f } else { t }));
                gone += 1;
            }
        }
        gone
    }

    fn first_lane_loop_once(&mut self, b: usize, stay: V, stay_when: bool) -> bool {
        let body = self.blocks[b].body.clone();
        let phis = self.blocks[b].phis.clone();
        let here: HashSet<u32> = body.iter().chain(&phis).copied().collect();
        let effects = self.effects();
        // the first lane's values, each of one from outside; and nothing that writes
        let mut as_own: HashMap<u32, V> = HashMap::new();
        for &i in &body {
            match &self.insts[i as usize].op {
                Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return false,
                Op::Call(_, args) if self.dx_code(i) == Some(FIRST_LANE) => match args.get(1) {
                    Some(&x) if !matches!(x, V::Inst(x) if here.contains(&x)) => {
                        as_own.insert(i, x);
                    }
                    _ => return false,
                },
                Op::Call(..) if !matches!(self.class(&effects, i), opt::Effect::Pure | opt::Effect::Reads) => return false,
                _ => {}
            }
        }
        if as_own.is_empty() {
            return false;
        }
        // what each join comes in with, and what it goes round with
        let mut goes: HashMap<u32, (V, V)> = HashMap::new();
        for &p in &phis {
            let Op::Phi(inc) = &self.insts[p as usize].op else { return false };
            let [x, y] = inc[..] else { return false };
            let (first, next) = match (x.1 == b, y.1 == b) {
                (false, true) => (x.0, y.0),
                (true, false) => (y.0, x.0),
                _ => return false,
            };
            goes.insert(p, (first, next));
        }
        // the turn's number: 0, 1, 2...
        let one_more = |p: u32, v: V| {
            let V::Inst(i) = v else { return false };
            let Op::Bin(Bin::Add, a, k) = self.insts[i as usize].op else { return false };
            a == V::Inst(p) && self.int_value(k) == Some(1) || k == V::Inst(p) && self.int_value(a) == Some(1)
        };
        let turns: HashSet<u32> = phis
            .iter()
            .copied()
            .filter(|p| self.int_value(goes[p].0) == Some(0) && one_more(*p, goes[p].1))
            .collect();
        // everything in the loop computed from the values `from`, but not by way of `stop`
        let spread = |from: HashSet<u32>, stop: &HashSet<u32>| {
            let mut set = from;
            for &i in &body {
                let mut any = false;
                for_each_operand(&self.insts[i as usize].op, |v| any |= matches!(v, V::Inst(x) if set.contains(&x)));
                if any && !stop.contains(&i) {
                    set.insert(i);
                }
            }
            set
        };
        let none = HashSet::new();
        let of_first = spread(as_own.keys().copied().collect(), &none);
        let of_turn = spread(turns.clone(), &none);
        // the compares of the first lane's value with the lane's own; the values compared as
        // they are (when such a compare holds, the first lane's value is the lane's own)
        let (mut compares, mut exact) = (Vec::new(), HashSet::new());
        for &i in &body {
            let Op::Cmp(pred::EQ, x, y) = self.insts[i as usize].op else { continue };
            if !of_first.contains(&i) || !self.same_value(x, y, &as_own, 8) {
                continue;
            }
            if of_turn.contains(&i) {
                return false;
            }
            compares.push(i);
            for (v, own) in [(x, y), (y, x)] {
                if let V::Inst(v) = v
                    && as_own.get(&v) == Some(&own)
                {
                    exact.insert(v);
                }
            }
        }
        if compares.is_empty() || compares.len() > 4 {
            return false;
        }
        let stop: HashSet<u32> = compares.iter().copied().collect();
        // (a value compared by way of something else says nothing beyond the compare)
        let loose = spread(as_own.keys().copied().filter(|i| !exact.contains(i)).collect(), &stop);
        let data = spread(exact, &stop);
        let called = |i: u32| matches!(self.insts[i as usize].op, Op::Call(..)) && !as_own.contains_key(&i);
        if body.iter().any(|&i| called(i) && (loose.contains(&i) || data.contains(&i) && !self.plain_number(self.insts[i as usize].ty))) {
            return false;
        }
        let is_in = |v: V, set: &HashSet<u32>| matches!(v, V::Inst(i) if set.contains(&i));
        if is_in(stay, &loose) || goes.iter().any(|(p, g)| is_in(g.1, &loose) || !turns.contains(p) && is_in(g.1, &of_turn)) {
            return false;
        }
        // read behind the loop: neither the turn's number nor what is only known by a compare
        for (u, blk) in self.blocks.iter().enumerate() {
            if u == b {
                continue;
            }
            let mut bad = false;
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| bad |= is_in(v, &of_turn) || is_in(v, &loose));
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                bad |= is_in(c, &of_turn) || is_in(c, &loose);
            }
            if bad {
                return false;
            }
        }
        // the lanes stay on every turn that is not their own, and leave on that one; and on a
        // turn that is not their own, what goes round is what came
        let ask = Turns { m: self, compares: &compares, turns: &turns, goes: &goes };
        let all = (1u32 << compares.len()) - 1;
        for held in 0..=all {
            let own = held == all;
            if ask.holds(stay, held, 12) != Some(stay_when != own) {
                return false;
            }
            for (&p, &(_, next)) in goes.iter().filter(|g| !own && !turns.contains(g.0)) {
                let mut v = next;
                while v != V::Inst(p) {
                    let V::Inst(i) = v else { return false };
                    let Op::Select(c, a, b) = self.insts[i as usize].op else { return false };
                    v = match ask.holds(c, held, 12) {
                        Some(true) => a,
                        Some(false) => b,
                        None => return false,
                    };
                }
            }
        }
        // once round: the joins are what they came in with, the first lane's values each lane's
        // own, and the compares hold
        let mut now = as_own;
        let yes = self.bool(true);
        now.extend(goes.iter().map(|(&p, g)| (p, g.0)));
        now.extend(compares.iter().map(|&i| (i, yes)));
        self.blocks[b].phis.clear();
        self.blocks[b].body.retain(|i| !now.contains_key(i));
        let to = |v: &mut V| {
            while let V::Inst(i) = *v
                && let Some(&n) = now.get(&i)
            {
                *v = n;
            }
        };
        for (i, inst) in self.insts.iter_mut().enumerate() {
            if !now.contains_key(&(i as u32)) {
                map_operands(&mut inst.op, to);
            }
        }
        for blk in &mut self.blocks {
            if let Some(Term::CondBr(c, ..)) = &mut blk.term {
                to(c);
            }
        }
        true
    }

    /// Whether `ty` is a number (what a select or a join can choose between).
    fn plain_number(&self, ty: Ty) -> bool {
        matches!(self.types[ty.0 as usize], TypeDef::Int(_) | TypeDef::Half | TypeDef::Float | TypeDef::Double)
    }

    /// What varies between the thread's two lanes, the per-lane branches and loops, and how
    /// they nest; or what the control flow needs first.
    fn jam_shape(&self, tid: u32, counted: bool) -> Result<Shape, Fix> {
        let (order, mut preds, idom) = self.analyze();
        for p in &mut preds {
            p.sort_unstable();
            p.dedup();
        }
        let n = self.blocks.len();
        let term = |b: usize| self.blocks[b].term;
        let mut pos = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            pos[b] = k;
        }
        // (post-dominators: the reversed graph from an exit node behind the return)
        let mut back: Vec<Vec<usize>> = vec![Vec::new(); n + 1];
        for &b in &order {
            let to = successors(term(b));
            if to.is_empty() {
                back[n].push(b);
            }
            for &t in to.iter() {
                back[t].push(b);
            }
        }
        let ipdom = pairs::idoms(&back, n);
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        // the loops, by header, the innermost first
        let mut loops: Vec<(usize, HashSet<usize>)> = Vec::new();
        for &b in &order {
            for &h in successors(term(b)).iter() {
                if pos[h] > pos[b] {
                    continue;
                }
                if !dominates(h, b) {
                    return Err(Fix::No(TANGLED));
                }
                let k = loops.iter().position(|l| l.0 == h).unwrap_or_else(|| {
                    loops.push((h, HashSet::from([h])));
                    loops.len() - 1
                });
                let mut stack = vec![b];
                while let Some(x) = stack.pop() {
                    if loops[k].1.insert(x) {
                        stack.extend(preds[x].iter().copied());
                    }
                }
            }
        }
        loops.sort_by_key(|l| (l.1.len(), pos[l.0]));
        // per branch: where its two ways meet, and the blocks before that
        let reach = |from: &[usize], stop: usize| {
            let mut seen: HashSet<usize> = HashSet::new();
            let mut stack = from.to_vec();
            while let Some(x) = stack.pop() {
                if x != stop && seen.insert(x) {
                    stack.extend(successors(term(x)).iter().copied());
                }
            }
            seen
        };
        let mut spans: HashMap<usize, HashSet<usize>> = HashMap::new();
        for &b in &order {
            if let Some(Term::CondBr(_, t, f)) = term(b)
                && t != f
            {
                spans.insert(b, reach(&[t, f], ipdom[b]));
            }
        }
        let decides = |b: usize| loops.iter().find(|l| l.1.contains(&b)).filter(|_| spans[&b].contains(&b));

        // What varies between the two lanes, and what varies between the wave's threads (the
        // first lane's copy of a value is the wave's), to a fixpoint: values, then the joins
        // where lanes that went different ways meet, then the values again.
        let mut var = vec![false; self.insts.len()];
        var[tid as usize] = true;
        let mut thread = var.clone();
        let (mut apart, mut apart_threads) = (vec![false; n], vec![false; n]);
        fn reads(flags: &[bool], op: &Op) -> bool {
            let mut any = false;
            for_each_operand(op, |v| any |= matches!(v, V::Inst(x) if flags[x as usize]));
            any
        }
        loop {
            let mut more = false;
            for &b in &order {
                let blk = &self.blocks[b];
                for (k, &i) in blk.phis.iter().chain(&blk.body).enumerate() {
                    let (join, op) = (k < blk.phis.len(), &self.insts[i as usize].op);
                    if !var[i as usize] && (join && apart[b] || reads(&var, op)) {
                        var[i as usize] = true;
                        more = true;
                    }
                    if !thread[i as usize]
                        && self.dx_code(i) != Some(FIRST_LANE)
                        && (join && apart_threads[b] || reads(&thread, op))
                    {
                        thread[i as usize] = true;
                        more = true;
                    }
                }
                if let Some(Term::CondBr(V::Inst(c), t, f)) = blk.term
                    && t != f
                {
                    let c = c as usize;
                    let meet = decides(b).map_or(ipdom[b], |l| l.0);
                    if meet >= n {
                        if var[c] {
                            return Err(Fix::No(LEAVES));
                        }
                        continue;
                    }
                    if var[c] && !apart[meet] {
                        apart[meet] = true;
                        more = true;
                    }
                    if thread[c] && !apart_threads[meet] {
                        apart_threads[meet] = true;
                        more = true;
                    }
                }
            }
            if !more {
                break;
            }
        }
        let parts = |b: usize| match term(b) {
            Some(Term::CondBr(V::Inst(c), t, f)) if t != f && var[c as usize] => Some((c, t, f)),
            _ => None,
        };

        // the loops whose lanes leave on their own turns: one block decides
        let mut turns: HashMap<usize, Turn> = HashMap::new();
        for &h in &order {
            let Some((_, t, f)) = parts(h) else { continue };
            let Some((head, body)) = decides(h) else { continue };
            let leaves = |s: usize| s == *head || !body.contains(&s);
            let deciding = body.iter().filter(|&&x| successors(term(x)).iter().any(|&s| leaves(s))).count();
            if deciding != 1 || !(t == *head && !body.contains(&f) || f == *head && !body.contains(&t)) {
                return Err(Fix::Bottom(*head));
            }
            turns.insert(h, Turn { head: *head, round: t == *head });
        }
        // the branches: two sides with nothing in common, reached from the branch alone, that
        // meet in a block of their own
        let mut forks: HashMap<usize, Fork> = HashMap::new();
        for &h in &order {
            let Some((_, t, f)) = parts(h) else { continue };
            if turns.contains_key(&h) {
                continue;
            }
            let (join, inside) = (ipdom[h], &spans[&h]);
            let closed = |from: Vec<usize>| reach(&from, join);
            let (first, second) = (closed(vec![t]), closed(vec![f]));
            let shared: HashSet<usize> = first.intersection(&second).copied().collect();
            if !shared.is_empty() {
                // (a copy for the second side's ways in)
                let mut edges = HashSet::new();
                for &x in &shared {
                    for &p in &preds[x] {
                        if second.contains(&p) && !shared.contains(&p) || p == h && x == f {
                            edges.insert((p, x));
                        }
                    }
                }
                return Err(Fix::Copy(shared, join, edges));
            }
            let entered: Vec<usize> =
                inside.iter().copied().filter(|&x| preds[x].iter().any(|&p| p != h && !inside.contains(&p))).collect();
            if !entered.is_empty() {
                // (a copy for this branch's ways in)
                let shared = closed(entered);
                let mut edges = HashSet::new();
                for &x in &shared {
                    for &p in &preds[x] {
                        if !shared.contains(&p) && (p == h || inside.contains(&p)) {
                            edges.insert((p, x));
                        }
                    }
                }
                if edges.is_empty() {
                    return Err(Fix::No(TANGLED));
                }
                return Err(Fix::Copy(shared, join, edges));
            }
            if preds[join].iter().any(|&p| p != h && !inside.contains(&p)) {
                return Err(Fix::Join(h, join, inside.clone()));
            }
            let sorted = |set: HashSet<usize>| {
                let mut v: Vec<usize> = set.into_iter().collect();
                v.sort_unstable_by_key(|&x| pos[x]);
                v
            };
            forks.insert(h, Fork { join, sides: [sorted(first), sorted(second)] });
        }
        // how they nest: a branch, its sides and its join stand in one side of the next
        let mut level: Vec<Option<(usize, usize)>> = vec![None; n];
        for &h in &order {
            let Some(fork) = forks.get(&h) else { continue };
            let here = level[h];
            if level[fork.join] != here || fork.sides.iter().flatten().any(|&x| level[x] != here) {
                return Err(Fix::No(TANGLED));
            }
            for (k, side) in fork.sides.iter().enumerate() {
                for &x in side {
                    level[x] = Some((h, k));
                }
            }
        }
        for (&z, turn) in &turns {
            if level[z] != level[turn.head] {
                return Err(Fix::No(TANGLED));
            }
        }
        let on_threads = |b: usize| matches!(term(b), Some(Term::CondBr(V::Inst(c), ..)) if thread[c as usize]);
        let (mut home, mut seq, mut next) = (vec![usize::MAX; self.insts.len()], vec![u32::MAX; self.insts.len()], 0);
        for &b in &order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                home[i as usize] = b;
                seq[i as usize] = next;
                next += 1;
                if !var[i as usize] {
                    continue;
                }
                match self.dx_code(i) {
                    Some(FIRST_LANE) => {
                        let mut at = level[b];
                        while let Some((h, _)) = at {
                            if on_threads(h) {
                                return Err(Fix::No(FIRST));
                            }
                            at = level[h];
                        }
                        let in_turns = |t: &Turn| loops.iter().any(|l| l.0 == t.head && l.1.contains(&b));
                        if turns.iter().any(|(&z, t)| on_threads(z) && in_turns(t)) {
                            return Err(Fix::No(FIRST));
                        }
                    }
                    Some(COUNTS) if !counted => return Err(Fix::No(OWN_COUNTS)),
                    _ => {}
                }
            }
        }
        for &b in &order {
            if level[b].is_some() && self.blocks[b].body.iter().any(|&i| self.dx_code(i) == Some(COUNTS)) {
                return Err(Fix::No(OWN_COUNTS));
            }
        }
        Ok(Shape { order, var, forks, turns, level, home, seq })
    }

    /// Every edge from `from` to `old` leads to `new`.
    fn retarget(&mut self, from: usize, old: usize, new: usize) {
        let to = |x: usize| if x == old { new } else { x };
        self.blocks[from].term = match self.blocks[from].term {
            Some(Term::Br(t)) => Some(Term::Br(to(t))),
            Some(Term::CondBr(c, t, f)) => Some(Term::CondBr(c, to(t), to(f))),
            other => other,
        };
    }

    /// The lanes that part at `head` (with the blocks `inside` before they meet) meet in a block
    /// of their own on the way to `join`.
    fn own_join(&mut self, head: usize, join: usize, inside: &HashSet<usize>) {
        let own = self.new_block();
        let mine = |p: usize| p == head || inside.contains(&p);
        for p in self.blocks[join].phis.clone() {
            let ty = self.insts[p as usize].ty;
            let Op::Phi(inc) = self.insts[p as usize].op.clone() else { continue };
            let (ours, mut kept): (Vec<_>, Vec<_>) = inc.into_iter().partition(|x| mine(x.1));
            let Some(&(first, _)) = ours.first() else { continue };
            let v = if ours.iter().all(|x| x.0 == first) {
                first
            } else {
                let q = self.phi(own, ty);
                self.set_phi(q, ours);
                q
            };
            kept.push((v, own));
            self.set_phi(V::Inst(p), kept);
        }
        for b in std::iter::once(head).chain(inside.iter().copied()) {
            self.retarget(b, join, own);
        }
        self.terminate(own, Term::Br(join));
    }

    /// The blocks `shared` (with everything they lead to before `join`) once more, for the
    /// `edges` (from, to) into them.
    fn own_copy(&mut self, shared: &HashSet<usize>, join: usize, edges: &HashSet<(usize, usize)>) -> Result<(), Why> {
        let mut list: Vec<usize> = shared.iter().copied().collect();
        list.sort_unstable();
        if list.iter().map(|&x| self.blocks[x].body.len() + self.blocks[x].phis.len()).sum::<usize>() > COPY_LIMIT {
            return Err(SHARED);
        }
        let copy: HashMap<usize, usize> = list.iter().map(|&x| (x, self.new_block())).collect();
        let mut made: HashMap<u32, V> = HashMap::new();
        for &x in &list {
            for join_values in [true, false] {
                let ids = if join_values { self.blocks[x].phis.clone() } else { self.blocks[x].body.clone() };
                for i in ids {
                    let inst = self.insts[i as usize].clone();
                    let new = self.insts.len() as u32;
                    self.insts.push(inst);
                    made.insert(i, V::Inst(new));
                    let blk = &mut self.blocks[copy[&x]];
                    if join_values { blk.phis.push(new) } else { blk.body.push(new) }
                }
            }
        }
        let own = |v: V| match v {
            V::Inst(i) => made.get(&i).copied().unwrap_or(v),
            _ => v,
        };
        let to = |x: usize| copy.get(&x).copied().unwrap_or(x);
        for &x in &list {
            let c = copy[&x];
            for i in self.blocks[c].phis.iter().chain(&self.blocks[c].body).copied().collect::<Vec<_>>() {
                let op = &mut self.insts[i as usize].op;
                map_operands(op, |v| *v = own(*v));
                if let Op::Phi(inc) = op {
                    inc.retain(|e| shared.contains(&e.1) || edges.contains(&(e.1, x)));
                    for e in inc.iter_mut() {
                        e.1 = to(e.1);
                    }
                }
            }
            for p in self.blocks[x].phis.clone() {
                if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                    inc.retain(|e| !edges.contains(&(e.1, x)));
                }
            }
            self.blocks[c].term = match self.blocks[x].term {
                Some(Term::Br(t)) => Some(Term::Br(to(t))),
                Some(Term::CondBr(k, t, f)) => Some(Term::CondBr(own(k), to(t), to(f))),
                other => other,
            };
        }
        for &(from, x) in edges {
            self.retarget(from, x, copy[&x]);
        }
        for p in self.blocks[join].phis.clone() {
            if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                let more: Vec<(V, usize)> =
                    inc.iter().filter(|e| shared.contains(&e.1)).map(|&(v, q)| (own(v), to(q))).collect();
                inc.extend(more);
            }
        }
        Ok(())
    }

    /// The loop at `head` with one block at its bottom that decides whether to go round, reached
    /// by every way back to the header and every way out. What the ways out run before they meet
    /// is run in the turn that leaves.
    fn one_bottom(&mut self, head: usize) -> Result<(), Why> {
        let (order, mut preds, idom) = self.analyze();
        for p in &mut preds {
            p.sort_unstable();
            p.dedup();
        }
        let n = self.blocks.len();
        let dominated = |idom: &[usize], a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        let mut body: HashSet<usize> = HashSet::from([head]);
        let mut stack: Vec<usize> = preds[head].iter().copied().filter(|&p| dominated(&idom, head, p)).collect();
        while let Some(x) = stack.pop() {
            if body.insert(x) {
                stack.extend(preds[x].iter().copied());
            }
        }
        // where the ways out meet
        let mut out: Vec<usize> = body
            .iter()
            .flat_map(|&x| successors(self.blocks[x].term).to_vec())
            .filter(|s| !body.contains(s))
            .collect();
        out.sort_unstable();
        out.dedup();
        let meet = match out[..] {
            [] => return Err(EXITS),
            [one] => one,
            _ => {
                let mut back: Vec<Vec<usize>> = vec![Vec::new(); n + 1];
                for &b in &order {
                    let to = successors(self.blocks[b].term);
                    if to.is_empty() {
                        back[n].push(b);
                    }
                    for &t in to.iter() {
                        back[t].push(b);
                    }
                }
                let ipdom = pairs::idoms(&back, n);
                let behind = |x: usize| {
                    let mut chain = vec![x];
                    let mut at = x;
                    while at < n && ipdom[at] < n && ipdom[at] != at {
                        at = ipdom[at];
                        chain.push(at);
                    }
                    chain
                };
                let chains: Vec<Vec<usize>> = out.iter().map(|&x| behind(x)).collect();
                match chains[0].iter().find(|&x| chains.iter().all(|c| c.contains(x))) {
                    Some(&x) => x,
                    None => return Err(EXITS),
                }
            }
        };
        if body.contains(&meet) {
            return Err(EXITS);
        }
        let mut last: Vec<usize> = Vec::new();
        let mut stack = out;
        while let Some(x) = stack.pop() {
            if x == meet || last.contains(&x) {
                continue;
            }
            if body.contains(&x) {
                return Err(EXITS); // (round again by the loop outside)
            }
            last.push(x);
            stack.extend(successors(self.blocks[x].term).iter().copied());
        }
        body.extend(last.iter().copied());
        if last.iter().any(|&x| preds[x].iter().any(|p| !body.contains(p))) {
            return Err(EXITS);
        }

        let z = self.new_block();
        let (yes, no) = (self.bool(true), self.bool(false));
        let mut sources: Vec<usize> = body
            .iter()
            .copied()
            .filter(|&x| successors(self.blocks[x].term).iter().any(|&s| s == head || s == meet))
            .collect();
        sources.sort_unstable();
        let (mut rounds, mut leaves) = (HashSet::new(), HashSet::new());
        let mut go: Vec<(V, usize)> = Vec::new();
        for &x in &sources {
            for &s in successors(self.blocks[x].term).iter() {
                if s == head {
                    rounds.insert(x);
                } else if s == meet {
                    leaves.insert(x);
                }
            }
            let both = rounds.contains(&x) && leaves.contains(&x);
            let v = match self.blocks[x].term {
                Some(Term::CondBr(c, t, _)) if both => {
                    let v = if t == head { c } else { self.bin(x, Bin::Xor, c, yes) };
                    self.terminate(x, Term::Br(z));
                    v
                }
                _ => {
                    let round = rounds.contains(&x);
                    self.retarget(x, if round { head } else { meet }, z);
                    if let Some(Term::CondBr(_, t, f)) = self.blocks[x].term
                        && t == f
                    {
                        self.terminate(x, Term::Br(z));
                    }
                    if round { yes } else { no }
                }
            };
            go.push((v, x));
        }
        let i1t = self.int(1);
        let on = self.phi(z, i1t);
        self.set_phi(on, go);
        for (at, from) in [(head, &rounds), (meet, &leaves)] {
            for p in self.blocks[at].phis.clone() {
                let ty = self.insts[p as usize].ty;
                let Op::Phi(inc) = self.insts[p as usize].op.clone() else { continue };
                let (mut ours, mut kept): (Vec<_>, Vec<_>) = inc.into_iter().partition(|x| from.contains(&x.1));
                // (a value for the edges it did not come along: never read. The header's own stays
                // what it is; behind the loop there is none)
                let other = if at == head { V::Inst(p) } else { self.undef(ty) };
                ours.extend(sources.iter().copied().filter(|x| !from.contains(x)).map(|x| (other, x)));
                let q = self.phi(z, ty);
                self.set_phi(q, ours);
                kept.push((q, z));
                self.set_phi(V::Inst(p), kept);
            }
        }
        self.terminate(z, Term::CondBr(on, head, meet));

        // What the loop makes and the code behind it reads: the way there now goes through `z`,
        // which a turn that goes round reaches too, maybe without having made it.
        let (order, preds, idom) = self.analyze();
        let mut home = vec![usize::MAX; self.insts.len()];
        for &b in &order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                home[i as usize] = b;
            }
        }
        let mut carried: HashMap<u32, V> = HashMap::new();
        for &u in &order {
            if body.contains(&u) || u == z {
                continue;
            }
            for i in self.blocks[u].phis.iter().chain(&self.blocks[u].body).copied().collect::<Vec<_>>() {
                let mut need: Vec<u32> = Vec::new();
                match &self.insts[i as usize].op {
                    Op::Phi(inc) => {
                        for &(v, q) in inc {
                            if let V::Inst(x) = v
                                && body.contains(&home[x as usize])
                                && !dominated(&idom, home[x as usize], q)
                            {
                                need.push(x);
                            }
                        }
                    }
                    op => for_each_operand(op, |v| {
                        if let V::Inst(x) = v
                            && body.contains(&home[x as usize])
                            && !dominated(&idom, home[x as usize], u)
                        {
                            need.push(x);
                        }
                    }),
                }
                for x in need {
                    let v = self.carry(x, z, home[x as usize], &preds[z], &idom, &mut carried)?;
                    map_operands(&mut self.insts[i as usize].op, |o| {
                        if *o == V::Inst(x) {
                            *o = v;
                        }
                    });
                }
            }
            if let Some(Term::CondBr(V::Inst(x), t, f)) = self.blocks[u].term
                && body.contains(&home[x as usize])
                && !dominated(&idom, home[x as usize], u)
            {
                let v = self.carry(x, z, home[x as usize], &preds[z], &idom, &mut carried)?;
                self.terminate(u, Term::CondBr(v, t, f));
            }
        }
        Ok(())
    }

    /// Value `x` of a loop, for the code behind it: a join in the loop's bottom block `z`.
    fn carry(&mut self, x: u32, z: usize, home: usize, preds: &[usize], idom: &[usize], carried: &mut HashMap<u32, V>) -> Result<V, Why> {
        if let Some(&v) = carried.get(&x) {
            return Ok(v);
        }
        let ty = self.insts[x as usize].ty;
        if !self.plain_number(ty) {
            return Err(TANGLED);
        }
        let none = self.undef(ty);
        let mut from = preds.to_vec();
        from.sort_unstable();
        from.dedup();
        let inc = from
            .into_iter()
            .map(|p| {
                let mut b = p;
                loop {
                    if b == home {
                        break (V::Inst(x), p);
                    }
                    if b == 0 || idom[b] == usize::MAX {
                        break (none, p);
                    }
                    b = idom[b];
                }
            })
            .collect();
        let q = self.phi(z, ty);
        self.set_phi(q, inc);
        carried.insert(x, q);
        Ok(q)
    }
}

/// What the conditions of a first-lane loop come to ([`Module::first_lane_loops_once`]).
struct Turns<'a> {
    m: &'a Module,
    compares: &'a [u32],
    turns: &'a HashSet<u32>,
    goes: &'a HashMap<u32, (V, V)>,
}

impl Turns<'_> {
    /// Whether `v` holds on a turn where the compares hold as the bits of `held` say. The cap
    /// on the turns is what it is on each of the first 64.
    fn holds(&self, v: V, held: u32, depth: u32) -> Option<bool> {
        if let Some(k) = self.m.int_value(v) {
            return Some(k != 0);
        }
        let V::Inst(i) = v else { return None };
        if let Some(n) = self.compares.iter().position(|&a| a == i) {
            return Some(held >> n & 1 != 0);
        }
        if depth == 0 {
            return None;
        }
        let of = |v: V| self.holds(v, held, depth - 1);
        match self.m.insts[i as usize].op {
            Op::Bin(Bin::And, a, b) => match (of(a), of(b)) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            },
            Op::Bin(Bin::Or, a, b) => match (of(a), of(b)) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            },
            Op::Bin(Bin::Xor, a, b) => Some(of(a)? != of(b)?),
            Op::Select(c, a, b) => {
                if of(c)? {
                    of(a)
                } else {
                    of(b)
                }
            }
            Op::Cmp(p, a, k) => {
                let k = self.m.int_value(k)?;
                if !self.turns.iter().any(|t| self.goes[t].1 == a) || !(65..=i64::from(i32::MAX)).contains(&k) {
                    return None;
                }
                match p {
                    pred::IULT | pred::SLT => Some(true),
                    pred::IUGE | pred::SGE => Some(false),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

impl Jam<'_> {
    /// Value `v` of the program as lane `lane` of the thread holds it (0: the first, 1: the
    /// second), seen from scope `s`.
    fn at(&self, v: V, lane: usize, mut s: usize) -> V {
        let V::Inst(i) = v else { return v };
        if !self.s.var.get(i as usize).copied().unwrap_or(false) {
            return v;
        }
        loop {
            if let Some(x) = self.scopes[s].map.get(&i) {
                return x[lane];
            }
            match self.scopes[s].up {
                Some(up) => s = up,
                None => {
                    self.lost.set(true);
                    return v;
                }
            }
        }
    }

    /// A new instruction at the end of `out`.
    fn make(&mut self, out: &mut Vec<u32>, ty: Ty, op: Op, flags: u8) -> V {
        let i = self.m.insts.len() as u32;
        self.m.insts.push(Inst { ty, op, flags });
        out.push(i);
        V::Inst(i)
    }

    /// `on ? a : b`, at the end of block `at`. Where one of them is a value nothing gave, the
    /// other: any will do for it (and the validator takes it nowhere but in a join).
    fn choose(&mut self, at: usize, on: V, a: V, b: V) -> V {
        if a == b || self.m.is_undef(b) {
            a
        } else if self.m.is_undef(a) {
            b
        } else {
            self.m.select(at, on, a, b)
        }
    }

    /// The blocks held by the same side (or by none), each with the branches it opens.
    fn level(&mut self, which: Option<(usize, usize)>, s: usize) {
        let blocks: Vec<usize> = self.s.order.iter().copied().filter(|&b| self.s.level[b] == which).collect();
        for b in blocks {
            self.block(b, s);
        }
    }

    fn block(&mut self, b: usize, s: usize) {
        if !self.joins.contains(&b) {
            // (the joins of a per-lane branch are made with it)
            let mut phis = Vec::new();
            for i in std::mem::take(&mut self.m.blocks[b].phis) {
                phis.push(i);
                if self.s.var[i as usize] {
                    let inst = self.m.insts[i as usize].clone();
                    let second = self.make(&mut phis, inst.ty, inst.op, inst.flags);
                    let V::Inst(id) = second else { unreachable!() };
                    self.later.push((i, 0, s, i));
                    self.later.push((id, 1, s, i));
                    self.know(i, [V::Inst(i), second], s);
                }
            }
            self.m.blocks[b].phis = phis;
        }
        let body = std::mem::take(&mut self.m.blocks[b].body);
        let mut out = Vec::with_capacity(body.len() * 2);
        for i in body {
            self.inst(i, s, &mut out);
        }
        self.m.blocks[b].body = out;
        if let Some(Term::CondBr(V::Inst(c), t, f)) = self.m.blocks[b].term
            && self.s.var[c as usize]
        {
            if t == f {
                // (either way the same place: nothing to decide)
                self.m.terminate(b, Term::Br(t));
            } else if let Some(turn) = self.s.turns.get(&b).copied() {
                self.turn(b, turn, V::Inst(c), s);
            } else if let Some(fork) = self.s.forks.remove(&b) {
                self.fork(b, &fork, V::Inst(c), [t, f], s);
            } else {
                self.lost.set(true);
            }
        }
    }

    fn inst(&mut self, i: u32, s: usize, out: &mut Vec<u32>) {
        let i32t = self.m.int(32);
        if i == self.tid {
            // (thread `t` of the half carries lanes `t` and `t + 32` of the first 64 and, past
            // 32, of the next 64: the fold's second pass)
            out.push(i);
            let t = V::Inst(i);
            let k32 = self.m.i32(32);
            let first = if self.threads == 128 {
                let next = self.make(out, i32t, Op::Bin(Bin::And, t, k32), 0);
                self.make(out, i32t, Op::Bin(Bin::Add, t, next), 0)
            } else {
                t
            };
            let second = self.make(out, i32t, Op::Bin(Bin::Add, first, k32), 0);
            self.scopes[s].map.insert(i, [first, second]);
            return;
        }
        let read = matches!(self.was[i as usize].op, Op::Call(..))
            && self.m.class(&self.effects, i) == opt::Effect::Reads;
        if !self.s.var[i as usize] {
            self.done.once += u32::from(read);
            out.push(i);
            return;
        }
        self.done.each += u32::from(read);
        if self.m.dx_code(i) == Some(COUNTS) {
            // (the counts thread 0 computes: its first lane's)
            let mut op = self.m.insts[i as usize].op.clone();
            map_operands(&mut op, |v| *v = self.at(*v, 0, s));
            self.m.insts[i as usize].op = op;
            out.push(i);
            return;
        }
        let inst = self.m.insts[i as usize].clone();
        let mut lanes = [V::Inst(i); 2];
        for (lane, made) in lanes.iter_mut().enumerate() {
            let mut op = inst.op.clone();
            map_operands(&mut op, |v| *v = self.at(*v, lane, s));
            if lane == 0 {
                self.m.insts[i as usize].op = op;
                out.push(i);
            } else {
                *made = self.make(out, inst.ty, op, inst.flags);
            }
        }
        self.know(i, lanes, s);
    }

    /// What value `i` of the program is for each lane, from here on in scope `s`.
    fn know(&mut self, i: u32, lanes: [V; 2], s: usize) {
        let one = self.own_counts.contains(&i);
        self.scopes[s].map.insert(i, if one { [lanes[0]; 2] } else { lanes });
    }

    /// What the blocks `side` need from outside to be right for a lane that has no work there:
    /// what their reads, their outputs, their divisions and their branches are computed from.
    /// (The rest of what an idle lane computes is thrown away.) In the program's order.
    fn wanted(&self, side: &HashSet<usize>) -> Vec<u32> {
        let mut seen: HashSet<u32> = HashSet::new();
        let mut work: Vec<u32> = Vec::new();
        let mut ask = |v: V, work: &mut Vec<u32>| {
            if let V::Inst(i) = v
                && self.s.var.get(i as usize).copied().unwrap_or(false)
                && seen.insert(i)
            {
                work.push(i);
            }
        };
        for &b in side {
            for &i in &self.m.blocks[b].body {
                let inst = &self.was[i as usize];
                match &inst.op {
                    Op::Call(..) if self.touches(i) => for_each_operand(&inst.op, |v| ask(v, &mut work)),
                    Op::Load(p) => ask(*p, &mut work),
                    Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, a, d) if self.m.int_bits(inst.ty).is_some() => {
                        ask(*a, &mut work);
                        ask(*d, &mut work);
                    }
                    _ => {}
                }
            }
            if let Some(Term::CondBr(c, ..)) = self.m.blocks[b].term {
                ask(c, &mut work);
            }
        }
        let mut out = Vec::new();
        #[cfg(test)]
        if BROKEN.get() == 1 {
            work.clear();
        }
        while let Some(i) = work.pop() {
            let inside = side.contains(&self.s.home[i as usize]);
            let inst = &self.was[i as usize];
            // (a descriptor or an address is made again from the numbers it is made of)
            if inside || !self.m.plain_number(inst.ty) {
                for_each_operand(&inst.op, |v| ask(v, &mut work));
            }
            if !inside {
                out.push(i);
            }
        }
        out.sort_unstable_by_key(|&i| self.s.seq[i as usize]);
        out
    }

    /// Whether call `i` is more than arithmetic on numbers: it reads or writes (a constant
    /// buffer too, whose reads are as good as arithmetic to the clean-up but not at any row), or
    /// takes or makes a descriptor.
    fn touches(&self, i: u32) -> bool {
        let inst = &self.was[i as usize];
        let mut other = self.m.class(&self.effects, i) != opt::Effect::Pure || !self.m.plain_number(inst.ty);
        if let Op::Call(_, args) = &inst.op {
            other |= args.iter().any(|&a| !self.m.plain_number(self.m.type_of(a)));
        }
        other
    }

    /// The per-lane branch at the end of `h`: each side run when either lane takes it.
    fn fork(&mut self, h: usize, fork: &Fork, c: V, to: [usize; 2], s: usize) {
        let join = fork.join;
        let on = [self.at(c, 0, s), self.at(c, 1, s)];
        let joined: Vec<(u32, Ty, Vec<(V, usize)>)> = std::mem::take(&mut self.m.blocks[join].phis)
            .into_iter()
            .map(|p| {
                let inst = &self.was[p as usize];
                let Op::Phi(inc) = &inst.op else { unreachable!("a join") };
                (p, inst.ty, inc.clone())
            })
            .collect();
        // what each lane has if it goes straight to the join
        let mut have: Vec<Option<[V; 2]>> = joined
            .iter()
            .map(|(_, _, inc)| inc.iter().find(|x| x.1 == h).map(|x| [self.at(x.0, 0, s), self.at(x.0, 1, s)]))
            .collect();
        let mut left = fork.sides.iter().filter(|b| !b.is_empty()).count();
        let mut cur = h;
        for (k, blocks) in fork.sides.iter().enumerate() {
            if blocks.is_empty() {
                continue;
            }
            left -= 1;
            let after = if left == 0 { join } else { self.m.new_block() };
            let run = if k == 0 {
                on
            } else {
                let yes = self.m.bool(true);
                [self.m.bin(cur, Bin::Xor, on[0], yes), self.m.bin(cur, Bin::Xor, on[1], yes)]
            };
            let any = self.m.bin(cur, Bin::Or, run[0], run[1]);
            let (enter, leave) = (self.m.new_block(), self.m.new_block());
            self.m.terminate(cur, Term::CondBr(any, enter, after));
            let side: HashSet<usize> = blocks.iter().copied().collect();
            let inner = self.scopes.len();
            self.scopes.push(Scope { up: Some(s), map: HashMap::new() });
            for i in self.wanted(&side) {
                self.take_over(i, enter, run, s, inner);
            }
            self.m.terminate(enter, Term::Br(to[k]));
            for p in self.m.blocks[to[k]].phis.clone() {
                if let Op::Phi(inc) = &mut self.m.insts[p as usize].op {
                    inc.iter_mut().filter(|x| x.1 == h).for_each(|x| x.1 = enter);
                }
            }
            self.level(Some((h, k)), inner);
            for &x in blocks {
                if self.s.level[x] == Some((h, k)) {
                    self.m.retarget(x, join, leave);
                }
            }
            // what the side gives each lane, and with it what the lane has
            for (n, (_, ty, inc)) in joined.iter().enumerate() {
                let mut now = [V::Const(0); 2];
                for (lane, v) in now.iter_mut().enumerate() {
                    let ways: Vec<(V, usize)> =
                        inc.iter().filter(|x| side.contains(&x.1)).map(|&(v, q)| (self.at(v, lane, inner), q)).collect();
                    let Some(&(first, _)) = ways.first() else {
                        self.lost.set(true);
                        return;
                    };
                    *v = if ways.iter().all(|x| x.0 == first) {
                        first
                    } else {
                        let p = self.m.phi(leave, *ty);
                        self.m.set_phi(p, ways);
                        p
                    };
                }
                let mut made = now;
                for (lane, v) in made.iter_mut().enumerate() {
                    let (before, inside) = match have[n] {
                        Some(had) => (had[lane], self.choose(leave, run[lane], now[lane], had[lane])),
                        None => (self.m.undef(*ty), now[lane]),
                    };
                    let p = self.m.phi(after, *ty);
                    self.m.set_phi(p, vec![(before, cur), (inside, leave)]);
                    *v = p;
                }
                have[n] = Some(made);
            }
            self.m.terminate(leave, Term::Br(after));
            cur = after;
        }
        for ((p, _, _), v) in joined.iter().zip(have) {
            match v {
                Some(v) => self.know(*p, v, s),
                None => self.lost.set(true),
            }
        }
    }

    /// Value `i` from outside a side, for the blocks of the side: the working lane's where the
    /// lane itself has no work there.
    fn take_over(&mut self, i: u32, enter: usize, run: [V; 2], s: usize, inner: usize) {
        let inst = self.was[i as usize].clone();
        let lanes = if self.m.plain_number(inst.ty) {
            let (a, b) = (self.at(V::Inst(i), 0, s), self.at(V::Inst(i), 1, s));
            if a == b {
                [a, b]
            } else {
                self.done.taken += 1;
                [self.choose(enter, run[0], a, b), self.choose(enter, run[1], b, a)]
            }
        } else {
            // (a call's result does not leave its block: a descriptor, or an address)
            if self.m.class(&self.effects, i) != opt::Effect::Pure {
                self.lost.set(true);
                return;
            }
            let mut out = std::mem::take(&mut self.m.blocks[enter].body);
            let mut lanes = [V::Inst(i); 2];
            for (lane, made) in lanes.iter_mut().enumerate() {
                let mut op = inst.op.clone();
                map_operands(&mut op, |v| *v = self.at(*v, lane, inner));
                *made = self.make(&mut out, inst.ty, op, inst.flags);
            }
            self.m.blocks[enter].body = out;
            lanes
        };
        self.scopes[inner].map.insert(i, lanes);
    }

    /// The block `z` that decides whether each lane goes round its loop again.
    fn turn(&mut self, z: usize, turn: Turn, c: V, s: usize) {
        let mut go = [self.at(c, 0, s), self.at(c, 1, s)];
        if !turn.round {
            let yes = self.m.bool(true);
            go = [self.m.bin(z, Bin::Xor, go[0], yes), self.m.bin(z, Bin::Xor, go[1], yes)];
        }
        for p in self.heads.get(&turn.head).cloned().unwrap_or_default() {
            let Op::Phi(inc) = &self.was[p as usize].op else { continue };
            let Some(&(next, _)) = inc.iter().find(|x| x.1 == z) else {
                self.lost.set(true);
                continue;
            };
            for (lane, &on) in go.iter().enumerate() {
                let (next, now) = (self.at(next, lane, s), self.at(V::Inst(p), lane, s));
                #[cfg(test)]
                let on = if BROKEN.get() == 2 { self.m.bool(true) } else { on };
                let v = self.choose(z, on, next, now);
                self.round.insert((p, lane), (v, z));
            }
        }
        let any = self.m.bin(z, Bin::Or, go[0], go[1]);
        let Some(Term::CondBr(_, t, f)) = self.m.blocks[z].term else { return };
        self.m.terminate(z, Term::CondBr(any, turn.head, if turn.round { f } else { t }));
    }

    /// The joins, now that every value has its two lanes.
    fn settle(&mut self) {
        for (id, lane, s, from) in std::mem::take(&mut self.later) {
            let mut op = self.m.insts[id as usize].op.clone();
            let Op::Phi(inc) = &mut op else {
                self.lost.set(true);
                continue;
            };
            let round = self.round.get(&(from, lane)).copied();
            for e in inc.iter_mut() {
                e.0 = match round {
                    Some((v, z)) if e.1 == z => v,
                    _ => self.at(e.0, lane, s),
                };
            }
            self.m.insts[id as usize].op = op;
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The programs a translation of this thread brings to the fold, with the passes each would
    /// go round, as they are before the jam: for the tests over the title's own.
    pub(super) static SEEN: std::cell::RefCell<Option<Vec<(Module, u32, bool)>>> = const { std::cell::RefCell::new(None) };
    /// What a test breaks on purpose, to see that the comparison notices: 1, an idle lane keeps
    /// its own values; 2, a lane done with a loop goes on.
    static BROKEN: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn seen(m: &Module, passes: u32, counted: bool) {
    SEEN.with_borrow_mut(|s| {
        if let Some(s) = s {
            s.push((m.clone(), passes, counted));
        }
    });
}

#[cfg(test)]
pub(super) mod jam_tests;
