//! The bench ([`bench`]), apart from the engine's run and never run by
//! itself, and the sends it takes.

use super::queues::{Engine, alone, queued};
use super::*;

/// The copies of a file of `LARP_FEED_SCATTER_CENSUS`, as it writes them.
fn census(text: &str) -> Vec<Span> {
    let after = |line: &str, key: &str| -> Option<u64> {
        let rest = &line[line.find(key)? + key.len()..];
        rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse().ok()
    };
    text.lines()
        .filter_map(|line| {
            Some(Span {
                source: after(line, "\"arena")? as u32,
                src: after(line, "\"src\":")?,
                dst: after(line, "\"dst\":")?,
                len: after(line, "\"size\":")?,
            })
        })
        .collect()
}

#[test]
fn a_census_file_is_read_as_it_is_written() {
    let text = "[\n{\"source\":\"arena0\",\"src\":0,\"dst\":4096,\"size\":64}\n,{\"source\":\"arena1\",\"src\":128,\"dst\":0,\"size\":12}\n]\n";
    assert_eq!(census(text), [
        Span { source: 0, src: 0, dst: 4_096, len: 64 },
        Span { source: 1, src: 128, dst: 0, len: 12 },
    ]);
}

/// `copies` with the lines of the card buffer ([`order::LINE`]) none of them
/// touches taken out, so that a send of a few places in a heap of gigabytes
/// fits in a small one: the same overlaps, gaps in a line and phases.
fn drawn_together(copies: &mut [Span]) {
    let lines = |c: &Span| c.dst / order::LINE..=(c.dst + c.len.max(1) - 1) / order::LINE;
    let touched: std::collections::BTreeSet<u64> = copies.iter().flat_map(lines).collect();
    let place: std::collections::BTreeMap<u64, u64> = touched.into_iter().zip(0..).collect();
    for c in copies {
        c.dst = place[&(c.dst / order::LINE)] * order::LINE + c.dst % order::LINE;
    }
}

#[test]
fn a_send_drawn_together_keeps_what_its_copies_share() {
    let l = order::LINE;
    let of = |dst, len| Span { source: 0, src: 0, dst, len };
    let mut some = [of(9 * l + 8, 16), of(5 * l - 4, 8), of(9 * l + 16, 2 * l), of(1 << 32, 4)];
    drawn_together(&mut some);
    assert_eq!(some, [of(2 * l + 8, 16), of(l - 4, 8), of(2 * l + 16, 2 * l), of(5 * l, 4)]);
}

/// Copies of an assumed send, those of them that write over others of it, and
/// one in how many of the first is off the dword.
const ASSUMED: usize = 1_570;
const OVER: usize = 275;
const LOOSE: u64 = 32;

/// A send as the deque scene's were counted (22/12, `M-base-mede.log`: 14.9
/// thousand copies in 9.5 sends a frame). Known from there: 18% begin before
/// where those ahead of them end, 21% within 64 bytes behind (34 on average),
/// 59% within 4096 (198 on average), 1% further. ASSUMED: the lengths (about
/// a kilobyte on average); that those written over come later in the send, by
/// where they go, half of them over a whole copy and half from the middle of
/// one to a little past its end; and that one of [`LOOSE`] is off the dword (nobody has counted it).
/// A file of `LARP_FEED_SCATTER_CENSUS` says the true ones.
fn assumed(dice: &mut Dice) -> Vec<Span> {
    let (mut src, mut dst) = (0, 0);
    let mut copies: Vec<Span> = (0..ASSUMED - OVER)
        .map(|_| {
            let len = 4 * match dice.below(10) {
                0..=5 => 4 + dice.below(60),
                6..=8 => 64 + dice.below(448),
                _ => 512 + dice.below(3_584),
            };
            let gap = 4 * match dice.below(100) {
                0..=25 => 1 + dice.below(16),
                26..=98 => 17 + dice.below(66),
                _ => 1_025 + dice.below(8_000),
            };
            let off = if dice.below(LOOSE) == 0 { 1 + dice.below(3) } else { 0 };
            let copy = Span { source: 0, src, dst: dst + gap + off, len };
            (src, dst) = (src + len, (copy.dst + len).next_multiple_of(4));
            copy
        })
        .collect();
    for i in 0..OVER {
        let under = copies[i * (ASSUMED - OVER) / OVER];
        let half = under.len / 8 * 4;
        let (from, len) = if i % 2 == 0 { (0, under.len) } else { (half, under.len - half + 4 * (1 + dice.below(8))) };
        copies.push(Span { source: 0, src, dst: under.dst + from, len });
        src += len;
    }
    copies
}

/// The assumed send has what was counted, so that the bench gives the pass no
/// better case than the title does: copies over others (which the copy queue
/// takes in runs, with a barrier), and some off the dword.
#[test]
fn the_assumed_send_is_like_those_counted() {
    let copies = assumed(&mut Dice(20_261_223));
    assert_eq!(copies.len(), ASSUMED);
    let mut sorted: Vec<(u64, u64)> = copies.iter().map(|c| (c.dst, c.dst + c.len)).collect();
    sorted.sort_unstable();
    let (mut reach, mut by) = (0, [0u32; 4]);
    for &(at, end) in &sorted {
        by[match at.checked_sub(reach) {
            None => 0,
            Some(0..=64) => 1,
            Some(65..=4_096) => 2,
            _ => 3,
        }] += 1;
        reach = reach.max(end);
    }
    println!("begin before, within 64, within 4096, further: {by:?}");
    let share = |n: u32| 100 * n / ASSUMED as u32;
    assert!((17..=19).contains(&share(by[0])) && (18..=25).contains(&share(by[1])) && (55..=63).contains(&share(by[2])));
    let runs = copy_runs_core(copies.len(), |i| (1, copies[i].dst, copies[i].len));
    assert!(runs.len() > 1, "a barrier between runs");
    let mut plan = Plan::new();
    assert!(plan.make(&copies, SPAN_MOST));
    println!(
        "{} runs of {} copies; the pass {:?}, left {:?} long and {:?} off a dword",
        runs.len(),
        runs.iter().map(Vec::len).sum::<usize>(),
        plan.laid,
        plan.long,
        plan.loose
    );
    assert!(plan.loose[0] > 20 && plan.laid[0] > 1_000);
}

const COPIED: usize = 0;
const PASSED: usize = 1;
const NEAR: usize = 2;
const NOTHING: usize = 3;

/// One send's fed-heap copies by the engine's own calls (`Engine::send`, on a
/// host of the bench's): (a) all on the copy queue, as without the switch,
/// runs, joined neighbours and barriers included; (b) the pass and the copies
/// it leaves; and (c), not in the engine, (b) with the bytes brought to the
/// card's memory by the copy queue first. (d) is the stamps with nothing
/// between them: to be taken off the others' card times. Order A B C D D C B A;
/// the bytes change each time, and what lands is compared with the copies laid
/// in their order, outside the times. The queues are held until the whole send
/// is on them, so that the card's times are the card's.
///
/// `LARP_SCATTER_BENCH_CARD=1`: on the fastest card (else Windows' software
/// device, whose card times say nothing). `LARP_SCATTER_BENCH_CENSUS=<file>`:
/// the copies of a real send. `LARP_SCATTER_BENCH_ROUNDS` (default 100).
/// `LARP_FEED_SCATTER_SPAN` as in the engine.
#[test]
#[ignore = "a bench: run by name, on a card nobody uses"]
fn bench() {
    if !alone("bench::bench") {
        return;
    }
    let said = |name: &str| std::env::var(name).ok();
    let card = said("LARP_SCATTER_BENCH_CARD").as_deref() == Some("1");
    let rounds = number(said("LARP_SCATTER_BENCH_ROUNDS").as_deref(), 100);
    let mut dice = Dice(20_261_223);
    let file = said("LARP_SCATTER_BENCH_CENSUS");
    let mut copies = match &file {
        Some(file) => census(&std::fs::read_to_string(file).unwrap()),
        None => assumed(&mut dice),
    };
    copies.retain(|c| c.len != 0);
    assert!(!copies.is_empty());
    drawn_together(&mut copies);
    let engine = Engine::new(Rig::new(card));
    let (rig, host) = (&engine.rig, engine.host);
    let (graphics, copy) = (&host.queues[crate::queues::GRAPHICS], &host.copy_queue);
    let count = copies.iter().map(|c| c.source as usize + 1).max().unwrap();
    // (Whole dwords, and the one past the end a shifted read may name.)
    let size = |i: usize| {
        copies.iter().filter(|c| c.source as usize == i).map(|c| c.src + c.len).max().unwrap_or(0).next_multiple_of(4) + 4
    };
    let room = copies.iter().map(|c| c.dst + c.len).max().unwrap().next_multiple_of(4);
    let mut bytes: Vec<Vec<u8>> = (0..count).map(|i| vec![0; size(i) as usize]).collect();
    let (ups, maps): (Vec<ID3D12Resource>, Vec<*mut u8>) = (0..count).map(|i| rig.upload(size(i))).unzip();
    let near: Vec<ID3D12Resource> = (0..count).map(|i| rig.buffer(D3D12_HEAP_TYPE_DEFAULT, size(i))).collect();
    // SAFETY: plain queries.
    let near_at: Vec<u64> = near.iter().map(|n| unsafe { n.GetGPUVirtualAddress() }).collect();
    let to = rig.buffer(D3D12_HEAP_TYPE_DEFAULT, room);
    let send = queued(&copies, &ups);
    let mut plan = Plan::new();
    assert!(plan.make(&copies, span_most()));
    let (packets, packets_at) = rig.upload(((plan.packets() + 1) * size_of::<Packet>()) as u64);
    let pass = host.scatter_pass().unwrap();
    let stamps = Stamps::new(rig);
    // SAFETY: plain fences.
    let (gate, brought): (ID3D12Fence, ID3D12Fence) =
        unsafe { (rig.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(), rig.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap()) };
    let mut expected = vec![0u8; room as usize];
    // Per way: the thread's microseconds, the copy queue's and the graphics
    // queue's.
    let mut took: [[Vec<f64>; 3]; 4] = Default::default();
    let mut turn = 0;
    for round in 0..rounds {
        for way in [COPIED, PASSED, NEAR, NOTHING, NOTHING, NEAR, PASSED, COPIED] {
            turn += 1;
            if way != NOTHING {
                for (b, &map) in bytes.iter_mut().zip(&maps) {
                    b.chunks_exact_mut(8).for_each(|c| c.copy_from_slice(&(dice.below(u64::MAX)).to_le_bytes()));
                    // SAFETY: the mapping holds them; nothing on the card reads it.
                    unsafe { map.copy_from_nonoverlapping(b.as_ptr(), b.len()) };
                }
                laid_in_order(&copies, &bytes, &mut expected);
            }
            // A closed list of a stamp each, and (c)'s own two, open.
            let (copy_kind, kind) = (D3D12_COMMAND_LIST_TYPE_COPY, D3D12_COMMAND_LIST_TYPE_DIRECT);
            let made = [copy_kind, kind, copy_kind, kind, copy_kind, kind].map(|k| rig.list(k));
            let [copy_begins, begins, copy_ends, ends, copy_own, own] = made.each_ref().map(|m| &m.1);
            // SAFETY: lists and buffers of the bench's own, waited for below.
            unsafe {
                stamps.begin(copy_begins, true);
                stamps.begin(begins, false);
                stamps.end(copy_ends, true);
                stamps.end(ends, false);
                let run = |queue: &ID3D12CommandQueue, list: &ID3D12GraphicsCommandList| {
                    queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                };
                for list in [copy_begins, begins, copy_ends, ends] {
                    list.Close().unwrap();
                }
                copy.Wait(&gate, turn).unwrap();
                run(copy, copy_begins);
                if way == NEAR {
                    graphics.Wait(&brought, turn).unwrap();
                } else {
                    graphics.Wait(&gate, turn).unwrap();
                }
                run(graphics, begins);
                let started = std::time::Instant::now();
                match way {
                    COPIED => assert!(!engine.send(&to, &send, false)),
                    PASSED => assert!(engine.send(&to, &send, true), "the send goes the old way: too few pieces"),
                    NEAR => {
                        assert!(plan.make(&copies, span_most()));
                        write_packets(&plan, packets_at);
                        for (i, (up, near)) in ups.iter().zip(&near).enumerate() {
                            copy_own.CopyBufferRegion(near, 0, up, 0, size(i));
                        }
                        for s in &plan.native {
                            copy_own.CopyBufferRegion(&to, s.dst, &ups[s.source as usize], s.src, s.len);
                        }
                        copy_own.Close().unwrap();
                        run(copy, copy_own);
                        copy.Signal(&brought, turn).unwrap();
                        pass.record(own, &plan, &near_at, packets.GetGPUVirtualAddress(), to.GetGPUVirtualAddress());
                        crate::barriers::scatter_to_all(own);
                        own.Close().unwrap();
                        run(graphics, own);
                    }
                    _ => {}
                }
                took[way][0].push(started.elapsed().as_secs_f64() * 1e6);
                run(copy, copy_ends);
                run(graphics, ends);
                gate.Signal(turn).unwrap();
                engine.idle();
                took[way][1].push(stamps.read(copy, true));
                took[way][2].push(stamps.read(graphics, false));
            }
            if round % 10 == 0 && way != NOTHING {
                // (The holes hold zeros: a new buffer's.)
                assert!(engine.read(&to, room) == expected, "round {round}, way {way}: other bytes than the copies in their order leave");
            }
        }
    }
    let runs = copy_runs_core(copies.len(), |i| (1, copies[i].dst, copies[i].len));
    println!(
        "{} copies ({}), {} KB, in {} runs of {} on the copy queue; the pass: {} pieces ({} KB) in {} packets; left: {} long \
         ({} KB), {} off a dword ({} KB)",
        copies.len(),
        if file.is_some() { "a real send's" } else { "ASSUMED lengths and phases" },
        copies.iter().map(|c| c.len).sum::<u64>() / 1_000,
        runs.len(),
        runs.iter().map(Vec::len).sum::<usize>(),
        plan.laid[0],
        plan.laid[1] / 1_000,
        plan.packets(),
        plan.long[0],
        plan.long[1] / 1_000,
        plan.loose[0],
        plan.loose[1] / 1_000,
    );
    let of = |v: &mut Vec<f64>, share: f64| {
        v.sort_by(f64::total_cmp);
        if v.is_empty() { f64::NAN } else { v[((v.len() - 1) as f64 * share) as usize] }
    };
    println!("microseconds a send, middle and nine in ten (card: {card}, {rounds} rounds); take (d) off the queues' times");
    let names = ["a) the copies, as today", "b) the pass", "c) the pass, bytes on the card", "d) nothing"];
    for (way, name) in names.iter().enumerate() {
        let [cpu, copied, passed] = &mut took[way];
        println!(
            "{name:32} thread {:8.1} {:8.1}  copy queue {:8.1} {:8.1}  graphics queue {:8.1} {:8.1}",
            of(cpu, 0.5),
            of(cpu, 0.9),
            of(copied, 0.5),
            of(copied, 0.9),
            of(passed, 0.5),
            of(passed, 0.9),
        );
    }
}

/// The card's clock around a list of each queue. On a copy queue that takes
/// no timestamps its times are not a number.
struct Stamps {
    heaps: [Option<ID3D12QueryHeap>; 2],
    back: ID3D12Resource,
    data: *const u64,
}

impl Stamps {
    fn new(rig: &Rig) -> Stamps {
        let mut has = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
        let made = |kind| {
            let mut heap: Option<ID3D12QueryHeap> = None;
            // SAFETY: plain object creation.
            unsafe {
                rig.device
                    .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: kind, Count: 2, NodeMask: 0 }, &mut heap)
                    .unwrap();
            }
            heap
        };
        // SAFETY: the structure the feature names; a readback buffer may stay
        // mapped.
        unsafe {
            let size = size_of_val(&has) as u32;
            let _ = rig.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS3, (&raw mut has).cast(), size);
            let back = rig.buffer(D3D12_HEAP_TYPE_READBACK, 32);
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data)).unwrap();
            let copies = has.CopyQueueTimestampQueriesSupported.as_bool();
            Stamps {
                heaps: [
                    made(D3D12_QUERY_HEAP_TYPE_TIMESTAMP),
                    copies.then(|| made(D3D12_QUERY_HEAP_TYPE_COPY_QUEUE_TIMESTAMP)).flatten(),
                ],
                back,
                data: data.cast_const().cast(),
            }
        }
    }

    unsafe fn begin(&self, list: &ID3D12GraphicsCommandList, copies: bool) {
        if let Some(heap) = &self.heaps[usize::from(copies)] {
            // SAFETY: an open list of the bench's, a heap of its queue's kind.
            unsafe { list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0) };
        }
    }

    unsafe fn end(&self, list: &ID3D12GraphicsCommandList, copies: bool) {
        if let Some(heap) = &self.heaps[usize::from(copies)] {
            // SAFETY: as above.
            unsafe {
                list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                list.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.back, 16 * u64::from(copies));
            }
        }
    }

    /// Microseconds between the two, of a list that has run.
    unsafe fn read(&self, queue: &ID3D12CommandQueue, copies: bool) -> f64 {
        if self.heaps[usize::from(copies)].is_none() {
            return f64::NAN;
        }
        // SAFETY: inside the mapping; the list has run.
        unsafe {
            let at = self.data.add(2 * usize::from(copies));
            let ticks = at.add(1).read_volatile().saturating_sub(at.read_volatile());
            ticks as f64 * 1e6 / queue.GetTimestampFrequency().unwrap() as f64
        }
    }
}
