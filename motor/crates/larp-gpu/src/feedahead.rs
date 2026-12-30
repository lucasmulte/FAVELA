//! The order between a thread that packs the fed heap's staged writes ahead
//! of the sends and the sends themselves (`LARP_FEED_AHEAD`,
//! `crate::heapfeed`).
//!
//! The fed heap's small writes wait in the PC's memory until a send sorts
//! them, joins those that touch, copies them into upload memory and hands
//! their copies to the host. All of that was the sending thread's, under the
//! submission lock, and it grows with the draws of the frame. Here a thread
//! of ours, the packer, does it in rounds while the title still records and
//! while the submission prepares its lists; the send takes what the rounds
//! packed and packs only what was staged since the last one.
//!
//! What must hold, and what this file keeps: the copies reach the host in
//! the order their bytes were taken. A round and a send both take everything
//! the feed holds at one moment (a batch), so the order of the bytes is the
//! order of the batches, and this file gives a send the batches in the order
//! they were taken, its own last:
//!
//! - one round at a time, on the packer's thread alone;
//! - a send waits for the round under way, with no limit, as a wait for the
//!   feed's lock has none (the round is work the send would have done);
//! - a round asked for and not begun is taken back by the send, which packs
//!   what the round would have: a send never waits for a thread to wake;
//! - no round begins while a send collects (between its taking the rounds'
//!   batches and the end of its own), or the round's batch, older than the
//!   send's own, would go up with the next send and land over it.
//!
//! Every submission's send is under the submission lock, so there is one
//! collecting send at a time; two at once would still each get whole
//! batches, but their order would be the callers' to keep.
//!
//! A round may leave work to follow it ([`Ahead::round_then`]; with
//! `LARP_FEED_AHEAD_RECORD`, recording the batch's copies on a list): that
//! runs on the packer's thread once the batch is given and the round is no
//! longer under way, so no send waits for it. A send that comes meanwhile
//! takes the batch as packed; the next round begins when the work is done.
//!
//! Nothing here knows what a batch is: the tests drive it with plain values.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

use crate::timeline::{self, What};

/// Since the last [`Ahead::counts`]: rounds that packed a batch, rounds that
/// found nothing, sends that waited for a round under way and the
/// nanoseconds they waited, rounds asked for that a send took back, the
/// nanoseconds the rounds took.
pub(crate) const COUNTS: usize = 6;
pub(crate) const ROUNDS: usize = 0;
pub(crate) const EMPTY: usize = 1;
pub(crate) const WAITS: usize = 2;
pub(crate) const WAIT_NS: usize = 3;
pub(crate) const TAKEN_BACK: usize = 4;
pub(crate) const ROUND_NS: usize = 5;

struct State<B, G> {
    /// The rounds' batches no send has taken, in the order packed.
    packed: Vec<B>,
    /// A round is asked for and has not begun.
    asked: bool,
    /// A round is under way.
    busy: bool,
    /// A send is between taking `packed` and the end of its own batch.
    collecting: bool,
    /// What the sends are done with, for the packer to drop.
    spent: Vec<G>,
    /// The packer is to end ([`Ahead::stop`]).
    stop: bool,
}

/// The packer's rounds and the sends, in order. `B`: a batch; `G`: what a
/// send hands back for the packer's thread to drop ([`Ahead::spent`]).
pub(crate) struct Ahead<B, G> {
    state: Mutex<State<B, G>>,
    /// The packer's: a round asked for, something spent, or told to stop.
    wake: Condvar,
    /// The sends': a round ended.
    done: Condvar,
    /// A round is asked for and not begun, as the last asker left it: asked
    /// with no lock, so that the announcements past the first ask nothing.
    asked: AtomicBool,
    /// Batches wait for a send, or a round is under way (asked with no lock
    /// at every submission).
    waiting: AtomicBool,
    /// There is no packer: none was started, or it ended.
    gone: AtomicBool,
    counts: [AtomicU64; COUNTS],
}

impl<B, G> Ahead<B, G> {
    pub(crate) const fn new() -> Ahead<B, G> {
        Ahead {
            state: Mutex::new(State {
                packed: Vec::new(),
                asked: false,
                busy: false,
                collecting: false,
                spent: Vec::new(),
                stop: false,
            }),
            wake: Condvar::new(),
            done: Condvar::new(),
            asked: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
            gone: AtomicBool::new(true),
            counts: [const { AtomicU64::new(0) }; COUNTS],
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<B, G>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn count(&self, at: usize, n: u64) {
        self.counts[at].fetch_add(n, Ordering::Relaxed);
    }

    /// The counts since the last call ([`COUNTS`]).
    pub(crate) fn counts(&self) -> [u64; COUNTS] {
        self.counts.each_ref().map(|c| c.swap(0, Ordering::Relaxed))
    }

    /// A packer's thread is about to call [`Ahead::round`]: asks reach it
    /// from here on.
    pub(crate) fn started(&self) {
        self.gone.store(false, Ordering::Release);
    }

    /// Whether there is no packer (none started, or it ended).
    pub(crate) fn gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    /// Whether a send has something to take that the feed itself no longer
    /// shows: batches packed, or a round under way.
    pub(crate) fn waiting(&self) -> bool {
        self.waiting.load(Ordering::Acquire)
    }

    /// Any thread, with no lock of the feed's held: a round is asked for.
    /// Nothing where one is asked for already or there is no packer. What
    /// the asker staged before this call is in the feed before the round
    /// that answers it takes its batch, or before the send that takes the
    /// asking back does.
    pub(crate) fn ask(&self) {
        if self.gone() || self.asked.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut s = self.lock();
        s.asked = true;
        drop(s);
        timeline::mark(What::Wake, timeline::whose(self), 0);
        self.wake.notify_one();
    }

    /// A send is done with `what`: the packer's thread drops it. Dropped
    /// here where there is no packer.
    pub(crate) fn spent(&self, what: G) {
        if self.gone() {
            drop(what);
            return;
        }
        let mut s = self.lock();
        s.spent.push(what);
        drop(s);
        self.wake.notify_one();
    }

    /// The packer is told to end: its [`Ahead::round`] returns false.
    #[cfg(test)]
    pub(crate) fn stop(&self) {
        self.lock().stop = true;
        self.wake.notify_all();
    }

    /// The packer's thread, in a loop until it returns false: waits for a
    /// round to be asked for with no send collecting, and has `pack` take
    /// the feed's batch and pack it (`None`: the feed held nothing). What
    /// the sends spent is dropped here, with no lock held. If `pack` does
    /// not return (it panicked) there is no packer from then on, and the
    /// sends pack everything themselves.
    #[cfg(test)]
    pub(crate) fn round(&self, pack: &mut impl FnMut() -> Option<B>) -> bool {
        self.round_then(&mut || pack().map(|batch| (batch, ())), &mut |()| {})
    }

    /// [`Ahead::round`], where `pack` also gives work to follow the round:
    /// `then` does it on this thread once the batch is with the others and
    /// the round is no longer under way. No send waits for it: one that
    /// comes meanwhile takes the batch as `pack` left it. The next round
    /// begins after `then` returns. If `then` does not return there is no
    /// packer from then on, as for `pack`.
    pub(crate) fn round_then<W>(&self, pack: &mut impl FnMut() -> Option<(B, W)>, then: &mut impl FnMut(W)) -> bool {
        let mut s = self.lock();
        loop {
            if s.stop {
                drop(s);
                self.ended();
                return false;
            }
            if !s.spent.is_empty() {
                let spent = std::mem::take(&mut s.spent);
                drop(s);
                drop(spent);
                s = self.lock();
                continue;
            }
            if s.asked && !s.collecting {
                break;
            }
            s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        s.asked = false;
        s.busy = true;
        // Cleared before the batch is taken: an ask that finds it set from
        // here on is answered by this round's batch, taken after.
        self.asked.store(false, Ordering::Release);
        self.waiting.store(true, Ordering::Release);
        drop(s);
        let under_way = UnderWay(self);
        let kept = timeline::span(What::Worker, timeline::whose(self), 0);
        let begun = std::time::Instant::now();
        let packed = pack();
        self.count(ROUND_NS, begun.elapsed().as_nanos() as u64);
        drop(kept);
        let mut s = self.lock();
        let work = match packed {
            Some((batch, work)) => {
                s.packed.push(batch);
                self.count(ROUNDS, 1);
                Some(work)
            }
            None => {
                self.count(EMPTY, 1);
                None
            }
        };
        s.busy = false;
        drop(s);
        self.done.notify_all();
        if let Some(work) = work {
            let _kept = timeline::span(What::Worker, timeline::whose(self), 1);
            then(work);
        }
        std::mem::forget(under_way);
        true
    }

    /// The packer ended, or none could be started: no round is under way,
    /// and none will be.
    pub(crate) fn ended(&self) {
        self.gone.store(true, Ordering::Release);
        let mut s = self.lock();
        s.busy = false;
        s.asked = false;
        let spent = std::mem::take(&mut s.spent);
        drop(s);
        self.asked.store(false, Ordering::Release);
        self.done.notify_all();
        drop(spent);
    }

    /// A send: every batch the rounds packed, in the order packed, and
    /// behind them the batch `last` takes and packs on this thread (`None`:
    /// the feed held nothing). A round under way is waited for; one asked
    /// for and not begun is taken back; none begins until `last` has
    /// returned.
    pub(crate) fn collect(&self, last: impl FnOnce() -> Option<B>) -> Vec<B> {
        let mut s = self.lock();
        if s.busy {
            let waiting = std::time::Instant::now();
            let kept = timeline::span(What::WorkerWait, timeline::whose(self), 0);
            while s.busy {
                s = self.done.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            drop(kept);
            self.count(WAITS, 1);
            self.count(WAIT_NS, waiting.elapsed().as_nanos() as u64);
        }
        if s.asked {
            s.asked = false;
            self.asked.store(false, Ordering::Release);
            self.count(TAKEN_BACK, 1);
        }
        s.collecting = true;
        let mut batches = std::mem::take(&mut s.packed);
        self.waiting.store(false, Ordering::Release);
        drop(s);
        let collecting = Collecting(self);
        if let Some(own) = last() {
            batches.push(own);
        }
        drop(collecting);
        batches
    }
}

/// A round under way: if its packing does not return, the packer is gone.
struct UnderWay<'a, B, G>(&'a Ahead<B, G>);

impl<B, G> Drop for UnderWay<'_, B, G> {
    fn drop(&mut self) {
        self.0.ended();
    }
}

/// A send collecting: when its own batch is taken (or its packing did not
/// return), rounds may begin again, and one asked for meanwhile is woken.
struct Collecting<'a, B, G>(&'a Ahead<B, G>);

impl<B, G> Drop for Collecting<'_, B, G> {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.collecting = false;
        let asked = s.asked;
        drop(s);
        if asked {
            self.0.wake.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Ahead, EMPTY, ROUNDS, TAKEN_BACK, WAITS};
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type Plain = Ahead<Vec<u32>, ()>;

    /// A feed of plain values under one lock, as the fed heap's is: a batch
    /// is everything it holds at one moment.
    fn take(feed: &Mutex<Vec<u32>>) -> Option<Vec<u32>> {
        let taken = std::mem::take(&mut *feed.lock().unwrap());
        (!taken.is_empty()).then_some(taken)
    }

    /// A packer over `feed`, until [`Ahead::stop`].
    fn packer(ahead: &Arc<Plain>, feed: &Arc<Mutex<Vec<u32>>>) -> std::thread::JoinHandle<()> {
        let (ahead, feed) = (ahead.clone(), feed.clone());
        ahead.started();
        std::thread::spawn(move || while ahead.round(&mut || take(&feed)) {})
    }

    fn until(what: impl Fn() -> bool) {
        let begun = std::time::Instant::now();
        while !what() {
            assert!(begun.elapsed() < Duration::from_secs(20), "waited 20 s for the other thread");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn with_no_packer_a_send_packs_everything_itself() {
        let ahead: Plain = Ahead::new();
        let feed = Mutex::new(vec![1, 2, 3]);
        assert!(ahead.gone());
        ahead.ask();
        assert!(!ahead.waiting());
        assert_eq!(ahead.collect(|| take(&feed)), vec![vec![1, 2, 3]]);
        assert!(ahead.collect(|| take(&feed)).is_empty());
        assert_eq!(ahead.counts(), [0; super::COUNTS]);
    }

    #[test]
    fn a_send_takes_the_rounds_batches_in_the_order_packed_and_its_own_last() {
        let ahead: Arc<Plain> = Arc::new(Ahead::new());
        let feed = Arc::new(Mutex::new(Vec::new()));
        let thread = packer(&ahead, &feed);
        for round in 0..3u32 {
            feed.lock().unwrap().extend([10 * round, 10 * round + 1]);
            ahead.ask();
            until(|| ahead.lock().packed.len() == round as usize + 1 && !ahead.lock().busy);
            assert!(ahead.waiting());
        }
        feed.lock().unwrap().push(99);
        let batches = ahead.collect(|| take(&feed));
        assert_eq!(batches, vec![vec![0, 1], vec![10, 11], vec![20, 21], vec![99]]);
        assert!(!ahead.waiting());
        assert!(ahead.collect(|| take(&feed)).is_empty());
        assert_eq!(ahead.counts()[ROUNDS], 3);
        ahead.stop();
        thread.join().unwrap();
        assert!(ahead.gone());
    }

    #[test]
    fn a_round_asked_for_and_not_begun_is_taken_back_by_the_send() {
        // A packer that exists and never runs: the send must not wait for it.
        let ahead: Plain = Ahead::new();
        ahead.started();
        let feed = Mutex::new(vec![7, 8]);
        ahead.ask();
        ahead.ask();
        assert!(ahead.lock().asked);
        assert_eq!(ahead.collect(|| take(&feed)), vec![vec![7, 8]]);
        let s = ahead.lock();
        assert!(!s.asked && !s.busy && !s.collecting);
        drop(s);
        assert!(!ahead.asked.load(Ordering::Acquire));
        assert_eq!(ahead.counts()[TAKEN_BACK], 1);
    }

    #[test]
    fn a_send_waits_for_the_round_under_way_and_takes_its_batch_first() {
        let ahead: Arc<Plain> = Arc::new(Ahead::new());
        let feed = Arc::new(Mutex::new(vec![1, 2]));
        let (begun_tx, begun_rx) = mpsc::channel::<()>();
        let (go_tx, go_rx) = mpsc::channel::<()>();
        ahead.started();
        let thread = {
            let (ahead, feed) = (ahead.clone(), feed.clone());
            std::thread::spawn(move || {
                let mut pack = || {
                    // The batch is taken, and its packing takes a while.
                    let batch = take(&feed);
                    begun_tx.send(()).unwrap();
                    go_rx.recv().unwrap();
                    batch
                };
                while ahead.round(&mut pack) {}
            })
        };
        ahead.ask();
        begun_rx.recv().unwrap();
        // Staged after the round took its batch: the send's own.
        feed.lock().unwrap().push(3);
        assert!(ahead.waiting());
        let returned = Arc::new(AtomicBool::new(false));
        let send = {
            let (ahead, feed, returned) = (ahead.clone(), feed.clone(), returned.clone());
            std::thread::spawn(move || {
                let batches = ahead.collect(|| take(&feed));
                returned.store(true, Ordering::Release);
                batches
            })
        };
        std::thread::sleep(Duration::from_millis(100));
        assert!(!returned.load(Ordering::Acquire), "the send went on with a round under way");
        // Nothing the send's own batch could have taken early.
        assert_eq!(*feed.lock().unwrap(), vec![3]);
        go_tx.send(()).unwrap();
        assert_eq!(send.join().unwrap(), vec![vec![1, 2], vec![3]]);
        assert_eq!(ahead.counts()[WAITS], 1);
        ahead.stop();
        drop(go_tx);
        thread.join().unwrap();
    }

    #[test]
    fn no_round_begins_while_a_send_collects() {
        let ahead: Arc<Plain> = Arc::new(Ahead::new());
        let feed = Arc::new(Mutex::new(vec![1]));
        let rounds = Arc::new(AtomicUsize::new(0));
        ahead.started();
        let thread = {
            let (ahead, feed, rounds) = (ahead.clone(), feed.clone(), rounds.clone());
            std::thread::spawn(move || {
                let mut pack = || {
                    rounds.fetch_add(1, Ordering::AcqRel);
                    take(&feed)
                };
                while ahead.round(&mut pack) {}
            })
        };
        let batches = ahead.collect(|| {
            // The send has the rounds' batches and has not taken its own:
            // a round now would take older writes than the send's own and
            // leave them for the next send.
            feed.lock().unwrap().push(2);
            ahead.ask();
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(rounds.load(Ordering::Acquire), 0, "a round began under a collecting send");
            let own = take(&feed);
            // Staged behind the send's own batch: the round's, once the send is out.
            feed.lock().unwrap().push(3);
            own
        });
        assert_eq!(batches, vec![vec![1, 2]]);
        // The round asked for meanwhile runs once the send has its batch.
        until(|| rounds.load(Ordering::Acquire) == 1 && !ahead.lock().busy);
        assert_eq!(ahead.collect(|| None), vec![vec![3]]);
        ahead.stop();
        thread.join().unwrap();
    }

    #[test]
    fn a_packer_that_does_not_return_leaves_the_sends_packing_themselves() {
        let ahead: Arc<Plain> = Arc::new(Ahead::new());
        let feed = Arc::new(Mutex::new(vec![1]));
        ahead.started();
        let thread = {
            let ahead = ahead.clone();
            std::thread::spawn(move || {
                let mut pack = || -> Option<Vec<u32>> { panic!("the packing did not return (the test's own panic)") };
                while ahead.round(&mut pack) {}
            })
        };
        ahead.ask();
        assert!(thread.join().is_err());
        assert!(ahead.gone());
        // No wait for a round that will never end, and asks are nothing.
        assert_eq!(ahead.collect(|| take(&feed)), vec![vec![1]]);
        feed.lock().unwrap().push(2);
        ahead.ask();
        assert!(!ahead.lock().asked);
        assert_eq!(ahead.collect(|| take(&feed)), vec![vec![2]]);
    }

    /// LARP_FEED_AHEAD_RECORD: the work that follows a round holds no send
    /// up. A send that comes while it runs has the round's batch at once.
    #[test]
    fn what_follows_a_round_runs_with_its_batch_given_and_holds_no_send_up() {
        let ahead: Arc<Plain> = Arc::new(Ahead::new());
        let feed = Arc::new(Mutex::new(vec![1, 2]));
        let (begun_tx, begun_rx) = mpsc::channel::<u32>();
        let (go_tx, go_rx) = mpsc::channel::<()>();
        ahead.started();
        let thread = {
            let (ahead, feed) = (ahead.clone(), feed.clone());
            std::thread::spawn(move || {
                let mut pack = || take(&feed).map(|batch| {
                    let work = batch.len() as u32;
                    (batch, work)
                });
                let mut then = |work: u32| {
                    begun_tx.send(work).unwrap();
                    go_rx.recv().unwrap();
                };
                while ahead.round_then(&mut pack, &mut then) {}
            })
        };
        ahead.ask();
        // The work that follows has begun, and has not ended.
        assert_eq!(begun_rx.recv().unwrap(), 2);
        feed.lock().unwrap().push(3);
        // The send does not wait for it: the batch is there, its own behind.
        assert_eq!(ahead.collect(|| take(&feed)), vec![vec![1, 2], vec![3]]);
        assert_eq!(ahead.counts()[WAITS], 0);
        // A round asked for meanwhile begins once the work is done.
        feed.lock().unwrap().push(4);
        ahead.ask();
        std::thread::sleep(Duration::from_millis(50));
        {
            let s = ahead.lock();
            assert!(s.packed.is_empty() && s.asked, "a round began under the work that follows one");
        }
        go_tx.send(()).unwrap();
        assert_eq!(begun_rx.recv().unwrap(), 1);
        go_tx.send(()).unwrap();
        until(|| {
            let s = ahead.lock();
            !s.busy && s.packed.len() == 1
        });
        assert_eq!(ahead.collect(|| None), vec![vec![4]]);
        ahead.stop();
        thread.join().unwrap();
    }

    #[test]
    fn what_the_sends_spent_is_dropped_on_the_packers_thread() {
        struct Spent(Arc<Mutex<Option<std::thread::ThreadId>>>);
        impl Drop for Spent {
            fn drop(&mut self) {
                *self.0.lock().unwrap() = Some(std::thread::current().id());
            }
        }
        let ahead: Arc<Ahead<Vec<u32>, Spent>> = Arc::new(Ahead::new());
        let dropped = Arc::new(Mutex::new(None));
        // With no packer: dropped where it is spent.
        ahead.spent(Spent(dropped.clone()));
        assert_eq!(*dropped.lock().unwrap(), Some(std::thread::current().id()));
        ahead.started();
        let thread = {
            let ahead = ahead.clone();
            std::thread::spawn(move || while ahead.round(&mut || None) {})
        };
        let packer = thread.thread().id();
        ahead.spent(Spent(dropped.clone()));
        until(|| *dropped.lock().unwrap() == Some(packer));
        ahead.stop();
        thread.join().unwrap();
    }

    /// Writers write bytes of a "title memory" and announce them (the bytes
    /// are read into the feed under its lock, as the fed heap's are); they
    /// ask for rounds as they go, and sends collect at their own pace and
    /// lay the batches in the order given onto a "card buffer". Whatever
    /// the threads do, once all is announced and sent the card buffer is
    /// title memory: no older bytes landed over newer ones, and none stayed
    /// behind.
    #[test]
    fn rounds_and_sends_under_announcers_leave_the_card_as_title_memory() {
        const BYTES: usize = 64;
        const WRITERS: usize = 4;
        const WRITES: usize = 20_000;
        type Batch = Vec<(usize, u8)>;
        let ahead: Arc<Ahead<Batch, ()>> = Arc::new(Ahead::new());
        let title: Arc<Vec<AtomicU8>> = Arc::new((0..BYTES).map(|_| AtomicU8::new(0)).collect());
        let feed: Arc<Mutex<Batch>> = Arc::new(Mutex::new(Vec::new()));
        let take = |feed: &Mutex<Batch>| {
            let taken = std::mem::take(&mut *feed.lock().unwrap());
            (!taken.is_empty()).then_some(taken)
        };
        ahead.started();
        let thread = {
            let (ahead, feed) = (ahead.clone(), feed.clone());
            std::thread::spawn(move || while ahead.round(&mut || take(&feed)) {})
        };
        let writers: Vec<_> = (0..WRITERS)
            .map(|w| {
                let (ahead, title, feed) = (ahead.clone(), title.clone(), feed.clone());
                std::thread::spawn(move || {
                    let mut seed = 0x9E37_79B9_7F4A_7C15u64 ^ (w as u64 + 1);
                    for i in 0..WRITES {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        // The writers share the bytes: the last announcement of a byte
                        // read it after every write of it that an announcement followed.
                        let at = (seed % BYTES as u64) as usize;
                        title[at].store((seed >> 32) as u8, Ordering::SeqCst);
                        {
                            let mut feed = feed.lock().unwrap();
                            feed.push((at, title[at].load(Ordering::SeqCst)));
                        }
                        if i % 3 == 0 {
                            ahead.ask();
                        }
                    }
                })
            })
            .collect();
        let mut card = vec![0u8; BYTES];
        let mut lay = |batches: Vec<Batch>| {
            for batch in batches {
                for (at, byte) in batch {
                    card[at] = byte;
                }
            }
        };
        while writers.iter().any(|w| !w.is_finished()) {
            lay(ahead.collect(|| take(&feed)));
            std::thread::yield_now();
        }
        for w in writers {
            w.join().unwrap();
        }
        lay(ahead.collect(|| take(&feed)));
        // A round asked for by the last announcements may still take nothing.
        lay(ahead.collect(|| take(&feed)));
        let now: Vec<u8> = title.iter().map(|b| b.load(Ordering::SeqCst)).collect();
        assert_eq!(card, now);
        let counts = ahead.counts();
        assert!(counts[ROUNDS] + counts[EMPTY] + counts[TAKEN_BACK] > 0);
        ahead.stop();
        thread.join().unwrap();
    }
}
