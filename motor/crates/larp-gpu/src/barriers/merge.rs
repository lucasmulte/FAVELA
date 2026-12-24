// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente gpu-cortes (09/12/2026). Ideia de esperas
// compartilhadas do fork Darner (darner-gpu, `DARNER_WAIT_SHARE`,
// GPL-3.0-or-later); desenho e codigo nossos.
//
//! `LARP_WAIT_MERGE=1` (off unless given): the title's global waits on a
//! host list are held back until the next call that may record work, and
//! the waits that meet nothing between them become one.
//!
//! A title wait that is all global barriers (a pipeline sync, or a barrier
//! group with buffer entries and no texture entry) is not recorded when
//! the title asks for it: it is kept on the list ([`Waits`]). Calls that
//! only set state ([`crate::list`]'s quiet ones: pipeline, tables,
//! constants, root views, heaps, index and vertex buffers) leave it kept;
//! any other call on the list, any wait of the layer's own and the list's
//! close record it first ([`flush`]). So a kept wait is always recorded
//! before the first work after it, at the place where the title asked,
//! give or take state settings, which no barrier orders.
//!
//! Two waits that meet nothing between them become one global barrier
//! whose syncs and accesses hold both: the syncs before and after joined,
//! an access side that is any (COMMON) in either stays any ([`joined`]).
//! It orders everything each of the two orders, and a later barrier that
//! would have chained on either chains on it. When D3D12 does not take
//! the joined pair in one global barrier, the first is recorded and the
//! second kept.
//!
//! Nothing else changes: texture barriers, the layer's waits and the order
//! of all work stay as they were. Counted for `LARP_CARD_TIMES`.

use super::{ACCESS_COMMON, ACCESS_NO_ACCESS, Global, SYNC_ALL, SYNC_NONE, record};
use crate::host::HostList;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// `LARP_WAIT_MERGE=1`.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked(std::env::var_os("LARP_WAIT_MERGE").as_deref());
        if on {
            tracing::info!("LARP_WAIT_MERGE=1: the title's global waits are held to the next work, and waits with nothing between them recorded as one");
        }
        on
    })
}

fn asked(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

/// Whether anything of the title's barriers may be held on a host list:
/// its global waits ([`on`]) or its barrier calls
/// (`LARP_BARRIER_COALESCE`, `LARP_SYNC_AFTER_COMPUTE`: [`super::coalesce`],
/// which shares this module's flush points), or the copies of depth textures
/// into their twins behind them (`LARP_TWIN_HOLD`: [`crate::twinhold`], which
/// shares them too). The callers of [`flush`] ask it first.
pub(crate) fn active() -> bool {
    on() || super::coalesce::holds() || crate::rt::hold::on() || crate::twinhold::on()
}

/// What a host list holds of the title's waits ([`on`]) and barrier calls
/// ([`super::coalesce`]).
#[derive(Default)]
pub(crate) struct Waits {
    /// A wait or barrier call is kept: read on every call on the list
    /// without the lock.
    kept: AtomicBool,
    held: Mutex<Option<Global>>,
    pending: Mutex<super::coalesce::Pending>,
    /// The title's structure updates held (`LARP_RT_BUILD_MERGE`).
    pub(crate) builds: crate::rt::hold::Builds,
    /// The copies of depth textures into their twins held
    /// (`LARP_TWIN_HOLD`), with a note of their own that there are any.
    pub(crate) twins: crate::twinhold::Held,
}

impl Waits {
    fn held(&self) -> std::sync::MutexGuard<'_, Option<Global>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The barrier calls held ([`super::coalesce`]).
    pub(crate) fn pending(&self) -> std::sync::MutexGuard<'_, super::coalesce::Pending> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Something is kept.
    pub(crate) fn keep(&self) {
        self.kept.store(true, Relaxed);
    }

    /// The held wait of [`on`], if any, recorded on `list` (before a barrier
    /// call is held behind it).
    pub(crate) fn put_held(&self, list: &HostList) {
        if let Some(kept) = self.held().take() {
            put(list, kept);
        }
    }

    /// As a list opened: nothing kept.
    pub(crate) fn opened(&self) {
        self.kept.store(false, Relaxed);
        *self.held() = None;
        self.pending().clear();
        self.builds.opened();
        self.twins.opened();
    }
}

/// Since the last report: title waits asked for, global barriers recorded
/// for them, waits joined into one kept, kept waits recorded because one
/// of the title's `Dispatch` or `DispatchX` calls came.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const ASKED: usize = 0;
const RECORDED: usize = 1;
const JOINED: usize = 2;
const MET_DISPATCH: usize = 3;

fn count(what: usize) {
    if crate::cardzones::times() {
        COUNTS[what].fetch_add(1, Relaxed);
    }
}

/// Keeps `g` in `kept`: joined to the one kept, or, if D3D12 takes no one
/// global barrier for both, the one kept is given to `put` and `g` kept.
/// Whether `g` was joined.
fn keep(kept: &mut Option<Global>, g: Global, mut put: impl FnMut(Global)) -> bool {
    match *kept {
        None => {
            *kept = Some(g);
            false
        }
        Some(k) => match joined(&k, &g) {
            Some(both) => {
                *kept = Some(both);
                true
            }
            None => {
                put(k);
                *kept = Some(g);
                false
            }
        },
    }
}

/// The title asks for the global barriers `globals` on `list`, a wait with
/// no texture entry: kept ([`on`]), each joined to the one kept.
pub(crate) fn hold(list: &HostList, globals: &[Global]) {
    let waits = list.waits();
    // Barrier calls held before it are recorded first, in order.
    if super::coalesce::holds() {
        super::coalesce::flush_all(list, &mut waits.pending());
    }
    let mut held = waits.held();
    for &g in globals {
        count(ASKED);
        if keep(&mut held, g, |k| put(list, k)) {
            count(JOINED);
        }
    }
    waits.kept.store(held.is_some(), Relaxed);
}

/// Records `g`, a held title wait.
fn put(list: &HostList, g: Global) {
    count(RECORDED);
    #[cfg(feature = "diagnostics")]
    {
        list.note_op(|| format!("held title wait recorded (LARP_WAIT_MERGE): global {}", g.text()));
        crate::passes::by(super::stats::SITE_TITLE);
    }
    record(&list.list7, &[g], &[]);
    #[cfg(feature = "diagnostics")]
    super::recorded(list, super::stats::SITE_TITLE);
}

/// Before a call on `list` that may record work, or anything else that is
/// not a title wait: the kept wait is recorded, behind the copies held of
/// depth textures into their twins ([`crate::twinhold`]). Those are the older
/// in the title's order: the barrier call they stand behind has a texture in
/// it, and records what was kept before it.
#[inline]
pub(crate) fn flush(list: &HostList) {
    crate::twinhold::flush(list);
    flush_waits(list);
}

/// [`flush`] for a compute dispatch, which itself says what becomes of the
/// copies held of depth textures into their twins (`crate::draw`,
/// `State::twins_held`). A wait recorded ahead of such a copy orders nothing
/// of it: its twin's own transitions do.
#[inline]
pub(crate) fn flush_waits(list: &HostList) {
    let waits = list.waits();
    if !waits.kept.load(Relaxed) {
        return;
    }
    // (Neither of the others holds anything where builds are held.)
    if crate::rt::hold::on() {
        waits.kept.store(false, Relaxed);
        crate::rt::hold::flush(list);
        return;
    }
    if let Some(kept) = waits.held().take() {
        put(list, kept);
    }
    if super::coalesce::holds() {
        super::coalesce::flush_all(list, &mut waits.pending());
    }
    waits.kept.store(false, Relaxed);
}

/// [`flush_waits`] before the title's `Dispatch` or `DispatchX`: a kept wait it
/// meets is counted. A cut that proved a dispatch's memory apart from the
/// work before the wait could leave only such waits for later (not made;
/// `ExecuteIndirect` and the ray dispatches are left out of the count, so
/// it is a little low). `LARP_CARD_TIMES`.
pub(crate) fn flush_before_dispatch(list: &HostList) {
    let waits = list.waits();
    if !waits.kept.load(Relaxed) {
        return;
    }
    count(MET_DISPATCH);
    if !super::coalesce::sync_after_compute() {
        flush_waits(list);
        return;
    }
    // `LARP_SYNC_AFTER_COMPUTE=1`: the held calls narrowed for the dispatch,
    // a graphics wait left held ([`super::coalesce::flush_dispatch`]).
    waits.put_held(list);
    let mut pending = waits.pending();
    super::coalesce::flush_dispatch(list, &mut pending);
    waits.kept.store(pending.any(), Relaxed);
}

/// One global barrier that orders all that `a` and `b` order, if D3D12
/// takes it: the syncs joined (ALL holds every other), an access side
/// that is any (COMMON) in either is any, and with any before, any after
/// (the one pair a global barrier takes with COMMON).
pub(crate) fn joined(a: &Global, b: &Global) -> Option<Global> {
    if a == b {
        return Some(*a);
    }
    if a.sync.contains(&SYNC_NONE) || b.sync.contains(&SYNC_NONE) {
        return None;
    }
    let side = |x: u32, y: u32| {
        if x == ACCESS_NO_ACCESS || y == ACCESS_NO_ACCESS {
            None
        } else if x == ACCESS_COMMON || y == ACCESS_COMMON {
            Some(ACCESS_COMMON)
        } else {
            Some(x | y)
        }
    };
    let sync = |x: u32, y: u32| if (x | y) & SYNC_ALL != 0 { SYNC_ALL } else { x | y };
    let mut both = Global {
        sync: [sync(a.sync[0], b.sync[0]), sync(a.sync[1], b.sync[1])],
        access: [side(a.access[0], b.access[0])?, side(a.access[1], b.access[1])?],
    };
    if both.access[0] == ACCESS_COMMON {
        both.access[1] = ACCESS_COMMON;
    }
    both.global_takes().then_some(both)
}

/// The line of [`crate::cardzones::report`], per frame.
pub(crate) fn report(frames: f64) {
    if !on() {
        return;
    }
    let n: [f64; 4] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed) as f64 / frames.max(1.0));
    tracing::info!(
        "the title's global waits (LARP_WAIT_MERGE, LARP_CARD_TIMES), per frame: {:.1} asked, {:.1} recorded, {:.1} joined into the one kept; {:.1} of the recorded met a Dispatch first (about the most a cut proving dispatches apart could defer)",
        n[ASKED],
        n[RECORDED],
        n[JOINED],
        n[MET_DISPATCH]
    );
}

#[cfg(test)]
mod tests {
    use super::super::{
        ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, FULL, SYNC_COPY,
        SYNC_EXECUTE_INDIRECT,
    };
    use super::*;

    const CS: u32 = 0x80;
    const DEPTH: u32 = 0x20;
    const DEPTH_WRITE: u32 = 0x20;
    const DEPTH_READ: u32 = 0x40;
    const UAV_TO_SRV: Global = Global { sync: [CS, CS], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
    const TO_INDIRECT: Global =
        Global { sync: [CS, SYNC_EXECUTE_INDIRECT], access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT] };
    const SRV_TO_SRV: Global = Global { sync: [CS, CS], access: [ACCESS_SHADER_RESOURCE, ACCESS_SHADER_RESOURCE] };
    const DEPTH_WRITE_TO_READ: Global = Global { sync: [DEPTH, DEPTH], access: [DEPTH_WRITE, DEPTH_READ] };

    /// Whether `a` orders at least what `b` orders (ALL and any, COMMON,
    /// hold all).
    fn holds(a: &Global, b: &Global) -> bool {
        let sync = |x: u32, y: u32| x & SYNC_ALL != 0 || (y & SYNC_ALL == 0 && y & !x == 0);
        let access = |x: u32, y: u32| x == ACCESS_COMMON || (y != ACCESS_COMMON && y & !x == 0);
        (0..2).all(|i| sync(a.sync[i], b.sync[i]) && access(a.access[i], b.access[i]))
    }

    #[test]
    fn one_barrier_holds_both() {
        assert_eq!(joined(&UAV_TO_SRV, &UAV_TO_SRV), Some(UAV_TO_SRV));
        let both = joined(&UAV_TO_SRV, &TO_INDIRECT).expect("taken");
        assert_eq!(both.sync, [CS, CS | SYNC_EXECUTE_INDIRECT]);
        assert_eq!(both.access, [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE | ACCESS_INDIRECT_ARGUMENT]);
        assert!(holds(&both, &UAV_TO_SRV) && holds(&both, &TO_INDIRECT));
        // Any before or after in either: any; ALL holds every sync.
        assert_eq!(joined(&UAV_TO_SRV, &FULL), Some(FULL));
        let copy = Global { sync: [SYNC_ALL, SYNC_COPY], access: [ACCESS_COMMON, ACCESS_COMMON] };
        let j = joined(&UAV_TO_SRV, &copy).expect("taken");
        assert_eq!(j.sync, [SYNC_ALL, CS | SYNC_COPY]);
        assert_eq!(j.access, [ACCESS_COMMON, ACCESS_COMMON]);
        assert!(holds(&j, &UAV_TO_SRV) && holds(&j, &copy));
        // A chain inside the pair (X to Y, then Y to Z) stays ordered.
        let x_to_y = Global { sync: [CS, SYNC_COPY], access: [ACCESS_UNORDERED_ACCESS, ACCESS_COMMON] };
        let y_to_z = Global { sync: [SYNC_COPY, CS], access: [ACCESS_COMMON, ACCESS_COMMON] };
        if let Some(chain) = joined(&x_to_y, &y_to_z) {
            assert!(chain.sync[0] & CS != 0 && chain.sync[1] & CS != 0);
            assert!(holds(&chain, &x_to_y) && holds(&chain, &y_to_z));
        }
    }

    #[test]
    fn a_pair_no_global_barrier_takes_is_not_joined() {
        // Each alone fits a layout; shader reads with depth writes and
        // reads fit none, so D3D12 refuses the joined pair.
        assert!(SRV_TO_SRV.global_takes(), "{SRV_TO_SRV:?}");
        assert!(DEPTH_WRITE_TO_READ.global_takes(), "{DEPTH_WRITE_TO_READ:?}");
        assert_eq!(joined(&SRV_TO_SRV, &DEPTH_WRITE_TO_READ), None);
    }

    #[test]
    fn kept_waits_are_joined_or_put_in_order() {
        let mut kept = None;
        let mut put = Vec::new();
        assert!(!keep(&mut kept, UAV_TO_SRV, |g| put.push(g)));
        assert!(keep(&mut kept, TO_INDIRECT, |g| put.push(g)));
        assert!(put.is_empty());
        let both = kept.expect("kept");
        assert!(holds(&both, &UAV_TO_SRV) && holds(&both, &TO_INDIRECT));
        // A wait no barrier joins with the kept one: the kept one first.
        let mut kept = Some(SRV_TO_SRV);
        assert!(!keep(&mut kept, DEPTH_WRITE_TO_READ, |g| put.push(g)));
        assert_eq!(put, vec![SRV_TO_SRV]);
        assert_eq!(kept, Some(DEPTH_WRITE_TO_READ));
    }

    #[test]
    fn off_unless_given() {
        assert!(!asked(None));
        assert!(!asked(Some(std::ffi::OsStr::new("0"))));
        assert!(asked(Some(std::ffi::OsStr::new("1"))));
    }
}
