//! Tests of [`super`]: the reads made of rows give what they gave, for words that name places in
//! the title's heap and for words that name views of their own; how many fetches are left of them;
//! and that no read waits for one it did not wait for. Each program is run as it was and as it is,
//! one lane at a time, on an interpreter that knows both kinds of view and counts as the card was
//! seen to: a fetch for each dword taken out of a raw read, one for a row. Not among
//! `crate::sources()`: editing a test keeps the kept translations.

use super::super::{Attr, Const, Ty};
use super::*;
use crate::emit::shader::{CONSTANTS_IN_HEAP, CONSTANTS_REACH, SHIFT_IN_WORD, SHIFT_IN_WORD_AT};

/// A program under construction: its first block and the calls the lowering writes.
struct Kit {
    m: Module,
    entry: usize,
    i32t: Ty,
    load: V,
    load_float: V,
    binary: V,
    tertiary: V,
    of_heap: V,
    annotate: V,
    /// The properties of a raw view.
    raw: V,
    input: V,
    out: V,
    barrier: V,
    lane_first: V,
}

/// A view as the word of a table's list names it: its handle, and what every offset is moved by.
#[derive(Clone, Copy)]
struct Listed {
    view: V,
    shift: V,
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
    let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
    let row = m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
    let row_f = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
    let read = vec![i32t, handle, i32t, i32t, i8t, i32t];
    let load = func(&mut m, "dx.op.rawBufferLoad.i32", row, read.clone(), Attr::ReadOnly);
    let load_float = func(&mut m, "dx.op.rawBufferLoad.f32", row_f, read, Attr::ReadOnly);
    let binary = func(&mut m, "dx.op.binary.i32", i32t, vec![i32t; 3], Attr::ReadNone);
    let tertiary = func(&mut m, "dx.op.tertiary.i32", i32t, vec![i32t; 4], Attr::ReadNone);
    let of_heap = func(&mut m, "dx.op.createHandleFromHeap", handle, vec![i32t, i32t, i1t, i1t], Attr::ReadNone);
    let annotate = func(&mut m, "dx.op.annotateHandle", handle, vec![i32t, handle, props], Attr::ReadNone);
    let input = func(&mut m, "dx.op.loadInput.i32", i32t, vec![i32t; 2], Attr::ReadNone);
    let out = func(&mut m, "dx.op.storeOutput.i32", void, vec![i32t; 2], Attr::NoUnwind);
    let barrier = func(&mut m, "dx.op.barrier", void, vec![i32t; 2], Attr::NoDuplicate);
    let lane_first = func(&mut m, "dx.op.waveReadLaneFirst.i32", i32t, vec![i32t; 2], Attr::NoUnwind);
    let main = m.func_ty(void, vec![]);
    m.ptr(main);
    m.function("main", main, None, true);
    let entry = m.new_block();
    let (raw, zero) = (m.i32(11), m.i32(0));
    let raw = m.aggregate(props, &[raw, zero]);
    Kit { m, entry, i32t, load, load_float, binary, tertiary, of_heap, annotate, raw, input, out, barrier, lane_first }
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

    /// `min(x, y)` of unsigned numbers: the bound the lowering puts on every offset and slot.
    fn min(&mut self, b: usize, x: V, y: u32) -> V {
        let (k, y) = (self.m.i32(40), self.m.i32(y));
        self.m.call(b, self.binary, vec![k, x, y])
    }

    /// `x * n + y`.
    fn mad(&mut self, b: usize, x: V, n: u32, y: u32) -> V {
        let (k, n, y) = (self.m.i32(49), self.m.i32(n), self.m.i32(y));
        self.m.call(b, self.tertiary, vec![k, x, n, y])
    }

    /// The handle of the raw view at `slot` of the heap.
    fn view(&mut self, b: usize, slot: V) -> V {
        let (heap, says, no) = (self.m.i32(218), self.m.i32(216), self.m.bool(false));
        let made = self.m.call(b, self.of_heap, vec![heap, slot, no, no]);
        self.m.call(b, self.annotate, vec![says, made, self.raw])
    }

    /// Whether `word` names a place in the title's heap: as the lowering asks it, or (`clean`) as
    /// the clean-up leaves that; and the word without its shift.
    fn place(&mut self, b: usize, word: V, clean: bool) -> (V, V) {
        let slot = self.by(b, Bin::And, word, !SHIFT_IN_WORD);
        let zero = self.m.i32(0);
        let place = if clean {
            self.m.cmp(b, pred::SLT, word, zero)
        } else {
            let top = self.by(b, Bin::LShr, slot, 31);
            self.m.cmp(b, pred::NE, top, zero)
        };
        (place, slot)
    }

    /// The view `word` names, with its shift.
    fn listed(&mut self, b: usize, word: V, clean: bool) -> Listed {
        let (place, slot) = self.place(b, word, clean);
        let own = self.m.i32(heap_view_slot());
        let picked = self.m.select(b, place, own, slot);
        let picked = self.min(b, picked, 999_999);
        let view = self.view(b, picked);
        let begins = self.by(b, Bin::Shl, slot, 4);
        let high = self.by(b, Bin::LShr, word, SHIFT_IN_WORD_AT - 2);
        let packed = self.by(b, Bin::And, high, 12);
        let shift = self.m.select(b, place, begins, packed);
        Listed { view, shift }
    }

    /// The constants `word` names: where they begin in their view in place of the shift.
    fn constants(&mut self, b: usize, word: V) -> Listed {
        let (place, slot) = self.place(b, word, true);
        let (own, zero) = (self.m.i32(heap_view_slot()), self.m.i32(0));
        let picked = self.m.select(b, place, own, slot);
        let view = self.view(b, picked);
        let begins = self.by(b, Bin::Shl, slot, 4);
        let shift = self.m.select(b, place, begins, zero);
        Listed { view, shift }
    }

    /// The `dwords` dwords at byte `at` of `view`, as they are.
    fn read_at(&mut self, b: usize, view: V, at: V, dwords: u32, float: bool) -> Vec<V> {
        let at = self.min(b, at, BOUND);
        let (k, none) = (self.m.i32(139), self.m.undef(self.i32t));
        let (mask, four) = (self.m.i8((1u8 << dwords) - 1), self.m.i32(4));
        let load = if float { self.load_float } else { self.load };
        let r = self.m.call(b, load, vec![k, view, at, none, mask, four]);
        let mut all = Vec::new();
        for lane in 0..dwords {
            let x = self.m.extract(b, r, lane);
            all.push(if float { self.m.cast(b, Cast::Bitcast, x, self.i32t) } else { x });
        }
        all
    }

    /// The same at byte `at` of what `of` names: moved by its shift, and left alone where that
    /// passes 2^32.
    fn read(&mut self, b: usize, of: Listed, at: V, dwords: u32, float: bool) -> Vec<V> {
        let moved = self.add(b, at, of.shift);
        let past = self.m.cmp(b, pred::IULT, moved, of.shift);
        let at = self.m.select(b, past, at, moved);
        self.read_at(b, of.view, at, dwords, float)
    }

    fn put(&mut self, b: usize, all: &[V]) {
        let k = self.m.i32(5);
        for &x in all {
            self.m.call(b, self.out, vec![k, x]);
        }
    }

    /// Something that may change what lies in memory.
    fn wait(&mut self, b: usize) {
        let (k, one) = (self.m.i32(80), self.m.i32(1));
        self.m.call(b, self.barrier, vec![k, one]);
    }

    /// `x` of the first of the lanes that are here.
    fn first_lane(&mut self, b: usize, x: V) -> V {
        let k = self.m.i32(118);
        self.m.call(b, self.lane_first, vec![k, x])
    }
}

/// The word of bytes that begin at byte `at` of the title's heap.
fn place(at: u32) -> u32 {
    CONSTANTS_IN_HEAP | at / 16
}

/// The word of the view at `slot`, that begins `shift` bytes early.
fn slot(slot: u32, shift: u32) -> u32 {
    slot | (shift / 4) << SHIFT_IN_WORD_AT
}

/// Where the title's heap ends: near its start, for reads to reach past it.
const HEAP: u32 = 0x1000;

/// The dword at byte `at` of what the raw view at `slot` shows, once memory may have changed
/// `changes` times; 0 past its end.
fn memory(slot: u32, at: u64, changes: u32) -> u32 {
    let end = if slot == heap_view_slot() { HEAP } else { 0x800 + 4 * slot };
    if at >= u64::from(end) {
        return 0;
    }
    (at as u32 / 4 + 1 + (slot << 16) + (changes << 24)).wrapping_mul(0x9E37_79B1) | 1
}

/// What a run leaves.
#[derive(Debug, Default)]
struct Ran {
    /// The values put out, in order.
    out: Vec<u32>,
    /// The fetches from memory, and how many of them were whole rows.
    fetches: u32,
    rows: u32,
    /// The answers of memory waited for, one after the other, before the last of the values is there.
    last: u32,
}

/// Runs `m` for one lane. A read of the view of rows that is not one of a whole one, or not through
/// the slot the host keeps for it, is a panic.
fn run(m: &Module, inputs: &[u32]) -> Ran {
    let many = m.insts.len();
    let (mut words, mut when) = (vec![None::<u32>; many], vec![0u32; many]);
    // The slot and the kind of each handle; the dwords of each read, and those fetched so far.
    let mut views = vec![(0u32, 0i64); many];
    let mut rows = vec![None::<([u32; 4], u32)>; many];
    let mut ran = Ran::default();
    let (mut b, mut from, mut now, mut changes) = (0usize, usize::MAX, 0u32, 0u32);
    let word = |words: &[Option<u32>], v: V| -> u32 {
        match v {
            V::Inst(i) => words[i as usize].expect("a value is made before it is read"),
            _ => m.int_k(v).map_or(0, |(_, k)| k as u32),
        }
    };
    let time = |when: &[u32], v: V| if let V::Inst(i) = v { when[i as usize] } else { 0 };
    for _ in 0..4000 {
        let joined: Vec<(u32, u32, u32)> = m.blocks[b]
            .phis
            .iter()
            .map(|&p| {
                let Op::Phi(incoming) = &m.insts[p as usize].op else {
                    panic!("a phi");
                };
                let x = incoming.iter().find(|x| x.1 == from).expect("a value for the way taken");
                (p, word(&words, x.0), time(&when, x.0))
            })
            .collect();
        for (p, x, t) in joined {
            (words[p as usize], when[p as usize]) = (Some(x), t.max(now));
        }
        for &i in &m.blocks[b].body {
            let op = &m.insts[i as usize].op;
            let mut there = now;
            for_each_operand(op, |v| there = there.max(time(&when, v)));
            let at = |v: V| word(&words, v);
            let x = match op {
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
                        op => panic!("{op:?}, which these programs do not make"),
                    }
                }
                Op::Cmp(p, x, y) => {
                    let (x, y) = (at(*x), at(*y));
                    u32::from(match *p {
                        pred::NE => x != y,
                        pred::IULT => x < y,
                        pred::SLT => (x as i32) < y as i32,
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
                Op::Extract(_, 4) => 0,
                &Op::Extract(V::Inst(r), lane) => {
                    let (row, fetched) = rows[r as usize].as_mut().expect("a read is made before a dword of it is taken");
                    ran.fetches += u32::from((*fetched >> lane) & 1 == 0);
                    *fetched |= 1 << lane;
                    row[lane as usize]
                }
                Op::Call(f, args) => {
                    let code = m.int_value(args[0]).expect("a dx.op code");
                    match m.funcs[*f as usize].name.as_str() {
                        "dx.op.createHandleFromHeap" => at(args[1]),
                        "dx.op.annotateHandle" => {
                            let V::Const(props) = args[2] else { panic!("a constant") };
                            let Const::Aggregate(of) = &m.consts[props as usize].1 else { panic!("two words") };
                            let Const::Int(kind) = m.consts[of[0] as usize].1 else { panic!("a number") };
                            views[i as usize] = (at(args[1]), kind);
                            0
                        }
                        "dx.op.rawBufferLoad.i32" | "dx.op.rawBufferLoad.f32" => {
                            there += 1;
                            let V::Inst(view) = args[1] else { panic!("a handle") };
                            let (slot, kind) = views[view as usize];
                            let (offset, mask, says) = (u64::from(at(args[2])), at(args[4]), at(args[5]));
                            assert!([1, 3, 7, 15].contains(&mask), "a mask with a gap: {mask:#b}");
                            // (a dword that was not asked for is none of the view's)
                            let mut row = [0xDEAD_BEEF; 4];
                            let raw = kind == 11;
                            if raw {
                                assert!(m.is_undef(args[3]) && says == 4);
                            } else {
                                assert_eq!((slot, kind, says), (row_view_slot(), i64::from(VIEW_OF_ROWS), 16));
                                assert_eq!(m.int_k(args[3]), Some((32, 0)), "from its first byte");
                                (ran.fetches, ran.rows) = (ran.fetches + 1, ran.rows + 1);
                            }
                            for lane in (0..4u64).filter(|&lane| (mask >> lane) & 1 != 0) {
                                row[lane as usize] = match raw {
                                    true => memory(slot, (offset & !3) + 4 * lane, changes),
                                    false => memory(heap_view_slot(), offset * 16 + 4 * lane, changes),
                                };
                            }
                            rows[i as usize] = Some((row, if raw { 0 } else { 15 }));
                            0
                        }
                        "dx.op.binary.i32" => {
                            assert_eq!(code, 40, "the one these programs make");
                            at(args[1]).min(at(args[2]))
                        }
                        "dx.op.tertiary.i32" => at(args[1]).wrapping_mul(at(args[2])).wrapping_add(at(args[3])),
                        "dx.op.loadInput.i32" => inputs[at(args[1]) as usize % inputs.len()],
                        // (one lane at a time)
                        "dx.op.waveReadLaneFirst.i32" => at(args[1]),
                        "dx.op.storeOutput.i32" => {
                            ran.out.push(at(args[1]));
                            ran.last = ran.last.max(there);
                            0
                        }
                        "dx.op.barrier" => {
                            changes += 1;
                            0
                        }
                        name => panic!("{name}, which these programs do not call"),
                    }
                }
                op => panic!("{op:?}, which these programs do not make"),
            };
            (words[i as usize], when[i as usize]) = (Some(x), there);
        }
        let next = match m.blocks[b].term {
            Some(Term::Br(t)) => t,
            Some(Term::CondBr(c, t, f)) => {
                now = now.max(time(&when, c));
                if word(&words, c) & 1 != 0 { t } else { f }
            }
            _ => return ran,
        };
        (from, b) = (b, next);
    }
    panic!("a program that does not end");
}

/// What the programs are given: numbers of records (the first ones, the last one before them, ones
/// whose bytes lie past 2^31 and 2^32) by words that name places in the heap (its start, near its
/// end, past it) and views of their own with each shift.
fn given() -> Vec<Vec<u32>> {
    let places = [0, 0x10, 0x230, HEAP - 0x40, HEAP - 0x10, HEAP, CONSTANTS_REACH as u32 - 16].map(place);
    let slots = [slot(5, 0), slot(6, 4), slot(7, 8), slot(9, 12)];
    let words: Vec<u32> = places.into_iter().chain(slots).collect();
    let mut all = Vec::new();
    for x in [0, 1, 2, 9, u32::MAX, u32::MAX - 1, 0x0200_0000, 0x0400_0000, 0x07FF_FFFF, 0x0800_0001] {
        for (n, &word) in words.iter().enumerate() {
            // (and another word, of the other kind)
            all.push(vec![x, word, words[(n + 7) % words.len()], 3]);
        }
    }
    all
}

fn in_heap(word: u32) -> bool {
    word & CONSTANTS_IN_HEAP != 0
}

/// `k`'s program with its reads by rows: what was done, and for each of `given` how it ran before
/// and after. What it puts out is what it did, with no more fetches, and made twice it is the same.
fn by_rows(k: &Kit, worth: u32, given: &[Vec<u32>]) -> (Rowed, Module, Vec<[Ran; 2]>) {
    let (mut m, mut again) = (k.m.clone(), k.m.clone());
    let done = m.read_whole_rows(worth);
    assert_eq!(again.read_whole_rows(worth), done);
    assert_eq!(again.write(), m.write(), "the same module every time");
    let runs = given
        .iter()
        .map(|x| {
            let (was, is) = (run(&k.m, x), run(&m, x));
            assert_eq!(was.out, is.out, "given {x:x?}");
            assert!(!was.out.is_empty(), "nothing put out");
            assert!(is.fetches <= was.fetches && was.rows == 0, "given {x:x?}: {} fetches for {}", is.fetches, was.fetches);
            [was, is]
        })
        .collect();
    (done, m, runs)
}

/// That nothing was done to `k`'s program: its bytes are the same.
fn left_alone(k: &Kit) {
    let (done, m, _) = by_rows(k, 1, &given());
    assert_eq!(done, Rowed::default());
    assert_eq!(m.write(), k.m.write(), "the module as it was");
}

#[test]
fn a_record_is_read_by_rows_where_it_lies_in_the_heap() {
    for clean in [false, true] {
        let mut k = kit();
        let e = k.entry;
        let (x, word) = (k.given(e, 0), k.given(e, 1));
        let list = k.listed(e, word, clean);
        let record = k.by(e, Bin::Mul, x, 64);
        let mut all = k.read(e, list, record, 4, false);
        // (dwords as floats among the others; the one at 32 is alone in its row)
        for (field, dwords, float) in [(16, 3, true), (48, 2, false), (32, 1, true), (60, 1, true)] {
            let at = k.mad(e, x, 64, field);
            all.extend(k.read(e, list, at, dwords, float));
        }
        k.put(e, &all);
        k.m.terminate(e, Term::Ret);
        let given = given();
        let (done, m, runs) = by_rows(&k, 7, &given);
        assert_eq!(done, Rowed { reads: 4, dwords: 10, rows: 3, tests: 1 });
        assert_eq!(m.blocks.len(), 4);
        for (x, [was, is]) in given.iter().zip(&runs) {
            let (fetches, rows) = if in_heap(x[1]) { (4, 3) } else { (11, 0) };
            assert_eq!((was.fetches, is.fetches, is.rows), (11, fetches, rows), "given {x:x?}");
            assert_eq!((was.last, is.last), (1, 1));
        }
        // One phi for each dword taken, and the test is the one the view is picked by.
        assert_eq!(m.blocks[3].phis.len(), 10);
        assert!(matches!(m.blocks[e].term, Some(Term::CondBr(V::Inst(_), 1, 2))));
        // The seven fetches it spares are not worth a test that has to spare eight.
        assert_eq!(by_rows(&k, 8, &given).0, Rowed::default());
    }
}

#[test]
fn a_read_between_two_rows_takes_both() {
    // (the reads' offsets, of a record of 32 bytes or of none; the rows they are)
    let one = |fields: &[u32], known: Option<u32>, rows: u32| {
        let mut k = kit();
        let e = k.entry;
        let (x, word) = (k.given(e, 0), k.given(e, 1));
        let list = k.listed(e, word, true);
        let x = match known {
            Some(most) => k.by(e, Bin::And, x, most),
            None => x,
        };
        let mut all = Vec::new();
        for &field in fields {
            let at = match known {
                Some(0) => k.m.i32(field),
                // (a product and a sum: the most that a multiply-add can be is not worked out)
                Some(_) => {
                    let record = k.by(e, Bin::Shl, x, 5);
                    k.by(e, Bin::Add, record, field)
                }
                None => k.mad(e, x, 32, field),
            };
            all.extend(k.read(e, list, at, 4, false));
        }
        k.put(e, &all);
        k.m.terminate(e, Term::Ret);
        let (done, ..) = by_rows(&k, 1, &given());
        let reads = fields.len() as u32;
        assert_eq!(done, Rowed { reads, dwords: 4 * reads, rows, tests: 1 }, "{fields:?} of {known:?}");
    };
    // At a fixed place, the second row is the one of who begins in it, first or last.
    one(&[8, 16], Some(0), 2);
    one(&[16, 8], Some(0), 2);
    one(&[4, 20, 36], Some(0), 4);
    // Of records not too far on, too.
    one(&[24, 32], Some(0xFF), 2);
    // Of any record it is not: the one before the first is outside the view, whole, also where its
    // last dwords would be the first ones in it (`given` has that record).
    one(&[24, 32], None, 3);
    one(&[32, 24], None, 3);
    // Two that begin in one row go on into the same one.
    one(&[24, 28], None, 2);
}

#[test]
fn a_shift_that_is_no_place_may_pass_2_to_the_32() {
    // The heap's view, and a shift of whole rows that is not where the word's bytes begin. One of
    // 2^32 - 16 puts the first read outside the view, whole, and leaves the second at byte 16 of it:
    // what the first has of the row after its own is not what the second reads.
    let mut k = kit();
    let e = k.entry;
    let (x, word) = (k.given(e, 0), k.given(e, 1));
    let list = k.listed(e, word, true);
    let moved = Listed { view: list.view, shift: k.by(e, Bin::Shl, x, 4) };
    let mut all = Vec::new();
    for at in [8, 16] {
        let at = k.m.i32(at);
        all.extend(k.read(e, moved, at, 4, false));
    }
    k.put(e, &all);
    k.m.terminate(e, Term::Ret);
    let given = given();
    assert!(given.iter().any(|x| x[0] == u32::MAX && in_heap(x[1])), "the shift of 2^32 - 16");
    let (done, ..) = by_rows(&k, 1, &given);
    assert_eq!(done, Rowed { reads: 2, dwords: 8, rows: 3, tests: 1 });
}

#[test]
fn a_tables_constants_are_read_by_rows() {
    let mut k = kit();
    let e = k.entry;
    let (x, word) = (k.given(e, 0), k.given(e, 1));
    let block = k.constants(e, word);
    let mut all = Vec::new();
    for row in [0u32, 3] {
        let at = k.by(e, Bin::Add, block.shift, row * 16);
        all.extend(k.read_at(e, block.view, at, 4, true));
    }
    // (a row by number, and the one after it)
    let row = k.by(e, Bin::Shl, x, 4);
    let at = k.add(e, block.shift, row);
    all.extend(k.read_at(e, block.view, at, 3, true));
    let next = k.by(e, Bin::Add, at, 16);
    all.extend(k.read_at(e, block.view, next, 2, true));
    k.put(e, &all);
    k.m.terminate(e, Term::Ret);
    let (done, ..) = by_rows(&k, 2, &given());
    assert_eq!(done, Rowed { reads: 4, dwords: 13, rows: 4, tests: 1 });
}

#[test]
fn a_change_of_memory_parts_the_reads() {
    for (dwords, tests) in [(4, 2), (1, 0)] {
        let mut k = kit();
        let e = k.entry;
        let (x, word) = (k.given(e, 0), k.given(e, 1));
        let list = k.listed(e, word, true);
        let record = k.by(e, Bin::Shl, x, 4);
        let mut all = k.read(e, list, record, dwords, false);
        k.wait(e);
        // (the same row again, which may hold something else by now)
        let last = k.by(e, Bin::Add, record, 16 - 4 * dwords);
        all.extend(k.read(e, list, last, dwords, false));
        k.put(e, &all);
        k.m.terminate(e, Term::Ret);
        let (done, ..) = by_rows(&k, 1, &given());
        assert_eq!(done, Rowed { reads: tests, dwords: 4 * tests, rows: tests, tests });
    }
}

#[test]
fn a_question_to_the_other_lanes_parts_the_reads() {
    for (dwords, tests) in [(4, 2), (1, 0)] {
        let mut k = kit();
        let e = k.entry;
        let (x, word) = (k.given(e, 0), k.given(e, 1));
        let list = k.listed(e, word, true);
        let record = k.by(e, Bin::Shl, x, 4);
        let mut all = k.read(e, list, record, dwords, false);
        all.push(k.first_lane(e, x));
        // (the same row again)
        let last = k.by(e, Bin::Add, record, 16 - 4 * dwords);
        all.extend(k.read(e, list, last, dwords, false));
        k.put(e, &all);
        k.m.terminate(e, Term::Ret);
        let (done, m, _) = by_rows(&k, 1, &given());
        assert_eq!(done, Rowed { reads: tests, dwords: 4 * tests, rows: tests, tests });
        // It is asked where all the lanes are again: after the first test's two ways have met, and
        // before the second test.
        let asks = |b: usize| {
            let ask = |i: u32| matches!(m.call_of(V::Inst(i)), Some(("dx.op.waveReadLaneFirst.i32", _)));
            m.blocks[b].body.iter().filter(|&&i| ask(i)).count()
        };
        assert_eq!(asks(if tests == 0 { e } else { 3 }), 1, "{dwords} dwords");
    }
}

#[test]
fn no_read_waits_for_one_it_did_not_wait_for() {
    // The second read's place comes out of the first; the third needs neither.
    let mut k = kit();
    let e = k.entry;
    let (x, word) = (k.given(e, 0), k.given(e, 1));
    let list = k.listed(e, word, true);
    let record = k.by(e, Bin::Shl, x, 4);
    let first = k.read(e, list, record, 4, false);
    let index = k.by(e, Bin::And, first[1], 0x3F);
    let there = k.by(e, Bin::Shl, index, 5);
    let second = k.read(e, list, there, 4, false);
    let next = k.by(e, Bin::Add, record, 32);
    let third = k.read(e, list, next, 4, false);
    k.put(e, &[first, second, third].concat());
    k.m.terminate(e, Term::Ret);
    let given = given();
    let (done, _, runs) = by_rows(&k, 1, &given);
    assert_eq!(done, Rowed { reads: 3, dwords: 12, rows: 3, tests: 2 }, "the first and the third behind one");
    assert!(runs.iter().all(|[was, is]| (was.last, is.last) == (2, 2)));

    // Past a change of memory: a read that needs the first, still on its way, and one that does
    // not, each with a test of its own.
    let mut k = kit();
    let e = k.entry;
    let (x, word, other) = (k.given(e, 0), k.given(e, 1), k.given(e, 2));
    let (list, others) = (k.listed(e, word, true), k.listed(e, other, true));
    let record = k.by(e, Bin::Shl, x, 4);
    let first = k.read(e, list, record, 4, false);
    k.wait(e);
    let next = k.by(e, Bin::Add, record, 32);
    let second = k.read(e, list, next, 4, false);
    let index = k.by(e, Bin::And, first[1], 0x3F);
    let there = k.by(e, Bin::Shl, index, 5);
    let third = k.read(e, list, there, 4, false);
    // (of another word: it goes ahead of the second's test, and is found again there)
    let fourth = k.read(e, others, next, 4, false);
    k.put(e, &[first, second, third, fourth].concat());
    k.m.terminate(e, Term::Ret);
    let (done, m, runs) = by_rows(&k, 1, &given);
    assert_eq!(done, Rowed { reads: 4, dwords: 16, rows: 4, tests: 4 });
    assert_eq!(m.blocks.len(), 1 + 3 * 4);
    assert!(runs.iter().all(|[was, is]| (was.last, is.last) == (2, 2)));
}

#[test]
fn a_loop_comes_back_from_where_the_two_ways_meet() {
    let mut k = kit();
    let e = k.entry;
    let (x, word) = (k.given(e, 0), k.given(e, 1));
    let list = k.listed(e, word, true);
    let base = k.by(e, Bin::Shl, x, 6);
    let (body, exit) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(e, Term::Br(body));
    let (pass, at) = (k.m.phi(body, k.i32t), k.m.phi(body, k.i32t));
    let mut all = k.read(body, list, at, 4, false);
    let half = k.by(body, Bin::Or, at, 8);
    all.extend(k.read(body, list, half, 2, false));
    k.put(body, &all);
    let (turn, next) = (k.by(body, Bin::Add, pass, 1), k.by(body, Bin::Add, at, 32));
    let (zero, four) = (k.m.i32(0), k.m.i32(4));
    let more = k.m.cmp(body, pred::IULT, turn, four);
    k.m.set_phi(pass, vec![(zero, e), (turn, body)]);
    k.m.set_phi(at, vec![(base, e), (next, body)]);
    k.m.terminate(body, Term::CondBr(more, body, exit));
    k.m.terminate(exit, Term::Ret);
    let given = given();
    let (done, m, runs) = by_rows(&k, 1, &given);
    // (the second is the last half of the first: `at | 8` is `at + 8`)
    assert_eq!(done, Rowed { reads: 2, dwords: 6, rows: 1, tests: 1 });
    let Op::Phi(incoming) = &m.insts[m.blocks[body].phis[0] as usize].op else { panic!("a phi") };
    assert!(incoming.iter().all(|x| x.1 != body), "{incoming:?}");
    for (x, [was, is]) in given.iter().zip(&runs) {
        assert_eq!((was.fetches, is.fetches), (24, if in_heap(x[1]) { 4 } else { 24 }));
    }
}

#[test]
fn what_cannot_be_shown_stays() {
    // Records of twelve bytes: where in a row one begins is not known.
    let mut k = kit();
    let e = k.entry;
    let (x, word, other) = (k.given(e, 0), k.given(e, 1), k.given(e, 2));
    let (list, others) = (k.listed(e, word, true), k.listed(e, other, true));
    let record = k.by(e, Bin::Mul, x, 12);
    let mut all = k.read(e, list, record, 3, false);
    // One view with the shift of another.
    let row = k.by(e, Bin::Shl, x, 4);
    let mixed = Listed { view: list.view, shift: others.shift };
    all.extend(k.read(e, mixed, row, 4, false));
    // A view named by its slot alone, the heap's own among them.
    for slot in [heap_view_slot(), 5] {
        let slot = k.m.i32(slot);
        let view = k.view(e, slot);
        all.extend(k.read_at(e, view, row, 4, false));
    }
    // One picked by the word, and not between the heap's own and the word's.
    let (place, slot) = k.place(e, word, true);
    let seven = k.m.i32(7);
    let picked = k.m.select(e, place, seven, slot);
    let view = k.view(e, picked);
    all.extend(k.read(e, Listed { view, shift: list.shift }, row, 4, false));
    // Dwords of rows of their own.
    for n in 0..3 {
        let at = k.mad(e, x, 64, 20 * n);
        all.extend(k.read(e, list, at, 1, false));
    }
    k.put(e, &all);
    k.m.terminate(e, Term::Ret);
    left_alone(&k);

    // A read that is asked whether its bytes were there.
    let mut k = kit();
    let e = k.entry;
    let (x, word) = (k.given(e, 0), k.given(e, 1));
    let list = k.listed(e, word, true);
    let row = k.by(e, Bin::Shl, x, 4);
    let four = k.read(e, list, row, 4, false);
    let V::Inst(taker) = four[0] else { panic!("a dword") };
    let Op::Extract(read, 0) = k.m.insts[taker as usize].op else { panic!("the first of them") };
    let status = k.m.extract(e, read, 4);
    k.put(e, &four);
    k.put(e, &[status]);
    k.m.terminate(e, Term::Ret);
    left_alone(&k);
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

/// `steps` more things in block `b`: values made of those of `pool`, changes of memory now and
/// then, and reads at fields of records of them through the views of `lists`; the dwords read are
/// put out at the end, and some go back into the pool.
fn grow(k: &mut Kit, r: &mut Random, b: usize, pool: &mut Vec<V>, lists: &[Listed], steps: u32) {
    let mut out = Vec::new();
    for _ in 0..steps {
        let (x, y) = (r.of(pool), r.of(pool));
        match r.draw(12) {
            0 => pool.push(k.add(b, x, y)),
            1 => {
                let c = r.of(&[1, 4, 12, 16, 48, u32::MAX, u32::MAX - 15]);
                pool.push(k.by(b, Bin::Add, x, c));
            }
            2 => {
                let most = r.of(&[7, 0xFF, 0xFFFF]);
                pool.push(k.by(b, Bin::And, x, most));
            }
            3 => {
                let less = k.m.cmp(b, pred::IULT, x, y);
                pool.push(k.m.select(b, less, x, y));
            }
            4 if r.draw(3) == 0 => k.wait(b),
            _ => {
                let (list, size) = (r.of(lists), r.of(&[4, 12, 16, 16, 32, 48, 64, 80]));
                let record = match r.draw(3) {
                    0 => k.by(b, Bin::Mul, x, size),
                    1 => k.by(b, Bin::Shl, x, size.trailing_zeros()),
                    _ => k.m.i32(size),
                };
                for _ in 0..=r.draw(4) {
                    let (field, dwords, float) = (4 * r.draw(16), 1 + r.draw(4), r.draw(3) == 0);
                    let at = k.by(b, r.of(&[Bin::Add, Bin::Add, Bin::Or, Bin::Sub]), record, field);
                    let row = k.read(b, list, at, dwords, float);
                    if r.draw(3) == 0 {
                        pool.push(r.of(&row));
                    }
                    out.extend(row);
                }
            }
        }
    }
    k.put(b, &out);
}

/// A random program: a block, a branch whose two sides meet, a loop of three passes that carries
/// values round, and a block after it; through the views of two words.
fn random_program(seed: u32) -> Kit {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut k = kit();
    let e = k.entry;
    let mut pool = vec![k.given(e, 0), k.given(e, 3)];
    let mut lists = Vec::new();
    for n in [1, 2] {
        let word = k.given(e, n);
        let clean = r.draw(2) == 0;
        lists.push(k.listed(e, word, clean));
        lists.push(k.constants(e, word));
    }
    grow(&mut k, &mut r, e, &mut pool, &lists, 5);

    let (left, right, meet) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
    let (x, y) = (r.of(&pool), r.of(&pool));
    let way = k.m.cmp(e, pred::IULT, x, y);
    k.m.terminate(e, Term::CondBr(way, left, right));
    let mut sides = Vec::new();
    for side in [left, right] {
        let mut own = pool.clone();
        grow(&mut k, &mut r, side, &mut own, &lists, 4);
        k.m.terminate(side, Term::Br(meet));
        sides.push(own);
    }
    for _ in 0..2 {
        let p = k.m.phi(meet, k.i32t);
        let (x, y) = (r.of(&sides[0]), r.of(&sides[1]));
        k.m.set_phi(p, vec![(x, left), (y, right)]);
        pool.push(p);
    }
    grow(&mut k, &mut r, meet, &mut pool, &lists, 4);

    let (body, exit) = (k.m.new_block(), k.m.new_block());
    k.m.terminate(meet, Term::Br(body));
    let pass = k.m.phi(body, k.i32t);
    let mut carried = Vec::new();
    for _ in 0..2 {
        carried.push((k.m.phi(body, k.i32t), r.of(&pool)));
    }
    pool.push(pass);
    pool.extend(carried.iter().map(|x| x.0));
    grow(&mut k, &mut r, body, &mut pool, &lists, 6);
    let next = k.by(body, Bin::Add, pass, 1);
    let (zero, three) = (k.m.i32(0), k.m.i32(3));
    let more = k.m.cmp(body, pred::IULT, next, three);
    k.m.set_phi(pass, vec![(zero, meet), (next, body)]);
    for (p, first) in carried {
        let again = r.of(&pool);
        k.m.set_phi(p, vec![(first, meet), (again, body)]);
    }
    k.m.terminate(body, Term::CondBr(more, body, exit));
    grow(&mut k, &mut r, exit, &mut pool, &lists, 4);
    let last = r.of(&pool);
    k.put(exit, &[last]);
    k.m.terminate(exit, Term::Ret);
    k
}

#[test]
fn random_programs_read_the_same() {
    let mut all = Rowed::default();
    // The fetches and the waits of the runs whose words both name places, before and after.
    let (mut fetches, mut waits) = ([0u64; 2], [0u64; 2]);
    let given = given();
    for seed in 0..1500 {
        let k = random_program(seed);
        let mut r = Random(seed | 0x5EED_0000);
        let some: Vec<Vec<u32>> = (0..12).map(|_| given[r.draw(given.len() as u32) as usize].clone()).collect();
        let (done, _, runs) = by_rows(&k, 1 + seed % 3, &some);
        all.reads += done.reads;
        all.dwords += done.dwords;
        all.rows += done.rows;
        all.tests += done.tests;
        for (x, run) in some.iter().zip(&runs) {
            if in_heap(x[1]) && in_heap(x[2]) {
                for (n, ran) in run.iter().enumerate() {
                    fetches[n] += u64::from(ran.fetches);
                    waits[n] += u64::from(ran.last);
                }
            }
        }
    }
    assert!(all.tests > 3000 && all.reads > 2 * all.tests && all.dwords > 2 * all.rows, "{all:?}");
    assert!(fetches[1] * 10 < fetches[0] * 8, "{fetches:?} fetches");
    // (what a block before asked for may be on its way still, and is not waited for by name)
    assert!(waits[1] * 100 < waits[0] * 103, "{waits:?} answers waited for");
}
