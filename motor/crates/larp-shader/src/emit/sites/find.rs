//! Finds a program's sites ([`super::Site`]) in its code.
//!
//! A walk is the smallest loop that holds one `image_bvh64_intersect_ray`, or two
//! `image_bvh_intersect_ray` (the top level's and the bottom level's). What it does is not
//! read from the shape of its code: the walk is run ([`super::run`]) on small made-up
//! structures, from the registers the code before it gives it, and what it leaves is compared
//! with what D3D12's ray query gives for the same structure. The structures' numbers (the
//! pointers, t, the barycentrics) are all different, so that a register's meaning is the one
//! whose number it holds in every run. The instance mask is the mask bits the walk enters an
//! instance for; the ray flags are those under which D3D12's rules (opacity and culling, by
//! the instance's flags, the triangle's and its facing) explain every run; t min is what the
//! walk compares t with.
//!
//! A candidate body is the code a run enters for a non-opaque triangle and not for an opaque
//! one, up to the select of the candidate's pointer by the body's decision; a run skips it,
//! with a decision of ours. The loads of the hit's fields, after the walk and in a body, are
//! those whose address, computed from the pointers the walk leaves, is that of the field in
//! the made-up structure.
//!
//! Every site so found is then checked by [`super::plan`] as one of a table would be. A
//! program with anything not understood has no sites: it is translated with its walks.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::run::{LANES, Machine, Scene, Stop, TITLE, Word, lanes, word};
use super::{Body, Bool, Commit, Field, Lanes, Meaning, Scalar, Site, Tmin, ViewAt, constant, reads_of, regs_of};
use super::{
    ACCEPT_FIRST_HIT_AND_END_SEARCH, CULL_BACK_FACING_TRIANGLES, CULL_FRONT_FACING_TRIANGLES, FORCE_NON_OPAQUE, FORCE_OPAQUE,
};
use crate::gfx10::{Fields, Operand};
use crate::ir::{EXEC, Inst, Program, Reg, VCC, Value};

/// A place in the program: block, instruction.
type At = (usize, usize);

/// The lane the runs look at, and the one that runs beside it.
const LANE: usize = 3;
const MASK: u32 = 1 << LANE | 1 << 17;

/// The made-up structures: their addresses, a structure's root, its nodes' first index and
/// its parent pointers' offset (header +48, +52, +56).
const TOP: u64 = 0x12_3450_0000;
const BOTTOM: [u64; 2] = [0x12_3460_0000, 0x12_3478_0000];
const FIRST: u32 = 4;
const ROOT: u32 = FIRST << 3 | 5;
const PARENTS: u32 = 0x40;
/// The instances' pointers (two nodes each) and the first triangle's of a bottom level.
const INSTANCES: [u32; 2] = [(FIRST + 1) << 3 | 6, (FIRST + 3) << 3 | 6];
const TRIANGLE: u32 = (FIRST + 1) << 3;

/// D3D12 instance flags, as the console keeps them.
const CULL_DISABLE: u32 = 1;
const COUNTER_CLOCKWISE: u32 = 2;
const INSTANCE_OPAQUE: u32 = 4;
const INSTANCE_NON_OPAQUE: u32 = 8;
const CULL_OPAQUE: u32 = 0x40;
const CULL_NON_OPAQUE: u32 = 0x80;

/// A triangle of a made-up structure.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Triangle {
    instance: usize,
    t: f32,
    /// The sign of the node test's denominator.
    positive: bool,
    opaque: bool,
    /// Its node's second triangle (its pointer's kind 1; the first is far beyond the ray).
    second: bool,
}

/// A made-up structure: two instances and their triangles, one node each.
#[derive(Debug, Clone, PartialEq)]
struct World {
    flags: [u32; 2],
    masks: [u32; 2],
    triangles: Vec<Triangle>,
    /// The order the node tests give children in.
    reversed: bool,
}

/// What identifies a hit: its pointers and its numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hit {
    triangle: u32,
    instance: u32,
    t: u32,
    i: u32,
    j: u32,
    /// Whether the denominator is positive, and the instance's counter-clockwise flag.
    positive: bool,
    ccw: bool,
    opaque: bool,
    cull_disable: bool,
    mask: u32,
}

impl Hit {
    fn front(&self) -> bool {
        self.positive != self.ccw
    }
}

impl World {
    fn one(t: f32) -> World {
        let triangle = Triangle { instance: 0, t, positive: true, opaque: true, second: false };
        World { flags: [0; 2], masks: [0xFF; 2], triangles: vec![triangle], reversed: false }
    }

    /// The hits a ray may have, in order of the triangles.
    fn hits(&self) -> Vec<Hit> {
        let mut out = Vec::new();
        for (k, t) in self.triangles.iter().enumerate() {
            let before = self.triangles[..k].iter().filter(|o| o.instance == t.instance).count() as u32;
            let flags = self.flags[t.instance];
            let opaque = match flags & (INSTANCE_OPAQUE | INSTANCE_NON_OPAQUE) {
                0 => t.opaque,
                INSTANCE_OPAQUE => true,
                _ => false,
            };
            out.push(Hit {
                // (no two triangles with one pointer, in the two bottom levels either)
                triangle: TRIANGLE + (before + t.instance as u32 * 2) * 8 + u32::from(t.second),
                instance: INSTANCES[t.instance],
                t: t.t.to_bits(),
                i: (0.0625 + k as f32 * 0.125).to_bits(),
                j: (0.65625 + k as f32 * 0.0625).to_bits(),
                positive: t.positive,
                ccw: flags & COUNTER_CLOCKWISE != 0,
                opaque,
                cull_disable: flags & CULL_DISABLE != 0,
                mask: self.masks[t.instance],
            });
        }
        out
    }

    fn scene(&self) -> Scene {
        let mut s = Scene::default();
        let header = |s: &mut Scene, at: u64| {
            for (o, v) in [(48, ROOT), (52, FIRST * 64), (56, PARENTS)] {
                s.memory.insert(at + o, v);
            }
        };
        let parent = |s: &mut Scene, at: u64, node: u32, of: u32| {
            s.memory.insert(at + u64::from(PARENTS + 4 * ((node >> 3) - FIRST)), of);
        };
        let node = |at: u64, node: u32| at / 8 + u64::from(node);
        let children = |list: Vec<u32>| {
            let mut c = [u32::MAX; 4];
            let n = list.len();
            for (k, v) in list.into_iter().enumerate() {
                c[if self.reversed { n - 1 - k } else { k }] = v;
            }
            c
        };
        header(&mut s, TOP);
        parent(&mut s, TOP, ROOT, u32::MAX);
        // A box node: its children, in its memory and as the node test gives them.
        let boxed = |s: &mut Scene, at: u64, list: Vec<u32>| {
            let c = children(list);
            for (k, &v) in c.iter().enumerate() {
                s.memory.insert(at + u64::from(ROOT >> 3) * 64 + 4 * k as u64, v);
            }
            s.nodes.insert(node(at, ROOT), c);
        };
        boxed(&mut s, TOP, INSTANCES.to_vec());
        for k in 0..2 {
            let at = TOP + u64::from(INSTANCES[k] >> 3) * 64;
            parent(&mut s, TOP, INSTANCES[k], ROOT);
            s.memory.insert(at + 48, 0x1234 + k as u32 * 0x100 | self.masks[k] << 24);
            s.memory.insert(at + 52, 0x4321 + k as u32 * 0x100 | self.flags[k] << 24);
            s.memory.insert(at + 56, ROOT);
            s.memory.insert(at + 60, (BOTTOM[k] >> 8) as u32);
            for c in 0..12u64 {
                // (translation, then the rotation)
                let v: f32 = if c < 3 { 0.5 + c as f32 } else if (c - 3) % 4 == 0 { 1.0 } else { 0.25 };
                s.memory.insert(at + 64 + 4 * c, v.to_bits());
            }
            s.memory.insert(at + 112, k as u32 + 0x55);
            s.memory.insert(at + 116, ROOT);
            s.nodes.insert(node(TOP, INSTANCES[k]), [u32::MAX; 4]);
            header(&mut s, BOTTOM[k]);
            parent(&mut s, BOTTOM[k], ROOT, u32::MAX);
            let mut list = Vec::new();
            for (t, hit) in self.triangles.iter().zip(self.hits()).filter(|(t, _)| t.instance == k) {
                let first = hit.triangle & !7;
                list.push(first);
                parent(&mut s, BOTTOM[k], first, ROOT);
                let at = BOTTOM[k] + u64::from(first >> 3) * 64;
                let geometry = 0x77_0000 | first << 8;
                s.memory.insert(at + 48, geometry | u32::from(t.second) << 7 | u32::from(t.opaque));
                s.memory.insert(at + 52, 0x9000 | first);
                s.memory.insert(at + 56, 0xA000 | first);
                let d: f32 = if t.positive { 2.0 } else { -2.0 };
                let num = |v: u32| (f32::from_bits(v) * d).to_bits();
                let result = [num(hit.t), d.to_bits(), num(hit.i), num(hit.j)];
                let far = [f32::INFINITY.to_bits(), 1f32.to_bits(), 0, 0];
                s.nodes.insert(node(BOTTOM[k], first), if t.second { far } else { result });
                s.nodes.insert(node(BOTTOM[k], first + 1), result);
            }
            boxed(&mut s, BOTTOM[k], list);
        }
        // What else a node's dwords hold (boxes, vertices) tells a walk nothing.
        let nodes: Vec<u64> = s.nodes.keys().map(|n| (n & !7) * 8).collect();
        for at in nodes {
            for o in 0..16 {
                s.memory.entry(at + 4 * o).or_insert(0x4110_0000 | o as u32);
            }
        }
        s
    }
}

/// Where a value is made.
#[derive(Debug, Clone, Copy)]
enum Def {
    Input,
    Phi(usize, usize),
    Inst(usize, usize),
}

/// The program with what the search asks of it again and again.
struct Code<'a> {
    p: &'a Program,
    def: HashMap<Value, Def>,
    /// Reverse postorder, and each block's place in it (`usize::MAX`: not reached).
    order: Vec<usize>,
    index: Vec<usize>,
}

type Row = [Word; LANES];

/// Values of the program computed on the machine: what is not known ahead (`known`) and not
/// made by modelled instructions from what is, is a value of the title.
struct Values<'c, 'a> {
    code: &'c Code<'a>,
    known: HashMap<Value, Row>,
    memo: HashMap<Value, Row>,
    scene: Scene,
    /// The structure's view load: its first two dwords are [`TOP`].
    view: At,
    exec: u32,
    machine: Machine,
}

impl Values<'_, '_> {
    fn unknown(v: Value) -> Row {
        let x = v.0.wrapping_mul(0x9E37_79B9);
        [Word { v: 0x3F80_0000 | x & 0x7F_FFFF, mark: TITLE }; LANES]
    }

    fn get(&mut self, v: Value, depth: usize) -> Row {
        if let Some(w) = self.known.get(&v).or_else(|| self.memo.get(&v)) {
            return *w;
        }
        // (a value met again inside its own making is one a loop carries)
        self.memo.insert(v, Self::unknown(v));
        let w = self.make(v, depth).unwrap_or_else(|| Self::unknown(v));
        self.memo.insert(v, w);
        w
    }

    fn make(&mut self, v: Value, depth: usize) -> Option<Row> {
        let p = self.code.p;
        match *self.code.def.get(&v)? {
            Def::Input => None,
            Def::Phi(b, k) => {
                let ph = &p.blocks[b].phis[k];
                if ph.reg == Reg::S(EXEC) {
                    return Some([word(self.exec); LANES]);
                }
                if exec_high(p, ph.reg) {
                    return Some([word(0); LANES]);
                }
                let here = self.code.index[b];
                let mut got: Option<Row> = None;
                for (&q, &a) in p.blocks[b].preds.iter().zip(&ph.args) {
                    // (not round a loop)
                    if self.code.index[q] == usize::MAX || self.code.index[q] >= here {
                        continue;
                    }
                    let w = if depth == 0 { return None } else { self.get(a, depth - 1) };
                    match got {
                        None => got = Some(w),
                        Some(g) if lanes(self.exec).all(|l| g[l] == w[l]) => {}
                        Some(_) => return None,
                    }
                }
                got
            }
            Def::Inst(b, i) => {
                let inst = &p.blocks[b].insts[i];
                let reg = inst.writes.iter().find(|w| w.1 == v)?.0;
                if reg == Reg::S(EXEC) {
                    return Some([word(self.exec); LANES]);
                }
                if exec_high(p, reg) {
                    return Some([word(0); LANES]);
                }
                if (b, i) == self.view {
                    let first = inst.writes.iter().position(|w| w.1 == v)?;
                    let words = [TOP as u32, (TOP >> 32) as u32];
                    return words.get(first).map(|&w| [word(w); LANES]);
                }
                if depth == 0 {
                    return None;
                }
                let reads = reads_of(p, inst);
                let mut set = Vec::with_capacity(reads.len());
                for r in reads {
                    let w = if r == Reg::S(EXEC) {
                        [word(self.exec); LANES]
                    } else if exec_high(p, r) {
                        [word(0); LANES]
                    } else {
                        self.get(inst.read(r)?, depth - 1)
                    };
                    set.push((r, w));
                }
                for (r, w) in set {
                    put(&mut self.machine, r, w);
                }
                self.machine.s[usize::from(EXEC)] = word(self.exec);
                if p.wave64 {
                    self.machine.s[usize::from(EXEC) + 1] = word(0);
                }
                self.machine.step(inst, &self.scene).ok()?;
                Some(take(&self.machine, reg))
            }
        }
    }
}

/// Whether `r` is the high dword of a wave64 program's EXEC: held at 0 as EXEC is held at the
/// lanes the runs look at ([`Machine::wave64`]).
pub(super) fn exec_high(p: &Program, r: Reg) -> bool {
    p.wave64 && r == Reg::S(EXEC + 1)
}

fn put(m: &mut Machine, r: Reg, w: Row) {
    match r {
        Reg::S(s) => m.s[usize::from(s)] = w[LANE],
        Reg::Scc => m.scc = w[LANE],
        Reg::V(v) => m.v[usize::from(v)] = w,
    }
}

fn take(m: &Machine, r: Reg) -> Row {
    match r {
        Reg::S(s) => [m.s[usize::from(s)]; LANES],
        Reg::Scc => [m.scc; LANES],
        Reg::V(v) => m.v[usize::from(v)],
    }
}

/// How far back a value is computed.
const DEPTH: usize = 64;
/// Instructions a run may take.
const STEPS: usize = 60_000;

/// A walk's place in the program.
struct Walk {
    e: usize,
    x: usize,
    w: Vec<bool>,
    test: At,
    bottom: Option<At>,
}

/// A body's place: its first instruction, and the one the walk takes over at.
#[derive(Debug, Clone)]
struct Part {
    c: At,
    j: At,
    decision: u8,
    commit: Commit,
    /// The registers it writes.
    writes: Vec<Reg>,
    /// Per block, whether it holds instructions of the body.
    blocks: Vec<bool>,
}

impl Part {
    fn contains(&self, (b, i): At) -> bool {
        self.blocks[b] && (b != self.c.0 || i >= self.c.1) && (b != self.j.0 || i < self.j.1)
    }
}

/// Where a body's SGPRs are in [`Left::bodies`].
const SCALARS: usize = 256;

/// What a run left.
#[cfg_attr(test, derive(Clone))]
struct Left {
    v: Vec<Word>,
    /// The node tests it took.
    tests: u32,
    /// The registers at each entry of the body: the VGPRs, then the SGPRs from [`SCALARS`] on.
    bodies: Vec<Vec<Word>>,
}

/// A run's setting: a walk with the registers it is entered with.
struct Stage<'c, 'a> {
    code: &'c Code<'a>,
    walk: &'c Walk,
    entry: Machine,
}

impl Stage<'_, '_> {
    /// Runs the walk on `world`; at each entry of the body, `commit` decides.
    fn play(
        &self,
        world: &World,
        part: Option<&Part>,
        commit: &mut dyn FnMut(usize) -> bool,
        seen: &mut dyn FnMut(&Machine, At),
    ) -> Result<Left, Stop> {
        let (p, scene) = (self.code.p, world.scene());
        let mut m = self.entry.clone();
        let mut steps = STEPS;
        let mut from = (self.walk.e, 0);
        let mut bodies = Vec::new();
        let column = |m: &Machine| -> Vec<Word> { m.v.iter().map(|v| v[LANE]).collect() };
        let mut tests = 0;
        let mut seen = |m: &Machine, at: At| {
            tests += u32::from((at == self.walk.test || Some(at) == self.walk.bottom) && m.exec() >> LANE & 1 != 0);
            seen(m, at);
        };
        loop {
            let at = m.run(p, &scene, from, self.walk.x, part.map(|b| b.c), &mut steps, &mut seen)?;
            let (Some(_), Some(part)) = (at, part) else { break };
            let exec = m.exec();
            if exec >> LANE & 1 != 0 {
                let mut b = column(&m);
                b.extend(&m.s[..128]);
                bodies.push(b);
            }
            let yes = commit(bodies.len().saturating_sub(1));
            // What the body writes is the title's from here on.
            for &r in &part.writes {
                match r {
                    Reg::V(v) => {
                        for l in lanes(exec) {
                            m.v[usize::from(v)][l] = Word { v: 0x7A5A_0000 | u32::from(v), mark: TITLE };
                        }
                    }
                    Reg::S(EXEC) => {}
                    r if exec_high(p, r) => {}
                    Reg::S(s) => m.s[usize::from(s)] = Word { v: 0x7B5A_0000 | u32::from(s), mark: TITLE },
                    Reg::Scc => m.scc = Word { v: 1, mark: TITLE },
                }
            }
            let decision = match part.commit {
                Commit::Eq(k) => if yes { k } else { k.wrapping_add(1) },
                Commit::Ne(k) => if yes { k.wrapping_add(1) } else { k },
            };
            for l in lanes(exec) {
                m.v[usize::from(part.decision)][l] = word(decision);
            }
            from = part.j;
        }
        if m.s[usize::from(EXEC)].mark & TITLE != 0 {
            return Err(Stop { why: "EXEC after the walk is the title's".into(), at: from });
        }
        if p.wave64 && m.s[usize::from(EXEC) + 1] != word(0) {
            return Err(Stop { why: "EXEC after the walk has lanes past the 32 the machine runs".into(), at: from });
        }
        Ok(Left { v: column(&m), tests, bodies })
    }
}

/// The sites of `p`, in the order of their code; none where it has no walk. `Err`: what was
/// not understood.
pub(super) fn find(p: &Program) -> Result<Vec<Site>, String> {
    NARROW.with(|n| n.set(false));
    match find_with(p) {
        // (with fewer choices followed, fewer conditions are built)
        Err(e) if e.contains(super::TOO_LARGE) => {
            NARROW.with(|n| n.set(true));
            let found = find_with(p);
            NARROW.with(|n| n.set(false));
            found
        }
        found => found,
    }
}

/// [`find`], with the [`choices`] it is at.
fn find_with(p: &Program) -> Result<Vec<Site>, String> {
    let tests: Vec<At> = places(p, |i| i.name().starts_with("image_bvh"));
    if tests.is_empty() {
        return Ok(Vec::new());
    }
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (k, &b) in order.iter().enumerate() {
        index[b] = k;
    }
    let mut def = HashMap::new();
    for &(_, v) in &p.inputs {
        def.insert(v, Def::Input);
    }
    for (b, block) in p.blocks.iter().enumerate() {
        for (k, ph) in block.phis.iter().enumerate() {
            def.insert(ph.value, Def::Phi(b, k));
        }
        for (i, inst) in block.insts.iter().enumerate() {
            for w in &inst.writes {
                def.insert(w.1, Def::Inst(b, i));
            }
        }
    }
    let code = Code { p, def, order, index };
    let walks = walks(&code, &tests)?;
    let mut found = Vec::new();
    for w in &walks {
        let at = p.blocks[w.e].offset;
        found.push(one(&code, w).map_err(|why| format!("the walk at {at:#x}: {why}"))?);
    }
    fields(&code, &walks, found)
}

fn places(p: &Program, pick: impl Fn(&Inst) -> bool) -> Vec<At> {
    let mut out = Vec::new();
    for (b, block) in p.blocks.iter().enumerate() {
        out.extend(block.insts.iter().enumerate().filter(|(_, i)| pick(i)).map(|(i, _)| (b, i)));
    }
    out
}

/// The walks around the node tests.
fn walks(code: &Code, tests: &[At]) -> Result<Vec<Walk>, String> {
    let p = code.p;
    let idom = crate::ir::idoms(&p.blocks, &code.order, &code.index);
    let dominates = |a: usize, mut b: usize| loop {
        if a == b {
            return true;
        }
        if idom[b] == b || idom[b] == usize::MAX {
            return false;
        }
        b = idom[b];
    };
    // The loops, by header.
    let mut loops: BTreeMap<usize, Vec<bool>> = BTreeMap::new();
    for &u in &code.order {
        for h in p.blocks[u].exit.successors() {
            if code.index[h] <= code.index[u] && dominates(h, u) {
                let body = loops.entry(h).or_insert_with(|| vec![false; p.blocks.len()]);
                body[h] = true;
                let mut work = vec![u];
                while let Some(b) = work.pop() {
                    if !body[b] {
                        body[b] = true;
                        work.extend(p.blocks[b].preds.iter().copied().filter(|&q| code.index[q] != usize::MAX));
                    }
                }
            }
        }
    }
    let mut out: Vec<Walk> = Vec::new();
    for &t in tests {
        let offset = p.blocks[t.0].insts[t.1].machine.offset;
        if out.iter().any(|w| w.test == t || w.bottom == Some(t)) {
            continue;
        }
        let wide = p.blocks[t.0].insts[t.1].name() == "image_bvh64_intersect_ray";
        let mut around: Vec<(&usize, &Vec<bool>)> = loops.iter().filter(|(_, l)| l[t.0]).collect();
        around.sort_by_key(|(_, l)| l.iter().filter(|b| **b).count());
        let inside = |l: &[bool]| -> Vec<At> { tests.iter().copied().filter(|t| l[t.0]).collect() };
        let Some((&e, body)) = around.into_iter().find(|(_, l)| inside(l).len() == if wide { 1 } else { 2 }) else {
            return Err(format!("no loop of its own around the node test at {offset:#x}"));
        };
        let in_loop = inside(body);
        // (X: the first block after the loop that every way out of it comes to)
        let start = code.index[e];
        let x = code.order[start..].iter().copied().filter(|&b| !body[b]).find_map(|x| {
            let mut w = vec![false; p.blocks.len()];
            w[e] = true;
            let mut work = vec![e];
            while let Some(b) = work.pop() {
                let next = p.blocks[b].exit.successors();
                if next.is_empty() {
                    return None;
                }
                for s in next {
                    if s != x && !w[s] {
                        w[s] = true;
                        work.push(s);
                    }
                }
            }
            Some((x, w))
        });
        let Some((x, w)) = x else { return Err(format!("no one way out of the loop around {offset:#x}")) };
        if inside(&w).len() != in_loop.len() {
            return Err(format!("another node test between the loop around {offset:#x} and its way out"));
        }
        let (test, bottom) = match in_loop[..] {
            [t] => (t, None),
            // The bottom level's is in a loop inside.
            [a, b] => {
                let deep = |t: At| loops.values().filter(|l| l[t.0]).count();
                if deep(a) < deep(b) { (a, Some(b)) } else { (b, Some(a)) }
            }
            _ => return Err("node tests".into()),
        };
        out.push(Walk { e, x, w, test, bottom });
    }
    out.sort_by_key(|w| p.blocks[w.e].offset);
    Ok(out)
}

/// The plain copy a value is, followed to what it copies.
fn source(code: &Code, mut v: Value) -> Value {
    for _ in 0..64 {
        let Some(&Def::Inst(b, i)) = code.def.get(&v) else { return v };
        let inst = &code.p.blocks[b].insts[i];
        let from = match &inst.fields {
            Fields::Valu(f)
                if inst.name() == "v_mov_b32" && f.abs == 0 && f.neg == 0 && f.sdwa.is_none() && f.dpp.is_none() && f.omod == 0 =>
            {
                f.src.first()
            }
            Fields::Sop { src, .. } if inst.name() == "s_mov_b32" => src.first(),
            _ => None,
        };
        match from.map(|f| regs_of(f)) {
            Some(r) if r.len() == 1 && r[0] != Reg::S(EXEC) => match inst.read(r[0]) {
                Some(s) => v = s,
                None => return v,
            },
            _ => return v,
        }
    }
    v
}

/// The value each register read in the walk before it is written holds at E.
fn entries(code: &Code, walk: &Walk) -> BTreeMap<Reg, Value> {
    let p = code.p;
    let mut out = BTreeMap::new();
    let e = &p.blocks[walk.e];
    let outside = |v: Value| match code.def.get(&v) {
        Some(&Def::Phi(b, _) | &Def::Inst(b, _)) => !walk.w[b],
        _ => true,
    };
    for ph in &e.phis {
        // (what comes in from outside: one value, or the copy of one)
        let from: BTreeSet<Value> = e
            .preds
            .iter()
            .zip(&ph.args)
            .filter(|(q, _)| !walk.w[**q] && code.index[**q] != usize::MAX)
            .map(|(_, &a)| a)
            .collect();
        if from.len() == 1 {
            out.extend(from.first().map(|&v| (ph.reg, v)));
        }
    }
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| walk.w[*b]) {
        for inst in &block.insts {
            out.extend(inst.reads.iter().filter(|r| outside(r.1)).copied());
        }
        if b != walk.e {
            for ph in &block.phis {
                out.extend(ph.args.iter().filter(|a| outside(**a)).map(|&a| (ph.reg, a)));
            }
        }
    }
    out
}

/// The `s_load_dwordx4`s whose words the walk's first node test takes its nodes from.
fn views(code: &Code, walk: &Walk) -> Vec<At> {
    let p = code.p;
    let test = &p.blocks[walk.test.0].insts[walk.test.1];
    let Fields::Image { addr, rsrc, .. } = &test.fields else { return Vec::new() };
    let from: Vec<Reg> = match walk.bottom {
        None => addr.iter().flat_map(regs_of).take(2).collect(),
        Some(_) => regs_of(rsrc).into_iter().take(1).collect(),
    };
    let mut work: Vec<Value> = from.iter().filter_map(|&r| test.read(r)).collect();
    let mut seen: HashSet<Value> = work.iter().copied().collect();
    let mut out = BTreeSet::new();
    while let Some(v) = work.pop() {
        let next: Vec<Value> = match code.def.get(&v) {
            Some(&Def::Phi(b, k)) => p.blocks[b].phis[k].args.clone(),
            Some(&Def::Inst(b, i)) => {
                let inst = &p.blocks[b].insts[i];
                if inst.name() == "s_load_dwordx4" {
                    out.insert((b, i));
                    continue;
                }
                match super::data_sources(inst) {
                    Some(d) => inst.reads.iter().filter(|r| d.contains(&r.0)).map(|r| r.1).collect(),
                    None => continue,
                }
            }
            _ => continue,
        };
        work.extend(next.into_iter().filter(|v| seen.insert(*v)));
    }
    out.into_iter().collect()
}

/// A site but for its loads after the walks.
struct Found {
    site: Site,
    view: At,
    part: Option<Part>,
    candidates: Candidates,
    outputs: Vec<(u8, Meaning)>,
}

/// What a body reads of the walk.
#[derive(Default)]
struct Candidates {
    vectors: Vec<(u8, Meaning)>,
    /// With each scalar, its word where the instance is the made-up structure's first.
    scalars: Vec<(u8, Scalar, u32)>,
    /// Registers of the walk the body's code reads that are no candidate's and hold at every
    /// entry of the body what they did at E (a committed register, in a walk no body's run
    /// comes after a commit in). Nothing is given for them, and they are not listed: the plan
    /// refuses a walk whose body may read one in some lane, but an output where the search
    /// ends at the first commit.
    kept: Vec<u8>,
    /// Those no meaning fits: as [`Self::kept`], and never an output.
    unknown: Vec<u8>,
}

/// What a run says of a register's word: whether it can have the meaning. `entry`: its word
/// at E (a committed output), `None` at a body's entry.
fn means(m: Meaning, w: Word, hit: Option<&Hit>, entry: Option<Word>) -> bool {
    if w.mark & TITLE != 0 && !(hit.is_none() && entry == Some(w)) {
        return false;
    }
    let kind = |h: &Hit, front: bool| -> bool {
        let _ = h;
        w.v == if front { 0xFE } else { 0xFF }
    };
    match (m, hit) {
        (Meaning::Hit, Some(h)) => w.v == h.triangle,
        (Meaning::Instance, Some(h)) => w.v == h.instance,
        (Meaning::Hit | Meaning::Instance, None) => w.v == 0 && entry.is_some_and(|e| e == word(0)),
        (Meaning::Zero, _) => w.v == 0,
        (Meaning::T | Meaning::CommittedTOrEntry, Some(h)) => w.v == h.t,
        (Meaning::HitKind, Some(h)) => kind(h, h.front()),
        (Meaning::BaryI, Some(h)) => w.v == h.i,
        (Meaning::BaryJ, Some(h)) => w.v == h.j,
        (Meaning::CommittedTOrEntry | Meaning::HitKind | Meaning::BaryI | Meaning::BaryJ, None) => entry == Some(w),
        (Meaning::Const(k), Some(_)) => w.v == k,
        (Meaning::T | Meaning::Const(_), None) | (Meaning::NearestOther, _) => false,
    }
}

/// D3D12's answer for a hit: committed by the query, a candidate for the body, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Committed,
    Candidate,
    Nothing,
}

/// Not flags of D3D12's: every triangle a candidate, and the front faces or the back faces
/// committed ([`Site::facing`]).
const ONLY_FRONT: u32 = 1 << 30;
const ONLY_BACK: u32 = 1 << 31;
/// Nor this: every candidate committed ([`Site::every`]).
const EVERY: u32 = 1 << 29;

fn answer(flags: u32, mask: u32, range: (f32, f32), h: &Hit) -> Answer {
    let t = f32::from_bits(h.t);
    if flags & (ONLY_FRONT | ONLY_BACK) != 0 {
        let there = h.mask & mask != 0 && t > range.0 && t < range.1;
        return if there && h.front() == (flags & ONLY_FRONT != 0) { Answer::Committed } else { Answer::Nothing };
    }
    let opaque = match flags & (FORCE_OPAQUE | FORCE_NON_OPAQUE) {
        0 => h.opaque,
        FORCE_OPAQUE => true,
        _ => false,
    };
    let culled = !h.cull_disable
        && (flags & CULL_BACK_FACING_TRIANGLES != 0 && !h.front() || flags & CULL_FRONT_FACING_TRIANGLES != 0 && h.front());
    let kept = if opaque { flags & CULL_OPAQUE == 0 } else { flags & CULL_NON_OPAQUE == 0 };
    if h.mask & mask == 0 || culled || !kept || t <= range.0 || t >= range.1 {
        Answer::Nothing
    } else if opaque || flags & EVERY != 0 {
        Answer::Committed
    } else {
        Answer::Candidate
    }
}

/// The ray flags a site may have.
fn flag_sets() -> Vec<u32> {
    let mut out = Vec::new();
    for opacity in [0, FORCE_OPAQUE, FORCE_NON_OPAQUE, CULL_OPAQUE, CULL_NON_OPAQUE] {
        for facing in [0, CULL_BACK_FACING_TRIANGLES, CULL_FRONT_FACING_TRIANGLES] {
            for first in [0, ACCEPT_FIRST_HIT_AND_END_SEARCH] {
                out.push(opacity | facing | first);
            }
        }
    }
    out
}

/// What a walk leaves in `r`, as [`Meaning::NearestOther`]: one value of the hits it did not
/// commit, the nearest where that is nearer than the committed one.
fn nearest_other(runs: &[(World, bool, Left)], committed: &[Option<Hit>], r: u8, entry: Word, mask: u32, range: (f32, f32), front: bool) -> bool {
    let mut seen = false;
    let fits = runs.iter().zip(committed).all(|((w, _, l), hit)| {
        let there = |h: &Hit| h.mask & mask != 0 && (range.0..range.1).contains(&f32::from_bits(h.t));
        let others: Vec<f32> = w.hits().iter().filter(|h| there(h) && h.front() != front).map(|h| f32::from_bits(h.t)).collect();
        let nearest = others.iter().copied().fold(f32::from_bits(entry.v), f32::min);
        let left = f32::from_bits(l.v[usize::from(r)].v);
        let must = hit.is_none_or(|h| nearest < f32::from_bits(h.t));
        seen |= left != f32::from_bits(entry.v);
        l.v[usize::from(r)].mark == 0 && if must { left == nearest } else { left == f32::from_bits(entry.v) || others.contains(&left) }
    });
    fits && seen && entry.mark == 0
}

/// The walk with each structure view it may start from: the one it runs with.
fn one(code: &Code, walk: &Walk) -> Result<Found, String> {
    let views = views(code, walk);
    let mut found: Vec<Result<Found, String>> = views.iter().map(|&v| from_view(code, walk, v)).collect();
    if found.iter().filter(|f| f.is_ok()).count() > 1 {
        return Err(format!("{} structure views", found.len()));
    }
    match found.iter().position(Result::is_ok) {
        Some(at) => found.swap_remove(at),
        None if found.is_empty() => Err("no structure view".into()),
        None => {
            let why: BTreeSet<String> = found.into_iter().filter_map(Result::err).collect();
            Err(why.into_iter().collect::<Vec<_>>().join("; or with another view: "))
        }
    }
}

fn from_view(code: &Code, walk: &Walk, view: At) -> Result<Found, String> {
    let p = code.p;
    let inst = |at: At| &p.blocks[at.0].insts[at.1];
    let test = inst(walk.test);
    let Fields::Image { addr, .. } = &test.fields else { return Err("a node test that is no image instruction".into()) };
    let vgprs: Vec<u8> = addr
        .iter()
        .flat_map(regs_of)
        .filter_map(|r| match r {
            Reg::V(v) => Some(v),
            _ => None,
        })
        .collect();
    let nodes = if walk.bottom.is_none() { 2 } else { 1 };
    let Some(ray) = vgprs.get(nodes..nodes + 7).and_then(|r| <[u8; 7]>::try_from(r).ok()) else {
        return Err("a node test without a ray".into());
    };
    let at_e = entries(code, walk);
    let mut values = Values {
        code,
        known: HashMap::new(),
        memo: HashMap::new(),
        scene: World::one(1.0).scene(),
        view,
        exec: MASK,
        machine: Machine::of(p.wave64),
    };
    // The ray: numbers of ours where the title computes it.
    for (k, &r) in ray.iter().enumerate() {
        let v = *at_e.get(&Reg::V(r)).ok_or_else(|| format!("the ray's v{r} has no one value where the walk starts"))?;
        let v = source(code, v);
        if values.get(v, DEPTH)[LANE].mark & TITLE != 0 {
            let x = if k == 0 { 1000.0 } else { 0.5 + k as f32 };
            values.known.insert(v, [word(f32::to_bits(x)); LANES]);
        }
    }
    let stage = |values: &mut Values| -> Stage {
        values.memo.clear();
        let mut m = Machine::of(p.wave64);
        m.s[usize::from(EXEC)] = word(MASK);
        for (&r, &v) in &at_e {
            if r != Reg::S(EXEC) && !exec_high(p, r) {
                let w = values.get(v, DEPTH);
                put(&mut m, r, w);
            }
        }
        Stage { code, walk, entry: m }
    };
    let mut st = stage(&mut values);
    let tmax = f32::from_bits(st.entry.v[usize::from(ray[0])][LANE].v);
    if !(tmax > 1.0) {
        return Err(format!("t max is {tmax}"));
    }
    let t_of = |part: f32| if tmax > 4096.0 { 1024.0 * part } else { (tmax * part * 64.0).round() / 64.0 };
    let hit_t = t_of(0.5);

    // A cap the title gives on the walk's iterations: a scalar the walk's count of them is
    // compared with. The query has none: a cap never reached.
    // Ray flags and an instance mask the title computes: registers the walk only reads, by
    // bit instructions, and stops at while they are not known. Taken as no flags and every
    // instance here, and tried with other values below.
    let world = World::one(hit_t);
    let (mut flags_of, mut mask_of): (Option<Reg>, Option<Reg>) = (None, None);
    for _ in 0..4 {
        let (mut turns, mut caps, mut asks) = (0, BTreeSet::new(), BTreeMap::new());
        let ran = st.play(&world, None, &mut |_| true, &mut |m, at| {
            turns += u32::from(at == (walk.e, 0));
            let i = &p.blocks[at.0].insts[at.1];
            let bits: &[Operand] = match (&i.fields, i.name()) {
                (Fields::Sop { src, .. }, "s_lshl_b32" | "s_and_b32") => src,
                (Fields::Valu(f), "v_lshlrev_b32" | "v_and_b32" | "v_and_or_b32" | "v_bfe_u32") => &f.src,
                _ => &[],
            };
            for s in bits {
                if let [reg] = regs_of(s)[..]
                    && m.read(s, LANE, 0).mark & TITLE != 0
                    && matches!(reg, Reg::V(_) | Reg::S(0..106))
                    && at_e.contains_key(&reg)
                    && !written(p, walk, reg)
                {
                    let top = matches!(i.name(), "s_lshl_b32" | "v_lshlrev_b32") && bits.iter().any(|s| constant(s) == Some(24));
                    asks.insert(reg, top);
                }
            }
            let src = match &i.fields {
                Fields::Sop { src, .. } if i.name().starts_with("s_cmp_") && i.name().ends_with("_u32") => &src[..],
                Fields::Valu(f) if i.name().starts_with("v_cmp") && i.name().ends_with("_u32") => &f.src[..2],
                _ => return,
            };
            let [a, b] = [0, 1].map(|k| m.read(&src[k], LANE, 0));
            for (cap, count, k) in [(a, b, 0), (b, a, 1)] {
                // (The count: the turns of the walk, or a register the walk only adds 1 to,
                // wherever it does: some walks count each turn and each test of a bottom
                // node, [`counter`].)
                if cap.mark & TITLE != 0
                    && count.mark == 0
                    && (count.v == turns || counter(p, walk, &src[1 - k]))
                    && let Operand::Scalar { code: r, dwords: 1 } = src[k]
                    && !written(p, walk, Reg::S(r))
                {
                    caps.insert(Reg::S(r));
                }
            }
        });
        if caps.is_empty() && (asks.is_empty() || ran.is_ok()) {
            break;
        }
        if caps.is_empty() {
            for (reg, top) in asks {
                let (kind, value) = if top { (&mut mask_of, 0xFF) } else { (&mut flags_of, 0) };
                if kind.replace(reg).is_some() {
                    return Err("more registers of the title's than one for the ray flags and one for the mask".into());
                }
                values.known.insert(source(code, at_e[&reg]), [word(value); LANES]);
            }
        }
        for r in caps {
            if let Some(&v) = at_e.get(&r) {
                values.known.insert(source(code, v), [word(0xFFFF); LANES]);
            }
        }
        st = stage(&mut values);
    }

    // T min: what the walk compares the candidate's t with, t max aside.
    let mut compared: BTreeSet<At> = BTreeSet::new();
    let mut ran: Result<Left, Stop> = st.play(&world, None, &mut |_| true, &mut |m, at| {
        let i = &p.blocks[at.0].insts[at.1];
        if let Fields::Valu(f) = &i.fields
            && i.name().starts_with("v_cmp")
            && i.name().ends_with("_f32")
            && m.exec() >> LANE & 1 != 0
            && f.src[..2].iter().any(|s| m.read(s, LANE, 0).v == hit_t.to_bits())
        {
            compared.insert(at);
        }
    });
    let mut tmin: Option<Tmin> = None;
    for &at in &compared {
        let i = inst(at);
        let Fields::Valu(f) = &i.fields else { continue };
        for s in &f.src[..2] {
            let found = match *s {
                Operand::Const(_) | Operand::Literal(_) => Some(Tmin::Const(f32::from_bits(st.entry.read(s, LANE, 0).v))),
                Operand::Vector { reg, .. } if reg != ray[0] && !written(p, walk, Reg::V(reg)) => {
                    Some(Tmin::Reg { reg, test: i.machine.offset })
                }
                Operand::Scalar { .. } => return Err(format!("t min in a scalar register ({:#x})", i.machine.offset)),
                _ => None,
            };
            match (found, tmin) {
                (None, _) => {}
                (Some(f), None) => tmin = Some(f),
                (Some(_), Some(_)) => return Err(format!("t is compared with more than t min ({:#x})", i.machine.offset)),
            }
        }
    }
    let Some(tmin) = tmin else {
        return Err(format!("t min not found{}", ran.err().map_or(String::new(), |s| format!(": {}", s.why))));
    };
    let low = match tmin {
        Tmin::Const(t) => t,
        Tmin::Reg { reg, .. } => {
            let v = *at_e.get(&Reg::V(reg)).ok_or("t min's register has no one value where the walk starts")?;
            let v = source(code, v);
            let w = values.get(v, DEPTH)[LANE];
            if w.mark & TITLE != 0 {
                let x = t_of(0.0625);
                values.known.insert(v, [word(x.to_bits()); LANES]);
                st = stage(&mut values);
                ran = st.play(&world, None, &mut |_| true, &mut |_, _| {});
                x
            } else {
                f32::from_bits(w.v)
            }
        }
    };
    let range = (low, tmax);

    // The body, if the walk has one.
    let part = body(&st, &world, ran.is_ok(), hit_t, tmax)?;
    let part = part.as_ref();

    // Single triangles: instance flags, opacity, facing, each with the body's yes and no.
    let mut runs: Vec<(World, bool, Left)> = Vec::new();
    let mut quiet = |_: &Machine, _: At| {};
    let play = |w: &World, yes: bool, quiet: &mut dyn FnMut(&Machine, At)| {
        st.play(w, part, &mut |_| yes, quiet).map_err(|s| {
            let at = inst_offset(p, s.at);
            format!("a run stopped at {at:#x}: {}", s.why)
        })
    };
    for flags in 0..16 {
        if flags & 12 == 12 {
            continue;
        }
        for opaque in [true, false] {
            for positive in [true, false] {
                for yes in [true, false] {
                    let mut w = World::one(hit_t);
                    w.flags = [flags; 2];
                    w.triangles[0].opaque = opaque;
                    w.triangles[0].positive = positive;
                    w.triangles[0].second = flags & 1 != 0 && positive;
                    let left = play(&w, yes, &mut quiet)?;
                    runs.push((w, yes, left));
                }
            }
        }
    }
    // The mask: one bit of it at a time.
    let mut mask = 0;
    let base_hit = runs
        .iter()
        .find(|r| !r.2.bodies.is_empty() || r.2.v.iter().any(|w| *w == word(r.0.hits()[0].triangle)))
        .map(|r| r.0.clone())
        .ok_or("no run has a hit")?;
    let touched = |l: &Left, w: &World| {
        !l.bodies.is_empty() || w.hits().iter().any(|h| changed(&st, l, *h))
    };
    for bit in 0..8 {
        let mut w = base_hit.clone();
        w.masks = [1 << bit; 2];
        let left = play(&w, true, &mut quiet)?;
        mask |= u32::from(touched(&left, &w)) << bit;
        runs.push((w, true, left));
    }
    if mask == 0 {
        return Err("no mask bit lets an instance in".into());
    }
    // t outside its range, and no triangle in range at all.
    for t in [low - 1.0 - low.abs(), tmax * 1.5] {
        let mut w = base_hit.clone();
        w.triangles[0].t = t;
        let left = play(&w, true, &mut quiet)?;
        runs.push((w, true, left));
    }
    // Several triangles: in one instance and in two, near or far first.
    for (a, b) in [(0.25, 0.5), (0.5, 0.25)] {
        for instances in [(0, 0), (0, 1), (1, 0)] {
            for reversed in [false, true] {
                for yes in [true, false] {
                    let mut w = base_hit.clone();
                    w.reversed = reversed;
                    let mut t = w.triangles[0];
                    t.second = false;
                    w.triangles = vec![
                        Triangle { t: t_of(a), instance: instances.0, ..t },
                        Triangle { t: t_of(b), instance: instances.1, ..t },
                    ];
                    let left = play(&w, yes, &mut quiet)?;
                    runs.push((w, yes, left));
                }
            }
        }
    }

    // A front and a back face, near or far first.
    for (a, b) in [(0.25, 0.5), (0.5, 0.25)] {
        for reversed in [false, true] {
            for yes in [true, false] {
                let mut w = base_hit.clone();
                w.reversed = reversed;
                let mut t = w.triangles[0];
                t.second = false;
                w.triangles = vec![Triangle { t: t_of(a), ..t }, Triangle { t: t_of(b), positive: !t.positive, ..t }];
                let left = play(&w, yes, &mut quiet)?;
                runs.push((w, yes, left));
            }
        }
    }

    // The registers the walk's own part writes (its phis too, where it has no body).
    let own = own_writes(p, walk, part);
    // A hit output: the register with the triangle's pointer after a hit. The query's answers
    // per flag set are compared through it.
    let mut fits = Vec::new();
    let faces = [ONLY_FRONT, ONLY_BACK].into_iter().filter(|_| part.is_none() && flags_of.is_none());
    let every = [EVERY, EVERY | ACCEPT_FIRST_HIT_AND_END_SEARCH].into_iter().filter(|_| part.is_none() && flags_of.is_some());
    for flags in flag_sets().into_iter().chain(faces).chain(every) {
        if let Some((hit, committed)) = explain(&st, &runs, part.is_some(), flags, mask, range, &own) {
            fits.push((flags, hit, committed));
        }
    }
    fits.sort_by_key(|f| (f.0 >= EVERY, f.0.count_ones(), f.0));
    if fits.is_empty() {
        #[cfg(test)]
        if super::tests::shown() {
            unexplained(&runs, part.is_some(), mask, range, &own);
        }
        return Err("no ray flags explain what the walk does".into());
    }
    // The title's flags and mask: what the walk does with each value of them.
    let retried = |values: &mut Values, of: Reg, value: u32, worlds: &[(World, bool)]| {
        let v = source(code, at_e[&of]);
        let was = values.known.insert(v, [word(value); LANES]);
        let st = stage(values);
        if let Some(was) = was {
            values.known.insert(v, was);
        }
        let mut runs = Vec::new();
        for (w, yes) in worlds {
            let left = st.play(w, part, &mut |_| *yes, &mut |_, _| {}).map_err(|s| {
                format!("with {of:?} {value:#x} a run stopped at {:#x}: {}", inst_offset(p, s.at), s.why)
            })?;
            runs.push((w.clone(), *yes, left));
        }
        Ok::<_, String>(runs)
    };
    let mut flag_bits = 0;
    if let Some(of) = flags_of {
        let singles: Vec<(World, bool)> =
            runs.iter().filter(|r| r.0.triangles.len() == 1 && r.0.masks == [0xFF; 2] && r.0.flags[0].count_ones() < 2).map(|r| (r.0.clone(), r.1)).collect();
        let mut tried = Vec::new();
        for value in flag_sets().into_iter().filter(|f| f & ACCEPT_FIRST_HIT_AND_END_SEARCH == 0) {
            tried.push((value, retried(&mut values, of, value, &singles)?));
        }
        // Which of the flags it heeds: the most that explain every run.
        let all = [FORCE_OPAQUE, FORCE_NON_OPAQUE, CULL_BACK_FACING_TRIANGLES, CULL_FRONT_FACING_TRIANGLES, CULL_OPAQUE, CULL_NON_OPAQUE];
        let mut sets: Vec<u32> =
            (1..1u32 << all.len()).map(|n| all.iter().enumerate().filter(|(k, _)| n >> k & 1 != 0).map(|(_, f)| f).sum()).collect();
        sets.sort_by_key(|s| (std::cmp::Reverse(s.count_ones()), *s));
        let heeded = |flags: u32, r: usize| {
            sets.iter().copied().find(|bits| {
                tried.iter().all(|(value, runs)| {
                    explained_by(runs, part.is_some(), flags | value & bits, mask, range, r, false).is_some()
                })
            })
        };
        let at = fits.iter().enumerate().find_map(|(k, f)| Some((k, heeded(f.0, f.1)?)));
        let (k, bits) = at.ok_or_else(|| format!("{of:?} is not the ray's flags"))?;
        flag_bits = bits;
        fits.swap(0, k);
    }
    let (flags, hit_register, committed) = fits.swap_remove(0);
    let facing = (flags & (ONLY_FRONT | ONLY_BACK) != 0).then_some(flags & ONLY_FRONT != 0);
    if let Some(of) = mask_of {
        for bit in 0..8 {
            for seen in [1 << bit, 0xFF ^ 1 << bit] {
                let mut w = base_hit.clone();
                w.masks = [seen; 2];
                let runs = retried(&mut values, of, 1 << bit, &[(w, true)])?;
                if explained_by(&runs, part.is_some(), flags, mask & 1 << bit, range, hit_register, false).is_none() {
                    return Err(format!("{of:?} is not the instance mask"));
                }
            }
        }
    }
    // The outputs: what each register read after the walk means in every run.
    let after = read_after(code, walk, &own, true);
    // (and those a later plain move rewrites: where that move runs under a mask, the other
    // lanes still read what the walk left)
    let masked = read_after(code, walk, &own, false);
    let mut outputs: Vec<(u8, Meaning)> = Vec::new();
    let all = [
        Meaning::Hit,
        Meaning::Instance,
        Meaning::Zero,
        Meaning::CommittedTOrEntry,
        Meaning::HitKind,
        Meaning::BaryI,
        Meaning::BaryJ,
    ];
    let meaning_of = |r: u8| {
        let entry = st.entry.v[usize::from(r)][LANE];
        let fits: Vec<Meaning> = all
            .into_iter()
            .filter(|&m| {
                runs.iter().zip(&committed).all(|((_, _, l), h)| means(m, l.v[usize::from(r)], h.as_ref(), Some(entry)))
            })
            .collect();
        match fits[..] {
            [m] => Some(m),
            [] if counts(&runs, r) => Some(Meaning::Zero),
            [] if facing.is_some_and(|f| nearest_other(&runs, &committed, r, entry, mask, range, f)) => Some(Meaning::NearestOther),
            _ => None,
        }
    };
    for &r in &after {
        if let Some(m) = meaning_of(r) {
            outputs.push((r, m));
        }
        #[cfg(test)]
        if super::tests::shown() && meaning_of(r).is_none() {
            let e = st.entry.v[usize::from(r)][LANE];
            let w: BTreeSet<String> = runs
                .iter()
                .zip(&committed)
                .map(|(x, h)| {
                    let w = x.2.v[usize::from(r)];
                    format!("{:x}/{}:{}", w.v, w.mark, h.map_or("miss".into(), |h| format!("{:x},{}", h.triangle, f32::from_bits(h.t))))
                })
                .collect();
            println!("  {:#x} v{r} at E {:x}/{}: {}", p.blocks[walk.e].offset, e.v, e.mark, w.into_iter().take(7).collect::<Vec<_>>().join(" "));
        }
    }
    // A register a masked move may leave as the walk left it, with a meaning that is the
    // register's value at E on a miss (the committed kind and barycentrics, which the title
    // copies out under the mask of the lanes that hit): an output too. The plan's lane-wise
    // liveness finds the read, and refuses a walk that does not list it.
    for &r in masked.difference(&after) {
        if let Some(m @ (Meaning::HitKind | Meaning::BaryI | Meaning::BaryJ)) = meaning_of(r) {
            outputs.push((r, m));
        }
    }
    // (the query's hit is always one of the outputs)
    if !outputs.iter().any(|o| o.1 == Meaning::Hit) {
        let hit = own.iter().find_map(|r| match r {
            Reg::V(v) if !after.contains(v) && meaning_of(*v) == Some(Meaning::Hit) => Some(*v),
            _ => None,
        });
        outputs.push((hit.ok_or("no register holds the hit's pointer after the walk")?, Meaning::Hit));
    }
    let mut candidates = match part {
        Some(part) => candidates(code, walk, part, &runs, &own, &st.entry)?,
        None => Candidates::default(),
    };
    // A committed register the body reads: where the first commit ends the search, it holds
    // what it did at E, in the query's loop as in the walk.
    if flags & ACCEPT_FIRST_HIT_AND_END_SEARCH != 0 {
        candidates.vectors.retain(|&(r, m)| {
            let kept = runs.iter().flat_map(|x| &x.2.bodies).all(|b| b[usize::from(r)] == st.entry.v[usize::from(r)][LANE]);
            m == Meaning::Hit || !kept || outputs.iter().all(|o| o.0 != r)
        });
    }
    // A register the body finds as it was at E ([`Candidates::kept`]) is not listed: the query's
    // loop keeps it so only where it is an output the edge out to X writes and the search ends
    // at the first commit, and the plan refuses any other the body may read in some lane (its
    // check 4, lane by lane: the body's code may reach a read of one only by branches no lane
    // that runs it takes, as where each side of a choice writes it before the join reads it).
    // (one no meaning fits is no output: the plan lets a body read an output where the search
    // ends at the first commit, taking it to hold what it did at E)
    let _ = &candidates.kept;
    if let Some(r) = candidates.unknown.iter().find(|&&r| outputs.iter().any(|o| o.0 == r)) {
        return Err(format!("the body reads v{r}, an output whose meaning at the body is not known"));
    }
    // A register the walk ends with 0 in and gives the body a value in: one of its own, not read
    // after it as far as lanes go (the plan says so if one is).
    outputs.retain(|o| o.1 != Meaning::Zero || candidates.vectors.iter().all(|c| c.0 != o.0));
    let offset = |at: At| inst(at).machine.offset;
    let site = Site {
        entry: p.blocks[walk.e].offset,
        exit: p.blocks[walk.x].offset,
        test: offset(walk.test),
        bottom: walk.bottom.map(offset),
        ray,
        view: offset(view),
        same: offset(view),
        view_at: view_at(inst(view)),
        roots: &[],
        flags: if facing.is_some() { FORCE_NON_OPAQUE } else { flags & !EVERY },
        mask,
        flags_of: flags_of.map(|r| (r, flag_bits)),
        mask_of,
        tmin,
        outputs: &[],
        loads: &[],
        body: None,
        pair: None,
        facing,
        every: flags & EVERY != 0,
    };
    Ok(Found { site, view, part: part.cloned(), candidates, outputs })
}

/// Where a view load reads ([`ViewAt`]): the view heap's place its `soffset` SGPR adds, or a
/// fixed place. ([`super::plan`] asks what the base is.)
pub(super) fn view_at(load: &Inst) -> ViewAt {
    match load.fields {
        Fields::Smem { soffset: Operand::Scalar { code, .. }, .. } if code != crate::gfx10::NULL && code < 106 => {
            ViewAt::Heap { index: code }
        }
        _ => ViewAt::Table,
    }
}

fn inst_offset(p: &Program, at: At) -> usize {
    p.blocks[at.0].insts.get(at.1).map_or(p.blocks[at.0].offset, |i| i.machine.offset)
}

/// Whether the walk writes `r`.
fn written(p: &Program, walk: &Walk, r: Reg) -> bool {
    p.blocks.iter().enumerate().any(|(b, block)| walk.w[b] && block.insts.iter().any(|i| i.write(r).is_some()))
}

/// Whether `count` is a VGPR the walk writes only by adding 1 to it (`v_add_nc_u32 r, 1, r`,
/// once at least) or by a plain copy of another VGPR: its count of iterations, whatever it counts them by. A cap of the title's
/// on such a count is one the query does not have ([`one`]).
fn counter(p: &Program, walk: &Walk, count: &Operand) -> bool {
    let [Reg::V(r)] = regs_of(count)[..] else { return false };
    let mut adds = 0;
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| walk.w[*b]) {
        let _ = b;
        for i in block.insts.iter().filter(|i| i.write(Reg::V(r)).is_some()) {
            let Fields::Valu(f) = &i.fields else { return false };
            let plain = f.abs == 0 && f.neg == 0 && f.sdwa.is_none() && f.dpp.is_none() && f.omod == 0;
            let one_more = i.name() == "v_add_nc_u32"
                && f.src.len() == 2
                && f.src.iter().any(|s| constant(s) == Some(1))
                && f.src.iter().any(|s| regs_of(s)[..] == [Reg::V(r)]);
            // (or takes back a copy of itself kept in another register)
            let copy = i.name() == "v_mov_b32" && matches!(f.src.first(), Some(Operand::Vector { .. }));
            if !plain || !(one_more || copy) {
                return false;
            }
            adds += u32::from(one_more);
        }
    }
    adds > 0
}

/// Whether the run left a register that holds the hit's pointer and did not at E.
fn changed(st: &Stage, l: &Left, h: Hit) -> bool {
    l.v.iter().zip(&st.entry.v).any(|(w, e)| *w == word(h.triangle) && e[LANE] != *w)
}

/// The walk's iteration count: a number that goes with the node tests the run took (whatever
/// the register held at E: 0, or a count of an earlier walk's that each pass writes over).
fn counts(runs: &[(World, bool, Left)], r: u8) -> bool {
    let of = |l: &Left| l.v[usize::from(r)];
    if !runs.iter().all(|(_, _, l)| of(l).mark == 0 && (1..=2 * l.tests + 2).contains(&of(l).v)) {
        return false;
    }
    let mut pairs: Vec<(u32, u32)> = runs.iter().map(|(_, _, l)| (l.tests, of(l).v)).collect();
    pairs.sort_unstable();
    pairs.windows(2).all(|p| p[0].0 == p[1].0 || p[0].1 <= p[1].1) && pairs[0].1 < pairs[pairs.len() - 1].1
}

/// The register with the committed pointer and the hit each run should leave under `flags`, if every run is as D3D12 says: the body
/// entered for the candidates, and a hit left in some one register of `own` (0 where none).
fn explain(
    st: &Stage,
    runs: &[(World, bool, Left)],
    body: bool,
    flags: u32,
    mask: u32,
    range: (f32, f32),
    own: &BTreeSet<Reg>,
) -> Option<(usize, Vec<Option<Hit>>)> {
    let vgprs: Vec<usize> = own
        .iter()
        .filter_map(|r| match r {
            Reg::V(v) => Some(usize::from(*v)),
            _ => None,
        })
        .filter(|&v| st.entry.v[v][LANE] == word(0))
        .collect();
    vgprs.into_iter().find_map(|r| Some((r, explained_by(runs, body, flags, mask, range, r, true)?)))
}

/// [`explain`] with VGPR `r` as the one that keeps the committed pointer; `all`: the runs are
/// all there are, so that some has a hit, and some a farther one left if the first hit ends it.
#[allow(clippy::too_many_arguments)]
fn explained_by(
    runs: &[(World, bool, Left)],
    body: bool,
    flags: u32,
    mask: u32,
    range: (f32, f32),
    r: usize,
    all: bool,
) -> Option<Vec<Option<Hit>>> {
    // For each run the hits that may be left: with the first accepted hit ending the search
    // any of them, else the nearest.
    let first = flags & ACCEPT_FIRST_HIT_AND_END_SEARCH != 0;
    let mut out = Vec::new();
    let mut early = false;
    for (w, yes, l) in runs {
        let hits = w.hits();
        let answers: Vec<Answer> = hits.iter().map(|h| answer(flags, mask, range, h)).collect();
        let accepted: Vec<Hit> = hits
            .iter()
            .zip(&answers)
            .filter(|(_, a)| **a == Answer::Committed || **a == Answer::Candidate && *yes && body)
            .map(|(h, _)| *h)
            .collect();
        let nearest = accepted.iter().copied().min_by(|a, b| f32::from_bits(a.t).total_cmp(&f32::from_bits(b.t)));
        let left = match hits.iter().copied().find(|h| l.v[r] == word(h.triangle)) {
            None if l.v[r] != word(0) => return None,
            left => left,
        };
        let hit = match (nearest, left) {
            (None, None) => None,
            (Some(n), Some(h)) if n == h => Some(h),
            (Some(_), Some(h)) if first && accepted.contains(&h) => {
                early = true;
                Some(h)
            }
            _ => return None,
        };
        // The body runs for the candidates, and for no others.
        let candidates = answers.iter().filter(|a| **a == Answer::Candidate).count();
        if body {
            let (least, most) = match (candidates, hits.len()) {
                (0, _) => (0, 0),
                (n, 1) => (n, n),
                // (the search that ends at the first commit)
                _ if first && *yes => (1, 1),
                // (a nearer hit accepted first hides the other)
                (n, _) => (if *yes { 1 } else { n }, n),
            };
            if !(least..=most).contains(&l.bodies.len()) {
                return None;
            }
            for b in &l.bodies {
                if !hits.iter().zip(&answers).any(|(h, a)| *a == Answer::Candidate && b.contains(&word(h.triangle)) && b.contains(&word(h.t))) {
                    return None;
                }
            }
        }
        out.push(hit);
    }
    // (the search that ends at the first accepted hit is told by a farther hit left)
    (!all || first == early && out.iter().any(Option::is_some)).then_some(out)
}

/// Prints the flags and register that explain the most runs, and the runs they do not.
#[cfg(test)]
fn unexplained(runs: &[(World, bool, Left)], body: bool, mask: u32, range: (f32, f32), own: &BTreeSet<Reg>) {
    for r in own.iter().filter_map(|r| if let Reg::V(v) = r { Some(usize::from(*v)) } else { None }) {
        let n = runs.iter().filter(|x| x.0.hits().iter().any(|h| x.2.v[r] == word(h.triangle))).count();
        if n > 0 {
            println!("  HOLDS v{r} in {n}");
        }
    }
    let mut best = (0, 0, 0);
    let fits = |run: &(World, bool, Left), flags: u32, r: usize| {
        explained_by(&[(run.0.clone(), run.1, run.2.clone())], body, flags, mask, range, r, false).is_some()
    };
    for flags in flag_sets() {
        for r in own.iter().filter_map(|r| if let Reg::V(v) = r { Some(usize::from(*v)) } else { None }) {
            let one = std::env::var("LARP_TEST_REG").ok().and_then(|v| v.parse().ok()).is_none_or(|v: usize| v == r);
            if one && runs.iter().any(|x| x.0.hits().iter().any(|h| x.2.v[r] == word(h.triangle))) {
                best = best.max((runs.iter().filter(|x| fits(x, flags, r)).count(), flags, r));
            }
        }
    }
    let (n, flags, r) = best;
    println!("  UNEXPLAINED {n} of {} with flags {flags:#x}, v{r}, mask {mask:#x}, body {body}, range {range:?}", runs.len());
    for x in runs.iter().filter(|x| !fits(x, flags, r)) {
        let hits: Vec<String> = x.0.hits().iter().map(|h| format!("{:x}@{}", h.triangle, f32::from_bits(h.t))).collect();
        let t = &x.0.triangles[0];
        println!(
            "  RUN inst {:x?} masks {:x?} opaque {} positive {} yes {} n {} bodies {} left {:x}/{} hits {}",
            x.0.flags, x.0.masks, t.opaque, t.positive, x.1, x.0.triangles.len(), x.2.bodies.len(), x.2.v[r].v, x.2.v[r].mark, hits.join(" ")
        );
    }
}

/// The registers the walk's own part writes: not those only its body does.
fn own_writes(p: &Program, walk: &Walk, part: Option<&Part>) -> BTreeSet<Reg> {
    let mut out = BTreeSet::new();
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| walk.w[*b]) {
        if part.is_none() {
            out.extend(block.phis.iter().map(|ph| ph.reg));
        }
        for (i, inst) in block.insts.iter().enumerate() {
            if part.is_none_or(|q| !q.contains((b, i))) {
                out.extend(inst.writes.iter().map(|w| w.0));
            }
        }
    }
    out
}

/// The VGPRs of `own` that may be read after X with what the walk left in them. `moves`:
/// whether a plain move (`v_mov_b32`) ends a register's value as a scalar write does, which it
/// does in the lanes it runs in.
fn read_after(code: &Code, walk: &Walk, own: &BTreeSet<Reg>, moves: bool) -> BTreeSet<u8> {
    let p = code.p;
    // Live registers backward from every block but the walk's.
    let n = p.blocks.len();
    let mut live: Vec<BTreeSet<Reg>> = vec![BTreeSet::new(); n];
    let mut changed = true;
    while changed {
        changed = false;
        for &b in code.order.iter().rev().filter(|&&b| !walk.w[b]) {
            let mut l: BTreeSet<Reg> = BTreeSet::new();
            for s in p.blocks[b].exit.successors() {
                if !walk.w[s] {
                    l.extend(live[s].iter().copied());
                }
            }
            for inst in p.blocks[b].insts.iter().rev() {
                // (a vector write may leave lanes as they were)
                for w in &inst.writes {
                    if matches!(w.0, Reg::S(_) | Reg::Scc) || moves && inst.name() == "v_mov_b32" {
                        l.remove(&w.0);
                    }
                }
                l.extend(reads_of(p, inst).into_iter().filter(|r| own.contains(r)));
            }
            if l != live[b] {
                live[b] = l;
                changed = true;
            }
        }
    }
    live[walk.x]
        .iter()
        .filter_map(|r| match r {
            Reg::V(v) => Some(*v),
            _ => None,
        })
        .collect()
}

/// The walk's candidate body: where a run goes for a non-opaque triangle and not for an
/// opaque one (or, where every triangle goes there, not for one out of range).
fn body(st: &Stage, world: &World, ended: bool, hit_t: f32, tmax: f32) -> Result<Option<Part>, String> {
    let p = st.code.p;
    let trail = |w: &World| {
        let mut at = Vec::new();
        let r = st.play(w, None, &mut |_| true, &mut |m, i| {
            if m.exec() >> LANE & 1 != 0 {
                at.push(i);
            }
        });
        (at, r)
    };
    let mut other = world.clone();
    other.triangles[0].opaque = false;
    let (on, last) = trail(&other);
    if ended && last.is_ok() {
        return Ok(None);
    }
    let without = if ended {
        trail(world).0
    } else {
        let mut far = world.clone();
        far.triangles[0].t = tmax * 1.5;
        let (at, r) = trail(&far);
        if let Err(s) = r {
            return Err(format!("a run without a hit stopped at {:#x}: {}", inst_offset(p, s.at), s.why));
        }
        at
    };
    let without: HashSet<At> = without.into_iter().collect();
    let start = on.iter().position(|at| !without.contains(at)).ok_or("no code of its own for a non-opaque triangle")?;
    // From the first instruction of its own on: the body starts at the first one from which
    // all it reads of the walk is the candidate's.
    let hit = other.hits()[0];
    let mut why = String::new();
    for &c in on[start..].iter().take(48) {
        // The registers there.
        let mut m = None;
        let _ = st.play(&other, None, &mut |_| true, &mut |x, at| {
            if at == c && m.is_none() {
                m = Some(x.clone());
            }
        });
        let Some(m) = m else { continue };
        match part_at(st, c, &m, &hit) {
            Ok(part) => {
                let own = own_writes(p, st.walk, Some(&part));
                let mut runs = Vec::new();
                for flags in [0, COUNTER_CLOCKWISE] {
                    for positive in [true, false] {
                        for second in [true, false] {
                            let mut w = other.clone();
                            w.flags = [flags | CULL_DISABLE; 2];
                            w.triangles[0].positive = positive;
                            w.triangles[0].second = second;
                            w.triangles[0].t = if second { hit_t } else { hit_t * 0.75 };
                            if let Ok(l) = st.play(&w, Some(&part), &mut |_| true, &mut |_, _| {}) {
                                runs.push((w, true, l));
                            }
                        }
                    }
                }
                if runs.is_empty() {
                    why = "no run passes the body".into();
                    continue;
                }
                match candidates(st.code, st.walk, &part, &runs, &own, &st.entry) {
                    Ok(_) => return Ok(Some(part)),
                    Err(e) => why = e,
                }
            }
            Err(e) => why = e,
        }
        #[cfg(test)]
        if super::tests::shown() {
            println!("  body from {:#x}: {why}", inst_offset(p, c));
        }
    }
    let first = inst_offset(p, on[start]);
    let stop = last.err().map_or(String::new(), |s| format!("; stopped at {:#x}: {}", inst_offset(p, s.at), s.why));
    Err(format!("the candidate body from {first:#x}: {why}{stop}"))
}

/// The body that starts at `c`, with the registers `m` there: up to the select of the
/// candidate's pointer.
fn part_at(st: &Stage, c: At, m: &Machine, hit: &Hit) -> Result<Part, String> {
    let (p, walk) = (st.code.p, st.walk);
    let pointers: Vec<u8> = (0..=255u8).filter(|&v| m.v[usize::from(v)][LANE] == word(hit.triangle)).collect();
    // The blocks from C on, in order.
    let mut reach = vec![false; p.blocks.len()];
    let mut work = p.blocks[c.0].exit.successors().to_vec();
    while let Some(b) = work.pop() {
        if walk.w[b] && b != walk.e && !reach[b] && st.code.index[b] > st.code.index[c.0] {
            reach[b] = true;
            work.extend(p.blocks[b].exit.successors());
        }
    }
    let blocks = st.code.order.iter().copied().filter(|&b| b == c.0 || reach[b]);
    let mut select = None;
    'found: for b in blocks {
        for (i, inst) in p.blocks[b].insts.iter().enumerate().skip(if b == c.0 { c.1 } else { 0 }) {
            if inst.name() == "v_cndmask_b32"
                && let Fields::Valu(f) = &inst.fields
                && f.src[..2].iter().any(|s| matches!(*s, Operand::Vector { reg, .. } if pointers.contains(&reg)))
            {
                select = Some((b, i, f));
                break 'found;
            }
        }
    }
    let (jb, sel, f) = select.ok_or("no select of the candidate's pointer after it")?;
    let insts = &p.blocks[jb].insts;
    let on_set = matches!(f.src[1], Operand::Vector { reg, .. } if pointers.contains(&reg));
    let mask = match f.src.get(2) {
        Some(&Operand::Scalar { code, .. }) => Reg::S(code),
        _ => Reg::S(VCC),
    };
    let made = insts[sel].read(mask).ok_or("a select without a mask")?;
    let Some(&Def::Inst(cb, ci)) = st.code.def.get(&made) else { return Err("the commit's mask is a join".into()) };
    let cmp = &p.blocks[cb].insts[ci];
    let eq = match cmp.name() {
        "v_cmp_eq_u32" | "v_cmp_eq_i32" => true,
        "v_cmp_ne_u32" | "v_cmp_ne_i32" => false,
        n => return Err(format!("the commit's mask at {:#x} is {n}", cmp.machine.offset)),
    };
    let Fields::Valu(cf) = &cmp.fields else { return Err("the commit's mask".into()) };
    let (decision, value) = match (&cf.src[0], &cf.src[1]) {
        (Operand::Vector { reg, .. }, k) | (k, Operand::Vector { reg, .. }) => {
            (*reg, constant(k).ok_or("the decision is not compared with a constant")?)
        }
        _ => return Err("the decision is not a VGPR".into()),
    };
    let commit = if eq == on_set { Commit::Eq(value) } else { Commit::Ne(value) };
    // J: back over the selects of the same mask and their compare.
    let mut j = sel;
    while j > if jb == c.0 { c.1 } else { 0 } {
        let i = &insts[j - 1];
        let ours = i.name() == "v_cndmask_b32" && i.read(mask) == Some(made) || (jb, j - 1) == (cb, ci);
        if !ours {
            break;
        }
        j -= 1;
    }
    let j = (jb, j);
    // The blocks between.
    let mut inside = vec![false; p.blocks.len()];
    inside[c.0] = true;
    if c.0 != jb {
        let mut work = p.blocks[c.0].exit.successors().to_vec();
        while let Some(b) = work.pop() {
            if !walk.w[b] || b == walk.e {
                return Err("it leaves the walk".into());
            }
            if !inside[b] {
                inside[b] = true;
                if b != jb {
                    work.extend(p.blocks[b].exit.successors());
                }
            }
        }
    } else if j.1 <= c.1 {
        return Err("it is empty".into());
    }
    let mut part = Part { c, j, decision, commit, writes: Vec::new(), blocks: inside };
    let mut writes = BTreeSet::new();
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| part.blocks[*b]) {
        for (i, inst) in block.insts.iter().enumerate() {
            if part.contains((b, i)) {
                writes.extend(inst.writes.iter().map(|w| w.0));
            }
        }
    }
    part.writes = writes.into_iter().collect();
    Ok(part)
}

/// The registers of the walk the body reads, with their meanings in every run.
fn candidates(
    code: &Code,
    walk: &Walk,
    part: &Part,
    runs: &[(World, bool, Left)],
    own: &BTreeSet<Reg>,
    entry: &Machine,
) -> Result<Candidates, String> {
    let p = code.p;
    let _ = walk;
    let (mut kept, mut unknown) = (Vec::new(), Vec::new());
    // Read before written, from C to J.
    let mut live: HashMap<usize, BTreeSet<Reg>> = HashMap::new();
    let blocks: Vec<usize> = code.order.iter().copied().filter(|&b| part.blocks[b]).collect();
    for _ in 0..2 {
        for &b in blocks.iter().rev() {
            let mut l: BTreeSet<Reg> = BTreeSet::new();
            if b != part.j.0 || part.c.0 == part.j.0 && b != part.j.0 {
                for s in p.blocks[b].exit.successors() {
                    l.extend(live.get(&s).into_iter().flatten().copied());
                }
            }
            for (i, inst) in p.blocks[b].insts.iter().enumerate().rev() {
                if part.contains((b, i)) {
                    for w in &inst.writes {
                        l.remove(&w.0);
                    }
                    l.extend(reads_of(p, inst));
                }
            }
            live.insert(b, l);
        }
    }
    let reads: Vec<Reg> =
        live.get(&part.c.0).into_iter().flatten().copied().filter(|r| own.contains(r) && *r != Reg::S(EXEC) && !exec_high(p, *r)).collect();
    let events: Vec<(Hit, &Vec<Word>)> = runs
        .iter()
        .filter(|r| r.0.triangles.len() == 1)
        .flat_map(|(w, _, l)| l.bodies.iter().map(|b| (w.hits()[0], b)))
        .collect();
    if events.is_empty() {
        return Err("no run enters the body".into());
    }
    let mut out = Vec::new();
    let mut raw = Vec::new();
    let mut scalars = Vec::new();
    for r in reads {
        let v = match r {
            Reg::V(v) => v,
            // The wave's one instance: its pointer, or a word that is the same at each entry
            // of the body for it.
            Reg::S(s @ 0..106) => {
                let words: BTreeSet<(u32, u8)> =
                    events.iter().map(|(_, b)| b[SCALARS + usize::from(s)]).map(|w| (w.v, w.mark)).collect();
                let one = words.first().filter(|w| words.len() == 1 && w.1 == 0);
                let &(w, _) = one.ok_or_else(|| format!("the body reads the walk's s{s}, which is not of the instance"))?;
                scalars.push((s, if w == INSTANCES[0] { Scalar::Pointer } else { Scalar::Address }, w));
                continue;
            }
            _ => return Err(format!("the body reads the walk's {r:?}")),
        };
        let word_of = |b: &Vec<Word>| b[usize::from(v)];
        let all =
            [Meaning::Hit, Meaning::Instance, Meaning::T, Meaning::HitKind, Meaning::BaryI, Meaning::BaryJ, Meaning::Zero];
        let fits: Vec<Meaning> =
            all.into_iter().filter(|&m| events.iter().all(|(h, b)| means(m, word_of(b), Some(h), None))).collect();
        let sign = |h: &Hit| if h.positive { 0xFE } else { 0xFF };
        match fits[..] {
            [m] => out.push((v, m)),
            [] if events.iter().all(|(h, b)| word_of(b) == word(sign(h))) => {
                raw.push(v);
                out.push((v, Meaning::HitKind));
            }
            [] if events.iter().all(|(h, b)| word_of(b) == word(u32::from(h.ccw))) => {
                raw.push(v);
                out.push((v, Meaning::Zero));
            }
            // One constant of the walk's own at every entry of the body in every run (those of
            // several triangles too): the query's loop gives it as the walk does.
            [] if constant_at_entries(runs, v).is_some() => {
                out.push((v, Meaning::Const(constant_at_entries(runs, v).expect("checked"))));
            }
            // What it held at E, at every entry of the body in every run (those of several
            // triangles too, where a commit may come before an entry): a committed register
            // the walk has not written yet whenever a body runs.
            [] if runs.iter().flat_map(|r| &r.2.bodies).all(|b| word_of(b) == entry.v[usize::from(v)][LANE]) => kept.push(v),
            // No meaning fits: not listed either. The body's code reaches a read of it from C,
            // which no lane may take with the register unwritten (a word the walk's own test of
            // the candidate made, written again under the body's masks before any read): the
            // plan's check 4 says, lane by lane, and refuses the walk if one may.
            _ => {
                #[cfg(test)]
                if super::tests::shown() {
                    let seen: BTreeSet<String> = events
                        .iter()
                        .map(|(h, b)| format!("{:x}/{} where the triangle is {:x}", word_of(b).v, word_of(b).mark, h.triangle))
                        .collect();
                    let seen: Vec<String> = seen.into_iter().take(4).collect();
                    println!("  the body may read v{v}, whose meaning is not known ({fits:?}; {})", seen.join(", "));
                }
                unknown.push(v);
            }
        }
    }
    // The hit kind from the denominator's sign alone, and the instance's flag: the body
    // brings them together itself, by an XOR of the one with the other and nothing else.
    if !raw.is_empty() {
        let [a, b] = raw[..] else { return Err("the candidate's facing without its instance's flag".into()) };
        for (bl, block) in p.blocks.iter().enumerate().filter(|(b, _)| part.blocks[*b]) {
            for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| part.contains((bl, *i))) {
                let reads = reads_of(p, inst);
                let (ra, rb) = (reads.contains(&Reg::V(a)), reads.contains(&Reg::V(b)));
                if (ra || rb) && !(ra && rb && inst.name() == "v_xor_b32") {
                    return Err(format!("the candidate's facing is read at {:#x} without its instance's flag", inst_offset(p, (bl, i))));
                }
            }
        }
    }
    // With several triangles each entry of the body is for one of them.
    let one_of = |w: &World, b: &Vec<Word>| {
        w.hits().iter().any(|h| {
            out.iter().all(|&(v, m)| raw.contains(&v) || means(m, b[usize::from(v)], Some(h), None))
                && scalars.iter().all(|&(s, _, first)| {
                    // (a word of an address moves with the instance, or is its high word)
                    let moved = |by: u32| b[SCALARS + usize::from(s)] == word(first.wrapping_add(by));
                    let by = h.instance.wrapping_sub(INSTANCES[0]);
                    moved(by) && first == INSTANCES[0] || moved(by << 3) || first == 0 && moved(0)
                })
        })
    };
    if !runs.iter().all(|(w, _, l)| l.bodies.iter().all(|b| one_of(w, b))) {
        return Err("the candidate's registers are of no one triangle".into());
    }
    // The candidate's pointer, which the walk's select takes.
    if !out.iter().any(|o| o.1 == Meaning::Hit) {
        let sel = p.blocks[part.j.0].insts[part.j.1..].iter().find_map(|i| match &i.fields {
            Fields::Valu(f) if i.name() == "v_cndmask_b32" => f.src[..2].iter().find_map(|s| match *s {
                Operand::Vector { reg, .. } if events.iter().all(|(h, b)| b[usize::from(reg)] == word(h.triangle)) => Some(reg),
                _ => None,
            }),
            _ => None,
        });
        out.push((sel.ok_or("the candidate's pointer is not what the walk selects")?, Meaning::Hit));
    }
    Ok(Candidates { vectors: out, scalars, kept, unknown })
}

/// The one unmarked word `v` holds at every entry of a body in every run, if it is one.
fn constant_at_entries(runs: &[(World, bool, Left)], v: u8) -> Option<u32> {
    let mut words = runs.iter().flat_map(|r| &r.2.bodies).map(|b| b[usize::from(v)]);
    let first = words.next()?;
    (first.mark == 0 && words.all(|w| w == first)).then_some(first.v)
}

/// The mark of a value made from a pointer a walk leaves.
const POINTER: u8 = 2;

/// Addresses computed from the pointers a walk leaves: each value as the words it may be, each
/// with the lanes in which it is so ([`Lanes`]).
struct Follow<'l, 'c, 'a> {
    code: &'c Code<'a>,
    lanes: &'l mut Lanes<'a>,
    known: HashMap<Value, Word>,
    memo: HashMap<Value, Words>,
    /// The structures' memory a load of a base gives.
    scene: Scene,
    nothing: Scene,
    machine: Machine,
}

type Words = Vec<(Word, Bool)>;

/// Words one value may be, and what one instruction's operands may be together, at most
/// (past it the value is unknown, and a load through it is not listed). Two walks whose hits
/// the same loads read double what each value may be: the corners of a triangle, each by the
/// pointer's kind and by which walk it came from, pass the narrow one. [`find`] takes the wide
/// one first, and the narrow one where the lane conditions outgrow their table with it.
const CHOICES: [usize; 2] = [96, 24];

thread_local! {
    /// Which of [`CHOICES`] this thread's [`find`] is at.
    static NARROW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`CHOICES`], as [`find`] has it now.
fn choices() -> usize {
    CHOICES[usize::from(NARROW.with(std::cell::Cell::get))]
}

impl Follow<'_, '_, '_> {
    fn get(&mut self, v: Value, depth: usize) -> Words {
        const UNKNOWN: Word = Word { v: 0, mark: TITLE };
        if let Some(&w) = self.known.get(&v) {
            return vec![(w, Bool::TRUE)];
        }
        if let Some(w) = self.memo.get(&v) {
            return w.clone();
        }
        if depth == 0 {
            return vec![(UNKNOWN, Bool::TRUE)];
        }
        self.memo.insert(v, Vec::new());
        let made = self.make(v, depth - 1).unwrap_or(vec![(UNKNOWN, Bool::TRUE)]);
        // (what is the title's is one word)
        let mut out: Words = Vec::new();
        for (w, c) in made {
            let w = if w.mark & TITLE != 0 { UNKNOWN } else { w };
            match out.iter_mut().find(|o| o.0 == w) {
                Some(o) => o.1 = self.lanes.or(o.1, c),
                None => out.push((w, c)),
            }
        }
        out.sort_by_key(|o| (o.0.v, o.0.mark));
        // In a lane where it may come from a pointer, that is what matters.
        let pointers = out.iter().filter(|o| o.0.mark == POINTER).fold(Bool::FALSE, |c, o| self.lanes.or(c, o.1));
        let others = self.lanes.not(pointers);
        for o in out.iter_mut().filter(|o| o.0.mark != POINTER) {
            o.1 = self.lanes.and(o.1, others);
        }
        out.retain(|o| o.1 != Bool::FALSE);
        if out.len() > choices() {
            out = vec![(UNKNOWN, Bool::TRUE)];
        }
        self.memo.insert(v, out.clone());
        out
    }

    fn make(&mut self, v: Value, depth: usize) -> Option<Words> {
        let p = self.code.p;
        match *self.code.def.get(&v)? {
            Def::Input => None,
            Def::Phi(b, k) => {
                let mut out = Vec::new();
                for (n, &a) in p.blocks[b].phis[k].args.iter().enumerate() {
                    let d = self.lanes.defs.get(&a).copied();
                    for (w, c) in self.get(a, depth) {
                        let c = self.lanes.carry_fwd(c, b, n, d);
                        if c != Bool::FALSE {
                            out.push((w, c));
                        }
                    }
                }
                Some(out)
            }
            Def::Inst(b, i) => {
                let inst = &p.blocks[b].insts[i];
                let reg = inst.writes.iter().find(|w| w.1 == v)?.0;
                if matches!(reg, Reg::S(EXEC)) || exec_high(p, reg) {
                    return None;
                }
                let modelled = matches!(inst.fields, Fields::Valu(_) | Fields::Sop { .. })
                    || inst.name() == "global_load_dword";
                let guard = if matches!(reg, Reg::V(_)) { self.lanes.guards[b][i] } else { None };
                let mut out = Vec::new();
                let all = if modelled { self.inputs((b, i), guard, depth) } else { None };
                for (operands, mark, c) in all.unwrap_or(vec![(Vec::new(), TITLE, guard.unwrap_or(Bool::TRUE))]) {
                    self.give(&operands);
                    let w = if mark & TITLE != 0 && inst.name() == "global_load_dword" || operands.is_empty() && mark != 0 {
                        Word { v: 0, mark: TITLE }
                    } else if inst.name() == "global_load_dword" {
                        // Only a base is followed on, and the words the host's structures keep
                        // as one constant (the order of a triangle's corners, how positions
                        // are kept), which are no pointer.
                        let a = self.machine.address(inst, LANE).filter(|_| mark == POINTER);
                        match a.map(|a| (a, field_at(a, 0, 1))) {
                            Some((a, Ok(Field::Base))) => Word { v: *self.scene.memory.get(&a)?, mark: POINTER },
                            Some((_, Ok(f @ (Field::TriangleWord60 | Field::BlasHeader60)))) => {
                                Word { v: f.constant()?, mark: 0 }
                            }
                            _ => Word { v: 0, mark: TITLE },
                        }
                    } else if self.machine.step(inst, &self.nothing).is_err() {
                        Word { v: 0, mark: TITLE }
                    } else {
                        take(&self.machine, reg)[LANE]
                    };
                    out.push((w, c));
                }
                // The lanes the write leaves out keep what the register held.
                if let Some(g) = guard
                    && let Some(old) = inst.read(reg)
                {
                    let others = self.lanes.not(g);
                    for (w, c) in self.get(old, depth) {
                        let c = self.lanes.at_use(c, old, b);
                        let c = self.lanes.and(c, others);
                        if c != Bool::FALSE {
                            out.push((w, c));
                        }
                    }
                }
                Some(out)
            }
        }
    }

    /// Every combination of what the operands (and the old destination, where the instruction
    /// reads it: [`reads_of`]) may be in one lane that runs the instruction, with the marks of
    /// the operands together and those lanes.
    fn inputs(&mut self, at: At, guard: Option<Bool>, depth: usize) -> Option<Vec<(Vec<(Reg, Word)>, u8, Bool)>> {
        let p = self.code.p;
        let inst = &p.blocks[at.0].insts[at.1];
        let runs = guard.unwrap_or(Bool::TRUE);
        let mut all = vec![(Vec::new(), 0u8, runs)];
        // (with the destination's old value where the instruction reads it: an accumulator, a
        // write of one lane or of part of a register. The machine would else take what an
        // earlier instruction's operands left in the register.)
        for r in reads_of(p, inst) {
            if r == Reg::S(EXEC) || exec_high(p, r) {
                continue;
            }
            let v = inst.read(r)?;
            let words = self.get(v, depth);
            let mut next = Vec::new();
            for (w, c) in words {
                let c = self.lanes.at_use(c, v, at.0);
                for (operands, mark, d) in &all {
                    let c = self.lanes.and(c, *d);
                    if c == Bool::FALSE {
                        continue;
                    }
                    let mut operands: Vec<(Reg, Word)> = operands.clone();
                    operands.push((r, w));
                    next.push((operands, mark | w.mark, c));
                }
            }
            all = next;
            if all.len() > choices() {
                return None;
            }
        }
        Some(all)
    }

    /// The machine with these operands, the one lane in EXEC.
    fn give(&mut self, operands: &[(Reg, Word)]) {
        self.machine.s[usize::from(EXEC)] = word(1 << LANE);
        if self.code.p.wave64 {
            self.machine.s[usize::from(EXEC) + 1] = word(0);
        }
        for &(r, w) in operands {
            put(&mut self.machine, r, [w; LANES]);
        }
    }
}

/// The field of the made-up structures' first instance at this address, for a load of
/// `dwords`.
fn instance_field(a: u64, dwords: u8) -> Option<Field> {
    let at = TOP + u64::from(INSTANCES[0] >> 3) * 64;
    match (a.checked_sub(at)?, dwords) {
        (48, 1) => Some(Field::InstanceId),
        (52, 1) => Some(Field::Contribution),
        (56 | 60, 1) => Some(Field::Base),
        (112, 1) => Some(Field::InstanceIndex),
        // (the rows of its object-to-world matrix, translation last)
        (o @ (0 | 16 | 32), 4) => Some(Field::ObjectToWorld((o / 16) as u8)),
        _ => None,
    }
}

/// The corners of a node's triangle of kind 0 and of kind 1 (its pointer's `& 7`), in the
/// order the triangle was given: which of the node's positions (x, y, z, 12 bytes each from
/// +0) each is, where the node's order word ([`Field::TriangleWord60`]) keeps that order. The
/// console's node format, as its programs read it (a node of two triangles keeps four
/// positions); the made-up structures have no triangle of another kind.
const CORNERS: [[u64; 3]; 2] = [[0, 1, 2], [1, 3, 2]];

/// The dwords a `global_load` writes.
fn dwords_of(name: &str) -> u8 {
    match name {
        "global_load_dwordx2" => 2,
        "global_load_dwordx3" => 3,
        "global_load_dwordx4" => 4,
        _ => 1,
    }
}

/// The field at this address, for a load of `dwords`, with the triangle's pointer of kind
/// `kind`; else the offset from the triangle's node.
fn field_at(a: u64, kind: u32, dwords: u8) -> Result<Field, i64> {
    if let Some(f) = instance_field(a, dwords) {
        return Ok(f);
    }
    if (a, dwords) == (BOTTOM[0] + 60, 1) {
        return Ok(Field::BlasHeader60);
    }
    let at = BOTTOM[0] + u64::from(TRIANGLE >> 3) * 64;
    let o = a.wrapping_sub(at);
    match dwords {
        1 if o == 48 => Ok(Field::Geometry),
        1 if o == 52 + 4 * u64::from(kind) => Ok(Field::Primitive),
        1 if o == 60 => Ok(Field::TriangleWord60),
        3 if o % 12 == 0 => CORNERS
            .get(kind as usize)
            .and_then(|c| c.iter().position(|&c| c == o / 12))
            .map(|k| Field::Vertex(k as u8))
            .ok_or(o as i64),
        _ => Err(o as i64),
    }
}

/// The loads of fields and roots, and the sites as they are handed on.
fn fields(code: &Code, walks: &[Walk], found: Vec<Found>) -> Result<Vec<Site>, String> {
    let p = code.p;
    let st = crate::structure::structure(p).map_err(|e| format!("structurisation: {e}"))?;
    let mut lanes = Lanes::new(p, &st, None, walks.len())?;
    lanes.set_walks(&walks.iter().map(|w| w.w.clone()).collect::<Vec<_>>());
    let lanes = &mut lanes;
    let in_walk = |b: usize| walks.iter().position(|w| w.w[b]);
    let mut committed: Vec<BTreeMap<usize, Field>> = vec![BTreeMap::new(); found.len()];
    let mut candidate: Vec<BTreeMap<usize, Field>> = vec![BTreeMap::new(); found.len()];
    // The loads through the structure's memory: each `global_load` outside the walks' own
    // parts.
    let loads = places(p, |i| i.name().starts_with("global_load"));
    let views = places(p, |i| i.name() == "s_load_dwordx4");
    let mut of: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for (k, f) in found.iter().enumerate() {
        for body in [false, true] {
            let list = if body { &f.candidates.vectors } else { &f.outputs };
            let part = f.part.as_ref();
            if body && part.is_none() {
                continue;
            }
            let mut got: [BTreeMap<usize, Field>; 2] = [BTreeMap::new(), BTreeMap::new()];
            for kind in 0..2u32 {
                let world = World::one(1.0);
                let mut follow = Follow {
                    code,
                    lanes: &mut *lanes,
                    known: HashMap::new(),
                    memo: HashMap::new(),
                    scene: world.scene(),
                    nothing: Scene::default(),
                    machine: Machine::of(p.wave64),
                };
                for &(r, m) in list.iter().filter(|o| o.1.pointer()) {
                    let v = if m == Meaning::Hit { TRIANGLE + kind } else { INSTANCES[0] };
                    for x in own_values(p, &walks[k], part, Reg::V(r)) {
                        follow.known.insert(x, Word { v, mark: POINTER });
                    }
                }
                for &(s, _, v) in f.candidates.scalars.iter().filter(|_| body) {
                    for x in own_values(p, &walks[k], part, Reg::S(s)) {
                        follow.known.insert(x, Word { v, mark: POINTER });
                    }
                }
                // The structure's own address, which the instances' pointers count from.
                for &(b, i) in views.iter().filter(|&&v| same_place(code, v, f.view)) {
                    for (n, w) in p.blocks[b].insts[i].writes.iter().enumerate() {
                        let words = [TOP as u32, (TOP >> 32) as u32];
                        follow.known.insert(w.1, words.get(n).map_or(Word { v: 0, mark: TITLE }, |&v| word(v)));
                    }
                }
                for &(b, i) in &loads {
                    let here = part.is_some_and(|q| q.contains((b, i)));
                    let right = if body { here } else { in_walk(b).is_none() || part_of(&found, (b, i)).is_some_and(|o| o != k) };
                    if !right {
                        continue;
                    }
                    let inst = &p.blocks[b].insts[i];
                    let offset = inst.machine.offset;
                    let guard = follow.lanes.guards[b][i];
                    let mut at = Vec::new();
                    // (a load of none of these is not listed, and the plan then says so)
                    for (operands, mark, c) in follow.inputs((b, i), guard, DEPTH).unwrap_or_default() {
                        if mark != POINTER || !follow.lanes.runs(b, i, c) {
                            continue;
                        }
                        follow.give(&operands);
                        if let Some(a) = follow.machine.address(inst, LANE) {
                            let n = dwords_of(inst.name());
                            at.push(field_at(a, kind, n).map_err(|o| {
                                format!("the load at {offset:#x} ({}) reads {o:+} of a triangle's node", inst.name())
                            })?);
                        }
                    }
                    for f in at {
                        if got[kind as usize].insert(offset, f).is_some_and(|g| g != f) {
                            return Err(format!("the load at {offset:#x} reads more than one field"));
                        }
                    }
                }
            }
            if lanes.b.overflowed() {
                return Err(lanes.too_large());
            }
            let [a, b] = got;
            if a != b {
                return Err("a load's field depends on which of a node's triangles is hit".into());
            }
            if body {
                candidate[k] = a;
            } else {
                for &o in a.keys() {
                    of.entry(o).or_default().insert(k);
                }
                committed[k] = a;
            }
        }
    }
    // Loads after more sites than one: a ring of them ([`Site::pair`]), listed with the first.
    let mut ring: Vec<usize> = (0..found.len()).collect();
    for (&o, sites) in &of {
        let first = *sites.iter().next().ok_or("a load of no walk")?;
        for &k in sites.iter().skip(1) {
            if committed[first].get(&o) != committed[k].get(&o) {
                return Err(format!("the load at {o:#x} reads another field for each of its walks"));
            }
            committed[k].remove(&o);
            let (a, b) = (ring[first].min(ring[k]), ring[first].max(ring[k]));
            ring.iter_mut().filter(|r| **r == b).for_each(|r| *r = a);
        }
    }
    let members = |k: usize| -> Vec<usize> { (0..ring.len()).filter(|&m| ring[m] == ring[k]).collect() };
    let pair: Vec<Option<usize>> = (0..found.len())
        .map(|k| {
            let m = members(k);
            let at = m.iter().position(|&x| x == k)?;
            (m.len() > 1).then(|| m[(at + 1) % m.len()])
        })
        .collect();
    // Loads of one view: from one place of one table.
    let same: Vec<usize> = found.iter().map(|f| found.iter().map(|g| g.view).filter(|&v| same_place(code, v, f.view)).map(|v| inst_offset(p, v)).min())
        .collect::<Option<_>>()
        .ok_or("a structure view that is not itself")?;
    let mut roots: BTreeSet<usize> = BTreeSet::new();
    let mut out = Vec::new();
    for (k, f) in found.into_iter().enumerate() {
        let mine = root_loads(code, walks, f.view);
        let mine: Vec<usize> = mine.into_iter().filter(|&o| roots.insert(o)).collect();
        let body = f.part.map(|q| Body {
            c: inst_offset(p, q.c),
            j: inst_offset(p, q.j),
            decision: q.decision,
            commit: q.commit,
            candidates: f.candidates.vectors.leak(),
            loads: std::mem::take(&mut candidate[k]).into_iter().collect::<Vec<_>>().leak(),
            scalars: f.candidates.scalars.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>().leak(),
            own: places(p, |i| i.name() == "v_readfirstlane_b32" || matches!(i.fields, Fields::Smem { .. }))
                .into_iter()
                .filter(|&at| q.contains(at))
                .map(|at| inst_offset(p, at))
                .collect::<Vec<_>>()
                .leak(),
        });
        out.push(Site {
            roots: mine.leak(),
            outputs: f.outputs.leak(),
            loads: std::mem::take(&mut committed[k]).into_iter().collect::<Vec<_>>().leak(),
            body,
            pair: pair[k],
            same: same[k],
            ..f.site
        });
    }
    Ok(out)
}

/// Whether two scalar loads read the same dwords: the same base and offsets.
fn same_place(code: &Code, a: At, b: At) -> bool {
    let place = |(b, i): At| {
        let inst = &code.p.blocks[b].insts[i];
        let from: Vec<(Reg, Value)> = inst.reads.iter().filter(|r| r.0 != Reg::S(EXEC)).map(|&(r, v)| (r, source(code, v))).collect();
        let offset = match &inst.fields {
            Fields::Smem { offset, .. } => Some(*offset),
            _ => None,
        };
        (from, offset, inst.machine.words.get(1).copied())
    };
    a == b || place(a) == place(b)
}

/// The site whose body holds the instruction.
fn part_of(found: &[Found], at: At) -> Option<usize> {
    found.iter().position(|f| f.part.as_ref().is_some_and(|q| q.contains(at)))
}

/// The values the walk's own part gives `r`.
fn own_values(p: &Program, walk: &Walk, part: Option<&Part>, r: Reg) -> Vec<Value> {
    let mut out = Vec::new();
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| walk.w[*b]) {
        if part.is_none_or(|q| !q.blocks[b] || b == q.c.0) {
            out.extend(block.phis.iter().filter(|ph| ph.reg == r).map(|ph| ph.value));
        }
        for (i, inst) in block.insts.iter().enumerate() {
            if part.is_none_or(|q| !q.contains((b, i))) {
                out.extend(inst.write(r));
            }
        }
    }
    out
}

/// The loads outside the walks of the root pointer of the structure `view` names.
fn root_loads(code: &Code, walks: &[Walk], view: At) -> Vec<usize> {
    let p = code.p;
    let mut values = Values {
        code,
        known: HashMap::new(),
        memo: HashMap::new(),
        scene: World::one(1.0).scene(),
        view,
        exec: MASK,
        machine: Machine::of(p.wave64),
    };
    let mut out = Vec::new();
    for (b, i) in places(p, |i| matches!(i.name(), "global_load_dword" | "s_load_dword")) {
        if walks.iter().any(|w| w.w[b]) || code.index[b] == usize::MAX {
            continue;
        }
        let inst = &p.blocks[b].insts[i];
        let operands: Vec<(Reg, Value)> = reads_of(p, inst).into_iter().filter_map(|r| inst.read(r).map(|v| (r, v))).collect();
        let mut m = Machine::of(p.wave64);
        m.s[usize::from(EXEC)] = word(MASK);
        for (r, v) in operands {
            if r != Reg::S(EXEC) && !exec_high(p, r) {
                let w = values.get(v, DEPTH);
                put(&mut m, r, w);
            }
        }
        let at = match &inst.fields {
            Fields::Flat { .. } => m.address(inst, LANE),
            Fields::Smem { base, offset, soffset, .. } => {
                let (lo, hi, o) = (m.read(base, 0, 0), m.read(base, 0, 1), m.read(soffset, 0, 0));
                ((lo.mark | hi.mark | o.mark) & TITLE == 0).then(|| {
                    (u64::from(lo.v) | u64::from(hi.v) << 32)
                        .wrapping_add(u64::from(o.v))
                        .wrapping_add_signed(i64::from(*offset))
                })
            }
            _ => None,
        };
        if at == Some(TOP + 48) {
            out.push(inst.machine.offset);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The made-up structures' words a program reads after a hit, each where the console keeps
    /// it: a corner of the triangle as given, for either triangle the pointer may name; the
    /// order word and the positions' header; the instance's matrix rows. Of another width or
    /// place, none.
    #[test]
    fn fields_are_found_at_their_places() {
        let node = BOTTOM[0] + u64::from(TRIANGLE >> 3) * 64;
        let instance = TOP + u64::from(INSTANCES[0] >> 3) * 64;
        // The node's positions, and its two triangles as given: corner k of either triangle
        // is the position its load reads, whichever triangle the pointer names.
        let positions: [[f32; 3]; 4] = [[0.5, 0.0, 0.0], [1.5, 0.0, 0.0], [0.5, 2.0, 0.0], [1.5, 2.0, 0.25]];
        let given = [[positions[0], positions[1], positions[2]], [positions[1], positions[3], positions[2]]];
        for kind in 0..2u32 {
            let mut seen = Vec::new();
            for at in 0..4u64 {
                match field_at(node + 12 * at, kind, 3) {
                    Ok(Field::Vertex(k)) => {
                        assert_eq!(positions[at as usize], given[kind as usize][usize::from(k)], "kind {kind}, +{}", 12 * at);
                        seen.push(k);
                    }
                    Err(o) => assert_eq!(o, 12 * at as i64),
                    Ok(f) => panic!("{f:?} at +{}", 12 * at),
                }
            }
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2], "kind {kind}: each corner once");
            assert_eq!(field_at(node + 4, kind, 3), Err(4));
            assert_eq!(field_at(node, kind, 1), Err(0));
            assert_eq!(field_at(node + 60, kind, 1), Ok(Field::TriangleWord60));
            assert_eq!(field_at(node + 48, kind, 1), Ok(Field::Geometry));
            assert_eq!(field_at(node + 52 + 4 * u64::from(kind), kind, 1), Ok(Field::Primitive));
        }
        assert_eq!(field_at(BOTTOM[0] + 60, 0, 1), Ok(Field::BlasHeader60));
        assert!(field_at(BOTTOM[0] + 60, 0, 2).is_err());
        for row in 0..3u8 {
            assert_eq!(field_at(instance + 16 * u64::from(row), 1, 4), Ok(Field::ObjectToWorld(row)));
            assert_eq!(instance_field(instance + 16 * u64::from(row), 1), None);
        }
        assert_eq!(instance_field(instance + 48, 4), None);
        assert_eq!(field_at(instance + 60, 0, 1), Ok(Field::Base));
        assert_eq!(field_at(instance + 112, 0, 1), Ok(Field::InstanceIndex));
    }

    /// The words the host's structures keep as one constant: what their loads are followed on
    /// with, the same for each triangle.
    #[test]
    fn the_constant_words_are_the_hosts() {
        assert_eq!(Field::TriangleWord60.constant(), Some(0x0404_0404));
        assert_eq!(Field::BlasHeader60.constant(), Some(0x00FF_FFFF));
        assert_eq!(Field::Base.constant(), Some(0));
        for f in [Field::Vertex(0), Field::ObjectToWorld(2), Field::Primitive, Field::InstanceId] {
            assert_eq!(f.constant(), None, "{f:?}");
        }
        // (a byte for each of four triangles, each the order as given)
        assert!(Field::TriangleWord60.constant().unwrap().to_le_bytes().iter().all(|&b| b == 4));
    }
}
