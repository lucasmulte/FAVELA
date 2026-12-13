// SPDX-License-Identifier: GPL-3.0-or-later
// Port of larpcity/larp#6316 (Koscheiles), GPL-3.0: Enhanced Barrier
// coalescing, narrowing and refinement, fitted to FAVELA's held waits
// (`super::merge`), whose flush points it shares.
//
//! Three switches, each off unless given:
//!
//! - `LARP_BARRIER_COALESCE=1`: the title's barrier calls (global and texture
//!   entries) are held on the host list ([`Pending`]) and recorded as one
//!   `Barrier` call before the next call that may record work, as
//!   `LARP_WAIT_MERGE` holds global waits ([`super::merge`]: the same flush
//!   points, the same lock-free check). A global barrier another held one
//!   covers is left out ([`global_subsumes`]). A texture already held is
//!   recorded with what is held before an entry naming it again, so
//!   transitions of one texture stay in order. A call with depth twins is
//!   recorded at once, after what is held.
//! - `LARP_SYNC_AFTER_COMPUTE=1`: what is held is recorded before the
//!   title's `Dispatch` with a pure shading SyncAfter narrowed to compute
//!   ([`narrow_sync_after_for_dispatch`]); the graphics stages' wait moves to
//!   the next call that is not a dispatch (a global barrier compute to
//!   vertex and pixel shading). Holds the title's barriers as the first
//!   switch does.
//! - `LARP_DEEP_BARRIERS=1`: before a title barrier call is recorded or
//!   held, a texture entry from a read layout to the same layout with only
//!   read accesses is left out, and the SyncBefore of a pure render target
//!   or depth write is narrowed to its stage ([`refine_textures`]); with
//!   `LARP_SYNC_AFTER_COMPUTE=1` a GENERIC_READ texture's graphics shading
//!   is narrowed before a dispatch too.

use super::{
    ACCESS_COMMON, ACCESS_COPY_SOURCE, ACCESS_NO_ACCESS, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, Global,
    LAYOUT_COMMON, LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_DIRECT_GENERIC_READ, LAYOUT_GENERIC_READ, LAYOUT_RENDER_TARGET,
    LAYOUT_SHADER_RESOURCE, LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS, SYNC_ALL, SYNC_ALL_SHADING, SYNC_COMPUTE_SHADING,
    SYNC_COPY, SYNC_DEPTH_STENCIL, Texture, record,
};
use crate::host::HostList;
use std::sync::OnceLock;

// D3D12_BARRIER_SYNC bits not named in `super`.
const SYNC_DRAW: u32 = 0x2;
const SYNC_INDEX_INPUT: u32 = 0x4;
const SYNC_VERTEX_SHADING: u32 = 0x8;
const SYNC_PIXEL_SHADING: u32 = 0x10;
const SYNC_RENDER_TARGET: u32 = 0x40;
const SYNC_RAYTRACING: u32 = 0x100;
const SYNC_NON_PIXEL_SHADING: u32 = 0x2000;
const SYNC_SPLIT: u32 = 0x8000_0000;
const SYNC_SHADING: u32 =
    SYNC_VERTEX_SHADING | SYNC_PIXEL_SHADING | SYNC_COMPUTE_SHADING | SYNC_ALL_SHADING | SYNC_NON_PIXEL_SHADING;
const SYNC_HAS_COMPUTE: u32 = SYNC_ALL | SYNC_COMPUTE_SHADING | SYNC_ALL_SHADING | SYNC_NON_PIXEL_SHADING;
/// The graphics shading stages a dispatch's narrowed wait leaves out ([`flush_dispatch`]).
const SYNC_GFX_SHADING: u32 = SYNC_VERTEX_SHADING | SYNC_PIXEL_SHADING;
// D3D12_BARRIER_ACCESS bits not named in `super`.
const ACCESS_CONSTANT_BUFFER: u32 = 0x2;
const ACCESS_RENDER_TARGET: u32 = 0x8;
const ACCESS_DEPTH_STENCIL_WRITE: u32 = 0x20;
const ACCESS_DEPTH_STENCIL_READ: u32 = 0x40;
const ACCESS_RESOLVE_SOURCE: u32 = 0x2000;
const ACCESS_COMPUTE: u32 = ACCESS_CONSTANT_BUFFER | ACCESS_UNORDERED_ACCESS | ACCESS_SHADER_RESOURCE;

fn switch(cell: &OnceLock<bool>, var: &str, what: &str) -> bool {
    *cell.get_or_init(|| {
        let on = larp_core::switch::on(var);
        if on {
            tracing::info!(target: "larp_gpu::host", "barriers: {what} ({var})");
        }
        on
    })
}

/// `LARP_BARRIER_COALESCE=1`.
pub(crate) fn coalesce() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    switch(&ON, "LARP_BARRIER_COALESCE", "the title's barrier calls held to the next work and recorded as one")
}

/// `LARP_SYNC_AFTER_COMPUTE=1`.
pub(crate) fn sync_after_compute() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    switch(&ON, "LARP_SYNC_AFTER_COMPUTE", "shading waits narrowed to compute before a dispatch")
}

/// `LARP_DEEP_BARRIERS=1`.
pub(crate) fn deep() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    switch(&ON, "LARP_DEEP_BARRIERS", "read-to-read texture entries left out, write waits narrowed to their stage")
}

/// Whether the title's barrier calls are held ([`Pending`]).
pub(crate) fn holds() -> bool {
    coalesce() || sync_after_compute()
}

/// What a host list holds of the title's barrier calls ([`holds`]), behind
/// `super::merge::Waits`'s lock-free flag.
#[derive(Default)]
pub(crate) struct Pending {
    globals: Vec<Global>,
    textures: Vec<Texture>,
    /// The graphics stages' wait left after a dispatch ([`flush_dispatch`]):
    /// the accesses after, or any (COMMON).
    deferred_gfx_access: u32,
    deferred_gfx_common: bool,
}

// SAFETY: a `Texture` borrows a host texture the list holds until it is
// reset (`HostList::stated`); the list records from one thread at a time.
unsafe impl Send for Pending {}

impl Pending {
    /// As a list opened: nothing held.
    pub(crate) fn clear(&mut self) {
        self.globals.clear();
        self.textures.clear();
        self.deferred_gfx_access = 0;
        self.deferred_gfx_common = false;
    }

    /// Whether anything is held.
    pub(crate) fn any(&self) -> bool {
        !self.globals.is_empty() || !self.textures.is_empty() || self.has_deferred_gfx_sync()
    }

    fn has_deferred_gfx_sync(&self) -> bool {
        self.deferred_gfx_common || self.deferred_gfx_access != 0
    }

    fn conflicts_texture(&self, incoming: &[Texture]) -> bool {
        !self.textures.is_empty() && incoming.iter().any(|t| self.textures.iter().any(|p| p.resource == t.resource))
    }

    /// Whether recording the incoming call (`globals`, `textures`) in one
    /// `Barrier` call with what is held could lose an ordering the title's
    /// separate calls had. D3D12 orders sequential barriers: a later barrier
    /// whose SyncBefore meets an earlier one's SyncAfter waits for it, and so
    /// for all that the earlier one waited for; entries of one call are not
    /// ordered among themselves. So an incoming entry that meets a held
    /// entry's SyncAfter (the graphics wait left after a dispatch included)
    /// without its own SyncBefore covering the held entry's SyncBefore would
    /// lose that wait: `(held calls, graphics wait)`, which of them must be
    /// recorded first. A global another held one covers whole is left out
    /// anyway ([`Pending::push`]) and is not asked about. (Not in
    /// larpcity/larp#6316: added in FAVELA's review of the port, so that
    /// coalescing never drops a dependency.)
    fn chains_into(&self, globals: &[Global], textures: &[Texture]) -> (bool, bool) {
        let befores = globals
            .iter()
            .filter(|&&g| !self.globals.iter().any(|&prev| global_subsumes(prev, g)))
            .map(|g| g.sync[0])
            .chain(textures.iter().map(|t| t.sync[0]));
        let held = self.globals.iter().map(|g| g.sync).chain(self.textures.iter().map(|t| t.sync));
        let mut chains = (false, false);
        for before in befores {
            if !chains.0 {
                chains.0 = held.clone().any(|h| loses_chain(h, before));
            }
            if !chains.1 && self.has_deferred_gfx_sync() {
                chains.1 = loses_chain([SYNC_COMPUTE_SHADING, SYNC_GFX_SHADING], before);
            }
            if chains.0 && (chains.1 || !self.has_deferred_gfx_sync()) {
                break;
            }
        }
        chains
    }

    fn push(&mut self, globals: &[Global], textures: &[Texture]) {
        for &g in globals {
            if self.globals.iter().any(|&prev| global_subsumes(prev, g)) {
                continue;
            }
            self.globals.retain(|&prev| !global_subsumes(g, prev));
            self.globals.push(g);
        }
        self.textures.extend_from_slice(textures);
    }

    /// Records what is held of the title's calls (not the graphics wait).
    fn record_held(&mut self, list: &HostList) {
        if self.globals.is_empty() && self.textures.is_empty() {
            return;
        }
        subsume_globals(&mut self.globals);
        if !self.globals.is_empty() {
            list.noted_barrier();
        }
        #[cfg(feature = "diagnostics")]
        {
            list.note_op(|| {
                format!(
                    "held title barriers recorded (LARP_BARRIER_COALESCE): {} global and {} texture barriers",
                    self.globals.len(),
                    self.textures.len()
                )
            });
            crate::passes::by(super::stats::SITE_TITLE);
        }
        record(&list.list7, &self.globals, &self.textures);
        #[cfg(feature = "diagnostics")]
        super::recorded(list, super::stats::SITE_TITLE);
        self.globals.clear();
        self.textures.clear();
    }
}

/// The title's barrier call (`globals`, `textures`, already as the host
/// takes them) held on `list` ([`holds`]): after a held wait of
/// `LARP_WAIT_MERGE`, in its own call; what is held recorded first where an
/// entry names a texture held already.
pub(crate) fn push(list: &HostList, globals: &[Global], textures: &[Texture]) {
    let waits = list.waits();
    waits.put_held(list);
    let mut p = waits.pending();
    // What is held goes first where the incoming call would chain on it
    // ([`Pending::chains_into`]); the graphics wait of a dispatch's narrowing
    // with it only where the call chains on that wait.
    let (chains_held, chains_gfx) = p.chains_into(globals, textures);
    if chains_gfx {
        flush_all(list, &mut p);
    } else if chains_held || p.conflicts_texture(textures) {
        p.record_held(list);
    }
    p.push(globals, textures);
    waits.keep();
}

/// Before a call that may record work: what is held recorded, the
/// graphics stages' wait of a dispatch's narrowing with it.
pub(crate) fn flush_all(list: &HostList, p: &mut Pending) {
    if p.has_deferred_gfx_sync() {
        let access = if p.deferred_gfx_common {
            [ACCESS_COMMON, ACCESS_COMMON]
        } else {
            [ACCESS_UNORDERED_ACCESS, p.deferred_gfx_access]
        };
        // Only the graphics shading stages were left out when the wait was
        // narrowed to compute before the dispatch (the layer records no
        // DispatchRays).
        let g = Global { sync: [SYNC_COMPUTE_SHADING, SYNC_GFX_SHADING], access };
        let covered = p.globals.iter().any(|e| {
            e.sync[0] & SYNC_HAS_COMPUTE != 0
                && sync_covers(e.sync[1], SYNC_GFX_SHADING)
                && (e.access[1] == ACCESS_COMMON
                    || (!p.deferred_gfx_common && e.access[1] & p.deferred_gfx_access == p.deferred_gfx_access))
        });
        if !covered {
            p.globals.push(g);
        }
        p.deferred_gfx_access = 0;
        p.deferred_gfx_common = false;
    }
    p.record_held(list);
}

/// Before the title's `Dispatch` with `LARP_SYNC_AFTER_COMPUTE=1`: what is
/// held recorded, a pure shading SyncAfter narrowed to compute; on a list
/// that is not a compute list the graphics stages' wait is held to the next
/// call that is not a dispatch.
pub(crate) fn flush_dispatch(list: &HostList, p: &mut Pending) {
    if p.globals.is_empty() && p.textures.is_empty() {
        return;
    }
    let Pending { globals, textures, .. } = &mut *p;
    let (n, deferred, deferred_common) = narrow_sync_after_for_dispatch(globals, textures, deep());
    if n > 0 && !list.is_compute() && (deferred_common || deferred != 0) {
        p.deferred_gfx_access |= deferred;
        p.deferred_gfx_common |= deferred_common;
    }
    p.record_held(list);
}

/// Texture layouts a compute dispatch can use without graphics-only writes.
fn compute_ready_layout(layout: u32) -> bool {
    matches!(
        layout,
        LAYOUT_COMMON | LAYOUT_GENERIC_READ | LAYOUT_UNORDERED_ACCESS | LAYOUT_SHADER_RESOURCE | LAYOUT_DIRECT_GENERIC_READ
    )
}

/// Narrows a pure shading SyncAfter of global and compute-ready texture
/// barriers to `SYNC_COMPUTE_SHADING` before a dispatch (with `deep`, a
/// GENERIC_READ texture's graphics shading too): (barriers narrowed, the
/// accesses after left for the graphics stages, whether any access after
/// was COMMON).
fn narrow_sync_after_for_dispatch(globals: &mut [Global], textures: &mut [Texture], deep: bool) -> (u32, u32, bool) {
    let mut n = 0u32;
    let mut deferred = 0u32;
    let mut deferred_common = false;
    for g in globals.iter_mut() {
        let after = g.sync[1];
        let wider = after & !SYNC_COMPUTE_SHADING != 0 && after & SYNC_HAS_COMPUTE != 0;
        let shading_only = after & !SYNC_SHADING == 0;
        let access_ok = g.access[1] == ACCESS_COMMON || g.access[1] & !ACCESS_COMPUTE == 0;
        if wider && shading_only && access_ok {
            g.sync[1] = SYNC_COMPUTE_SHADING;
            if g.access[1] == ACCESS_COMMON {
                deferred_common = true;
            } else {
                deferred |= g.access[1];
            }
            n += 1;
        }
    }
    for t in textures.iter_mut() {
        let after = t.sync[1];
        let wider = after & !SYNC_COMPUTE_SHADING != 0 && after & SYNC_HAS_COMPUTE != 0;
        let shading_only = after & !SYNC_SHADING == 0;
        let access_ok = t.access[1] == ACCESS_COMMON || t.access[1] & !ACCESS_COMPUTE == 0;
        if wider && shading_only && access_ok && compute_ready_layout(t.layout[1]) {
            t.sync[1] = SYNC_COMPUTE_SHADING;
            if t.access[1] == ACCESS_COMMON {
                deferred_common = true;
            } else {
                deferred |= t.access[1];
            }
            n += 1;
        } else if deep
            && matches!(t.layout[1], LAYOUT_GENERIC_READ | LAYOUT_DIRECT_GENERIC_READ)
            && (after & SYNC_HAS_COMPUTE != 0)
            && (after & !(SYNC_SHADING | SYNC_COPY) == 0)
            && (after & SYNC_SHADING & !SYNC_COMPUTE_SHADING != 0)
            && (t.access[1] == ACCESS_COMMON || t.access[1] & !(ACCESS_COMPUTE | ACCESS_COPY_SOURCE) == 0)
        {
            t.sync[1] = SYNC_COMPUTE_SHADING | (after & SYNC_COPY);
            if t.access[1] == ACCESS_COMMON {
                deferred_common = true;
            } else {
                deferred |= t.access[1] & !ACCESS_COPY_SOURCE;
            }
            n += 1;
        }
    }
    (n, deferred, deferred_common)
}

/// `LARP_DEEP_BARRIERS=1`: texture entries from a layout to the same one
/// with read accesses alone (no discard) are left out; a pure render target
/// or depth write's SyncBefore is narrowed to its stage. How many changed.
pub(crate) fn refine_textures(textures: &mut Vec<Texture>) -> u32 {
    const READ_ONLY_TEX: u32 = ACCESS_SHADER_RESOURCE | ACCESS_DEPTH_STENCIL_READ | ACCESS_COPY_SOURCE | ACCESS_RESOLVE_SOURCE;
    let mut changed = 0u32;
    textures.retain_mut(|t| {
        if t.layout[0] == t.layout[1]
            && t.layout[0] != LAYOUT_UNDEFINED
            && t.flags == 0
            && t.access[0] != ACCESS_COMMON
            && t.access[1] != ACCESS_COMMON
            && t.access[0] != ACCESS_NO_ACCESS
            && t.access[1] != ACCESS_NO_ACCESS
            && (t.access[0] & !READ_ONLY_TEX == 0)
            && (t.access[1] & !READ_ONLY_TEX == 0)
        {
            changed += 1;
            return false;
        }
        if t.layout[0] == LAYOUT_RENDER_TARGET
            && t.access[0] == ACCESS_RENDER_TARGET
            && t.sync[0] != SYNC_RENDER_TARGET
            && (t.sync[0] & (SYNC_ALL | SYNC_ALL_SHADING | SYNC_RENDER_TARGET) != 0)
        {
            t.sync[0] = SYNC_RENDER_TARGET;
            changed += 1;
        } else if t.layout[0] == LAYOUT_DEPTH_STENCIL_WRITE
            && t.access[0] == ACCESS_DEPTH_STENCIL_WRITE
            && t.sync[0] != SYNC_DEPTH_STENCIL
            && (t.sync[0] & (SYNC_ALL | SYNC_ALL_SHADING | SYNC_DEPTH_STENCIL) != 0)
        {
            t.sync[0] = SYNC_DEPTH_STENCIL;
            changed += 1;
        }
        true
    });
    changed
}

/// A compound sync mask with the stage bits it stands for.
fn sync_expand(sync: u32) -> u32 {
    let mut s = sync;
    if s & SYNC_ALL != 0 {
        return u32::MAX & !SYNC_SPLIT;
    }
    if s & SYNC_DRAW != 0 {
        s |= SYNC_INDEX_INPUT | SYNC_VERTEX_SHADING | SYNC_PIXEL_SHADING | SYNC_DEPTH_STENCIL | SYNC_RENDER_TARGET;
    }
    if s & SYNC_ALL_SHADING != 0 {
        s |= SYNC_VERTEX_SHADING | SYNC_PIXEL_SHADING | SYNC_COMPUTE_SHADING | SYNC_RAYTRACING | SYNC_NON_PIXEL_SHADING;
    }
    if s & SYNC_NON_PIXEL_SHADING != 0 {
        s |= SYNC_VERTEX_SHADING | SYNC_COMPUTE_SHADING | SYNC_RAYTRACING;
    }
    s
}

fn sync_covers(big: u32, small: u32) -> bool {
    if (big | small) & SYNC_SPLIT != 0 {
        return big == small;
    }
    if big & SYNC_ALL != 0 {
        return true;
    }
    let (big_e, small_e) = (sync_expand(big), sync_expand(small));
    big_e & small_e == small_e
}

/// Whether the stages of `a` and `b` meet (a split barrier's always do).
fn sync_meets(a: u32, b: u32) -> bool {
    if a == 0 || b == 0 {
        return false;
    }
    if (a | b) & SYNC_SPLIT != 0 {
        return true;
    }
    sync_expand(a) & sync_expand(b) != 0
}

/// Whether a barrier of SyncBefore `before` recorded in one call with the
/// earlier barrier of syncs `held` (before, after) loses a wait it had on it
/// in a call of its own ([`Pending::chains_into`]).
fn loses_chain(held: [u32; 2], before: u32) -> bool {
    sync_meets(held[1], before) && !sync_covers(before, held[0])
}

fn access_covers(big: u32, small: u32) -> bool {
    if big == ACCESS_NO_ACCESS || small == ACCESS_NO_ACCESS {
        return big == small;
    }
    big == ACCESS_COMMON || (small != ACCESS_COMMON && big & small == small)
}

/// Whether global barrier `big` orders all that `small` does.
fn global_subsumes(big: Global, small: Global) -> bool {
    sync_covers(big.sync[0], small.sync[0])
        && sync_covers(big.sync[1], small.sync[1])
        && access_covers(big.access[0], small.access[0])
        && access_covers(big.access[1], small.access[1])
}

fn subsume_globals(globals: &mut Vec<Global>) {
    if globals.len() <= 1 {
        return;
    }
    let mut kept: Vec<Global> = Vec::with_capacity(globals.len());
    for g in globals.drain(..) {
        if kept.iter().any(|&prev| global_subsumes(prev, g)) {
            continue;
        }
        kept.retain(|&prev| !global_subsumes(g, prev));
        kept.push(g);
    }
    *globals = kept;
}

#[cfg(test)]
mod tests {
    use super::super::{SYNC_EXECUTE_INDIRECT, WHOLE, ACCESS_INDIRECT_ARGUMENT};
    use super::*;

    fn tex(sync: [u32; 2], access: [u32; 2], layout: [u32; 2], resource: usize) -> Texture {
        Texture { sync, access, layout, resource: resource as *mut _, sub: WHOLE, flags: 0 }
    }

    #[test]
    fn narrow_sync_after_for_dispatch_defers_graphics_and_common() {
        let mut globals = [
            Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] },
            Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL], access: [ACCESS_UNORDERED_ACCESS, ACCESS_COMMON] },
            Global {
                sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT],
                access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT],
            },
        ];
        let mut textures = [
            tex(
                [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING],
                [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE],
                [LAYOUT_UNORDERED_ACCESS, LAYOUT_SHADER_RESOURCE],
                0,
            ),
            tex(
                [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING],
                [ACCESS_UNORDERED_ACCESS, ACCESS_RENDER_TARGET],
                [LAYOUT_UNORDERED_ACCESS, LAYOUT_RENDER_TARGET],
                0,
            ),
        ];
        let (n, deferred, deferred_common) = narrow_sync_after_for_dispatch(&mut globals, &mut textures, false);
        assert_eq!(n, 2);
        assert_eq!(globals[0].sync[1], SYNC_COMPUTE_SHADING);
        assert_eq!(globals[1].sync[1], SYNC_ALL);
        assert_eq!(globals[2].sync[1], SYNC_EXECUTE_INDIRECT);
        assert_eq!(textures[0].sync[1], SYNC_COMPUTE_SHADING);
        assert_eq!(textures[1].sync[1], SYNC_ALL_SHADING);
        assert_eq!(deferred, ACCESS_SHADER_RESOURCE);
        assert!(!deferred_common);

        let mut common = [Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_COMMON, ACCESS_COMMON] }];
        let (n2, def2, common2) = narrow_sync_after_for_dispatch(&mut common, &mut [], false);
        assert_eq!((n2, def2, common2), (1, 0, true));
    }

    #[test]
    fn pending_barriers_subsume_refine() {
        let mut p = Pending::default();
        let narrow = Global {
            sync: [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE],
        };
        let wide = Global { sync: [SYNC_ALL_SHADING, SYNC_ALL_SHADING], access: [ACCESS_COMMON, ACCESS_COMMON] };
        let tex_a = tex(
            [SYNC_ALL_SHADING, SYNC_ALL_SHADING],
            [ACCESS_RENDER_TARGET, ACCESS_SHADER_RESOURCE],
            [LAYOUT_RENDER_TARGET, LAYOUT_SHADER_RESOURCE],
            0x1000,
        );
        let tex_b = tex(
            [SYNC_ALL, SYNC_ALL],
            [ACCESS_SHADER_RESOURCE, ACCESS_SHADER_RESOURCE],
            [LAYOUT_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE],
            0x2000,
        );
        p.push(&[narrow], &[tex_a]);
        assert!(!p.conflicts_texture(&[tex_b]));
        assert!(p.conflicts_texture(&[tex_a]));
        p.push(&[wide], &[tex_b]);
        assert_eq!(p.globals, vec![wide]);
        assert_eq!(p.textures.len(), 2);
        assert!(p.any());
        p.clear();
        assert!(!p.any());

        let mut txs = vec![tex_a, tex_b];
        assert_eq!(refine_textures(&mut txs), 2);
        assert_eq!(txs.len(), 1);
        assert_eq!(txs[0].sync[0], SYNC_RENDER_TARGET);
    }

    #[test]
    fn a_call_that_chains_on_what_is_held_is_not_merged_with_it() {
        let mut p = Pending::default();
        // Compute writes to pixel reads, held.
        let cs_to_ps = Global {
            sync: [SYNC_COMPUTE_SHADING, SYNC_PIXEL_SHADING],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE],
        };
        p.push(&[cs_to_ps], &[]);
        // Pixel to compute: in its own call it waits for the held barrier and so
        // for the compute work before it; in one call it would not.
        let ps_to_cs = Global {
            sync: [SYNC_PIXEL_SHADING, SYNC_COMPUTE_SHADING],
            access: [ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS],
        };
        assert_eq!(p.chains_into(&[ps_to_cs], &[]), (true, false));
        // A call whose SyncBefore covers the held one's loses nothing.
        let all = Global { sync: [SYNC_ALL, SYNC_ALL], access: [ACCESS_COMMON, ACCESS_COMMON] };
        assert_eq!(p.chains_into(&[all], &[]), (false, false));
        // Nor one that does not meet the held SyncAfter.
        let copy = Global { sync: [SYNC_COPY, SYNC_COPY], access: [super::super::ACCESS_COPY_DEST, ACCESS_COPY_SOURCE] };
        assert_eq!(p.chains_into(&[copy], &[]), (false, false));
        // A texture entry from no earlier access (SyncBefore NONE) chains on nothing.
        let first_use = tex([0, SYNC_PIXEL_SHADING], [ACCESS_NO_ACCESS, ACCESS_SHADER_RESOURCE], [LAYOUT_UNDEFINED, LAYOUT_SHADER_RESOURCE], 0x10);
        assert_eq!(p.chains_into(&[], &[first_use]), (false, false));
        // A global the held ones cover whole is dropped, not asked about.
        let mut q = Pending::default();
        q.push(&[super::super::FULL], &[]);
        assert_eq!(q.chains_into(&[cs_to_ps], &[]), (false, false));
        // The graphics wait left after a dispatch: a vertex-stage entry chains on it.
        let mut d = Pending::default();
        d.deferred_gfx_access = ACCESS_SHADER_RESOURCE;
        let vs = tex(
            [SYNC_VERTEX_SHADING, SYNC_RENDER_TARGET],
            [ACCESS_SHADER_RESOURCE, ACCESS_RENDER_TARGET],
            [LAYOUT_SHADER_RESOURCE, LAYOUT_RENDER_TARGET],
            0x20,
        );
        assert_eq!(d.chains_into(&[], &[vs]), (false, true));
    }

    #[test]
    fn subsumption_keeps_what_no_other_covers() {
        let copy = Global { sync: [SYNC_COPY, SYNC_COPY], access: [super::super::ACCESS_COPY_DEST, ACCESS_COPY_SOURCE] };
        let shading = Global {
            sync: [SYNC_COMPUTE_SHADING, SYNC_PIXEL_SHADING],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE],
        };
        let mut g = vec![copy, shading, copy];
        subsume_globals(&mut g);
        assert_eq!(g, vec![copy, shading]);
        assert!(global_subsumes(super::super::FULL, copy));
        assert!(!global_subsumes(copy, super::super::FULL));
    }
}
