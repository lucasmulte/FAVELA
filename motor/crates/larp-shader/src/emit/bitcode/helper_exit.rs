//! FAVELA (16/12, `LARP_PS_HELPER_EXIT`): helper lanes leave a pixel program at its entry
//! when nothing in it reads another lane's value through a quad, so the first-lane reads the
//! lowering guards against helper lanes (`helper_reads_own` in `lower.rs`) are uniform again.
//!
//! The guard: on the console, whole-quad mode keeps helper lanes in EXEC, so a waterfall loop
//! (read the first lane, run the lanes that match, take them out) serves them too. On the host,
//! wave operations leave helper lanes out, so once only helper lanes are left in such a loop
//! the first-lane read reads no lane, and they would loop to `LOOP_LIMIT`. The lowering gives a
//! helper lane its own value instead: `select(isHelperLane(), own, WaveReadLaneFirst(own))`.
//! The select is a value of each lane for the driver's compiler: the light index of a clustered
//! lighting loop, every address made from it, every branch on it and every value computed from
//! what it reads stop being one value for the whole wave (vector registers instead of uniform
//! ones; the deferred lighting family of `muse/relatorios/fa-telacheia-fase1-2026-12-16.md`
//! spills to local memory there).
//!
//! What a helper lane computes reaches the other lanes only through a quad: implicit-LOD
//! sampling, derivatives, `calculateLOD`, quad reads and votes. Wave operations leave helper
//! lanes out (DXIL), and the card drops a helper lane's stores and outputs. A program with none
//! of those (and no `discard`, which can make a lane a helper in the middle of the program, and
//! no `WaveReadLaneAt`, whose value from a helper lane is not defined) gives the same values in
//! its live lanes whatever its helper lanes do. So a helper lane may leave at the entry: the
//! entry block becomes `br isHelperLane(), ret, <the old entry>`, and every other
//! `isHelperLane()` below it, which no helper lane reaches, is `false`. The selects then fold to
//! the first-lane read ([`super::opt::FOLD`]). No helper lane is left to loop.

use super::{Module, Op, Term, V};

/// The `dx.op` calls through which a helper lane's values reach a live lane, or that make a
/// lane a helper lane in the middle of the program, or read a lane that may be a helper lane.
/// By name, without the `dx.op.` prefix and the overload suffix.
const QUAD_READS: &[&str] = &[
    "sample",          // 60: implicit LOD
    "sampleBias",      // 61
    "sampleCmp",       // 64: implicit LOD
    "sampleCmpBias",   // 255 (SM 6.8)
    "calculateLOD",    // 81
    "discard",         // 82
    "derivCoarseX",    // 83
    "derivCoarseY",    // 84
    "derivFineX",      // 85
    "derivFineY",      // 86
    "waveReadLaneAt",  // 117: a helper lane's value is not defined
    "quadReadLaneAt",  // 122
    "quadOp",          // 123
    "quadVote",        // 222
];

/// What [`Module::helper_exit`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelperExit {
    /// The entry now sends helper lanes out; this many other `isHelperLane()` reads became
    /// `false`.
    Done(usize),
    /// Nothing reads `isHelperLane()`: the module is as it was.
    NoHelperRead,
    /// The program has an operation that reads helper lanes through a quad (or `discard`,
    /// `WaveReadLaneAt`): the module is as it was.
    QuadRead(&'static str),
}

fn base_name(name: &str) -> &str {
    let n = name.strip_prefix("dx.op.").unwrap_or(name);
    n.split('.').next().unwrap_or(n)
}

impl Module {
    /// [`HelperExit`]: see the module documentation. For a pixel program only (the caller's
    /// test); the module is left as it was unless the answer is [`HelperExit::Done`].
    pub(crate) fn helper_exit(&mut self) -> HelperExit {
        if self.blocks.is_empty() {
            return HelperExit::NoHelperRead;
        }
        let mut helper_fn = None;
        let mut helper_args = None;
        let mut reads = Vec::new();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                let Op::Call(f, args) = &self.insts[i as usize].op else {
                    continue;
                };
                let name = base_name(&self.funcs[*f as usize].name);
                if let Some(&q) = QUAD_READS.iter().find(|&&q| q == name) {
                    return HelperExit::QuadRead(q);
                }
                if name == "isHelperLane" {
                    helper_fn = Some(*f);
                    helper_args.get_or_insert_with(|| args.clone());
                    reads.push(i);
                }
            }
        }
        let (Some(f), Some(args)) = (helper_fn, helper_args) else {
            return HelperExit::NoHelperRead;
        };
        // The old entry's code goes to a block of its own; the entry asks once and sends
        // helper lanes to a block that returns.
        let body = self.new_block();
        let out = self.new_block();
        self.blocks[body].body = std::mem::take(&mut self.blocks[0].body);
        self.blocks[body].term = self.blocks[0].term.take();
        debug_assert!(self.blocks[0].phis.is_empty(), "the entry has no phis");
        for b in 0..self.blocks.len() {
            for n in 0..self.blocks[b].phis.len() {
                let p = self.blocks[b].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    for (_, from) in incoming {
                        if *from == 0 {
                            *from = body;
                        }
                    }
                }
            }
        }
        let helper = self.call(0, V::Func(f), args);
        self.blocks[0].term = Some(Term::CondBr(helper, out, body));
        self.blocks[out].term = Some(Term::Ret);
        // Below the entry no helper lane runs: every other read is `false`.
        let no = self.bool(false);
        let is_read = |v: V| matches!(v, V::Inst(i) if reads.contains(&i));
        for i in 0..self.insts.len() {
            if reads.contains(&(i as u32)) {
                continue;
            }
            super::opt::map_operands(&mut self.insts[i].op, |v| if is_read(v) { no } else { v });
        }
        for blk in &mut self.blocks {
            if let Some(Term::CondBr(c, t, e)) = blk.term
                && is_read(c)
            {
                blk.term = Some(Term::CondBr(no, t, e));
            }
        }
        // The reads themselves are dead now (`isHelperLane` reads no memory: `ReadOnly`, no
        // effect), and leave with `DEAD`; take them out of their blocks here too, so the
        // module holds one read with or without the clean-up.
        let dead: Vec<u32> = reads.clone();
        for blk in &mut self.blocks {
            blk.body.retain(|i| !dead.contains(i));
        }
        HelperExit::Done(reads.len())
    }
}

#[cfg(test)]
mod tests {
    use super::super::opt::DEFAULT;
    use super::super::{Attr, Module, Op, Term, Ty, V, pred};
    use super::HelperExit;

    struct Kit {
        m: Module,
        i32t: Ty,
        i1t: Ty,
        helper: V,
        first: V,
        input: V,
        out: V,
    }

    /// A declaration and its pointer type, which `write` needs.
    fn func(m: &mut Module, name: &str, fty: Ty, attr: Option<Attr>) -> V {
        m.ptr(fty);
        m.function(name, fty, attr, false)
    }

    fn kit() -> Kit {
        let mut m = Module::default();
        let i32t = m.int(32);
        let i1t = m.int(1);
        let void = m.void();
        let hty = m.func_ty(i1t, vec![i32t]);
        let helper = func(&mut m, "dx.op.isHelperLane.i1", hty, Some(Attr::ReadOnly));
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        let first = func(&mut m, "dx.op.waveReadLaneFirst.i32", fty, Some(Attr::NoUnwind));
        let ity = m.func_ty(i32t, vec![i32t, i32t]);
        let input = func(&mut m, "dx.op.loadInput.i32", ity, Some(Attr::ReadNone));
        let oty = m.func_ty(void, vec![i32t, i32t]);
        let out = func(&mut m, "dx.op.storeOutput.i32", oty, None);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        Kit { m, i32t, i1t, helper, first, input, out }
    }

    /// entry: x = input; loop: own = phi; h = isHelperLane; f = first(own); v = select(h, own, f);
    /// out(v); next = v + 1; br (next == 8) exit, loop.
    fn looped(k: &mut Kit) -> (usize, V) {
        let m = &mut k.m;
        let entry = m.new_block();
        let lp = m.new_block();
        let exit = m.new_block();
        let k4 = m.i32(4);
        let x = m.call(entry, k.input, vec![k4, k4]);
        m.blocks[entry].term = Some(Term::Br(lp));
        let own = m.phi(lp, k.i32t);
        let k221 = m.i32(221);
        let h = m.call(lp, k.helper, vec![k221]);
        let k118 = m.i32(118);
        let f = m.call(lp, k.first, vec![k118, own]);
        let v = m.select(lp, h, own, f);
        let k5 = m.i32(5);
        m.call(lp, k.out, vec![k5, v]);
        let one = m.i32(1);
        let next = m.bin(lp, super::super::Bin::Add, v, one);
        let k8 = m.i32(8);
        let done = m.cmp(lp, pred::EQ, next, k8);
        m.set_phi(own, vec![(x, entry), (next, lp)]);
        m.blocks[lp].term = Some(Term::CondBr(done, exit, lp));
        m.blocks[exit].term = Some(Term::Ret);
        (lp, v)
    }

    fn calls(m: &Module, name: &str) -> usize {
        m.blocks
            .iter()
            .flat_map(|b| b.body.iter())
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name.starts_with(name)))
            .count()
    }

    #[test]
    fn helper_lanes_leave_at_the_entry_and_the_select_is_the_first_lane_read() {
        let mut k = kit();
        let (lp, _) = looped(&mut k);
        assert_eq!(k.m.helper_exit(), HelperExit::Done(1));
        // the entry asks and sends helper lanes to a block that returns
        let Some(Term::CondBr(c, out, body)) = k.m.blocks[0].term else {
            panic!("the entry ends in a branch on isHelperLane");
        };
        assert!(matches!(c, V::Inst(i) if k.m.blocks[0].body.contains(&i)));
        assert!(matches!(k.m.blocks[out].term, Some(Term::Ret)) && k.m.blocks[out].body.is_empty());
        assert!(matches!(k.m.blocks[body].term, Some(Term::Br(t)) if t == lp), "the old entry's code and branch moved");
        // the loop's phi comes from the moved block, not from the entry
        let p = k.m.blocks[lp].phis[0];
        let Op::Phi(inc) = &k.m.insts[p as usize].op else { panic!() };
        assert!(inc.iter().any(|&(_, b)| b == body) && inc.iter().all(|&(_, b)| b != 0));
        assert_eq!(calls(&k.m, "dx.op.isHelperLane"), 1, "one read left: the entry's");
        k.m.optimise(DEFAULT);
        assert_eq!(calls(&k.m, "dx.op.isHelperLane"), 1);
        // no select is left in the loop: the stored value is the first-lane read
        let selects = k.m.blocks[lp].body.iter().filter(|&&i| matches!(k.m.insts[i as usize].op, Op::Select(..))).count();
        assert_eq!(selects, 0, "select(false, own, first) folded to first");
        let stored = k.m.blocks[lp].body.iter().find_map(|&i| match &k.m.insts[i as usize].op {
            Op::Call(f, a) if k.m.funcs[*f as usize].name.starts_with("dx.op.storeOutput") => Some(a[1]),
            _ => None,
        });
        let Some(V::Inst(s)) = stored else { panic!("the output is stored") };
        assert!(matches!(&k.m.insts[s as usize].op, Op::Call(f, _) if k.m.funcs[*f as usize].name.starts_with("dx.op.waveReadLaneFirst")));
    }

    #[test]
    fn a_read_through_a_quad_keeps_the_module_as_it_was() {
        for (name, bad) in [
            ("dx.op.sample.f32", "sample"),
            ("dx.op.sampleBias.f32", "sampleBias"),
            ("dx.op.sampleCmp.f32", "sampleCmp"),
            ("dx.op.calculateLOD.f32", "calculateLOD"),
            ("dx.op.discard", "discard"),
            ("dx.op.derivCoarseX.f32", "derivCoarseX"),
            ("dx.op.derivFineY.f32", "derivFineY"),
            ("dx.op.waveReadLaneAt.i32", "waveReadLaneAt"),
            ("dx.op.quadReadLaneAt.i32", "quadReadLaneAt"),
            ("dx.op.quadOp.i32", "quadOp"),
            ("dx.op.quadVote.i1", "quadVote"),
        ] {
            let mut k = kit();
            let (lp, _) = looped(&mut k);
            let fty = k.m.func_ty(k.i32t, vec![k.i32t]);
            let q = func(&mut k.m, name, fty, None);
            let z = k.m.i32(0);
            k.m.call(lp, q, vec![z]);
            let before = k.m.write();
            assert_eq!(k.m.helper_exit(), HelperExit::QuadRead(bad), "{name}");
            assert_eq!(k.m.write(), before, "{name}: the module as it was");
        }
    }

    #[test]
    fn explicit_lod_sampling_and_wave_ops_do_not_stop_it() {
        for name in ["dx.op.sampleLevel.f32", "dx.op.sampleGrad.f32", "dx.op.sampleCmpLevelZero.f32", "dx.op.textureGather.f32", "dx.op.waveActiveBit.i32", "dx.op.waveActiveOp.i32"] {
            let mut k = kit();
            let (lp, _) = looped(&mut k);
            let fty = k.m.func_ty(k.i32t, vec![k.i32t]);
            let q = func(&mut k.m, name, fty, None);
            let z = k.m.i32(0);
            k.m.call(lp, q, vec![z]);
            assert_eq!(k.m.helper_exit(), HelperExit::Done(1), "{name}");
        }
    }

    #[test]
    fn a_program_without_helper_reads_is_left_alone() {
        let mut k = kit();
        let b = k.m.new_block();
        let k4 = k.m.i32(4);
        let x = k.m.call(b, k.input, vec![k4, k4]);
        let k5 = k.m.i32(5);
        k.m.call(b, k.out, vec![k5, x]);
        k.m.blocks[b].term = Some(Term::Ret);
        let before = k.m.write();
        assert_eq!(k.m.helper_exit(), HelperExit::NoHelperRead);
        assert_eq!(k.m.write(), before);
        let _ = k.i1t;
    }

    #[test]
    fn a_branch_on_the_helper_read_takes_the_live_side() {
        let mut k = kit();
        let entry = k.m.new_block();
        let a = k.m.new_block();
        let b = k.m.new_block();
        let k221 = k.m.i32(221);
        let h = k.m.call(entry, k.helper, vec![k221]);
        k.m.blocks[entry].term = Some(Term::CondBr(h, a, b));
        k.m.blocks[a].term = Some(Term::Ret);
        let k5 = k.m.i32(5);
        let k7 = k.m.i32(7);
        k.m.call(b, k.out, vec![k5, k7]);
        k.m.blocks[b].term = Some(Term::Ret);
        assert_eq!(k.m.helper_exit(), HelperExit::Done(1));
        let no = k.m.bool(false);
        let moved = k.m.blocks.len() - 2;
        assert!(matches!(k.m.blocks[moved].term, Some(Term::CondBr(c, t, e)) if c == no && t == a && e == b), "the moved entry branches on false");
        k.m.optimise(DEFAULT);
        assert_eq!(calls(&k.m, "dx.op.isHelperLane"), 1);
    }
}
