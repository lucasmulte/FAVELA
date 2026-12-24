//! Who goes behind a scatter: what is written where on the graphics queue,
//! and which wait the copy queue and the compute queue need for it.
//!
//! Without the switch every fed-heap copy is on the copy queue, whose calls
//! finish in order, and each host queue waits for that queue before its
//! lists. A scatter is on the graphics queue, so three orders have to be
//! kept by hand (`Host::copies_and_scatter`, `Host::copy_send_refs` and
//! `Host::behind_copies` keep them; the test below plays the same rules on
//! queues that run as they like, and `super::tests::queues` runs those three
//! functions themselves on three queues of Windows' software device):
//!
//! - older copies of the copy queue, then the scatter: the graphics queue
//!   waits for the copy queue ahead of it, as ahead of its lists;
//! - the scatter, then a later copy of the copy queue into the same bytes:
//!   the copy queue waits for the scatter's own fence ([`Order::copies_wait`]),
//!   but only where the bytes may be the same, told by lines of [`LINE`]
//!   bytes: a wait there holds the copy queue behind the graphics queue;
//! - the scatter, then the compute queue's lists: the compute queue waits for
//!   the scatter's fence ([`Order::compute_waits`]), as it waited for the copy
//!   queue. (The graphics queue's own lists run behind it, with a barrier.)
//!
//! A scatter's own copies on the copy queue share no byte with it
//! (`super::plan`): neither waits for the other.

/// The bytes a scatter is remembered by.
pub(super) const LINE: u64 = 64 << 10;

/// The scatters' fence values, under the submission lock.
#[derive(Debug, Default)]
pub(super) struct Order {
    /// The value signalled behind the last scatter.
    sent: u64,
    /// The highest value the copy queue and the compute queue were told to
    /// wait for.
    copies_waited: u64,
    compute_waited: u64,
    /// The card buffer scattered into (its address).
    to: usize,
    /// Per line of it, the value behind the last scatter that wrote there.
    lines: Vec<u64>,
}

impl Order {
    pub(super) const fn new() -> Order {
        Order { sent: 0, copies_waited: 0, compute_waited: 0, to: 0, lines: Vec::new() }
    }

    /// A scatter into `to` goes to the graphics queue now, writing `ranges`
    /// (offset, bytes): the value to signal behind it.
    pub(super) fn scattered(&mut self, to: usize, ranges: impl Iterator<Item = (u64, u64)>) -> u64 {
        if self.to != to {
            // (The fed heap is made once; if it were made again, nothing of
            // the first one's says anything of the second's.)
            self.to = to;
            self.lines.clear();
        }
        self.sent += 1;
        for (at, len) in ranges {
            let (first, end) = lines_of(at, len);
            if end > self.lines.len() {
                self.lines.resize(end, 0);
            }
            self.lines[first..end].fill(self.sent);
        }
        self.sent
    }

    /// The card buffer the last scatter went into (its address).
    pub(super) fn buffer(&self) -> usize {
        self.to
    }

    /// Copies into `ranges` (buffer, offset, bytes) go to the copy queue now:
    /// the value that queue has to wait for first, if it does not already.
    pub(super) fn copies_wait(&mut self, ranges: impl Iterator<Item = (usize, u64, u64)>) -> Option<u64> {
        if self.sent == self.copies_waited {
            return None;
        }
        let mut newest = 0;
        for (to, at, len) in ranges {
            if to != self.to {
                continue;
            }
            let (first, end) = lines_of(at, len);
            let end = end.min(self.lines.len());
            newest = self.lines[first.min(end)..end].iter().fold(newest, |n: u64, &v| n.max(v));
        }
        (newest > self.copies_waited).then(|| {
            self.copies_waited = newest;
            newest
        })
    }

    /// Lists go to the compute queue now: the value that queue has to wait
    /// for first, if it does not already.
    pub(super) fn compute_waits(&mut self) -> Option<u64> {
        (self.sent > self.compute_waited).then(|| {
            self.compute_waited = self.sent;
            self.sent
        })
    }
}

/// The lines `[first, end)` of `len` bytes from `at`; none for no bytes.
fn lines_of(at: u64, len: u64) -> (usize, usize) {
    if len == 0 {
        return (0, 0);
    }
    ((at / LINE) as usize, ((at.saturating_add(len - 1)) / LINE) as usize + 1)
}

#[cfg(test)]
mod tests {
    use super::super::plan::tests::Dice;
    use super::super::plan::{Plan, Span};
    use super::*;

    #[test]
    fn a_line_says_the_last_scatter_that_touched_it() {
        let mut order = Order::new();
        assert_eq!(order.compute_waits(), None);
        assert_eq!(order.copies_wait([(7, 0, 1 << 30)].into_iter()), None);
        assert_eq!(order.scattered(7, [(LINE - 4, 8), (5 * LINE, 16)].into_iter()), 1);
        assert_eq!(order.scattered(7, [(LINE, 4)].into_iter()), 2);
        // Lines never written, and another buffer: no wait.
        assert_eq!(order.copies_wait([(7, 3 * LINE, 2 * LINE), (8, 0, 9 * LINE), (7, 0, 0)].into_iter()), None);
        assert_eq!(order.copies_wait([(7, 5 * LINE + 100, 4)].into_iter()), Some(1));
        assert_eq!(order.copies_wait([(7, 0, 4)].into_iter()), None, "told already");
        assert_eq!(order.copies_wait([(7, 2 * LINE - 1, 2)].into_iter()), Some(2));
        assert_eq!(order.compute_waits(), Some(2));
        assert_eq!(order.compute_waits(), None);
        // Another buffer: the first one's lines say nothing of it.
        assert_eq!(order.scattered(8, [(0, 4)].into_iter()), 3);
        assert_eq!(order.copies_wait([(8, 5 * LINE, 4)].into_iter()), None);
        assert_eq!(order.copies_wait([(8, 8, 4)].into_iter()), Some(3));
    }

    /// What a queue does, in the order sent. The heap is played by blocks of
    /// [`BLOCK`] bytes, each holding the number of the write that is in it.
    enum Op {
        Write(Vec<usize>, u64),
        Signal(usize, u64),
        Wait(usize, u64),
        /// Lists that read: no block may hold a write older than these.
        Read(Vec<u64>),
    }

    const BLOCK: u64 = 8 << 10;
    const BLOCKS: u64 = 4 * LINE / BLOCK;
    const GRAPHICS: usize = 0;
    const COMPUTE: usize = 1;
    const COPY: usize = 2;
    /// The fences: the copy queue's, and the scatters'.
    const COPIES: usize = 0;
    const SCATTERS: usize = 1;

    /// The waits a round leaves out, to see that the play finds it.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Without {
        Nothing,
        CopiesWait,
        ComputeWait,
        GraphicsWait,
    }

    /// Submissions thrown by dice, sent as the host sends them, then run by
    /// queues that go on in any order their waits allow: what goes wrong.
    fn play(dice: &mut Dice, without: Without) -> Result<(), &'static str> {
        let mut queues: [Vec<Op>; 3] = std::array::from_fn(|_| Vec::new());
        let (mut order, mut plan) = (Order::new(), Plan::new());
        let (mut copies_sent, mut unsignalled, mut waited) = (0u64, false, [0u64; 2]);
        let mut newest = vec![0u64; BLOCKS as usize];
        let mut number = 0u64;
        let blocks = |at: u64, len: u64| (at / BLOCK) as usize..((at + len - 1) / BLOCK) as usize + 1;
        // As `Host::behind_copies`, for one host queue.
        let behind = |queues: &mut [Vec<Op>; 3], queue: usize, sent: &mut u64, open: &mut bool, waited: &mut [u64; 2]| {
            if std::mem::take(open) {
                *sent += 1;
                queues[COPY].push(Op::Signal(COPIES, *sent));
            }
            if *sent > waited[queue] {
                waited[queue] = *sent;
                queues[queue].push(Op::Wait(COPIES, *sent));
            }
        };
        for _ in 0..12 {
            let queue = if dice.below(3) == 0 { COMPUTE } else { GRAPHICS };
            let first = number;
            // Each copy its own upload buffer: a piece says whose it is.
            let copies: Vec<Span> = (0..dice.below(7))
                .map(|i| {
                    let len = 1 + dice.below(5);
                    let dst = dice.below(BLOCKS - len + 1) * BLOCK;
                    number += 1;
                    let len = len * BLOCK;
                    newest[blocks(dst, len)].fill(number);
                    Span { source: i as u32, src: 0, dst, len }
                })
                .collect();
            let write = |s: &Span| Op::Write(blocks(s.dst, s.len).collect(), first + 1 + u64::from(s.source));
            // Now and then the way of today, as when a route turns the switch.
            let scatters = queue == GRAPHICS && !copies.is_empty() && dice.below(4) != 0;
            if scatters {
                assert!(plan.make(&copies, dice.below(4) * BLOCK));
                if without != Without::GraphicsWait {
                    behind(&mut queues, GRAPHICS, &mut copies_sent, &mut unsignalled, &mut waited);
                }
            }
            let native: Vec<Span> = if scatters { plan.native.clone() } else { copies.clone() };
            if !native.is_empty() {
                if let Some(value) = order.copies_wait(native.iter().map(|s| (1, s.dst, s.len)))
                    && without != Without::CopiesWait
                {
                    queues[COPY].push(Op::Wait(SCATTERS, value));
                }
                queues[COPY].extend(native.iter().map(write));
                unsignalled = true;
            }
            if scatters && plan.packets() > 0 {
                let laid: Vec<Span> = plan
                    .groups()
                    .iter()
                    .flat_map(|g| {
                        g.packets.iter().map(|p| Span {
                            source: g.source,
                            src: 0,
                            dst: g.dst_window + u64::from(p.dst),
                            len: 4 * u64::from(p.words),
                        })
                    })
                    .collect();
                let value = order.scattered(1, laid.iter().map(|s| (s.dst, s.len)));
                queues[GRAPHICS].extend(laid.iter().map(write));
                queues[GRAPHICS].push(Op::Signal(SCATTERS, value));
            }
            behind(&mut queues, queue, &mut copies_sent, &mut unsignalled, &mut waited);
            if queue == COMPUTE
                && let Some(value) = order.compute_waits()
                && without != Without::ComputeWait
            {
                queues[COMPUTE].push(Op::Wait(SCATTERS, value));
            }
            queues[queue].push(Op::Read(newest.clone()));
        }
        let mut heap = vec![0u64; BLOCKS as usize];
        let (mut at, mut fences) = ([0usize; 3], [0u64; 2]);
        let mut stuck = 0;
        while (0..3).any(|q| at[q] < queues[q].len()) {
            // One queue goes on for a while, then another.
            let queue = dice.below(3) as usize;
            for _ in 0..=dice.below(12) {
                let Some(op) = queues[queue].get(at[queue]) else { break };
                match op {
                    Op::Write(blocks, number) => {
                        for &b in blocks {
                            if heap[b] > *number {
                                return Err("an older write landed over a newer one");
                            }
                            heap[b] = *number;
                        }
                    }
                    Op::Signal(fence, value) => fences[*fence] = *value,
                    Op::Wait(fence, value) if fences[*fence] < *value => break,
                    Op::Wait(..) => {}
                    Op::Read(least) => {
                        if heap.iter().zip(least).any(|(has, least)| has < least) {
                            return Err("a list read bytes older than its submission's");
                        }
                    }
                }
                at[queue] += 1;
                stuck = 0;
            }
            stuck += 1;
            if stuck > 10_000 {
                return Err("the queues wait for each other");
            }
        }
        if heap == newest { Ok(()) } else { Err("the last write of a byte is not the one left") }
    }

    #[test]
    fn no_list_reads_older_bytes_and_no_older_write_lands_last() {
        let mut dice = Dice(20_261_223);
        for round in 0..3_000 {
            assert_eq!(play(&mut dice, Without::Nothing), Ok(()), "round {round}");
        }
        // Each of the three waits is needed: without it the same play fails.
        for without in [Without::CopiesWait, Without::ComputeWait, Without::GraphicsWait] {
            let wrong = (0..3_000).filter(|_| play(&mut dice, without).is_err()).count();
            assert!(wrong > 0, "a wait left out is not seen");
        }
    }
}
