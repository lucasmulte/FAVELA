//! What a recording task whose calls are written down (`LARP_THIN_TASKS`,
//! `larp_gpu::list::thin`) waits for before the first of them is.
//!
//! Some of the title's tasks share data, and no signal stands between them:
//! what orders them is how long each takes to get there. The light task
//! binds a texture by a pointer (+0x7b97550) that +0x4adb60 turns over. It
//! gets there some 3 ms after it began, for the layer has the calls before
//! that to make, and +0x4adb60, which begins about 1 ms after it and takes
//! little more, is through by then. With those calls written down the light
//! task would be there first in half of the frames or more (by two traces
//! of the title), and bind the texture of two frames ago in place of the
//! last one's.
//!
//! So a task's calls are made at once, as without the switch, until every
//! task of its wave that shares data with it has been recorded, those the
//! title queued behind it among them. Until then it goes at the pace it has
//! without the switch, so each of its reads and writes finds what it found;
//! and once it goes faster, none of those tasks is left for it to overtake.
//!
//! Which tasks those are is known for the light task
//! (`larp_game::record_order`, `before_second`: its code held against that
//! of every function the title posts, both ways round, as far as direct
//! calls show) and, found the same way, for some others (`shares`): most of
//! those share data only with +0x2246990, which the render thread runs as a
//! rule, so they are written down as soon as the wave is seen whole. For any
//! other task it is all the others of the wave.
//!
//! With `LARP_RECORD_CORES` (`larp_gpu::recordcores`) the light task's thread
//! waits for the same before it goes to a performance core: that too makes it
//! faster, by less.
//!
//! **Tasks kept apart** ([`keep`], `LARP_RECORD_BEHIND=1`, off unless given).
//! Tasks that take less make those behind them in the queue begin sooner, and
//! some that share data would meet that never did, or not as often. So before
//! such a task is begun its thread waits until the older ones it is behind as a
//! rule have been recorded (`larp_game::record_order`, `behind`): a signal the
//! title does not have. A task waits for older ones alone, which other threads
//! have taken by then (or take next, where ray tracing's went ahead of its
//! turn), so no two wait for each other.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering, fence};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use larp_game::record_order::{EXEC_DONE, EXEC_ITEM, EXEC_SIZE, ITEM_FUNCTION, RecordOrder};
use larp_hle::thin::Gate;

use super::{Code, RING_LEN, lock_queue, unlock_queue};

/// The place in the ring of the entry queued last, written under its lock.
/// The render thread closes a wave with an empty entry for every recording
/// thread, and each of them takes one and sleeps. So while a thread is at a
/// task of the wave its empty entry is still there, and an entry queued last
/// that is empty says that the whole wave is queued.
const TAIL: usize = 0x9C3_BE48;

/// Where a task's record is filled and its byte at [`EXEC_DONE`] cleared,
/// and where that byte is set, behind all the task did. (The latter without
/// the function's first instructions: `LARP_FEED_ITEM_END` is placed there.)
pub(super) const RECORD_CODE: [Code; 2] = [
    Code {
        what: "the filling of a task's record",
        rva: 0x55C_C030,
        bytes: &[
            0x48, 0x89, 0x11, 0x48, 0xC7, 0x41, 0x10, 0x00, 0x00, 0x00, 0x00, 0x44, 0x8B, 0x54, 0x24, 0x28, 0x8B,
            0x42, 0x1C, 0xBA, 0x00, 0x00, 0x00, 0x00, 0x89, 0x41, 0x08, 0x31, 0xC0, 0xC6, 0x41, 0x20, 0x00,
        ],
    },
    Code {
        what: "the end of a task",
        rva: 0x4DE_B5A7,
        bytes: &[
            0x48, 0x89, 0xCE, 0x48, 0x8D, 0x0D, 0xFF, 0x21, 0xE5, 0x04, 0xE8, 0x8A, 0x95, 0x21, 0xFB, 0xC6, 0x46,
            0x20, 0x01, 0x48, 0x8D, 0x1D, 0x9F, 0x08, 0xE5, 0x04,
        ],
    },
];

/// The wave of the task that asks, as far as it is looked at here.
trait Wave {
    /// Whether all of its tasks are queued.
    fn whole(&self) -> bool;
    /// The tasks not recorded yet: their records, and the functions the
    /// title posted. Of a wave that is not whole, those queued so far.
    fn unrecorded(&self) -> Vec<(usize, usize)>;
    fn recorded(&self, record: usize) -> bool;
}

/// While the wave is not whole, one call in so many looks: that takes the
/// queue's lock. (The title queues a wave in about a tenth of a millisecond,
/// so the first look finds it whole as a rule.)
const LOOK: u32 = 64;

struct Behind<W> {
    wave: W,
    /// The record of the task that asks.
    mine: usize,
    /// The functions of the tasks that share data with it; `None`: any may.
    these: Option<&'static [usize]>,
    /// How often it was asked with the wave not whole.
    asked: u32,
    /// The records of those that are not recorded yet, once the wave is
    /// whole (or from the first on, where there are none to look for).
    left: Option<Vec<usize>>,
}

impl<W: Wave> Behind<W> {
    fn new(wave: W, mine: usize, these: Option<&'static [usize]>) -> Self {
        // (One that shares data with none has nothing to wait for.)
        let left = these.is_some_and(<[usize]>::is_empty).then(Vec::new);
        Self { wave, mine, these, asked: 0, left }
    }

    /// Whether all of them have been recorded.
    fn all_recorded(&mut self) -> bool {
        if self.left.is_none() {
            let look = self.asked % LOOK == 0;
            self.asked = self.asked.wrapping_add(1);
            if !look || !self.wave.whole() {
                return false;
            }
            let (mine, these) = (self.mine, self.these);
            let shares = |function: usize| these.is_none_or(|these| these.contains(&function));
            let tasks = self.wave.unrecorded().into_iter();
            let left = tasks.filter(|&(record, function)| record != mine && shares(function));
            self.left = Some(left.map(|(record, _)| record).collect());
        }
        let wave = &self.wave;
        let Some(left) = &mut self.left else { return false };
        left.retain(|&record| !wave.recorded(record));
        left.is_empty()
    }
}

/// The title's own: its ring and its records, in the image at `base`.
struct Title {
    base: usize,
    order: &'static RecordOrder,
}

impl Wave for Title {
    fn whole(&self) -> bool {
        let lock = self.base + self.order.lock;
        lock_queue(lock);
        // SAFETY: words of the title's image that are written under the lock
        // this thread holds.
        let whole = unsafe {
            let word = |rva: usize| ((self.base + rva) as *const u32).read_volatile();
            let last = word(TAIL) as usize % RING_LEN;
            let ring = (self.base + self.order.ring) as *const usize;
            word(self.order.count) != 0 && ring.add(last).read_volatile() == 0
        };
        unlock_queue(lock);
        whole
    }

    fn unrecorded(&self) -> Vec<(usize, usize)> {
        let first = self.base + self.order.execs;
        let records = (0..RING_LEN).map(|i| first + i * EXEC_SIZE);
        let task = |record: usize| {
            // SAFETY: a record of the title's static array, and its item. A
            // task that ends this moment has given its item back, to memory
            // the title keeps for them; it is recorded by then, so whether
            // it is still told by its function makes no difference.
            let function = unsafe {
                let item = ((record + EXEC_ITEM) as *const usize).read_volatile();
                if item == 0 {
                    // Never filled: no wave had so many tasks.
                    return None;
                }
                ((item + ITEM_FUNCTION) as *const usize).read_volatile()
            };
            Some((record, function.wrapping_sub(self.base)))
        };
        records.filter(|&record| !self.recorded(record)).filter_map(task).collect()
    }

    fn recorded(&self, record: usize) -> bool {
        // SAFETY: a byte of a record of the title's static array, which the
        // thread that recorded the task sets.
        unsafe { (*((record + EXEC_DONE) as *const AtomicU8)).load(Ordering::Acquire) != 0 }
    }
}

/// Where the build has its ring and its records.
static ORDER: OnceLock<&'static RecordOrder> = OnceLock::new();

/// Told before any task runs.
pub(super) fn install(order: &'static RecordOrder) {
    let _ = ORDER.set(order);
}

/// The functions of the tasks that share data with the one posted as
/// `posted`; `None`: not known, so any may.
fn share_with(order: &RecordOrder, posted: usize) -> Option<&'static [usize]> {
    if posted == order.second.function {
        return Some(order.before_second);
    }
    order.shares.iter().find(|&&(function, _)| function == posted).map(|&(_, these)| these)
}

/// What the task of the record `mine` waits for, which the title posted as
/// `posted`.
pub(super) fn gate(base: usize, mine: usize, posted: u32) -> Gate {
    let Some(&order) = ORDER.get() else {
        // (Nothing is known of the queue: every call is made at once.)
        return Box::new(|| false);
    };
    let mut behind = Behind::new(Title { base, order }, mine, share_with(order, posted as usize));
    Box::new(move || behind.all_recorded())
}

// ---- tasks kept apart ----

/// The threads that stand in [`stand`], and what wakes them as a task has been
/// recorded.
static STANDING: AtomicU32 = AtomicU32::new(0);
static RECORDED: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// The longest a task is held back: more than any takes. Behind that it is
/// begun as without the switch, and said.
const LONGEST: Duration = Duration::from_millis(100);

/// How often a thread that stands looks again, should nobody have woken it.
const AGAIN: Duration = Duration::from_millis(2);

/// Tasks held back, for how long, and those begun without the ones they
/// waited for; and the frames, since the last line.
static KEPT: AtomicU64 = AtomicU64::new(0);
static KEPT_US: AtomicU64 = AtomicU64::new(0);
static GIVEN_UP: AtomicU64 = AtomicU64::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// The records of the tasks not recorded yet that were queued before the one
/// of the record `mine` and are posted as one of `these`. (The records are
/// filled in the order of the queue, each frame from the first on, so those
/// before it are all of this frame.)
fn older(wave: &impl Wave, mine: usize, these: &[usize]) -> Vec<usize> {
    let tasks = wave.unrecorded().into_iter();
    tasks.filter(|&(record, function)| record < mine && these.contains(&function)).map(|(record, _)| record).collect()
}

/// Waits until the tasks of the records `left` have been recorded, looking
/// again as [`recorded_one`] wakes it and every `again`; false if some are not
/// after `longest`.
fn stand(wave: &impl Wave, mut left: Vec<usize>, longest: Duration, again: Duration) -> bool {
    let began = Instant::now();
    STANDING.fetch_add(1, Ordering::SeqCst);
    let mut guard = RECORDED.0.lock().unwrap_or_else(|e| e.into_inner());
    let all = loop {
        left.retain(|&record| !wave.recorded(record));
        if left.is_empty() || began.elapsed() >= longest {
            break left.is_empty();
        }
        let wait = RECORDED.1.wait_timeout(guard, again);
        guard = wait.unwrap_or_else(|e| e.into_inner()).0;
    };
    drop(guard);
    STANDING.fetch_sub(1, Ordering::SeqCst);
    all
}

/// The task of the record `mine`, which the title posted as `posted`, is about
/// to be begun on this thread: once the older ones it is behind as a rule have
/// been recorded.
pub(super) fn keep(base: usize, mine: usize, posted: usize) {
    let Some(&order) = ORDER.get() else { return };
    let Some(&(_, these)) = order.behind.iter().find(|&&(function, _)| function == posted) else { return };
    let title = Title { base, order };
    let left = older(&title, mine, these);
    if left.is_empty() {
        return;
    }
    let began = Instant::now();
    let all = stand(&title, left, LONGEST, AGAIN);
    KEPT.fetch_add(1, Ordering::Relaxed);
    KEPT_US.fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    if !all {
        let n = GIVEN_UP.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::warn!(
                target: "larp_gpu::host",
                "recording threads: the task posted as {posted:#x} begun after {LONGEST:?} without an older one it is \
                 behind as a rule (LARP_RECORD_BEHIND)"
            );
        }
    }
}

/// This thread has recorded a task: its byte is set.
pub(super) fn recorded_one() {
    // (Either this finds the thread that stands, or that one finds the byte.)
    fence(Ordering::SeqCst);
    if STANDING.load(Ordering::Relaxed) != 0 {
        drop(RECORDED.0.lock().unwrap_or_else(|e| e.into_inner()));
        RECORDED.1.notify_all();
    }
}

/// The render thread is through a frame's phases: every 512 of them one line.
pub(super) fn frame() {
    const FRAMES_A_LINE: u64 = 512;
    if FRAMES.fetch_add(1, Ordering::Relaxed) + 1 < FRAMES_A_LINE {
        return;
    }
    FRAMES.store(0, Ordering::Relaxed);
    let take = |sum: &AtomicU64| sum.swap(0, Ordering::Relaxed) as f64 / FRAMES_A_LINE as f64;
    tracing::info!(
        target: "larp_gpu::host",
        "recording tasks kept behind older ones that share data with them (LARP_RECORD_BEHIND=1), per frame over {FRAMES_A_LINE} \
         frames: {:.2} tasks stood {:.3} ms; begun without waiting to the end since the start: {}",
        take(&KEPT),
        take(&KEPT_US) / 1000.0,
        GIVEN_UP.load(Ordering::Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::super::{BUILD, CLOSE_CODE, QUEUE_UNLOCK, TAKE_CODE};
    use super::*;

    fn order() -> &'static RecordOrder {
        larp_game::hooks::hooks(BUILD).and_then(|h| h.record_order).expect("the build has a table")
    }

    /// A wave of the test's own: the tasks that are not recorded.
    #[derive(Default)]
    struct Told {
        whole: Cell<bool>,
        tasks: RefCell<Vec<(usize, usize)>>,
        looks: Cell<u32>,
    }

    impl Told {
        fn ends(&self, record: usize) {
            self.tasks.borrow_mut().retain(|&(r, _)| r != record);
        }
    }

    impl Wave for &Told {
        fn whole(&self) -> bool {
            self.looks.set(self.looks.get() + 1);
            self.whole.get()
        }

        fn unrecorded(&self) -> Vec<(usize, usize)> {
            self.tasks.borrow().clone()
        }

        fn recorded(&self, record: usize) -> bool {
            self.tasks.borrow().iter().all(|&(r, _)| r != record)
        }
    }

    #[test]
    fn it_waits_for_those_that_share_data_older_and_younger() {
        let told = Told::default();
        told.whole.set(true);
        // An older one, itself, one that shares nothing and a younger one.
        *told.tasks.borrow_mut() = vec![(10, 0x4A_DB60), (11, 0x15B_4AA0), (12, 0x125_8AD0), (13, 0xC4_CE50)];
        let mut behind = Behind::new(&told, 11, Some(&[0x4A_DB60, 0xC4_CE50]));
        assert!(!behind.all_recorded());
        told.ends(13);
        assert!(!behind.all_recorded());
        told.ends(10);
        assert!(behind.all_recorded());
        // With nothing known of its data, for every other one.
        *told.tasks.borrow_mut() = vec![(11, 0x93_CD10), (12, 0x125_8AD0)];
        let mut behind = Behind::new(&told, 11, None);
        assert!(!behind.all_recorded());
        told.ends(12);
        assert!(behind.all_recorded());
        assert_eq!(told.looks.get(), 2, "one look at the queue for each, which found all of the wave there");
    }

    #[test]
    fn a_wave_still_being_queued_opens_nothing() {
        let told = Told::default();
        let mut behind = Behind::new(&told, 1, None);
        for _ in 0..2 * LOOK {
            assert!(!behind.all_recorded());
        }
        assert_eq!(told.looks.get(), 2);
        told.whole.set(true);
        assert!(behind.all_recorded());
    }

    #[test]
    fn a_record_is_read_as_the_title_lays_it_out() {
        const WORD: usize = size_of::<usize>();
        let mut records = vec![[0usize; EXEC_SIZE / WORD]; RING_LEN];
        let base = records.as_ptr() as usize;
        let items = [[0, base + 0x4A_DB60], [0, base + 0x15B_4AA0]];
        // The first is under way, the second recorded, the third under way.
        for (record, (item, done)) in records.iter_mut().zip([(0, 0), (1, 1), (1, 0)]) {
            record[EXEC_ITEM / WORD] = items[item].as_ptr() as usize;
            record[EXEC_DONE / WORD] = done;
        }
        let title = Title { base, order: Box::leak(Box::new(RecordOrder { execs: 0, ..*order() })) };
        assert_eq!(title.unrecorded(), [(base, 0x4A_DB60), (base + 2 * EXEC_SIZE, 0x15B_4AA0)]);
        assert!(title.recorded(base + EXEC_SIZE) && !title.recorded(base));
    }

    /// The code compared before anything is placed names the words read here.
    #[test]
    fn the_compared_code_names_the_words_read() {
        let aim = |code: &Code, at: usize| {
            let to = i32::from_le_bytes(code.bytes[at..at + 4].try_into().unwrap());
            (code.rva + at + 4).wrapping_add_signed(to as isize)
        };
        let (order, push) = (order(), &CLOSE_CODE[1]);
        assert_eq!([aim(push, 2), aim(push, 19), aim(push, 51)], [order.count, TAIL, order.ring]);
        assert_eq!([aim(push, 81), aim(&TAKE_CODE[0], 1)], [QUEUE_UNLOCK; 2]);
        let [filled, ended] = &RECORD_CODE;
        assert_eq!([filled.bytes[31] as usize, ended.bytes[17] as usize], [EXEC_DONE; 2]);
        assert_eq!(aim(ended, 22), order.execs);
    }

    #[test]
    fn the_words_read_are_in_no_array_that_is_moved() {
        let order = order();
        let moved = larp_game::hooks::hooks(BUILD).and_then(|h| h.subrender).expect("the build has a table");
        let words = [
            (order.lock, 16),
            (order.ring, RING_LEN * 8),
            (TAIL, 4),
            (order.count, 4),
            (order.execs, RING_LEN * EXEC_SIZE),
        ];
        for (rva, len) in words {
            for t in moved.tables {
                assert!(rva + len <= t.rva || t.rva + t.len <= rva, "{rva:#x} is in the array at {:#x}", t.rva);
            }
        }
    }

    /// Nor does the compared code cover any that another switch changes.
    #[test]
    fn the_compared_code_is_nobody_elses() {
        let hooks = larp_game::hooks::hooks(BUILD).expect("the build is known");
        // The added threads' bounds, and the detour of `LARP_FEED_ITEM_END`.
        let bounds = &hooks.subrender.expect("the build has a table").rank_bounds;
        let detour = &hooks.heap_events.as_ref().expect("the build has a table").item_recorded;
        let mut changed: Vec<_> = bounds.iter().map(|site| (site.rva, site.old.len())).collect();
        changed.push((detour.rva, detour.entry.len()));
        for code in &RECORD_CODE {
            for &(rva, len) in &changed {
                let apart = rva + len <= code.rva || code.rva + code.bytes.len() <= rva;
                assert!(apart, "{} and what is changed at {rva:#x}", code.what);
            }
        }
    }

    #[test]
    fn a_task_that_shares_nothing_waits_for_nobody() {
        let told = Told::default();
        *told.tasks.borrow_mut() = vec![(10, 0x4A_DB60), (11, 0x47_DF60)];
        let mut behind = Behind::new(&told, 11, Some(&[]));
        assert!(behind.all_recorded() && behind.all_recorded());
        assert_eq!(told.looks.get(), 0, "the queue's lock is left alone");
    }

    #[test]
    fn what_shares_data_is_known_for_some_tasks() {
        let order = order();
        let light = share_with(order, 0x15B_4AA0).expect("known");
        assert!([0x4A_DB60, 0xFD_AAD0, 0xC4_CE50, 0x6B_6700].iter().all(|function| light.contains(function)));
        assert!(!light.contains(&0x15B_4AA0));
        let third = share_with(order, larp_hle::thin::THIRD as usize).expect("known");
        assert!([0xD3_AC60, 0x130_4DD0].iter().all(|function| third.contains(function)));
        // Ray tracing's waits for each of its own builds: not one to write down.
        assert_eq!(share_with(order, 0x93_CD10), None);
    }

    #[test]
    fn a_task_is_kept_behind_older_ones_alone() {
        let told = Told::default();
        *told.tasks.borrow_mut() = vec![(10, 0x4A_DB60), (11, 0xC4_CE50), (12, 0x15B_4AA0), (13, 0xC4_CE50)];
        let left = older(&&told, 12, &[0xC4_CE50, 0x6B_6700]);
        assert_eq!(left, [11], "nor the younger one, nor one that shares nothing");
        assert!(!stand(&&told, left.clone(), Duration::ZERO, AGAIN), "it is not held back for good");
        told.ends(11);
        assert!(stand(&&told, left, Duration::ZERO, AGAIN));
        assert!(older(&&told, 12, &[0xC4_CE50, 0x6B_6700]).is_empty());
    }

    /// A wave two threads look at: the records not recorded, and how often one
    /// was looked at.
    struct Shared(Mutex<Vec<usize>>, AtomicU32);

    impl Wave for Shared {
        fn whole(&self) -> bool {
            true
        }

        fn unrecorded(&self) -> Vec<(usize, usize)> {
            self.0.lock().unwrap().iter().map(|&record| (record, 0)).collect()
        }

        fn recorded(&self, record: usize) -> bool {
            self.1.fetch_add(1, Ordering::SeqCst);
            !self.0.lock().unwrap().contains(&record)
        }
    }

    /// Woken: by itself it would look again only after a minute.
    #[test]
    fn who_stands_is_woken_as_the_last_one_is_recorded() {
        const MINUTE: Duration = Duration::from_secs(60);
        let wave = Shared(Mutex::new(vec![1, 2, 3]), AtomicU32::new(0));
        let began = Instant::now();
        std::thread::scope(|scope| {
            let stands = scope.spawn(|| stand(&wave, vec![1, 2], MINUTE, MINUTE));
            let mut looks = 0;
            for record in [2, 1] {
                while wave.1.load(Ordering::SeqCst) == looks {
                    std::thread::yield_now();
                }
                // (It looks with the lock held, and gives that back only as it waits.)
                drop(RECORDED.0.lock().unwrap());
                assert!(!stands.is_finished());
                looks = wave.1.load(Ordering::SeqCst);
                wave.0.lock().unwrap().retain(|&r| r != record);
                recorded_one();
            }
            assert!(stands.join().unwrap());
        });
        assert!(began.elapsed() < MINUTE / 6, "nobody woke it");
    }

    /// What a task is kept behind is what it shares data with, where that is
    /// told, and the light task is not kept behind what it does not wait for.
    #[test]
    fn the_two_tables_say_the_same_of_a_task() {
        for &(function, these) in order().behind {
            if let Some(shares) = share_with(order(), function) {
                assert!(these.iter().all(|older| shares.contains(older)), "{function:#x}");
            }
        }
    }

    /// The tasks a word of `LARP_THIN_TASKS` names for sharing nothing are
    /// those the title's table says share nothing, or only what +0x2246990
    /// turns over.
    #[test]
    fn the_lone_tasks_are_those_that_share_nothing_else() {
        const TURNS_OVER: usize = 0x224_6990;
        let table = order().shares.iter().filter(|(_, these)| these.iter().all(|&function| function == TURNS_OVER));
        let lone: Vec<usize> = table.clone().map(|&(function, _)| function).collect();
        assert_eq!(lone, larp_hle::thin::LONE.map(|function| function as usize));
        let nothing: Vec<usize> = table.filter(|(_, these)| these.is_empty()).map(|&(function, _)| function).collect();
        assert_eq!(nothing, [0x47_DF60, 0xDB_6500]);
    }
}
