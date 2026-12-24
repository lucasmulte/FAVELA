//! What a send's fed-heap copies leave, worked out on the CPU: the final
//! bytes as pieces that share no byte, those the kernel lays as packets of
//! whole dwords, and the rest as copies for the copy queue.
//!
//! Nothing of the host here: the copies come in the order the send lays them,
//! by the ordinal of the upload buffer they read, and the tests lay the plan
//! byte by byte beside the copies in their order.
//!
//! The design is the one of `CODEX-SCATTER-FEED-15MS-2026-12-22` (last write
//! wins, no overlap left, no gap filled, native copies for the rest). What is
//! ours: only the copies that meet another are swept, with the send's order
//! kept by a stable sort (a send is a few runs already sorted); a piece whose
//! source is off the destination's dword is shifted by the kernel; and a piece
//! that begins or ends inside a dword stays one native copy, whole, where
//! cutting its edges off would leave one or two.

use std::collections::BinaryHeap;

/// Dwords one packet carries at most: a group of the kernel (32 threads,
/// `super::KERNEL`) lays one packet, eight steps a thread.
pub(super) const WORDS_MOST: u64 = 256;
/// A group of packets reads and writes from windows on this many bytes: an
/// offset in one is under it, so that with a packet's bytes and the dword a
/// shifted read takes beyond them it stays under 4 GiB, what 32 bits say.
pub(super) const WINDOW: u64 = 1 << 31;
/// Packets of one dispatch: the most groups Direct3D 12 takes in x.
pub(super) const DISPATCH_MOST: usize = 65_535;

/// `len` bytes from `src` of upload buffer `source` to `dst` of the card
/// buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) source: u32,
    pub(super) src: u64,
    pub(super) dst: u64,
    pub(super) len: u64,
}

/// One group of the kernel's work, as `super::KERNEL` reads it: byte offsets
/// in the group's windows (`dst` on a dword, `src` on any byte) and dwords.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Packet {
    pub(super) src: u32,
    pub(super) dst: u32,
    pub(super) words: u32,
    pub(super) unused: u32,
}

/// Packets that read one upload buffer and lie in one window of it and of
/// the card buffer: one binding of the kernel.
#[derive(Debug, Default)]
pub(super) struct Group {
    pub(super) source: u32,
    pub(super) src_window: u64,
    pub(super) dst_window: u64,
    pub(super) packets: Vec<Packet>,
}

/// The plan of one send. Kept and made again, so its memory is.
#[derive(Default)]
pub(super) struct Plan {
    groups: Vec<Group>,
    /// How many of `groups` this plan uses (the others keep their memory).
    used: usize,
    /// The pieces left to the copy queue.
    pub(super) native: Vec<Span>,
    /// The pieces the kernel lays, and their bytes.
    pub(super) laid: [u64; 2],
    /// The pieces in `native`, and their bytes, by why: longer than the
    /// kernel is given, or beginning or ending inside a dword.
    pub(super) long: [u64; 2],
    pub(super) loose: [u64; 2],
    /// Every piece, sharing no byte with another, by where it goes.
    spans: Vec<Span>,
    /// (where it goes, where it ends, its place in the send's order.)
    order: Vec<(u64, u64, u32)>,
    /// The copies over the place the sweep is at: the newest first.
    over: BinaryHeap<(u32, u64)>,
}

impl Plan {
    pub(super) const fn new() -> Plan {
        Plan {
            groups: Vec::new(),
            used: 0,
            native: Vec::new(),
            laid: [0; 2],
            long: [0; 2],
            loose: [0; 2],
            spans: Vec::new(),
            order: Vec::new(),
            over: BinaryHeap::new(),
        }
    }

    pub(super) fn groups(&self) -> &[Group] {
        &self.groups[..self.used]
    }

    pub(super) fn packets(&self) -> usize {
        self.groups().iter().map(|g| g.packets.len()).sum()
    }

    /// The plan of `copies`, in the order laid, pieces of at most `most`
    /// bytes for the kernel. False, and nothing to use, where a copy ends
    /// past what 64 bits say or there are more than an ordinal counts.
    pub(super) fn make(&mut self, copies: &[Span], most: u64) -> bool {
        for group in &mut self.groups[..self.used] {
            group.packets.clear();
        }
        self.used = 0;
        self.native.clear();
        (self.laid, self.long, self.loose) = ([0; 2], [0; 2], [0; 2]);
        if !self.sweep(copies) {
            return false;
        }
        // The group the last piece went to: most follow each other in one.
        let mut last = usize::MAX;
        for i in 0..self.spans.len() {
            let span = self.spans[i];
            let why = if span.len > most {
                Some(&mut self.long)
            } else if (span.dst | span.len) % 4 != 0 {
                Some(&mut self.loose)
            } else {
                None
            };
            if let Some(count) = why {
                *count = [count[0] + 1, count[1] + span.len];
                self.native.push(span);
                continue;
            }
            self.laid = [self.laid[0] + 1, self.laid[1] + span.len];
            let mut done = 0;
            while done < span.len {
                let len = (span.len - done).min(4 * WORDS_MOST);
                let (src, dst) = (span.src + done, span.dst + done);
                let key = (span.source, src & !(WINDOW - 1), dst & !(WINDOW - 1));
                if self.groups[..self.used].get(last).is_none_or(|g| (g.source, g.src_window, g.dst_window) != key) {
                    last = self.group(key);
                }
                self.groups[last].packets.push(Packet {
                    src: (src - key.1) as u32,
                    dst: (dst - key.2) as u32,
                    words: (len / 4) as u32,
                    unused: 0,
                });
                done += len;
            }
        }
        true
    }

    /// The place of the group of `key`, begun if there is none.
    fn group(&mut self, key: (u32, u64, u64)) -> usize {
        let at = self.groups[..self.used].iter().position(|g| (g.source, g.src_window, g.dst_window) == key);
        at.unwrap_or_else(|| {
            if self.used == self.groups.len() {
                self.groups.push(Group::default());
            }
            let group = &mut self.groups[self.used];
            (group.source, group.src_window, group.dst_window) = key;
            self.used += 1;
            self.used - 1
        })
    }

    /// The bytes `copies` leave as pieces that share none, by where they go:
    /// each byte from the last copy that writes it, no byte that none writes.
    fn sweep(&mut self, copies: &[Span]) -> bool {
        self.spans.clear();
        self.order.clear();
        if u32::try_from(copies.len()).is_err() {
            return false;
        }
        for (i, copy) in copies.iter().enumerate() {
            let (Some(end), Some(_)) = (copy.dst.checked_add(copy.len), copy.src.checked_add(copy.len)) else {
                return false;
            };
            if copy.len != 0 {
                self.order.push((copy.dst, end, i as u32));
            }
        }
        // (Stable: copies that begin at one byte stay in the send's order.)
        self.order.sort_by_key(|&(at, ..)| at);
        let mut i = 0;
        while i < self.order.len() {
            // Those that share bytes, one through another.
            let mut reach = self.order[i].1;
            let mut j = i + 1;
            while j < self.order.len() && self.order[j].0 < reach {
                reach = reach.max(self.order[j].1);
                j += 1;
            }
            if j == i + 1 {
                self.put(copies[self.order[i].2 as usize]);
            } else {
                self.resolve(copies, i, j);
            }
            i = j;
        }
        true
    }

    /// [`Plan::sweep`] of the copies `order[i..j]`, which share bytes: from
    /// one place where a copy begins or the newest there ends to the next,
    /// the bytes are the newest's.
    fn resolve(&mut self, copies: &[Span], i: usize, j: usize) {
        self.over.clear();
        let mut next = i;
        let mut at = self.order[i].0;
        loop {
            while next < j && self.order[next].0 <= at {
                self.over.push((self.order[next].2, self.order[next].1));
                next += 1;
            }
            while self.over.peek().is_some_and(|&(_, end)| end <= at) {
                self.over.pop();
            }
            let begins = (next < j).then(|| self.order[next].0);
            let Some(&(newest, end)) = self.over.peek() else {
                match begins {
                    Some(begins) => at = begins,
                    None => return,
                }
                continue;
            };
            let to = begins.map_or(end, |b| b.min(end));
            let copy = copies[newest as usize];
            self.put(Span { src: copy.src + (at - copy.dst), dst: at, len: to - at, ..copy });
            at = to;
        }
    }

    /// Adds a piece behind the others, joined to the last where both sides
    /// go on.
    fn put(&mut self, span: Span) {
        if let Some(last) = self.spans.last_mut()
            && last.source == span.source
            && last.dst + last.len == span.dst
            && last.src + last.len == span.src
        {
            last.len += span.len;
        } else {
            self.spans.push(span);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Threads of a group of the kernel (`super::super::KERNEL`).
    const LANES: u64 = 32;

    /// Numbers for the tests, the same at every run.
    pub(in super::super) struct Dice(pub(in super::super) u64);

    impl Dice {
        pub(in super::super) fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// What the kernel does with a packet, step by step (`super::super::KERNEL`),
    /// on a buffer read as dwords: `bytes` from `window` on.
    fn read(bytes: &[u8], window: u64, dword: u64) -> u32 {
        let at = (window + dword * 4) as usize;
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    /// Lays `plan` over `into`, each byte once; `seen` takes the bytes written.
    fn lay(plan: &Plan, sources: &[Vec<u8>], into: &mut [u8], seen: &mut [bool]) {
        let mut wrote = |at: usize, bytes: &[u8]| {
            for (k, b) in bytes.iter().enumerate() {
                assert!(!seen[at + k], "byte {} written twice", at + k);
                seen[at + k] = true;
                into[at + k] = *b;
            }
        };
        for group in plan.groups() {
            let from = &sources[group.source as usize];
            for p in &group.packets {
                assert!(p.words > 0 && u64::from(p.words) <= WORDS_MOST && p.dst % 4 == 0);
                let shift = (p.src & 3) * 8;
                for lane in 0..LANES {
                    let mut word = lane;
                    while word < u64::from(p.words) {
                        let at = u64::from(p.src >> 2) + word;
                        let mut value = read(from, group.src_window, at);
                        if shift != 0 {
                            value = (value >> shift) | (read(from, group.src_window, at + 1) << (32 - shift));
                        }
                        wrote((group.dst_window + u64::from(p.dst) + word * 4) as usize, &value.to_le_bytes());
                        word += LANES;
                    }
                }
            }
        }
        for s in &plan.native {
            wrote(s.dst as usize, &sources[s.source as usize][s.src as usize..(s.src + s.len) as usize]);
        }
    }

    /// Batches of copies thrown by dice, laid in order and by the plan: the
    /// same bytes everywhere, no byte twice, none that no copy writes.
    #[test]
    fn a_plan_leaves_what_the_copies_leave_in_their_order() {
        let mut dice = Dice(20_261_223);
        let mut plan = Plan::new();
        let (mut met, mut shifted, mut native) = (0, 0, 0);
        for round in 0..4_000u64 {
            // By turns: any byte, whole dwords from any byte, whole dwords.
            let (unit, phase) = [(1, 1), (4, 1), (4, 4)][round as usize % 3];
            let room = 4_096;
            let sources: Vec<Vec<u8>> = (0..3).map(|_| (0..room).map(|_| dice.below(256) as u8).collect()).collect();
            let longest = [16, 80, 900][dice.below(3) as usize];
            let copies: Vec<Span> = (0..dice.below(90))
                .map(|_| {
                    let len = dice.below(longest / unit + 1) * unit;
                    let place = |dice: &mut Dice, step: u64| dice.below((room - 4 - len) / step) * step;
                    Span { source: dice.below(3) as u32, src: place(&mut dice, phase), dst: place(&mut dice, unit), len }
                })
                .collect();
            let mut expected = vec![0xA7u8; room as usize];
            let mut written = vec![false; room as usize];
            for c in &copies {
                let to = c.dst as usize..(c.dst + c.len) as usize;
                met += u64::from(written[to.clone()].contains(&true));
                expected[to.clone()].copy_from_slice(&sources[c.source as usize][c.src as usize..(c.src + c.len) as usize]);
                written[to].fill(true);
            }
            let most = [0, 64, 4_096][dice.below(3) as usize];
            assert!(plan.make(&copies, most));
            let (mut got, mut seen) = (vec![0xA7u8; room as usize], vec![false; room as usize]);
            lay(&plan, &sources, &mut got, &mut seen);
            assert_eq!(seen, written, "round {round}: the bytes written");
            assert!(got == expected, "round {round}: the bytes left");
            assert!(plan.native.iter().all(|s| s.len > most || (s.dst | s.len) % 4 != 0));
            let bytes = plan.laid[1] + plan.long[1] + plan.loose[1];
            assert_eq!(bytes, written.iter().filter(|w| **w).count() as u64);
            shifted += plan.groups().iter().flat_map(|g| &g.packets).filter(|p| p.src % 4 != 0).count();
            native += plan.native.len();
        }
        assert!(met > 1_000 && shifted > 1_000 && native > 1_000, "{met} {shifted} {native}: the dice throw every case");
    }

    fn span(source: u32, src: u64, dst: u64, len: u64) -> Span {
        Span { source, src, dst, len }
    }

    #[test]
    fn a_later_write_parts_an_earlier_one_and_covers_another() {
        let mut plan = Plan::new();
        assert!(plan.make(&[span(0, 0, 0, 64), span(0, 128, 96, 8), span(1, 0, 16, 16), span(1, 64, 92, 16)], 4_096));
        assert_eq!(
            plan.spans,
            [span(0, 0, 0, 16), span(1, 0, 16, 16), span(0, 32, 32, 32), span(1, 64, 92, 16)]
        );
        // The same bytes again, behind: the older copy leaves nothing.
        assert!(plan.make(&[span(1, 0, 0, 32), span(0, 0, 0, 32)], 4_096));
        assert_eq!(plan.spans, [span(0, 0, 0, 32)]);
    }

    #[test]
    fn pieces_join_only_where_both_sides_go_on() {
        let mut plan = Plan::new();
        assert!(plan.make(&[span(0, 0, 0, 16), span(0, 16, 16, 16), span(0, 40, 32, 8), span(1, 48, 40, 8)], 4_096));
        assert_eq!(plan.spans, [span(0, 0, 0, 32), span(0, 40, 32, 8), span(1, 48, 40, 8)]);
        // And no gap is filled, however small.
        assert!(plan.make(&[span(0, 0, 0, 16), span(0, 20, 20, 16)], 4_096));
        assert_eq!(plan.spans.len(), 2);
    }

    #[test]
    fn a_group_of_threads_never_gets_more_than_a_packet() {
        let mut plan = Plan::new();
        let bytes = 4 * WORDS_MOST;
        assert!(plan.make(&[span(0, 0, 0, 3 * bytes + 4), span(0, 1 << 20, 1 << 20, bytes)], u64::MAX));
        let words: Vec<u32> = plan.groups()[0].packets.iter().map(|p| p.words).collect();
        assert_eq!(words, [256, 256, 256, 1, 256]);
        assert_eq!((plan.groups().len(), plan.packets(), plan.native.len()), (1, 5, 0));
        // The kernel's own numbers.
        assert!(super::super::KERNEL.contains(&format!("[numthreads({LANES}, 1, 1)]")));
        assert!(super::super::KERNEL.contains(&format!("word += {LANES}u")));
        assert_eq!(size_of::<Packet>(), 16);
    }

    /// Around 2 and 4 GiB on both sides: every offset in a packet, with its
    /// bytes and the dword a shifted read takes beyond them, fits in 32 bits,
    /// and the pieces are where the copy put them.
    #[test]
    fn copies_across_2_and_4_gib_stay_where_they_are() {
        let mut plan = Plan::new();
        for edge in [WINDOW, 2 * WINDOW, 3 * WINDOW, 8 * WINDOW] {
            for (src, dst) in [(edge - 4, edge - 8), (edge - 2_051, edge - 1_000), (edge, edge - 4), (3, edge - 2_000)] {
                let copy = span(0, src, dst, 4_096);
                assert!(plan.make(&[copy], 4_096));
                let mut at = 0;
                let mut pieces: Vec<(u64, u64, u64)> = Vec::new();
                for group in plan.groups() {
                    for p in &group.packets {
                        let bytes = u64::from(p.words) * 4;
                        assert!(u64::from(p.src) + bytes + 4 <= u64::from(u32::MAX));
                        assert!(u64::from(p.dst) + bytes <= u64::from(u32::MAX));
                        pieces.push((group.dst_window + u64::from(p.dst), group.src_window + u64::from(p.src), bytes));
                    }
                }
                pieces.sort_unstable();
                for (to, from, bytes) in pieces {
                    assert_eq!((to, from), (dst + at, src + at));
                    at += bytes;
                }
                assert_eq!(at, copy.len);
            }
        }
    }

    #[test]
    fn a_copy_past_64_bits_makes_no_plan() {
        let mut plan = Plan::new();
        assert!(!plan.make(&[span(0, u64::MAX, 0, 1)], 4_096));
        assert!(!plan.make(&[span(0, 0, u64::MAX - 3, 8)], 4_096));
        assert!(plan.make(&[span(0, 5, 9, 0)], 4_096));
        assert_eq!((plan.packets(), plan.native.len()), (0, 0));
        assert!(plan.make(&[], 4_096));
    }

    /// The memory of a plan is used again: nothing of the send before stays.
    #[test]
    fn a_plan_made_again_holds_nothing_of_the_one_before() {
        let mut plan = Plan::new();
        assert!(plan.make(&[span(0, 0, 0, 64), span(1, 0, 128, 64), span(2, 0, 256, 6)], 4_096));
        assert_eq!((plan.groups().len(), plan.packets(), plan.native.len()), (2, 2, 1));
        assert!(plan.make(&[span(5, 0, 0, 64)], 4_096));
        assert_eq!((plan.groups().len(), plan.packets(), plan.native.len()), (1, 1, 0));
        assert_eq!((plan.groups()[0].source, plan.laid), (5, [1, 64]));
    }
}
