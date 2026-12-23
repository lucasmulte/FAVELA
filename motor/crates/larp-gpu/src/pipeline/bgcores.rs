//! `LARP_BG_ECORES`: work the frame does not wait for, on cores the frame
//! needs least (an Intel hybrid's efficient cores; an X3D's block without
//! the larger cache; `larp_core::processor::Processor::background`).
//!
//! In the title's world only. While the opening is prepared, and whenever
//! the title waits for every pipeline, the workers have every core.
//!
//! - A pipeline worker keeps to them for a pipeline no draw asked for. While
//!   a title thread waits for any pipeline ([`Waiting`]) none does, and those
//!   that did are let off by the one that waits: what it waits for may itself
//!   wait for one of theirs (a shader both use, the driver's compiler). So
//!   too as the title begins to wait for every pipeline.
//! - A storage worker, only where asked for: the title may stand waiting for
//!   what it reads, and an efficient core decompresses more slowly.
//!
//! CPU sets, not an affinity: a preference, which a narrower affinity of the
//! process's still bounds, and nothing is refused where those cores are
//! taken away.
//!
//! The idea is of skuza-oss/vodka 0.9.0 (360e65a, `LARP_BG_ECORES`;
//! GPL-3.0-or-later), which binds the threads by affinity and the storage
//! ones always; the rule and the code here are ours.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use larp_core::processor::{self, Processor};

/// Which work is asked to keep off the frame's cores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Asked {
    pipelines: bool,
    storage: bool,
}

/// `LARP_BG_ECORES`: `1`/`on` both, `pipelines` or `storage` one of them,
/// `0`/`off` none; `None` for `auto`: unset, empty, or none of the words
/// (with a warning).
fn parse(value: Option<&str>) -> Option<Asked> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "auto") => None,
        Some("0" | "off" | "false" | "no") => Some(Asked::default()),
        Some("1" | "on" | "true" | "yes") => Some(Asked { pipelines: true, storage: true }),
        Some("pipelines") => Some(Asked { pipelines: true, storage: false }),
        Some("storage") => Some(Asked { pipelines: false, storage: true }),
        Some(other) => {
            tracing::warn!(target: "larp_gpu::host", value = other, "LARP_BG_ECORES: not 0, 1, pipelines, storage or auto; auto is used");
            None
        }
    }
}

/// What is done on `processor`, and the threads the work keeps to: as
/// `asked`, or by default the pipeline workers alone where the processor is
/// one it is known to suit. Nothing where the process may use fewer than
/// four of those threads (`allowed`), nor by default where someone chose the
/// process's processors (`outside`).
fn choose(asked: Option<Asked>, processor: Option<&Processor>, allowed: u64, outside: bool) -> (Asked, u64) {
    let nothing = (Asked::default(), 0);
    let Some(background) = processor.and_then(Processor::background) else { return nothing };
    let threads = background.threads & allowed;
    let does = asked.unwrap_or(Asked { pipelines: background.by_default && !outside, storage: false });
    if threads.count_ones() < 4 || does == Asked::default() { nothing } else { (does, threads) }
}

/// The choice, and the CPU sets of its threads. Made and logged once.
fn choice() -> &'static (Asked, Vec<u32>) {
    static CHOICE: OnceLock<(Asked, Vec<u32>)> = OnceLock::new();
    CHOICE.get_or_init(|| {
        let asked = parse(std::env::var("LARP_BG_ECORES").ok().as_deref())
            .or_else(|| (!larp_core::switch::pc_rules()).then(Asked::default));
        let allowed = processor::allowed().unwrap_or(0);
        let (mut does, threads) = choose(asked, processor::this(), allowed, processor::chosen_outside());
        // (CPU sets the process prefers, chosen outside or by the layer, are
        // not left: a thread's own would replace them.)
        let preferred = processor::preferred_for_process();
        let mut sets = processor::cpu_sets(threads);
        sets.retain(|id| preferred.is_empty() || preferred.contains(id));
        if sets.len() < 4 {
            does = Asked::default();
            sets.clear();
        }
        tracing::info!(
            target: "larp_gpu::host",
            pipelines = does.pipelines,
            storage = does.storage,
            threads = sets.len(),
            by_hand = asked.is_some(),
            "background work kept off the frame's cores in the world (LARP_BG_ECORES){}",
            if does.pipelines || does.storage { "; UNTESTED on such a processor" } else { "" }
        );
        (does, sets)
    })
}

/// The workers that may be let off by another thread ([`let_go`]); as many
/// as can be raised by one (`make::BOOSTABLE`).
const WORKERS: usize = 64;

/// Whether pipeline worker `i` keeps to those cores now. Turned, with the
/// CPU sets, only under the worker's lock (`make::PRIORITY_LOCKS`), by the
/// worker between pipelines or by a thread that lets it off: the flag and
/// what Windows was told never part.
static KEPT: [AtomicBool; WORKERS] = [const { AtomicBool::new(false) }; WORKERS];
/// Workers that make a pipeline on those cores ([`Place`]).
static PLACES: AtomicUsize = AtomicUsize::new(0);
/// Title threads that wait for a pipeline now ([`Waiting`]).
static WAITS: AtomicUsize = AtomicUsize::new(0);

/// Whether pipeline workers keep to those cores at all.
pub(super) fn pipelines() -> bool {
    choice().0.pipelines
}

/// One of `count`'s places, of which there are `most`, given back as it is
/// dropped. As many as the cores: with all taken, one more worker has every
/// core, and a batch is not held up behind them.
pub(super) struct Place(&'static AtomicUsize);

impl Place {
    fn take(count: &'static AtomicUsize, most: usize) -> Option<Self> {
        let taken = count.fetch_update(Ordering::AcqRel, Ordering::Relaxed, |n| (n < most).then_some(n + 1));
        // (Made only if taken: dropped, it gives a place back.)
        taken.is_ok().then(|| Self(count))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What [`worker`] did.
pub(super) struct Turned {
    /// Its CPU sets were changed: what else it had chosen with them is gone.
    pub(super) changed: bool,
    /// It keeps to those cores; held while it makes the pipeline.
    pub(super) place: Option<Place>,
}

/// Before pipeline worker `i` makes its next pipeline: keeps it to those
/// cores where `unasked` (in the world, and no draw asked for it), no title
/// thread waits and there is a place, or gives it every core again. `lock` is
/// the worker's.
pub(super) fn worker(i: usize, lock: &Mutex<()>, unasked: impl Fn() -> bool) -> Turned {
    let sets = &choice().1;
    let Some(kept) = KEPT.get(i) else { return Turned { changed: false, place: None } };
    let wanted = || WAITS.load(Ordering::SeqCst) == 0 && unasked();
    let mut place = if wanted() { Place::take(&PLACES, sets.len()) } else { None };
    if kept.load(Ordering::Acquire) == place.is_some() {
        // As it is. (Kept, and let off from here on by one that waits: off.)
        return Turned { changed: false, place };
    }
    // Looked at again under the lock: a thread that waits says so before it
    // takes the lock to let the worker off, so it is seen here, or it comes
    // after and finds the worker kept.
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !wanted() {
        place = None;
    }
    let changed = turn(kept, place.is_some(), |keep| processor::keep_this_thread_on(if keep { sets } else { &[] }));
    Turned { changed, place }
}

/// Turns `kept` to `keep` by `set`, if it is not so: whether it was turned.
/// One `set` refuses is noted as done all the same, not to ask again at each
/// pipeline.
fn turn(kept: &AtomicBool, keep: bool, set: impl FnOnce(bool) -> bool) -> bool {
    if kept.swap(keep, Ordering::AcqRel) == keep {
        return false;
    }
    set(keep);
    true
}

/// Lets pipeline worker `i` run on every core.
///
/// # Safety
/// `thread` is worker `i`'s live handle, with the right to set its limited
/// information, and the caller holds the worker's lock.
pub(super) unsafe fn let_go(i: usize, thread: *mut c_void) {
    if let Some(kept) = KEPT.get(i) {
        // SAFETY: the caller's word.
        turn(kept, false, |_| unsafe { processor::keep_thread_on(thread, &[]) });
    }
}

/// A title thread waits for a pipeline: no worker keeps to those cores until
/// it is dropped.
pub(super) struct Waiting(bool);

impl Waiting {
    /// `let_all_go`: lets off every worker that keeps to them, each under its
    /// lock. Nothing where no worker ever does.
    pub(super) fn new(let_all_go: impl FnOnce()) -> Self {
        let does = pipelines();
        if does {
            WAITS.fetch_add(1, Ordering::SeqCst);
            let_all_go();
        }
        Self(does)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if self.0 {
            WAITS.fetch_sub(1, Ordering::SeqCst);
        }
    }
}
/// Before the calling storage worker serves its next read, `in_world`
/// whether the title is in its world: keeps it to those cores or gives it
/// every core again, where asked for.
pub(super) fn storage(in_world: bool) {
    thread_local! {
        static HELD: Cell<bool> = const { Cell::new(false) };
    }
    let (does, sets) = choice();
    if does.storage && HELD.replace(in_world) != in_world {
        processor::keep_this_thread_on(if in_world { sets } else { &[] });
    }
}

#[cfg(test)]
mod tests {
    use larp_core::processor::simulated;

    use super::*;

    const BOTH: Asked = Asked { pipelines: true, storage: true };
    const PIPELINES: Asked = Asked { pipelines: true, storage: false };
    const NONE: Asked = Asked { pipelines: false, storage: false };

    #[test]
    fn the_words_are_read_and_anything_else_is_auto() {
        assert_eq!(parse(Some("1")), Some(BOTH));
        assert_eq!(parse(Some(" Pipelines ")), Some(PIPELINES));
        assert_eq!(parse(Some("storage")), Some(Asked { pipelines: false, storage: true }));
        assert_eq!(parse(Some("off")), Some(NONE));
        for auto in [None, Some(""), Some("auto"), Some("2")] {
            assert_eq!(parse(auto), None, "{auto:?}");
        }
    }

    /// The part it is for, its neighbours, and the owner's PC.
    #[test]
    fn by_default_only_pipelines_and_only_on_the_hybrids_it_suits() {
        let auto = |p: &Processor| choose(None, Some(p), u64::MAX, false);
        assert_eq!(auto(&simulated::core_14900k()), (PIPELINES, 0xFFFF_0000));
        assert_eq!(auto(&simulated::core_13600k()), (PIPELINES, 0xF_F000));
        for off in [
            simulated::core_12700k(),
            simulated::core_12400f(),
            simulated::ryzen_7950x3d(),
            simulated::ryzen_7600(),
            simulated::owner(),
        ] {
            assert_eq!(auto(&off), (NONE, 0), "{}", off.name);
        }
        assert_eq!(choose(None, None, u64::MAX, false), (NONE, 0));
        // Someone chose the process's processors.
        assert_eq!(choose(None, Some(&simulated::core_14900k()), u64::MAX, true), (NONE, 0));
    }

    #[test]
    fn asked_for_it_is_done_where_there_are_such_cores() {
        let owner = simulated::owner();
        assert_eq!(choose(Some(BOTH), Some(&owner), u64::MAX, false), (BOTH, 0x3F_C3FC));
        assert_eq!(choose(Some(PIPELINES), Some(&simulated::ryzen_7950x3d()), u64::MAX, false), (PIPELINES, 0xFFFF_0000));
        assert_eq!(choose(Some(BOTH), Some(&simulated::ryzen_7600()), u64::MAX, false), (NONE, 0));
        // Only the performance cores allowed, or three of the others.
        assert_eq!(choose(Some(BOTH), Some(&owner), 0xC0_3C03, false), (NONE, 0));
        assert_eq!(choose(Some(BOTH), Some(&owner), 0b1_1111, false), (NONE, 0));
        assert_eq!(choose(Some(NONE), Some(&simulated::core_14900k()), u64::MAX, false), (NONE, 0));
    }

    #[test]
    fn a_worker_is_turned_once_and_let_go_only_while_kept() {
        let kept = AtomicBool::new(false);
        let mut calls = Vec::new();
        let mut set = |keep| {
            calls.push(keep);
            true
        };
        assert!(!turn(&kept, false, &mut set));
        assert!(turn(&kept, true, &mut set));
        assert!(!turn(&kept, true, &mut set));
        // Let go by the one that waits; the worker keeps to them again at its next.
        assert!(turn(&kept, false, &mut set));
        assert!(turn(&kept, true, &mut set));
        assert_eq!(calls, [true, false, true]);
        // Turned even where Windows refuses: it is not asked at each pipeline.
        assert!(turn(&kept, false, |_| false));
        assert!(!turn(&kept, false, |_| panic!("asked again")));
    }

    #[test]
    fn there_are_as_many_places_as_cores() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let first = Place::take(&COUNT, 2);
        let second = Place::take(&COUNT, 2);
        assert!(first.is_some() && second.is_some());
        assert!(Place::take(&COUNT, 2).is_none());
        // One refused gives none back.
        assert_eq!(COUNT.load(Ordering::Relaxed), 2);
        drop(first);
        assert!(Place::take(&COUNT, 2).is_some());
        drop(second);
        assert_eq!(COUNT.load(Ordering::Relaxed), 0);
    }
}
