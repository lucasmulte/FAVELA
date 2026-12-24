//! Tests of what the fold's passes share ([`super`]): programs of every shape, and the title's
//! own, folded, run on the jam's model of a host wave as they are and with what every pass
//! computes alike made once ahead of the passes. The outputs must be the same, and nothing may be
//! read (nor divided) that the program as it was does not. Not among `crate::sources()`: editing a
//! test keeps the kept translations.

use std::collections::BTreeMap;

use super::super::jam::{
    self,
    jam_tests::{Gen, program, run, same, take_nothing},
};
use super::*;
use crate::emit::validator::Validator;

/// `dx.op` code of the counts.
const COUNTS: i64 = 168;

/// `m`, a program of `threads` lanes, folded, and without what nothing uses.
fn folded(m: &Module, threads: u32) -> Option<Module> {
    let mut fold = m.clone();
    let i32t = fold.int(32);
    fold.fold_mesh_wave32(threads / 32, i32t).then(|| {
        fold.optimise(opt::DEAD);
        fold
    })
}

/// What the folded program `fold` does with what its passes compute alike made once, a pass
/// holding `most` registers: the same as without, for `seeds` of made-up memory, with no read of
/// its own nor (but for those both ahead and in the passes) one more. The report and the program,
/// or why it was refused.
fn check(name: &str, fold: &Module, most: u32, seeds: &[u64]) -> Result<(Once, Module), Why> {
    let mut once = fold.clone();
    let done = match once.fold_once(most) {
        Ok(done) => done,
        Err(why) => {
            assert_eq!(once.write(), fold.write(), "{name}: refused, and not what it was");
            return Err(why);
        }
    };
    if let Err(e) = once.well_formed() {
        panic!("{name}: {e}");
    }
    assert_eq!(take_nothing(&once), 0, "{name}: it computes with a value nothing gave");
    once.write();
    assert!(done.left < done.reads && done.held[1] <= most.max(done.held[0]), "{name}: {done:?}");
    let twice = u64::from((done.ahead + done.left).saturating_sub(done.reads));
    for &seed in seeds {
        let Some(want) = run(fold, 32, seed) else { continue };
        let got = run(&once, 32, seed).unwrap_or_else(|| panic!("{name}/{seed}: it does not end"));
        if let Err(e) = same(&want, &got) {
            panic!("{name}/{seed}: {e}");
        }
        assert!(got.reads <= want.reads + twice, "{name}/{seed}: {} reads, {} as it was; {done:?}", got.reads, want.reads);
    }
    Ok((done, once))
}

// ---- programs ----

/// `code` in a place of its own behind the outcome `side` of `c`.
fn behind(g: &mut Gen, c: V, side: bool, code: impl FnOnce(&mut Gen)) {
    let (regs, views) = (g.regs.clone(), g.views.len());
    let (t, j) = (g.m.new_block(), g.join());
    if side { g.split(c, t, j) } else { g.split(c, j, t) }
    g.enter(t, &regs);
    code(g);
    g.views.truncate(views);
    g.goto(j);
    g.enter(j, &regs);
}

/// Reads one behind the other at places every lane has, as the title's lists, shifts and matrices
/// are read; what they give goes to the registers. Some stand behind a test every lane decides
/// alike.
fn shared(g: &mut Gen) {
    let r = g.next(4) as u32;
    let mut at = g.row(r);
    for _ in 0..1 + g.next(5) {
        let view = if g.next(3) == 0 { g.f.user } else { g.view(at) };
        if g.next(2) == 0 {
            g.views.push(view);
        }
        at = g.read(view, at);
        match g.next(6) {
            0 | 1 => g.set(at),
            2 => at = g.first(at),
            3 => {
                let (k3, k) = (g.m.i32(3), g.next(4) as u32);
                let k = g.m.i32(k);
                let low = g.m.bin(g.cur, Bin::And, at, k3);
                let c = g.m.cmp(g.cur, pred::IULT, low, k);
                let side = g.next(2) == 0;
                behind(g, c, side, |g| {
                    let user = g.f.user;
                    let v = g.read(user, at);
                    g.set(v);
                });
            }
            _ => {}
        }
    }
    g.set(at);
}

/// A program of the title's shape: what its vertices and its primitives need, each behind a test
/// of the lane's index, nearly always against a number every lane has.
fn behind_its_counts(seed: u64, threads: u32) -> Module {
    let mut g = Gen::new(seed, threads, seed % 3);
    for _ in 0..2 {
        let r = g.next(4) as u32;
        let n = g.row(r);
        let (b, tid) = (g.cur, g.tid);
        let (c, side) = match g.next(6) {
            0 | 1 => (g.m.cmp(b, pred::IULT, tid, n), true),
            2 => (g.m.cmp(b, pred::IUGE, tid, n), false),
            3 => {
                let k = g.m.i32(threads / 2);
                let (c, d) = (g.m.cmp(b, pred::IUGT, n, tid), g.m.cmp(b, pred::IULE, tid, k));
                (g.m.bin(b, Bin::And, c, d), true)
            }
            4 => {
                let (yes, c) = (g.m.bool(true), g.m.cmp(b, pred::IULT, tid, n));
                (g.m.bin(b, Bin::Xor, c, yes), false)
            }
            // (one that says nothing of thread 0: what is behind it stays)
            _ => (g.cond(), true),
        };
        behind(&mut g, c, side, |g| {
            shared(g);
            g.inside(false, 2);
        });
    }
    g.finish()
}

/// `chain` reads one behind the other at places every lane has, then one at the lane's own place;
/// the sum goes to the only register.
fn chain(g: &mut Gen, chain: u32) {
    let (user, tid) = (g.f.user, g.tid);
    let mut at = g.row(2);
    for _ in 0..chain {
        at = g.read(user, at);
    }
    let own = g.read(user, tid);
    let v = g.m.bin(g.cur, Bin::Add, at, own);
    g.regs[0] = v;
}

/// A program of 128 lanes with one register, and a number every lane has.
fn plain(seed: u64) -> (Gen, V) {
    let mut g = Gen::new(seed, 128, 0);
    let n = g.row(1);
    g.regs = vec![g.tid];
    (g, n)
}

// ---- the tests ----

#[test]
fn random_programs_leave_the_same_outputs_with_what_their_passes_share_made_once() {
    let mut refused: BTreeMap<Why, u32> = BTreeMap::new();
    let (mut taken, mut jammed, mut again) = (0, 0, 0);
    let mut total = Once::default();
    let programs: u64 = std::env::var("LARP_TEST_ONCE_PROGRAMS").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
    for seed in 1..=programs {
        let threads = [128, 96, 64, 128][(seed % 4) as usize];
        let m = if seed % 6 == 0 { program(seed, threads) } else { behind_its_counts(seed, threads) };
        // (two lanes to a thread, some of them)
        let (mut two, mut carries) = (m.clone(), threads);
        if threads == 128 && seed % 3 == 0 && two.jam_mesh_lanes(threads, false).is_ok() {
            carries = 64;
            jammed += 1;
        }
        let Some(fold) = folded(&two, carries) else { continue };
        // (as many registers as it takes, the usual, none to four more than a pass holds as it is)
        let few = || fold.clone().fold_once(10_000).map_or(1, |done| done.held[0] + (seed % 5) as u32);
        let most = [10_000, REGISTERS][..].get((seed / 7 % 3) as usize).copied().unwrap_or_else(few);
        let seeds = [seed, seed ^ 0xdead_beef, !seed];
        match check(&format!("seed {seed}"), &fold, most, &seeds) {
            Ok((done, once)) => {
                taken += 1;
                total.reads += done.reads;
                total.left += done.left;
                total.ahead += done.ahead;
                total.kept += done.kept;
                again += u32::from(done.ahead + done.left > done.reads);
                if let (Some(want), Some(got)) = (run(&m, threads, seed), run(&once, 32, seed))
                    && let Err(e) = same(&want, &got)
                {
                    panic!("seed {seed}: against the program as it is: {e}");
                }
            }
            Err(why) => *refused.entry(why).or_default() += 1,
        }
    }
    eprintln!("fold once: {taken} of {programs} programs ({jammed} jammed first, {again} read some twice), {total:?}; refused: {refused:?}");
    // (the least that says the test tests something: what it proves is that the outputs are the same)
    assert!(taken > 60 && jammed > 5, "{taken} of {programs} programs, {jammed} jammed: {refused:?}");
    assert!(refused.keys().all(|&why| why == LITTLE), "{refused:?}");
    assert!(total.reads - total.left > 240 && again > 0, "{again} read some twice, {total:?}");
}

/// `LARP_EARLY_READS_MESH`: a program whose reads were taken up out of the branches that hold them
/// back, to each reach, leaves what it leaves as it is: before the fold, folded, and folded with
/// what its passes share made once. To the first reach it reads nothing of its own.
#[test]
fn reads_taken_up_ahead_of_the_fold_leave_the_same_outputs_once_for_all_passes_too() {
    use crate::emit::bitcode::opt::{EARLY, EARLY_LANES, EARLY_UNIFORM};
    let (mut changed, mut folds, mut taken, mut long) = (0u32, 0u32, 0u32, 0u32);
    for seed in 1..=240u64 {
        let threads = [128, 96, 64, 128][(seed % 4) as usize];
        let m = if seed % 6 == 0 { program(seed, threads) } else { behind_its_counts(seed, threads) };
        let Some(want) = run(&m, threads, seed) else { continue };
        // (folded, one wave makes every pass: it may run out of steps where the group as it comes
        // did not, but then without its reads taken up too)
        let ends = folded(&m, threads).is_some_and(|fold| run(&fold, 32, seed).is_some());
        for how in [EARLY, EARLY | EARLY_UNIFORM, EARLY | EARLY_UNIFORM | EARLY_LANES] {
            let mut early = m.clone();
            early.optimise(how);
            if early.write() == m.write() {
                continue;
            }
            changed += 1;
            if let Err(e) = early.well_formed() {
                panic!("seed {seed}, {how}: {e}");
            }
            let fold = folded(&early, threads);
            let once = fold.clone().and_then(|mut m| m.fold_once(REGISTERS).is_ok().then_some(m));
            folds += u32::from(fold.is_some());
            taken += u32::from(once.is_some());
            for (what, m, lanes) in [("as it is", Some(early), threads), ("folded", fold, 32), ("once", once, 32)] {
                let Some(m) = m else { continue };
                let Some(mut got) = run(&m, lanes, seed) else {
                    assert!(lanes == 32 && !ends, "seed {seed}, {how}, {what}: it does not end");
                    long += 1;
                    continue;
                };
                if how != EARLY {
                    // (what it guesses is harmless: `early_reads_leave_what_random_programs_store`)
                    got.touched.clear();
                }
                if let Err(e) = same(&want, &got) {
                    panic!("seed {seed}, {how}, {what}: {e}");
                }
            }
        }
    }
    eprintln!(
        "early reads ahead of the fold: {changed} programs changed, {folds} folded, {taken} with what their passes share made once; \
         {long} runs too long as they were"
    );
    assert!(changed > 10 && folds > 5 && taken > 0, "{changed} changed, {folds} folded, {taken} once");
}

/// The comparison notices what the rewrite must not do.
#[test]
fn a_broken_rewrite_is_noticed() {
    for how in [1, 2, 3] {
        let (mut noticed, mut made) = (0, 0);
        for seed in 1..=300u64 {
            let Some(fold) = folded(&behind_its_counts(seed, 128), 128) else { continue };
            let mut once = fold.clone();
            BROKEN.set(how);
            let done = once.fold_once(REGISTERS);
            BROKEN.set(0);
            if done.is_err() {
                continue;
            }
            made += 1;
            let Some(want) = run(&fold, 32, seed) else { continue };
            noticed += u32::from(run(&once, 32, seed).is_none_or(|got| same(&want, &got).is_err()));
        }
        assert!(noticed > 0, "broken way {how}: {noticed} programs of {made} told apart");
    }
}

/// Five reads that every pass makes alike and one of the lane's own, behind `index < n`: the five
/// are made once if any pass has work, and none if none has.
#[test]
fn what_every_pass_reads_alike_is_read_once() {
    let (mut g, n) = plain(3);
    let c = g.m.cmp(g.cur, pred::IULT, g.tid, n);
    behind(&mut g, c, true, |g| chain(g, 5));
    let fold = folded(&g.finish(), 128).expect("it folds");
    let (done, once) = check("a chain", &fold, REGISTERS, &[]).expect("a chain behind the count");
    assert_eq!((done.reads, done.left, done.ahead, done.kept), (6, 1, 5, 1), "{done:?}");
    let mut seen = [0; 5];
    for seed in 1..=60 {
        let (was, now) = (run(&fold, 32, seed).unwrap(), run(&once, 32, seed).unwrap());
        same(&was, &now).unwrap();
        let passes = was.reads / 6;
        assert_eq!(now.reads, if passes == 0 { 0 } else { 5 + passes }, "seed {seed}, {passes} passes with work");
        // (the clock: the chain is waited for once)
        assert!(passes < 2 || now.time < was.time, "seed {seed}: {} against {}", now.time, was.time);
        seen[passes as usize] += 1;
    }
    assert!(seen[0] > 0 && seen[1] > 0 && seen[4] > 0, "groups by their passes with work: {seen:?}");
}

/// Behind a test that does not say that thread 0 goes there when any lane does, the same reads
/// stay in the passes.
#[test]
fn what_thread_0_may_not_read_stays_in_the_passes() {
    for way in 0..4 {
        let (mut g, n) = plain(5);
        let (b, tid) = (g.cur, g.tid);
        let (k0, k1, k5) = (g.m.i32(0), g.m.i32(1), g.m.i32(5));
        let c = match way {
            // odd lanes
            0 => {
                let odd = g.m.bin(b, Bin::And, tid, k1);
                g.m.cmp(b, pred::NE, odd, k0)
            }
            // lanes past the count
            1 => g.m.cmp(b, pred::IUGE, tid, n),
            2 => g.m.cmp(b, pred::IULT, n, tid),
            // a number that is not thread 0's least
            _ => {
                let mixed = g.m.bin(b, Bin::Xor, tid, k5);
                g.m.cmp(b, pred::IULT, mixed, n)
            }
        };
        behind(&mut g, c, true, |g| chain(g, 5));
        let fold = folded(&g.finish(), 128).expect("it folds");
        assert_eq!(check("not thread 0's", &fold, REGISTERS, &[1, 2]).map(|x| x.0), Err(LITTLE), "way {way}");
        // (and behind the other side of the counts' tests, where thread 0 does go, they leave)
        let (mut g, n) = plain(5);
        let c = match way {
            1 => g.m.cmp(g.cur, pred::IUGE, g.tid, n),
            2 => g.m.cmp(g.cur, pred::IULE, n, g.tid),
            _ => continue,
        };
        behind(&mut g, c, false, |g| chain(g, 5));
        let fold = folded(&g.finish(), 128).expect("it folds");
        let (done, _) = check("the other side", &fold, REGISTERS, &[1, 2, 3, 4]).expect("thread 0 goes there first");
        assert_eq!((done.left, done.ahead), (1, 5), "way {way}: {done:?}");
    }
}

/// The first lane's copy of what every lane has is that: no wave operation is left.
#[test]
fn a_first_lane_read_of_what_every_lane_has_is_that_value() {
    let (mut g, n) = plain(7);
    let c = g.m.cmp(g.cur, pred::IULT, g.tid, n);
    behind(&mut g, c, true, |g| {
        let (user, tid) = (g.f.user, g.tid);
        let mut at = g.row(2);
        for _ in 0..5 {
            at = g.read(user, at);
            at = g.first(at);
        }
        let own = g.read(user, tid);
        g.regs[0] = g.m.bin(g.cur, Bin::Add, at, own);
    });
    let fold = folded(&g.finish(), 128).expect("it folds");
    let (done, once) = check("first lanes", &fold, REGISTERS, &[1, 2, 3, 4, 5, 6]).expect("a chain behind the count");
    assert_eq!((done.left, done.kept), (1, 1), "{done:?}");
    assert!(fold.usage().wave_ops && !once.usage().wave_ops, "the first-lane reads leave with the reads");
}

/// Two ways that every lane chooses between alike, with reads on both, and the join of what they
/// give: ahead of the passes only the way taken is read.
#[test]
fn two_ways_every_lane_takes_alike_go_ahead_with_their_join() {
    let (mut g, n) = plain(9);
    let c = g.m.cmp(g.cur, pred::IULT, g.tid, n);
    behind(&mut g, c, true, |g| {
        let (user, tid) = (g.f.user, g.tid);
        let (x, k3, k2) = (g.row(3), g.m.i32(3), g.m.i32(2));
        let low = g.m.bin(g.cur, Bin::And, x, k3);
        let c = g.m.cmp(g.cur, pred::IULT, low, k2);
        let (t, e, j) = (g.m.new_block(), g.m.new_block(), g.join());
        let regs = g.regs.clone();
        g.split(c, t, e);
        for (b, r) in [(t, 0), (e, 2)] {
            g.enter(b, &regs);
            let mut at = g.row(r);
            for _ in 0..3 {
                at = g.read(user, at);
            }
            g.regs[0] = at;
            g.goto(j);
        }
        g.enter(j, &regs);
        let own = g.read(user, tid);
        g.regs[0] = g.m.bin(g.cur, Bin::Add, g.regs[0], own);
    });
    let fold = folded(&g.finish(), 128).expect("it folds");
    let (done, once) = check("two ways", &fold, REGISTERS, &[1, 2, 3, 4, 5, 6, 7, 8, 9]).expect("both ways are thread 0's too");
    assert_eq!((done.reads, done.left, done.ahead, done.kept), (7, 1, 6, 1), "{done:?}");
    for seed in 1..=40 {
        let (was, now) = (run(&fold, 32, seed).unwrap().reads, run(&once, 32, seed).unwrap().reads);
        let passes = was / 4;
        assert_eq!(now, if passes == 0 { 0 } else { 3 + passes }, "seed {seed}: one way's reads");
    }
}

/// Forty rows at one place, used one by one: with the registers for them they are kept; without,
/// the place is, and the passes read there again what there is no room for.
#[test]
fn a_crowded_pass_keeps_the_place_and_reads_there_again() {
    let (mut g, n) = plain(11);
    let c = g.m.cmp(g.cur, pred::IULT, g.tid, n);
    behind(&mut g, c, true, |g| {
        let user = g.f.user;
        let mut place = g.row(2);
        for _ in 0..3 {
            place = g.read(user, place);
        }
        for k in 0..40 {
            let k = g.m.i32(k * 16);
            let at = g.m.bin(g.cur, Bin::Add, place, k);
            let v = g.read(user, at);
            g.regs[0] = g.m.bin(g.cur, Bin::Xor, g.regs[0], v);
        }
    });
    let fold = folded(&g.finish(), 128).expect("it folds");
    let seeds = [1, 2, 3, 4, 5, 6];
    let (done, _) = check("room for all", &fold, REGISTERS, &seeds).expect("all of them alike");
    assert_eq!((done.reads, done.left, done.ahead, done.kept), (43, 0, 43, 40), "{done:?}");
    assert!(done.held[1] > 40 && done.held[0] < 12, "{done:?}");
    // (a pass that may hold no more than it does: the place alone, whose three reads are too few)
    assert_eq!(check("no room", &fold, 1, &seeds).err(), Some(LITTLE));
    let room = done.held[0] + 6;
    let (few, _) = check("room for few", &fold, room, &seeds).expect("the place and few of the rows");
    assert!(few.held[1] <= room && few.kept < 12 && few.left > 28 && few.left < 40, "{few:?}");
    assert_eq!(few.ahead + few.left, few.reads, "none is read twice: {few:?}");
    let (some, _) = check("room for some", &fold, 30, &seeds).expect("the place and some rows");
    assert!(some.held[1] <= 30 && some.kept > few.kept && some.left < few.left, "{some:?}, {few:?}");
}

/// The counts of the program's own, computed ahead of the passes (`LARP_MESH_COUNTS_FOLD`), as
/// they are and `lean`: what the passes share goes between the two, and a group with nothing to
/// make reads nothing for it.
#[test]
fn what_is_shared_goes_behind_the_counts_the_fold_computes_first() {
    for lean in [false, true] {
        let mut g = Gen::new(13, 128, 0);
        let (v, p) = (g.row(1), g.row(3));
        let (v, p) = (g.umin(v, 128), g.umin(p, 128));
        // (the counts of the generator's program are constants, at its start)
        let at = g.m.blocks[0].body.iter().position(|&i| g.m.dx_code(i) == Some(COUNTS)).expect("the counts");
        let counts = g.m.blocks[0].body.remove(at);
        let Op::Call(_, args) = &mut g.m.insts[counts as usize].op else { unreachable!() };
        (args[1], args[2]) = (v, p);
        g.m.blocks[0].body.push(counts);
        g.regs = vec![g.tid];
        for n in [v, p] {
            let c = g.m.cmp(g.cur, pred::IULT, g.tid, n);
            behind(&mut g, c, true, |g| {
                chain(g, 5);
                let v = g.regs[0];
                g.store(v);
            });
        }
        let mut fold = g.finish();
        let i32t = fold.int(32);
        assert!(fold.fold_mesh_wave32_how(4, i32t, true, lean), "it folds, lean: {lean}");
        fold.optimise(opt::DEAD);
        let seeds: Vec<u64> = (1..=60).collect();
        let (done, once) = check("counted", &fold, REGISTERS, &seeds).expect("both chains");
        assert_eq!((done.reads, done.left, done.ahead, done.kept), (12, 2, 10, 2), "lean: {lean}, {done:?}");
        let nothing = (1..=400).filter(|&s| run(&once, 32, s).unwrap().reads == 0).count();
        assert!(nothing > 0, "no group with nothing to make");
    }
}

/// A program with no loop of passes, and one whose passes share too little, are left as they were.
#[test]
fn what_has_nothing_to_share_is_left_alone() {
    let (mut g, n) = plain(15);
    let c = g.m.cmp(g.cur, pred::IULT, g.tid, n);
    behind(&mut g, c, true, |g| chain(g, 3));
    let m = g.finish();
    let mut alone = m.clone();
    assert_eq!(alone.fold_once(REGISTERS), Err(NO_PASSES));
    assert_eq!(alone.write(), m.write());
    let fold = folded(&m, 128).expect("it folds");
    assert_eq!(check("three reads", &fold, REGISTERS, &[]).map(|x| x.0), Err(LITTLE));
}

// ---- the title's programs ----

/// What came of the files of a folder.
#[derive(Default)]
struct Folder {
    /// Mesh programs, and those of them that never come to the fold (32 lanes, lanes that meet).
    programs: u32,
    apart: Vec<String>,
    /// Files that cannot be read or do not translate, with why.
    lost: Vec<String>,
}

/// The validator, which the tests of a folder do not go without.
fn the_validator() -> Validator {
    Validator::load(Validator::default_path().as_deref())
        .unwrap_or_else(|e| panic!("dxil.dll is needed here (the Windows SDK's, or LARP_DXIL=<path>): {e}"))
}

/// The mesh programs of the folder `LARP_TEST_MESH`, as a host of 32-lane waves that is not AMD
/// brings them to the fold: by name, the program, its passes and whether the counts are its own.
fn of_a_folder(counted: bool, mut each: impl FnMut(&str, &[u8], &[u8], Module, u32, bool)) -> Folder {
    use crate::emit::lower;
    let dir = std::env::var("LARP_TEST_MESH").expect("LARP_TEST_MESH: a folder of mesh containers");
    let only = std::env::var("LARP_TEST_ONCE_ONLY").unwrap_or_default();
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    static NO_JAM: (bool, Vec<u64>) = (false, Vec::new());
    static NONE: crate::emit::MeshFoldOnce = crate::emit::MeshFoldOnce { all: false, programs: Vec::new(), registers: None };
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    let mut folder = Folder::default();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.contains(&only) {
            continue;
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                folder.lost.push(format!("{name}: {e}"));
                continue;
            }
        };
        lower::TEST_MESH_COUNTS_FOLD.set(Some(counted));
        lower::TEST_MESH_COUNTS_LEAN.set(Some(counted));
        crate::emit::TEST_MESH_FOLD_JAM.set(Some(&NO_JAM));
        crate::emit::TEST_MESH_FOLD_ONCE.set(Some(&NONE));
        jam::SEEN.set(Some(Vec::new()));
        let made = crate::emit::translate(&bytes);
        // (made again with the maxima, a program comes twice: the one that stands is the last)
        let seen = jam::SEEN.take().unwrap_or_default().into_iter().last();
        let made = match made {
            Ok(made) => made,
            Err(e) => {
                folder.lost.push(format!("{name}: {e}"));
                continue;
            }
        };
        if made.stage != crate::native::HwStage::Ms {
            continue;
        }
        folder.programs += 1;
        match seen {
            Some((m, passes, own)) => each(&name, &bytes, &made.dxil, m, passes, own),
            None => folder.apart.push(name),
        }
    }
    lower::TEST_MESH_COUNTS_FOLD.set(None);
    lower::TEST_MESH_COUNTS_LEAN.set(None);
    crate::emit::TEST_MESH_FOLD_JAM.set(None);
    crate::emit::TEST_MESH_FOLD_ONCE.set(None);
    println!("{} mesh programs, {} never brought to the fold: {:?}", folder.programs, folder.apart.len(), folder.apart);
    for l in &folder.lost {
        println!("LOST {l}");
    }
    assert!(folder.programs > folder.apart.len() as u32, "no mesh program of the folder comes to the fold");
    folder
}

/// `m` folded in one of the ways there are: `jams` lanes doubled first, `lean` counts, and what
/// the passes share made once where `most` says how many registers.
fn form(m: &Module, passes: u32, counted: bool, jams: u32, lean: bool, most: Option<u32>) -> Option<Module> {
    let mut one = m.clone();
    for n in 0..jams {
        one.jam_mesh_lanes((passes * 32) >> n, counted).ok()?;
    }
    let i32t = one.int(32);
    if !one.fold_mesh_wave32_how(passes >> jams, i32t, counted, lean) {
        return None;
    }
    if let Some(most) = most {
        one.fold_once(most).ok()?;
    }
    Some(one)
}

/// The mesh programs of the folder `LARP_TEST_MESH` (containers as the title brings them): what
/// their passes share is made once, with `LARP_TEST_ONCE_REGS` registers (200), each run against
/// itself on made-up memory (`LARP_TEST_ONCE_SEEDS`, 3, and more where none of those runs ends), and
/// translated with the switch on and off, both validated. A file that does not translate and a
/// program that never ran to its end fail it too. `LARP_TEST_MESH_LEAN=1`: with `LARP_MESH_COUNTS_FOLD=lean`;
/// `LARP_TEST_ONCE_JAM=1`: with `LARP_MESH_FOLD_JAM=1`; `LARP_TEST_ONCE_ONLY=<text>`: the files
/// whose names hold it. Says per program what was done.
#[test]
#[ignore = "reads the title's mesh shaders from LARP_TEST_MESH"]
fn what_the_passes_of_a_folder_share() {
    use crate::emit::lower;
    /// The runs more, one after another, for a program none of whose first runs ends.
    const MORE: u64 = 12;
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let yes = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
    let (lean, jam) = (yes("LARP_TEST_MESH_LEAN"), yes("LARP_TEST_ONCE_JAM"));
    let (most, seeds) = (number("LARP_TEST_ONCE_REGS", u64::from(REGISTERS)) as u32, number("LARP_TEST_ONCE_SEEDS", 3));
    let every: &'static crate::emit::MeshFoldOnce =
        Box::leak(Box::new(crate::emit::MeshFoldOnce { all: true, programs: Vec::new(), registers: Some(most) }));
    static ALL: (bool, Vec<u64>) = (true, Vec::new());
    let mut validator = the_validator();
    let (mut taken, mut same_bytes, mut invalid) = (0u32, 0u32, 0u32);
    // (by name: those that never ran to their end, that the validator refuses as they are, and that
    // the fold refuses)
    let (mut short, mut never_valid, mut flat) = (Vec::new(), Vec::new(), Vec::new());
    let mut refused: BTreeMap<Why, u32> = BTreeMap::new();
    let mut wrong: Vec<String> = Vec::new();
    let folder = of_a_folder(lean, |name, bytes, off, m, passes, counted| {
        let jams = u32::from(jam && passes % 2 == 0 && m.clone().jam_mesh_lanes(passes * 32, counted).is_ok());
        let Some(fold) = form(&m, passes, counted, jams, lean && counted, None) else {
            flat.push(name.to_owned());
            return;
        };
        let mut once = fold.clone();
        let started = std::time::Instant::now();
        let done = once.fold_once(most);
        let took = started.elapsed().as_secs_f64() * 1e3;
        if jam {
            crate::emit::TEST_MESH_FOLD_JAM.set(Some(&ALL));
        }
        crate::emit::TEST_MESH_FOLD_ONCE.set(Some(every));
        lower::TEST_MESH_COUNTS_FOLD.set(Some(lean));
        let on = crate::emit::translate(bytes).unwrap_or_else(|e| panic!("{name}: not translated with the switch on: {e}"));
        let done = match done {
            Ok(done) => done,
            Err(why) => {
                *refused.entry(why).or_default() += 1;
                if !jam && on.dxil != off {
                    wrong.push(format!("{name}: refused, and not the bytes of the switch off"));
                }
                println!("ONCE {name} refused: {why} ({took:.1} ms)");
                return;
            }
        };
        taken += 1;
        same_bytes += u32::from(on.dxil == off);
        let mut said = String::new();
        if once.well_formed().is_err() || take_nothing(&once) != take_nothing(&fold) {
            wrong.push(format!("{name}: not well formed, or a value nothing gave is used"));
        }
        let mut ran = 0;
        for seed in 1..=seeds + MORE {
            if seed > seeds && ran > 0 {
                break;
            }
            let Some(want) = run(&fold, 32, seed) else { continue };
            ran += 1;
            match run(&once, 32, seed) {
                None => wrong.push(format!("{name}/{seed}: it does not end")),
                Some(got) => {
                    if let Err(e) = same(&want, &got) {
                        wrong.push(format!("{name}/{seed}: {e}"));
                    }
                }
            }
        }
        if ran == 0 {
            short.push(name.to_owned());
        }
        // (one the validator refuses as it is says nothing of the rewrite)
        match (validator.validate(&mut off.to_vec()), validator.validate(&mut on.dxil.clone())) {
            (Err(_), Err(_)) => {
                never_valid.push(name.to_owned());
                said.push_str(", not valid either way");
            }
            (_, Err(e)) => {
                invalid += 1;
                said.push_str(&format!(", NOT VALID: {e}"));
            }
            _ => said.push_str(", valid"),
        }
        println!(
            "ONCE {name} {passes} passes: reads {} left {} ahead {} kept {} held {} {} blocks {}{said}; {} bytes off, {} on; \
             {took:.1} ms; run {ran} of {seeds}",
            done.reads,
            done.left,
            done.ahead,
            done.kept,
            done.held[0],
            done.held[1],
            done.blocks,
            off.len(),
            on.dxil.len()
        );
    });
    println!(
        "{} mesh programs: {taken} with what their passes share made once ({same_bytes} with the bytes of the switch off), refused \
         {refused:?}; {invalid} not valid; {} wrong",
        folder.programs,
        wrong.len()
    );
    println!("never run to the end: {short:?}; not valid either way: {never_valid:?}; not folded: {flat:?}");
    for w in &wrong {
        println!("WRONG {w}");
    }
    assert!(wrong.is_empty() && invalid == 0 && same_bytes == 0, "{} wrong, {invalid} not valid", wrong.len());
    assert!(folder.lost.is_empty(), "{} files not translated: {:?}", folder.lost.len(), folder.lost);
    assert!(taken > 0 && short.is_empty(), "{taken} rewritten; of these nothing is shown, no run of theirs ends: {short:?}");
}

/// The programs of 128 lanes of the folder `LARP_TEST_MESH` that count their own on the model's
/// clock, by how many 32s of vertices or primitives the group asks for (made-up memory decides;
/// up to `LARP_TEST_ONCE_SEEDS` groups of each): `CLOCK hash 32s groups`, then time, instructions
/// and reads of the fold as it is; `lean`; once; lean and once, with 200 and with 150 registers;
/// jammed and lean; jammed, lean and once; lean with `LARP_EARLY_READS_MESH`, to its reaches 1, 2
/// and 3; and to the third with once. Not a measurement: which form suits which size. (To reach 1
/// the reads are those a driver takes up by itself: the clock has them in the first forms late.)
/// The programs with their reads taken up are held against `lean`'s outputs, and validated. One that
/// does not come to the fold as it did with them, and a form that does not end where the plain fold
/// does, fail it.
#[test]
#[ignore = "reads the title's mesh shaders from LARP_TEST_MESH"]
fn the_clock_of_what_a_folder_shares() {
    use crate::emit::lower;
    /// The first of the forms with their reads taken up.
    const EARLY_FORMS: usize = 7;
    let most: u32 = std::env::var("LARP_TEST_ONCE_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    let mut validator = the_validator();
    let (mut invalid, mut wrong) = (0u32, 0u32);
    let folder = of_a_folder(true, |name, bytes, off, m, passes, counted| {
        let valid = validator.validate(&mut off.to_vec()).is_ok();
        if !valid {
            println!("not valid as it is: {name}");
        }
        // The program as it comes to the fold with its reads taken up.
        let early = [1, 2, 3].map(|how| {
            lower::TEST_MESH_COUNTS_FOLD.set(Some(true));
            jam::SEEN.set(Some(Vec::new()));
            let made = crate::emit::with_early_reads_mesh(crate::emit::early_passes(how), || crate::emit::translate(bytes));
            let seen = jam::SEEN.take().unwrap_or_default().into_iter().last();
            let made = made.unwrap_or_else(|e| panic!("{name}: not translated with its reads taken up: {e}"));
            if valid && let Err(e) = validator.validate(&mut made.dxil.clone()) {
                invalid += 1;
                println!("NOT VALID {name}, reads taken up to reach {how}: {e}");
            }
            let seen = seen.filter(|x| (x.1, x.2) == (passes, counted));
            if seen.is_none() {
                wrong += 1;
                println!("WRONG {name}: with its reads taken up to reach {how} it does not come to the fold as it did");
            }
            seen.map(|x| x.0)
        });
        if passes != 4 || !counted {
            return;
        }
        let [one, two, three] = &early;
        let lean = |m: &Option<Module>, most: Option<u32>| m.as_ref().and_then(|m| form(m, 4, true, 0, true, most));
        let all = Some(REGISTERS);
        let forms = [
            form(&m, 4, true, 0, false, None),
            form(&m, 4, true, 0, true, None),
            form(&m, 4, true, 0, false, all),
            form(&m, 4, true, 0, true, all),
            form(&m, 4, true, 0, true, Some(150)),
            form(&m, 4, true, 1, true, None),
            form(&m, 4, true, 1, true, all),
            lean(one, None),
            lean(two, None),
            lean(three, None),
            lean(three, all),
        ];
        let Some(plain) = &forms[0] else { return };
        let mut sums: BTreeMap<u64, (u32, Vec<[u64; 3]>)> = BTreeMap::new();
        for seed in 1..=160u64 {
            let Some(left) = run(plain, 32, seed) else { continue };
            let Some(asked) = left.outs.get(&(COUNTS, vec![])) else { break };
            let size = asked.last.iter().max().copied().unwrap_or(0).min(128).div_ceil(32);
            let sum = sums.entry(size).or_insert_with(|| (0, vec![[0; 3]; forms.len()]));
            if sum.0 >= most {
                // (a group of none is rare here, and says little)
                if (1..=4).all(|size| sums.get(&size).is_some_and(|s| s.0 >= most)) {
                    break;
                }
                continue;
            }
            sum.0 += 1;
            let want = forms[1].as_ref().and_then(|m| run(m, 32, seed));
            for (n, (m, s)) in forms.iter().zip(&mut sum.1).enumerate() {
                let Some(m) = m else { continue };
                let Some(mut got) = run(m, 32, seed) else {
                    wrong += 1;
                    println!("WRONG {name}/{seed}, form {n}: it does not end");
                    continue;
                };
                s[0] += got.time;
                s[1] += got.run;
                s[2] += got.reads;
                if let Some(want) = want.as_ref().filter(|_| n >= EARLY_FORMS) {
                    // (what it guesses is harmless, and a read of its own)
                    got.touched.clear();
                    if let Err(e) = same(want, &got) {
                        wrong += 1;
                        println!("WRONG {name}/{seed}, form {n}: {e}");
                    }
                }
            }
        }
        for (size, (n, s)) in sums {
            println!("CLOCK {} {size} {n} {s:?}", &name[..8.min(name.len())]);
        }
    });
    assert!(invalid == 0 && wrong == 0, "{invalid} not valid with their reads taken up, {wrong} wrong (see WRONG above)");
    assert!(folder.lost.is_empty(), "{} files not translated: {:?}", folder.lost.len(), folder.lost);
}
