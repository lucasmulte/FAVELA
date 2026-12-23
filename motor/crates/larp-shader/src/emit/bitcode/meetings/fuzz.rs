//! Tests only: what [`Module::drop_idle_meetings`] leaves out, checked against an interpreter
//! of thread groups on small random programs.
//!
//! A group is two host waves of one or two lanes. Its threads run in every interleaving of
//! their memory accesses (of the threads one by one, or of waves whose lanes go in step), and
//! what can be seen of a run is its outcome: the memory at the end and the values each thread
//! read, in order. The rule is right if every outcome of the program without the barriers
//! was already one of the program with them.
//!
//! The interleavings are all walked while a program has few states ([`STATES`]). Past that, the
//! program without the barriers is run at random, and each outcome looked for in the
//! interleavings of the one with them, following only runs that have read the same so far.
//!
//! Memory here is sequentially consistent: that a host may show the writes of one thread to
//! another out of order between two barriers is not modelled.

use std::collections::{BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::super::{Attr, Bin, Module, Op, Rmw, Term, V, for_each_operand, pred};

const HOST_WAVES: usize = 2;
/// Dwords of group memory, and after them the one dword of a writable view.
const DWORDS: usize = 2;
const MEM: usize = DWORDS + 1;
/// What memory holds at the start (nothing the programs store as a constant).
const START: [u32; MEM] = [71, 72, 73];
/// States walked before a search is given up.
const STATES: usize = 6_000;
/// Random runs of a program with too many states.
const WALKS: usize = 12;
/// Random programs whose barriers are left out by the rule, and by hand.
const SEEDS: u64 = 400;
const SEEDS_BY_HAND: u64 = 120;

const TID: &str = "dx.op.flattenedThreadIdInGroup.i32";
const UNIFORM: &str = "dx.op.cbufferLoad.i32";
/// Notes a value the thread read (no memory of its own, so nothing to the rule).
const SINK: &str = "dx.op.sink.i32";
const BARRIER: &str = "dx.op.barrier";
const VIEW_LOAD: &str = "dx.op.rawBufferLoad.i32";
const VIEW_STORE: &str = "dx.op.rawBufferStore.i32";

/// A xorshift generator.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
}

// ---- programs ----

/// A module in the making, with the functions its programs call.
struct Kit {
    m: Module,
    lds: V,
    tid: V,
    uniform: V,
    sink: V,
    barrier: V,
    view_load: V,
    view_store: V,
    /// The candidate barriers, and those of them inside a loop.
    made: Vec<u32>,
    looped: Vec<u32>,
}

impl Kit {
    fn new() -> Kit {
        let mut m = Module::default();
        let (i32t, void) = (m.int(32), m.void());
        let words = m.array(DWORDS as u32, i32t);
        let lds = m.global("lds", words, super::GROUP_SPACE);
        let get = m.func_ty(i32t, vec![i32t]);
        let put = m.func_ty(void, vec![i32t, i32t]);
        let tid = m.function(TID, get, Some(Attr::ReadNone), false);
        let uniform = m.function(UNIFORM, get, Some(Attr::ReadOnly), false);
        let sink = m.function(SINK, put, Some(Attr::ReadNone), false);
        let barrier = m.function(BARRIER, put, Some(Attr::NoDuplicate), false);
        let view_load = m.function(VIEW_LOAD, get, Some(Attr::ReadOnly), false);
        let view_store = m.function(VIEW_STORE, put, Some(Attr::NoUnwind), false);
        let main = m.func_ty(void, vec![]);
        m.function("main", main, None, true);
        Kit {
            m,
            lds,
            tid,
            uniform,
            sink,
            barrier,
            view_load,
            view_store,
            made: Vec::new(),
            looped: Vec::new(),
        }
    }

    /// The number of the thread in its group.
    fn thread(&mut self, b: usize) -> V {
        let code = self.m.i32(96);
        self.m.call(b, self.tid, vec![code])
    }

    /// A word that is the same in every thread, and that nothing here knows.
    fn word(&mut self, b: usize) -> V {
        let code = self.m.i32(58);
        self.m.call(b, self.uniform, vec![code])
    }

    /// Makes `v` part of what the thread is seen to have read.
    fn see(&mut self, b: usize, v: V) {
        let code = self.m.i32(0);
        self.m.call(b, self.sink, vec![code, v]);
    }

    /// A barrier every thread of the group waits at.
    fn wait(&mut self, b: usize) -> u32 {
        let (code, mode) = (self.m.i32(80), self.m.i32(9));
        let V::Inst(i) = self.m.call(b, self.barrier, vec![code, mode]) else {
            panic!("a call is an instruction")
        };
        i
    }

    /// One the rule may leave out.
    fn meet(&mut self, b: usize) -> u32 {
        let i = self.wait(b);
        self.made.push(i);
        i
    }

    /// The first dword of group memory.
    fn first(&mut self, b: usize) -> V {
        let zero = self.m.i32(0);
        self.m.element(b, self.lds, zero)
    }

    fn put(&mut self, b: usize, v: u32) {
        let p = self.first(b);
        let v = self.m.i32(v);
        self.m.store(b, p, v);
    }

    fn get(&mut self, b: usize) {
        let p = self.first(b);
        let v = self.m.load(b, p);
        self.see(b, v);
    }

    /// The dword of group memory with the thread's own number, or (`other`) the one beside it,
    /// which is a thread's of the other parity.
    fn beside(&mut self, b: usize, other: bool) -> V {
        let one = self.m.i32(1);
        let mut t = self.thread(b);
        if other {
            t = self.m.bin(b, Bin::Add, t, one);
        }
        let index = self.m.bin(b, Bin::And, t, one);
        self.m.element(b, self.lds, index)
    }

    fn put_beside(&mut self, b: usize, other: bool, v: u32) {
        let p = self.beside(b, other);
        let v = self.m.i32(v);
        self.m.store(b, p, v);
    }

    /// `v` exchanged there, the result unread.
    fn swap_beside(&mut self, b: usize, other: bool, v: u32) {
        let p = self.beside(b, other);
        let v = self.m.i32(v);
        self.m.atomic(b, Rmw::Xchg, p, v);
    }

    fn atomic(&mut self, b: usize, op: Rmw, v: u32) -> V {
        let p = self.first(b);
        let v = self.m.i32(v);
        self.m.atomic(b, op, p, v)
    }

    fn view_get(&mut self, b: usize) {
        let code = self.m.i32(139);
        let v = self.m.call(b, self.view_load, vec![code]);
        self.see(b, v);
    }

    fn view_put(&mut self, b: usize, v: V) {
        let code = self.m.i32(140);
        self.m.call(b, self.view_store, vec![code, v]);
    }

    /// Opens a loop after block `b`: its header, and the number of the round.
    fn open_loop(&mut self, b: usize) -> (usize, V) {
        let i32t = self.m.int(32);
        let head = self.m.new_block();
        self.m.terminate(b, Term::Br(head));
        let round = self.m.phi(head, i32t);
        (head, round)
    }

    /// Closes the loop opened after `b`, whose body ends in `end`: the block after it.
    fn close_loop(&mut self, b: usize, (head, round): (usize, V), end: usize, rounds: u32) -> usize {
        let (zero, one, rounds) = (self.m.i32(0), self.m.i32(1), self.m.i32(rounds));
        let next = self.m.bin(end, Bin::Add, round, one);
        let more = self.m.cmp(end, pred::IULT, next, rounds);
        let exit = self.m.new_block();
        self.m.terminate(end, Term::CondBr(more, head, exit));
        self.m.set_phi(round, vec![(zero, b), (next, end)]);
        exit
    }

    fn has(&self, i: u32) -> bool {
        self.m.blocks.iter().any(|b| b.body.contains(&i))
    }

    /// Takes the candidates still there out by hand, whatever they order: how many.
    fn drop_all(&mut self) -> usize {
        let left: Vec<u32> = self.made.iter().copied().filter(|&i| self.has(i)).collect();
        for b in &mut self.m.blocks {
            b.body.retain(|i| !left.contains(i));
        }
        left.len()
    }
}

/// What the accesses of a stretch mostly are, so that there is something to leave out.
#[derive(Clone, Copy)]
enum Style {
    /// Stores of one constant.
    Same,
    /// Atomics of one kind, their results unread.
    Commute,
    Read,
    /// Stores of values of the thread's own.
    Own,
    /// Exchanges.
    Swap,
    View,
    Any,
}

struct Gen {
    k: Kit,
    rng: Rng,
    tid: V,
    /// Values that dominate the block being written: a thread's own, and those the same in
    /// every thread.
    own: Vec<V>,
    even: Vec<V>,
    style: Style,
    /// The constant most stores write, and the atomic most atomics are.
    same: u32,
    op: Rmw,
    /// Accesses a thread may still make, at most.
    budget: u32,
}

const ATOMICS: [Rmw; 9] = [
    Rmw::Add,
    Rmw::Sub,
    Rmw::And,
    Rmw::Or,
    Rmw::Xor,
    Rmw::Max,
    Rmw::Min,
    Rmw::UMax,
    Rmw::UMin,
];

impl Gen {
    fn pick(&mut self, from: &[V]) -> V {
        from[self.rng.below(from.len() as u64) as usize]
    }

    fn restyle(&mut self) {
        self.style = match self.rng.below(8) {
            0 | 1 => Style::Same,
            2 => Style::Commute,
            3 => Style::Read,
            4 => Style::Own,
            5 => Style::Swap,
            6 => Style::View,
            _ => Style::Any,
        };
    }

    /// A dword of group memory: a fixed one, or one by the thread.
    fn place(&mut self, b: usize) -> V {
        let index = if self.rng.below(4) == 0 {
            let one = self.k.m.i32(1);
            self.k.m.bin(b, Bin::And, self.tid, one)
        } else {
            let k = self.rng.below(DWORDS as u64) as u32;
            self.k.m.i32(k)
        };
        self.k.m.element(b, self.k.lds, index)
    }

    /// A small constant, or a value of the thread's own as it is or plus one.
    fn value(&mut self, b: usize) -> V {
        let how = self.rng.below(4);
        if how <= 1 {
            let k = 1 + self.rng.below(3) as u32;
            return self.k.m.i32(k);
        }
        let own = self.own.clone();
        let v = self.pick(&own);
        if how == 2 {
            return v;
        }
        let one = self.k.m.i32(1);
        self.k.m.bin(b, Bin::Add, v, one)
    }

    /// `v` was read: seen, and there for what follows.
    fn seen(&mut self, b: usize, v: V) {
        self.k.see(b, v);
        self.own.push(v);
    }

    fn access(&mut self, b: usize) {
        let style = if self.rng.below(8) == 0 { Style::Any } else { self.style };
        let kind = match style {
            Style::Same => 0,
            Style::Commute => 1,
            Style::Read => 2,
            Style::Own => 4,
            Style::Swap => 6,
            Style::View => 8 + self.rng.below(2),
            Style::Any => self.rng.below(10),
        };
        if kind == 8 {
            self.k.view_get(b);
            return;
        }
        if kind == 9 {
            let v = self.value(b);
            self.k.view_put(b, v);
            return;
        }
        let p = self.place(b);
        match kind {
            0 => {
                let v = self.k.m.i32(self.same);
                self.k.m.store(b, p, v);
            }
            1 => {
                let other = self.rng.below(4) == 0;
                let op = if other { ATOMICS[self.rng.below(9) as usize] } else { self.op };
                let v = self.value(b);
                self.k.m.atomic(b, op, p, v);
            }
            2 => {
                let v = self.k.m.load(b, p);
                self.seen(b, v);
            }
            3 => {
                let v = self.k.m.i32(self.same + 1);
                self.k.m.store(b, p, v);
            }
            4 => {
                let v = self.value(b);
                self.k.m.store(b, p, v);
            }
            5 | 6 => {
                let op = if kind == 6 { Rmw::Xchg } else { ATOMICS[self.rng.below(9) as usize] };
                let v = self.value(b);
                let old = self.k.m.atomic(b, op, p, v);
                if self.rng.below(3) == 0 {
                    self.seen(b, old);
                }
            }
            _ => {
                let expected = self.value(b);
                let new = self.value(b);
                let old = self.k.m.cmpxchg(b, p, expected, new);
                if self.rng.below(2) == 0 {
                    self.seen(b, old);
                }
            }
        }
    }

    /// `n` things in a row after what block `b` holds: the block they end in. `together`:
    /// every thread comes here, so a barrier may stand here. `times`: how often it runs.
    fn run(&mut self, mut b: usize, n: u64, depth: u32, together: bool, times: u32) -> usize {
        let scope = self.own.len();
        for _ in 0..n {
            match self.rng.below(12) {
                0..=4 if together => {
                    if self.rng.below(5) == 0 {
                        self.k.wait(b);
                    } else {
                        let i = self.k.meet(b);
                        if times > 1 {
                            self.k.looped.push(i);
                        }
                    }
                    if self.rng.below(2) == 0 {
                        self.restyle();
                    }
                }
                5 if depth > 0 => b = self.branch(b, depth - 1, together, times),
                6 if depth > 0 => {
                    let l = self.k.open_loop(b);
                    self.even.push(l.1);
                    let n = 2 + self.rng.below(2);
                    let end = self.run(l.0, n, depth - 1, together, times * 2);
                    self.even.pop();
                    b = self.k.close_loop(b, l, end, 2);
                }
                _ if self.budget >= times => {
                    self.budget -= times;
                    self.access(b);
                }
                _ => {}
            }
        }
        self.own.truncate(scope);
        b
    }

    /// An `if` with two sides. The blocks are made in the order the lanes of a wave run them.
    fn branch(&mut self, b: usize, depth: u32, together: bool, times: u32) -> usize {
        let even = self.rng.below(2) == 0;
        let from = if even { self.even.clone() } else { self.own.clone() };
        let v = self.pick(&from);
        let bit = 1 << self.rng.below(2);
        let (bit, zero) = (self.k.m.i32(bit), self.k.m.i32(0));
        let x = self.k.m.bin(b, Bin::And, v, bit);
        let c = self.k.m.cmp(b, pred::EQ, x, zero);
        let yes = self.k.m.new_block();
        let n = 1 + self.rng.below(2);
        let yes_end = self.run(yes, n, depth, together && even, times);
        let no = self.k.m.new_block();
        let n = self.rng.below(2);
        let no_end = self.run(no, n, depth, together && even, times);
        let join = self.k.m.new_block();
        self.k.m.terminate(b, Term::CondBr(c, yes, no));
        self.k.m.terminate(yes_end, Term::Br(join));
        self.k.m.terminate(no_end, Term::Br(join));
        join
    }
}

/// The program of `seed` (the same instructions each time it is asked for).
fn program(seed: u64) -> Kit {
    let mut k = Kit::new();
    let mut rng = Rng::new(seed);
    let b = k.m.new_block();
    let tid = k.thread(b);
    let word = k.word(b);
    let same = 5 * rng.below(2) as u32;
    let op = ATOMICS[rng.below(9) as usize];
    let mut g = Gen {
        k,
        rng,
        tid,
        own: vec![tid],
        even: vec![word],
        style: Style::Any,
        same,
        op,
        budget: 7,
    };
    g.restyle();
    let n = 6 + g.rng.below(5);
    let end = g.run(b, n, 2, true, 1);
    g.k.m.terminate(end, Term::Ret);
    g.k
}

// ---- the group ----

/// Why a thread is not going on by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stop {
    /// Its next instruction touches memory.
    Access,
    /// It waits for the group.
    Wait,
    Done,
}

#[derive(Clone, Hash)]
struct Thread {
    block: usize,
    next: usize,
    stop: Stop,
    /// Per instruction, its last result.
    vals: Vec<u32>,
    log: Vec<u32>,
}

#[derive(Clone, Hash)]
struct State {
    mem: [u32; MEM],
    threads: Vec<Thread>,
}

/// The memory at the end, and what each thread read.
type Outcome = ([u32; MEM], Vec<Vec<u32>>);

fn outcome(s: State) -> Outcome {
    (s.mem, s.threads.into_iter().map(|t| t.log).collect())
}

fn rmw(op: Rmw, old: u32, v: u32) -> u32 {
    match op {
        Rmw::Xchg => v,
        Rmw::Add => old.wrapping_add(v),
        Rmw::Sub => old.wrapping_sub(v),
        Rmw::And => old & v,
        Rmw::Or => old | v,
        Rmw::Xor => old ^ v,
        Rmw::Max => (old as i32).max(v as i32) as u32,
        Rmw::Min => (old as i32).min(v as i32) as u32,
        Rmw::UMax => old.max(v),
        Rmw::UMin => old.min(v),
    }
}

/// How the threads of a group run.
#[derive(Debug, Clone, Copy)]
struct Shape {
    /// Lanes of each host wave.
    lanes: usize,
    /// The lanes of a wave go in step (those furthest behind first), else each by itself.
    in_step: bool,
}

const SHAPES: [Shape; 3] = [
    Shape { lanes: 1, in_step: true },
    Shape { lanes: 2, in_step: true },
    Shape { lanes: 2, in_step: false },
];

struct Group<'a> {
    m: &'a Module,
    /// Per instruction, whether something reads its result.
    read: Vec<bool>,
    shape: Shape,
    uniform: u32,
}

impl<'a> Group<'a> {
    fn new(m: &'a Module, shape: Shape, uniform: u32) -> Group<'a> {
        let mut read = vec![false; m.insts.len()];
        for inst in &m.insts {
            for_each_operand(&inst.op, |v| {
                if let V::Inst(i) = v {
                    read[i as usize] = true;
                }
            });
        }
        Group { m, read, shape, uniform }
    }

    fn eval(&self, t: &Thread, v: V) -> u32 {
        match v {
            V::Const(_) => self.m.int_value(v).expect("an integer constant") as u32,
            V::Inst(i) => t.vals[i as usize],
            _ => panic!("{v:?} has no value here"),
        }
    }

    /// Runs thread `tid` up to its next access of memory, barrier or end.
    fn settle(&self, tid: usize, t: &mut Thread) {
        loop {
            let block = &self.m.blocks[t.block];
            let Some(&i) = block.body.get(t.next) else {
                let to = match block.term {
                    Some(Term::Br(to)) => to,
                    Some(Term::CondBr(c, yes, no)) => {
                        if self.eval(t, c) != 0 { yes } else { no }
                    }
                    Some(Term::Ret) => {
                        t.stop = Stop::Done;
                        return;
                    }
                    None => panic!("block {} does not end", t.block),
                };
                let mut came: Vec<(u32, u32)> = Vec::new();
                for &p in &self.m.blocks[to].phis {
                    let Op::Phi(inc) = &self.m.insts[p as usize].op else {
                        panic!("not a phi")
                    };
                    let from = inc.iter().find(|x| x.1 == t.block).expect("a value for this way in");
                    came.push((p, self.eval(t, from.0)));
                }
                for (p, v) in came {
                    t.vals[p as usize] = v;
                }
                t.block = to;
                t.next = 0;
                continue;
            };
            if self.m.waits_for_group(i) {
                t.stop = Stop::Wait;
                return;
            }
            let v = match &self.m.insts[i as usize].op {
                Op::Bin(Bin::Add, x, y) => self.eval(t, *x).wrapping_add(self.eval(t, *y)),
                Op::Bin(Bin::And, x, y) => self.eval(t, *x) & self.eval(t, *y),
                Op::Cmp(pred::EQ, x, y) => u32::from(self.eval(t, *x) == self.eval(t, *y)),
                Op::Cmp(pred::IULT, x, y) => u32::from(self.eval(t, *x) < self.eval(t, *y)),
                // (an address is the number of its dword, a pair its first value)
                Op::Gep(_, _, index) => self.eval(t, index[1]),
                Op::Extract(pair, 0) => self.eval(t, *pair),
                Op::Load(_) | Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                    t.stop = Stop::Access;
                    return;
                }
                Op::Call(f, args) => match self.m.funcs[*f as usize].name.as_str() {
                    TID => tid as u32,
                    UNIFORM => self.uniform,
                    SINK => {
                        let v = self.eval(t, args[1]);
                        t.log.push(v);
                        0
                    }
                    VIEW_LOAD | VIEW_STORE => {
                        t.stop = Stop::Access;
                        return;
                    }
                    name => panic!("{name} is not known here"),
                },
                op => panic!("{op:?} is not known here"),
            };
            t.vals[i as usize] = v;
            t.next += 1;
        }
    }

    /// Makes the access thread `t` stopped at.
    fn access(&self, t: &mut Thread, mem: &mut [u32; MEM]) {
        let i = self.m.blocks[t.block].body[t.next];
        let old = match &self.m.insts[i as usize].op {
            Op::Load(p) => mem[self.eval(t, *p) as usize],
            Op::Store(p, v) => {
                mem[self.eval(t, *p) as usize] = self.eval(t, *v);
                0
            }
            Op::AtomicRmw(op, p, v) => {
                let at = self.eval(t, *p) as usize;
                let old = mem[at];
                mem[at] = rmw(*op, old, self.eval(t, *v));
                old
            }
            Op::CmpXchg(p, expected, new) => {
                let at = self.eval(t, *p) as usize;
                let old = mem[at];
                if old == self.eval(t, *expected) {
                    mem[at] = self.eval(t, *new);
                }
                old
            }
            Op::Call(f, _) if self.m.funcs[*f as usize].name == VIEW_LOAD => mem[DWORDS],
            Op::Call(_, args) => {
                mem[DWORDS] = self.eval(t, args[1]);
                0
            }
            op => panic!("{op:?} is no access"),
        };
        // (a result nothing reads makes no two states of one)
        t.vals[i as usize] = if self.read[i as usize] { old } else { 0 };
        t.next += 1;
    }

    /// Lets the group go on from a barrier once every thread is there.
    fn release(&self, s: &mut State) {
        while s.threads.iter().all(|t| t.stop != Stop::Access)
            && s.threads.iter().any(|t| t.stop == Stop::Wait)
        {
            let at = |t: &Thread| (t.stop, t.block, t.next);
            let first = at(&s.threads[0]);
            assert!(s.threads.iter().all(|t| at(t) == first), "a barrier not every thread comes to");
            for (tid, t) in s.threads.iter_mut().enumerate() {
                t.next += 1;
                self.settle(tid, t);
            }
        }
    }

    fn start(&self) -> State {
        let t = Thread {
            block: 0,
            next: 0,
            stop: Stop::Access,
            vals: vec![0; self.m.insts.len()],
            log: Vec::new(),
        };
        let mut s = State { mem: START, threads: vec![t; HOST_WAVES * self.shape.lanes] };
        for (tid, t) in s.threads.iter_mut().enumerate() {
            self.settle(tid, t);
        }
        self.release(&mut s);
        s
    }

    /// The threads that may make their access next, those that make it in step together.
    /// None once the group is done.
    fn movers(&self, s: &State) -> Vec<Vec<usize>> {
        let wide = if self.shape.in_step { self.shape.lanes } else { 1 };
        let at = |t: usize| (s.threads[t].block, s.threads[t].next);
        let mut all: Vec<Vec<usize>> = Vec::new();
        for w in (0..s.threads.len()).step_by(wide) {
            let ready: Vec<usize> =
                (w..w + wide).filter(|&t| s.threads[t].stop == Stop::Access).collect();
            // (blocks are numbered in the order a wave runs them)
            let first = ready.iter().map(|&t| at(t)).min();
            if let Some(first) = first {
                all.push(ready.into_iter().filter(|&t| at(t) == first).collect());
            }
        }
        all
    }

    fn step(&self, s: &State, who: &[usize]) -> State {
        let mut s = s.clone();
        for &t in who {
            self.access(&mut s.threads[t], &mut s.mem);
        }
        for &t in who {
            self.settle(t, &mut s.threads[t]);
        }
        self.release(&mut s);
        s
    }

    /// Every outcome (`wanted`: that one alone, if it is one). None: too many states.
    fn outcomes(&self, wanted: Option<&Outcome>) -> Option<BTreeSet<Outcome>> {
        let mut found = BTreeSet::new();
        // (states by their hash: two alike would hide some, under one chance in 10^11 a search)
        let mut known: HashSet<u64> = HashSet::new();
        let mut open = vec![self.start()];
        while let Some(s) = open.pop() {
            if let Some(w) = wanted
                && s.threads.iter().zip(&w.1).any(|(t, log)| !log.starts_with(&t.log))
            {
                continue;
            }
            let mut h = DefaultHasher::new();
            s.hash(&mut h);
            if !known.insert(h.finish()) {
                continue;
            }
            if known.len() > STATES {
                return None;
            }
            let movers = self.movers(&s);
            if movers.is_empty() {
                let o = outcome(s);
                if wanted.is_none_or(|w| *w == o) {
                    found.insert(o);
                    if wanted.is_some() {
                        break;
                    }
                }
                continue;
            }
            for who in &movers {
                open.push(self.step(&s, who));
            }
        }
        Some(found)
    }

    /// The outcome of one run at random. A thread mostly runs on for a while, which brings
    /// the interleavings far from the usual ones.
    fn walk(&self, rng: &mut Rng) -> Outcome {
        let mut s = self.start();
        let mut turn = 0;
        loop {
            let movers = self.movers(&s);
            if movers.is_empty() {
                return outcome(s);
            }
            if rng.below(4) == 0 {
                turn = rng.below(4) as usize;
            }
            s = self.step(&s, &movers[turn % movers.len()]);
        }
    }
}

/// How the comparisons were made: groups with every state walked, groups run at random, and
/// outcomes of those that were not found nor ruled out.
#[derive(Debug, Default)]
struct Tally {
    whole: usize,
    sampled: usize,
    open: usize,
}

/// An outcome of `after` that `before` cannot have, `after` being `before` without some of its
/// barriers.
fn new_outcome(
    before: &Module,
    after: &Module,
    uniform: u32,
    tally: &mut Tally,
) -> Option<(Shape, Outcome)> {
    for shape in SHAPES {
        let old = Group::new(before, shape, uniform);
        let new = Group::new(after, shape, uniform);
        let all = old.outcomes(None);
        let seen: BTreeSet<Outcome> = match new.outcomes(None) {
            Some(seen) => {
                tally.whole += 1;
                if let Some(all) = &all {
                    // (a barrier only ever takes interleavings away)
                    assert!(all.is_subset(&seen), "the interpreter lost an outcome");
                }
                seen
            }
            None => {
                tally.sampled += 1;
                let mut rng = Rng::new(1 + u64::from(uniform));
                (0..WALKS).map(|_| new.walk(&mut rng)).collect()
            }
        };
        for o in seen {
            let had = match &all {
                Some(all) => Some(all.contains(&o)),
                None => old.outcomes(Some(&o)).map(|found| !found.is_empty()),
            };
            match had {
                Some(true) => {}
                Some(false) => return Some((shape, o)),
                None => tally.open += 1,
            }
        }
    }
    None
}

/// Two values of the uniform word that take both sides of every `if` on its low bits.
fn uniforms(seed: u64) -> [u32; 2] {
    let low = (seed & 3) as u32;
    [low, 3 - low]
}

// ---- the tests ----

#[test]
fn what_is_left_out_of_random_programs_adds_no_outcome() {
    let mut tally = Tally::default();
    let (mut out, mut left, mut out_of_loops) = (0, 0, 0);
    for seed in 1..=SEEDS {
        let before = program(seed);
        let mut after = program(seed);
        let n = after.m.drop_idle_meetings(&after.made);
        assert_eq!(after.m.waits() + n, before.m.waits(), "seed {seed}");
        let gone = before.made.iter().filter(|&&i| !after.has(i)).count();
        assert_eq!(gone, n as usize, "seed {seed}: a barrier of the title's went");
        out += gone;
        left += before.made.len() - gone;
        out_of_loops += before.looped.iter().filter(|&&i| !after.has(i)).count();
        if n == 0 {
            continue;
        }
        for uniform in uniforms(seed) {
            if let Some((shape, o)) = new_outcome(&before.m, &after.m, uniform, &mut tally) {
                panic!("seed {seed}, uniform {uniform}, {shape:?}: {o:?} is new");
            }
        }
    }
    println!("left out {out} ({out_of_loops} in loops), kept {left}, {tally:?}");
    // The programs reach what they are for: barriers left out and kept, in loops too, most
    // groups walked whole, few outcomes left open.
    assert!(out > 900 && left > 200 && out_of_loops > 100, "{out} {left} {out_of_loops}");
    assert!(tally.whole > 4 * tally.sampled, "{tally:?}");
    assert!(tally.open * 20 < tally.whole, "{tally:?}");
}

/// The check has the power to see a wrong rule: random programs, with the barriers the rule
/// kept taken out as well.
#[test]
fn taking_out_the_kept_ones_too_adds_outcomes() {
    let (mut tried, mut caught) = (0, 0);
    for seed in 1..=SEEDS_BY_HAND {
        let before = program(seed);
        let mut after = program(seed);
        after.m.drop_idle_meetings(&after.made);
        if after.drop_all() == 0 {
            continue;
        }
        tried += 1;
        let mut tally = Tally::default();
        let mut found = |u| new_outcome(&before.m, &after.m, u, &mut tally).is_some();
        if uniforms(seed).into_iter().any(&mut found) {
            caught += 1;
        }
    }
    println!("{caught} of {tried} caught");
    // (the rule does not look at addresses, so some it keeps order nothing)
    assert!(caught > 20, "{caught} of {tried}");
}

/// Writes one side of a candidate into the block; the last value is the thread's number.
type Part = fn(&mut Kit, usize, V);

/// `first`, a candidate, `second`.
fn two_parts(first: Part, second: Part) -> Kit {
    let mut k = Kit::new();
    let b = k.m.new_block();
    let tid = k.thread(b);
    first(&mut k, b, tid);
    k.meet(b);
    second(&mut k, b, tid);
    k.m.terminate(b, Term::Ret);
    k
}

// (each thread writes one dword and then touches the other's: what a thread does alone to one
// dword is in order with or without a barrier)

fn zero_mine(k: &mut Kit, b: usize, _: V) {
    k.put_beside(b, false, 0);
}

fn zero_other(k: &mut Kit, b: usize, _: V) {
    k.put_beside(b, true, 0);
}

fn one_other(k: &mut Kit, b: usize, _: V) {
    k.put_beside(b, true, 1);
}

fn read_other(k: &mut Kit, b: usize, _: V) {
    let p = k.beside(b, true);
    let v = k.m.load(b, p);
    k.see(b, v);
}

fn number_mine(k: &mut Kit, b: usize, tid: V) {
    let p = k.beside(b, false);
    k.m.store(b, p, tid);
}

fn number_other(k: &mut Kit, b: usize, tid: V) {
    let p = k.beside(b, true);
    k.m.store(b, p, tid);
}

fn swap_mine(k: &mut Kit, b: usize, _: V) {
    k.swap_beside(b, false, 1);
}

fn swap_other(k: &mut Kit, b: usize, _: V) {
    k.swap_beside(b, true, 2);
}

fn count(k: &mut Kit, b: usize, _: V) {
    k.atomic(b, Rmw::Add, 1);
}

fn count_three(k: &mut Kit, b: usize, _: V) {
    k.atomic(b, Rmw::Add, 3);
}

fn count_and_see(k: &mut Kit, b: usize, _: V) {
    let old = k.atomic(b, Rmw::Add, 1);
    k.see(b, old);
}

fn at_least_100(k: &mut Kit, b: usize, _: V) {
    k.atomic(b, Rmw::UMax, 100);
}

fn view_write(k: &mut Kit, b: usize, _: V) {
    let v = k.m.i32(9);
    k.view_put(b, v);
}

fn view_read(k: &mut Kit, b: usize, _: V) {
    k.view_get(b);
}

#[test]
fn a_conflict_keeps_its_barrier_and_without_it_a_new_outcome_is_found() {
    let pairs: [(&str, Part, Part); 8] = [
        ("write, read", zero_mine, read_other),
        ("read, write", read_other, zero_mine),
        ("two constants", zero_mine, one_other),
        // (one value of the module, but not one number)
        ("the thread's number", number_mine, number_other),
        ("two atomics", count, at_least_100),
        ("exchanges", swap_mine, swap_other),
        ("atomics read", count_and_see, count_and_see),
        ("a view", view_read, view_write),
    ];
    for (name, first, second) in pairs {
        let before = two_parts(first, second);
        let mut after = two_parts(first, second);
        assert_eq!(after.m.drop_idle_meetings(&after.made), 0, "{name}");
        assert_eq!(after.m.waits(), 1, "{name}");
        let mut tally = Tally::default();
        assert!(new_outcome(&before.m, &after.m, 0, &mut tally).is_none(), "{name}: one program");
        assert_eq!(after.drop_all(), 1, "{name}");
        assert!(new_outcome(&before.m, &after.m, 0, &mut tally).is_some(), "{name}: not caught");
        assert_eq!((tally.sampled, tally.open), (0, 0), "{name}");
    }
}

#[test]
fn what_agrees_loses_its_barrier_and_no_outcome_is_new() {
    let pairs: [(&str, Part, Part); 3] = [
        ("one constant", zero_mine, zero_other),
        ("reads", read_other, read_other),
        ("one atomic", count, count_three),
    ];
    for (name, first, second) in pairs {
        let before = two_parts(first, second);
        let mut after = two_parts(first, second);
        assert_eq!(after.m.drop_idle_meetings(&after.made), 1, "{name}");
        assert_eq!(after.m.waits(), 0, "{name}");
        let mut tally = Tally::default();
        let new = new_outcome(&before.m, &after.m, 0, &mut tally);
        assert!(new.is_none(), "{name}: {new:?}");
        assert_eq!((tally.whole, tally.sampled), (SHAPES.len(), 0), "{name}");
    }
}

/// `loop { meet; write }`, a barrier of the title's, a read. `own`: each thread writes its own
/// number, and reads the dword again before the round ends.
fn looping(own: bool) -> Kit {
    let mut k = Kit::new();
    let b = k.m.new_block();
    let tid = k.thread(b);
    let l = k.open_loop(b);
    k.meet(l.0);
    if own {
        let p = k.first(l.0);
        k.m.store(l.0, p, tid);
        k.get(l.0);
    } else {
        k.put(l.0, 0);
    }
    let exit = k.close_loop(b, l, l.0, 2);
    k.wait(exit);
    k.get(exit);
    k.m.terminate(exit, Term::Ret);
    k
}

#[test]
fn a_candidate_in_a_loop_goes_or_stays_by_what_the_rounds_do() {
    let mut tally = Tally::default();
    let (before, mut after) = (looping(false), looping(false));
    assert_eq!(after.m.drop_idle_meetings(&after.made), 1);
    // (the title's own is there)
    assert_eq!(after.m.waits(), 1);
    let new = new_outcome(&before.m, &after.m, 0, &mut tally);
    assert!(new.is_none(), "{new:?}");

    let (before, mut after) = (looping(true), looping(true));
    assert_eq!(after.m.drop_idle_meetings(&after.made), 0);
    assert_eq!(after.m.waits(), 2);
    assert_eq!(after.drop_all(), 1);
    assert!(new_outcome(&before.m, &after.m, 0, &mut tally).is_some());
}
