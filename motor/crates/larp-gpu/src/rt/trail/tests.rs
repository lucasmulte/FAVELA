// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente RT em trilho (22/12/2026). Desenho e codigo nossos.

use super::*;
use std::sync::atomic::AtomicBool;

// ---- the line ----

/// Calls of (name, value); a batch is what was made, in order. A call that names one with
/// `STUCK` waits for [`GO`], one that names `BAD` panics; a barrier is one of [`BARRIER`].
struct Names;
const STUCK: u64 = 1 << 32;
const BAD: u64 = 1 << 33;
const BARRIER: u64 = 1 << 34;
static GO: AtomicBool = AtomicBool::new(false);
/// All that was made, in the order it was, whatever the batch.
static ORDER: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

impl Maker for Names {
    type Call = Vec<(u64, u64)>;
    type Work = Vec<(u64, u64)>;
    type Barrier = u64;
    type Out = Vec<(u64, u64)>;

    fn add(work: &mut Self::Work, call: Self::Call) {
        for (name, value) in call {
            assert!(name != BAD, "a call that does not come through");
            while name & STUCK != 0 && !GO.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            work.push((name, value));
        }
    }

    fn barrier(work: &mut Self::Work, barrier: u64) {
        work.push((BARRIER, barrier));
    }

    fn finish(work: Self::Work) -> Option<Self::Out> {
        ORDER.lock().unwrap_or_else(|e| e.into_inner()).extend(&work);
        Some(work)
    }
}

fn names_line(name: &str) -> &'static Line<Names> {
    Box::leak(Box::new(Line::start(name).expect("a thread")))
}

fn call(open: &mut Open<Names>, all: &[(u64, u64)]) {
    let names: Vec<u64> = all.iter().map(|c| c.0).collect();
    open.call(&names, all.to_vec());
}

#[test]
fn a_batch_runs_behind_what_was_recorded_before_it_and_ahead_of_what_uses_it() {
    let line = names_line("trail-test-order");
    let mut open = line.open();
    call(&mut open, &[(1, 10), (2, 20)]);
    open.barrier(7);
    call(&mut open, &[(3, 30)]);
    let batch = open.batch();
    // The title goes on, records what traces the structures, and only then seals: the
    // submission waits for the batch and runs it between the two.
    drop(open);
    let made = batch.take().expect("made");
    // The title's barrier ahead of the call behind it.
    assert_eq!(made, [(1, 10), (2, 20), (BARRIER, 7), (3, 30)]);
    // Taken once.
    assert_eq!(batch.take(), None);
    let lists = woven(vec!["skinning"], vec![(1, Some("updates"))]);
    assert_eq!([lists, vec!["tracing"]].concat(), ["skinning", "updates", "tracing"]);
}

#[test]
fn the_batches_of_a_list_go_each_in_its_place() {
    let of = |trails| woven(vec!["a", "b", "c"], trails);
    assert_eq!(of(vec![]), ["a", "b", "c"]);
    assert_eq!(of(vec![(1, Some("1")), (2, Some("2"))]), ["a", "1", "b", "2", "c"]);
    // Two at one place in their order; one at the end; one that became nothing.
    assert_eq!(of(vec![(1, Some("1")), (1, Some("2")), (3, Some("3"))]), ["a", "1", "2", "b", "c", "3"]);
    assert_eq!(of(vec![(1, None), (3, Some("3"))]), ["a", "b", "c", "3"]);
    assert_eq!(woven(vec![], vec![(0, Some("1"))]), ["1"]);
}

#[test]
fn a_second_update_of_a_structure_is_made_behind_the_first() {
    let line = names_line("trail-test-again");
    let mut first = line.open();
    call(&mut first, &[(71, 1), (72, 1)]);
    assert!(first.takes(&[73], MOST));
    // Not in the same batch: its builds run beside each other.
    assert!(!first.takes(&[73, 72], MOST));
    assert!(!first.takes(&[73], 2));
    let a = first.batch();
    drop(first);
    let mut second = line.open();
    call(&mut second, &[(72, 2)]);
    let b = second.batch();
    drop(second);
    // (Taken in the other order: made in theirs all the same.)
    assert_eq!(b.take().expect("made"), [(72, 2)]);
    assert_eq!(a.take().expect("made"), [(71, 1), (72, 1)]);
    let order: Vec<(u64, u64)> =
        ORDER.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|o| (71..=72).contains(&o.0)).collect();
    assert_eq!(order, [(71, 1), (72, 1), (72, 2)]);
}

#[test]
fn who_builds_copies_or_frees_a_structure_waits_for_its_update_and_no_other() {
    let line = names_line("trail-test-wait");
    let still = |hit: &dyn Fn(u64) -> bool| {
        let (waited, held) = line.still(hit);
        (waited, held.is_some())
    };
    assert_eq!(still(&|_| true), (false, false), "nothing under way");
    let mut open = line.open();
    call(&mut open, &[(STUCK | 5, 0)]);
    assert!(open.writes(&[4, STUCK | 5]) && !open.writes(&[4]));
    let batch = open.batch();
    drop(open);
    assert_eq!(still(&|n| n == 6), (false, false), "another structure");
    let waits = std::thread::spawn(move || {
        let (waited, held) = line.still(|n| n == STUCK | 5);
        (waited, held.is_some())
    });
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(!waits.is_finished() && !batch.is_made());
    GO.store(true, Ordering::Release);
    assert_eq!(waits.join().expect("no panic"), (true, false));
    assert!(batch.is_made());
    assert_eq!(still(&|_| true), (false, false));
}

#[test]
fn nothing_is_made_while_a_structure_of_an_open_batch_changes() {
    let line = names_line("trail-test-still");
    let made = |name| ORDER.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|o| o.0 == name).count();
    let mut open = line.open();
    call(&mut open, &[(91, 1)]);
    let batch = open.batch();
    // The title frees it: not waited for until who knows when, and the thread stands.
    let (_, held) = line.still(|n| n == 91);
    assert!(held.is_some());
    drop(open);
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(!batch.is_made() && made(91) == 0);
    drop(held);
    assert_eq!(batch.take(), Some(vec![(91, 1)]));
}

#[test]
fn a_batch_that_does_not_come_through_holds_nobody() {
    let line = names_line("trail-test-bad");
    let mut open = line.open();
    call(&mut open, &[(1, 1)]);
    call(&mut open, &[(BAD, 1)]);
    call(&mut open, &[(2, 1)]);
    let batch = open.batch();
    drop(open);
    assert_eq!(batch.take(), None);
    // And the thread goes on; a batch of no call is one.
    let next = line.open();
    let batch = next.batch();
    drop(next);
    assert_eq!(batch.take(), Some(vec![]));
}

#[test]
fn structures_are_recorded_a_group_at_a_time() {
    assert_eq!(group_of(None), 128);
    assert_eq!(group_of(Some("?")), 128);
    assert_eq!(group_of(Some(" 64 ")), 64);
    assert_eq!(group_of(Some("0")), usize::MAX, "all at the seal");
}

// ---- the note ----

/// Build descriptions and their geometries in memory, as the title lays them out.
struct Title {
    call: Vec<u8>,
    geometries: Vec<Vec<u8>>,
    transform: Box<[f32; 12]>,
}

const DEST: u64 = 0x4000_0100;

impl Title {
    /// Updates of `n` structures of two geometries, the first of them placed.
    fn new(n: u64) -> Title {
        let transform = Box::new([1.0f32; 12]);
        let at = std::ptr::from_ref(&*transform) as u64;
        let mut t = Title { call: Vec::new(), geometries: Vec::new(), transform };
        for i in 0..n {
            let mut g = Title::geometry(at, 300, 0x10_0000 + i, 0x20_0000);
            g.extend(Title::geometry(0, 6, 0x30_0000, 0x40_0000 + i));
            let mut d = vec![0u8; 80];
            d[0..8].copy_from_slice(&(DEST + i * 256).to_le_bytes());
            d[8..12].copy_from_slice(&1u32.to_le_bytes());
            d[12..16].copy_from_slice(&0x21u32.to_le_bytes());
            d[16..20].copy_from_slice(&2u32.to_le_bytes());
            d[24..32].copy_from_slice(&(g.as_ptr() as u64).to_le_bytes());
            d[0x28..0x30].copy_from_slice(&(0x9000 + i * 256).to_le_bytes());
            t.call.extend(d);
            t.geometries.push(g);
        }
        t
    }

    fn geometry(transform: u64, indices: u32, ib: u64, vb: u64) -> Vec<u8> {
        let mut b = Vec::new();
        for w in [0u32, 1] {
            b.extend(w.to_le_bytes());
        }
        b.extend(transform.to_le_bytes());
        for w in [57u32, 6, indices, 100] {
            b.extend(w.to_le_bytes());
        }
        for q in [ib, vb, 12] {
            b.extend(q.to_le_bytes());
        }
        b
    }

    fn read(&self) -> Result<(Vec<Update>, Vec<u64>), Why> {
        read(self.call.len() as u64 / 80, self.call.as_ptr() as u64)
    }

    fn put(&mut self, at: usize, v: u32) {
        self.call[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

#[test]
fn a_note_stands_when_the_title_writes_its_memory_again() {
    let mut t = Title::new(3);
    let (updates, scratches) = t.read().unwrap_or_else(|w| panic!("{w:?}"));
    // The call returned: the title's stack, its records and its transform hold other things.
    t.call.fill(0xEE);
    t.geometries.iter_mut().for_each(|g| g.fill(0xEE));
    *t.transform = [f32::NAN; 12];
    assert_eq!(scratches, [0x9000, 0x9100, 0x9200]);
    assert_eq!(updates.len(), 3);
    for (i, u) in updates.iter().enumerate() {
        let i = i as u64;
        assert_eq!((u.dest, u.flags, u.scratch), (DEST + i * 256, 0x21, 0x9000 + i * 256));
        let [(a, placed), (b, free)] = &u.geometries[..] else { panic!("two geometries") };
        assert_eq!((a.indices, a.vertices, a.ib, a.vb, a.stride), (300, 100, 0x10_0000 + i, 0x20_0000, 12));
        assert_eq!((b.indices, b.vertices, b.ib, b.vb), (6, 100, 0x30_0000, 0x40_0000 + i));
        assert_eq!(*placed, Some([1.0f32.to_bits(); 12]));
        assert!(free.is_none());
        // What its copy of positions must hold.
        assert_eq!(copy_len(u.geometries.iter().map(|g| &g.0.desc)), (4 * 4 + 36 * 102, 102));
    }
}

#[test]
fn what_is_no_update_in_place_goes_the_old_way() {
    assert!(Title::new(2).read().is_ok());
    assert_eq!(read(0, 0).err(), Some(Why::Other));
    assert_eq!(read(1, 0).err(), Some(Why::Unreadable));
    let changed = |change: &dyn Fn(&mut Title)| {
        let mut t = Title::new(2);
        change(&mut t);
        t.read().err()
    };
    // Of the second structure: one is enough for the whole call.
    assert_eq!(changed(&|t| t.put(80 + 8, 0)), Some(Why::Other), "a top level");
    assert_eq!(changed(&|t| t.put(80 + 12, 0x01)), Some(Why::Other), "a full build");
    assert_eq!(changed(&|t| t.put(80 + 16, 0)), Some(Why::Other), "no geometry");
    assert_eq!(changed(&|t| t.put(80 + 20, 1)), Some(Why::Other), "a layout of pointers");
    assert_eq!(changed(&|t| t.put(80 + 0x30, 1)), Some(Why::Other), "a size asked");
    assert_eq!(changed(&|t| t.put(80, 0)), Some(Why::Other), "no name");
    assert_eq!(changed(&|t| t.put(80, DEST as u32)), Some(Why::Twice));
    assert_eq!(changed(&|t| t.put(80 + 28, 0x1_0000)), Some(Why::Unreadable), "geometries at no memory");
    assert_eq!(changed(&|t| t.geometries[1][0] = 1), Some(Why::Geometry), "boxes");
    assert_eq!(changed(&|t| t.geometries[1][16] = 3), Some(Why::Geometry), "an index format of none");
    assert_eq!(changed(&|t| t.transform[7] = f32::INFINITY), Some(Why::Geometry), "a transform built empty for");
}

#[test]
fn only_a_structure_an_update_leaves_in_place_takes_one() {
    let need = (4000, 100);
    assert!(stands(false, true, true, false, Some(4000), need));
    assert!(stands(false, true, true, false, Some(8000), need));
    assert!(stands(false, true, true, false, None, (16, 0)), "no triangle, no copy");
    assert!(!stands(true, true, true, false, Some(4000), need), "a top level");
    assert!(!stands(false, false, true, false, Some(4000), need), "built without ALLOW_UPDATE");
    assert!(!stands(false, true, false, false, Some(4000), need), "a prebuilt one's slab");
    assert!(!stands(false, true, true, true, Some(4000), need), "one with a geometry built empty");
    assert!(!stands(false, true, true, false, None, need), "no copy of positions: one would be made now");
    assert!(!stands(false, true, true, false, Some(3999), need), "a copy too small: it would move");
}
