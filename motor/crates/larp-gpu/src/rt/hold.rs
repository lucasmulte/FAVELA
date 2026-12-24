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
//!
//! With `LARP_RT_AHEAD` a call is held before its builds are made ready, which
//! threads of ours do ([`ahead`], [`push_ahead`]); they join the others where
//! they are recorded, or where a call held the old way comes behind them.
//!
//! With `LARP_RT_UPDATES_LEAN` the updates held are flat ([`lean`], [`push_lean`])
//! and recorded so, unless a call held the old way stands among them: then all
//! are recorded the old way ([`Held::as_jobs`]).

use super::*;
use crate::barriers::{Global, merge};
use std::collections::HashSet;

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

/// Index the already held destinations and skip scratch searches beyond the furthest end.
fn indexed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_RT_HOLD_INDEX");
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_RT_HOLD_INDEX=1: held destinations indexed and rising scratch ranges checked by their end");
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
    /// A membership index only: `jobs` still owns order, multiplicity and length.
    destinations: Option<HashSet<u64>>,
    /// The calls held whose jobs threads of ours make (`LARP_RT_AHEAD`), all behind `jobs`.
    ahead: ahead::Calls<ahead::Updates>,
    /// The updates held flat (`LARP_RT_UPDATES_LEAN`): only where there are no `jobs`.
    lean: lean::Batch,
    /// The calls held made flat beside their jobs (its `check` alone).
    beside: Option<Box<lean::check::Beside>>,
    calls: u64,
    /// The scratch of `jobs`, or of `lean`.
    taken: Taken,
    /// The title's global barriers since the first call held.
    behind: Vec<Global>,
}

impl Held {
    fn writes(&self, dest: u64) -> bool {
        if !self.lean.is_empty() {
            self.lean.writes(dest)
        } else if let Some(destinations) = &self.destinations {
            destinations.contains(&dest)
        } else {
            self.jobs.iter().any(|j| j.dest == dest)
        }
    }

    fn append_jobs(&mut self, jobs: &mut Vec<Job>, index: bool) {
        if index {
            self.destinations.get_or_insert_with(HashSet::new).extend(jobs.iter().map(|j| j.dest));
        }
        self.jobs.append(jobs);
    }

    /// Whether builds are held.
    fn builds(&self) -> bool {
        !self.jobs.is_empty() || !self.ahead.is_empty() || !self.lean.is_empty()
    }

    /// Holds `jobs` behind the others, each on the title's scratch if it has it ([`Taken::give`]).
    fn hold(&mut self, jobs: &mut Vec<Job>, take: fn(&mut Taken, u64, u64) -> bool) {
        for job in jobs.iter_mut() {
            let Some(titles) = job.scratch else { continue };
            job.scratch = self.taken.give(titles, job.info.UpdateScratchDataSizeInBytes, take);
            if job.scratch.is_none() {
                count(OWN_SCRATCH, 1);
            }
        }
        self.append_jobs(jobs, indexed());
    }

    /// Holds the updates of `call` behind the others, each on the title's scratch if it has it.
    /// `call` is empty then.
    fn hold_lean(&mut self, call: &mut lean::Batch) {
        count(OWN_SCRATCH, lean::on_titles(call, &mut self.taken));
        if self.jobs.is_empty() {
            self.lean.append(call);
        } else {
            self.append_jobs(&mut std::mem::take(call).into_jobs(), indexed());
        }
    }

    /// The updates held flat become jobs, each with the scratch it has: one held the old way
    /// comes behind them.
    fn as_jobs(&mut self) {
        if !self.lean.is_empty() {
            let mut jobs = std::mem::take(&mut self.lean).into_jobs();
            self.append_jobs(&mut jobs, indexed());
        }
    }

    /// The jobs of the calls left to threads of ours, in the title's order, held on `l` behind
    /// the others as [`push`] holds a call's.
    fn settle(&mut self, l: &HostList) {
        if self.ahead.is_empty() {
            return;
        }
        for ahead::Jobs { mut jobs, copies } in std::mem::take(&mut self.ahead).jobs() {
            refresh(l, &copies);
            self.hold(&mut jobs, Taken::take_behind);
        }
    }
}

/// The host copies a call's jobs read, brought up to date with `l`.
fn refresh(l: &HostList, copies: &[(Arc<crate::shadow::Shadow>, u64, u64)]) {
    for (copy, at, len) in copies {
        copy.refresh(l, *at, *len, Ask::sized(Who::RtRange, *len));
    }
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

    /// Whether builds are held.
    fn any(&self) -> bool {
        self.held().builds()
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
pub(super) struct Taken {
    ranges: Vec<(u64, u64)>,
    /// The furthest end of one.
    most: u64,
}

impl Taken {
    /// Takes `[at, at + len)` if no range taken meets it.
    pub(super) fn take(&mut self, at: u64, len: u64) -> bool {
        self.take_impl(at, len, indexed())
    }

    fn take_impl(&mut self, at: u64, len: u64, index: bool) -> bool {
        let end = at + len;
        // If at is beyond every accepted end, `at < e` is false for every range.
        if (!index || at < self.most) && self.ranges.iter().any(|&(a, e)| at < e && a < end) {
            return false;
        }
        self.ranges.push((at, end));
        self.most = self.most.max(end);
        true
    }

    /// The title's scratch `titles` (where, how many bytes) as an update that needs `needs` of
    /// them has it: none, and it gets scratch of the layer's, where `take` finds some of them
    /// given already. A range too short for the update is left with it and nothing of it is
    /// taken: it is refused where it is recorded, as in a call that is not held ([`takes`]).
    /// Threads of ours know what an update needs only once they have made it, behind the call,
    /// so they cannot leave such a call to the old way.
    pub(super) fn give(&mut self, titles: (u64, u64), needs: u64, take: fn(&mut Taken, u64, u64) -> bool) -> Option<(u64, u64)> {
        let (at, range) = titles;
        (needs > range || take(self, at, needs)).then_some(titles)
    }

    /// [`Taken::take`], the same answer, with nothing looked through for a range behind all
    /// taken: the title hands the builds of a batch rising ones.
    pub(super) fn take_behind(&mut self, at: u64, len: u64) -> bool {
        self.take_impl(at, len, true)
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
pub(super) fn takes(jobs: &[Job]) -> bool {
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
    takes_in_place(s, j.dest, j.cleared)
}

/// Whether `s` takes an update of the structure `dest` in place; `cleared`: one with a geometry
/// built empty ([`Job::cleared`]).
pub(super) fn takes_in_place(s: &Structure, dest: u64, cleared: bool) -> bool {
    !s.top && s.updatable && s.gpu == dest && s.lease.is_none() && update_keeps_counts(cleared, s.cleared)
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
        let mut held = l.waits().builds.held();
        held.settle(l);
        held.as_jobs();
        held.jobs.len() + jobs.len() > MOST || jobs.iter().any(|j| held.writes(j.dest))
    });
    match again {
        // Not one of our lists: the caller counts it.
        None => return Some(jobs),
        Some(true) => before(list),
        Some(false) => {}
    }
    let copies = COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    crate::list::with_recording_quiet(this, move |l, _| {
        refresh(l, &copies);
        let waits = l.waits();
        let mut held = waits.builds.held();
        count(CALLS, 1);
        count(JOBS, jobs.len() as u64);
        held.calls += 1;
        held.hold(&mut jobs, Taken::take);
        lean::check::held(&mut held.beside);
        waits.keep();
    });
    None
}

/// [`push`] of a call whose jobs threads of ours make (`LARP_RT_AHEAD`): updates in place of the
/// structures `names`, each standing and none twice. `leave` leaves it to them, once what is held
/// on the title's list `list` lets it in. Whether it is held: not on a list that is none of ours.
pub(super) fn push_ahead(list: usize, names: &[u64], leave: impl FnOnce() -> Arc<ahead::Call>) -> bool {
    let this = list as crate::object::This;
    // (As in [`push`]: a second update of a structure, or more than are held at once.)
    let again = crate::list::with_recording_quiet(this, |l, _| {
        let held = l.waits().builds.held();
        let writes = |&name: &u64| held.ahead.writes(name) || held.writes(name);
        held.jobs.len() + held.ahead.structures() + names.len() > MOST || names.iter().any(writes)
    });
    match again {
        None => return false,
        Some(true) => before(list),
        Some(false) => {}
    }
    crate::list::with_recording_quiet(this, |l, _| {
        let waits = l.waits();
        let mut held = waits.builds.held();
        count(ASKED, 1);
        count(CALLS, 1);
        count(JOBS, names.len() as u64);
        held.calls += 1;
        held.ahead.add(names, leave());
        waits.keep();
    });
    true
}

/// [`push`] of a call whose updates are made flat (`LARP_RT_UPDATES_LEAN`), each of a structure
/// that stands and none twice. Whether it is held: not on a list that is none of ours. `call`'s
/// updates are gone from it then.
pub(super) fn push_lean(list: usize, call: &mut lean::Call) -> bool {
    let done = crate::list::with_recording_quiet(list as crate::object::This, |l, _| {
        let waits = l.waits();
        // (As in [`push`]: a second update of a structure, or more than are held at once.)
        let again = {
            let held = waits.builds.held();
            held.jobs.len() + held.lean.len() + call.batch.len() > MOST || call.batch.names().any(|name| held.writes(name))
        };
        if again && holding(l) {
            count(BY_BUILD, 1);
            merge::flush(l);
        }
        refresh(l, &call.copies);
        refresh(l, &call.scratch);
        let mut held = waits.builds.held();
        count(ASKED, 1);
        count(CALLS, 1);
        count(JOBS, call.batch.len() as u64);
        held.calls += 1;
        held.hold_lean(&mut call.batch);
        waits.keep();
    });
    done.is_some()
}

/// Whether `list` holds builds.
#[inline]
pub(crate) fn holding(list: &HostList) -> bool {
    on() && {
        let held = list.waits().builds.held();
        held.builds() || held.trail.is_some()
    }
}

/// Whether builds the title asked for stand on `list` that are not recorded: work, though of a call
/// left to threads of ours nothing is noted on the list yet, so [`HostList::untouched`] does not
/// tell of it. (A batch open, which [`holding`] tells of too, has a list of its own.)
pub(crate) fn unrecorded(list: &HostList) -> bool {
    on() && list.waits().builds.any()
}

/// For the tests of `crate::list`: a call left to threads of ours, of no update, held on `list` as
/// [`push_ahead`] holds one.
#[cfg(test)]
pub(crate) fn hold_a_call(list: &HostList) {
    let waits = list.waits();
    waits.builds.held().ahead.add(&[7], ahead::left_to_nobody());
    waits.keep();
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
    if held.builds() {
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
    let mut held = std::mem::take(&mut *list.waits().builds.held());
    // (Sealed: work comes, which goes in this list, behind it.)
    drop(held.trail.take());
    // (What threads of ours make ready is taken, and waited for if it must be.)
    held.settle(list);
    let Held { mut jobs, lean, beside, calls, behind, .. } = held;
    if jobs.is_empty() && lean.is_empty() {
        return;
    }
    // (A structure whose memory the title took back meanwhile, on another thread, is gone:
    // nothing can name what its update would have written.)
    if !jobs.is_empty() {
        let all = jobs.len();
        keep_standing(&mut jobs);
        count(GONE, (all - jobs.len()) as u64);
    }
    // (One of the two is empty; what is gone of the flat ones their recording finds.)
    let structures = jobs.len() + lean.len();
    if structures > 0
        && let Some(ready) = made()
    {
        static SAID: AtomicU64 = AtomicU64::new(0);
        let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || (n.is_power_of_two() && n.trailing_zeros().is_multiple_of(6)) {
            tracing::info!(
                target: "larp_gpu::host",
                times = n,
                calls,
                structures,
                "LARP_RT_BUILD_MERGE: build calls of the title's recorded as one"
            );
        }
        count(BATCHES, 1);
        let recorded = || match beside {
            _ if !lean.is_empty() => {
                let (gone, passes) = lean::record(ready, list, lean);
                count(GONE, gone);
                passes
            }
            Some(beside) => lean::check::recorded(ready, list, jobs, *beside),
            None => record_jobs(ready, list, jobs, false),
        };
        if repeats::timed(repeats::RECORD, recorded) {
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
    fn a_range_behind_all_taken_is_given_as_one_looked_for() {
        // The title's cursor: it rises, and begins again within what is held; ranges of no
        // byte among them.
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        for _ in 0..200 {
            let (mut looked, mut behind) = (Taken::default(), Taken::default());
            let mut at = 0x1000 * next(4);
            for _ in 0..60 {
                let len = next(5) * 100;
                assert_eq!(looked.take_impl(at, len, false), behind.take_behind(at, len), "{at:#x} {len}");
                assert_eq!((&looked.ranges, looked.most), (&behind.ranges, behind.most));
                at = if next(12) == 0 { 0x100 * next(80) } else { at + len.next_multiple_of(256) };
            }
        }
    }

    #[test]
    fn indexed_destinations_preserve_batch_membership_and_order() {
        let (mut original, mut indexed) = (Held::default(), Held::default());
        for names in [&[7, 7, 8][..], &[9, 10], &[8, 11], &[10], &[12, 12], &[7]] {
            let mut a = names.iter().map(|&name| job(name)).collect::<Vec<_>>();
            let mut b = names.iter().map(|&name| job(name)).collect::<Vec<_>>();
            let repeat = a.iter().any(|j| original.writes(j.dest));
            assert_eq!(repeat, b.iter().any(|j| indexed.writes(j.dest)));
            if repeat {
                original = Held::default();
                indexed = Held::default();
            }
            original.append_jobs(&mut a, false);
            indexed.append_jobs(&mut b, true);
            assert_eq!(original.jobs.iter().map(|j| j.dest).collect::<Vec<_>>(), indexed.jobs.iter().map(|j| j.dest).collect::<Vec<_>>());
        }
    }

    /// The update `n` of a frame: of the `n`th structure, its fields made up from `n`, on a
    /// scratch that comes round.
    fn job(n: u64) -> Job {
        let header = Header { top: false, flags: 0x21, count: 0, descs: 0 };
        let Some(mut job) = job_of(0x100 * (n + 1), Ok(header), |_, _| Err(Refusal::Unreadable)) else { panic!("nothing to refuse") };
        job.info.ResultDataMaxSizeInBytes = 1000 + n;
        job.info.UpdateScratchDataSizeInBytes = 100 + 90 * (n % 4);
        job.scratch = Some((0x9000 + 256 * (n % 70), 512));
        job.range = 1000 + n;
        job
    }

    /// Calls of so many updates from the one of that number on.
    struct Made;
    impl ahead::Make for Made {
        type Note = (u64, u64);
        type Out = ahead::Jobs;
        fn make(&(from, many): &(u64, u64)) -> ahead::Jobs {
            ahead::Jobs { jobs: (from..from + many).map(job).collect(), copies: Vec::new() }
        }
    }

    #[test]
    fn calls_made_by_threads_are_held_as_those_made_at_the_call() {
        // Sixty calls of 1 to 24 updates, as a frame of the title's.
        let mut from = 0;
        let calls: Vec<(u64, u64)> = (0..60)
            .map(|i| {
                let many = 1 + (i * 7) % 24;
                from += many;
                (from - many, many)
            })
            .collect();
        let mut at_call = Held::default();
        for &(from, many) in &calls {
            let mut jobs: Vec<Job> = (from..from + many).map(job).collect();
            at_call.hold(&mut jobs, Taken::take);
        }
        let mut by_threads = Held::default();
        for mut made in ahead::taken_from_threads::<Made>("hold-test-ahead", 3, &calls) {
            by_threads.hold(&mut made.jobs, Taken::take_behind);
        }
        assert_eq!(at_call.jobs.len() as u64, from);
        assert_eq!(at_call.jobs.len(), by_threads.jobs.len());
        for (a, b) in by_threads.jobs.iter().zip(&at_call.jobs) {
            // (The scratch too: who has the title's, and who the layer's.)
            assert_eq!(ahead::check::differs(a, b), None, "structure {:#x}", b.dest);
        }
        let own = at_call.jobs.iter().filter(|j| j.scratch.is_none()).count();
        assert!(own > 0 && own < at_call.jobs.len(), "{own}");
    }

    #[test]
    fn an_update_too_large_for_its_scratch_is_left_with_it() {
        let on = |at: u64, range: u64| {
            let mut job = job(0);
            job.scratch = Some((at, range));
            job
        };
        let needs = job(0).info.UpdateScratchDataSizeInBytes;
        let takers: [fn(&mut Taken, u64, u64) -> bool; 2] = [Taken::take, Taken::take_behind];
        for take in takers {
            let mut held = Held::default();
            // The second and the third on the range of the first, the third too large for it; the
            // fourth too large for a range of its own, which the fifth has then.
            let ranges = [(0x9000, needs), (0x9000, needs), (0x9000, needs - 1), (0xA000, needs - 1), (0xA000, needs)];
            let mut jobs: Vec<Job> = ranges.iter().map(|&(at, range)| on(at, range)).collect();
            held.hold(&mut jobs, take);
            let left: Vec<Option<(u64, u64)>> = held.jobs.iter().map(|j| j.scratch).collect();
            assert_eq!(left, [Some(ranges[0]), None, Some(ranges[2]), Some(ranges[3]), Some(ranges[4])]);
        }
    }

    /// Whether the recording refuses the update `job` for its scratch ([`record_jobs`]).
    fn refused(job: &Job) -> bool {
        job.scratch.is_some_and(|(_, range)| job.info.UpdateScratchDataSizeInBytes > range)
    }

    /// [`Made`], with every seventh update on a range of the title's too short for it.
    struct Short;
    impl Short {
        fn job(n: u64) -> Job {
            let mut job = job(n);
            if n % 7 == 3 {
                job.info.UpdateScratchDataSizeInBytes = 513 + n;
            }
            job
        }
    }
    impl ahead::Make for Short {
        type Note = (u64, u64);
        type Out = ahead::Jobs;
        fn make(&(from, many): &(u64, u64)) -> ahead::Jobs {
            ahead::Jobs { jobs: (from..from + many).map(Short::job).collect(), copies: Vec::new() }
        }
    }

    #[test]
    fn an_update_too_large_for_its_scratch_is_refused_whoever_made_it() {
        // What a call that is not held has refused: the title's scratch is with each update.
        let calls: Vec<(u64, u64)> = (0..40).map(|i| (i * 11, 11)).collect();
        let all = 40 * 11;
        let at_call: Vec<u64> = (0..all).map(Short::job).filter(refused).map(|j| j.dest).collect();
        assert_eq!(at_call.len() as u64, (0..all).filter(|n| n % 7 == 3).count() as u64);
        // Made by threads behind the call, where the title's scratch comes round (70 ranges).
        let mut by_threads = Held::default();
        for mut made in ahead::taken_from_threads::<Short>("hold-test-short", 3, &calls) {
            by_threads.hold(&mut made.jobs, Taken::take_behind);
        }
        assert_eq!(by_threads.jobs.iter().filter(|j| refused(j)).map(|j| j.dest).collect::<Vec<_>>(), at_call);
        // As the thread of `LARP_RT_TRAIL` gives it, one update after another.
        let mut taken = Taken::default();
        let on_trail = (0..all).map(Short::job).filter_map(|mut j| {
            j.scratch = j.scratch.and_then(|titles| taken.give(titles, j.info.UpdateScratchDataSizeInBytes, Taken::take));
            refused(&j).then_some(j.dest)
        });
        assert_eq!(on_trail.collect::<Vec<_>>(), at_call);
        // And what fits is given as if those were not there: nothing of theirs is taken.
        let mut without = Taken::default();
        for j in (0..all).map(Short::job).filter(|j| !refused(j)) {
            without.give(j.scratch.expect("the title's"), j.info.UpdateScratchDataSizeInBytes, Taken::take);
        }
        assert_eq!(taken.ranges, without.ranges);
        assert_eq!(by_threads.taken.ranges, without.ranges);
    }

    #[test]
    fn a_call_left_to_threads_is_a_build_held() {
        // (What a wait for a memory value asks: it may not go before one.)
        let builds = Builds::default();
        assert!(!builds.any());
        builds.held().ahead.add(&[7], ahead::left_to_nobody());
        assert!(builds.any() && builds.held().ahead.writes(7));
        let builds = Builds::default();
        builds.held().hold(&mut vec![job(0)], Taken::take);
        assert!(builds.any());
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

    /// The jobs of the updates `first` to `first + many` ([`lean::some_updates`]).
    fn flat(first: u64, many: u64) -> Vec<Job> {
        lean::some_updates(first, many).into_jobs()
    }

    #[test]
    fn updates_held_flat_are_held_as_their_jobs_are() {
        // Calls the one way, the other, and turn about: a call of jobs makes jobs of what is flat,
        // and what comes behind it stays with them.
        let calls: Vec<(u64, u64)> = (0..30).map(|i| (i * 13, 1 + (i * 5) % 13)).collect();
        let mut as_jobs = Held::default();
        for &(first, many) in &calls {
            as_jobs.hold(&mut flat(first, many), Taken::take);
        }
        for by_jobs in [30, 0, 11, 29] {
            let mut held = Held::default();
            for (i, &(first, many)) in calls.iter().enumerate() {
                assert!(!held.writes(lean::update_name(first)));
                if i == by_jobs {
                    held.as_jobs();
                    held.hold(&mut flat(first, many), Taken::take);
                } else {
                    let mut call = lean::some_updates(first, many);
                    held.hold_lean(&mut call);
                    assert!(call.is_empty());
                }
                assert!(held.builds() && held.writes(lean::update_name(first + many - 1)));
            }
            // (Flat to the end only where no call was not.)
            assert_eq!((held.jobs.is_empty(), held.lean.is_empty()), if by_jobs == 30 { (true, false) } else { (false, true) });
            assert_eq!(held.taken.ranges, as_jobs.taken.ranges);
            held.as_jobs();
            assert!(held.lean.is_empty() && held.jobs.len() == as_jobs.jobs.len());
            for (a, b) in held.jobs.iter().zip(&as_jobs.jobs) {
                assert_eq!(ahead::check::differs(a, b), None, "structure {:#x}", b.dest);
            }
        }
        let own = as_jobs.jobs.iter().filter(|j| j.scratch.is_none()).count();
        assert!(own > 0 && own < as_jobs.jobs.len(), "{own}");
    }
}
