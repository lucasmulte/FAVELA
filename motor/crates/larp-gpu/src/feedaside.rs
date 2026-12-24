//! `LARP_FEED_COPY_ASIDE`: the large copies of the title's write-back job
//! into the fed heap's upload memory (`crate::heapfeed`), done by a thread of
//! ours, so that the job goes on and the feed's lock is let go.
//!
//! Once a frame, just after its recording threads wake, a job of the title's
//! writes back what the CPU wrote of the graphics heap: the frame heaps'
//! parts in use and one pool of the heap whole. Each range is an
//! announcement (`Event::WriteBack`): two of over a mebibyte and two small
//! ones, some 14 MB a frame (LARP_FEED_LOCKSTAT, 18/12). Without the switch
//! their bytes are read into upload memory in the announcement, under the
//! feed's lock. In the processor traces of 20/12 (the balcony, one at 720p
//! and one at 4K) that is 1.4 to 1.6 ms of the job a frame. Meanwhile about
//! three of the eight recording threads wait for a phase of the title's that
//! ends only behind those copies (6.2 to 6.4 ms of thread a frame), and those
//! that announce something wait for the feed's lock (2.2 to 2.7 ms).
//! With the switch the announcement cuts the upload memory and queues the
//! copy as before, in the same section of the lock, and leaves the bytes to
//! the copier in pieces of [`CHUNK`].
//!
//! The size alone decides ([`least`]): a large range that the title writes
//! back anywhere else goes the same way (in those traces, 0.04 ms a frame).
//!
//! What must hold, and what keeps it:
//!
//! - **The card gets the same bytes in the same order.** Each copy is queued
//!   where it was, at the same place of the feed's order and of the card
//!   buffer. (A range under a mebibyte with no larger one ahead of it was
//!   staged with the small writes; here it is a copy of its own behind them,
//!   and what comes after it goes behind it, as behind any larger copy.) No
//!   fence and no submission changes.
//! - **A copy's bytes are in before the host has it.** Every send of the
//!   feed's waits for the bytes of the copies it took ([`sent_up_to`]) before
//!   it hands them on. Their upload memory is in use from the cut until that
//!   submission has finished (`crate::staging`: it waits in its arena, or is a
//!   buffer the queued copy holds), so none is cut again under a copy.
//! - **The bytes are those of the announcement.** The title says of a range
//!   it writes back that it is final: on the console the card reads that
//!   memory where it lies, all through the frame's lists. The copier reads it
//!   between the announcement and the first submission behind it, before any
//!   list could. At each flip of the frame heaps, before the title moves them
//!   to their next buffers, nothing may be left ([`frame_ends`]). What the
//!   layer writes there itself waits for the copies that meet it
//!   ([`settle`]). What the title writes and announces again goes up behind
//!   this copy, as before: its last value is the card's whichever value the
//!   copy read. `LARP_FEED_COPY_ASIDE_CHECK=1` ([`check`]) looks for bytes
//!   that changed under a copy and were not announced again.
//! - **Nobody waits for a thread to wake, and nothing can hang.** The queue
//!   is `crate::uploadaside`'s ([`Aside`]): who waits for a piece not begun
//!   makes it on its own thread, so a wait is only for one under way. The
//!   copier takes no lock but the queue's, and not while it copies: the heap's
//!   memory is read where it lies (`heapfeed::take`; only after a fault is it
//!   asked how the range is mapped, under locks held for that look alone).
//!
//! A send that comes while the copier is still at it waited for the feed's
//! lock before, until the job had copied everything; now it copies the pieces
//! not begun beside the copier.

use std::sync::OnceLock;

use crate::alternate::{self, Switch};
use crate::heapfeed::Region;
use crate::uploadaside::{Aside, Job, Why, waited};

mod check;

/// The most bytes left as one piece: what a send waits for at most, and what
/// it takes over at a time.
const CHUNK: usize = 1 << 20;

/// No range under this is left to the copier, whatever is asked for: each of
/// the title's draw items writes back a record of 92 bytes, and to read that
/// where it is announced costs less than the queue's lock.
const FLOOR: usize = 4 << 10;

static ASIDE: Aside<fn(&Job)> = Aside::new(copy);

/// `LARP_FEED_COPY_ASIDE=1` (off unless asked for, read once): the copier
/// runs. Off too where its thread cannot be started, and with the switches
/// whose feed does something else with the bytes: `LARP_FEED_REPEATS` keeps
/// them, `LARP_HEAP_DIRECT` has no upload memory for them.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !alternate::wanted(Switch::FeedCopyAside, larp_core::switch::on("LARP_FEED_COPY_ASIDE")) {
            return false;
        }
        let mut on = !crate::feedrepeats::on() && !crate::perf_flags::heap_direct();
        // No copier with the check: a piece is made as late as it can be.
        if on && !check::on() {
            let spawned =
                std::thread::Builder::new().name("larp-feed-copier".into()).spawn(|| while ASIDE.step() {});
            if let Err(e) = &spawned {
                tracing::warn!(target: "larp_gpu::host", error = %e, "the fed graphics heap: no thread for the copier; the title's job copies its ranges itself (LARP_FEED_COPY_ASIDE)");
            }
            on = spawned.is_ok();
        }
        tracing::info!(
            target: "larp_gpu::host",
            on,
            least = least(),
            check = on && check::on(),
            "the fed graphics heap: the large ranges the title writes back are copied by a thread of ours (LARP_FEED_COPY_ASIDE)"
        );
        on
    })
}

/// The bytes from which a range is left to the copier:
/// `LARP_FEED_COPY_ASIDE_KB` (read once), or 64 KiB; [`FLOOR`] at least.
fn least() -> usize {
    static LEAST: OnceLock<usize> = OnceLock::new();
    *LEAST.get_or_init(|| least_of(std::env::var("LARP_FEED_COPY_ASIDE_KB").ok().as_deref()))
}

/// [`least`] of what the variable says.
fn least_of(said: Option<&str>) -> usize {
    (crate::uploadaside::least_of(said) as usize).max(FLOOR)
}

/// Whether the check runs: only ever with the copies left.
fn checks() -> bool {
    check::on() && on()
}

/// Whether the bytes of a written-back range of `len` go to the copier. A
/// route may turn this alone (`crate::alternate`): the copier and everything
/// that waits for what it was left are there on both sides.
pub(crate) fn takes(len: usize) -> bool {
    on() && len >= least() && alternate::now(Switch::FeedCopyAside)
}

/// Leaves the copy of title memory `[from, from + len)` into the piece of
/// upload memory at `to`; the place of its last bytes in the order, for
/// [`sent_up_to`]. Called with the feed's lock held, so the places are in the
/// order of the copies queued.
pub(crate) fn push(from: usize, to: *mut u8, len: usize) -> u64 {
    if check::on() {
        check::leaves(from, to as usize, len);
    }
    leave(&ASIDE, from, to as usize, len)
}

/// Title memory `[from, from + len)` was announced and its bytes were read at
/// once, behind every copy left so far. For the check alone.
pub(crate) fn told(from: usize, len: usize) {
    if checks() {
        check::told(from, len);
    }
}

/// The heap's parts by name, told ahead of [`frame_ends`]. For the check
/// alone.
pub(crate) fn parts(named: &[Region]) {
    if checks() {
        check::parts(named);
    }
}

/// Leaves `len` bytes from `from` to `to` on `aside` in pieces of [`CHUNK`]
/// or less; the place of the last.
fn leave<F: Fn(&Job)>(aside: &Aside<F>, from: usize, to: usize, len: usize) -> u64 {
    let mut last = 0;
    for at in (0..len).step_by(CHUNK) {
        last = aside.push(from + at, to + at, CHUNK.min(len - at));
    }
    last
}

/// A send took copies whose bytes were left up to place `seq`: returns once
/// all of those are in.
pub(crate) fn sent_up_to(seq: u64) {
    ASIDE.settle(Why::Send, |job| job.seq <= seq);
}

/// The title's frame heaps are about to flip: returns once nothing is left.
pub(crate) fn frame_ends() {
    if on() {
        ASIDE.settle(Why::FrameEnds, |_| true);
        if check::on() {
            check::flips();
        }
    }
}

/// The layer is about to write title memory `[at, at + len)`: returns once no
/// copy reads a byte of it.
#[inline]
pub(crate) fn settle(at: usize, len: usize) {
    if on() {
        ASIDE.settle(Why::RuntimeWrite, |job| job.meets(at, len));
    }
}

/// Makes a piece left, as the announcement would have.
fn copy(job: &Job) {
    if check::on() {
        check::makes(job);
    } else {
        crate::heapfeed::take(job.from, job.to as *mut u8, job.len);
    }
}

/// The copier's line, with each frame line.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let ([pieces, bytes], waits) = ASIDE.counts();
    let w = |why: Why| waited(waits[why as usize], frames);
    tracing::info!(
        target: "larp_gpu::host",
        "the fed heap's write-backs left to the copier per frame (LARP_FEED_COPY_ASIDE): {:.1} pieces ({:.2} MB); waits \
         for one: a send {}, the frame's end {}, a write of ours {}",
        pieces as f64 / frames,
        bytes as f64 / 1e6 / frames,
        w(Why::Send),
        w(Why::FrameEnds),
        w(Why::RuntimeWrite),
    );
    if check::on() {
        check::line();
    }
}

#[cfg(test)]
mod tests {
    use super::{CHUNK, FLOOR, least_of, leave};
    use crate::uploadaside::{Aside, Job, Why};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    /// Places of no memory, for the tests whose copies move nothing.
    const FROM: usize = 1 << 32;
    const TO: usize = 7 << 32;

    fn bytes(job: &Job) {
        // SAFETY: the tests' own buffers, alive and not otherwise used
        // until the copy is over.
        unsafe { std::ptr::copy_nonoverlapping(job.from as *const u8, job.to as *mut u8, job.len) };
    }

    #[test]
    fn a_range_is_left_in_pieces_that_cover_it_once_in_order() {
        for len in [1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK + 5] {
            let made = Mutex::new(Vec::new());
            let aside = Aside::new(|job: &Job| made.lock().unwrap().push(*job));
            let last = leave(&aside, FROM, TO, len);
            aside.settle(Why::Send, |job| job.seq <= last);
            let made = made.lock().unwrap();
            let mut at = 0;
            for (i, job) in made.iter().enumerate() {
                assert_eq!((job.seq, job.from, job.to), (i as u64 + 1, FROM + at, TO + at));
                assert!((1..=CHUNK).contains(&job.len));
                at += job.len;
            }
            assert_eq!((at, made.len() as u64), (len, last));
        }
    }

    #[test]
    fn a_send_with_no_copier_has_every_byte_of_what_it_took() {
        let aside = Aside::new(bytes);
        let title: Vec<u8> = (0..2 * CHUNK + 99).map(|i| (i % 251) as u8).collect();
        let mut up = [vec![0u8; title.len()], vec![0u8; title.len()]];
        let first = leave(&aside, title.as_ptr() as usize, up[0].as_mut_ptr() as usize, title.len());
        let second = leave(&aside, title.as_ptr() as usize, up[1].as_mut_ptr() as usize, title.len());
        assert!(first < second);
        // The first send's only: the second range is not touched.
        aside.settle(Why::Send, |job| job.seq <= first);
        assert!(up[0] == title && up[1].iter().all(|&b| b == 0));
        aside.settle(Why::Send, |job| job.seq <= second);
        assert!(up[1] == title);
    }

    /// The feed in short, frame after frame, with the copier running beside:
    /// the title fills this frame's buffer, writes it back (left to the
    /// copier), writes a part of it again and announces that (read at once,
    /// queued behind), and the send lays the copies in the order queued. The
    /// card then holds what the title's memory holds; at the flip nothing is
    /// left, and the title fills its other buffer.
    #[test]
    fn frames_go_up_whole_and_in_the_order_announced() {
        const LEN: usize = 2 * CHUNK + 4096;
        let aside = Arc::new(Aside::new(bytes as fn(&Job)));
        let copier = {
            let aside = aside.clone();
            std::thread::spawn(move || while aside.step() {})
        };
        let mut buffers = [vec![0u8; LEN], vec![0u8; LEN]];
        for frame in 0..40u8 {
            let title = &mut buffers[usize::from(frame % 2)];
            title.fill(frame + 1);
            let mut large = vec![0u8; LEN];
            let last = leave(&aside, title.as_ptr() as usize, large.as_mut_ptr() as usize, LEN);
            // What the title writes again after its write-back it announces
            // again: until then the copier may read either.
            let at = usize::from(frame) * 997;
            let again = [0x80 | frame; 64];
            // SAFETY: inside the buffer. The bytes may be under the copier,
            // as the title's own are; the copy behind holds the last ones.
            unsafe { std::ptr::copy_nonoverlapping(again.as_ptr(), title.as_mut_ptr().add(at), again.len()) };
            let small = again.to_vec();
            aside.settle(Why::Send, |job| job.seq <= last);
            let mut card = vec![0u8; LEN];
            card.copy_from_slice(&large);
            card[at..at + small.len()].copy_from_slice(&small);
            assert!(card == *title, "frame {frame}");
            aside.settle(Why::FrameEnds, |_| true);
        }
        aside.stop();
        copier.join().unwrap();
        let waits = aside.counts().1;
        // Every send took its frame's copies, so no flip found one.
        assert_eq!(waits[Why::FrameEnds as usize], [0, 0, 0]);
    }

    #[test]
    fn nothing_is_left_when_the_frame_ends_with_no_send() {
        let made = AtomicUsize::new(0);
        let aside = Aside::new(|_: &Job| {
            made.fetch_add(1, Ordering::Relaxed);
        });
        leave(&aside, FROM, TO, 4 * CHUNK);
        aside.settle(Why::FrameEnds, |_| true);
        assert_eq!(made.load(Ordering::Relaxed), 4);
        aside.settle(Why::FrameEnds, |_| true);
        assert_eq!(made.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn small_records_are_never_left_to_the_copier() {
        assert_eq!(least_of(None), 64 << 10);
        assert_eq!(least_of(Some("256")), 256 << 10);
        assert_eq!(least_of(Some("large")), 64 << 10);
        for said in ["0", "1", "4"] {
            assert_eq!(least_of(Some(said)), FLOOR);
        }
    }
}
