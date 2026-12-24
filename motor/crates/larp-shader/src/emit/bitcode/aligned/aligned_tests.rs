//! Tests of [`super`]: what is known of the values' low bits, the reads that say more, and the two
//! forms of those a shift holds back. Each program is run as it was and as it is, one lane at a
//! time, on an interpreter that stops at a read that says what is not so. Not among
//! `crate::sources()`: editing a test keeps the kept translations.

use super::super::{Attr, Ty};
use super::*;
use crate::emit::shader::ROOT_CBV_SPACE;

/// A program under construction: its first block, the calls the lowering writes, and the handles
/// of a raw view of the heap and of the host's table of shifts.
struct Kit {
    m: Module,
    entry: usize,
    i32t: Ty,
    load: V,
    load_shift: V,
    binary: V,
    tertiary: V,
    first_lane: V,
    input: V,
    out: V,
    barrier: V,
    view: V,
    shifts: V,
}

fn func(m: &mut Module, name: &str, ret: Ty, params: Vec<Ty>, attr: Attr) -> V {
    let fty = m.func_ty(ret, params);
    m.ptr(fty);
    m.function(name, fty, Some(attr), false)
}

fn kit() -> Kit {
    let mut m = Module::default();
    let (i32t, i8t, i1t) = (m.int(32), m.int(8), m.int(1));
    let (f32t, void) = (m.float(), m.void());
    let handle = m.ptr(i8t);
    let bind = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
    let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
    let row = m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
    let row_f = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
    let read = vec![i32t, handle, i32t, i32t, i8t, i32t];
    let load = func(&mut m, "dx.op.rawBufferLoad.i32", row, read.clone(), Attr::ReadOnly);
    let load_shift = func(&mut m, "dx.op.rawBufferLoad.f32", row_f, read, Attr::ReadOnly);
    let binary = func(&mut m, "dx.op.binary.i32", i32t, vec![i32t; 3], Attr::ReadNone);
    let tertiary = func(&mut m, "dx.op.tertiary.i32", i32t, vec![i32t; 4], Attr::ReadNone);
    let first_lane = func(&mut m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t; 2], Attr::NoUnwind);
    let input = func(&mut m, "dx.op.loadInput.i32", i32t, vec![i32t; 2], Attr::ReadNone);
    let out = func(&mut m, "dx.op.storeOutput.i32", void, vec![i32t; 2], Attr::NoUnwind);
    let barrier = func(&mut m, "dx.op.barrier", void, vec![i32t; 2], Attr::NoDuplicate);
    let of_heap = func(&mut m, "dx.op.createHandleFromHeap", handle, vec![i32t, i32t, i1t, i1t], Attr::ReadNone);
    let of_binding = func(&mut m, "dx.op.createHandleFromBinding", handle, vec![i32t, bind, i32t, i1t], Attr::ReadNone);
    let annotate = func(&mut m, "dx.op.annotateHandle", handle, vec![i32t, handle, props], Attr::ReadNone);
    let main = m.func_ty(void, vec![]);
    m.ptr(main);
    m.function("main", main, None, true);
    let entry = m.new_block();

    let (raw, zero, no) = (m.i32(RAW_VIEW as u32), m.i32(0), m.bool(false));
    let raw = m.aggregate(props, &[raw, zero]);
    let (k216, k217, k218, seven) = (m.i32(216), m.i32(217), m.i32(218), m.i32(7));
    let made = m.call(entry, of_heap, vec![k218, seven, no, no]);
    let view = m.call(entry, annotate, vec![k216, made, raw]);
    let (slot, space, srv) = (m.i32(u32::from(SLOT_SHIFTS)), m.i32(ROOT_CBV_SPACE), m.i8(0));
    let table = m.aggregate(bind, &[slot, slot, space, srv]);
    let made = m.call(entry, of_binding, vec![k217, table, slot, no]);
    let shifts = m.call(entry, annotate, vec![k216, made, raw]);
    Kit { m, entry, i32t, load, load_shift, binary, tertiary, first_lane, input, out, barrier, view, shifts }
}

impl Kit {
    /// `x <op> y`, `y` a constant.
    fn by(&mut self, b: usize, op: Bin, x: V, y: u32) -> V {
        let y = self.m.i32(y);
        self.m.bin(b, op, x, y)
    }

    fn add(&mut self, b: usize, x: V, y: V) -> V {
        self.m.bin(b, Bin::Add, x, y)
    }

    /// What the program is given at place `n`.
    fn given(&mut self, b: usize, n: u32) -> V {
        let (k, n) = (self.m.i32(4), self.m.i32(n));
        self.m.call(b, self.input, vec![k, n])
    }

    /// `min(x, y)` of unsigned numbers: the bound the lowering puts on every offset.
    fn min(&mut self, b: usize, x: V, y: u32) -> V {
        let (k, y) = (self.m.i32(40), self.m.i32(y));
        self.m.call(b, self.binary, vec![k, x, y])
    }

    fn of_first_lane(&mut self, b: usize, x: V) -> V {
        let k = self.m.i32(118);
        self.m.call(b, self.first_lane, vec![k, x])
    }

    /// The shift of view `n`, from the host's table, as the lowering reads it.
    fn shift(&mut self, b: usize, n: V) -> V {
        let at = self.by(b, Bin::Shl, n, 2);
        let (k, none, one, four) = (self.m.i32(139), self.m.undef(self.i32t), self.m.i8(1), self.m.i32(4));
        let r = self.m.call(b, self.load_shift, vec![k, self.shifts, at, none, one, four]);
        let x = self.m.extract(b, r, 0);
        self.m.cast(b, Cast::Bitcast, x, self.i32t)
    }

    /// `at` moved by `shift`, and left alone where that passes 2^32, as the lowering writes it.
    fn shifted(&mut self, b: usize, at: V, shift: V) -> V {
        let moved = self.add(b, at, shift);
        let past = self.m.cmp(b, pred::IULT, moved, shift);
        self.m.select(b, past, at, moved)
    }

    /// The `dwords` dwords at byte `at` of the view.
    fn read(&mut self, b: usize, at: V, dwords: u32) -> Vec<V> {
        let (k, none) = (self.m.i32(139), self.m.undef(self.i32t));
        let (mask, four) = (self.m.i8((1u8 << dwords) - 1), self.m.i32(4));
        let r = self.m.call(b, self.load, vec![k, self.view, at, none, mask, four]);
        (0..dwords).map(|lane| self.m.extract(b, r, lane)).collect()
    }

    fn put(&mut self, b: usize, all: &[V]) {
        let k = self.m.i32(5);
        for &x in all {
            self.m.call(b, self.out, vec![k, x]);
        }
    }

    fn wait(&mut self, b: usize) {
        let (k, one) = (self.m.i32(80), self.m.i32(1));
        self.m.call(b, self.barrier, vec![k, one]);
    }
}

/// What a run leaves.
#[derive(Debug, Default)]
struct Ran {
    /// The values put out, in order.
    out: Vec<u32>,
    /// What each read of the view that ran said it begins on, in order.
    said: Vec<u32>,
}

/// The dword at byte `at` of the view.
fn memory(at: u32) -> u32 {
    (at ^ (at >> 13)).wrapping_mul(0x9E37_79B1)
}

/// Whether value `x` bears out what is known of it (`k`), whatever `k` hangs on.
fn bears_out(k: Low, x: u32) -> bool {
    Low::new(k.bits, x, k.when) == k
}

/// Runs `m` for one lane, the host's table holding `shifts`. A read of the view that says more than
/// 4 bytes and does not begin there, or a value that `known` is wrong of, where it is made and
/// wherever it is read, is a panic.
fn run(m: &Module, inputs: &[u32], shifts: &[u32; 4], known: &[Option<Low>]) -> Ran {
    let mut words: Vec<Option<u32>> = vec![None; m.insts.len()];
    let mut rows: Vec<Option<[u32; 4]>> = vec![None; m.insts.len()];
    let mut ran = Ran::default();
    let (mut b, mut from) = (0usize, usize::MAX);
    let word = |words: &[Option<u32>], v: V| -> u32 {
        match v {
            V::Inst(i) => words[i as usize].expect("a value is made before it is read"),
            _ => m.int_k(v).map_or(0, |(_, k)| k as u32),
        }
    };
    let check = |words: &[Option<u32>], i: u32| {
        let (Some(&Some(k)), Some(x)) = (known.get(i as usize), words[i as usize]) else {
            return;
        };
        let in_force = k.when.is_none_or(|s| words[s as usize].expect("the shift was read before") % ROW == 0);
        assert!(!in_force || bears_out(k, x), "%{i} is {x:#x}, and {k:?} is said of it");
    };
    for _ in 0..4000 {
        let joined: Vec<(u32, u32)> = m.blocks[b]
            .phis
            .iter()
            .map(|&p| {
                let Op::Phi(incoming) = &m.insts[p as usize].op else {
                    panic!("a phi");
                };
                let x = incoming.iter().find(|x| x.1 == from).expect("a value for the way taken");
                (p, word(&words, x.0))
            })
            .collect();
        for &(p, x) in &joined {
            words[p as usize] = Some(x);
        }
        for &(p, _) in &joined {
            check(&words, p);
        }
        for &i in &m.blocks[b].body {
            for_each_operand(&m.insts[i as usize].op, |v| {
                if let V::Inst(x) = v {
                    check(&words, x);
                }
            });
            let at = |v: V| word(&words, v);
            let x = match &m.insts[i as usize].op {
                Op::Bin(op, x, y) => {
                    let (x, y) = (at(*x), at(*y));
                    match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << (y & 31),
                        Bin::LShr => x >> (y & 31),
                        Bin::AShr => ((x as i32) >> (y & 31)) as u32,
                        _ => panic!("a division, which these programs do not make"),
                    }
                }
                Op::Cmp(p, x, y) => {
                    let (x, y) = (at(*x), at(*y));
                    u32::from(match *p {
                        pred::EQ => x == y,
                        pred::IULT => x < y,
                        p => panic!("compare {p}, which these programs do not make"),
                    })
                }
                Op::Select(c, x, y) => {
                    if at(*c) & 1 != 0 {
                        at(*x)
                    } else {
                        at(*y)
                    }
                }
                Op::Cast(Cast::Bitcast, x) => at(*x),
                Op::Extract(V::Inst(r), lane) => {
                    rows[*r as usize].expect("a read is made before a dword of it is taken")[*lane as usize]
                }
                Op::Call(f, args) => {
                    let code = m.int_value(args[0]).expect("a dx.op code");
                    let name = m.funcs[*f as usize].name.as_str();
                    match name {
                        "dx.op.rawBufferLoad.i32" | "dx.op.rawBufferLoad.f32" => {
                            let (byte, mask, says) = (at(args[2]), at(args[4]), at(args[5]));
                            let of_the_view = name == "dx.op.rawBufferLoad.i32";
                            // (a dword that was not asked for is none of the view's)
                            let mut row = [0xDEAD_BEEF; 4];
                            for lane in (0..4u32).filter(|&lane| (mask >> lane) & 1 != 0) {
                                let byte = byte.wrapping_add(4 * lane);
                                row[lane as usize] = if of_the_view { memory(byte) } else { shifts[(byte / 4 % 4) as usize] };
                            }
                            rows[i as usize] = Some(row);
                            if of_the_view {
                                assert!(says == 4 || byte % says == 0, "a read at byte {byte:#x} says it begins on {says}");
                                ran.said.push(says);
                            }
                            0
                        }
                        "dx.op.binary.i32" => {
                            assert_eq!(code, 40, "the one these programs make");
                            at(args[1]).min(at(args[2]))
                        }
                        "dx.op.tertiary.i32" => at(args[1]).wrapping_mul(at(args[2])).wrapping_add(at(args[3])),
                        "dx.op.waveReadLaneFirst.i32" => at(args[1]),
                        "dx.op.loadInput.i32" => inputs[at(args[1]) as usize % inputs.len()],
                        "dx.op.storeOutput.i32" => {
                            ran.out.push(at(args[1]));
                            0
                        }
                        // (handles and barriers)
                        _ => 0,
                    }
                }
                op => panic!("{op:?}, which these programs do not make"),
            };
            words[i as usize] = Some(x);
            check(&words, i);
        }
        let next = match m.blocks[b].term {
            Some(Term::Br(t)) => t,
            Some(Term::CondBr(c, t, f)) => {
                if word(&words, c) & 1 != 0 {
                    t
                } else {
                    f
                }
            }
            _ => return ran,
        };
        from = b;
        b = next;
    }
    panic!("a program that does not end");
}

/// The views' shifts there can be.
const SHIFTS: [u32; 4] = [0, 4, 8, 12];

/// `k`'s program with its reads saying what they begin on: what was done, and, for every shift of
/// the view its input 1 names, what the reads that ran said. What it puts out is what it did.
fn said(k: &Kit, guards: bool) -> (Said, Module, [Vec<u32>; 4]) {
    let known = k.m.low_bits().expect("a small program settles");
    let mut m = k.m.clone();
    let done = m.say_alignments(guards);
    let runs = SHIFTS.map(|shift| {
        // (view 1 has the shift asked about; the others' differ)
        let shifts = [0, shift, 8, 4];
        let inputs = [0x123, 1, 7, 0xFFFF_FFFF];
        let (was, is) = (run(&k.m, &inputs, &shifts, &known), run(&m, &inputs, &shifts, &[]));
        assert_eq!(was.out, is.out, "shift {shift}");
        assert!(!was.out.is_empty(), "nothing put out");
        is.said
    });
    (done, m, runs)
}

/// That nothing was done to `k`'s program: its bytes are the same.
fn left_alone(k: &Kit) {
    let (done, m, _) = said(k, true);
    assert_eq!(done, Said::default());
    assert_eq!(m.write(), k.m.write(), "the module as it was");
}

#[test]
fn what_follows_from_two_values_low_bits_is_so() {
    type Rule = fn(Low, Low) -> (u32, u32);
    type Made = fn(u32, u32) -> u32;
    let rules: [(Rule, Made); 4] =
        [(sum, u32::wrapping_add), (difference, u32::wrapping_sub), (product, u32::wrapping_mul), (masked, |x, y| x & y)];
    let mut r = Random(0x2212_2026);
    let mut told = [0u32; 5];
    for _ in 0..200_000 {
        let (by, over) = (r.draw(12), r.draw(12));
        let (x, y) = (r.word() << by, r.word() << over);
        // What is known of each: some of its low bits (all, now and then).
        let (a, b) = (Low::new(r.draw(36), x, None), Low::new(r.draw(36), y, None));
        for (n, (rule, made)) in rules.iter().enumerate() {
            let k = from_two(a, b, rule);
            assert!(bears_out(k, made(x, y)), "rule {n}: {a:?} of {x:#x} and {b:?} of {y:#x} give {k:?}");
            told[n] += u32::from(k.bits > 0);
        }
        let k = from_two(a, b, either);
        assert!(bears_out(k, x) && bears_out(k, y), "{a:?} of {x:#x} or {b:?} of {y:#x} give {k:?}");
        told[4] += u32::from(k.bits > 0);
    }
    assert!(told.iter().all(|&n| n > 50_000), "{told:?}");
}

#[test]
fn a_read_on_a_row_says_so() {
    let mut k = kit();
    let e = k.entry;
    let x = k.given(e, 0);
    let at = k.by(e, Bin::Mul, x, 80);
    let on_eight = k.by(e, Bin::Or, at, 8);
    let on_four = k.by(e, Bin::Add, at, 4);
    let bounded = k.min(e, on_eight, 0x7FFF_FFC0);
    let mut all = k.read(e, at, 4);
    all.extend(k.read(e, bounded, 2));
    all.extend(k.read(e, on_four, 3));
    // (one dword has nothing to gain)
    all.extend(k.read(e, at, 1));
    k.put(e, &all);
    k.m.terminate(e, Term::Ret);
    for guards in [false, true] {
        let (done, m, runs) = said(&k, guards);
        assert_eq!(done, Said { always: 2, guarded: 0, tests: 0 }, "guards {guards}");
        assert!(runs.iter().all(|says| *says == [16, 8, 4, 4]), "{runs:?}");
        assert_eq!(m.blocks.len(), 1);
        // The view says what it begins on; the host's table, a root view, does not.
        let V::Inst(view) = k.view else { panic!("a handle") };
        let V::Inst(table) = k.shifts else { panic!("a handle") };
        let first_word = |i: u32| {
            let Op::Call(_, args) = &m.insts[i as usize].op else { panic!("a call") };
            let V::Const(props) = args[2] else { panic!("a constant") };
            let Const::Aggregate(words) = &m.consts[props as usize].1 else { panic!("two words") };
            m.consts[words[0] as usize].1.clone()
        };
        assert_eq!(first_word(view), Const::Int(0x40B));
        assert_eq!(first_word(table), Const::Int(11));
        // Said once, there is nothing to add.
        let mut again = m.clone();
        assert_eq!(again.say_alignments(true), Said::default());
        assert_eq!(again.write(), m.write());
    }
}

#[test]
fn reads_a_shift_holds_back_go_two_ways() {
    let mut k = kit();
    let e = k.entry;
    let (x, n) = (k.given(e, 0), k.given(e, 1));
    let shift = k.shift(e, n);
    let record = k.by(e, Bin::Shl, x, 6);
    let at = k.shifted(e, record, shift);
    let at = k.min(e, at, 0x7FFF_FFC0);
    let first = k.read(e, at, 4);
    // (between the two: something that needs the first, something that does not)
    let turned = k.m.bin(e, Bin::Xor, first[0], first[3]);
    let field = k.by(e, Bin::Add, record, 16);
    let next = k.shifted(e, field, shift);
    let second = k.read(e, next, 2);
    k.put(e, &[turned, first[1], first[2], second[1], second[0], second[1]]);
    k.m.terminate(e, Term::Ret);

    let (done, m, _) = said(&k, false);
    assert_eq!(done, Said::default(), "without the tests a shift holds them back");
    assert_eq!(m.write(), k.m.write());
    let (done, m, runs) = said(&k, true);
    assert_eq!(done, Said { always: 0, guarded: 2, tests: 1 });
    assert_eq!(m.blocks.len(), 4);
    assert_eq!(runs, [vec![16, 16], vec![4, 4], vec![4, 4], vec![4, 4]]);
    // One phi for each dword taken out of them.
    assert_eq!(m.blocks[3].phis.len(), 6);
    // The same module every time.
    let mut again = k.m.clone();
    again.say_alignments(true);
    assert_eq!(again.write(), m.write());
}

#[test]
fn a_shift_out_of_the_lists_word_or_of_a_view_named_directly() {
    // slot = in_heap ? the heap's own view : the word's; offset = entry * 16, shift 0 or the word's.
    let mut k = kit();
    let e = k.entry;
    let (x, word) = (k.given(e, 0), k.given(e, 3));
    let packed = k.by(e, Bin::LShr, word, SHIFT_IN_WORD_AT - 2);
    let packed = k.by(e, Bin::And, packed, 12);
    let lane = k.of_first_lane(e, packed);
    let zero = k.m.i32(0);
    let in_heap = k.m.cmp(e, pred::EQ, x, zero);
    let entry = k.by(e, Bin::Shl, x, 4);
    let shift = k.m.select(e, in_heap, entry, lane);
    let record = k.by(e, Bin::Mul, x, 48);
    let at = k.shifted(e, record, shift);
    let row = k.read(e, at, 4);
    k.put(e, &row);
    k.m.terminate(e, Term::Ret);
    let (done, m, _) = said(&k, true);
    assert_eq!(done, Said { always: 0, guarded: 1, tests: 1 });
    // The test is of the shift this read has, not of the word's.
    for (x, word, says) in [(5, 0, 16), (5, 3 << 29, 4), (0, 3 << 29, 16), (0, 0, 16)] {
        let is = run(&m, &[x, 0, 0, word], &SHIFTS, &[]);
        assert_eq!(is.said, [says], "x {x}, word {word:#x}");
        assert_eq!(is.out, run(&k.m, &[x, 0, 0, word], &SHIFTS, &[]).out);
    }
}

#[test]
fn what_cannot_be_shown_stays() {
    // Two views' shifts in one offset.
    let mut k = kit();
    let e = k.entry;
    let (x, n, other) = (k.given(e, 0), k.given(e, 1), k.given(e, 2));
    let (s, t) = (k.shift(e, n), k.shift(e, other));
    let at = k.by(e, Bin::Shl, x, 4);
    let at = k.add(e, at, s);
    let at = k.add(e, at, t);
    let row = k.read(e, at, 4);
    k.put(e, &row);
    k.m.terminate(e, Term::Ret);
    left_alone(&k);

    // An offset out of memory, one between two rows, and one read that a test would not pay for.
    let mut k = kit();
    let e = k.entry;
    let (x, n) = (k.given(e, 0), k.given(e, 1));
    let s = k.shift(e, n);
    let record = k.by(e, Bin::Shl, x, 4);
    let data = k.read(e, x, 1)[0];
    let between = k.by(e, Bin::Add, record, 4);
    let between = k.add(e, between, s);
    let half = k.by(e, Bin::Add, record, 8);
    let half = k.add(e, half, s);
    let mut all = k.read(e, data, 4);
    all.extend(k.read(e, between, 4));
    all.extend(k.read(e, half, 2));
    k.put(e, &all);
    k.m.terminate(e, Term::Ret);
    left_alone(&k);
}

#[test]
fn a_store_or_a_read_that_needs_another_parts_the_tests() {
    // A barrier between two reads.
    let mut k = kit();
    let e = k.entry;
    let (x, n) = (k.given(e, 0), k.given(e, 1));
    let s = k.shift(e, n);
    let at = k.by(e, Bin::Shl, x, 4);
    let at = k.add(e, at, s);
    let mut all = k.read(e, at, 4);
    k.wait(e);
    let next = k.by(e, Bin::Add, at, 32);
    all.extend(k.read(e, next, 4));
    k.put(e, &all);
    k.m.terminate(e, Term::Ret);
    let (done, _, runs) = said(&k, true);
    assert_eq!(done, Said { always: 0, guarded: 2, tests: 2 });
    assert_eq!(runs[0], [16, 16]);

    // The second read's place comes out of the first; a third, of another view's shift, stands
    // between them, and is found again on its side of the test.
    let mut k = kit();
    let e = k.entry;
    let (x, n, other) = (k.given(e, 0), k.given(e, 1), k.given(e, 2));
    let (s, t) = (k.shift(e, n), k.shift(e, other));
    let record = k.by(e, Bin::Shl, x, 4);
    let at = k.add(e, record, s);
    let mut all = k.read(e, at, 4);
    let elsewhere = k.add(e, record, t);
    all.extend(k.read(e, elsewhere, 4));
    let index = k.by(e, Bin::Shl, all[2], 5);
    let next = k.add(e, index, s);
    all.extend(k.read(e, next, 4));
    k.put(e, &all);
    k.m.terminate(e, Term::Ret);
    let (done, _, runs) = said(&k, true);
    assert_eq!(done, Said { always: 0, guarded: 3, tests: 3 });
    // (view 7 % 4 = 3 has a shift of 4)
    assert_eq!(runs[0].iter().filter(|&&says| says == 16).count(), 2);
}

/// `at` comes round a loop: the shift it was made with is the one of the pass before, and nothing
/// is known of it from the one read in this pass.
#[test]
fn a_place_from_the_last_pass_is_not_known_by_this_ones_shift() {
    for above in [false, true] {
        let mut k = kit();
        let e = k.entry;
        let (x, n) = (k.given(e, 0), k.given(e, 1));
        let base = k.by(e, Bin::Shl, x, 4);
        let outer = k.shift(e, n);
        let start = k.add(e, base, outer);
        let (body, exit) = (k.m.new_block(), k.m.new_block());
        k.m.terminate(e, Term::Br(body));
        let (pass, at) = (k.m.phi(body, k.i32t), k.m.phi(body, k.i32t));
        let inner = k.shift(body, pass);
        let row = k.read(body, at, 4);
        k.put(body, &row);
        let next = if above { k.by(body, Bin::Add, at, 16) } else { k.add(body, base, inner) };
        let turn = k.by(body, Bin::Add, pass, 1);
        let four = k.m.i32(4);
        let more = k.m.cmp(body, pred::IULT, turn, four);
        let zero = k.m.i32(0);
        k.m.set_phi(pass, vec![(zero, e), (turn, body)]);
        k.m.set_phi(at, vec![(if above { start } else { base }, e), (next, body)]);
        k.m.terminate(body, Term::CondBr(more, body, exit));
        k.m.terminate(exit, Term::Ret);
        if above {
            // The shift is read once, above the loop: every pass goes by it (and the loop comes
            // back from where the two ways meet).
            let (done, m, runs) = said(&k, true);
            assert_eq!(done, Said { always: 0, guarded: 1, tests: 1 });
            assert_eq!(runs[0], [16; 4]);
            assert_eq!(runs[2], [4; 4]);
            let Op::Phi(incoming) = &m.insts[m.blocks[body].phis[0] as usize].op else { panic!("a phi") };
            assert!(incoming.iter().all(|x| x.1 != body), "{incoming:?}");
        } else {
            left_alone(&k);
        }
    }
}

/// A fixed sequence of numbers (xorshift).
struct Random(u32);

impl Random {
    fn word(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn draw(&mut self, below: u32) -> u32 {
        (self.word() >> 4) % below
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.draw(all.len() as u32) as usize]
    }
}

/// `steps` more values of block `b` made of those of `pool`, by the arithmetic offsets are made
/// of, with a shift read again now and then; and reads at some of them, whose dwords are put out
/// at the end and go back into the pool.
fn grow(k: &mut Kit, r: &mut Random, b: usize, pool: &mut Vec<V>, steps: u32) {
    let mut out = Vec::new();
    for _ in 0..steps {
        let (x, y) = (r.of(pool), r.of(pool));
        let c = r.of(&[0, 1, 3, 4, 8, 12, 16, 32, 48, 64, 80, 0x7FFF_FFC0]);
        let made = match r.draw(24) {
            0..=2 => k.add(b, x, y),
            3 | 4 => k.by(b, Bin::Add, x, c),
            5 => k.m.bin(b, Bin::Sub, x, y),
            6 => k.by(b, Bin::Mul, x, c),
            7 => {
                let by = r.draw(7);
                k.by(b, Bin::Shl, x, by)
            }
            8 => {
                let by = r.draw(5);
                k.by(b, Bin::LShr, x, by)
            }
            9 => {
                let op = r.of(&[Bin::And, Bin::Or, Bin::Xor]);
                k.by(b, op, x, c)
            }
            10 => k.min(b, x, 0x7FFF_FFC0),
            11 => {
                let (code, c) = (k.m.i32(49), k.m.i32(c));
                k.m.call(b, k.tertiary, vec![code, x, c, y])
            }
            12 | 13 => {
                let less = k.m.cmp(b, pred::IULT, x, y);
                k.m.select(b, less, x, y)
            }
            14 => k.of_first_lane(b, x),
            15 => k.shift(b, x),
            16 => {
                let high = k.by(b, Bin::LShr, x, SHIFT_IN_WORD_AT - 2);
                k.by(b, Bin::And, high, 12)
            }
            17 => {
                if r.draw(3) == 0 {
                    k.wait(b);
                }
                continue;
            }
            // (what most of the title's reads are)
            _ => {
                let shift = if r.draw(2) == 0 { k.shift(b, y) } else { y };
                let row = k.by(b, Bin::Shl, x, 4);
                k.shifted(b, row, shift)
            }
        };
        pool.push(made);
        if r.draw(2) == 0 {
            let dwords = r.of(&[1, 2, 3, 4, 4, 4]);
            let row = k.read(b, made, dwords);
            pool.push(r.of(&row));
            out.extend(row);
        }
    }
    k.put(b, &out);
}

/// A random program: a block, a branch whose two sides meet, a loop of three passes that carries
/// values round, and a block after it.
fn random_program(seed: u32) -> Kit {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut k = kit();
    let e = k.entry;
    let mut pool = Vec::new();
    for n in 0..3 {
        let x = k.given(e, n);
        let shift = k.shift(e, x);
        let row = k.by(e, Bin::Shl, x, 4);
        pool.extend([x, row, shift]);
    }
    grow(&mut k, &mut r, e, &mut pool, 6);

    let (left, right, meet) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
    let (x, y) = (r.of(&pool), r.of(&pool));
    let way = k.m.cmp(e, pred::IULT, x, y);
    k.m.terminate(e, Term::CondBr(way, left, right));
    let mut sides = Vec::new();
    for side in [left, right] {
        let mut own = pool.clone();
        grow(&mut k, &mut r, side, &mut own, 4);
        k.m.terminate(side, Term::Br(meet));
        sides.push(own);
    }
    for _ in 0..3 {
        let p = k.m.phi(meet, k.i32t);
        // (what was made last on each side, more often than not)
        let of_side = |r: &mut Random, own: &[V]| {
            let newest = own.len().saturating_sub(4);
            if r.draw(4) == 0 { r.of(own) } else { r.of(&own[newest..]) }
        };
        let (x, y) = (of_side(&mut r, &sides[0]), of_side(&mut r, &sides[1]));
        k.m.set_phi(p, vec![(x, left), (y, right)]);
        pool.push(p);
    }
    grow(&mut k, &mut r, meet, &mut pool, 3);

    let (body, exit) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(meet, Term::Br(body));
    let pass = k.m.phi(body, k.i32t);
    let mut carried = Vec::new();
    for _ in 0..3 {
        let p = k.m.phi(body, k.i32t);
        carried.push((p, r.of(&pool)));
    }
    let of_pass = k.shift(body, pass);
    pool.extend([pass, of_pass]);
    pool.extend(carried.iter().map(|x| x.0));
    grow(&mut k, &mut r, body, &mut pool, 8);
    let next = k.by(body, Bin::Add, pass, 1);
    let three = k.m.i32(3);
    let more = k.m.cmp(body, pred::IULT, next, three);
    let zero = k.m.i32(0);
    k.m.set_phi(pass, vec![(zero, meet), (next, body)]);
    for (p, first) in carried {
        let again = r.of(&pool);
        k.m.set_phi(p, vec![(first, meet), (again, body)]);
    }
    k.m.terminate(body, Term::CondBr(more, body, exit));
    grow(&mut k, &mut r, exit, &mut pool, 5);
    let last = r.of(&pool);
    k.put(exit, &[last]);
    k.m.terminate(exit, Term::Ret);
    k
}

#[test]
fn random_programs_read_the_same_and_say_what_is_so() {
    let (mut all, mut wide) = (Said::default(), 0);
    // (in the last one two phis of the loop go on trading what they are)
    for seed in (0..1500).chain([11738]) {
        let k = random_program(seed);
        let known = k.m.low_bits().expect("a small program settles");
        let (mut told, mut guarded) = (k.m.clone(), k.m.clone());
        assert_eq!(told.say_alignments(false).guarded, 0);
        let done = guarded.say_alignments(true);
        all.always += done.always;
        all.guarded += done.guarded;
        all.tests += done.tests;
        let mut r = Random(seed | 0x5EED_0000);
        // (16 and 24 are no shifts of the host's: what is asked is the low bits alone)
        for shifts in [[0; 4], SHIFTS, [12, 0, 4, 0], [16, 4, 0, 24], [8; 4]] {
            let inputs = [r.word(), r.draw(64), r.draw(1 << 20), 0xFFFF_FFF0];
            let was = run(&k.m, &inputs, &shifts, &known);
            for m in [&told, &guarded] {
                let is = run(m, &inputs, &shifts, &[]);
                assert_eq!(is.out, was.out, "seed {seed}, inputs {inputs:x?}, shifts {shifts:?}");
                assert_eq!(is.said.len(), was.said.len(), "seed {seed}: as many reads");
                wide += is.said.iter().filter(|&&says| says > 4).count();
            }
        }
    }
    assert!(all.always > 100 && all.guarded > 100 && all.tests > 50 && wide > 1000, "{all:?}, {wide} reads said more");
}
