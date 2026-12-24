//! Tests of [`super::LICM`], [`super::BARRIERS`] and the default passes: unit tests and a
//! random-program fuzzer run against an interpreter, every optimised module checked for SSA
//! dominance. Not among `crate::sources()`: editing a test keeps the kept translations.
//!
//! Ported from Darner (GPL-3.0-or-later; mirror commit 6b36cf8534a5, 2026-12-08),
//! crates/darner-shader/src/emit/bitcode/opt.rs: the test kit (:3962-3995), the LICM tests
//! (:5320-5442, :6207-6246, :6248-6535), the adjacent-barrier test (:5584-5646) and the
//! random-program fuzzer (`run`, `Gen`, `random_program`, the test; :4489-4997). Darner is a
//! modified version of earlier GPL-3.0-or-later work; its authors are named in its CREDITS.md.
//! Adapted for this tree: DXIL-shaped calls (`binary.i32(op, a, b)`, `cbufferLoadLegacy(59,
//! handle, row)` through user-data, heap and root-CBV handles), a conditional loop entry,
//! divisions by a constant and (guarded) by a register, constant tables, barriers and
//! discards in the generator; a static SSA dominance check after every `optimise`; our
//! `LARP_LICM_CBUF` levels. Licensed under GPL-3.0-or-later (see LICENSE).

use super::*;

/// `main` with one block and a function of each kind of effect.
struct Kit {
    m: Module,
    b: usize,
    /// `dx.op.binary.i32(op, a, b)`: without effect.
    pure: V,
    /// `dx.op.bufferLoad.i32(a, b)`: reads memory.
    reads: V,
    /// `dx.op.bufferStore.i32(a, b)`: writes memory.
    writes: V,
}

/// A `dx.op` declaration (and its pointer type, which `write` needs).
fn func(m: &mut Module, name: &str, ret: Ty, params: Vec<Ty>, attr: Option<Attr>) -> V {
    let fty = m.func_ty(ret, params);
    m.ptr(fty);
    m.function(name, fty, attr, false)
}

fn kit() -> Kit {
    let mut m = Module::default();
    let i32t = m.int(32);
    let void = m.void();
    let pure = func(&mut m, "dx.op.binary.i32", i32t, vec![i32t, i32t, i32t], Some(Attr::ReadNone));
    let reads = func(&mut m, "dx.op.bufferLoad.i32", i32t, vec![i32t, i32t], Some(Attr::ReadOnly));
    let writes = func(&mut m, "dx.op.bufferStore.i32", i32t, vec![i32t, i32t], Some(Attr::NoUnwind));
    let main_ty = m.func_ty(void, vec![]);
    m.ptr(main_ty);
    m.function("main", main_ty, None, true);
    let b = m.new_block();
    Kit {
        m,
        b,
        pure,
        reads,
        writes,
    }
}

/// The resource functions of a kit's module, and a handle of each kind made in `b`.
struct Handles {
    cb: V,
    heap: V,
    binding: V,
    annotate: V,
    /// The user-data constant buffer (bounded).
    user: V,
    /// A constant buffer view of the heap (bounded).
    heap_cbv: V,
    /// A root CBV (unbounded).
    root: V,
    /// The properties `annotateHandle` gives them.
    props: V,
}

fn handles(m: &mut Module, b: usize) -> Handles {
    let (i32t, i1t, i8t) = (m.int(32), m.int(1), m.int(8));
    let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
    let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
    let cb = func(m, "dx.op.cbufferLoadLegacy.i32", i32t, vec![i32t, i32t, i32t], Some(Attr::ReadOnly));
    let heap = func(m, "dx.op.createHandleFromHeap", i32t, vec![i32t, i32t, i1t, i1t], Some(Attr::ReadNone));
    let binding = func(m, "dx.op.createHandleFromBinding", i32t, vec![i32t, bind_ty, i32t, i1t], Some(Attr::ReadNone));
    let annotate = func(m, "dx.op.annotateHandle", i32t, vec![i32t, i32t, props_ty], Some(Attr::ReadNone));
    let (k0, k1, k5, k13, k216, k217, k218) =
        (m.i32(0), m.i32(1), m.i32(5), m.i32(13), m.i32(216), m.i32(217), m.i32(218));
    let (space_user, space_root, cbv) = (m.i32(USER_DATA_SPACE), m.i32(ROOT_CBV_SPACE), m.i8(2));
    let no = m.bool(false);
    let props = m.aggregate(props_ty, &[k13, k0]);
    let user_bind = m.aggregate(bind_ty, &[k0, k0, space_user, cbv]);
    let root_bind = m.aggregate(bind_ty, &[k1, k1, space_root, cbv]);
    let made = m.call(b, binding, vec![k217, user_bind, k0, no]);
    let user = m.call(b, annotate, vec![k216, made, props]);
    let made = m.call(b, binding, vec![k217, root_bind, k1, no]);
    let root = m.call(b, annotate, vec![k216, made, props]);
    let made = m.call(b, heap, vec![k218, k5, no, no]);
    let heap_cbv = m.call(b, annotate, vec![k216, made, props]);
    Handles {
        cb,
        heap,
        binding,
        annotate,
        user,
        heap_cbv,
        root,
        props,
    }
}

fn inst_id(v: V) -> u32 {
    match v {
        V::Inst(i) => i,
        _ => panic!("expected V::Inst, got {v:?}"),
    }
}

fn holds(m: &Module, b: usize, v: V) -> bool {
    m.blocks[b].body.contains(&inst_id(v))
}

/// The null slot of the host heap the kit's translations clamp view indices to
/// ([`heap_limit`]): the kit's heap view (slot 5) lies under it.
const KIT_VIEW_LIMIT: u32 = 1000;

/// Runs `f` with [`licm_cbuf`] at `level` and [`heap_limit`] at `limit` on this thread.
fn with_cbuf_limit<R>(level: u32, limit: u32, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<u32>, Option<u32>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_LICM_CBUF.with(|c| c.set(self.0));
            TEST_VIEW_LIMIT.with(|c| c.set(self.1));
        }
    }
    let prev = TEST_LICM_CBUF.with(|c| c.replace(Some(level)));
    let prev_limit = TEST_VIEW_LIMIT.with(|c| c.replace(Some(limit)));
    let _guard = Reset(prev, prev_limit);
    f()
}

/// Runs `f` with [`licm_cbuf`] at `level` on this thread, heap views clamped to
/// [`KIT_VIEW_LIMIT`] (unless a limit is set already).
fn with_cbuf<R>(level: u32, f: impl FnOnce() -> R) -> R {
    let limit = TEST_VIEW_LIMIT.with(std::cell::Cell::get).unwrap_or(KIT_VIEW_LIMIT);
    with_cbuf_limit(level, limit, f)
}

/// `m` after `passes`, checked for SSA dominance and written. At `LARP_LICM_CBUF` 1 (what
/// it is when unset) unless the test set a level: never the level of the environment.
fn optimised(m: &mut Module, passes: u32) {
    if TEST_LICM_CBUF.with(std::cell::Cell::get).is_none() {
        return with_cbuf(1, || optimised(m, passes));
    }
    m.optimise(passes);
    if let Err(e) = verify(m) {
        panic!("passes {passes}: {e}");
    }
    m.write();
}

// ---- SSA dominance ----

/// Every value is defined once, in a reached block, before each use: an
/// instruction's operands in a block that dominates its own (earlier in it in
/// the same block), a join's values in a block that dominates the edge they
/// come along; every join has a value for each edge into its block and names
/// only those edges; every reached block ends.
pub(super) fn verify(m: &Module) -> Result<(), String> {
    if m.blocks.is_empty() {
        return Ok(());
    }
    let tree = m.dominator_tree();
    let mut at: Vec<Option<(usize, usize)>> = vec![None; m.insts.len()];
    for &b in &tree.order {
        let blk = &m.blocks[b];
        for (n, &i) in blk.phis.iter().chain(&blk.body).enumerate() {
            if at[i as usize].replace((b, n)).is_some() {
                return Err(format!("%{i} placed twice"));
            }
        }
    }
    let def = |v: V| -> Result<Option<(usize, usize)>, String> {
        match v {
            V::Inst(d) => at[d as usize]
                .map(Some)
                .ok_or_else(|| format!("%{d} used but in no reached block")),
            _ => Ok(None),
        }
    };
    let reached = |b: usize| b == 0 || tree.idom.get(b).is_some_and(|&d| d != usize::MAX);
    for &b in &tree.order {
        let blk = &m.blocks[b];
        let mut preds = tree.preds[b].clone();
        preds.sort_unstable();
        preds.dedup();
        for &p in &blk.phis {
            let Op::Phi(incoming) = &m.insts[p as usize].op else {
                return Err(format!("%{p} among the joins of block {b} is no join"));
            };
            for &q in &preds {
                if !incoming.iter().any(|x| x.1 == q) {
                    return Err(format!("join %{p} of block {b} has no value for the edge from {q}"));
                }
            }
            for &(v, from) in incoming {
                if !preds.contains(&from) {
                    if reached(from) {
                        return Err(format!("join %{p} of block {b} names block {from}, no predecessor"));
                    }
                    continue;
                }
                if let Some((db, _)) = def(v)?
                    && !dominates(&tree.idom, db, from)
                {
                    return Err(format!("join %{p} of block {b} takes {v:?} of block {db} along the edge from {from}"));
                }
            }
        }
        for (n, &i) in blk.body.iter().enumerate() {
            let n = n + blk.phis.len();
            if matches!(m.insts[i as usize].op, Op::Phi(_)) {
                return Err(format!("join %{i} in the body of block {b}"));
            }
            let mut bad = Ok(());
            for_each_operand(&m.insts[i as usize].op, |v| {
                if bad.is_err() {
                    return;
                }
                bad = match def(v) {
                    Err(e) => Err(e),
                    Ok(Some((db, dn))) if (db == b && dn >= n) || (db != b && !dominates(&tree.idom, db, b)) => {
                        Err(format!("%{i} of block {b} uses {v:?} of block {db} before it is defined"))
                    }
                    Ok(_) => Ok(()),
                };
            });
            bad?;
        }
        match blk.term {
            None => return Err(format!("block {b} does not end")),
            Some(Term::CondBr(c, ..)) => {
                if let Some((db, _)) = def(c)?
                    && !dominates(&tree.idom, db, b)
                {
                    return Err(format!("the branch of block {b} tests {c:?} of block {db}"));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[test]
fn the_verifier_finds_a_use_before_its_definition() {
    let mut k = kit();
    let (k0, k1) = (k.m.i32(0), k.m.i32(1));
    let (then, join) = (k.m.new_block(), k.m.new_block());
    let c = k.m.call(k.b, k.reads, vec![k0, k1]);
    let c = k.m.cmp(k.b, pred::EQ, c, k0);
    k.m.terminate(k.b, Term::CondBr(c, then, join));
    let x = k.m.call(then, k.reads, vec![k1, k1]);
    k.m.terminate(then, Term::Br(join));
    k.m.call(join, k.writes, vec![k0, x]);
    k.m.terminate(join, Term::Ret);
    assert!(verify(&k.m).is_err(), "a value of one side read after the join");
}

// ---- the pass mask ----

#[test]
fn the_default_mask_is_every_pass_there_was_before_licm_and_barriers() {
    assert_eq!(DEFAULT, 127);
    assert_eq!(ALL, 17407);
    assert_eq!(ALL, DEFAULT | LICM | BARRIERS | SIBLINGS | CLASS);
    assert_eq!(MODULE | FIRST, 1023);
    assert_eq!(DEFAULT & CLASS, 0);
    // (`optimise` does not run it)
    assert_eq!(MODULE & CLASS, 0);
    assert_eq!(MODULE & DEFAULT, DEAD | FOLD | REUSE | FACTS | LOADS | FIXED);
    assert_eq!(DEFAULT & (LICM | BARRIERS | SIBLINGS), 0);
    assert_eq!(ALL & (EARLY | EARLY_UNIFORM | EARLY_LANES), 0);
    use crate::emit::{parse_shader_opt, shader_opt_left_out};
    assert_eq!(parse_shader_opt(None), DEFAULT);
    assert_eq!(parse_shader_opt(Some("nonsense")), DEFAULT);
    assert_eq!(parse_shader_opt(Some("0")), 0);
    assert_eq!(parse_shader_opt(Some(" 383 ")), DEFAULT | BARRIERS);
    assert_eq!(parse_shader_opt(Some("511")), DEFAULT | LICM | BARRIERS);
    assert_eq!(parse_shader_opt(Some("0x1ff")), DEFAULT | LICM | BARRIERS);
    assert_eq!(parse_shader_opt(Some("639")), DEFAULT | SIBLINGS);
    assert_eq!(parse_shader_opt(Some("0x3ff")), DEFAULT | LICM | BARRIERS | SIBLINGS);
    // (1024 to 4096 cannot be asked for here: `LARP_EARLY_READS` has them, by program)
    assert_eq!(parse_shader_opt(Some("8191")), MODULE | FIRST);
    assert_eq!(parse_shader_opt(Some("17023")), DEFAULT | SIBLINGS | CLASS);
    assert_eq!(parse_shader_opt(Some("0x1ffff")), ALL);
    assert_eq!(parse_shader_opt(Some("0xffffffff")), ALL);
    // (what is none of its passes is left out, and the log says which)
    assert_eq!([None, Some("nonsense"), Some("0"), Some("1023"), Some("17023")].map(shader_opt_left_out), [0; 5]);
    assert_eq!(parse_shader_opt(Some("90751")), DEFAULT | SIBLINGS | CLASS);
    assert_eq!([Some("90751"), Some("0x1c00")].map(shader_opt_left_out), [8192 | 65536, 1024 | 2048 | 4096]);
    assert_eq!(crate::emit::with_shader_opt(255, crate::emit::shader_opt), DEFAULT | LICM);
}

// ---- SIBLINGS ----

/// `then` and `else` each read the host's slot table at `base * 4 + 16`, each computing the
/// place itself; `else` also discards. Returns the module's pieces: (kit, then, else, join).
fn sibling_table_reads(discard: bool) -> (Kit, usize, usize, usize) {
    let mut k = kit();
    let (i32t, i1t, i8t, void) = (k.m.int(32), k.m.int(1), k.m.int(8), k.m.void());
    let bind_ty = k.m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
    let props_ty = k.m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
    let binding = func(&mut k.m, "dx.op.createHandleFromBinding", i32t, vec![i32t, bind_ty, i32t, i1t], Some(Attr::ReadNone));
    let annotate = func(&mut k.m, "dx.op.annotateHandle", i32t, vec![i32t, i32t, props_ty], Some(Attr::ReadNone));
    let load = func(&mut k.m, "dx.op.rawBufferLoad.i32", i32t, vec![i32t; 6], Some(Attr::ReadOnly));
    let kill = func(&mut k.m, "dx.op.discard", void, vec![i32t, i1t], Some(Attr::NoUnwind));
    let (k0, k1, k2, k4, k16) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(4), k.m.i32(16));
    let (k82, k139, k216, k217) = (k.m.i32(82), k.m.i32(139), k.m.i32(216), k.m.i32(217));
    let (slot, space, srv) = (k.m.i32(u32::from(SLOT_TABLES)), k.m.i32(ROOT_CBV_SPACE), k.m.i8(0));
    let no = k.m.bool(false);
    let bind = k.m.aggregate(bind_ty, &[slot, slot, space, srv]);
    let props = k.m.aggregate(props_ty, &[k0, k0]);
    let made = k.m.call(k.b, binding, vec![k217, bind, k0, no]);
    let table = k.m.call(k.b, annotate, vec![k216, made, props]);
    let base = k.m.call(k.b, k.reads, vec![k0, k0]);
    let flag = k.m.call(k.b, k.reads, vec![k1, k0]);
    let (then, other, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
    let c = k.m.cmp(k.b, pred::NE, flag, k0);
    k.m.terminate(k.b, Term::CondBr(c, then, other));
    for (b, at) in [(then, k1), (other, k2)] {
        let scaled = k.m.bin(b, Bin::Shl, base, k2);
        let place = k.m.bin(b, Bin::Add, scaled, k16);
        let word = k.m.call(b, load, vec![k139, table, place, k0, k1, k4]);
        k.m.call(b, k.writes, vec![at, word]);
        if discard && b == other {
            let gone = k.m.cmp(b, pred::EQ, word, k0);
            k.m.call(b, kill, vec![k82, gone]);
        }
        k.m.terminate(b, Term::Br(join));
    }
    k.m.terminate(join, Term::Ret);
    (k, then, other, join)
}

/// The blocks that read the host's tables, one entry per read.
fn table_read_blocks(m: &Module) -> Vec<usize> {
    let mut at = Vec::new();
    for (b, blk) in m.blocks.iter().enumerate() {
        for &i in &blk.body {
            if m.host_table_read(i) {
                at.push(b);
            }
        }
    }
    at
}

#[test]
fn siblings_make_one_table_read_of_places_the_branches_each_compute() {
    for discard in [false, true] {
        // Without the bit: one read in each branch (two places of their own; with a discard
        // the pass does not run at all).
        let (mut k, then, other, _) = sibling_table_reads(discard);
        optimised(&mut k.m, DEFAULT);
        assert_eq!(table_read_blocks(&k.m), vec![then, other], "discard {discard}: as before without the bit");
        // With it: the arithmetic of the place, then the read, up in the entry block; one read.
        let (mut k, _, _, _) = sibling_table_reads(discard);
        let entry = k.b;
        optimised(&mut k.m, DEFAULT | SIBLINGS);
        assert_eq!(table_read_blocks(&k.m), vec![entry], "discard {discard}: one read, above both branches");
    }
}

#[test]
fn siblings_leave_division_lane_and_unrelated_arithmetic_in_place() {
    // Only the arithmetic of a table read's place counts: a sum the branches both make but no
    // table read is placed by stays where it is, and so does a division.
    let mut k = kit();
    let (k0, k1, k3) = (k.m.i32(0), k.m.i32(1), k.m.i32(3));
    let x = k.m.call(k.b, k.reads, vec![k0, k0]);
    let flag = k.m.call(k.b, k.reads, vec![k1, k0]);
    let (then, other, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
    let c = k.m.cmp(k.b, pred::NE, flag, k0);
    k.m.terminate(k.b, Term::CondBr(c, then, other));
    let mut sums = Vec::new();
    for b in [then, other] {
        let s = k.m.bin(b, Bin::Add, x, k3);
        let q = k.m.bin(b, Bin::UDiv, s, x);
        k.m.call(b, k.writes, vec![s, q]);
        k.m.terminate(b, Term::Br(join));
        sums.push((b, s, q));
    }
    k.m.terminate(join, Term::Ret);
    assert!(k.m.table_place_arithmetic().iter().all(|&p| !p));
    optimised(&mut k.m, DEFAULT | SIBLINGS);
    for (b, s, q) in sums {
        assert!(holds(&k.m, b, s) && holds(&k.m, b, q), "nothing of block {b} moves");
    }
}

// ---- LICM ----

#[test]
fn licm_hoists_pure_invariants_splits_cond_entry_and_respects_traps() {
    // Part 1: conditional entry + nested invariant chain + safe vs unsafe div/rem + reads/lanes.
    let mut k = kit();
    let (i32t, f32t) = (k.m.int(32), k.m.float());
    let inp = func(&mut k.m, "dx.op.loadInput.i32", i32t, vec![i32t, i32t], Some(Attr::ReadNone));
    let wave = func(&mut k.m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t, i32t], Some(Attr::NoUnwind));
    let h = handles(&mut k.m, k.b);
    let (k0, k1, k3, k7, km1, k59, k118) =
        (k.m.i32(0), k.m.i32(1), k.m.i32(3), k.m.i32(7), k.m.i32(u32::MAX), k.m.i32(59), k.m.i32(118));
    let n = k.m.call(k.b, inp, vec![k0, k0]);
    let a = k.m.call(k.b, inp, vec![k1, k0]);
    let d = k.m.call(k.b, inp, vec![k1, k1]); // potentially 0!
    let af = k.m.cast(k.b, Cast::Bitcast, a, f32t);
    let df = k.m.cast(k.b, Cast::Bitcast, d, f32t);
    let enter = k.m.cmp(k.b, pred::IUGT, n, k0);
    let (head, exit) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(k.b, Term::CondBr(enter, head, exit));

    let idx = k.m.phi(head, i32t);
    let acc = k.m.phi(head, i32t);
    // Pure loop-invariant chain: must hoist into lazily split preheader.
    let inv1 = k.m.bin(head, Bin::Mul, a, k3);
    let inv2 = k.m.bin(head, Bin::Add, inv1, k7);
    let inv_div_safe = k.m.bin(head, Bin::UDiv, inv2, k3);
    let inv_sdiv_safe = k.m.bin(head, Bin::SDiv, inv2, k7);
    let inv_cb = k.m.call(head, h.cb, vec![k59, h.root, k1]);
    let inv_fdiv = k.m.bin(head, Bin::SDiv, af, df);
    let inv_fdiv_i = k.m.cast(head, Cast::Bitcast, inv_fdiv, i32t);
    // Negative controls: MUST NOT hoist!
    let unsafe_udiv = k.m.bin(head, Bin::UDiv, a, d);
    let unsafe_urem0 = k.m.bin(head, Bin::URem, a, k0);
    let unsafe_sdiv_m1 = k.m.bin(head, Bin::SDiv, a, km1);
    let mem_read = k.m.call(head, k.reads, vec![k0, k1]);
    let lane_op = k.m.call(head, wave, vec![k118, a]);
    // Combine everything into loop accumulator.
    let mut t = k.m.bin(head, Bin::Add, acc, inv_div_safe);
    for v in [inv_sdiv_safe, inv_cb, inv_fdiv_i, mem_read, lane_op, unsafe_udiv, unsafe_urem0] {
        t = k.m.bin(head, Bin::Add, t, v);
    }
    let next_acc = k.m.bin(head, Bin::Xor, t, unsafe_sdiv_m1);
    let next_idx = k.m.bin(head, Bin::Add, idx, k1);
    let more = k.m.cmp(head, pred::IULT, next_idx, n);
    k.m.terminate(head, Term::CondBr(more, head, exit));
    k.m.set_phi(idx, vec![(k0, k.b), (next_idx, head)]);
    k.m.set_phi(acc, vec![(k0, k.b), (next_acc, head)]);

    let final_acc = k.m.phi(exit, i32t);
    k.m.set_phi(final_acc, vec![(k0, k.b), (next_acc, head)]);
    k.m.call(exit, k.writes, vec![k0, final_acc]);
    k.m.terminate(exit, Term::Ret);

    let (entry, mut m) = (k.b, k.m);
    let before = thread_hits();
    optimised(&mut m, LICM);
    let after = thread_hits();
    // The divisions are in the header, run on every entry: moved, but not speculated.
    assert_eq!(after[HIT_CONST_DIV], before[HIT_CONST_DIV], "no division moved out of a block run on some rounds");
    // Edge `entry -> head` must have been split into a new preheader block.
    let Some(Term::CondBr(_, ph, _)) = m.blocks[entry].term else {
        panic!("entry should stay CondBr");
    };
    assert_ne!(ph, head, "conditional entry must split a dedicated preheader");
    assert!(matches!(m.blocks[ph].term, Some(Term::Br(h)) if h == head));
    // Invariant chain hoisted to `ph` in definition order!
    for v in [inv1, inv2, inv_div_safe, inv_sdiv_safe, inv_cb, inv_fdiv, inv_fdiv_i] {
        assert!(holds(&m, ph, v), "{v:?} should be hoisted to preheader");
        assert!(!holds(&m, head, v), "{v:?} should leave loop header");
    }
    // Negative controls stayed inside `head`!
    for v in [unsafe_udiv, unsafe_urem0, unsafe_sdiv_m1, mem_read, lane_op] {
        assert!(holds(&m, head, v), "{v:?} must NOT be hoisted");
        assert!(!holds(&m, ph, v), "{v:?} must NOT be in preheader");
    }
    // Header phis updated to reference `ph` instead of `entry`!
    for &p in &m.blocks[head].phis {
        let Op::Phi(inc) = &m.insts[p as usize].op else { panic!() };
        assert!(inc.iter().any(|&(_, from)| from == ph), "phi must name split preheader");
        assert!(!inc.iter().any(|&(_, from)| from == entry), "phi must not name stale entry");
    }
    // (this thread's counts: other tests run alongside)
    assert!(after[HIT_LICM] >= before[HIT_LICM] + 7);
    assert!(after[HIT_SPLIT] > before[HIT_SPLIT]);

    // Part 2: nested loop hoists doubly-invariant expression out of BOTH loops.
    let mut k = kit();
    let i32t = k.m.int(32);
    let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
    let x = k.m.call(k.b, k.reads, vec![k0, k1]);
    let (outer, inner, outer_latch, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
    k.m.terminate(k.b, Term::Br(outer));
    let oi = k.m.phi(outer, i32t);
    k.m.terminate(outer, Term::Br(inner));
    let ii = k.m.phi(inner, i32t);
    let dbl_inv = k.m.bin(inner, Bin::Add, x, k4);
    let use_it = k.m.bin(inner, Bin::Add, dbl_inv, ii);
    k.m.call(inner, k.writes, vec![ii, use_it]);
    let next_ii = k.m.bin(inner, Bin::Add, ii, k1);
    let in_more = k.m.cmp(inner, pred::IULT, next_ii, k4);
    k.m.terminate(inner, Term::CondBr(in_more, inner, outer_latch));
    k.m.set_phi(ii, vec![(k0, outer), (next_ii, inner)]);
    let next_oi = k.m.bin(outer_latch, Bin::Add, oi, k1);
    let out_more = k.m.cmp(outer_latch, pred::IULT, next_oi, k4);
    k.m.terminate(outer_latch, Term::CondBr(out_more, outer, exit));
    k.m.set_phi(oi, vec![(k0, k.b), (next_oi, outer_latch)]);
    k.m.terminate(exit, Term::Ret);
    optimised(&mut k.m, LICM);
    assert!(holds(&k.m, k.b, dbl_inv), "doubly-invariant op must hoist all the way to entry");
    assert!(!holds(&k.m, outer, dbl_inv));
    assert!(!holds(&k.m, inner, dbl_inv));
}

/// A loop `head -> guarded? -> latch -> head` entered from `k.b`, `guarded` run when `flag`
/// is not 0: (head, guarded, latch, exit, the loop's index).
fn guarded_loop(k: &mut Kit, flag: V) -> (usize, usize, usize, usize, V) {
    let i32t = k.m.int(32);
    let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
    let (head, guarded, latch, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
    k.m.terminate(k.b, Term::Br(head));
    let idx = k.m.phi(head, i32t);
    let has = k.m.cmp(head, pred::NE, flag, k0);
    k.m.terminate(head, Term::CondBr(has, guarded, latch));
    k.m.terminate(guarded, Term::Br(latch));
    let next = k.m.bin(latch, Bin::Add, idx, k1);
    let more = k.m.cmp(latch, pred::IULT, next, k4);
    k.m.terminate(latch, Term::CondBr(more, head, exit));
    k.m.set_phi(idx, vec![(k0, k.b), (next, latch)]);
    k.m.terminate(exit, Term::Ret);
    (head, guarded, latch, exit, idx)
}

#[test]
fn licm_moves_a_constant_row_out_of_a_loop_from_a_conditional_block() {
    // At `LARP_LICM_CBUF` 1 (unset): a constant buffer row at a constant index through a
    // heap view made before the loop leaves the loop although the block it is in runs only
    // for some rounds; a row at an index the loop computes stays.
    let mut k = kit();
    let h = handles(&mut k.m, k.b);
    let (k0, k1, k3, k59) = (k.m.i32(0), k.m.i32(1), k.m.i32(3), k.m.i32(59));
    let cond_val = k.m.call(k.b, k.reads, vec![k1, k0]);
    let (_, guarded, _, _, idx) = guarded_loop(&mut k, cond_val);
    let row = k.m.call(guarded, h.cb, vec![k59, h.heap_cbv, k3]);
    let moving = k.m.call(guarded, h.cb, vec![k59, h.heap_cbv, idx]);
    let sum = k.m.bin(guarded, Bin::Add, row, moving);
    k.m.call(guarded, k.writes, vec![idx, sum]);
    let before = thread_hits();
    with_cbuf(1, || optimised(&mut k.m, LICM));
    assert!(!holds(&k.m, guarded, row), "the constant row leaves the loop");
    assert!(holds(&k.m, k.b, row));
    assert!(holds(&k.m, guarded, moving), "a row at the loop's index stays");
    assert!(thread_hits()[HIT_CBUF_ROW] > before[HIT_CBUF_ROW]);
}

#[test]
fn licm_cbuf_levels_say_which_rows_and_handles_leave_a_conditional_block() {
    for level in 0..=3 {
        let mut k = kit();
        let h = handles(&mut k.m, k.b);
        let (k0, k1, k2, k59, k218) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(59), k.m.i32(218));
        let no = k.m.bool(false);
        let cond_val = k.m.call(k.b, k.reads, vec![k1, k0]);
        let raw = k.m.call(k.b, k.reads, vec![k2, k0]);
        // Heap views of a register: clamped to the null slot as `heap_handle` does (the
        // clamp FOLD would leave, `raw & 0x3ff` here, bounds it too), and unclamped.
        let (k40, k1000, k1023) = (k.m.i32(40), k.m.i32(KIT_VIEW_LIMIT), k.m.i32(1023));
        let clamped = k.m.call(k.b, k.pure, vec![k40, raw, k1000]);
        let masked = k.m.bin(k.b, Bin::And, raw, k1023);
        let k216 = k.m.i32(216);
        let view = |k: &mut Kit, index: V| {
            let made = k.m.call(k.b, h.heap, vec![k218, index, no, no]);
            k.m.call(k.b, h.annotate, vec![k216, made, h.props])
        };
        let (clamped_view, masked_view, raw_view) = (view(&mut k, clamped), view(&mut k, masked), view(&mut k, raw));
        let (_, guarded, _, _, idx) = guarded_loop(&mut k, cond_val);
        let user = k.m.call(guarded, h.cb, vec![k59, h.user, k2]);
        let heap = k.m.call(guarded, h.cb, vec![k59, h.heap_cbv, k2]);
        let root = k.m.call(guarded, h.cb, vec![k59, h.root, k2]);
        let heap_clamped = k.m.call(guarded, h.cb, vec![k59, clamped_view, k2]);
        // 1023 > the null slot (1000): not bounded
        let heap_masked = k.m.call(guarded, h.cb, vec![k59, masked_view, k2]);
        let heap_raw = k.m.call(guarded, h.cb, vec![k59, raw_view, k2]);
        // not a handle the translation makes: bounded by nothing it knows
        let other = k.m.call(guarded, h.cb, vec![k59, raw, k2]);
        let made = k.m.call(guarded, h.heap, vec![k218, k1, no, no]);
        let mut sum = k.m.bin(guarded, Bin::Add, user, heap);
        for v in [root, heap_clamped, heap_masked, heap_raw, other, made] {
            sum = k.m.bin(guarded, Bin::Add, sum, v);
        }
        k.m.call(guarded, k.writes, vec![idx, sum]);
        let _ = h.binding;
        with_cbuf(level, || optimised(&mut k.m, LICM));
        let left = |v: V| holds(&k.m, k.b, v);
        assert_eq!(left(user), level >= 1, "user-data row, level {level}");
        assert_eq!(left(heap), level >= 1, "heap row (constant slot under the limit), level {level}");
        assert_eq!(left(heap_clamped), level >= 1, "heap row (index clamped to the null slot), level {level}");
        assert_eq!(left(heap_masked), level >= 3, "heap row (index bounded past the null slot), level {level}");
        assert_eq!(left(heap_raw), level >= 3, "heap row (unclamped index), level {level}");
        assert_eq!(left(root), level >= 2, "root-CBV row, level {level}");
        assert_eq!(left(other), level >= 3, "row through an unknown handle, level {level}");
        assert_eq!(left(made), level >= 3, "handle, level {level}");
    }
}

/// Review finding: with no heap limit set (`set_view_heap_limit` not called yet: unit
/// tests, an early translation), `heap_handle` emits no clamp, so a heap view's index is
/// the title's own, and a row through it stays where its guard is, at levels 1 and 2.
#[test]
fn licm_keeps_heap_rows_in_their_block_while_no_heap_limit_is_set() {
    for (level, limit, leaves) in [(1, 0, false), (2, 0, false), (3, 0, true), (1, KIT_VIEW_LIMIT, true)] {
        let mut k = kit();
        let h = handles(&mut k.m, k.b);
        let (k0, k1, k2, k40, k59, k218, k216) =
            (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(40), k.m.i32(59), k.m.i32(218), k.m.i32(216));
        let k1000 = k.m.i32(KIT_VIEW_LIMIT);
        let no = k.m.bool(false);
        let cond_val = k.m.call(k.b, k.reads, vec![k1, k0]);
        let raw = k.m.call(k.b, k.reads, vec![k2, k0]);
        // even a clamp of the title's own (a `UMin` with a constant) is no bound without a limit
        let title_clamp = k.m.call(k.b, k.pure, vec![k40, raw, k1000]);
        let made = k.m.call(k.b, h.heap, vec![k218, title_clamp, no, no]);
        let view = k.m.call(k.b, h.annotate, vec![k216, made, h.props]);
        let (_, guarded, _, _, idx) = guarded_loop(&mut k, cond_val);
        let constant_slot = k.m.call(guarded, h.cb, vec![k59, h.heap_cbv, k2]);
        let title_slot = k.m.call(guarded, h.cb, vec![k59, view, k2]);
        let sum = k.m.bin(guarded, Bin::Add, constant_slot, title_slot);
        k.m.call(guarded, k.writes, vec![idx, sum]);
        with_cbuf_limit(level, limit, || optimised(&mut k.m, LICM));
        for v in [constant_slot, title_slot] {
            assert_eq!(holds(&k.m, k.b, v), leaves, "level {level}, heap limit {limit}");
            assert_eq!(holds(&k.m, guarded, v), !leaves, "level {level}, heap limit {limit}");
        }
    }
}

#[test]
fn licm_negative_controls_speculative_resources_uniformity_discard_and_signed_const_gep() {
    // 2a: Conditional `if (valid)` inside loop MUST NOT speculatively hoist
    //     createHandleFromHeap (even with nonUniform=true or const idx),
    //     annotateHandle, cbufferLoadLegacy through it, or getDimensions, while pure
    //     math (`unary.f32`) in the same conditional block still hoists.
    {
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let h = handles(&mut k.m, k.b);
        let dims = func(&mut k.m, "dx.op.getDimensions", i32t, vec![i32t, i32t], Some(Attr::ReadOnly));
        let unary = func(&mut k.m, "dx.op.unary.f32", f32t, vec![i32t, f32t], Some(Attr::ReadNone));
        let (k0, k1, k13, k59, k72, k216, k218) =
            (k.m.i32(0), k.m.i32(1), k.m.i32(13), k.m.i32(59), k.m.i32(72), k.m.i32(216), k.m.i32(218));
        let (yes, no) = (k.m.bool(true), k.m.bool(false));
        let slot = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond_val = k.m.call(k.b, k.reads, vec![k1, k0]);
        let xf = k.m.cast(k.b, Cast::Bitcast, slot, f32t);
        let props = h.props;
        let (_, guarded, _, _, idx) = guarded_loop(&mut k, cond_val);
        let h_dyn_nu = k.m.call(guarded, h.heap, vec![k218, slot, no, yes]);
        let h_const = k.m.call(guarded, h.heap, vec![k218, k0, no, no]);
        let h_ann = k.m.call(guarded, h.annotate, vec![k216, h_dyn_nu, props]);
        let cb_v = k.m.call(guarded, h.cb, vec![k59, h_ann, k1]);
        let dim_v = k.m.call(guarded, dims, vec![k72, h_const]);
        let pure_sin = k.m.call(guarded, unary, vec![k13, xf]);
        let sin_i = k.m.cast(guarded, Cast::Bitcast, pure_sin, i32t);
        let sum = k.m.bin(guarded, Bin::Add, cb_v, dim_v);
        let sum2 = k.m.bin(guarded, Bin::Add, sum, sin_i);
        k.m.call(guarded, k.writes, vec![idx, sum2]);

        with_cbuf(1, || optimised(&mut k.m, LICM));
        for v in [h_dyn_nu, h_const, h_ann, cb_v, dim_v] {
            assert!(holds(&k.m, guarded, v), "guarded resource/query call {v:?} MUST NOT hoist speculatively");
            assert!(!holds(&k.m, k.b, v));
        }
        assert!(holds(&k.m, k.b, pure_sin), "pure math unary.f32 in guarded block is safe to hoist");
    }

    // 2b-i: `header: condbr %c, body, header; body: ... condbr %done, exit, header`
    //       (`body` dominates all `exits` yet is NOT guaranteed on iter 0):
    //       MUST NOT hoist uniform `createHandleFromHeap`, `cbufferLoadLegacy`, or
    //       dynamic `Op::Load(ConstGlobal)` from `body`.
    {
        let mut k = kit();
        let i32t = k.m.int(32);
        let arr4 = k.m.array(4, i32t);
        let c_init = k.m.undef(arr4);
        let cg = k.m.constant_global("tbl", c_init);
        let h = handles(&mut k.m, k.b);
        let (k0, k1, k4, k59, k218) = (k.m.i32(0), k.m.i32(1), k.m.i32(4), k.m.i32(59), k.m.i32(218));
        let no = k.m.bool(false);
        let dyn_idx = k.m.call(k.b, k.reads, vec![k0, k0]);
        let ptr_dyn = k.m.element(k.b, cg, dyn_idx);

        let (head, body, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::Br(head));
        let iter = k.m.phi(head, i32t);
        let next_h = k.m.bin(head, Bin::Add, iter, k1);
        let ready = k.m.cmp(head, pred::EQ, iter, dyn_idx);
        k.m.terminate(head, Term::CondBr(ready, body, head));

        let h_unif = k.m.call(body, h.heap, vec![k218, dyn_idx, no, no]);
        let cb_v = k.m.call(body, h.cb, vec![k59, h_unif, k0]);
        let dyn_cg_load = k.m.load(body, ptr_dyn);
        let sum = k.m.bin(body, Bin::Add, cb_v, dyn_cg_load);
        k.m.call(body, k.writes, vec![iter, sum]);
        let done = k.m.cmp(body, pred::IUGE, next_h, k4);
        k.m.terminate(body, Term::CondBr(done, exit, head));
        k.m.set_phi(iter, vec![(k0, k.b), (next_h, head), (next_h, body)]);
        k.m.terminate(exit, Term::Ret);

        with_cbuf(2, || optimised(&mut k.m, LICM));
        for v in [h_unif, cb_v, dyn_cg_load] {
            assert!(holds(&k.m, body, v), "{v:?} in continue-skipped exit-dominating body MUST NOT hoist");
            assert!(!holds(&k.m, k.b, v));
        }
    }

    // 2b-ii: `dx.op.discard` inside `header` stops `guaranteed` for subsequent ops
    //        in `header` and any `Term::Br` successor block, while ops BEFORE `discard`
    //        and clean `header -> Br(b1)` chains without `discard` DO hoist.
    {
        let mut k = kit();
        let (i32t, i1t, void) = (k.m.int(32), k.m.int(1), k.m.void());
        let discard = func(&mut k.m, "dx.op.discard", void, vec![i32t, i1t], Some(Attr::NoUnwind));
        let h = handles(&mut k.m, k.b);
        let arr4 = k.m.array(4, i32t);
        let c_init = k.m.undef(arr4);
        let cg = k.m.constant_global("tbl_d", c_init);
        let (k0, k1, k4, k59, k82) = (k.m.i32(0), k.m.i32(1), k.m.i32(4), k.m.i32(59), k.m.i32(82));
        let dyn_idx = k.m.call(k.b, k.reads, vec![k0, k0]);
        let bad = k.m.cmp(k.b, pred::IUGE, dyn_idx, k4);
        let ptr_dyn = k.m.element(k.b, cg, dyn_idx);

        let (head, b1, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::Br(head));
        let iter = k.m.phi(head, i32t);
        // (root-CBV rows: not moved from where they may not run at level 1)
        let cb_before = k.m.call(head, h.cb, vec![k59, h.root, k0]);
        k.m.call(head, discard, vec![k82, bad]);
        let cb_after = k.m.call(head, h.cb, vec![k59, h.root, k1]);
        let load_after = k.m.load(head, ptr_dyn);
        k.m.terminate(head, Term::Br(b1));

        let cb_in_b1 = k.m.call(b1, h.cb, vec![k59, h.root, k4]);
        let s0 = k.m.bin(b1, Bin::Add, cb_before, cb_after);
        let s1 = k.m.bin(b1, Bin::Add, s0, load_after);
        let s2 = k.m.bin(b1, Bin::Add, s1, cb_in_b1);
        k.m.call(b1, k.writes, vec![iter, s2]);
        let next = k.m.bin(b1, Bin::Add, iter, k1);
        let more = k.m.cmp(b1, pred::IULT, next, k4);
        k.m.terminate(b1, Term::CondBr(more, head, exit));
        k.m.set_phi(iter, vec![(k0, k.b), (next, b1)]);
        k.m.terminate(exit, Term::Ret);

        with_cbuf(1, || optimised(&mut k.m, LICM));
        assert!(holds(&k.m, k.b, cb_before), "cbufferLoadLegacy BEFORE discard in header must hoist");
        assert!(holds(&k.m, head, cb_after), "cbufferLoadLegacy AFTER discard in header must NOT hoist");
        assert!(holds(&k.m, head, load_after), "dynamic ConstGlobal load AFTER discard in header must NOT hoist");
        assert!(holds(&k.m, b1, cb_in_b1), "cbufferLoadLegacy in block after discard must NOT hoist");
    }

    // Positive control for 2b: clean `header -> Br(b1)` without `discard` DOES hoist from `b1`.
    {
        let mut k = kit();
        let i32t = k.m.int(32);
        let h = handles(&mut k.m, k.b);
        let (k0, k1, k4, k59) = (k.m.i32(0), k.m.i32(1), k.m.i32(4), k.m.i32(59));
        let (head, b1, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::Br(head));
        let iter = k.m.phi(head, i32t);
        k.m.terminate(head, Term::Br(b1));
        let cb_b1 = k.m.call(b1, h.cb, vec![k59, h.root, k0]);
        k.m.call(b1, k.writes, vec![iter, cb_b1]);
        let next = k.m.bin(b1, Bin::Add, iter, k1);
        let more = k.m.cmp(b1, pred::IULT, next, k4);
        k.m.terminate(b1, Term::CondBr(more, head, exit));
        k.m.set_phi(iter, vec![(k0, k.b), (next, b1)]);
        k.m.terminate(exit, Term::Ret);
        with_cbuf(0, || optimised(&mut k.m, LICM));
        assert!(
            holds(&k.m, k.b, cb_b1),
            "unconditional single-pred Br chain from header with no discard must hoist"
        );
    }

    // 2c: `is_in_bounds_const_global_ptr` rejects signed `i8(-1)` into `[512 x i32]`
    //     and rejects mismatched GEP `arr_ty`, while allowing provably in-bounds `i32(7)`.
    {
        let mut k = kit();
        let i32t = k.m.int(32);
        let ptr_i32 = k.m.ptr(i32t);
        let arr512 = k.m.array(512, i32t);
        let arr4 = k.m.array(4, i32t);
        let c_init = k.m.undef(arr512);
        let cg = k.m.constant_global("big_tbl", c_init);
        let (k0, k1, k7, km1_i8) = (k.m.i32(0), k.m.i32(1), k.m.i32(7), k.m.i8(u8::MAX));
        let flag = k.m.call(k.b, k.reads, vec![k0, k0]);
        let p_neg_i8 = k.m.push(k.b, ptr_i32, Op::Gep(arr512, cg, vec![k0, km1_i8]));
        let p_mismatch = k.m.push(k.b, ptr_i32, Op::Gep(arr4, cg, vec![k0, k1]));
        let p_ok = k.m.push(k.b, ptr_i32, Op::Gep(arr512, cg, vec![k0, k7]));
        let (_, guarded, _, _, iter) = guarded_loop(&mut k, flag);
        let ld_neg = k.m.load(guarded, p_neg_i8);
        let ld_mis = k.m.load(guarded, p_mismatch);
        let ld_ok = k.m.load(guarded, p_ok);
        let s0 = k.m.bin(guarded, Bin::Add, ld_neg, ld_mis);
        let s1 = k.m.bin(guarded, Bin::Add, s0, ld_ok);
        k.m.call(guarded, k.writes, vec![iter, s1]);

        optimised(&mut k.m, LICM);
        assert!(holds(&k.m, guarded, ld_neg), "i8(-1) ConstGlobal GEP is OOB and MUST NOT hoist speculatively");
        assert!(holds(&k.m, guarded, ld_mis), "mismatched arr_ty ConstGlobal GEP MUST NOT hoist speculatively");
        assert!(holds(&k.m, k.b, ld_ok), "provably in-bounds ConstGlobal GEP load must hoist");
    }
}

#[test]
fn licm_keeps_lane_operations_queries_derivatives_and_register_divisions() {
    let mut k = kit();
    let (i32t, f32t) = (k.m.int(32), k.m.float());
    let wave = func(&mut k.m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t, i32t], Some(Attr::NoUnwind));
    let dims = func(&mut k.m, "dx.op.getDimensions", i32t, vec![i32t, i32t], Some(Attr::ReadOnly));
    let unary = func(&mut k.m, "dx.op.unary.f32", f32t, vec![i32t, f32t], Some(Attr::ReadNone));
    let h = handles(&mut k.m, k.b);
    let (k0, k1, k4, k7, k72, k83, k118) =
        (k.m.i32(0), k.m.i32(1), k.m.i32(4), k.m.i32(7), k.m.i32(72), k.m.i32(83), k.m.i32(118));
    let a = k.m.call(k.b, k.reads, vec![k0, k0]);
    let d = k.m.call(k.b, k.reads, vec![k1, k0]);
    let af = k.m.cast(k.b, Cast::Bitcast, a, f32t);
    let (head, guarded, _, _, idx) = guarded_loop(&mut k, d);
    // In the header (run on every entry): lanes, queries and derivatives stay anyway.
    let lane = k.m.call(head, wave, vec![k118, a]);
    let dim = k.m.call(head, dims, vec![k72, h.user]);
    let deriv = k.m.call(head, unary, vec![k83, af]);
    let deriv_i = k.m.cast(head, Cast::Bitcast, deriv, i32t);
    // In the guarded block: a division by a register stays, by a constant leaves.
    let by_reg = k.m.bin(guarded, Bin::UDiv, a, d);
    let rem_reg = k.m.bin(guarded, Bin::URem, a, d);
    let sdiv_reg = k.m.bin(guarded, Bin::SDiv, a, d);
    let by_k = k.m.bin(guarded, Bin::URem, a, k7);
    let mut sum = k.m.bin(guarded, Bin::Add, by_reg, rem_reg);
    for v in [sdiv_reg, by_k, lane, dim, deriv_i] {
        sum = k.m.bin(guarded, Bin::Add, sum, v);
    }
    k.m.call(guarded, k.writes, vec![idx, sum]);
    let _ = k4;
    let before = thread_hits();
    with_cbuf(3, || optimised(&mut k.m, LICM));
    for v in [lane, dim, deriv] {
        assert!(holds(&k.m, head, v), "{v:?} stays in the header");
    }
    for v in [by_reg, rem_reg, sdiv_reg] {
        assert!(holds(&k.m, guarded, v), "{v:?} (by a register) stays where it may not run");
    }
    assert!(holds(&k.m, k.b, by_k), "a remainder by 7 leaves the loop");
    assert!(thread_hits()[HIT_CONST_DIV] > before[HIT_CONST_DIV]);
}

#[test]
fn licm_leaves_loops_with_two_ways_in_and_unknown_calls_alone() {
    // Two outside predecessors: no single preheader.
    let mut k = kit();
    let i32t = k.m.int(32);
    let (k0, k1, k3, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(3), k.m.i32(4));
    let a = k.m.call(k.b, k.reads, vec![k0, k0]);
    let c = k.m.cmp(k.b, pred::EQ, a, k0);
    let (left, right, head, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
    k.m.terminate(k.b, Term::CondBr(c, left, right));
    k.m.terminate(left, Term::Br(head));
    k.m.terminate(right, Term::Br(head));
    let idx = k.m.phi(head, i32t);
    let inv = k.m.bin(head, Bin::Mul, a, k3);
    k.m.call(head, k.writes, vec![idx, inv]);
    let next = k.m.bin(head, Bin::Add, idx, k1);
    let more = k.m.cmp(head, pred::IULT, next, k4);
    k.m.terminate(head, Term::CondBr(more, head, exit));
    k.m.set_phi(idx, vec![(k0, left), (k1, right), (next, head)]);
    k.m.terminate(exit, Term::Ret);
    optimised(&mut k.m, LICM);
    assert!(holds(&k.m, head, inv), "a loop with two ways in keeps its code");

    // An unknown call with an effect ends what runs on every entry.
    let mut k = kit();
    let (i32t, void) = (k.m.int(32), k.m.void());
    let unknown = func(&mut k.m, "dx.op.somethingElse", void, vec![i32t], None);
    let h = handles(&mut k.m, k.b);
    let (k0, k1, k4, k59) = (k.m.i32(0), k.m.i32(1), k.m.i32(4), k.m.i32(59));
    let (head, exit) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(k.b, Term::Br(head));
    let idx = k.m.phi(head, i32t);
    k.m.call(head, unknown, vec![idx]);
    let row = k.m.call(head, h.cb, vec![k59, h.root, k1]);
    k.m.call(head, k.writes, vec![idx, row]);
    let next = k.m.bin(head, Bin::Add, idx, k1);
    let more = k.m.cmp(head, pred::IULT, next, k4);
    k.m.terminate(head, Term::CondBr(more, head, exit));
    k.m.set_phi(idx, vec![(k0, k.b), (next, head)]);
    k.m.terminate(exit, Term::Ret);
    with_cbuf(1, || optimised(&mut k.m, LICM));
    assert!(holds(&k.m, head, row), "a root-CBV row after an unknown call stays at level 1");
}

#[test]
fn the_default_passes_do_not_run_licm_or_barriers() {
    let build = || {
        let mut k = kit();
        let (i32t, void) = (k.m.int(32), k.m.void());
        let barrier = func(&mut k.m, "dx.op.barrier", void, vec![i32t, i32t], Some(Attr::NoDuplicate));
        let (k0, k3, k9, k80) = (k.m.i32(0), k.m.i32(3), k.m.i32(9), k.m.i32(80));
        let a = k.m.call(k.b, k.reads, vec![k0, k0]);
        k.m.call(k.b, barrier, vec![k80, k9]);
        k.m.call(k.b, barrier, vec![k80, k9]);
        let (_, guarded, _, _, idx) = guarded_loop(&mut k, a);
        let q = k.m.bin(guarded, Bin::UDiv, a, k3);
        k.m.call(guarded, k.writes, vec![idx, q]);
        (k, guarded, q)
    };
    let (mut k, guarded, q) = build();
    optimised(&mut k.m, DEFAULT);
    assert!(holds(&k.m, guarded, q), "hoist_loops never moves an integer division");
    let barriers = k.m.blocks[k.b]
        .body
        .iter()
        .filter(|&&i| matches!(&k.m.insts[i as usize].op, Op::Call(f, _) if k.m.funcs[*f as usize].name == "dx.op.barrier"))
        .count();
    assert_eq!(barriers, 2, "the default leaves barriers as they are");
    let (mut k, guarded, q) = build();
    optimised(&mut k.m, DEFAULT | LICM | BARRIERS);
    assert!(!holds(&k.m, guarded, q));
}

/// An instruction that left its block keeps the numbers of the function and of the table it named,
/// and a later clean-up may find them past the end of the ones that are left.
#[test]
fn a_second_clean_up_passes_by_the_numbers_dead_instructions_kept() {
    let mut k = kit();
    let i32t = k.m.int(32);
    let arr = k.m.array(2, i32t);
    let k0 = k.m.i32(0);
    let reads = ["one", "two", "three"].map(|name| {
        let init = k.m.aggregate(arr, &[k0, k0]);
        let table = k.m.constant_global(name, init);
        let p = k.m.element(k.b, table, k0);
        k.m.load(k.b, p)
    });
    let late = func(&mut k.m, "dx.op.unary.i32", i32t, vec![i32t, i32t], Some(Attr::ReadNone));
    k.m.call(k.b, late, vec![k0, k0]);
    let store = inst_id(k.m.call(k.b, k.writes, vec![k0, reads[0]]));
    k.m.terminate(k.b, Term::Ret);
    optimised(&mut k.m, DEAD);
    assert_eq!((k.m.globals.len(), k.m.funcs.len()), (1, 2), "a table, the store's function and main");
    k.m.blocks[k.b].body.retain(|&i| i != store);
    optimised(&mut k.m, DEAD);
    assert_eq!((k.m.globals.len(), k.m.funcs.len()), (0, 1), "main alone");
}

// ---- BARRIERS ----

fn barrier_modes(m: &Module, b: usize) -> Vec<u64> {
    m.blocks[b]
        .body
        .iter()
        .filter_map(|&id| match &m.insts[id as usize].op {
            Op::Call(f, args) if m.funcs[*f as usize].name == "dx.op.barrier" => {
                Some(m.int_k(args[1]).map_or(u64::MAX, |(_, mode)| mode))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn adjacent_redundant_barrier_elimination_and_negative_controls() {
    let mut k = kit();
    let (i32t, void) = (k.m.int(32), k.m.void());
    let barrier = func(&mut k.m, "dx.op.barrier", void, vec![i32t, i32t], Some(Attr::NoDuplicate));
    let arr = k.m.array(4, i32t);
    let lds = k.m.global("lds", arr, 3);
    let (k0, k1, k8, k9, k11, k80) = (k.m.i32(0), k.m.i32(1), k.m.i32(8), k.m.i32(9), k.m.i32(11), k.m.i32(80));
    let x = k.m.call(k.b, k.reads, vec![k0, k1]);
    // 1) barrier(11) then pure arithmetic then barrier(9): 11 covers 9 -> drop second!
    k.m.call(k.b, barrier, vec![k80, k11]);
    let pure_sum = k.m.bin(k.b, Bin::Add, x, k1);
    k.m.call(k.b, barrier, vec![k80, k9]);
    // 2) LDS load resets adjacency -> next barrier(9) MUST stay!
    let p0 = k.m.element(k.b, lds, k0);
    let lv = k.m.load(k.b, p0);
    k.m.call(k.b, barrier, vec![k80, k9]);
    // 3) barrier(9) then barrier(11): 9 does NOT cover bit 2 -> keep barrier(11)!
    k.m.call(k.b, barrier, vec![k80, k11]);
    // 4) barrier(11) again immediately -> dropped!
    k.m.call(k.b, barrier, vec![k80, k11]);
    // 5) Negative control: fence-only (8) then sync-only (1) does NOT cover (9)!
    k.m.store(k.b, p0, pure_sum);
    k.m.call(k.b, barrier, vec![k80, k8]);
    k.m.call(k.b, barrier, vec![k80, k1]);
    k.m.call(k.b, barrier, vec![k80, k9]);
    k.m.call(k.b, k.writes, vec![lv, pure_sum]);
    let next = k.m.new_block();
    k.m.terminate(k.b, Term::Br(next));
    // 6) Barrier in a different block MUST stay even with no ops between!
    k.m.call(next, barrier, vec![k80, k9]);
    k.m.terminate(next, Term::Ret);

    let before = thread_hits();
    optimised(&mut k.m, BARRIERS);
    assert_eq!(
        barrier_modes(&k.m, k.b),
        vec![11, 9, 11, 8, 1, 9],
        "only strictly covered adjacent barriers should drop"
    );
    assert_eq!(barrier_modes(&k.m, next), vec![9], "cross-block barrier must stay");
    assert!(thread_hits()[HIT_BARRIER] >= before[HIT_BARRIER] + 2);
}

#[test]
fn barriers_stay_across_lanes_reads_atomics_and_unknown_modes() {
    let mut k = kit();
    let (i32t, void) = (k.m.int(32), k.m.void());
    let barrier = func(&mut k.m, "dx.op.barrier", void, vec![i32t, i32t], Some(Attr::NoDuplicate));
    let wave = func(&mut k.m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t, i32t], Some(Attr::NoUnwind));
    let h = handles(&mut k.m, k.b);
    let arr = k.m.array(4, i32t);
    let lds = k.m.global("lds", arr, 3);
    let (k0, k1, k9, k40, k59, k80, k81, k118) =
        (k.m.i32(0), k.m.i32(1), k.m.i32(9), k.m.i32(40), k.m.i32(59), k.m.i32(80), k.m.i32(81), k.m.i32(118));
    let x = k.m.call(k.b, k.reads, vec![k0, k1]);
    // a lane operation between: kept
    k.m.call(k.b, barrier, vec![k80, k9]);
    let first = k.m.call(k.b, wave, vec![k118, x]);
    k.m.call(k.b, barrier, vec![k80, k9]);
    // a constant buffer row (a read, though without effect): kept
    let row = k.m.call(k.b, h.cb, vec![k59, h.user, k0]);
    k.m.call(k.b, barrier, vec![k80, k9]);
    // an atomic: kept
    let p0 = k.m.element(k.b, lds, k0);
    k.m.atomic(k.b, super::super::Rmw::Add, p0, x);
    k.m.call(k.b, barrier, vec![k80, k9]);
    // a mode not known: kept, and covers nothing after it
    k.m.call(k.b, barrier, vec![k80, x]);
    k.m.call(k.b, barrier, vec![k80, k9]);
    // another opcode than 80: no barrier mode
    k.m.call(k.b, barrier, vec![k81, k9]);
    k.m.call(k.b, barrier, vec![k80, k9]);
    // arithmetic calls that read nothing between: dropped
    let m = k.m.call(k.b, k.pure, vec![k40, x, first]);
    k.m.call(k.b, barrier, vec![k80, k1]);
    k.m.call(k.b, k.writes, vec![m, row]);
    k.m.terminate(k.b, Term::Ret);
    optimised(&mut k.m, BARRIERS);
    assert_eq!(barrier_modes(&k.m, k.b), vec![9, 9, 9, 9, u64::MAX, 9, 9, 9]);
}

// ---- the passes against an interpreter, on random programs ----

/// Runs `m` on `inputs`: the effects it has, in order (and how it ended).
/// Reads a value before its definition ran, divides by zero (or `INT_MIN` by
/// -1), shifts by its width or more, or reads a constant table outside it:
/// a panic.
fn run(m: &Module, inputs: &[u32]) -> Vec<(String, Vec<u64>)> {
    run_from(m, inputs, [0; 16], &mut Vec::new())
}

/// [`run`] with `memory` in the buffers and in the textures at the start. Each read through a view
/// goes to `reads`: its opcode, its view (the index in the heap, or the register) and its place.
fn run_from(
    m: &Module,
    inputs: &[u32],
    mut memory: [u64; 16],
    reads: &mut Vec<[u64; 3]>,
) -> Vec<(String, Vec<u64>)> {
    let mut vals: Vec<Option<u64>> = vec![None; m.insts.len()];
    let mut texels = memory;
    let mut trace = Vec::new();
    let eval = |vals: &[Option<u64>], v: V| -> u64 {
        match v {
            V::Inst(i) => vals[i as usize].expect("a value defined before its use"),
            V::Const(c) => match (&m.consts[c as usize].1, m.int_bits(m.consts[c as usize].0)) {
                (Const::Int(x), Some(bits)) => *x as u64 & mask(bits),
                (Const::Float(bits), _) => u64::from(*bits),
                _ => 0,
            },
            // A pointer: the table in the high half, the element in the low.
            V::Global(g) => u64::from(g) << 32,
            V::Func(_) => panic!("a function as a value"),
        }
    };
    let input = |x: u64| u64::from(inputs[(x % inputs.len() as u64) as usize]);
    let (mut b, mut from) = (0usize, usize::MAX);
    for _ in 0..4000 {
        let blk = &m.blocks[b];
        // Joins take their values together, before any is assigned.
        let joined: Vec<(u32, u64)> = blk
            .phis
            .iter()
            .map(|&p| {
                let Op::Phi(incoming) = &m.insts[p as usize].op else {
                    panic!("a join")
                };
                let v = incoming
                    .iter()
                    .find(|x| x.1 == from)
                    .expect("a value for the edge taken");
                (p, eval(&vals, v.0))
            })
            .collect();
        for (p, x) in joined {
            vals[p as usize] = Some(x);
        }
        for &i in &blk.body {
            let inst = &m.insts[i as usize];
            let bits = m.int_bits(inst.ty);
            let float = |x: u64| f32::from_bits(x as u32);
            let r = match &inst.op {
                Op::Bin(op, x, y) => {
                    let (x, y) = (eval(&vals, *x), eval(&vals, *y));
                    match bits {
                        Some(bits) => {
                            let r = match op {
                                Bin::Add => x.wrapping_add(y),
                                Bin::Sub => x.wrapping_sub(y),
                                Bin::Mul => x.wrapping_mul(y),
                                Bin::And => x & y,
                                Bin::Or => x | y,
                                Bin::Xor => x ^ y,
                                Bin::Shl | Bin::LShr | Bin::AShr if y >= u64::from(bits) => {
                                    panic!("a shift by {y} of {bits} bits")
                                }
                                Bin::Shl => x << y,
                                Bin::LShr => x >> y,
                                Bin::AShr => (signed(bits, x) >> y) as u64,
                                Bin::UDiv | Bin::URem | Bin::SDiv if y == 0 => panic!("a division by zero"),
                                Bin::UDiv => x / y,
                                Bin::URem => x % y,
                                Bin::SDiv => {
                                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                                    if sy == -1 && sx == signed(bits, 1 << (bits - 1)) {
                                        panic!("INT_MIN / -1")
                                    }
                                    (sx / sy) as u64
                                }
                            };
                            r & mask(bits)
                        }
                        None => {
                            let (x, y) = (float(x), float(y));
                            let r = match op {
                                Bin::Add => x + y,
                                Bin::Sub => x - y,
                                Bin::Mul => x * y,
                                Bin::SDiv => x / y,
                                _ => panic!("a float operation the generator does not make"),
                            };
                            u64::from(r.to_bits())
                        }
                    }
                }
                Op::Cmp(p, x, y) => {
                    let wide = m.int_bits(m.type_of(*x));
                    let (x, y) = (eval(&vals, *x), eval(&vals, *y));
                    let holds = match wide {
                        Some(bits) => {
                            let (sx, sy) = (signed(bits, x), signed(bits, y));
                            match *p {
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
                        }
                        None => {
                            let (x, y) = (float(x), float(y));
                            if x.is_nan() || y.is_nan() {
                                p & 8 != 0
                            } else {
                                (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                            }
                        }
                    };
                    u64::from(holds)
                }
                Op::Select(c, t, f) => {
                    if eval(&vals, *c) != 0 {
                        eval(&vals, *t)
                    } else {
                        eval(&vals, *f)
                    }
                }
                Op::Cast(op, x) => {
                    let from_bits = m.int_bits(m.type_of(*x));
                    let x = eval(&vals, *x);
                    match (op, from_bits, bits) {
                        (Cast::Bitcast, _, _) => x,
                        (Cast::ZExt, _, _) => x,
                        (Cast::SExt, Some(f), Some(t)) => signed(f, x) as u64 & mask(t),
                        (Cast::Trunc, _, Some(t)) => x & mask(t),
                        _ => panic!("a cast the generator does not make"),
                    }
                }
                Op::Gep(_, p, idx) => {
                    let p = eval(&vals, *p);
                    let [z, n] = idx[..] else {
                        panic!("an address the generator does not make")
                    };
                    assert_eq!(eval(&vals, z), 0, "an address the generator does not make");
                    p + (eval(&vals, n) & 0xffff_ffff)
                }
                Op::Load(p) => {
                    let p = eval(&vals, *p);
                    let (g, n) = ((p >> 32) as usize, p & 0xffff_ffff);
                    let init = m.globals[g].init.expect("a read of a constant table");
                    let Const::Aggregate(elems) = &m.consts[init as usize].1 else {
                        panic!("a table")
                    };
                    let Some(&e) = elems.get(n as usize) else {
                        panic!("a read of element {n} of a table of {}", elems.len())
                    };
                    eval(&vals, V::Const(e))
                }
                Op::Call(f, args) => {
                    let a: Vec<u64> = args.iter().map(|&v| eval(&vals, v)).collect();
                    let name = m.funcs[*f as usize].name.as_str();
                    match name {
                        "dx.op.loadInput.i32" => input(a[0] ^ a[1]),
                        "dx.op.binary.i32" => {
                            let (x, y) = (a[1] as u32, a[2] as u32);
                            u64::from(match a[0] {
                                37 => (x as i32).max(y as i32) as u32,
                                38 => (x as i32).min(y as i32) as u32,
                                39 => x.max(y),
                                40 => x.min(y),
                                op => panic!("binary.i32 {op}"),
                            })
                        }
                        "dx.op.tertiary.i32" => {
                            let (w, off, val) = ((a[1] & 31) as u32, (a[2] & 31) as u32, a[3] as u32);
                            u64::from(match a[0] {
                                _ if w == 0 => 0,
                                51 if w + off < 32 => (((val << (32 - w - off)) as i32) >> (32 - w)) as u32,
                                51 => ((val as i32) >> off) as u32,
                                52 if w + off < 32 => (val << (32 - w - off)) >> (32 - w),
                                52 => val >> off,
                                op => panic!("tertiary.i32 {op}"),
                            })
                        }
                        "dx.op.unaryBits.i32" => {
                            assert_eq!(a[0], 31);
                            u64::from((a[1] as u32).count_ones())
                        }
                        "dx.op.unary.i32" => {
                            assert_eq!(a[0], 30);
                            u64::from((a[1] as u32).reverse_bits())
                        }
                        "dx.op.cbufferLoadLegacy.i32" => u64::from((input(a[1]) as u32).rotate_left(a[2] as u32 & 31)),
                        "dx.op.createHandleFromBinding" => a[2],
                        "dx.op.createHandleFromHeap" => a[1],
                        "dx.op.annotateHandle" => a[1],
                        "dx.op.bufferLoad.i32" => memory[((a[0] ^ a[1]) % 16) as usize],
                        // Reads through a view: of bytes, of elements, of texels ([`Views`]).
                        "dx.op.rawBufferLoad.i32" => {
                            reads.push([a[0], a[1], a[2]]);
                            memory[((a[1] ^ (a[2] >> 2)) % 16) as usize]
                        }
                        "dx.op.bufferLoad.f32" => {
                            reads.push([a[0], a[1], a[2]]);
                            memory[((a[1] ^ a[2]) % 16) as usize]
                        }
                        "dx.op.textureLoad.i32" => {
                            reads.push([a[0], a[1], a[3]]);
                            texels[((a[1] ^ a[3]) % 16) as usize]
                        }
                        "dx.op.textureStore.i32" => {
                            texels[(a[0] % 16) as usize] = a[1];
                            trace.push((name.to_owned(), a));
                            0
                        }
                        "dx.op.waveReadLaneFirst.i32" => a[1],
                        // A live lane (`helper_exit`'s fuzz test).
                        "dx.op.isHelperLane.i1" => 0,
                        // One lane: nothing to wait for; in the trace, compared with the
                        // covered ones left out ([`without_covered_barriers`]).
                        "dx.op.barrier" => {
                            trace.push((name.to_owned(), a));
                            0
                        }
                        "dx.op.discard" | "dx.op.bufferStore.i32" => {
                            if name == "dx.op.bufferStore.i32" {
                                memory[(a[0] % 16) as usize] = a[1];
                            }
                            trace.push((name.to_owned(), a));
                            0
                        }
                        _ => panic!("a call of {name} the generator does not make"),
                    }
                }
                _ => panic!("an instruction the generator does not make"),
            };
            vals[i as usize] = Some(r);
        }
        from = b;
        b = match blk.term.expect("a terminator") {
            Term::Ret => {
                trace.push(("ret".into(), Vec::new()));
                return trace;
            }
            Term::Br(t) => t,
            Term::CondBr(c, t, f) => {
                if eval(&vals, c) != 0 {
                    t
                } else {
                    f
                }
            }
        };
    }
    trace.push(("still running".into(), Vec::new()));
    trace
}

/// A random structured program over a few registers, as the lowering
/// makes them: every register joined at every join, conditions tested
/// again behind their branch, values computed again.
struct Gen {
    k: Kit,
    rng: u64,
    regs: Vec<V>,
    conds: Vec<V>,
    cur: usize,
    input: V,
    wave: V,
    tertiary: V,
    bits: V,
    reverse: V,
    barrier: V,
    discard: V,
    cb: V,
    /// Handles made in the entry block: user data, heap view, root CBV, and one
    /// of a register.
    handles: [V; 4],
    /// A constant table of 8 dwords (when the program reads tables).
    table: Option<V>,
    /// The operands of the block's last read (to read the place again,
    /// and to store to it).
    last: Option<(V, V)>,
    /// What the reads through views are made with (when the program makes them).
    views: Option<Views>,
}

/// The calls of reads through read-only views, each giving one dword as an `i32` and not in a
/// struct, and of stores to a texture; and a root view made in the entry.
#[derive(Clone, Copy)]
struct Views {
    /// `dx.op.rawBufferLoad.i32(139, view, byte, undef, mask, align)`.
    raw: V,
    /// `dx.op.bufferLoad.f32(68, view, element, 0)`.
    typed: V,
    /// `dx.op.textureLoad.i32(66, view, level, x)`.
    texel: V,
    /// `dx.op.textureStore.i32(x, value)`.
    texture_store: V,
    heap: V,
    annotate: V,
    props: V,
    root: V,
}

/// The register of [`Views::root`], past every index the generator gives a view of the heap.
const ROOT_VIEW: u32 = 40;

fn view_calls(m: &mut Module, b: usize, h: &Handles) -> Views {
    let (i32t, i8t, void) = (m.int(32), m.int(8), m.void());
    let raw_params = vec![i32t, i32t, i32t, i32t, i8t, i32t];
    Views {
        raw: func(m, "dx.op.rawBufferLoad.i32", i32t, raw_params, Some(Attr::ReadOnly)),
        typed: func(m, "dx.op.bufferLoad.f32", i32t, vec![i32t; 4], Some(Attr::ReadOnly)),
        texel: func(m, "dx.op.textureLoad.i32", i32t, vec![i32t; 4], Some(Attr::ReadOnly)),
        texture_store: func(m, "dx.op.textureStore.i32", void, vec![i32t, i32t], Some(Attr::NoUnwind)),
        heap: h.heap,
        annotate: h.annotate,
        props: h.props,
        root: root_view(m, b, h, ROOT_VIEW),
    }
}

/// The root view of register `slot` of [`ROOT_CBV_SPACE`], made in `b`.
fn root_view(m: &mut Module, b: usize, h: &Handles, slot: u32) -> V {
    let (i32t, i8t) = (m.int(32), m.int(8));
    let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
    let (at, space, srv) = (m.i32(slot), m.i32(ROOT_CBV_SPACE), m.i8(0));
    let bind = m.aggregate(bind_ty, &[at, at, space, srv]);
    let (k216, k217, no) = (m.i32(216), m.i32(217), m.bool(false));
    let made = m.call(b, h.binding, vec![k217, bind, at, no]);
    m.call(b, h.annotate, vec![k216, made, h.props])
}

/// The view of the heap at `index`, made in `b`; `own`: marked as one that may differ between
/// lanes.
fn heap_view(m: &mut Module, b: usize, v: &Views, index: V, own: bool) -> V {
    let (k216, k218, no, own) = (m.i32(216), m.i32(218), m.bool(false), m.bool(own));
    let made = m.call(b, v.heap, vec![k218, index, no, own]);
    m.call(b, v.annotate, vec![k216, made, v.props])
}

/// The dword of `view` at byte `at`.
fn raw_read(m: &mut Module, b: usize, v: &Views, view: V, at: V) -> V {
    let i32t = m.int(32);
    let (op, unused, mask, align) = (m.i32(139), m.undef(i32t), m.i8(1), m.i32(4));
    m.call(b, v.raw, vec![op, view, at, unused, mask, align])
}

impl Gen {
    fn next(&mut self, n: u64) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) % n
    }

    fn reg(&mut self) -> V {
        let n = self.next(self.regs.len() as u64) as usize;
        self.regs[n]
    }

    /// A register or a small constant.
    fn value(&mut self) -> V {
        match self.next(4) {
            0 => {
                let k = [0u32, 1, 2, 31, u32::MAX, 0x8000_0000, 7][self.next(7) as usize];
                self.k.m.i32(k)
            }
            _ => self.reg(),
        }
    }

    fn cond(&mut self) -> V {
        let c = self.cur;
        let made = match self.next(6) {
            0 if !self.conds.is_empty() => {
                let n = self.next(self.conds.len() as u64) as usize;
                return self.conds[n];
            }
            1 if self.conds.len() > 1 => {
                let (a, b) = (self.next(self.conds.len() as u64), self.next(self.conds.len() as u64));
                let op = [Bin::And, Bin::Or, Bin::Xor][self.next(3) as usize];
                self.k.m.bin(c, op, self.conds[a as usize], self.conds[b as usize])
            }
            2 if !self.conds.is_empty() => {
                let n = self.next(self.conds.len() as u64) as usize;
                let t = self.k.m.bool(true);
                self.k.m.bin(c, Bin::Xor, self.conds[n], t)
            }
            _ => {
                let p = pred::EQ + self.next(10) as u8;
                let (x, y) = (self.reg(), self.value());
                self.k.m.cmp(c, p, x, y)
            }
        };
        self.conds.push(made);
        made
    }

    fn statement(&mut self) {
        if self.views.is_some() && self.next(3) == 0 {
            return self.view_read();
        }
        let c = self.cur;
        let d = self.next(self.regs.len() as u64) as usize;
        let i32t = self.k.m.int(32);
        let f32t = self.k.m.float();
        let r = match self.next(22) {
            0..=3 => {
                let op = [Bin::Add, Bin::Sub, Bin::Mul, Bin::And, Bin::Or, Bin::Xor][self.next(6) as usize];
                let (x, y) = (self.value(), self.value());
                self.k.m.bin(c, op, x, y)
            }
            4 => {
                let op = [Bin::Shl, Bin::LShr, Bin::AShr][self.next(3) as usize];
                let x = self.value();
                let by = self.next(32) as u32;
                let by = self.k.m.i32(by);
                self.k.m.bin(c, op, x, by)
            }
            5 | 6 => {
                // A guarded write: the old value where the guard fails.
                let g = self.cond();
                let x = self.value();
                self.k.m.select(self.cur, g, x, self.regs[d])
            }
            7 | 8 => {
                let (x, y) = (self.value(), self.value());
                match self.next(8) {
                    0 => {
                        let op = 37 + self.next(4) as u32;
                        let op = self.k.m.i32(op);
                        self.k.m.call(c, self.k.pure, vec![op, x, y])
                    }
                    1 => self.k.m.call(c, self.input, vec![x, y]),
                    2 | 3 => {
                        // A constant buffer row, mostly at a constant index.
                        let h = self.handles[self.next(4) as usize];
                        let row = if self.next(4) == 0 {
                            x
                        } else {
                            let row = self.next(8) as u32;
                            self.k.m.i32(row)
                        };
                        let op = self.k.m.i32(59);
                        self.k.m.call(c, self.cb, vec![op, h, row])
                    }
                    4 => {
                        let op = self.k.m.i32(118);
                        self.k.m.call(c, self.wave, vec![op, x])
                    }
                    5 => {
                        let op = 51 + self.next(2) as u32;
                        let op = self.k.m.i32(op);
                        let z = self.value();
                        self.k.m.call(c, self.tertiary, vec![op, x, y, z])
                    }
                    6 => {
                        let op = self.k.m.i32(31);
                        self.k.m.call(c, self.bits, vec![op, x])
                    }
                    _ => {
                        let op = self.k.m.i32(30);
                        self.k.m.call(c, self.reverse, vec![op, x])
                    }
                }
            }
            9 | 10 => {
                let again = self.next(2) == 0;
                let (x, y) = match self.last {
                    Some(last) if again => last,
                    _ => (self.value(), self.value()),
                };
                self.last = Some((x, y));
                self.k.m.call(c, self.k.reads, vec![x, y])
            }
            11 => {
                // A store, half the time to the place read last.
                let (mut x, y) = (self.value(), self.value());
                let there = self.next(2) == 0;
                if let Some((a, b)) = self.last
                    && there
                {
                    x = self.k.m.bin(c, Bin::Xor, a, b);
                }
                self.k.m.call(c, self.k.writes, vec![x, y]);
                return;
            }
            12 => {
                // Float arithmetic, read back as bits.
                let (x, y) = (self.value(), self.value());
                let (x, y) = (
                    self.k.m.cast(c, Cast::Bitcast, x, f32t),
                    self.k.m.cast(c, Cast::Bitcast, y, f32t),
                );
                let op = [Bin::Add, Bin::Sub, Bin::Mul, Bin::SDiv][self.next(4) as usize];
                let f = self.k.m.bin(c, op, x, y);
                if self.next(2) == 0 {
                    let p = self.next(16) as u8;
                    let t = self.k.m.cmp(c, p, f, y);
                    self.conds.push(t);
                }
                self.k.m.cast(c, Cast::Bitcast, f, i32t)
            }
            13 => {
                let g = self.cond();
                self.k.m.cast(self.cur, Cast::ZExt, g, i32t)
            }
            14 => {
                let x = self.value();
                let f = self.k.m.cast(c, Cast::Bitcast, x, f32t);
                self.k.m.cast(c, Cast::Bitcast, f, i32t)
            }
            15 | 16 => {
                // A division by a constant that cannot trap.
                let x = self.value();
                let (op, ks): (Bin, &[u32]) = match self.next(3) {
                    0 => (Bin::UDiv, &[1, 2, 3, 7, 31, 0x8000_0000, u32::MAX]),
                    1 => (Bin::URem, &[1, 2, 3, 7, 31, 0x8000_0000, u32::MAX]),
                    _ => (Bin::SDiv, &[1, 2, 3, 7, 31, 0x8000_0000, u32::MAX - 1]),
                };
                let k = ks[self.next(ks.len() as u64) as usize];
                let k = self.k.m.i32(k);
                self.k.m.bin(c, op, x, k)
            }
            17 => return self.guarded_div(d),
            18 if self.table.is_some() => return self.table_read(d),
            19 => {
                let mode = if self.next(8) == 0 {
                    self.reg()
                } else {
                    let mode = [1, 8, 9, 11, 2, 10, 3][self.next(7) as usize];
                    self.k.m.i32(mode)
                };
                let op = self.k.m.i32(80);
                self.k.m.call(c, self.barrier, vec![op, mode]);
                // Often twice in a row.
                if self.next(2) == 0 {
                    let mode = [1, 8, 9, 11][self.next(4) as usize];
                    let mode = self.k.m.i32(mode);
                    self.k.m.call(c, self.barrier, vec![op, mode]);
                }
                return;
            }
            20 if self.next(4) == 0 => {
                let g = self.cond();
                let op = self.k.m.i32(82);
                self.k.m.call(self.cur, self.discard, vec![op, g]);
                return;
            }
            _ => {
                let x = self.value();
                let f = self.k.m.cast(c, Cast::Bitcast, x, f32t);
                self.k.m.cast(c, Cast::Bitcast, f, i32t)
            }
        };
        self.regs[d] = r;
    }

    /// A read through a view or, now and then, a store to a texture. The view: one of four of the
    /// heap, at a place the code names or a register does (marked then), or the root view. The
    /// place: named, or of a constant row or a register, under the lowering's bound; now and then
    /// one that may be off the dwords, or past the bound.
    fn view_read(&mut self) {
        let v = self.views.expect("views");
        let c = self.cur;
        let d = self.next(self.regs.len() as u64) as usize;
        let (zero, two) = (self.k.m.i32(0), self.k.m.i32(2));
        let kind = self.next(8);
        if kind == 0 {
            let (x, y) = (self.value(), self.value());
            self.k.m.call(c, v.texture_store, vec![x, y]);
            return;
        }
        let view = if self.next(6) == 0 {
            v.root
        } else {
            let own = self.next(4) == 0;
            let index = if own {
                let (x, three) = (self.reg(), self.k.m.i32(3));
                self.k.m.bin(c, Bin::And, x, three)
            } else {
                let n = self.next(4) as u32;
                self.k.m.i32(n)
            };
            heap_view(&mut self.k.m, c, &v, index, own)
        };
        let most: u32 = if kind == 1 { 0x07ff_ffff } else { 0x7fff_ffc0 };
        let (umin, most) = (self.k.m.i32(40), self.k.m.i32(most));
        let place = match self.next(8) {
            0 | 1 => {
                let at = 4 * self.next(16) as u32;
                self.k.m.i32(at)
            }
            2 | 3 => {
                let row = self.user_row();
                let at = self.k.m.bin(c, Bin::Shl, row, two);
                self.k.m.call(c, self.k.pure, vec![umin, at, most])
            }
            4 | 5 => {
                let x = self.reg();
                let at = self.k.m.bin(c, Bin::Shl, x, two);
                self.k.m.call(c, self.k.pure, vec![umin, at, most])
            }
            6 => {
                let row = self.user_row();
                self.k.m.call(c, self.k.pure, vec![umin, row, most])
            }
            _ => {
                let row = self.user_row();
                self.k.m.bin(c, Bin::Shl, row, two)
            }
        };
        self.regs[d] = match kind {
            1 => {
                let op = self.k.m.i32(68);
                self.k.m.call(c, v.typed, vec![op, view, place, zero])
            }
            2 => {
                let op = self.k.m.i32(66);
                self.k.m.call(c, v.texel, vec![op, view, zero, place])
            }
            _ => raw_read(&mut self.k.m, c, &v, view, place),
        };
    }

    /// One of the first rows of the user data.
    fn user_row(&mut self) -> V {
        let row = self.next(4) as u32;
        let (op, row) = (self.k.m.i32(59), self.k.m.i32(row));
        self.k.m.call(self.cur, self.cb, vec![op, self.handles[0], row])
    }

    /// `if (y != 0 [&& y != -1]) r = x / y`: a division by a register, behind
    /// the test that it cannot trap.
    fn guarded_div(&mut self, d: usize) {
        let i32t = self.k.m.int(32);
        let (x, y) = (self.value(), self.reg());
        let op = [Bin::UDiv, Bin::URem, Bin::SDiv][self.next(3) as usize];
        let zero = self.k.m.i32(0);
        let before = self.cur;
        let mut ok = self.k.m.cmp(before, pred::NE, y, zero);
        if op == Bin::SDiv {
            let m1 = self.k.m.i32(u32::MAX);
            let not_m1 = self.k.m.cmp(before, pred::NE, y, m1);
            ok = self.k.m.bin(before, Bin::And, ok, not_m1);
        }
        let (then, join) = (self.k.m.new_block(), self.k.m.new_block());
        self.k.m.terminate(before, Term::CondBr(ok, then, join));
        let q = self.k.m.bin(then, op, x, y);
        self.k.m.terminate(then, Term::Br(join));
        let p = self.k.m.phi(join, i32t);
        self.k.m.set_phi(p, vec![(q, then), (self.regs[d], before)]);
        self.regs[d] = p;
        self.cur = join;
        self.last = None;
    }

    /// A read of the constant table: at a constant place, or behind
    /// `if (i <u 8)` at a register's.
    fn table_read(&mut self, d: usize) {
        let i32t = self.k.m.int(32);
        let table = self.table.expect("a table");
        if self.next(2) == 0 {
            let at = self.next(8) as u32;
            let at = self.k.m.i32(at);
            let p = self.k.m.element(self.cur, table, at);
            self.regs[d] = self.k.m.load(self.cur, p);
            return;
        }
        let i = self.reg();
        let eight = self.k.m.i32(8);
        let before = self.cur;
        let inside = self.k.m.cmp(before, pred::IULT, i, eight);
        let (then, join) = (self.k.m.new_block(), self.k.m.new_block());
        self.k.m.terminate(before, Term::CondBr(inside, then, join));
        let p = self.k.m.element(then, table, i);
        let x = self.k.m.load(then, p);
        self.k.m.terminate(then, Term::Br(join));
        let joined = self.k.m.phi(join, i32t);
        self.k.m.set_phi(joined, vec![(x, then), (self.regs[d], before)]);
        self.regs[d] = joined;
        self.cur = join;
        self.last = None;
    }

    fn code(&mut self, depth: u32) {
        for _ in 0..1 + self.next(6) {
            match self.next(8) {
                0 | 1 if depth > 0 => self.branch(depth - 1),
                2 if depth > 0 => self.repeat(depth - 1),
                _ => self.statement(),
            }
        }
    }

    /// if / else, every register joined.
    fn branch(&mut self, depth: u32) {
        let c = self.cond();
        let i32t = self.k.m.int(32);
        let (then, other, join) = (self.k.m.new_block(), self.k.m.new_block(), self.k.m.new_block());
        self.k.m.terminate(self.cur, Term::CondBr(c, then, other));
        let (before, known) = (self.regs.clone(), self.conds.len());
        self.cur = then;
        self.last = None;
        self.code(depth);
        let (then_regs, then_end) = (std::mem::replace(&mut self.regs, before), self.cur);
        self.k.m.terminate(then_end, Term::Br(join));
        self.conds.truncate(known);
        self.cur = other;
        self.last = None;
        if self.next(3) != 0 {
            self.code(depth);
        }
        let other_end = self.cur;
        self.k.m.terminate(other_end, Term::Br(join));
        self.conds.truncate(known);
        for (r, &t) in then_regs.iter().enumerate() {
            let p = self.k.m.phi(join, i32t);
            self.k.m.set_phi(p, vec![(t, then_end), (self.regs[r], other_end)]);
            self.regs[r] = p;
        }
        self.cur = join;
        self.last = None;
    }

    /// A loop that runs at most a few times, every register joined at
    /// its head; half the time entered from one side of a branch (the
    /// other side going to its exit), every register joined there too.
    fn repeat(&mut self, depth: u32) {
        let i32t = self.k.m.int(32);
        let (head, exit) = (self.k.m.new_block(), self.k.m.new_block());
        let before = self.cur;
        let conditional = self.next(2) == 0;
        if conditional {
            let c = self.cond();
            self.k.m.terminate(before, Term::CondBr(c, head, exit));
        } else {
            self.k.m.terminate(before, Term::Br(head));
        }
        let entering = self.regs.clone();
        let joins: Vec<V> = (0..self.regs.len()).map(|_| self.k.m.phi(head, i32t)).collect();
        let count = self.k.m.phi(head, i32t);
        self.regs = joins.clone();
        let known = self.conds.len();
        self.cur = head;
        self.last = None;
        self.code(depth);
        let one = self.k.m.i32(1);
        let next = self.k.m.bin(self.cur, Bin::Add, count, one);
        let limit = 1 + self.next(3) as u32;
        let limit = self.k.m.i32(limit);
        let mut more = self.k.m.cmp(self.cur, pred::IULT, next, limit);
        if self.next(2) == 0 {
            let c = self.cond();
            more = self.k.m.bin(self.cur, Bin::And, more, c);
        }
        let latch = self.cur;
        self.k.m.terminate(latch, Term::CondBr(more, head, exit));
        for (r, &p) in joins.iter().enumerate() {
            self.k.m.set_phi(p, vec![(entering[r], before), (self.regs[r], latch)]);
        }
        let zero = self.k.m.i32(0);
        self.k.m.set_phi(count, vec![(zero, before), (next, latch)]);
        if conditional {
            for r in 0..self.regs.len() {
                let p = self.k.m.phi(exit, i32t);
                self.k.m.set_phi(p, vec![(entering[r], before), (self.regs[r], latch)]);
                self.regs[r] = p;
            }
        }
        self.conds.truncate(known);
        self.cur = exit;
        self.last = None;
    }
}

fn random_program(seed: u64, tables: bool) -> Module {
    random_program_of(seed, tables, false)
}

/// [`random_program`]; with `views`, one that also reads through views and stores to a texture,
/// and for every other seed stores to nothing else.
fn random_program_of(seed: u64, tables: bool, views: bool) -> Module {
    let mut k = kit();
    let (i32t, void) = (k.m.int(32), k.m.void());
    let input = func(&mut k.m, "dx.op.loadInput.i32", i32t, vec![i32t, i32t], Some(Attr::ReadNone));
    let wave = func(&mut k.m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t, i32t], Some(Attr::NoUnwind));
    let tertiary = func(&mut k.m, "dx.op.tertiary.i32", i32t, vec![i32t; 4], Some(Attr::ReadNone));
    let bits = func(&mut k.m, "dx.op.unaryBits.i32", i32t, vec![i32t, i32t], Some(Attr::ReadNone));
    let reverse = func(&mut k.m, "dx.op.unary.i32", i32t, vec![i32t, i32t], Some(Attr::ReadNone));
    let barrier = func(&mut k.m, "dx.op.barrier", void, vec![i32t, i32t], Some(Attr::NoDuplicate));
    let i1t = k.m.int(1);
    let discard = func(&mut k.m, "dx.op.discard", void, vec![i32t, i1t], Some(Attr::NoUnwind));
    let b = k.b;
    let h = handles(&mut k.m, b);
    let views = views.then(|| view_calls(&mut k.m, b, &h));
    if let Some(v) = views
        && seed % 2 == 0
    {
        k.writes = v.texture_store;
    }
    let table = tables.then(|| {
        let arr = k.m.array(8, i32t);
        let elems: Vec<V> = (0..8u32).map(|n| k.m.i32(n.wrapping_mul(0x9E37_79B9) ^ seed as u32)).collect();
        let init = k.m.aggregate(arr, &elems);
        k.m.constant_global("tbl", init)
    });
    let mut g = Gen {
        k,
        rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        regs: Vec::new(),
        conds: Vec::new(),
        cur: b,
        input,
        wave,
        tertiary,
        bits,
        reverse,
        barrier,
        discard,
        cb: h.cb,
        handles: [h.user, h.heap_cbv, h.root, h.user],
        table,
        last: None,
        views,
    };
    for r in 0..5 {
        let (x, y) = (g.k.m.i32(r), g.k.m.i32(r * 3));
        let v = g.k.m.call(b, input, vec![x, y]);
        g.regs.push(v);
    }
    // A handle of a register: bounded by nothing the passes know.
    g.handles[3] = g.regs[4];
    g.code(3);
    g.code(2);
    // Every register is read at the end.
    for r in 0..g.regs.len() {
        let at = g.k.m.i32(r as u32);
        g.k.m.call(g.cur, g.k.writes, vec![at, g.regs[r]]);
    }
    g.k.m.terminate(g.cur, Term::Ret);
    g.k.m
}

/// `trace` without each barrier whose mode bits the event just before it, a barrier at
/// opcode 80, holds: what [`BARRIERS`] may leave out when nothing between them is traced
/// either. A barrier it leaves out across a store or a discard, or one not covered, shows.
fn without_covered_barriers(trace: Vec<(String, Vec<u64>)>) -> Vec<(String, Vec<u64>)> {
    let mut out: Vec<(String, Vec<u64>)> = Vec::with_capacity(trace.len());
    for event in trace {
        if event.0 == "dx.op.barrier"
            && event.1[0] == 80
            && let Some(prev) = out.last()
            && prev.0 == "dx.op.barrier"
            && prev.1[0] == 80
            && prev.1[1] & event.1[1] == event.1[1]
        {
            continue;
        }
        out.push(event);
    }
    out
}

#[test]
fn the_fuzzer_sees_a_barrier_left_out_across_a_store() {
    let b = |mode: u64| ("dx.op.barrier".to_owned(), vec![80, mode]);
    let store = ("dx.op.bufferStore.i32".to_owned(), vec![0, 1]);
    // What the program as made does: 9, a store, 9, then 9 and 1 (covered by that 9, as
    // the pass keeps the covering mode past what it leaves out) and 2 (not covered).
    let made = vec![b(9), store.clone(), b(9), b(9), b(1), b(2)];
    let want = without_covered_barriers(made);
    assert_eq!(want, vec![b(9), store.clone(), b(9), b(2)]);
    // The covered ones left out: the same.
    assert_eq!(without_covered_barriers(vec![b(9), store.clone(), b(9), b(2)]), want);
    // The 9 after the store left out (across it), or the 2 (not covered): not the same.
    assert_ne!(without_covered_barriers(vec![b(9), store.clone(), b(2)]), want);
    assert_ne!(without_covered_barriers(vec![b(9), store, b(9)]), want);
}

fn fuzz_inputs(seed: u64) -> Vec<Vec<u32>> {
    (0..6u32)
        .map(|n| {
            (0..7u32)
                .map(|i| match n {
                    0 => 0,
                    1 => i,
                    2 => u32::MAX - i,
                    _ => (seed as u32 ^ n).wrapping_mul(0x9E37_79B9).rotate_left(i * 5) ^ (i << 28),
                })
                .collect()
        })
        .collect()
}

/// The pass masks the fuzzer runs: each pass alone, the pairs that share
/// work, the default, and every pass.
const FUZZ_MASKS: [u32; 21] = [
    DEAD,
    FOLD,
    REUSE,
    FACTS,
    LOADS,
    FIXED,
    REUSE | FIXED,
    LICM,
    BARRIERS,
    FOLD | FACTS,
    FOLD | REUSE | DEAD,
    LOADS | LICM | BARRIERS,
    LICM | FOLD | DEAD,
    LICM | REUSE | FIXED,
    DEFAULT,
    DEFAULT | LICM,
    DEFAULT | BARRIERS,
    DEFAULT | LICM | BARRIERS,
    DEFAULT | SIBLINGS,
    REUSE | FIXED | SIBLINGS,
    ALL,
];

/// Every mask of `masks` on `seeds` random programs: the same effects as the program as
/// made, for every input, and a module whose values dominate their uses. The level of
/// `LARP_LICM_CBUF` goes round with the seed. Returns the instructions every pass left out.
fn fuzz(seeds: std::ops::RangeInclusive<u64>, tables: bool, masks: &[u32]) -> usize {
    let mut removed = 0;
    for seed in seeds {
        let plain = random_program(seed, tables);
        if let Err(e) = verify(&plain) {
            panic!("seed {seed}: the generator made {e}");
        }
        let inputs = fuzz_inputs(seed);
        let expected: Vec<_> = inputs.iter().map(|i| without_covered_barriers(run(&plain, i))).collect();
        let written: usize = plain.blocks.iter().map(|b| b.body.len() + b.phis.len()).sum();
        let level = (seed % 4) as u32;
        for &passes in masks {
            let mut m = random_program(seed, tables);
            with_cbuf(level, || m.optimise(passes));
            if let Err(e) = verify(&m) {
                panic!("seed {seed}, passes {passes}, LARP_LICM_CBUF {level}: {e}");
            }
            for (i, want) in inputs.iter().zip(&expected) {
                let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| without_covered_barriers(run(&m, i))))
                    .unwrap_or_else(|_| panic!("seed {seed}, passes {passes}, LARP_LICM_CBUF {level}: the program panicked on {i:?}"));
                assert_eq!(&got, want, "seed {seed}, passes {passes}, LARP_LICM_CBUF {level}");
            }
            if passes == ALL {
                let left: usize = m.blocks.iter().map(|b| b.body.len() + b.phis.len()).sum();
                removed += written.saturating_sub(left);
            }
            m.write();
        }
    }
    removed
}

#[test]
fn every_pass_leaves_what_random_programs_store() {
    let before = thread_hits();
    let removed = fuzz(1..=400, false, &FUZZ_MASKS);
    let after = thread_hits();
    // The programs are of the wasteful kind: the passes find work.
    assert!(removed > 4000, "{removed} instructions removed");
    // ... and the opt-in ones too.
    for n in [HIT_LICM, HIT_SPLIT, HIT_CONST_DIV, HIT_CBUF_ROW, HIT_BARRIER] {
        assert!(after[n] > before[n], "hit counter {n} did not move");
    }
}

/// With constant tables: a read at a register's place behind `if (i <u 8)` must stay
/// behind it (the interpreter panics on a read outside the table). Not with `REUSE | FIXED`:
/// `hoist_loops` (on in [`DEFAULT`]) moves a constant-table read out of a loop without a
/// bounds check, by design: the translator's only constant table clamps its index
/// (`lower.rs`), so its reads never leave it. That pass is left as it is here.
#[test]
fn every_pass_leaves_what_random_programs_with_tables_store() {
    let masks: Vec<u32> = FUZZ_MASKS
        .iter()
        .copied()
        .filter(|&m| (m & (REUSE | FIXED)) != (REUSE | FIXED))
        .collect();
    fuzz(1..=400, true, &masks);
}

/// FAVELA (`LARP_PS_HELPER_EXIT`): `random_program` with the lowering's guard on each first-lane
/// read (`select(isHelperLane(), own, first)`, `helper_reads_own` in `lower.rs`), and without
/// its discards (with one, `helper_exit` leaves the program as it is). Returns the guards made.
fn with_helper_guards(m: &mut Module) -> usize {
    let discard: Vec<bool> = m.funcs.iter().map(|f| f.name == "dx.op.discard").collect();
    let insts = &m.insts;
    for b in &mut m.blocks {
        b.body.retain(|&i| !matches!(&insts[i as usize].op, Op::Call(f, _) if discard[*f as usize]));
    }
    let (i1t, i32t) = (m.int(1), m.int(32));
    let hty = m.func_ty(i1t, vec![i32t]);
    m.ptr(hty);
    let V::Func(helper) = m.function("dx.op.isHelperLane.i1", hty, Some(Attr::ReadOnly), false) else { unreachable!() };
    let k221 = m.i32(221);
    let mut guards: Vec<(u32, u32)> = Vec::new();
    for b in 0..m.blocks.len() {
        let mut body = Vec::new();
        for &i in &m.blocks[b].body.clone() {
            body.push(i);
            let Op::Call(f, a) = m.insts[i as usize].op.clone() else { continue };
            if m.funcs[f as usize].name != "dx.op.waveReadLaneFirst.i32" {
                continue;
            }
            let h = m.insts.len() as u32;
            m.insts.push(super::super::Inst { ty: i1t, op: Op::Call(helper, vec![k221]), flags: 0 });
            let s = m.insts.len() as u32;
            m.insts.push(super::super::Inst { ty: i32t, op: Op::Select(V::Inst(h), a[1], V::Inst(i)), flags: 0 });
            body.extend([h, s]);
            guards.push((i, s));
        }
        m.blocks[b].body = body;
    }
    for &(f, s) in &guards {
        for i in 0..m.insts.len() {
            if i as u32 != s {
                map_operands(&mut m.insts[i].op, |v| if v == V::Inst(f) { V::Inst(s) } else { v });
            }
        }
        for blk in &mut m.blocks {
            if let Some(Term::CondBr(c, t, e)) = blk.term
                && c == V::Inst(f)
            {
                blk.term = Some(Term::CondBr(V::Inst(s), t, e));
            }
        }
    }
    guards.len()
}

/// `helper_exit` then each of a few pass masks on guarded random programs: the same effects as
/// the guarded program in a live lane, for every input, and a module whose values dominate
/// their uses; the guards' selects gone after the clean-up.
#[test]
fn helper_exit_leaves_what_random_programs_store() {
    use super::super::helper_exit::HelperExit;
    let mut done = 0;
    for seed in 1..=300u64 {
        let mut plain = random_program(seed, false);
        let guards = with_helper_guards(&mut plain);
        if let Err(e) = verify(&plain) {
            panic!("seed {seed}: the guarded program has {e}");
        }
        let inputs = fuzz_inputs(seed);
        let expected: Vec<_> = inputs.iter().map(|i| without_covered_barriers(run(&plain, i))).collect();
        for passes in [0, DEFAULT, ALL] {
            let mut m = random_program(seed, false);
            with_helper_guards(&mut m);
            let r = m.helper_exit();
            if guards == 0 {
                assert_eq!(r, HelperExit::NoHelperRead, "seed {seed}");
                continue;
            }
            assert_eq!(r, HelperExit::Done(guards), "seed {seed}");
            if passes != 0 {
                m.optimise(passes);
            }
            if let Err(e) = verify(&m) {
                panic!("seed {seed}, passes {passes}: {e}");
            }
            for (i, want) in inputs.iter().zip(&expected) {
                let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| without_covered_barriers(run(&m, i))))
                    .unwrap_or_else(|_| panic!("seed {seed}, passes {passes}: the program panicked on {i:?}"));
                assert_eq!(&got, want, "seed {seed}, passes {passes}");
            }
            let helper_reads = m
                .blocks
                .iter()
                .flat_map(|b| b.body.iter())
                .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.isHelperLane.i1"))
                .count();
            assert_eq!(helper_reads, 1, "seed {seed}, passes {passes}: the entry's read alone");
            if passes != 0 {
                let guarded_selects = m.insts.iter().enumerate().any(|(i, x)| {
                    matches!(x.op, Op::Select(c, ..) if c != V::Inst(i as u32) && m.blocks.iter().any(|b| b.body.contains(&(i as u32)))
                        && matches!(c, V::Inst(h) if matches!(&m.insts[h as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.isHelperLane.i1")))
                });
                assert!(!guarded_selects, "seed {seed}, passes {passes}: a select on isHelperLane is left");
            }
            m.write();
            done += 1;
        }
    }
    assert!(done > 300, "{done} programs changed: the generator makes first-lane reads");
}

// ---- FAVELA (22/12, s28-demora): reads taken up out of the branches that hold them back ----
// (`Module::early_reads`, `LARP_EARLY_READS`.)

/// How far [`EARLY`] goes, as `LARP_EARLY_READS_HOW` 1, 2 and 3 have it.
const EARLY_HOW: [u32; 3] = [EARLY, EARLY | EARLY_UNIFORM, EARLY | EARLY_UNIFORM | EARLY_LANES];

/// Random programs that read through views: the same effects as the program as made, for every
/// input, whatever went up. And a read the program as made does not make is a harmless one: only
/// where asked for, of a buffer, through a view of the heap that the same run reads in another
/// place, at a whole dword and under the lowering's bound.
#[test]
fn early_reads_leave_what_random_programs_store() {
    let before = thread_early_done();
    for seed in 1..=300u64 {
        let plain = random_program_of(seed, false, true);
        if let Err(e) = verify(&plain) {
            panic!("seed {seed}: the generator made {e}");
        }
        let memory: [u64; 16] = std::array::from_fn(|n| mesh_mix(seed, 139, n as u64));
        let inputs = fuzz_inputs(seed);
        for alone in [0, FOLD | FACTS, DEFAULT, ALL] {
            // (the other passes may move a read too: `hoist_loops`)
            let mut other = random_program_of(seed, false, true);
            with_cbuf(1, || other.optimise(alone));
            let runs: Vec<_> = inputs
                .iter()
                .map(|i| {
                    let mut reads = Vec::new();
                    let trace = without_covered_barriers(run_from(&plain, i, memory, &mut reads));
                    let same = without_covered_barriers(run_from(&other, i, memory, &mut reads));
                    assert_eq!(same, trace, "seed {seed}, passes {alone}, {i:?}");
                    (trace, reads)
                })
                .collect();
            for how in EARLY_HOW {
                let passes = alone | how;
                let mut m = random_program_of(seed, false, true);
                with_cbuf(1, || m.optimise(passes));
                if let Err(e) = verify(&m) {
                    panic!("seed {seed}, passes {passes}: {e}");
                }
                for (i, (want, known)) in inputs.iter().zip(&runs) {
                    let mut reads = Vec::new();
                    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        without_covered_barriers(run_from(&m, i, memory, &mut reads))
                    }))
                    .unwrap_or_else(|_| panic!("seed {seed}, passes {passes}: the program panicked on {i:?}"));
                    assert_eq!(&got, want, "seed {seed}, passes {passes}, {i:?}");
                    for read in reads.iter().filter(|r| !known.contains(r)) {
                        let [op, view, at] = *read;
                        let what = format!("seed {seed}, passes {passes}, {i:?}: {read:?}");
                        assert!(passes & EARLY_UNIFORM != 0, "{what}: not a read of the program");
                        assert!(op != 66 && view != u64::from(ROOT_VIEW), "{what}: not of a buffer in the heap");
                        assert!(known.iter().any(|r| r[0] != 66 && r[1] == view), "{what}: a view not read");
                        let inside = if op == 68 { at <= 0x07ff_ffff } else { at <= 0x7fff_ffc0 && at % 4 == 0 };
                        assert!(inside, "{what}: past the bound, or off the dwords");
                    }
                }
                m.write();
            }
        }
    }
    let after = thread_early_done();
    let [programs, anyway, guessed, with]: [u64; 4] = std::array::from_fn(|n| after[n] - before[n]);
    // The programs are of the kind the pass is for.
    assert!(anyway > 1000 && guessed > 500 && with > 3000, "{programs} programs: {anyway}, {guessed}, {with}");
}

/// A compute program made by hand, and what its reads are made with.
struct EarlyKit {
    k: Kit,
    h: Handles,
    v: Views,
    input: V,
    wave: V,
    barrier: V,
    /// The view the condition of [`EarlyKit::branch`] is read through (heap index 7).
    first: V,
}

impl EarlyKit {
    fn new() -> Self {
        let mut k = kit();
        let b = k.b;
        let h = handles(&mut k.m, b);
        let v = view_calls(&mut k.m, b, &h);
        let (i32t, void) = (k.m.int(32), k.m.void());
        let input = func(&mut k.m, "dx.op.loadInput.i32", i32t, vec![i32t, i32t], Some(Attr::ReadNone));
        let wave = func(&mut k.m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t, i32t], Some(Attr::NoUnwind));
        let barrier = func(&mut k.m, "dx.op.barrier", void, vec![i32t, i32t], Some(Attr::NoDuplicate));
        let seven = k.m.i32(7);
        let first = heap_view(&mut k.m, b, &v, seven, false);
        EarlyKit { k, h, v, input, wave, barrier, first }
    }

    fn i32(&mut self, x: u32) -> V {
        self.k.m.i32(x)
    }

    /// A value of each lane's own.
    fn lane(&mut self, b: usize, n: u32) -> V {
        let (x, y) = (self.i32(n), self.i32(0));
        self.k.m.call(b, self.input, vec![x, y])
    }

    /// Row `n` of the user data: one value for the group.
    fn row(&mut self, b: usize, n: u32) -> V {
        let (op, row) = (self.i32(59), self.i32(n));
        self.k.m.call(b, self.h.cb, vec![op, self.h.user, row])
    }

    /// `x` under the lowering's bound for a byte offset.
    fn bounded(&mut self, b: usize, x: V) -> V {
        let (op, most) = (self.i32(40), self.i32(0x7fff_ffc0));
        self.k.m.call(b, self.k.pure, vec![op, x, most])
    }

    fn view(&mut self, b: usize, index: V, own: bool) -> V {
        heap_view(&mut self.k.m, b, &self.v, index, own)
    }

    fn read(&mut self, b: usize, view: V, at: V) -> V {
        raw_read(&mut self.k.m, b, &self.v, view, at)
    }

    /// The texel `x` of `view`.
    fn texel(&mut self, b: usize, view: V, x: V) -> V {
        let (op, level) = (self.i32(66), self.i32(0));
        self.k.m.call(b, self.v.texel, vec![op, view, level, x])
    }

    /// Something that takes `x` and changes no buffer.
    fn show(&mut self, b: usize, x: V) {
        let zero = self.i32(0);
        self.k.m.call(b, self.v.texture_store, vec![zero, x]);
    }

    /// `if (first[0] != 0) { then } join`: the branch waits for a read.
    fn branch(&mut self) -> (usize, usize) {
        let (b, zero) = (self.k.b, self.i32(0));
        let (then, join) = (self.k.m.new_block(), self.k.m.new_block());
        let x = self.read(b, self.first, zero);
        let c = self.k.m.cmp(b, pred::NE, x, zero);
        self.k.m.terminate(b, Term::CondBr(c, then, join));
        self.k.m.terminate(then, Term::Br(join));
        self.k.m.terminate(join, Term::Ret);
        (then, join)
    }
}

/// `make` builds a program and gives one of its reads: whether that one goes up to the entry, for
/// each reach of the pass.
fn goes_up(make: impl Fn(&mut EarlyKit) -> V) -> [bool; 3] {
    EARLY_HOW.map(|how| {
        let mut e = EarlyKit::new();
        let v = make(&mut e);
        optimised(&mut e.k.m, how);
        holds(&e.k.m, e.k.b, v)
    })
}

/// [`goes_up`] of a read every lane of the entry makes anyway: the same for each reach.
fn goes_up_anyway(make: impl Fn(&mut EarlyKit) -> V) -> bool {
    let went = goes_up(make);
    assert!(went == [went[0]; 3], "{went:?}");
    went[0]
}

/// A read after a branch goes up above it, every lane there making it anyway; one in the branch
/// only where asked for; and none unless asked.
#[test]
fn early_reads_go_up_out_of_a_branch() {
    fn build() -> (EarlyKit, usize, usize, [V; 3]) {
        let mut e = EarlyKit::new();
        let (then, join) = e.branch();
        let (two, k16, k32, k36) = (e.i32(2), e.i32(16), e.i32(32), e.i32(36));
        let inside = e.view(then, two, false);
        let x = e.read(then, inside, k16);
        e.show(then, x);
        let after = e.view(join, two, false);
        let y = e.read(join, after, k32);
        let z = e.read(join, after, k36);
        let sum = e.k.m.bin(join, Bin::Add, y, z);
        e.show(join, sum);
        (e, then, join, [x, y, z])
    }
    for passes in [DEAD | FACTS, DEFAULT, ALL] {
        let (mut e, then, join, [x, y, z]) = build();
        optimised(&mut e.k.m, passes);
        assert!(holds(&e.k.m, then, x) && holds(&e.k.m, join, y) && holds(&e.k.m, join, z), "{passes}");
    }
    let counts = EARLY_HOW.map(|how| {
        let before = thread_early_done();
        let (mut e, then, _, [x, y, z]) = build();
        optimised(&mut e.k.m, how);
        let after = thread_early_done();
        let entry = &e.k.m.blocks[e.k.b].body;
        let at = |v: V| entry.iter().position(|&i| i == inst_id(v));
        // Side by side, in the order they were in: `coalesce_loads` makes one of such reads.
        assert!(at(y).is_some() && at(z) == at(y).map(|n| n + 1), "{how}: {entry:?}");
        assert_eq!(holds(&e.k.m, then, x), how == EARLY, "{how}: the read of the branch");
        let done: [u64; 4] = std::array::from_fn(|n| after[n] - before[n]);
        done
    });
    // Programs, reads made anyway, reads guessed, and what went with them: the two calls of the
    // handle the reads after the branch share, and those of the branch's own.
    assert_eq!(counts, [[1, 2, 0, 2], [1, 2, 1, 4], [1, 2, 1, 4]]);
    // With the usual passes, what came to one block from two is one value there: the handle.
    let (mut e, ..) = build();
    optimised(&mut e.k.m, DEFAULT | EARLY | EARLY_UNIFORM);
    let entry = &e.k.m.blocks[e.k.b].body;
    let of_heap = |i: u32| matches!(e.k.m.call_of(V::Inst(i)), Some(("dx.op.createHandleFromHeap", _)));
    assert_eq!(entry.iter().filter(|&&i| of_heap(i)).count(), 2, "the views 7 and 2: {entry:?}");
}

/// [`goes_up`] of a read that goes nowhere.
const NEVER: [bool; 3] = [false; 3];
/// [`goes_up`] of a read that is guessed, at one place for the whole group.
const GUESSED: [bool; 3] = [false, true, true];

/// Which places of a read that may not be made at all are harmless.
#[test]
fn early_reads_guess_no_place_that_could_do_harm() {
    // A read in the branch, through the view the entry reads, at the place `place` makes there.
    fn at(place: impl Fn(&mut EarlyKit, usize) -> V) -> [bool; 3] {
        goes_up(|e| {
            let (then, _) = e.branch();
            let at = place(e, then);
            let x = e.read(then, e.first, at);
            e.show(then, x);
            x
        })
    }
    // Byte `4 n`.
    fn dword(e: &mut EarlyKit, b: usize, n: V) -> V {
        let two = e.i32(2);
        e.k.m.bin(b, Bin::Shl, n, two)
    }
    assert_eq!(at(|e, _| e.i32(64)), GUESSED, "a place the code names");
    assert_eq!(at(|e, _| e.i32(66)), NEVER, "off the dwords");
    assert_eq!(at(|e, _| e.i32(0x7fff_ffd0)), NEVER, "past the bound");
    let of_a_row = at(|e, b| {
        let row = e.row(b, 3);
        let at = dword(e, b, row);
        e.bounded(b, at)
    });
    assert_eq!(of_a_row, GUESSED, "of a constant row");
    let unbounded = at(|e, b| {
        let row = e.row(b, 3);
        dword(e, b, row)
    });
    assert_eq!(unbounded, NEVER, "of a constant row, with no bound");
    let unaligned = at(|e, b| {
        let row = e.row(b, 3);
        e.bounded(b, row)
    });
    assert_eq!(unaligned, NEVER, "of a constant row, maybe off the dwords");
    let of_a_lane = at(|e, b| {
        let entry = e.k.b;
        let x = e.lane(entry, 3);
        let at = dword(e, b, x);
        e.bounded(b, at)
    });
    assert_eq!(of_a_lane, [false, false, true], "of each lane's own");
    // A word of the host's shifts is 0, 4, 8 or 12; one of its strides is anything.
    for (slot, want) in [(SLOT_SHIFTS, GUESSED), (SLOT_STRIDES, NEVER)] {
        let of_a_word = at(|e, b| {
            let (i32t, i8t, entry) = (e.k.m.int(32), e.k.m.int(8), e.k.b);
            let ret = e.k.m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
            let params = vec![i32t, i32t, i32t, i32t, i8t, i32t];
            let wide = func(&mut e.k.m, "dx.op.rawBufferLoad.wide", ret, params, Some(Attr::ReadOnly));
            let table = root_view(&mut e.k.m, entry, &e.h, u32::from(slot));
            let (op, zero, mask, align, k64) = (e.i32(139), e.i32(0), e.k.m.i8(1), e.i32(4), e.i32(64));
            let word = e.k.m.call(entry, wide, vec![op, table, zero, zero, mask, align]);
            let shift = e.k.m.extract(entry, word, 0);
            let sum = e.k.m.bin(b, Bin::Add, shift, k64);
            e.bounded(b, sum)
        });
        assert_eq!(of_a_word, want, "of a word of t{slot}");
    }
}

/// Which views: only one of a buffer in the heap that the same lane reads for certain.
#[test]
fn early_reads_guess_through_no_view_the_lane_may_not_read() {
    fn through(read_after: bool, root: bool) -> [bool; 3] {
        goes_up(|e| {
            let (then, join) = e.branch();
            let (four, k16, k32) = (e.i32(4), e.i32(16), e.i32(32));
            let view = if root { e.v.root } else { e.view(then, four, false) };
            let x = e.read(then, view, k16);
            e.show(then, x);
            if read_after {
                let view = if root { e.v.root } else { e.view(join, four, false) };
                let y = e.read(join, view, k32);
                e.show(join, y);
            }
            x
        })
    }
    assert_eq!(through(false, false), NEVER, "a view of the branch alone");
    assert_eq!(through(true, false), GUESSED, "a view read after the branch too");
    assert_eq!(through(true, true), NEVER, "a root view: nothing bounds it");
    let texel = goes_up(|e| {
        let (then, _) = e.branch();
        let three = e.i32(3);
        let x = e.texel(then, e.first, three);
        e.show(then, x);
        x
    });
    assert_eq!(texel, NEVER, "a texture's");
}

/// What may stand between a read and the place it goes up to.
#[test]
fn early_reads_pass_no_store_that_may_change_them() {
    #[derive(Debug, Clone, Copy)]
    enum Between {
        Nothing,
        TextureStore,
        BufferStore,
        Barrier,
    }
    // Whether a buffer read and a texture read pass `between`, in the branch above them; `stores`:
    // in a program that stores to a buffer after them.
    fn pass(between: Between, stores: bool) -> [bool; 2] {
        [false, true].map(|texture| {
            goes_up_anyway(|e| {
                let (then, join) = e.branch();
                let (zero, k32, k80, k9) = (e.i32(0), e.i32(32), e.i32(80), e.i32(9));
                match between {
                    Between::Nothing => {}
                    Between::TextureStore => e.show(then, zero),
                    Between::BufferStore => {
                        e.k.m.call(then, e.k.writes, vec![zero, zero]);
                    }
                    Between::Barrier => {
                        e.k.m.call(then, e.barrier, vec![k80, k9]);
                    }
                }
                let x = if texture { e.texel(join, e.first, k32) } else { e.read(join, e.first, k32) };
                if stores {
                    e.k.m.call(join, e.k.writes, vec![zero, x]);
                } else {
                    e.show(join, x);
                }
                x
            })
        })
    }
    for stores in [false, true] {
        assert_eq!(pass(Between::Nothing, stores), [true, true]);
        // A store to a texture changes no buffer.
        assert_eq!(pass(Between::TextureStore, stores), [true, false]);
        assert_eq!(pass(Between::BufferStore, stores), [false, false]);
        // A barrier may show what another thread stored, where the program stores.
        assert_eq!(pass(Between::Barrier, stores), [!stores, false]);
    }
}

/// Lanes that did not take a view take it now: its index must be marked, or one for the group.
#[test]
fn early_reads_leave_an_unmarked_view_of_each_lanes_own() {
    fn at(own: bool, lanes: bool) -> bool {
        goes_up_anyway(|e| {
            let entry = e.k.b;
            let x = if lanes { e.lane(entry, 2) } else { e.row(entry, 2) };
            let (three, k8) = (e.i32(3), e.i32(8));
            let index = e.k.m.bin(entry, Bin::And, x, three);
            let (_, join) = e.branch();
            let view = e.view(join, index, own);
            let x = e.read(join, view, k8);
            e.show(join, x);
            x
        })
    }
    assert!(!at(false, true) && at(true, true), "each lane's own");
    assert!(at(false, false) && at(true, false), "one for the group");
}

/// What the place of a read that goes up may be made of behind the branch.
#[test]
fn early_reads_take_up_no_division_lane_operation_float_or_join() {
    // A read after the branch, at the place `place` makes there of a value of the lane's own.
    fn of(place: impl Fn(&mut EarlyKit, usize, V) -> V) -> bool {
        goes_up_anyway(|e| {
            let entry = e.k.b;
            let x = e.lane(entry, 1);
            let (_, join) = e.branch();
            let at = place(e, join, x);
            let x = e.read(join, e.first, at);
            e.show(join, x);
            x
        })
    }
    let product = of(|e, b, x| {
        let k20 = e.i32(20);
        e.k.m.bin(b, Bin::Mul, x, k20)
    });
    let select = of(|e, b, x| {
        let (four, nine) = (e.i32(4), e.i32(9));
        let c = e.k.m.cmp(b, pred::SLT, x, nine);
        e.k.m.select(b, c, x, four)
    });
    let row = of(|e, b, _| e.row(b, 1));
    assert!(product && select && row, "{product} {select} {row}");
    let division = of(|e, b, x| {
        let three = e.i32(3);
        e.k.m.bin(b, Bin::UDiv, x, three)
    });
    let lane_operation = of(|e, b, x| {
        let op = e.i32(118);
        e.k.m.call(b, e.wave, vec![op, x])
    });
    let input = of(|e, b, _| e.lane(b, 4));
    let float = of(|e, b, x| {
        let (f32t, i32t) = (e.k.m.float(), e.k.m.int(32));
        let f = e.k.m.cast(b, Cast::Bitcast, x, f32t);
        let f = e.k.m.bin(b, Bin::Mul, f, f);
        e.k.m.cast(b, Cast::Bitcast, f, i32t)
    });
    assert!(!division && !lane_operation && !input && !float, "{division} {lane_operation} {input} {float}");
    let joined = goes_up_anyway(|e| {
        let (then, join) = e.branch();
        let (i32t, four, k8, entry) = (e.k.m.int(32), e.i32(4), e.i32(8), e.k.b);
        let at = e.k.m.phi(join, i32t);
        e.k.m.set_phi(at, vec![(four, entry), (k8, then)]);
        let x = e.read(join, e.first, at);
        e.show(join, x);
        x
    });
    assert!(!joined, "a join says which way the lane came");
}

/// In a loop: a read that a `continue` leaves out this time round is not one made anyway, though
/// every way out of the program passes it; one that is the same every time round leaves the
/// loop; and none goes into a loop it is not in.
#[test]
fn early_reads_know_what_a_round_of_a_loop_makes() {
    // `for (i = 0;; i++) { a = first[4 i]; if (a != 0) continue; x = first[place]; if (x != 0) break; }`,
    // then `first[4 i]` again: where x, a and that last read are.
    fn looped(how: u32, by_round: bool) -> [&'static str; 3] {
        let mut e = EarlyKit::new();
        let (i32t, entry) = (e.k.m.int(32), e.k.b);
        let (head, again) = (e.k.m.new_block(), e.k.m.new_block());
        let (body, exit) = (e.k.m.new_block(), e.k.m.new_block());
        assert_eq!([entry, head, again, body, exit], [0, 1, 2, 3, 4]);
        let (zero, one, two, k12, k64) = (e.i32(0), e.i32(1), e.i32(2), e.i32(12), e.i32(64));
        e.k.m.terminate(entry, Term::Br(head));
        let i = e.k.m.phi(head, i32t);
        let at = e.k.m.bin(head, Bin::Shl, i, two);
        let at = e.bounded(head, at);
        let a = e.read(head, e.first, at);
        let c = e.k.m.cmp(head, pred::NE, a, zero);
        e.k.m.terminate(head, Term::CondBr(c, again, body));
        let next = e.k.m.bin(again, Bin::Add, i, one);
        e.k.m.terminate(again, Term::Br(head));
        let place = if by_round {
            let further = e.k.m.bin(body, Bin::Add, at, k64);
            e.bounded(body, further)
        } else {
            k12
        };
        let x = e.read(body, e.first, place);
        let c = e.k.m.cmp(body, pred::NE, x, zero);
        let next_too = e.k.m.bin(body, Bin::Add, i, one);
        e.k.m.terminate(body, Term::CondBr(c, exit, head));
        e.k.m.set_phi(i, vec![(zero, entry), (next, again), (next_too, body)]);
        let last = e.read(exit, e.first, at);
        e.show(exit, last);
        e.show(exit, x);
        e.k.m.terminate(exit, Term::Ret);
        optimised(&mut e.k.m, how);
        [x, a, last].map(|v| {
            let b = (0..e.k.m.blocks.len()).find(|&b| holds(&e.k.m, b, v)).expect("in a block");
            ["entry", "head", "again", "body", "exit"][b]
        })
    }
    // At a place of the round's, only a guess goes to the head of the loop.
    let by_round = EARLY_HOW.map(|how| looped(how, true));
    assert_eq!(by_round, [["body", "head", "exit"], ["body", "head", "exit"], ["head", "head", "exit"]]);
    // At one place, it leaves the loop: every lane that comes to the loop makes it at least once.
    let one_place = EARLY_HOW.map(|how| looped(how, false));
    assert_eq!(one_place, [["entry", "head", "exit"]; 3]);
}

/// At most 64 dwords read early wait over a block (`early::HELD_MOST`): the first ones.
#[test]
fn early_reads_hold_a_bounded_number_of_dwords() {
    let mut e = EarlyKit::new();
    let (_, join) = e.branch();
    let reads: Vec<V> = (0..70u32)
        .map(|n| {
            let at = e.i32(256 + 4 * n);
            let x = e.read(join, e.first, at);
            e.show(join, x);
            x
        })
        .collect();
    optimised(&mut e.k.m, EARLY);
    let up: Vec<bool> = reads.iter().map(|&x| holds(&e.k.m, e.k.b, x)).collect();
    assert_eq!(up, (0..70).map(|n| n < 64).collect::<Vec<bool>>());
}

// ---- FAVELA (16/12, fa-vegetacao): the uniform cache of a folded mesh ----
// (`Module::cache_fold_uniforms`, `LARP_FOLD_CACHE_PROGRAMS`.) Random mesh programs of 128
// lanes as the lowering makes them (the table chain t252 -> t253 -> a view of the title's,
// lane and uniform branches, guarded divisions, the first lane's copy, vertex outputs), folded
// to 32 x 4 and then cached; every lane of the group run by an interpreter that holds the
// group's shared memory: block 0 of every lane first (the cache's words and its barrier),
// then each lane's passes. The outputs, the title's reads (in order) and any read of the
// shift table past its end must be the same as the fold's alone.

/// The calls and handles of a mesh program.
struct MeshFns {
    tid: V,
    counts: V,
    out: V,
    raw: V,
    cb: V,
    wave: V,
    bin: V,
    heap: V,
    annotate: V,
    props: V,
    user: V,
    t252: V,
    t253: V,
}

fn mesh_kit() -> (Kit, MeshFns) {
    let mut k = kit();
    let (i32t, void, i1t, i8t) = (k.m.int(32), k.m.void(), k.m.int(1), k.m.int(8));
    let b = k.b;
    let h = handles(&mut k.m, b);
    let tid = func(&mut k.m, "dx.op.flattenedThreadIdInGroup.i32", i32t, vec![i32t], Some(Attr::ReadNone));
    let counts = func(&mut k.m, "dx.op.setMeshOutputCounts", void, vec![i32t, i32t, i32t], Some(Attr::NoUnwind));
    let out = func(&mut k.m, "dx.op.storeVertexOutput.i32", void, vec![i32t; 6], Some(Attr::NoUnwind));
    let raw = func(&mut k.m, "dx.op.rawBufferLoad.i32", i32t, vec![i32t; 6], Some(Attr::ReadOnly));
    let wave = func(&mut k.m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t, i32t], Some(Attr::NoUnwind));
    let bin = func(&mut k.m, "dx.op.binary.i32", i32t, vec![i32t, i32t, i32t], Some(Attr::ReadNone));
    let bind_ty = k.m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
    let _ = i1t;
    let (space, srv, k217, k216, no) = (k.m.i32(ROOT_CBV_SPACE), k.m.i8(0), k.m.i32(217), k.m.i32(216), k.m.bool(false));
    let table = |m: &mut Module, slot: u32| {
        let s = m.i32(slot);
        let bind = m.aggregate(bind_ty, &[s, s, space, srv]);
        let made = m.call(b, h.binding, vec![k217, bind, s, no]);
        m.call(b, h.annotate, vec![k216, made, h.props])
    };
    let t252 = table(&mut k.m, u32::from(SLOT_TABLES));
    let t253 = table(&mut k.m, u32::from(SLOT_SHIFTS));
    let f = MeshFns { tid, counts, out, raw, cb: h.cb, wave, bin, heap: h.heap, annotate: h.annotate, props: h.props, user: h.user, t252, t253 };
    (k, f)
}

struct MeshGen {
    k: Kit,
    f: MeshFns,
    rng: u64,
    regs: Vec<V>,
    cur: usize,
    tid: V,
    rows: u32,
    /// Whether the code may write outputs (not ahead of counts declared later).
    outs: bool,
}

impl MeshGen {
    fn next(&mut self, n: u64) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) % n
    }
    fn reg(&mut self) -> V {
        let n = self.next(self.regs.len() as u64) as usize;
        self.regs[n]
    }
    fn value(&mut self) -> V {
        if self.next(4) == 0 {
            let k = [0u32, 1, 5, 31, 64, u32::MAX, 0x8000_0000, 0x7f_ffff][self.next(8) as usize];
            self.k.m.i32(k)
        } else {
            self.reg()
        }
    }
    fn set(&mut self, v: V) {
        let n = self.next(self.regs.len() as u64) as usize;
        self.regs[n] = v;
    }
    fn umin(&mut self, a: V, k: u32) -> V {
        let (op, kk) = (self.k.m.i32(40), self.k.m.i32(k));
        self.k.m.call(self.cur, self.f.bin, vec![op, a, kk])
    }
    fn raw(&mut self, h: V, at: V) -> V {
        let (op, z, one, four) = (self.k.m.i32(139), self.k.m.i32(0), self.k.m.i32(1), self.k.m.i32(4));
        self.k.m.call(self.cur, self.f.raw, vec![op, h, at, z, one, four])
    }
    fn branch(&mut self, c: V, depth: u32, else_too: bool) {
        let (t, e, j) = (self.k.m.new_block(), self.k.m.new_block(), self.k.m.new_block());
        self.k.m.terminate(self.cur, Term::CondBr(c, t, e));
        let saved = self.regs.clone();
        self.cur = t;
        self.code(depth);
        let (tr, tb) = (self.regs.clone(), self.cur);
        self.k.m.terminate(tb, Term::Br(j));
        self.regs = saved;
        self.cur = e;
        if else_too {
            self.code(depth);
        }
        let (er, eb) = (self.regs.clone(), self.cur);
        self.k.m.terminate(eb, Term::Br(j));
        self.cur = j;
        let i32t = self.k.m.int(32);
        for n in 0..self.regs.len() {
            self.regs[n] = if tr[n] == er[n] {
                tr[n]
            } else {
                let p = self.k.m.phi(j, i32t);
                self.k.m.set_phi(p, vec![(tr[n], tb), (er[n], eb)]);
                p
            };
        }
    }
    fn code(&mut self, depth: u32) {
        let n = 2 + self.next(6);
        for _ in 0..n {
            let b = self.cur;
            match self.next(14) {
                0..=2 => {
                    let ops = [Bin::Add, Bin::Sub, Bin::Mul, Bin::Xor, Bin::And, Bin::Or, Bin::Shl, Bin::LShr];
                    let op = ops[self.next(8) as usize];
                    let (x, mut y) = (self.value(), self.value());
                    if matches!(op, Bin::Shl | Bin::LShr) {
                        let k31 = self.k.m.i32(31);
                        y = self.k.m.bin(b, Bin::And, y, k31);
                    }
                    let v = self.k.m.bin(b, op, x, y);
                    self.set(v);
                }
                3 => {
                    let x = self.value();
                    let cap = [999_999, 2_097_151, 100][self.next(3) as usize];
                    let v = self.umin(x, cap);
                    self.set(v);
                }
                4 => {
                    // A table list's word: (x >> 5) << 2 of t252.
                    let x = self.value();
                    let (k5, k2) = (self.k.m.i32(5), self.k.m.i32(2));
                    let s = self.k.m.bin(b, Bin::LShr, x, k5);
                    let at = self.k.m.bin(b, Bin::Shl, s, k2);
                    let t = self.f.t252;
                    let v = self.raw(t, at);
                    self.set(v);
                }
                5 => {
                    // A shift: UMin(x, 2^21 - 1) << 2 of t253 (proven inside it).
                    let x = self.value();
                    let s = self.umin(x, 2_097_151);
                    let k2 = self.k.m.i32(2);
                    let at = self.k.m.bin(b, Bin::Shl, s, k2);
                    let t = self.f.t253;
                    let v = self.raw(t, at);
                    self.set(v);
                }
                6 => {
                    // t253 at an offset nothing bounds: never moved (a read past its end faults).
                    let x = self.value();
                    let t = self.f.t253;
                    let v = self.raw(t, x);
                    self.set(v);
                }
                7 => {
                    // A read through a view of the title's: never moved.
                    let (x, at) = (self.value(), self.value());
                    let idx = self.umin(x, 999_999);
                    let (k218, k216, no) = (self.k.m.i32(218), self.k.m.i32(216), self.k.m.bool(false));
                    let made = self.k.m.call(b, self.f.heap, vec![k218, idx, no, no]);
                    let h = self.k.m.call(b, self.f.annotate, vec![k216, made, self.f.props]);
                    let v = self.raw(h, at);
                    self.set(v);
                }
                8 => {
                    let x = self.value();
                    let op = self.k.m.i32(118);
                    let v = self.k.m.call(b, self.f.wave, vec![op, x]);
                    self.set(v);
                }
                9 => {
                    let (x, y, t, e) = (self.value(), self.value(), self.value(), self.value());
                    let p = [pred::EQ, pred::IULT, pred::SLT, pred::NE][self.next(4) as usize];
                    let c = self.k.m.cmp(b, p, x, y);
                    let v = self.k.m.select(b, c, t, e);
                    self.set(v);
                }
                10 => {
                    // A division by a register, behind `y != 0` (the interpreter panics on 0).
                    let (x, y) = (self.value(), self.reg());
                    let zero = self.k.m.i32(0);
                    let c = self.k.m.cmp(b, pred::NE, y, zero);
                    let (t, j) = (self.k.m.new_block(), self.k.m.new_block());
                    self.k.m.terminate(b, Term::CondBr(c, t, j));
                    let q = self.k.m.bin(t, Bin::UDiv, x, y);
                    self.k.m.terminate(t, Term::Br(j));
                    let i32t = self.k.m.int(32);
                    let p = self.k.m.phi(j, i32t);
                    self.k.m.set_phi(p, vec![(q, t), (zero, b)]);
                    self.cur = j;
                    self.set(p);
                }
                11 if self.outs => {
                    let x = self.value();
                    let (z, row) = (self.k.m.i32(0), self.k.m.i32(self.rows));
                    self.rows += 1;
                    let tid = self.tid;
                    self.k.m.call(b, self.f.out, vec![z, z, row, z, x, tid]);
                }
                12 if depth > 0 => {
                    // A branch on what the lane holds or on what every lane holds.
                    let (x, y) = (self.value(), self.value());
                    let p = [pred::IULT, pred::EQ, pred::SGT][self.next(3) as usize];
                    let c = self.k.m.cmp(b, p, x, y);
                    let both = self.next(2) == 0;
                    self.branch(c, depth - 1, both);
                }
                _ => {
                    let row = self.next(4) as u32;
                    let (k59, row) = (self.k.m.i32(59), self.k.m.i32(row));
                    let v = self.k.m.call(b, self.f.cb, vec![k59, self.f.user, row]);
                    self.set(v);
                }
            }
        }
    }
}

/// A mesh program of 128 lanes (not folded yet).
fn mesh_program(seed: u64) -> Module {
    let (k, f) = mesh_kit();
    let b = k.b;
    let mut g = MeshGen { k, f, rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, regs: Vec::new(), cur: b, tid: V::Const(0), rows: 0, outs: true };
    let (k168, k128, k96, k59) = (g.k.m.i32(168), g.k.m.i32(128), g.k.m.i32(96), g.k.m.i32(59));
    g.k.m.call(b, g.f.counts, vec![k168, k128, k128]);
    let tid = g.k.m.call(b, g.f.tid, vec![k96]);
    g.tid = tid;
    g.regs.push(tid);
    for r in 0..4u32 {
        let row = g.k.m.i32(r);
        let v = g.k.m.call(b, g.f.cb, vec![k59, g.f.user, row]);
        g.regs.push(v);
    }
    let three = g.k.m.i32(3);
    let t3 = g.k.m.bin(b, Bin::Mul, tid, three);
    g.regs.push(t3);
    g.code(3);
    g.code(2);
    for r in 0..g.regs.len() {
        let (z, row) = (g.k.m.i32(0), g.k.m.i32(1000 + r as u32));
        let (v, tid) = (g.regs[r], g.tid);
        g.k.m.call(g.cur, g.f.out, vec![z, z, row, z, v, tid]);
    }
    g.k.m.terminate(g.cur, Term::Ret);
    g.k.m
}

fn mesh_mix(seed: u64, a: u64, b: u64) -> u64 {
    let mut x = seed ^ a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.rotate_left(29);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (x ^ (x >> 27)) & 0xffff_ffff
}

/// Runs every lane of `lanes` of a folded (and maybe cached) mesh program: block 0 of each
/// lane in turn, sharing the group's memory, then each lane's passes to its return. Per lane,
/// the events: outputs, the title's reads, reads of t253 past its end ("fault").
fn run_mesh(m: &Module, lanes: &[u32], seed: u64) -> Vec<Vec<(String, Vec<u64>)>> {
    run_mesh_from(m, lanes, seed, true)
}

/// [`run_mesh`]; without `entry_first` each lane runs from the entry to its return in one go
/// (a program not folded, or one whose block 0 does not lead straight to the fold's loop:
/// neither holds shared memory).
fn run_mesh_from(m: &Module, lanes: &[u32], seed: u64, entry_first: bool) -> Vec<Vec<(String, Vec<u64>)>> {
    let shifts_end = u64::from(crate::emit::shader::SLOT_STRIDES_COUNT) * 4;
    let mut lds: HashMap<(u32, u64), u64> = HashMap::new();
    let mut vals: Vec<Vec<Option<u64>>> = vec![vec![None; m.insts.len()]; lanes.len()];
    let mut traces: Vec<Vec<(String, Vec<u64>)>> = vec![Vec::new(); lanes.len()];
    let mut place: Vec<(usize, usize)> = vec![(0, usize::MAX); lanes.len()];
    let eval = |vals: &[Option<u64>], v: V| -> u64 {
        match v {
            V::Inst(i) => vals[i as usize].expect("a value defined before its use"),
            V::Const(c) => match (&m.consts[c as usize].1, m.int_bits(m.consts[c as usize].0)) {
                (Const::Int(x), Some(bits)) => *x as u64 & mask(bits),
                (Const::Float(bits), _) => u64::from(*bits),
                _ => 0,
            },
            V::Global(g) => u64::from(g) << 32,
            V::Func(_) => panic!("a function as a value"),
        }
    };
    // Runs lane `n` from its place; with `only_entry`, stops at the end of block 0.
    let mut step = |n: usize, only_entry: bool, lds: &mut HashMap<(u32, u64), u64>| {
        let lane = u64::from(lanes[n]);
        let (mut b, mut from) = place[n];
        for _ in 0..40_000 {
            let blk = &m.blocks[b];
            let joined: Vec<(u32, u64)> = blk
                .phis
                .iter()
                .map(|&p| {
                    let Op::Phi(inc) = &m.insts[p as usize].op else { panic!() };
                    let v = inc.iter().find(|x| x.1 == from).expect("a value for the edge taken");
                    (p, eval(&vals[n], v.0))
                })
                .collect();
            for (p, x) in joined {
                vals[n][p as usize] = Some(x);
            }
            for &i in &blk.body {
                let inst = &m.insts[i as usize];
                let bits = m.int_bits(inst.ty);
                let r = match &inst.op {
                    Op::Bin(op, x, y) => {
                        let (x, y) = (eval(&vals[n], *x), eval(&vals[n], *y));
                        let bits = bits.expect("integer arithmetic");
                        let r = match op {
                            Bin::Add => x.wrapping_add(y),
                            Bin::Sub => x.wrapping_sub(y),
                            Bin::Mul => x.wrapping_mul(y),
                            Bin::And => x & y,
                            Bin::Or => x | y,
                            Bin::Xor => x ^ y,
                            Bin::Shl | Bin::LShr if y >= u64::from(bits) => panic!("a shift by {y}"),
                            Bin::Shl => x << y,
                            Bin::LShr => x >> y,
                            Bin::UDiv if y == 0 => panic!("a division by zero"),
                            Bin::UDiv => x / y,
                            _ => panic!("an operation the generator does not make"),
                        };
                        r & mask(bits)
                    }
                    Op::Cmp(p, x, y) => {
                        let wide = m.int_bits(m.type_of(*x)).expect("integer compare");
                        let (x, y) = (eval(&vals[n], *x), eval(&vals[n], *y));
                        let (sx, sy) = (signed(wide, x), signed(wide, y));
                        u64::from(match *p {
                            pred::EQ => x == y,
                            pred::NE => x != y,
                            pred::IULT => x < y,
                            pred::SLT => sx < sy,
                            pred::SGT => sx > sy,
                            _ => panic!("a compare the generator does not make"),
                        })
                    }
                    Op::Select(c, t, f) => {
                        if eval(&vals[n], *c) != 0 { eval(&vals[n], *t) } else { eval(&vals[n], *f) }
                    }
                    Op::Cast(op, x) => {
                        let x = eval(&vals[n], *x);
                        match op {
                            Cast::Bitcast | Cast::ZExt => x,
                            _ => panic!("a cast the generator does not make"),
                        }
                    }
                    Op::Gep(_, p, idx) => {
                        let p = eval(&vals[n], *p);
                        p + (eval(&vals[n], idx[1]) & 0xffff_ffff)
                    }
                    Op::Store(p, v) => {
                        let (p, v) = (eval(&vals[n], *p), eval(&vals[n], *v));
                        let key = ((p >> 32) as u32, p & 0xffff_ffff);
                        if let Some(&old) = lds.get(&key) {
                            assert_eq!(old, v, "lanes wrote different values to the same shared word");
                        }
                        lds.insert(key, v);
                        0
                    }
                    Op::Load(p) => {
                        let p = eval(&vals[n], *p);
                        *lds.get(&((p >> 32) as u32, p & 0xffff_ffff)).expect("a shared word read before it is written")
                    }
                    Op::Call(f, args) => {
                        let a: Vec<u64> = args.iter().map(|&v| eval(&vals[n], v)).collect();
                        let name = m.funcs[*f as usize].name.as_str();
                        match name {
                            "dx.op.flattenedThreadIdInGroup.i32" => lane,
                            "dx.op.binary.i32" => {
                                let (x, y) = (a[1] as u32, a[2] as u32);
                                u64::from(match a[0] {
                                    40 => x.min(y),
                                    39 => x.max(y),
                                    op => panic!("binary.i32 {op}"),
                                })
                            }
                            "dx.op.cbufferLoadLegacy.i32" => mesh_mix(seed, 59, a[2]),
                            "dx.op.createHandleFromBinding" => (1 << 40) | a[2],
                            "dx.op.createHandleFromHeap" => (2 << 40) | a[1],
                            "dx.op.annotateHandle" => a[1],
                            "dx.op.rawBufferLoad.i32" => {
                                let (h, at) = (a[1], a[2]);
                                match (h >> 40, h & 0xff_ffff_ffff) {
                                    (1, 252) => mesh_mix(seed, 252, at),
                                    (1, 253) => {
                                        if at + 4 > shifts_end {
                                            traces[n].push(("fault t253".into(), vec![at]));
                                            0
                                        } else {
                                            mesh_mix(seed, 253, at)
                                        }
                                    }
                                    (2, idx) => {
                                        traces[n].push(("title read".into(), vec![idx, at]));
                                        mesh_mix(seed, idx, at)
                                    }
                                    other => panic!("a read through {other:?}"),
                                }
                            }
                            // Every lane's own value: the cache moves this only of a value
                            // every lane holds alike.
                            "dx.op.waveReadLaneFirst.i32" => a[1],
                            "dx.op.setMeshOutputCounts" | "dx.op.storeVertexOutput.i32" => {
                                traces[n].push((name.to_owned(), a));
                                0
                            }
                            "dx.op.barrier" => 0,
                            _ => panic!("a call of {name} the generator does not make"),
                        }
                    }
                    _ => panic!("an instruction the generator does not make"),
                };
                vals[n][i as usize] = Some(r);
            }
            if only_entry && b == 0 {
                let Some(Term::Br(t)) = blk.term else { panic!("block 0 of a fold branches to its loop") };
                place[n] = (t, 0);
                return;
            }
            from = b;
            b = match blk.term.expect("a terminator") {
                Term::Ret => {
                    traces[n].push(("ret".into(), Vec::new()));
                    return;
                }
                Term::Br(t) => t,
                Term::CondBr(c, t, f) => {
                    if eval(&vals[n], c) != 0 { t } else { f }
                }
            };
        }
        traces[n].push(("still running".into(), Vec::new()));
    };
    if entry_first {
        for n in 0..lanes.len() {
            step(n, true, &mut lds);
        }
    }
    for n in 0..lanes.len() {
        step(n, false, &mut lds);
    }
    traces
}

/// The fold of a mesh program of 128 lanes; panics if it does not fold.
fn folded_mesh(seed: u64) -> Module {
    let mut m = mesh_program(seed);
    if let Err(e) = verify(&m) {
        panic!("seed {seed}: the generator made {e}");
    }
    let i32t = m.int(32);
    assert!(m.fold_mesh_wave32(4, i32t), "seed {seed}: the program does not fold");
    m
}

#[test]
fn the_uniform_cache_of_random_folded_meshes_changes_no_lane() {
    let lanes = [0u32, 3, 17, 31];
    let (mut cached, mut moved, mut reloads) = (0usize, 0u32, 0u32);
    for seed in 1..=500u64 {
        let plain = folded_mesh(seed);
        let mut m = folded_mesh(seed);
        let made = m.cache_fold_uniforms();
        if let Err(e) = verify(&m) {
            panic!("seed {seed}: {e}");
        }
        m.write();
        if let Some((_, c)) = made {
            cached += 1;
            moved += c.moved;
            reloads += c.reloads;
        }
        for s in [seed, seed ^ 0xdead_beef] {
            let want = run_mesh(&plain, &lanes, s);
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_mesh(&m, &lanes, s)))
                .unwrap_or_else(|_| panic!("seed {seed}/{s}: the cached program panicked"));
            assert_eq!(got, want, "seed {seed}/{s}");
        }
    }
    // The programs hold the chains the cache is for: it finds work in a good part of them (216 of
    // 500 at the first run; for the rest it declines, and they check that declining changes nothing).
    eprintln!("uniform cache: {cached} of 500 programs cached, {moved} values moved, {reloads} reads back");
    assert!(cached > 150 && moved > 2000 && reloads > 500, "{cached} cached, {moved} moved, {reloads} reads back");
}

/// One pass's table chain leaves the loop: the list word, its UMin and the shift read go to
/// block 0 and into shared memory; the title's read, its handle, the lane's value, the
/// division and the unbounded shift read stay; block 0 ends its words with one barrier.
#[test]
fn the_uniform_cache_moves_the_table_chain_and_leaves_the_rest() {
    let (mut k, f) = mesh_kit();
    let b0 = k.b;
    let i32t = k.m.int(32);
    let (k168, k128, k96, k59, k0, k1, k4, k5, k2, k139) =
        (k.m.i32(168), k.m.i32(128), k.m.i32(96), k.m.i32(59), k.m.i32(0), k.m.i32(1), k.m.i32(4), k.m.i32(5), k.m.i32(2), k.m.i32(139));
    k.m.call(b0, f.counts, vec![k168, k128, k128]);
    let tid = k.m.call(b0, f.tid, vec![k96]);
    let row = k.m.call(b0, f.cb, vec![k59, f.user, k0]);
    let body = k.m.new_block();
    k.m.terminate(b0, Term::Br(body));
    let s = k.m.bin(body, Bin::LShr, row, k5);
    let at = k.m.bin(body, Bin::Shl, s, k2);
    let word = k.m.call(body, f.raw, vec![k139, f.t252, at, k0, k1, k4]);
    let (k40, k999, k218, k216, no) = (k.m.i32(40), k.m.i32(999_999), k.m.i32(218), k.m.i32(216), k.m.bool(false));
    let idx = k.m.call(body, f.bin, vec![k40, word, k999]);
    let kslot = k.m.i32(2_097_151);
    let slot = k.m.call(body, f.bin, vec![k40, word, kslot]);
    let soff = k.m.bin(body, Bin::Shl, slot, k2);
    let shift = k.m.call(body, f.raw, vec![k139, f.t253, soff, k0, k1, k4]);
    let unbounded = k.m.call(body, f.raw, vec![k139, f.t253, word, k0, k1, k4]);
    let made = k.m.call(body, f.heap, vec![k218, idx, no, no]);
    let h = k.m.call(body, f.annotate, vec![k216, made, f.props]);
    let lane_at = k.m.bin(body, Bin::Add, tid, shift);
    let title = k.m.call(body, f.raw, vec![k139, h, lane_at, k0, k1, k4]);
    let div = k.m.bin(body, Bin::UDiv, row, k5);
    let sum = k.m.bin(body, Bin::Add, title, div);
    let sum = k.m.bin(body, Bin::Add, sum, unbounded);
    let extra: Vec<V> = (0..6u32).map(|n| { let kn = k.m.i32(n); k.m.bin(body, Bin::Xor, word, kn) }).collect();
    let mut acc = sum;
    for e in extra {
        acc = k.m.bin(body, Bin::Add, acc, e);
    }
    k.m.call(body, f.out, vec![k0, k0, k0, k0, acc, tid]);
    k.m.terminate(body, Term::Ret);
    let _ = i32t;
    let plain = { let mut p = Module::default(); std::mem::swap(&mut p, &mut k.m); p };
    let mut m = plain;
    let i32t = m.int(32);
    assert!(m.fold_mesh_wave32(4, i32t));
    let before = run_mesh(&m, &[0, 9, 31], 7);
    let (_, c) = m.cache_fold_uniforms().expect("the chain is cached");
    verify(&m).unwrap();
    m.write();
    assert_eq!(run_mesh(&m, &[0, 9, 31], 7), before);
    let in0 = |m: &Module, v: V| m.blocks[0].body.contains(&inst_id(v));
    for v in [s, at, word, idx, slot, soff, shift] {
        assert!(in0(&m, v), "{v:?} computed once, before the loop");
    }
    for v in [made, h, title, lane_at, div, unbounded] {
        assert!(!in0(&m, v), "{v:?} stays in the loop");
    }
    assert!(c.words >= 3 && c.reloads >= 3, "{c:?}");
    let barriers = m.blocks[0].body.iter().filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.barrier")).count();
    assert_eq!(barriers, 1);
}

/// Not a fold's loop, or too little to move: nothing changes.
#[test]
fn the_uniform_cache_leaves_what_is_no_fold_alone() {
    let mut k = kit();
    let b = k.b;
    let one = k.m.i32(1);
    let _ = k.m.call(b, k.pure, vec![one, one, one]);
    k.m.terminate(b, Term::Ret);
    assert!(k.m.cache_fold_uniforms().is_none());
}

// ---- FAVELA (17/12, kel-dobra): the wave-32 fold under the program's own counts ----
// (`Module::fold_mesh_wave32_with`, `LARP_MESH_COUNTS_FOLD`.) Random mesh programs of 128
// lanes that declare counts they compute, where every lane passes once: after code every lane
// holds alike (with branches on it), a branch whose sides make a count and a value of the
// lane's, and code of the lane's own (with branches on it). Not folded, every lane is run by
// the interpreter; folded, the lanes of the one wave. The fold must declare, once and ahead of
// every output, the counts lane 0 computes, and write what the 128 lanes wrote.

/// A mesh program of 128 lanes (not folded) that declares its own counts. With `by_lane` the
/// counts are computed from the lane's index, behind a branch on it (the program then means
/// the ones lane 0 computes); without, from what every lane holds alike, and the program
/// writes the counts out after declaring them (as the lowering's guards read them).
fn counted_mesh_program(seed: u64, by_lane: bool) -> Module {
    let (k, f) = mesh_kit();
    let b = k.b;
    let mut g = MeshGen { k, f, rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, regs: Vec::new(), cur: b, tid: V::Const(0), rows: 0, outs: false };
    let (k168, k96, k59, k118) = (g.k.m.i32(168), g.k.m.i32(96), g.k.m.i32(59), g.k.m.i32(118));
    let i32t = g.k.m.int(32);
    let tid = g.k.m.call(b, g.f.tid, vec![k96]);
    g.tid = tid;
    for r in 0..4u32 {
        let row = g.k.m.i32(r);
        let v = g.k.m.call(b, g.f.cb, vec![k59, g.f.user, row]);
        g.regs.push(v);
    }
    // What every lane holds alike, with branches on it and no output.
    g.code(2);
    // A branch whose sides make a count and a value of the lane's.
    let (x, y) = (g.reg(), g.reg());
    let at = g.cur;
    let (k64, k3, k7, k1) = (g.k.m.i32(64), g.k.m.i32(3), g.k.m.i32(7), g.k.m.i32(1));
    let c = if by_lane { g.k.m.cmp(at, pred::IULT, tid, k64) } else { g.k.m.cmp(at, pred::IULT, x, y) };
    let (t, e, j) = (g.k.m.new_block(), g.k.m.new_block(), g.k.m.new_block());
    g.k.m.terminate(at, Term::CondBr(c, t, e));
    let ut = g.k.m.bin(t, Bin::Add, x, k7);
    let lt = g.k.m.bin(t, Bin::Mul, tid, k3);
    let lt = g.k.m.bin(t, Bin::Add, lt, y);
    g.k.m.terminate(t, Term::Br(j));
    let ue = g.k.m.bin(e, Bin::Xor, y, k3);
    let le = g.k.m.bin(e, Bin::Add, tid, k1);
    g.k.m.terminate(e, Term::Br(j));
    let u = g.k.m.phi(j, i32t);
    g.k.m.set_phi(u, vec![(ut, t), (ue, e)]);
    let l = g.k.m.phi(j, i32t);
    g.k.m.set_phi(l, vec![(lt, t), (le, e)]);
    g.cur = j;
    let v_raw = if by_lane { g.k.m.bin(j, Bin::Add, u, l) } else { u };
    let p_src = g.reg();
    let p_raw = g.k.m.call(j, g.f.wave, vec![k118, p_src]);
    // The lane's own code, with branches on it, still with no output.
    g.regs.push(tid);
    g.regs.push(l);
    g.code(2);
    // The counts, within 128, where every lane passes once.
    let here = g.cur;
    let k128 = g.k.m.i32(128);
    let vc = g.umin(v_raw, 128);
    let below = g.k.m.cmp(here, pred::IULT, p_raw, k128);
    let pc = g.k.m.select(here, below, p_raw, k128);
    g.k.m.call(here, g.f.counts, vec![k168, vc, pc]);
    g.outs = true;
    if !by_lane {
        for (n, count) in [vc, pc].into_iter().enumerate() {
            let (z, row) = (g.k.m.i32(0), g.k.m.i32(900 + n as u32));
            g.k.m.call(here, g.f.out, vec![z, z, row, z, count, tid]);
        }
    }
    g.code(2);
    for r in 0..g.regs.len() {
        let (z, row) = (g.k.m.i32(0), g.k.m.i32(1000 + r as u32));
        let (v, tid) = (g.regs[r], g.tid);
        g.k.m.call(g.cur, g.f.out, vec![z, z, row, z, v, tid]);
    }
    g.k.m.terminate(g.cur, Term::Ret);
    g.k.m
}

const COUNTS_EVENT: &str = "dx.op.setMeshOutputCounts";
const OUTPUT_EVENT: &str = "dx.op.storeVertexOutput.i32";

/// The events `name` of a lane's trace, in order.
fn events_of(trace: &[(String, Vec<u64>)], name: &str) -> Vec<Vec<u64>> {
    trace.iter().filter(|e| e.0 == name).map(|e| e.1.clone()).collect()
}

/// A counted fold's lane against the program not folded: one call of the counts, ahead of
/// every output and of lane 0's values; the outputs of lanes `lane`, `lane + 32`, ... of the
/// program not folded, pass by pass; then the return. `plain_of(n)`: the trace of lane `n` of
/// the program not folded.
fn check_counted_lane<'t>(what: &str, lane: u32, got: &[(String, Vec<u64>)], plain_of: impl Fn(u32) -> &'t [(String, Vec<u64>)]) {
    let counts = events_of(got, COUNTS_EVENT);
    assert_eq!(counts, events_of(plain_of(0), COUNTS_EVENT), "{what}, lane {lane}: lane 0's counts, once");
    assert_eq!(counts.len(), 1, "{what}, lane {lane}");
    let first = |name: &str| got.iter().position(|e| e.0 == name);
    if let Some(out) = first(OUTPUT_EVENT) {
        assert!(first(COUNTS_EVENT).is_some_and(|c| c < out), "{what}, lane {lane}: the counts ahead of every output");
    }
    let want: Vec<Vec<u64>> = (0..4).flat_map(|pass| events_of(plain_of(lane + 32 * pass), OUTPUT_EVENT)).collect();
    assert_eq!(events_of(got, OUTPUT_EVENT), want, "{what}, lane {lane}: the outputs of its four passes");
    assert_eq!(got.last().map(|e| e.0.as_str()), Some("ret"), "{what}, lane {lane}");
}

#[test]
fn the_counted_fold_of_random_meshes_declares_lane_0s_counts_and_writes_what_the_lanes_wrote() {
    // The lanes of the wave that are run, and the lanes of the group they stand for.
    let wave = [0u32, 5, 31];
    let group: Vec<u32> = wave.iter().flat_map(|&l| (0..4).map(move |pass| l + 32 * pass)).collect();
    let mut prologues = 0usize;
    for seed in 1..=300u64 {
        for by_lane in [false, true] {
            let what = format!("seed {seed}, by lane {by_lane}");
            let plain = counted_mesh_program(seed, by_lane);
            if let Err(e) = verify(&plain) {
                panic!("{what}: the generator made {e}");
            }
            let mut m = counted_mesh_program(seed, by_lane);
            let i32t = m.int(32);
            // Without the switch the fold leaves such a program as it is.
            let before = m.write();
            assert!(!m.fold_mesh_wave32(4, i32t), "{what}: folded without the switch");
            assert_eq!(m.write(), before, "{what}: changed without the switch");
            assert!(m.fold_mesh_wave32_with(4, i32t, true), "{what}: the program does not fold");
            if let Err(e) = verify(&m) {
                panic!("{what}: {e}");
            }
            m.write();
            // (a prologue of more than block 0: block 0 does not lead straight to the loop)
            prologues += usize::from(!matches!(m.blocks[0].term, Some(Term::Br(h)) if m.blocks[h].phis.len() == 1));
            for s in [seed, seed ^ 0xdead_beef] {
                let want = run_mesh_from(&plain, &group, s, false);
                let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_mesh_from(&m, &wave, s, false)))
                    .unwrap_or_else(|_| panic!("{what}/{s}: the folded program panicked"));
                let plain_of = |n: u32| want[group.iter().position(|&g| g == n).expect("a lane that was run")].as_slice();
                if !by_lane {
                    for &n in &group {
                        assert_eq!(events_of(plain_of(n), COUNTS_EVENT), events_of(plain_of(0), COUNTS_EVENT), "{what}/{s}: every lane holds the counts alike");
                    }
                }
                for (n, &lane) in wave.iter().enumerate() {
                    check_counted_lane(&format!("{what}/{s}"), lane, &got[n], plain_of);
                }
            }
        }
    }
    // Every program has the branch ahead of its counts, so every fold has a prologue of blocks.
    assert_eq!(prologues, 600, "{prologues} of 600 folds with a prologue of more than block 0");
}

/// The counts computed from the lane's index in block 0, and read again by an output after
/// the call: the fold declares lane 0's and every pass reads those, while the lane's own
/// values stay the lane's.
#[test]
fn the_counted_fold_declares_lane_0s_counts_and_the_passes_read_them() {
    let (mut k, f) = mesh_kit();
    let b0 = k.b;
    let (k168, k96, k59, k0, k1, k40, k128) = (k.m.i32(168), k.m.i32(96), k.m.i32(59), k.m.i32(0), k.m.i32(1), k.m.i32(40), k.m.i32(128));
    let tid = k.m.call(b0, f.tid, vec![k96]);
    let row = k.m.call(b0, f.cb, vec![k59, f.user, k0]);
    let sum = k.m.bin(b0, Bin::Add, tid, row);
    let count = k.m.call(b0, f.bin, vec![k40, sum, k128]);
    k.m.call(b0, f.counts, vec![k168, count, count]);
    k.m.call(b0, f.out, vec![k0, k0, k0, k0, count, tid]);
    k.m.call(b0, f.out, vec![k0, k0, k1, k0, sum, tid]);
    k.m.terminate(b0, Term::Ret);
    let mut m = k.m;
    let i32t = m.int(32);
    assert!(m.fold_mesh_wave32_with(4, i32t, true));
    verify(&m).unwrap();
    m.write();
    // (block 0 is the whole prologue: the call is in it, the lane's sum is not)
    assert!(m.blocks[0].body.iter().any(|&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == COUNTS_EVENT)));
    assert!(!m.blocks[0].body.contains(&inst_id(sum)));
    let seed = 11u64;
    let cb = mesh_mix(seed, 59, 0);
    let declared = cb.min(128);
    let traces = run_mesh_from(&m, &[0, 9], seed, false);
    for (n, lane) in [0u64, 9].into_iter().enumerate() {
        assert_eq!(events_of(&traces[n], COUNTS_EVENT), vec![vec![168, declared, declared]], "lane {lane}");
        let want: Vec<Vec<u64>> = (0..4u64)
            .flat_map(|pass| {
                let flat = lane + 32 * pass;
                [vec![0, 0, 0, 0, declared, flat], vec![0, 0, 1, 0, (flat + cb) & 0xffff_ffff, flat]]
            })
            .collect();
        assert_eq!(events_of(&traces[n], OUTPUT_EVENT), want, "lane {lane}");
    }
}

/// Counts a thread may not come to (behind a branch, a way around them to the return) and
/// counts on a cycle are refused, the program left as it was.
#[test]
fn the_counted_fold_refuses_counts_not_every_thread_passes_once() {
    // Behind a branch on the lane.
    let (mut k, f) = mesh_kit();
    let b0 = k.b;
    let (k168, k96, k59, k0, k64) = (k.m.i32(168), k.m.i32(96), k.m.i32(59), k.m.i32(0), k.m.i32(64));
    let tid = k.m.call(b0, f.tid, vec![k96]);
    let row = k.m.call(b0, f.cb, vec![k59, f.user, k0]);
    let c = k.m.cmp(b0, pred::IULT, tid, k64);
    let (t, j) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(b0, Term::CondBr(c, t, j));
    k.m.call(t, f.counts, vec![k168, row, row]);
    k.m.terminate(t, Term::Br(j));
    k.m.call(j, f.out, vec![k0, k0, k0, k0, row, tid]);
    k.m.terminate(j, Term::Ret);
    let mut m = k.m;
    verify(&m).unwrap();
    let i32t = m.int(32);
    let before = m.write();
    assert!(!m.fold_mesh_wave32_with(4, i32t, true), "counts behind a branch");
    assert_eq!(m.write(), before);

    // In a loop.
    let (mut k, f) = mesh_kit();
    let b0 = k.b;
    let (k168, k96, k59, k0, k1, k2) = (k.m.i32(168), k.m.i32(96), k.m.i32(59), k.m.i32(0), k.m.i32(1), k.m.i32(2));
    let i32t = k.m.int(32);
    let tid = k.m.call(b0, f.tid, vec![k96]);
    let row = k.m.call(b0, f.cb, vec![k59, f.user, k0]);
    let (l, x) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(b0, Term::Br(l));
    let i = k.m.phi(l, i32t);
    k.m.call(l, f.counts, vec![k168, row, row]);
    k.m.call(l, f.out, vec![k0, k0, k0, k0, i, tid]);
    let next = k.m.bin(l, Bin::Add, i, k1);
    k.m.set_phi(i, vec![(k0, b0), (next, l)]);
    let again = k.m.cmp(l, pred::IULT, next, k2);
    k.m.terminate(l, Term::CondBr(again, l, x));
    k.m.terminate(x, Term::Ret);
    let mut m = k.m;
    verify(&m).unwrap();
    let before = m.write();
    assert!(!m.fold_mesh_wave32_with(4, i32t, true), "counts in a loop");
    assert_eq!(m.write(), before);
}

/// A program whose counts are constants in block 0 folds the same with the switch and
/// without it, byte for byte.
#[test]
fn the_counted_fold_leaves_the_fold_of_constant_counts_as_it_was() {
    for seed in 1..=60u64 {
        let (mut plain, mut counted) = (mesh_program(seed), mesh_program(seed));
        let i32t = plain.int(32);
        assert!(plain.fold_mesh_wave32(4, i32t), "seed {seed}");
        let i32t = counted.int(32);
        assert!(counted.fold_mesh_wave32_with(4, i32t, true), "seed {seed}");
        assert_eq!(plain.write(), counted.write(), "seed {seed}");
    }
}

/// Whether instruction `i` stands in a block the loop of passes goes round.
fn in_the_loop(m: &Module, i: u32) -> bool {
    let b = (0..m.blocks.len()).find(|&b| m.blocks[b].body.contains(&i)).expect("a block's");
    let (mut seen, mut work) = (vec![false; m.blocks.len()], vec![b]);
    while let Some(x) = work.pop() {
        for &s in successors(m.blocks[x].term).iter() {
            if s == b {
                return true;
            }
            if !seen[s] {
                seen[s] = true;
                work.push(s);
            }
        }
    }
    false
}

/// `LARP_MESH_COUNTS_FOLD=lean` (FAVELA 22/12, s27-placa15): the random programs of the
/// counted fold, folded lean, write what the lanes of the passes within the counts wrote and
/// nothing of the others (the lowering's guards leave those nothing to write), none where a
/// count is 0; the counts are declared once either way.
#[test]
fn the_lean_fold_of_random_meshes_runs_the_passes_of_the_counts_and_no_other() {
    let wave = [0u32, 5, 31];
    let group: Vec<u32> = wave.iter().flat_map(|&l| (0..4).map(move |pass| l + 32 * pass)).collect();
    let mut seen = [0usize; 5];
    let mut left = 0usize;
    for seed in 1..=300u64 {
        for by_lane in [false, true] {
            let what = format!("seed {seed}, by lane {by_lane}");
            let plain = counted_mesh_program(seed, by_lane);
            let (mut full, mut m) = (counted_mesh_program(seed, by_lane), counted_mesh_program(seed, by_lane));
            let i32t = full.int(32);
            assert!(full.fold_mesh_wave32_with(4, i32t, true), "{what}");
            let i32t = m.int(32);
            assert!(m.fold_mesh_wave32_how(4, i32t, true, true), "{what}: the program does not fold lean");
            if let Err(e) = verify(&m) {
                panic!("{what}: {e}");
            }
            m.write();
            let looped = |m: &Module| {
                let ids: Vec<u32> = (0..m.blocks.len()).flat_map(|b| m.blocks[b].body.clone()).collect();
                ids.into_iter().filter(|&i| matches!(m.insts[i as usize].op, Op::Call(..)) && in_the_loop(m, i)).count()
            };
            let (before, after) = (looped(&full), looped(&m));
            assert!(after <= before, "{what}: {after} calls in the loop, {before} in the full fold's");
            left += usize::from(after < before);
            for s in [seed, seed ^ 0xdead_beef, seed.wrapping_mul(77)] {
                let want = run_mesh_from(&plain, &group, s, false);
                let got = run_mesh_from(&m, &wave, s, false);
                let plain_of = |n: u32| want[group.iter().position(|&g| g == n).expect("a lane that was run")].as_slice();
                let counts = events_of(plain_of(0), COUNTS_EVENT);
                let (v, p) = (counts[0][1], counts[0][2]);
                let turns = if v == 0 || p == 0 { 0 } else { v.max(p).div_ceil(32).min(4) as u32 };
                seen[turns as usize] += 1;
                for (n, &lane) in wave.iter().enumerate() {
                    let what = format!("{what}/{s}, lane {lane}, {v} vertices, {p} primitives");
                    assert_eq!(events_of(&got[n], COUNTS_EVENT), counts, "{what}: the counts, once");
                    let outs: Vec<Vec<u64>> = (0..turns).flat_map(|pass| events_of(plain_of(lane + 32 * pass), OUTPUT_EVENT)).collect();
                    assert_eq!(events_of(&got[n], OUTPUT_EVENT), outs, "{what}: the outputs of its {turns} passes");
                    assert_eq!(got[n].last().map(|e| e.0.as_str()), Some("ret"), "{what}");
                }
            }
        }
    }
    println!("passes run (0 to 4): {seen:?}; {left} of 600 programs with fewer calls in the loop");
    assert!(seen[0] > 0 && seen[4] > 0, "{seen:?}");
    assert!(left > 300, "{left}");
}

/// The passes at the edges of a count, and the reads of the record: out of the loop.
#[test]
fn the_lean_fold_stops_at_the_last_pass_and_reads_the_record_once() {
    for (v, p, turns) in [(0u32, 0u32, 0u64), (0, 9, 0), (9, 0, 0), (1, 1, 1), (32, 32, 1), (33, 2, 2), (2, 33, 2), (64, 64, 2), (65, 1, 3), (96, 96, 3), (97, 3, 4), (128, 128, 4)] {
        let (mut k, f) = mesh_kit();
        let b0 = k.b;
        let (k168, k96, k139, k0, k1, k4) = (k.m.i32(168), k.m.i32(96), k.m.i32(139), k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let tid = k.m.call(b0, f.tid, vec![k96]);
        // The record's two reads, the second at the first's word; neither makes a count.
        let first = k.m.call(b0, f.raw, vec![k139, f.t252, k0, k0, k1, k4]);
        let k3 = k.m.i32(3);
        let at = k.m.bin(b0, Bin::And, first, k3);
        let record = k.m.call(b0, f.raw, vec![k139, f.t252, at, k0, k1, k4]);
        // (counts the fold cannot tell are constants)
        let nil = k.m.bin(b0, Bin::Xor, record, record);
        let (kv, kp) = (k.m.i32(v), k.m.i32(p));
        let (vc, pc) = (k.m.bin(b0, Bin::Add, nil, kv), k.m.bin(b0, Bin::Add, nil, kp));
        k.m.call(b0, f.counts, vec![k168, vc, pc]);
        // A read of the lane's own stays in the loop.
        let own = k.m.call(b0, f.raw, vec![k139, f.t252, tid, k0, k1, k4]);
        k.m.call(b0, f.out, vec![k0, k0, k0, k0, record, tid]);
        k.m.call(b0, f.out, vec![k0, k0, k1, k0, own, tid]);
        k.m.terminate(b0, Term::Ret);
        let mut m = k.m;
        let i32t = m.int(32);
        assert!(m.fold_mesh_wave32_how(4, i32t, true, true));
        verify(&m).unwrap();
        m.write();
        let reads: Vec<u32> = (0..m.blocks.len())
            .flat_map(|b| m.blocks[b].body.clone())
            .filter(|&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.rawBufferLoad.i32"))
            .collect();
        assert_eq!(reads.len(), 3, "{v}/{p}: no read twice");
        assert_eq!(reads.iter().filter(|&&i| in_the_loop(&m, i)).count(), 1, "{v}/{p}: only the lane's own read in the loop");
        for (n, trace) in run_mesh_from(&m, &[0, 31], 5, false).iter().enumerate() {
            let lane = [0u64, 31][n];
            let lanes: Vec<u64> = events_of(trace, OUTPUT_EVENT).iter().map(|e| e[5]).collect();
            let want: Vec<u64> = (0..turns).flat_map(|t| [lane + 32 * t; 2]).collect();
            assert_eq!(lanes, want, "{v} vertices, {p} primitives, lane {lane}");
        }
    }
}
