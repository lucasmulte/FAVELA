//! FAVELA s27-shader (22/12, `LARP_LDS_JOIN`): the group barriers the lowering puts around the
//! group-memory accesses of a console wave64 program split into host waves of 32, left out
//! where nothing on one side of them can disturb anything on the other.
//!
//! The lowering has the two halves of a console wave meet before every write of group memory,
//! as another half may still read, or write, the same dword. A title that clears its group
//! memory with four hundred stores in a row then waits for the whole thread group four hundred
//! times (`CS_WriteRTClassificationResults` 4e9b58cc637d9272: 422 barriers, the console has 3).
//!
//! A barrier is left out only if no access that may lie before it (since the last barrier kept,
//! on any way) conflicts with one that may lie after it (up to the next barrier kept, on any
//! way). Two accesses of group memory do not conflict if both read, if both store the same
//! integer constant (whichever comes last, the dword holds it), or if both are the same
//! commutative atomic with its result unread. Which dwords they touch is not looked at, so
//! nothing rests on an address. Accesses of writable views count too: a write on one side keeps
//! the barrier if the other side touches any. Barriers of the console's own program are never
//! candidates.

use super::{Module, Op, Rmw, Term, TypeDef, V, successors};

/// The bit of a barrier's mode that waits for the group's threads.
const WAIT: i64 = 1;
/// The address space of thread-group shared memory.
const GROUP_SPACE: u32 = 3;

/// The writes of group memory in a stretch between barriers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Writes {
    #[default]
    None,
    /// Stores of this one integer constant alone.
    Same(V),
    /// This commutative atomic alone, its results unread.
    Atomic(u8),
    Mixed,
}

/// What a stretch between barriers does to memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Stretch {
    reads: bool,
    writes: Writes,
    /// Reads of views (which may be writable ones), and writes.
    view_reads: bool,
    view_writes: bool,
}

impl Stretch {
    fn with(self, o: Stretch) -> Stretch {
        let writes = match (self.writes, o.writes) {
            (Writes::None, w) | (w, Writes::None) => w,
            (a, b) if a == b => a,
            _ => Writes::Mixed,
        };
        Stretch {
            reads: self.reads || o.reads,
            writes,
            view_reads: self.view_reads || o.view_reads,
            view_writes: self.view_writes || o.view_writes,
        }
    }

    /// Whether everything here may run in any order with everything in `o`.
    fn free_with(self, o: Stretch) -> bool {
        let writes = |s: Stretch| s.writes != Writes::None;
        if self.view_writes && (o.view_reads || o.view_writes) || o.view_writes && self.view_reads {
            return false;
        }
        if writes(self) && o.reads || self.reads && writes(o) {
            return false;
        }
        !(writes(self) && writes(o)) || self.with(o).writes != Writes::Mixed
    }
}

/// One thing of a block that counts here, in order.
#[derive(Clone, Copy)]
enum Event {
    Access(Stretch),
    /// A barrier that waits for the group: its index among those found.
    Barrier(usize),
}

impl Module {
    /// How many of the module's group barriers wait for the group's threads.
    pub(crate) fn waits(&self) -> u32 {
        let bodies = self.blocks.iter().flat_map(|b| &b.body);
        bodies.filter(|&&i| self.waits_for_group(i)).count() as u32
    }

    /// Of `candidates`, those that every console wave of a group which goes on past them has
    /// passed equally often: in no loop, and with no way round them to another barrier.
    pub(crate) fn steady_meetings(&self, candidates: &[u32]) -> Vec<u32> {
        let n = self.blocks.len();
        let succ: Vec<Vec<usize>> = self.blocks.iter().map(|b| successors(b.term).to_vec()).collect();
        let mut pred: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (b, s) in succ.iter().enumerate() {
            for &t in s {
                pred[t].push(b);
            }
        }
        let walk = |from: &[usize], edges: &[Vec<usize>]| -> Vec<bool> {
            let mut seen = vec![false; n];
            let mut stack = from.to_vec();
            while let Some(b) = stack.pop() {
                if !std::mem::replace(&mut seen[b], true) {
                    stack.extend(edges[b].iter().copied());
                }
            }
            seen
        };
        let waiting: Vec<usize> =
            (0..n).filter(|&b| self.blocks[b].body.iter().any(|&i| self.waits_for_group(i))).collect();
        let meets = walk(&waiting, &pred);
        // Per block with a barrier: whether it is in a loop, and what is reached from the entry
        // without it.
        let round: Vec<bool> = waiting.iter().map(|&w| walk(&succ[w], &succ)[w]).collect();
        let without: Vec<Vec<bool>> = waiting
            .iter()
            .map(|&w| {
                let mut edges = succ.clone();
                edges[w].clear();
                walk(&[0], &edges)
            })
            .collect();
        let after: Vec<Vec<bool>> = waiting.iter().map(|&w| walk(&[w], &succ)).collect();
        let mut out = Vec::new();
        for b in 0..n {
            let here: Vec<u32> = self.blocks[b].body.iter().copied().filter(|i| candidates.contains(i)).collect();
            if here.is_empty() || walk(&succ[b], &succ)[b] {
                continue;
            }
            let to = walk(&[b], &pred);
            let leaves = |d: usize| to[d] && d != b && succ[d].iter().any(|&t| !to[t]);
            // A wave that goes another way never comes to a barrier again...
            let ends = (0..n).filter(|&d| leaves(d)).all(|d| succ[d].iter().all(|&t| to[t] || !meets[t]));
            // ...and where it turns off, every wave has passed the same barriers: none of them in
            // a loop, none on some ways there only.
            let level = (0..n).filter(|&d| leaves(d)).all(|d| {
                waiting
                    .iter()
                    .enumerate()
                    .filter(|&(k, _)| after[k][d])
                    .all(|(k, &w)| !round[k] && (w == d || w == 0 || !without[k][d]))
            });
            if ends && level {
                out.extend(here);
            }
        }
        out
    }

    fn waits_for_group(&self, i: u32) -> bool {
        self.dx_code(i) == Some(80)
            && matches!(&self.insts[i as usize].op, Op::Call(_, args)
                if args.get(1).and_then(|&m| self.int_value(m)).is_none_or(|m| m & WAIT != 0))
    }

    fn in_group_memory(&self, ptr: V) -> bool {
        // (a pointer whose space is not known is taken to be group memory)
        !matches!(self.types[self.type_of(ptr).0 as usize], TypeDef::Ptr(_, space) if space != GROUP_SPACE)
    }

    /// What instruction `i` does to memory. `read`: per instruction, whether its result is used.
    fn access(&self, i: u32, read: &[bool]) -> Stretch {
        let mut s = Stretch::default();
        match &self.insts[i as usize].op {
            Op::Load(p) if self.in_group_memory(*p) => s.reads = true,
            Op::Store(p, v) if self.in_group_memory(*p) => {
                s.writes = if self.int_value(*v).is_some() { Writes::Same(*v) } else { Writes::Mixed };
            }
            Op::AtomicRmw(op, p, _) if self.in_group_memory(*p) => {
                s.writes = if read[i as usize] || *op == Rmw::Xchg { Writes::Mixed } else { Writes::Atomic(*op as u8) };
            }
            Op::CmpXchg(p, ..) if self.in_group_memory(*p) => s.writes = Writes::Mixed,
            Op::Call(f, _) => {
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                let has = |all: &[&str]| all.iter().any(|p| name.starts_with(p));
                if has(&["bufferLoad", "rawBufferLoad", "textureLoad"]) {
                    s.view_reads = true;
                } else if self.funcs[*f as usize].attr != Some(super::Attr::ReadNone)
                    // (reads of lanes alone; samples and constant views count as reads of views,
                    // as nothing here proves that no writable view shows the same memory)
                    && !has(&["wave", "quad", "barrier"])
                {
                    s.view_reads = true;
                    s.view_writes = self.funcs[*f as usize].attr != Some(super::Attr::ReadOnly);
                }
            }
            _ => {}
        }
        s
    }

    /// Leaves out those of the barriers `candidates` (instructions the lowering made to order
    /// group memory between host waves) that order nothing (see the module notes), and says how
    /// many.
    pub(crate) fn drop_idle_meetings(&mut self, candidates: &[u32]) -> u32 {
        let n = self.blocks.len();
        let mut read = vec![false; self.insts.len()];
        for &i in self.blocks.iter().flat_map(|b| b.phis.iter().chain(&b.body)) {
            super::for_each_operand(&self.insts[i as usize].op, |v| {
                if let V::Inst(x) = v {
                    read[x as usize] = true;
                }
            });
        }
        for b in &self.blocks {
            if let Some(Term::CondBr(V::Inst(x), ..)) = b.term {
                read[x as usize] = true;
            }
        }
        let mut barriers: Vec<u32> = Vec::new();
        let mut events: Vec<Vec<Event>> = Vec::with_capacity(n);
        for b in &self.blocks {
            let mut list = Vec::new();
            for &i in &b.body {
                if self.waits_for_group(i) {
                    list.push(Event::Barrier(barriers.len()));
                    barriers.push(i);
                } else {
                    let a = self.access(i, &read);
                    if a != Stretch::default() {
                        list.push(Event::Access(a));
                    }
                }
            }
            events.push(list);
        }
        let mut kept = vec![true; barriers.len()];
        let mut open: Vec<usize> = (0..barriers.len()).filter(|&k| candidates.contains(&barriers[k])).collect();
        if open.is_empty() {
            return 0;
        }
        let succ: Vec<Vec<usize>> = self.blocks.iter().map(|b| successors(b.term).to_vec()).collect();
        let mut pred = vec![Vec::new(); n];
        for (b, s) in succ.iter().enumerate() {
            for &t in s {
                pred[t].push(b);
            }
        }
        // Per barrier kept, what may lie between it and the next one kept, one way or the other.
        let side = |kept: &[bool], ahead: bool| -> Vec<Stretch> {
            let through = |b: usize, mut s: Stretch, mut at: Option<&mut Vec<Stretch>>| {
                let mut step = |e: &Event| match *e {
                    Event::Access(a) => s = s.with(a),
                    Event::Barrier(k) if kept[k] => {
                        if let Some(at) = at.as_deref_mut() {
                            at[k] = s;
                        }
                        s = Stretch::default();
                    }
                    Event::Barrier(_) => {}
                };
                if ahead { events[b].iter().rev().for_each(&mut step) } else { events[b].iter().for_each(&mut step) }
                s
            };
            let to = if ahead { &pred } else { &succ };
            let mut entry = vec![Stretch::default(); n];
            loop {
                let mut changed = false;
                for k in 0..n {
                    let b = if ahead { n - 1 - k } else { k };
                    let out = through(b, entry[b], None);
                    for &t in &to[b] {
                        let joined = entry[t].with(out);
                        if joined != entry[t] {
                            entry[t] = joined;
                            changed = true;
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
            let mut at = vec![Stretch::default(); kept.len()];
            for (b, &s) in entry.iter().enumerate() {
                through(b, s, Some(&mut at));
            }
            at
        };
        // One at a time: each one left out makes the stretches around it one. A barrier that
        // must stay now must stay later too (stretches only grow), so each is asked once.
        let mut dropped = 0;
        open.reverse();
        let (mut before, mut after) = (side(&kept, false), side(&kept, true));
        while let Some(k) = open.pop() {
            if before[k].free_with(after[k]) {
                kept[k] = false;
                dropped += 1;
                before = side(&kept, false);
                after = side(&kept, true);
            }
        }
        if dropped > 0 {
            let gone: std::collections::HashSet<u32> =
                barriers.iter().zip(&kept).filter(|(_, k)| !**k).map(|(&i, _)| i).collect();
            for b in &mut self.blocks {
                b.body.retain(|i| !gone.contains(i));
            }
        }
        dropped
    }
}

#[cfg(test)]
mod fuzz;

#[cfg(test)]
mod tests {
    use super::super::{Attr, Module, Rmw, Term, V, pred};

    struct T {
        m: Module,
        lds: V,
        bar: V,
        load_view: V,
        store_view: V,
        made: Vec<u32>,
    }

    fn t() -> T {
        let mut m = Module::default();
        let (i32t, void) = (m.int(32), m.void());
        let arr = m.array(64, i32t);
        let lds = m.global("lds", arr, 3);
        let f = m.func_ty(void, vec![i32t, i32t]);
        let bar = m.function("dx.op.barrier", f, Some(Attr::NoDuplicate), false);
        let f = m.func_ty(i32t, vec![i32t, i32t]);
        let load_view = m.function("dx.op.rawBufferLoad.i32", f, Some(Attr::ReadOnly), false);
        let f = m.func_ty(void, vec![i32t, i32t]);
        let store_view = m.function("dx.op.rawBufferStore.i32", f, Some(Attr::NoUnwind), false);
        let main = m.func_ty(void, vec![]);
        m.function("main", main, None, true);
        T { m, lds, bar, load_view, store_view, made: Vec::new() }
    }

    impl T {
        fn meet(&mut self, b: usize) {
            let (op, mode) = (self.m.i32(80), self.m.i32(9));
            let V::Inst(i) = self.m.call(b, self.bar, vec![op, mode]) else { panic!() };
            self.made.push(i);
        }
        fn at(&mut self, b: usize, k: u32) -> V {
            let k = self.m.i32(k);
            self.m.element(b, self.lds, k)
        }
        fn put(&mut self, b: usize, k: u32, v: u32) {
            let (p, v) = (self.at(b, k), self.m.i32(v));
            self.m.store(b, p, v);
        }
        fn get(&mut self, b: usize, k: u32) -> V {
            let p = self.at(b, k);
            self.m.load(b, p)
        }
        fn add(&mut self, b: usize, op: Rmw) -> V {
            let (p, one) = (self.at(b, 0), self.m.i32(1));
            self.m.atomic(b, op, p, one)
        }
        /// (left out, left)
        fn run(mut self) -> (u32, u32) {
            let made = self.made.clone();
            let n = self.m.drop_idle_meetings(&made);
            (n, self.m.waits())
        }
    }

    #[test]
    fn stores_of_one_constant_need_no_meeting_between_them() {
        let mut t = t();
        let b = t.m.new_block();
        for k in 0..8 {
            t.meet(b);
            t.put(b, k, 0);
        }
        t.meet(b);
        t.get(b, 0);
        t.m.terminate(b, Term::Ret);
        // (the one between the stores and the read stays)
        assert_eq!(t.run(), (8, 1));
    }

    #[test]
    fn stores_of_two_constants_keep_theirs() {
        let mut t = t();
        let b = t.m.new_block();
        t.put(b, 0, 0);
        t.meet(b);
        t.put(b, 0, 1);
        t.m.terminate(b, Term::Ret);
        assert_eq!(t.run(), (0, 1));
    }

    #[test]
    fn a_read_and_a_write_keep_theirs_either_way() {
        for write_first in [false, true] {
            let mut t = t();
            let b = t.m.new_block();
            if write_first { t.put(b, 0, 0) } else { drop(t.get(b, 0)) }
            t.meet(b);
            if write_first { drop(t.get(b, 0)) } else { t.put(b, 0, 0) }
            t.m.terminate(b, Term::Ret);
            assert_eq!(t.run(), (0, 1));
        }
    }

    #[test]
    fn leaving_two_out_never_joins_what_one_of_them_ordered() {
        // read | nothing | write: one of the two must stay
        let mut t = t();
        let b = t.m.new_block();
        t.get(b, 0);
        t.meet(b);
        t.meet(b);
        t.put(b, 0, 0);
        t.m.terminate(b, Term::Ret);
        assert_eq!(t.run(), (1, 1));
    }

    #[test]
    fn atomics_commute_only_alike_and_unread() {
        let mut t1 = t();
        let b = t1.m.new_block();
        t1.add(b, Rmw::Add);
        t1.meet(b);
        t1.add(b, Rmw::Add);
        t1.m.terminate(b, Term::Ret);
        assert_eq!(t1.run(), (1, 0));
        let mut t2 = t();
        let b = t2.m.new_block();
        t2.add(b, Rmw::Add);
        t2.meet(b);
        t2.add(b, Rmw::UMax);
        t2.m.terminate(b, Term::Ret);
        assert_eq!(t2.run(), (0, 1));
        let mut t3 = t();
        let b = t3.m.new_block();
        let old = t3.add(b, Rmw::Add);
        t3.meet(b);
        t3.add(b, Rmw::Add);
        let (p, _) = (t3.at(b, 5), ());
        t3.m.store(b, p, old);
        t3.m.terminate(b, Term::Ret);
        assert_eq!(t3.run(), (0, 1));
        let mut t4 = t();
        let b = t4.m.new_block();
        t4.add(b, Rmw::Xchg);
        t4.meet(b);
        t4.add(b, Rmw::Xchg);
        t4.m.terminate(b, Term::Ret);
        assert_eq!(t4.run(), (0, 1));
    }

    #[test]
    fn a_loop_brings_its_end_round_to_its_start() {
        // loop { meet; write } : the write meets itself, the same constant: goes.
        // loop { meet; write; read } : the read of one round and the write of the next: stays.
        for (read, want) in [(false, (1, 0)), (true, (0, 1))] {
            let mut t = t();
            let (a, l, e) = (t.m.new_block(), t.m.new_block(), t.m.new_block());
            t.m.terminate(a, Term::Br(l));
            t.meet(l);
            t.put(l, 0, 0);
            if read {
                t.get(l, 1);
            }
            let (x, y) = (t.m.i32(0), t.m.i32(1));
            let c = t.m.cmp(l, pred::EQ, x, y);
            t.m.terminate(l, Term::CondBr(c, l, e));
            t.m.terminate(e, Term::Ret);
            assert_eq!(t.run(), want);
        }
    }

    #[test]
    fn an_access_on_one_way_only_counts() {
        let mut t = t();
        let (a, w, j) = (t.m.new_block(), t.m.new_block(), t.m.new_block());
        let (x, y) = (t.m.i32(0), t.m.i32(1));
        let c = t.m.cmp(a, pred::EQ, x, y);
        t.m.terminate(a, Term::CondBr(c, w, j));
        t.put(w, 0, 0);
        t.m.terminate(w, Term::Br(j));
        t.meet(j);
        t.get(j, 0);
        t.m.terminate(j, Term::Ret);
        assert_eq!(t.run(), (0, 1));
    }

    #[test]
    fn views_written_on_one_side_and_touched_on_the_other_keep_it() {
        for (first_writes, second_writes, want) in [(true, false, 0), (false, true, 0), (true, true, 0), (false, false, 1)] {
            let mut t = t();
            let b = t.m.new_block();
            let z = t.m.i32(0);
            let (r, w) = (t.load_view, t.store_view);
            t.m.call(b, if first_writes { w } else { r }, vec![z, z]);
            t.meet(b);
            t.m.call(b, if second_writes { w } else { r }, vec![z, z]);
            t.m.terminate(b, Term::Ret);
            assert_eq!(t.run().0, want);
        }
    }

    #[test]
    fn a_group_of_several_waves_keeps_the_meetings_of_one_way_of_a_branch() {
        // a -> (x: meet | y: meet) -> j: meet, then l: loop { meet } -> e. Two waves of a group
        // may take different ways and go round a different number of times: only j's may go.
        let mut t = t();
        let [a, x, y, j, l, e] = std::array::from_fn(|_| t.m.new_block());
        let (z, o) = (t.m.i32(0), t.m.i32(1));
        let c = t.m.cmp(a, pred::EQ, z, o);
        t.m.terminate(a, Term::CondBr(c, x, y));
        for b in [x, y, j, l] {
            t.meet(b);
        }
        t.m.terminate(x, Term::Br(j));
        t.m.terminate(y, Term::Br(j));
        t.m.terminate(j, Term::Br(l));
        t.m.terminate(l, Term::CondBr(c, l, e));
        t.m.terminate(e, Term::Ret);
        let steady = t.m.steady_meetings(&t.made);
        assert_eq!(steady, [t.made[2]]);
    }

    #[test]
    fn a_wave_that_met_on_one_arm_and_leaves_before_the_next_keeps_the_next() {
        // a -> (x: meet | y) -> d -> (b: meet | z) -> e. One wave takes x and z, another y and b:
        // both pass one barrier. Without b's the first would wait at x alone.
        let mut t = t();
        let [a, x, y, d, b, z, e] = std::array::from_fn(|_| t.m.new_block());
        let (o, i) = (t.m.i32(0), t.m.i32(1));
        let c = t.m.cmp(a, pred::EQ, o, i);
        t.m.terminate(a, Term::CondBr(c, x, y));
        t.meet(x);
        t.meet(b);
        t.m.terminate(x, Term::Br(d));
        t.m.terminate(y, Term::Br(d));
        t.m.terminate(d, Term::CondBr(c, b, z));
        t.m.terminate(b, Term::Br(e));
        t.m.terminate(z, Term::Br(e));
        t.m.terminate(e, Term::Ret);
        assert!(t.m.steady_meetings(&t.made).is_empty());
    }

    #[test]
    fn a_barrier_not_named_stays() {
        let mut t = t();
        let b = t.m.new_block();
        t.meet(b);
        t.made.clear();
        t.m.terminate(b, Term::Ret);
        assert_eq!(t.run(), (0, 1));
    }
}
