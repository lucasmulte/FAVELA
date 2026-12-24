//! `LARP_UPLOAD_COPY_ASIDE`: the large copies of title memory into upload
//! memory that the close of a write lock makes (`crate::shadow`'s
//! `owned_upload`), done by a thread of ours, so that the title's thread
//! goes on.
//!
//! Without the switch the thread that closes a write lock on a buffer
//! object (`crate::bufobj`) or a taken buffer (`crate::wcheap`) reads the
//! whole buffer into its piece of upload memory inside `tex_unlock`. With
//! it the piece is cut and the upload queued there as before, in the same
//! section of the uploads' lock, so the order of the uploads is the same;
//! only the bytes are left to the copier, which takes the copies in the
//! order they were left.
//!
//! What must hold, and what keeps it:
//!
//! - **An upload's bytes are in before the submission that takes it is
//!   recorded.** Every upload leaves through `crate::shadow::owned_sends`,
//!   which waits there for the copies of the uploads it took
//!   ([`sent_up_to`]). Its piece of upload memory is in use until that
//!   submission has finished (`crate::staging`: it waits in its arena from
//!   the cut on, or is a buffer of its own the upload holds), so none is cut
//!   again under a copy.
//! - **The title does not change the source under a copy.** A copy is left
//!   only where every way to a write is told before it begins: at the close
//!   of the last write lock open on a buffer whose openings are seen, whose
//!   creation allocated its memory (its release is told by
//!   `gbuf_release_parts`), in a heap committed at its reservation. The
//!   copies that meet the bytes are waited for ([`settle`]) where a write
//!   lock opens over them, before the title has its pointer; where the
//!   memory is released, before the title's allocator has it back; and
//!   before the runtime or the layer writes them (a file or storage read, a
//!   copy-back). A lock that opens while another thread leaves the copy is
//!   seen by one of the two: each says its own first and then asks for the
//!   other's (a full fence between, [`settle`] and [`push`]).
//! - **Nobody waits for a thread to wake, and nothing can hang.** Who waits
//!   for a copy not begun takes it and makes it on its own thread, so a wait
//!   is only for a copy under way. A copy takes no lock but this file's own,
//!   and not while it copies: the source lies in a committed heap, which
//!   `crate::safecopy::read` reads with nothing asked. So it does not matter
//!   which locks the waiting thread holds.
//! - **Order.** Two uploads of one buffer have a piece each, and the card
//!   takes them in the order of the uploads' queue. The second lock's
//!   opening waited for the first one's copy, so each holds its own bytes.
//! - **Write-combined memory.** A copy is over after a store fence behind
//!   its last byte; the title's own stores are fenced before it is left.
//!
//! The queue ([`Aside`]) knows nothing of title memory: the tests drive it
//! with plain buffers. `crate::feedaside` has one of its own.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

use crate::timeline::{self, What};

/// A copy left to the copier: `len` bytes from `from` to `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    /// Its place in the order they were left, from 1.
    pub(crate) seq: u64,
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) len: usize,
}

impl Job {
    /// Whether its source shares a byte with `[at, at + len)` (a `len` of 0
    /// asks about the byte at `at`).
    pub(crate) fn meets(&self, at: usize, len: usize) -> bool {
        self.from < at.saturating_add(len.max(1)) && at < self.from + self.len
    }
}

/// Why somebody needs a copy over.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Why {
    /// The submission that takes the upload.
    Send = 0,
    /// A write lock opened over the source.
    LockOpened = 1,
    /// Another thread opened a write lock while the copy was being left.
    LockMet = 2,
    /// The source's memory is released.
    Released = 3,
    /// The runtime or the layer is about to write the source.
    RuntimeWrite = 4,
    /// The title's frame ends (`crate::feedaside`).
    FrameEnds = 5,
}

const WHYS: usize = 6;

/// What a [`Why`] waited since the last [`Aside::counts`]: times it found
/// a copy not over, nanoseconds until it was, copies it made itself.
pub(crate) type Waits = [[u64; 3]; WHYS];

struct State {
    /// Left and not begun, in the order left.
    waiting: VecDeque<Job>,
    /// Under way, on the copier's thread or on one that needed it.
    running: Vec<Job>,
    /// The last [`Job::seq`] given.
    last: u64,
    /// The copier is to end.
    stop: bool,
}

/// The copies left and the thread that makes them. `copy` makes one.
pub(crate) struct Aside<F> {
    copy: F,
    state: Mutex<State>,
    /// The copier's: a copy left, or told to stop.
    wake: Condvar,
    /// A copy ended.
    done: Condvar,
    /// Copies left and not over (asked with no lock).
    pending: AtomicUsize,
    /// Copies left and their bytes.
    left: [AtomicU64; 2],
    waits: [[AtomicU64; 3]; WHYS],
}

impl<F> Aside<F> {
    pub(crate) const fn new(copy: F) -> Aside<F> {
        Aside {
            copy,
            state: Mutex::new(State { waiting: VecDeque::new(), running: Vec::new(), last: 0, stop: false }),
            wake: Condvar::new(),
            done: Condvar::new(),
            pending: AtomicUsize::new(0),
            left: [const { AtomicU64::new(0) }; 2],
            waits: [const { [const { AtomicU64::new(0) }; 3] }; WHYS],
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Copies left and their bytes, and what each [`Why`] waited, since the
    /// last call.
    pub(crate) fn counts(&self) -> ([u64; 2], Waits) {
        (
            self.left.each_ref().map(|c| c.swap(0, Ordering::Relaxed)),
            self.waits.each_ref().map(|w| w.each_ref().map(|c| c.swap(0, Ordering::Relaxed))),
        )
    }
}

impl<F: Fn(&Job)> Aside<F> {
    /// Leaves a copy of `len` bytes from `from` to `to`; its place in the
    /// order. The caller keeps both ends as they are until it is over.
    pub(crate) fn push(&self, from: usize, to: usize, len: usize) -> u64 {
        // SAFETY: a store fence: what this thread wrote to the source, past
        // the caches too, is out before another thread reads it.
        unsafe { std::arch::x86_64::_mm_sfence() };
        let mut s = self.lock();
        s.last += 1;
        let seq = s.last;
        s.waiting.push_back(Job { seq, from, to, len });
        self.pending.fetch_add(1, Ordering::Release);
        drop(s);
        // Before the caller asks whether a lock opened meanwhile.
        fence(Ordering::SeqCst);
        timeline::mark(What::Wake, timeline::whose(&self.state), 0);
        self.wake.notify_one();
        self.left[0].fetch_add(1, Ordering::Relaxed);
        self.left[1].fetch_add(len as u64, Ordering::Relaxed);
        seq
    }

    /// Makes `job`, taken from `waiting` and in `running`, with no lock
    /// held, and says it is over.
    fn make(&self, job: Job) {
        let under_way = UnderWay { aside: self, job };
        let kept = timeline::span(What::Worker, timeline::whose(&self.state), job.len as u64);
        (self.copy)(&job);
        // SAFETY: a store fence: the bytes are out of the write-combining
        // buffers before anyone is told the copy is over.
        unsafe { std::arch::x86_64::_mm_sfence() };
        drop(kept);
        std::mem::forget(under_way);
        let mut s = self.lock();
        s.running.retain(|r| r.seq != job.seq);
        self.pending.fetch_sub(1, Ordering::Release);
        drop(s);
        self.done.notify_all();
    }

    /// The copier's thread, in a loop until it returns false: waits for a
    /// copy to be left and makes the oldest not begun.
    pub(crate) fn step(&self) -> bool {
        let mut s = self.lock();
        let job = loop {
            if s.stop {
                return false;
            }
            if let Some(job) = s.waiting.pop_front() {
                break job;
            }
            s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner());
        };
        s.running.push(job);
        drop(s);
        self.make(job);
        true
    }

    /// Returns once no copy that `needed` names is left or under way: those
    /// not begun are made here, the oldest first, and those under way
    /// waited for.
    pub(crate) fn settle(&self, why: Why, needed: impl Fn(&Job) -> bool) {
        // After what the caller said (a lock open, the uploads taken).
        fence(Ordering::SeqCst);
        if self.pending.load(Ordering::Acquire) == 0 {
            return;
        }
        let mut begun: Option<std::time::Instant> = None;
        let mut made = 0;
        let mut s = self.lock();
        loop {
            if let Some(i) = s.waiting.iter().position(&needed) {
                begun.get_or_insert_with(std::time::Instant::now);
                let Some(job) = s.waiting.remove(i) else { continue };
                s.running.push(job);
                drop(s);
                self.make(job);
                made += 1;
                s = self.lock();
            } else if s.running.iter().any(&needed) {
                begun.get_or_insert_with(std::time::Instant::now);
                let _kept = timeline::span(What::WorkerWait, timeline::whose(&self.state), 0);
                s = self.done.wait(s).unwrap_or_else(|e| e.into_inner());
            } else {
                break;
            }
        }
        drop(s);
        if let Some(begun) = begun {
            let w = &self.waits[why as usize];
            w[0].fetch_add(1, Ordering::Relaxed);
            w[1].fetch_add(begun.elapsed().as_nanos() as u64, Ordering::Relaxed);
            w[2].fetch_add(made, Ordering::Relaxed);
        }
    }

    /// The copier is told to end.
    #[cfg(test)]
    pub(crate) fn stop(&self) {
        self.lock().stop = true;
        self.wake.notify_all();
    }
}

/// A copy under way: if it does not return (it panicked) it is left again,
/// at the front, and who needs it makes it.
struct UnderWay<'a, F> {
    aside: &'a Aside<F>,
    job: Job,
}

impl<F> Drop for UnderWay<'_, F> {
    fn drop(&mut self) {
        let mut s = self.aside.lock();
        s.running.retain(|r| r.seq != self.job.seq);
        s.waiting.push_front(self.job);
        drop(s);
        self.aside.done.notify_all();
    }
}

/// A copy of title memory into upload memory, as `owned_upload_held` makes
/// it: a page not readable reads as zeros.
fn copy_title(job: &Job) {
    // SAFETY: the job's piece of upload memory, mapped and `len` bytes at
    // least; nothing else touches it until the copy is over ([`push`]).
    let into = unsafe { std::slice::from_raw_parts_mut(job.to as *mut u8, job.len) };
    if !crate::host::read_title(job.from as *const u8, into) {
        into.fill(0);
    }
}

static ASIDE: Aside<fn(&Job)> = Aside::new(copy_title);

/// Uploads of [`least`] bytes or more at a close or a submission that the
/// thread made itself, since the last frame line.
static KEPT: AtomicU64 = AtomicU64::new(0);

/// `LARP_UPLOAD_COPY_ASIDE=1` (off unless asked for, read once): the
/// copier runs. Off too where its thread cannot be started.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !crate::alternate::wanted(crate::alternate::Switch::UploadCopyAside, larp_core::switch::on("LARP_UPLOAD_COPY_ASIDE")) {
            return false;
        }
        let spawned =
            std::thread::Builder::new().name("larp-upload-copier".into()).spawn(|| while ASIDE.step() {});
        if let Err(e) = &spawned {
            tracing::warn!(target: "larp_gpu::host", error = %e, "upload copies: no thread for the copier; every thread copies its own (LARP_UPLOAD_COPY_ASIDE)");
        }
        let on = spawned.is_ok();
        tracing::info!(
            target: "larp_gpu::host",
            on,
            least = least(),
            buffer_objects = !cfg!(feature = "diagnostics"),
            "upload copies: the large ones of closed write locks made by a thread of ours (LARP_UPLOAD_COPY_ASIDE)"
        );
        on
    })
}

/// The bytes from which a copy is left to the copier:
/// `LARP_UPLOAD_COPY_ASIDE_KB` (read once), or 64 KiB.
fn least() -> u64 {
    static LEAST: OnceLock<u64> = OnceLock::new();
    *LEAST.get_or_init(|| least_of(std::env::var("LARP_UPLOAD_COPY_ASIDE_KB").ok().as_deref()))
}

/// [`least`] of what the variable says: a number of KiB, else the default.
pub(crate) fn least_of(said: Option<&str>) -> u64 {
    said.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(64).saturating_mul(1024).max(1)
}

/// Whether the upload of `[start, start + len)` goes to the copier, with
/// `may` whether the caller's rules let it (counted where they do not): the
/// size, and a source that is read with no lock taken. A route may turn this
/// alone (`crate::alternate`): the copier and everything that waits for what
/// it was left are there on both sides.
pub(crate) fn takes(start: u64, len: u64, may: bool) -> bool {
    if !on() || len < least() || !crate::alternate::now(crate::alternate::Switch::UploadCopyAside) {
        return false;
    }
    let takes = may && crate::regions::in_committed_heap(start as usize, len as usize);
    if !takes {
        KEPT.fetch_add(1, Ordering::Relaxed);
    }
    takes
}

/// Leaves the copy of title memory `[start, start + len)` into the piece
/// of upload memory at `data`; its place in the order, for [`sent_up_to`].
/// Called with the uploads' lock held, so the places are in the uploads'
/// order.
pub(crate) fn push(start: u64, len: u64, data: *mut u8) -> u64 {
    ASIDE.push(start as usize, data as usize, len as usize)
}

/// A submission took uploads whose copies were left up to place `seq`:
/// returns once all of those are over.
pub(crate) fn sent_up_to(seq: u64) {
    ASIDE.settle(Why::Send, |job| job.seq <= seq);
}

/// Title memory `[at, at + len)` is about to change or go (`why`): returns
/// once no copy reads a byte of it. A `len` of 0: the byte at `at`.
#[inline]
pub(crate) fn settle(at: usize, len: usize, why: Why) {
    if on() {
        ASIDE.settle(why, |job| job.meets(at, len));
    }
}

/// What one [`Why`] waited, per frame, in words.
pub(crate) fn waited([times, ns, made]: [u64; 3], frames: f64) -> String {
    format!("{:.2} ({:.3} ms, {:.2} made there)", times as f64 / frames, ns as f64 / 1e6 / frames, made as f64 / frames)
}

/// The copier's line, with each frame line.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let ([copies, bytes], waits) = ASIDE.counts();
    let kept = KEPT.swap(0, Ordering::Relaxed);
    let w = |why: Why| waited(waits[why as usize], frames);
    tracing::info!(
        target: "larp_gpu::host",
        "upload copies left to the copier per frame (LARP_UPLOAD_COPY_ASIDE): {:.1} ({:.2} MB), {:.1} as large made by \
         their own thread; waits for one: a send {}, a write lock's opening {}, a lock opened meanwhile {}, a release {}, \
         a write of the runtime's {}",
        copies as f64 / frames,
        bytes as f64 / 1e6 / frames,
        kept as f64 / frames,
        w(Why::Send),
        w(Why::LockOpened),
        w(Why::LockMet),
        w(Why::Released),
        w(Why::RuntimeWrite),
    );
}

#[cfg(test)]
mod tests {
    use super::{Aside, Job, Why, least_of};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn bytes(job: &Job) {
        // SAFETY: the tests' own buffers, alive and not otherwise used
        // until the copy is over.
        unsafe { std::ptr::copy_nonoverlapping(job.from as *const u8, job.to as *mut u8, job.len) };
    }

    fn until(what: impl Fn() -> bool) {
        let begun = std::time::Instant::now();
        while !what() {
            assert!(begun.elapsed() < Duration::from_secs(20), "waited 20 s for the other thread");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn copier<F: Fn(&Job) + Send + Sync + 'static>(aside: &Arc<Aside<F>>) -> std::thread::JoinHandle<()> {
        let aside = aside.clone();
        std::thread::spawn(move || while aside.step() {})
    }

    #[test]
    fn a_job_meets_the_ranges_that_share_a_byte() {
        let job = Job { seq: 1, from: 100, to: 0, len: 10 };
        assert!(job.meets(100, 0) && job.meets(109, 1) && job.meets(90, 11) && job.meets(0, usize::MAX));
        assert!(!job.meets(110, 0) && !job.meets(110, 5) && !job.meets(90, 10));
    }

    #[test]
    fn the_least_is_64_kib_unless_a_number_is_said() {
        assert_eq!(least_of(None), 64 << 10);
        assert_eq!(least_of(Some("x")), 64 << 10);
        assert_eq!(least_of(Some(" 256 ")), 256 << 10);
        assert_eq!(least_of(Some("0")), 1);
    }

    #[test]
    fn with_no_copier_who_needs_a_copy_makes_it() {
        let aside = Aside::new(bytes);
        let from = vec![7u8; 4096];
        let mut to = [vec![0u8; 4096], vec![0u8; 4096]];
        let first = aside.push(from.as_ptr() as usize, to[0].as_mut_ptr() as usize, 4096);
        let second = aside.push(from.as_ptr() as usize, to[1].as_mut_ptr() as usize, 4096);
        assert!(first < second);
        // Up to the first only.
        aside.settle(Why::Send, |job| job.seq <= first);
        assert_eq!(aside.pending.load(Ordering::Relaxed), 1);
        assert_eq!(to[0], from);
        aside.settle(Why::Send, |job| job.seq <= second);
        assert_eq!(to[1], from);
        let (left, waits) = aside.counts();
        assert_eq!(left, [2, 8192]);
        assert_eq!((waits[Why::Send as usize][0], waits[Why::Send as usize][2]), (2, 2));
        assert_eq!(aside.counts().0, [0, 0]);
    }

    #[test]
    fn a_range_waits_only_for_the_copies_that_meet_it() {
        let aside = Aside::new(|_: &Job| {});
        aside.push(1000, 1, 100);
        aside.push(2000, 1, 100);
        aside.settle(Why::LockOpened, |job| job.meets(1100, 900));
        assert_eq!(aside.pending.load(Ordering::Relaxed), 2);
        aside.settle(Why::LockOpened, |job| job.meets(2050, 0));
        let s = aside.lock();
        assert_eq!(s.waiting.iter().map(|j| j.from).collect::<Vec<_>>(), [1000]);
        assert!(s.running.is_empty());
    }

    #[test]
    fn the_copier_takes_them_in_the_order_left() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let seen = order.clone();
        let aside = Arc::new(Aside::new(move |job: &Job| seen.lock().unwrap().push(job.seq)));
        for i in 0..50 {
            aside.push(1000 * (i + 1), 1, 10);
        }
        let thread = copier(&aside);
        until(|| aside.pending.load(Ordering::Acquire) == 0);
        aside.stop();
        thread.join().unwrap();
        assert_eq!(*order.lock().unwrap(), (1..=50).collect::<Vec<u64>>());
    }

    #[test]
    fn a_copy_under_way_is_waited_for() {
        let (begun, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (b, g) = (begun.clone(), go.clone());
        let aside = Arc::new(Aside::new(move |_: &Job| {
            b.store(true, Ordering::Release);
            until(|| g.load(Ordering::Acquire));
        }));
        let thread = copier(&aside);
        aside.push(1000, 1, 10);
        until(|| begun.load(Ordering::Acquire));
        let settled = Arc::new(AtomicBool::new(false));
        let waiter = {
            let (aside, settled) = (aside.clone(), settled.clone());
            std::thread::spawn(move || {
                aside.settle(Why::Released, |job| job.meets(1000, 0));
                settled.store(true, Ordering::Release);
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        assert!(!settled.load(Ordering::Acquire));
        // Another range does not wait for it.
        aside.settle(Why::LockOpened, |job| job.meets(5000, 10));
        go.store(true, Ordering::Release);
        waiter.join().unwrap();
        aside.stop();
        thread.join().unwrap();
        let waits = aside.counts().1;
        assert_eq!((waits[Why::Released as usize][0], waits[Why::Released as usize][2]), (1, 0));
        assert_eq!(waits[Why::LockOpened as usize], [0, 0, 0]);
    }

    /// The title's side in short: a buffer written again and again under a
    /// lock, each version left to the copier at its close. Each upload
    /// holds its own version, whole.
    #[test]
    fn a_source_rewritten_after_a_settle_never_mixes_versions() {
        const LEN: usize = 64 << 10;
        let aside = Arc::new(Aside::new(bytes));
        let thread = copier(&aside);
        let mut source = vec![0u8; LEN];
        let at = source.as_mut_ptr();
        let mut uploads: Vec<Vec<u8>> = (0..200).map(|_| vec![0u8; LEN]).collect();
        let mut last = 0;
        for (i, upload) in uploads.iter_mut().enumerate() {
            aside.settle(Why::LockOpened, |job| job.meets(at as usize, LEN));
            // SAFETY: no copy reads the source now.
            unsafe { std::ptr::write_bytes(at, i as u8 + 1, LEN) };
            last = aside.push(at as usize, upload.as_mut_ptr() as usize, LEN);
        }
        aside.settle(Why::Send, |job| job.seq <= last);
        for (i, upload) in uploads.iter().enumerate() {
            assert!(upload.iter().all(|&b| b == i as u8 + 1), "version {i}");
        }
        aside.stop();
        thread.join().unwrap();
        drop(source);
    }

    #[test]
    fn a_copy_that_panics_is_left_again() {
        let tries = AtomicUsize::new(0);
        let aside = Aside::new(|_: &Job| assert!(tries.fetch_add(1, Ordering::Relaxed) > 0, "the first try"));
        aside.push(1000, 1, 10);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| aside.step())).is_err());
        assert_eq!(aside.pending.load(Ordering::Relaxed), 1);
        aside.settle(Why::Send, |job| job.seq <= 1);
        assert_eq!(aside.pending.load(Ordering::Relaxed), 0);
        assert_eq!(tries.load(Ordering::Relaxed), 2);
    }
}
