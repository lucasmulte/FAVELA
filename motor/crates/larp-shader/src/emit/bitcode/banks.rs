//! FAVELA (13/12/2026, `LARP_XCHG_BANKS`, [`crate::emit::xchg_banks`]): the exchanges of a
//! console wave64 program run as two host waves of 32 lanes, in two banks of group memory.
//!
//! An exchange (`lower::Lower::exchange_halves`, and the lane read that goes through the same
//! dwords) is: each half stores its value, the group meets (the exchange's first barrier),
//! each thread reads the dwords, and the group meets again (its second barrier), so that no
//! half writes the dwords again, at the next exchange, before the other half has read them.
//! With a second bank of dwords, an exchange whose next exchange writes the other bank needs
//! no second barrier: that next exchange's own first barrier stands between these reads and
//! any later write of this bank.
//!
//! The rule kept here: an exchange's second barrier goes only where every way from its reads
//! to any write of its own bank (by any exchange: itself again, in a loop, included) passes a
//! group barrier that stays and orders group memory (`dx.op.barrier` with the group's sync and
//! the group-memory fence: the first barrier of any exchange, any other meeting of the
//! program, or a second barrier that stays). The ways are those of the module once lowered,
//! before the clean-up passes (which move no read or write of memory across a barrier or a
//! store, `opt::Effect`). Both halves of a console wave pass the same exchanges and the same
//! barriers between them (an exchange stands only where every lane of the console wave runs,
//! and the halves take the wave-wide branches together), so the half that writes the bank
//! again has passed a barrier the other half reaches only after its reads.
//!
//! Which bank each exchange takes: greedily, in the order the lowering made them, the bank no
//! exchange already placed that may follow or precede it without a barrier between holds;
//! then every exchange that may be followed by one of its own bank without a barrier keeps its
//! second barrier (an exchange alone in a loop, three in a loop with nothing else). Keeping a
//! barrier only takes ways away, so what is checked holds whatever the greedy choice was.

use std::collections::HashMap;

use super::{Module, Op, V, map_operands, successors};

/// The mode bits a barrier needs to order group memory between the two halves: the group's
/// sync (1) and the group-memory fence (8).
const ORDERS_GROUP_MEMORY: u64 = 1 | 8;

/// One exchange through the dwords of the first bank, as the lowering made it.
#[derive(Debug, Clone)]
pub(crate) struct Xchg {
    /// Its stores into the dwords (in any block before its first barrier).
    pub stores: Vec<V>,
    /// Its first barrier, between the stores and the reads.
    pub first: V,
    /// Its reads of the dwords, after `first` in the same block.
    pub loads: Vec<V>,
    /// Its second barrier, after the reads in the same block: left out where the rule allows.
    pub after: V,
    /// The instructions that name the first dword of the console wave's pair (the address of
    /// every store and read above): in the second bank they name `other` instead.
    pub patch: Vec<V>,
}

/// What [`Module::bank_exchanges`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Banked {
    /// The exchanges.
    pub exchanges: u32,
    /// Those moved to the second bank.
    pub second: u32,
    /// The second barriers left out.
    pub left_out: u32,
}

/// What an instruction is to the exchanges.
#[derive(Debug, Clone, Copy)]
enum Ev {
    /// A barrier that stays and orders group memory.
    Meet,
    Store(usize),
    Load(usize),
    /// An exchange's second barrier (counted as gone while the ways are walked).
    After,
}

fn set(s: &mut [u64], e: usize) {
    s[e / 64] |= 1 << (e % 64);
}

fn has(s: &[u64], e: usize) -> bool {
    s[e / 64] >> (e % 64) & 1 != 0
}

impl Module {
    /// Whether instruction `i` (in a block's body) is a `dx.op.barrier` whose mode orders
    /// group memory between threads ([`ORDERS_GROUP_MEMORY`]).
    fn meets_group(&self, i: u32) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        if self.funcs[*f as usize].name != "dx.op.barrier" {
            return false;
        }
        match args[..] {
            [op, mode] => {
                self.int_k(op).is_some_and(|(_, k)| k == 80)
                    && self.int_k(mode).is_some_and(|(_, m)| m & ORDERS_GROUP_MEMORY == ORDERS_GROUP_MEMORY)
            }
            _ => false,
        }
    }

    /// `LARP_XCHG_BANKS`: the exchanges `xs`, all made through the pair of dwords whose first
    /// is `pair`, take the bank of `other` (the same pair in the second bank) where that lets
    /// their second barriers go (see the module's note). `None`, and the module as it was,
    /// where an exchange is not as [`Xchg`] says (then nothing is moved: a write that is not
    /// seen could meet a read).
    pub(crate) fn bank_exchanges(&mut self, xs: &[Xchg], pair: V, other: V) -> Option<Banked> {
        let n = xs.len();
        if n == 0 {
            return Some(Banked::default());
        }
        // where each instruction of a body stands
        let mut place: HashMap<u32, (usize, usize)> = HashMap::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            for (k, &i) in blk.body.iter().enumerate() {
                place.insert(i, (b, k));
            }
        }
        let at = |v: V| match v {
            V::Inst(i) => place.get(&i).copied(),
            _ => None,
        };
        let id = |v: V| match v {
            V::Inst(i) => i,
            _ => u32::MAX,
        };
        let mut ev: HashMap<u32, Ev> = HashMap::new();
        for blk in &self.blocks {
            for &i in &blk.body {
                if self.meets_group(i) {
                    ev.insert(i, Ev::Meet);
                }
            }
        }
        for (e, x) in xs.iter().enumerate() {
            let (Some(first), Some(after)) = (at(x.first), at(x.after)) else {
                return None;
            };
            if first.0 != after.0
                || first.1 >= after.1
                || !self.meets_group(id(x.first))
                || !self.meets_group(id(x.after))
                || x.stores.is_empty()
            {
                return None;
            }
            for &l in &x.loads {
                let Some(p) = at(l) else { return None };
                if p.0 != first.0 || p.1 <= first.1 || p.1 >= after.1 {
                    return None;
                }
            }
            for &s in &x.stores {
                if at(s).is_none() || !matches!(self.insts[id(s) as usize].op, Op::Store(..)) {
                    return None;
                }
            }
            for &v in &x.patch {
                let V::Inst(i) = v else { return None };
                let mut names = false;
                super::for_each_operand(&self.insts[i as usize].op, |o| names |= o == pair);
                if !names || !matches!(self.insts[i as usize].op, Op::Bin(..) | Op::Gep(..)) {
                    return None;
                }
            }
            // (one role per instruction)
            for (v, what) in x
                .stores
                .iter()
                .map(|&s| (s, Ev::Store(e)))
                .chain(x.loads.iter().map(|&l| (l, Ev::Load(e))))
                .chain([(x.after, Ev::After)])
            {
                let i = id(v);
                if matches!(ev.get(&i), Some(Ev::Store(_) | Ev::Load(_) | Ev::After)) {
                    return None;
                }
                ev.insert(i, what);
            }
        }
        // The exchanges whose reads may come before each store with no barrier that stays
        // between them, with every second barrier counted as gone: `next[p]` holds `e` where
        // `e`'s store may follow `p`'s reads so.
        let words = n.div_ceil(64);
        let nb = self.blocks.len();
        let mut into: Vec<Option<Vec<u64>>> = vec![None; nb];
        into[0] = Some(vec![0; words]);
        let mut next = vec![vec![0u64; words]; n];
        let mut work = vec![0usize];
        let mut queued = vec![false; nb];
        queued[0] = true;
        while let Some(b) = work.pop() {
            queued[b] = false;
            let mut cur = into[b].clone().expect("reached");
            for &i in &self.blocks[b].body {
                match ev.get(&i) {
                    Some(Ev::Meet) => cur.fill(0),
                    Some(&Ev::Store(e)) => {
                        for (p, row) in next.iter_mut().enumerate() {
                            if has(&cur, p) {
                                set(row, e);
                            }
                        }
                    }
                    Some(&Ev::Load(e)) => set(&mut cur, e),
                    Some(Ev::After) | None => {}
                }
            }
            for &s in successors(self.blocks[b].term).iter() {
                let changed = match &mut into[s] {
                    None => {
                        into[s] = Some(cur.clone());
                        true
                    }
                    Some(old) => {
                        let mut changed = false;
                        for (o, &c) in old.iter_mut().zip(&cur) {
                            if *o | c != *o {
                                *o |= c;
                                changed = true;
                            }
                        }
                        changed
                    }
                };
                if changed && !queued[s] {
                    queued[s] = true;
                    work.push(s);
                }
            }
        }
        // the banks, greedily in the lowering's order
        let mut bank = vec![0u8; n];
        for e in 0..n {
            let mut held = [false; 2];
            for p in 0..e {
                if has(&next[p], e) || has(&next[e], p) {
                    held[usize::from(bank[p])] = true;
                }
            }
            bank[e] = u8::from(held[0] && !held[1]);
        }
        // and the second barriers that stay: where an exchange of the same bank may follow
        let keep: Vec<bool> = (0..n).map(|p| (0..n).any(|e| has(&next[p], e) && bank[p] == bank[e])).collect();
        let mut done = Banked { exchanges: n as u32, ..Banked::default() };
        for (e, x) in xs.iter().enumerate() {
            if bank[e] == 1 {
                done.second += 1;
                for &v in &x.patch {
                    map_operands(&mut self.insts[id(v) as usize].op, |o| {
                        if *o == pair {
                            *o = other;
                        }
                    });
                }
            }
            if !keep[e] {
                done.left_out += 1;
                let a = id(x.after);
                let (b, _) = place[&a];
                self.blocks[b].body.retain(|&i| i != a);
            }
        }
        Some(done)
    }
}

#[cfg(test)]
mod tests {
    //! The banks against a model of the two halves: random structured programs of exchanges,
    //! other meetings, branches and loops; both halves walk the same way (as the console
    //! wave's two halves do), each counts the barriers it has passed, and every read must see
    //! its own exchange's write, with no later write of the same dword that is not ordered
    //! after it by a barrier.

    use super::super::{Attr, Bin, Term};
    use super::*;

    struct Kit {
        m: Module,
        barrier: V,
        /// `dx.op.half()`: the thread's half (0 or 1) in the model.
        half: V,
        /// `dx.op.coin(site)`: a wave-wide decision, the same in both halves.
        coin: V,
        /// `dx.op.mine(site)`: a lane decision: true in the lower half alone.
        mine: V,
        /// `dx.op.sink(x)`: keeps a read.
        sink: V,
        lds: V,
        pair: V,
        other: V,
        xs: Vec<Xchg>,
        sites: u32,
    }

    fn func(m: &mut Module, name: &str, ret: super::super::Ty, params: Vec<super::super::Ty>, attr: Option<Attr>) -> V {
        let fty = m.func_ty(ret, params);
        m.ptr(fty);
        m.function(name, fty, attr, false)
    }

    fn kit() -> (Kit, usize) {
        let mut m = Module::default();
        let (i32t, i1t, void) = (m.int(32), m.int(1), m.void());
        let barrier = func(&mut m, "dx.op.barrier", void, vec![i32t, i32t], Some(Attr::NoDuplicate));
        let half = func(&mut m, "dx.op.half", i32t, vec![], Some(Attr::ReadNone));
        let coin = func(&mut m, "dx.op.coin", i1t, vec![i32t], Some(Attr::NoUnwind));
        let mine = func(&mut m, "dx.op.mine", i1t, vec![i32t], Some(Attr::ReadNone));
        let sink = func(&mut m, "dx.op.sink", void, vec![i32t], Some(Attr::NoUnwind));
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let arr = m.array(8, i32t);
        let lds = m.global("lds", arr, 3);
        let b = m.new_block();
        let z = m.i32(0);
        let pair = m.bin(b, Bin::Add, z, z);
        let two = m.i32(2);
        let other = m.bin(b, Bin::Add, pair, two);
        (Kit { m, barrier, half, coin, mine, sink, lds, pair, other, xs: Vec::new(), sites: 0 }, b)
    }

    impl Kit {
        fn meet(&mut self, b: usize) -> V {
            let (k80, k9) = (self.m.i32(80), self.m.i32(9));
            self.m.call(b, self.barrier, vec![k80, k9])
        }

        fn site(&mut self) -> V {
            self.sites += 1;
            self.m.i32(self.sites)
        }

        /// `exchange_halves`'s shape in `b`.
        fn halves(&mut self, b: usize) {
            let h = self.m.call(b, self.half, vec![]);
            let index = self.m.bin(b, Bin::Add, self.pair, h);
            let ptr = self.m.element(b, self.lds, index);
            let mine = self.m.i32(7);
            let st = self.m.store_v(b, ptr, mine);
            let first = self.meet(b);
            let one = self.m.i32(1);
            let k1 = self.m.bin(b, Bin::Add, self.pair, one);
            let p0 = self.m.element(b, self.lds, self.pair);
            let p1 = self.m.element(b, self.lds, k1);
            let lo = self.m.load(b, p0);
            let hi = self.m.load(b, p1);
            let after = self.meet(b);
            self.m.call(b, self.sink, vec![lo]);
            self.m.call(b, self.sink, vec![hi]);
            self.xs.push(Xchg { stores: vec![st], first, loads: vec![lo, hi], after, patch: vec![index, k1, p0] });
        }

        /// The lane read's shape from `b`: the lower half stores in a block of its own.
        fn lane_read(&mut self, b: usize) -> usize {
            let (g, j) = (self.m.new_block(), self.m.new_block());
            let s = self.site();
            let c = self.m.call(b, self.mine, vec![s]);
            self.m.terminate(b, Term::CondBr(c, g, j));
            let ptr = self.m.element(g, self.lds, self.pair);
            let mine = self.m.i32(9);
            let st = self.m.store_v(g, ptr, mine);
            self.m.terminate(g, Term::Br(j));
            let first = self.meet(j);
            let q = self.m.element(j, self.lds, self.pair);
            let r = self.m.load(j, q);
            let after = self.meet(j);
            self.m.call(j, self.sink, vec![r]);
            self.xs.push(Xchg { stores: vec![st], first, loads: vec![r], after, patch: vec![ptr, q] });
            j
        }

        fn branch(&mut self, b: usize, t: usize, f: usize) {
            let s = self.site();
            let c = self.m.call(b, self.coin, vec![s]);
            self.m.terminate(b, Term::CondBr(c, t, f));
        }
    }

    #[derive(Debug, Clone)]
    enum Node {
        Halves,
        LaneRead,
        Meet,
        Seq(Vec<Node>),
        If(Box<Node>, Box<Node>),
        Loop(Box<Node>),
    }

    fn build(k: &mut Kit, b: usize, n: &Node) -> usize {
        match n {
            Node::Halves => {
                k.halves(b);
                b
            }
            Node::LaneRead => k.lane_read(b),
            Node::Meet => {
                k.meet(b);
                b
            }
            Node::Seq(v) => v.iter().fold(b, |b, n| build(k, b, n)),
            Node::If(t, f) => {
                let (bt, bf, j) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
                k.branch(b, bt, bf);
                let et = build(k, bt, t);
                k.m.terminate(et, Term::Br(j));
                let ef = build(k, bf, f);
                k.m.terminate(ef, Term::Br(j));
                j
            }
            Node::Loop(body) => {
                let (h, x) = (k.m.new_block(), k.m.new_block());
                k.m.terminate(b, Term::Br(h));
                let e = build(k, h, body);
                k.branch(e, h, x);
                x
            }
        }
    }

    /// A program of `n`, its exchanges recorded.
    fn program(n: &Node) -> Kit {
        let (mut k, b) = kit();
        let end = build(&mut k, b, n);
        k.m.terminate(end, Term::Ret);
        k
    }

    fn barriers(m: &Module) -> usize {
        m.blocks.iter().flat_map(|b| &b.body).filter(|&&i| m.meets_group(i)).count()
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn random_node(r: &mut Rng, depth: u32) -> Node {
        let pick = r.below(if depth == 0 { 3 } else { 7 });
        match pick {
            0 => Node::Halves,
            1 => {
                if r.below(3) == 0 {
                    Node::LaneRead
                } else {
                    Node::Halves
                }
            }
            2 => {
                if r.below(4) == 0 {
                    Node::Meet
                } else {
                    Node::Halves
                }
            }
            3 | 4 => Node::Seq((0..1 + r.below(4)).map(|_| random_node(r, depth - 1)).collect()),
            5 => Node::If(Box::new(random_node(r, depth - 1)), Box::new(random_node(r, depth - 1))),
            _ => Node::Loop(Box::new(random_node(r, depth - 1))),
        }
    }

    /// Both halves' walks of `m` (wave-wide decisions from `seed` and the visit, the same in
    /// both; loops stop after a few rounds), and every read checked against the writes of
    /// its dword: its own exchange's write is ordered before it by a barrier (or comes before
    /// it in the half's own order), and no write of a later exchange is not ordered after it.
    fn check(m: &Module, xs: &[Xchg], seed: u64) {
        // which exchange each read and store belongs to, by instruction
        let mut of: HashMap<u32, usize> = HashMap::new();
        for (e, x) in xs.iter().enumerate() {
            for &v in x.stores.iter().chain(&x.loads) {
                if let V::Inst(i) = v {
                    of.insert(i, e);
                }
            }
        }
        // the exchanges numbered by the first barriers passed
        let first: HashMap<u32, usize> = xs
            .iter()
            .enumerate()
            .filter_map(|(e, x)| if let V::Inst(i) = x.first { Some((i, e)) } else { None })
            .collect();
        let walk_numbered = |t: i64| -> (HashMap<i64, Vec<(u32, u32)>>, Vec<(u32, i64, u32)>) {
            // instance n: the n-th first barrier passed; a store belongs to the instance its
            // exchange's first barrier opens next, a read to the one it opened last
            let mut vals: HashMap<u32, i64> = HashMap::new();
            let eval = |vals: &HashMap<u32, i64>, v: V| -> i64 {
                match v {
                    V::Const(_) => m.int_k(v).map_or(0, |(_, k)| k as i64),
                    V::Inst(i) => *vals.get(&i).unwrap_or(&0),
                    _ => 0,
                }
            };
            let mut writes: HashMap<i64, Vec<(u32, u32)>> = HashMap::new();
            let mut reads = Vec::new();
            let (mut b, mut passed, mut opened, mut steps) = (0usize, 0u32, 0u32, 0u32);
            let mut r = Rng(seed | 1);
            let mut visits: HashMap<usize, u32> = HashMap::new();
            loop {
                steps += 1;
                assert!(steps < 10_000, "the walk does not end");
                for &i in &m.blocks[b].body {
                    let x = match &m.insts[i as usize].op {
                        Op::Bin(Bin::Add, a, c) => eval(&vals, *a) + eval(&vals, *c),
                        Op::Gep(_, _, idx) => eval(&vals, idx[1]),
                        Op::Load(p) => {
                            assert!(of.contains_key(&i));
                            reads.push((passed, eval(&vals, *p), opened));
                            0
                        }
                        Op::Store(p, _) => {
                            writes.entry(eval(&vals, *p)).or_default().push((passed, opened + 1));
                            0
                        }
                        Op::Call(f, _) => match m.funcs[*f as usize].name.as_str() {
                            "dx.op.barrier" => {
                                passed += 1;
                                if first.contains_key(&i) {
                                    opened += 1;
                                }
                                0
                            }
                            "dx.op.half" => t,
                            "dx.op.mine" => i64::from(t == 0),
                            "dx.op.coin" => {
                                let v = visits.entry(b).or_default();
                                *v += 1;
                                let back = matches!(m.blocks[b].term, Some(Term::CondBr(_, h, _)) if h <= b);
                                i64::from(if back { *v % 4 != 0 && r.below(3) != 0 } else { r.below(2) == 0 })
                            }
                            _ => 0,
                        },
                        _ => 0,
                    };
                    vals.insert(i, x);
                }
                match m.blocks[b].term {
                    Some(Term::Br(s)) => b = s,
                    Some(Term::CondBr(c, tt, f)) => b = if eval(&vals, c) != 0 { tt } else { f },
                    _ => break,
                }
            }
            (writes, reads)
        };
        let halves = [walk_numbered(0), walk_numbered(1)];
        for t in 0..2 {
            for &(at, d, inst) in &halves[t].1 {
                // the half that writes dword `d` (the other one, or this one)
                let mut seen = false;
                for w in 0..2 {
                    let Some(ws) = halves[w].0.get(&d) else { continue };
                    if w == t {
                        // in program order: the last own write before the read is its own
                        if let Some(&(_, last)) = ws.iter().filter(|&&(_, k)| k <= inst).last() {
                            seen |= last == inst;
                        }
                        continue;
                    }
                    let mine = ws.iter().find(|&&(_, k)| k == inst);
                    if let Some(&(wat, _)) = mine {
                        assert!(wat < at, "seed {seed}: dword {d} read at {at} before its write at {wat} is ordered");
                        seen = true;
                    }
                    for &(wat, k) in ws {
                        assert!(
                            !(k > inst && wat <= at),
                            "seed {seed}: dword {d}: the read of exchange {inst} (after {at} barriers) meets the \
                             write of exchange {k} (after {wat})"
                        );
                    }
                }
                assert!(seen, "seed {seed}: dword {d} read by exchange {inst} without its write");
            }
        }
    }

    fn bank(k: &mut Kit) -> Banked {
        let xs = k.xs.clone();
        k.m.bank_exchanges(&xs, k.pair, k.other).expect("as recorded")
    }

    #[test]
    fn a_run_of_exchanges_alternates_banks_and_keeps_one_barrier_each() {
        let mut k = program(&Node::Seq(vec![Node::Halves, Node::Halves, Node::Halves]));
        assert_eq!(barriers(&k.m), 6);
        let done = bank(&mut k);
        assert_eq!(done, Banked { exchanges: 3, second: 1, left_out: 3 });
        assert_eq!(barriers(&k.m), 3);
        let xs = k.xs.clone();
        check(&k.m, &xs, 7);
    }

    #[test]
    fn an_exchange_alone_in_a_loop_keeps_its_second_barrier() {
        let mut k = program(&Node::Loop(Box::new(Node::Halves)));
        let done = bank(&mut k);
        assert_eq!(done, Banked { exchanges: 1, second: 0, left_out: 0 });
        assert_eq!(barriers(&k.m), 2);
    }

    #[test]
    fn two_exchanges_in_a_loop_take_both_banks_and_three_keep_one_barrier() {
        let mut k = program(&Node::Loop(Box::new(Node::Seq(vec![Node::Halves, Node::Halves]))));
        assert_eq!(bank(&mut k), Banked { exchanges: 2, second: 1, left_out: 2 });
        let mut k = program(&Node::Loop(Box::new(Node::Seq(vec![Node::Halves, Node::Halves, Node::Halves]))));
        assert_eq!(bank(&mut k), Banked { exchanges: 3, second: 1, left_out: 2 });
        for seed in 1..50 {
            let xs = k.xs.clone();
            check(&k.m, &xs, seed);
        }
    }

    #[test]
    fn another_meeting_between_lets_the_same_bank_follow() {
        let mut k = program(&Node::Loop(Box::new(Node::Seq(vec![Node::Halves, Node::Meet]))));
        assert_eq!(bank(&mut k), Banked { exchanges: 1, second: 0, left_out: 1 });
    }

    #[test]
    fn an_exchange_not_as_recorded_moves_nothing() {
        let mut k = program(&Node::Seq(vec![Node::Halves, Node::Halves]));
        let mut xs = k.xs.clone();
        // its second barrier before its reads
        xs[1].after = xs[1].first;
        let before = barriers(&k.m);
        assert_eq!(k.m.bank_exchanges(&xs, k.pair, k.other), None);
        assert_eq!(barriers(&k.m), before);
    }

    /// Random programs: banked, then the clean-up passes or not, every way the halves may go
    /// keeps every read on its own exchange's write.
    #[test]
    fn random_programs_keep_every_read_on_its_own_write() {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15);
        let (mut total, mut gone) = (0, 0);
        for round in 0..400 {
            let node = random_node(&mut r, 4);
            let mut k = program(&node);
            let before = barriers(&k.m);
            let done = bank(&mut k);
            total += before;
            gone += done.left_out as usize;
            assert_eq!(barriers(&k.m), before - done.left_out as usize, "{node:?}");
            if round % 2 == 1 {
                k.m.optimise(super::super::opt::ALL);
            }
            let xs = k.xs.clone();
            for seed in 0..12u64 {
                check(&k.m, &xs, seed * 7919 + round);
            }
        }
        println!("{gone} of {total} barriers left out");
        assert!(gone * 4 > total, "{gone} of {total}");
    }
}
