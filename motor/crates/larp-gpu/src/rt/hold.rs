// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente corte (20/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_BUILD_MERGE` (on; `0` turns it off): the title's updates of
//! bottom-level structures that stand are held on the host list to the next
//! call that may record work, and the calls held are recorded as one.
//!
//! In the motel scenes the title makes about sixty build calls a frame, one
//! after another, and each was recorded with a full wait before its passes
//! (decoded indices, copies of positions), one between them and its builds,
//! and one behind: sixty small updates in a row, none beside another
//! (1.9 ms + 0.4 ms of copies on 19/12, against 0.3 ms where the calls are
//! one or two). Held and recorded together, the passes of all run beside
//! each other, then the builds of all.
//!
//! What is held ([`takes`]): a call whose every structure is a bottom level
//! that stands at its address, takes updates and is updated in place, with
//! no compacted size asked. Such a call changes nothing that another thread
//! or a later call reads of the layer's records: the structure keeps its
//! address, size and copy of positions.
//!
//! Where it is recorded ([`flush`], at the flush points of
//! [`crate::barriers::merge`]): before any title call that may record work,
//! before a build call that is not held (a top level, a full build), a
//! rehydrate, a structure copy, a second update of a structure held, a
//! barrier with a texture in it, a cut of the list and its close. So no
//! work of the title's runs between where the title asked and where it is
//! recorded; what its builds read is as it was then.
//!
//! The title's global barriers between two held calls ([`passed`]) are
//! recorded where they stand, ahead of the builds (what was written before
//! them is still waited for), and once more behind the builds, joined, so
//! what the title ordered behind a build still is.
//!
//! Scratch: the title gives the calls ranges of one buffer and waits
//! between calls that use a range again. Held together such a range is not
//! used twice: a build whose range meets one taken already gets scratch of
//! the layer's ([`Taken`]).
//!
//! Does nothing with `LARP_WAIT_MERGE` or the barrier calls held by
//! `LARP_BARRIER_COALESCE`/`LARP_SYNC_AFTER_COMPUTE`, which hold at the same
//! points.

use super::*;
use crate::barriers::{Global, merge};

/// Whether updates are held: unless `LARP_RT_BUILD_MERGE` (`asked`) says no,
/// and nothing else holds at the same points (`free`).
fn holds(asked: Option<bool>, free: bool) -> bool {
    asked.unwrap_or(true) && free
}

/// `LARP_RT_BUILD_MERGE`: on unless told not to. (20/12: the same picture in
/// the game, standing and moving; no slower moving, shorter frames only with
/// the camera still.)
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::asked("LARP_RT_BUILD_MERGE");
        let on = holds(asked, !merge::on() && !crate::barriers::coalesce::holds());
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_RT_BUILD_MERGE=1: the title's updates of standing bottom levels are held to the next work and recorded together"
            );
        } else if asked == Some(false) {
            tracing::info!(target: "larp_gpu::host", "LARP_RT_BUILD_MERGE=0: the title's structure updates are recorded where it asks for them");
        } else {
            tracing::warn!(
                target: "larp_gpu::host",
                "LARP_RT_BUILD_MERGE=1 does nothing with LARP_WAIT_MERGE, LARP_BARRIER_COALESCE or LARP_SYNC_AFTER_COMPUTE"
            );
        }
        on
    })
}

/// The most structures held on a list: past it they are recorded.
const MOST: usize = 1024;

/// What a host list holds ([`crate::barriers::merge::Waits`] keeps it).
#[derive(Default)]
pub(crate) struct Builds(Mutex<Held>);

// SAFETY: D3D12 objects are free-threaded, and the jobs' descriptions name
// card addresses, not memory of a thread.
unsafe impl Send for Builds {}
// SAFETY: as above; what is held is behind the lock.
unsafe impl Sync for Builds {}

#[derive(Default)]
struct Held {
    /// The batch the title's calls join (`LARP_RT_TRAIL`), whose list runs right before this
    /// one: sealed as it goes from here.
    trail: Option<trail::Trail>,
    jobs: Vec<Job>,
    calls: u64,
    /// The scratch of `jobs`.
    taken: Taken,
    /// The title's global barriers since the first call held.
    behind: Vec<Global>,
}

impl Builds {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// As a list opens: nothing held.
    pub(crate) fn opened(&self) {
        if on() {
            *self.held() = Held::default();
        }
    }

    /// Whether a batch is open here of which `is` says yes, with no build held behind it.
    pub(super) fn trail_is(&self, is: impl FnOnce(&trail::Trail) -> bool) -> bool {
        let held = self.held();
        held.jobs.is_empty() && held.trail.as_ref().is_some_and(is)
    }

    pub(super) fn trail_opened(&self, open: trail::Trail) {
        self.held().trail = Some(open);
    }

    pub(super) fn with_trail(&self, f: impl FnOnce(&mut trail::Trail)) {
        if let Some(open) = self.held().trail.as_mut() {
            f(open);
        }
    }
}

/// The ranges of the title's scratch held builds use: none is given twice.
#[derive(Default)]
pub(super) struct Taken(Vec<(u64, u64)>);

impl Taken {
    /// Takes `[at, at + len)` if no range taken meets it.
    pub(super) fn take(&mut self, at: u64, len: u64) -> bool {
        let end = at + len;
        if self.0.iter().any(|&(a, e)| at < e && a < end) {
            return false;
        }
        self.0.push((at, end));
        true
    }
}

const CALLS: usize = 0;
const JOBS: usize = 1;
const BATCHES: usize = 2;
const OWN_SCRATCH: usize = 3;
const PASSED: usize = 4;
const GONE: usize = 5;
const ASKED: usize = 6;
/// Held builds recorded because of: a barrier with a texture, a build call
/// that is not held, the rest (the next work, the close).
const BY_TEXTURE: usize = 7;
const BY_BUILD: usize = 8;

/// Since the last [`report`].
static N: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

/// Whether the call of `jobs` may be held: every one an update in place of
/// a bottom level that stands and takes it, within its range and the
/// scratch the title gave it, with no compacted size asked.
fn takes(jobs: &[Job]) -> bool {
    let m = map_read();
    let Some(m) = m.as_ref() else { return false };
    !jobs.is_empty()
        && jobs.iter().all(|j| {
            !j.top
                && j.flags & 0x20 != 0
                && j.posts.is_empty()
                && j.block.is_some()
                && j.scratch.is_some_and(|(_, range)| j.info.UpdateScratchDataSizeInBytes <= range)
                && m.get(&j.dest).is_some_and(|s| stands(s, j))
        })
}

/// Whether `s` takes the update `j` in place.
fn stands(s: &Structure, j: &Job) -> bool {
    !s.top && s.updatable && s.gpu == j.dest && s.lease.is_none() && update_keeps_counts(j.cleared, s.cleared)
}

/// The updates of `jobs` whose structure is gone, or takes them no more, are left out.
pub(super) fn keep_standing(jobs: &mut Vec<Job>) {
    let m = map_read();
    jobs.retain(|j| m.as_ref().and_then(|m| m.get(&j.dest)).is_some_and(|s| stands(s, j)));
}

/// The title's build call of `jobs` on its list `list`: held (`None`), or
/// given back to be recorded.
pub(super) fn push(list: usize, mut jobs: Vec<Job>) -> Option<Vec<Job>> {
    if !on() || jobs.is_empty() {
        return Some(jobs);
    }
    count(ASKED, 1);
    if !takes(&jobs) {
        before(list);
        return Some(jobs);
    }
    let this = list as crate::object::This;
    // A structure held already is updated again: the first update is recorded first.
    let again = crate::list::with_recording_quiet(this, |l, _| {
        let held = l.waits().builds.held();
        held.jobs.len() + jobs.len() > MOST || jobs.iter().any(|j| held.jobs.iter().any(|h| h.dest == j.dest))
    });
    match again {
        // Not one of our lists: the caller counts it.
        None => return Some(jobs),
        Some(true) => before(list),
        Some(false) => {}
    }
    let copies = COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    crate::list::with_recording_quiet(this, move |l, _| {
        for (copy, at, len) in &copies {
            copy.refresh(l, *at, *len, Ask::sized(Who::RtRange, *len));
        }
        let waits = l.waits();
        let mut held = waits.builds.held();
        for job in &mut jobs {
            if let Some((at, _)) = job.scratch
                && !held.taken.take(at, job.info.UpdateScratchDataSizeInBytes)
            {
                job.scratch = None;
                count(OWN_SCRATCH, 1);
            }
        }
        count(CALLS, 1);
        count(JOBS, jobs.len() as u64);
        held.calls += 1;
        held.jobs.append(&mut jobs);
        waits.keep();
    });
    None
}

/// Whether `list` holds builds.
#[inline]
pub(crate) fn holding(list: &HostList) -> bool {
    on() && {
        let held = list.waits().builds.held();
        !held.jobs.is_empty() || held.trail.is_some()
    }
}

/// Before a build call that is not held, a rehydrate or a structure copy on
/// the title's list `list`: what it holds is recorded.
pub(super) fn before(list: usize) {
    if !on() {
        return;
    }
    crate::list::with_recording_quiet(list as crate::object::This, |l, _| {
        if holding(l) {
            count(BY_BUILD, 1);
            merge::flush(l);
        }
    });
}

/// Before the title's barrier call with a texture in it: what `list` holds
/// is recorded.
pub(crate) fn before_textures(list: &HostList) {
    if holding(list) {
        count(BY_TEXTURE, 1);
        merge::flush(list);
    }
}

/// The title's global barriers `globals` were recorded on `list`, which
/// holds builds: recorded again behind them.
pub(crate) fn passed(list: &HostList, globals: &[Global]) {
    let mut held = list.waits().builds.held();
    count(PASSED, 1);
    if !held.jobs.is_empty() {
        for g in globals {
            join(&mut held.behind, *g);
        }
    }
    // (The batch runs ahead of this list, where the barrier stands: what the builds of the
    // calls after it are to wait for, it waits for too. A barrier of the title's older kind
    // comes with nothing said: any before any.)
    if let Some(open) = held.trail.as_mut() {
        let globals = if globals.is_empty() { std::slice::from_ref(&crate::barriers::FULL) } else { globals };
        open.barrier(globals.to_vec());
    }
}

/// Adds `g` to `all`, joined to one there if D3D12 takes one barrier for both.
pub(super) fn join(all: &mut Vec<Global>, g: Global) {
    for one in all.iter_mut() {
        if let Some(both) = merge::joined(one, &g) {
            *one = both;
            return;
        }
    }
    all.push(g);
}

/// Records what `list` holds ([`crate::barriers::merge::flush`] calls it
/// first): the builds of all the calls as one call's, and the title's
/// barriers since the first of them once more.
pub(crate) fn flush(list: &HostList) {
    if !on() {
        return;
    }
    let Held { trail, mut jobs, calls, behind, .. } = std::mem::take(&mut *list.waits().builds.held());
    // (Sealed: work comes, which goes in this list, behind it.)
    drop(trail);
    if jobs.is_empty() {
        return;
    }
    // (A structure whose memory the title took back meanwhile, on another thread, is gone:
    // nothing can name what its update would have written.)
    let all = jobs.len();
    keep_standing(&mut jobs);
    count(GONE, (all - jobs.len()) as u64);
    if !jobs.is_empty()
        && let Some(ready) = made()
    {
        static SAID: AtomicU64 = AtomicU64::new(0);
        let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || (n.is_power_of_two() && n.trailing_zeros().is_multiple_of(6)) {
            tracing::info!(
                target: "larp_gpu::host",
                times = n,
                calls,
                structures = jobs.len(),
                "LARP_RT_BUILD_MERGE: build calls of the title's recorded as one"
            );
        }
        count(BATCHES, 1);
        if repeats::timed(repeats::RECORD, || record_jobs(ready, list, jobs, false)) {
            // Our passes set the compute root signature and pipeline; the draw state is not at
            // hand here, so the next draw or dispatch sets all of it again.
            list.leave_pass_state();
        }
    }
    if !behind.is_empty() {
        crate::barriers::record(&list.list7, &behind, &[]);
    }
}

/// Behind the report of the card's time: what was held since the last.
pub(crate) fn report(frames: f64) {
    if !on() {
        return;
    }
    let n: [f64; 9] = std::array::from_fn(|i| N[i].swap(0, Ordering::Relaxed) as f64 / frames);
    tracing::info!(
        target: "larp_gpu::host",
        "the title's structure builds held (LARP_RT_BUILD_MERGE), per frame over {frames:.0} frames: {:.1} build calls, \
         {:.1} of them held with {:.1} updates, recorded as {:.1} calls (by a barrier with a texture {:.1}, by a build call \
         not held {:.1}, the rest by the next work); {:.1} title global barriers let through, {:.1} updates on scratch of \
         the layer's, {:.2} structures gone meanwhile",
        n[ASKED], n[CALLS], n[JOBS], n[BATCHES], n[BY_TEXTURE], n[BY_BUILD], n[PASSED], n[OWN_SCRATCH], n[GONE],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_are_held_unless_told_not_to_or_another_holds() {
        assert!(holds(None, true), "on from the factory");
        assert!(holds(Some(true), true));
        assert!(!holds(Some(false), true));
        for asked in [None, Some(true), Some(false)] {
            assert!(!holds(asked, false), "{asked:?}");
        }
    }

    #[test]
    fn a_scratch_range_is_given_once() {
        let mut taken = Taken::default();
        assert!(taken.take(0x1000, 0x100));
        // Beside it, on either side.
        assert!(taken.take(0x1100, 0x100));
        assert!(taken.take(0x0F00, 0x100));
        // The same, inside, across an end.
        assert!(!taken.take(0x1000, 0x100));
        assert!(!taken.take(0x1080, 0x10));
        assert!(!taken.take(0x11FF, 0x100));
        assert!(!taken.take(0x0E00, 0x101));
        assert!(taken.take(0x1200, 0x100));
    }

    #[test]
    fn the_barriers_behind_order_all_that_each_did() {
        let build = |after: [u32; 2], access: [u32; 2]| Global { sync: after, access };
        let mut all = Vec::new();
        join(&mut all, build([0x1, 0x2], [0x8, 0x10]));
        join(&mut all, build([0x1, 0x2], [0x8, 0x10]));
        assert_eq!(all.len(), 1);
        let one = all[0];
        join(&mut all, crate::barriers::FULL);
        // Joined to one, or kept beside it: never lost.
        assert!(all.iter().any(|g| g.access == crate::barriers::FULL.access), "{:?}", all.len());
        assert!(all.len() <= 2);
        let _ = one;
    }

    #[test]
    fn nothing_held_takes_no_call() {
        assert!(!takes(&[]));
    }
}
