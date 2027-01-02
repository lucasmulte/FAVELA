//! Views of the textures a recorder draws into.
//!
//! The engine's target and depth views are descriptors of its own heaps; a recorder has two small heaps of ours and makes a view the first
//! time it binds one. A command list takes a target's descriptor in when it is bound, so a slot is free for another as soon as the
//! heap is full: nothing reads it later.
//!
//! Inline `TargetBounds` and move-on-1 target bound pushing are adapted from
//! `water-baseline` commit `11b47cd` (GPL-3.0-or-later).
use std::collections::hash_map::Entry;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::fast::Map;
use super::layouts::{Bound, BoundKey, Layout, Range};
use super::resources::{Name, What};
use super::textures::{Shape, Tex, Textures, as_desc};
use crate::d3d::err;
use crate::title::get;

const COLOURS: u32 = 512;
const DEPTHS: u32 = 128;

/// `TEQUILA_FAST_TARGET_BIND=0`: restore legacy target lookup, heap-start COM query,
/// per-plane `Arc<Tex>` cloning on bind, and owned `Bound` storage in `Tracker::bound`.
#[inline]
pub(super) fn fast_target_bind() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::fps::enabled("TEQUILA_FAST_TARGET_BIND", larp_core::fps::Tier::Tier0, true))
}

/// `TEQUILA_TARGETS_LIST_CACHE=0`: disable per-list target resolution caching via
/// `Textures::released_gen`, [`Targets::get_key`], and `Tracker::bind_keys`.
#[inline]
pub(super) fn targets_list_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::fps::enabled("TEQUILA_TARGETS_LIST_CACHE", larp_core::fps::Tier::Tier0, true))
}

/// What an engine's target view shows: the texture's object, its description and the view's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shows {
    pub(crate) object: usize,
    pub(crate) shape: [u32; 14],
    pub(crate) words: Option<[u32; 6]>,
}

/// What the engine's device writes for such a view into the 128 bytes there are for it ([`super::device`]).
#[repr(C)]
struct Record {
    tag: u32,
    described: u32,
    object: Name,
    words: [u32; 6],
}

/// Of targets, and of depth.
const TAGS: [u32; 2] = [u32::from_le_bytes(*b"tgPC"), u32::from_le_bytes(*b"dpPC")];

/// Writes the view of an object for the engine (`depth`: as depth; `words`: the view's description, if it has one).
///
/// # Safety
/// `record`: 128 bytes of the engine's for the view.
pub(super) unsafe fn write(record: u64, depth: bool, object: usize, words: Option<&[u32; 6]>) {
    let r = Record { tag: TAGS[usize::from(depth)], described: words.is_some().into(), object: Name::of(object), words: words.copied().unwrap_or_default() };
    // SAFETY: the caller's.
    unsafe { (record as *mut Record).write_unaligned(r) };
}

/// What such a view shows. `None`: it is none, or of nothing.
///
/// # Safety
/// `record`: 128 bytes of the engine's for one, or 0.
unsafe fn read(record: u64, depth: bool) -> Option<Shows> {
    if record == 0 {
        return None;
    }
    // SAFETY: the caller's.
    let r = unsafe { (record as *const Record).read_unaligned() };
    if r.tag != TAGS[usize::from(depth)] {
        return None;
    }
    match r.object.what()? {
        What::Texture { desc, .. } => Some(Shows { object: r.object.object, shape: desc, words: (r.described != 0).then_some(r.words) }),
        What::Buffer { .. } => None,
    }
}

/// Inline storage for up to two `(Range, Layout)` target planes without heap allocation
/// (adapted from `water-baseline` commit `11b47cd`, GPL-3.0-or-later).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TargetBounds {
    entries: [(Range, Layout); 2],
    len: u8,
}

impl TargetBounds {
    const EMPTY_ENTRY: (Range, Layout) = (Range { mips: [0, 0], slices: [0, 0], planes: [0, 0] }, Layout::Home);

    #[inline]
    pub(crate) fn empty() -> Self {
        Self { entries: [Self::EMPTY_ENTRY; 2], len: 0 }
    }

    #[inline]
    pub(crate) fn one(entry: (Range, Layout)) -> Self {
        Self { entries: [entry, Self::EMPTY_ENTRY], len: 1 }
    }

    #[inline]
    pub(crate) fn two(first: (Range, Layout), second: (Range, Layout)) -> Self {
        Self { entries: [first, second], len: 2 }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[(Range, Layout)] {
        &self.entries[..usize::from(self.len)]
    }

    #[inline]
    fn push_into<T, Out>(
        &self,
        item: T,
        out: &mut Vec<Out>,
        fast: bool,
        clone_item: impl Fn(&T) -> T,
        make: impl Fn(T, Range, Layout) -> Out,
    ) {
        if fast {
            match self.len {
                0 => {}
                1 => {
                    let (range, layout) = self.entries[0];
                    out.push(make(item, range, layout));
                }
                2 => {
                    let (r0, l0) = self.entries[0];
                    let (r1, l1) = self.entries[1];
                    out.push(make(clone_item(&item), r0, l0));
                    out.push(make(item, r1, l1));
                }
                _ => unreachable!("a target has at most two planes"),
            }
        } else {
            out.extend(self.as_slice().iter().map(|&(range, layout)| make(clone_item(&item), range, layout)));
        }
    }
}

impl Deref for TargetBounds {
    type Target = [(Range, Layout)];

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

/// A target view of ours. (It does not keep its texture alive: every recorder has hundreds of these, for longer than the engine has the textures.)
pub(crate) struct Target {
    shows: Shows,
    /// The number of its texture.
    of: u32,
    /// Per-list validation epoch set by [`Targets::get_key`] (0: not validated for any list).
    list_epoch: u64,
    pub(crate) at: D3D12_CPU_DESCRIPTOR_HANDLE,
    /// Title description of the texture (for [`super::laid::drawn_into`] without holding `Arc<Tex>`).
    pub(crate) title: Shape,
    /// The part and layout for each plane it is bound with.
    pub(crate) bound: TargetBounds,
}

impl Target {
    /// The format it is seen in, as the engine has it.
    pub(crate) fn format(&self) -> u32 {
        self.shows.words.map(|w| w[0]).filter(|f| *f != 0).unwrap_or(self.shows.shape[8])
    }

    /// What it is bound as, with its texture.
    pub(crate) fn with<'a>(&'a self, tex: &'a Arc<Tex>) -> impl Iterator<Item = Bound> + 'a {
        self.bound.iter().map(|&(range, layout)| Bound { tex: tex.clone(), range, layout })
    }

    /// Appends each bound plane of `tex` to `out`, moving `tex` directly on the single-plane path
    /// (adapted from `water-baseline` commit `11b47cd`, GPL-3.0-or-later).
    #[inline]
    pub(crate) fn push_bounds(&self, tex: Arc<Tex>, out: &mut Vec<Bound>) {
        self.push_bounds_with(tex, out, true);
    }

    #[inline]
    fn push_bounds_with(&self, tex: Arc<Tex>, out: &mut Vec<Bound>, fast: bool) {
        self.bound.push_into(tex, out, fast, Arc::clone, |tex, range, layout| Bound { tex, range, layout });
    }

    /// Appends each bound plane as a `Copy` [`BoundKey`] without cloning `Arc<Tex>`.
    #[inline]
    pub(crate) fn push_bound_keys(&self, out: &mut Vec<BoundKey>) {
        for &(range, layout) in self.bound.as_slice() {
            out.push(BoundKey { id: self.of, range, layout });
        }
    }
}

struct Small {
    heap: ID3D12DescriptorHeap,
    start: usize,
    step: usize,
    count: u32,
    next: u32,
}

impl Small {
    fn new(device: &ID3D12Device, kind: D3D12_DESCRIPTOR_HEAP_TYPE, count: u32) -> Result<Small, String> {
        // SAFETY: plain creations and queries.
        unsafe {
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: count, ..Default::default() })
                .map_err(err("a heap for targets"))?;
            let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
            Ok(Small { heap, start, step: device.GetDescriptorHandleIncrementSize(kind) as usize, count, next: 0 })
        }
    }

    #[inline]
    fn at(&self, n: u32, fast: bool) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        let start = if fast {
            self.start
        } else {
            // SAFETY: a plain query.
            unsafe { self.heap.GetCPUDescriptorHandleForHeapStart() }.ptr
        };
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + n as usize * self.step }
    }
}

pub(crate) struct Targets {
    device: ID3D12Device,
    colour: Small,
    depth: Small,
    /// By the handle of the engine's view.
    known: [Map<u64, Target>; 2],
    fast: bool,
}

impl Targets {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Targets, String> {
        Ok(Targets {
            device: device.clone(),
            colour: Small::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, COLOURS)?,
            depth: Small::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_DSV, DEPTHS)?,
            known: Default::default(),
            fast: fast_target_bind(),
        })
    }

    /// Makes sure that the targets of one draw find slots without going round: what was bound before may be written over.
    pub(crate) fn room(&mut self) {
        for (heap, known) in [&mut self.colour, &mut self.depth].into_iter().zip(&mut self.known) {
            if heap.next + 8 > heap.count {
                heap.next = 0;
                known.clear();
            }
        }
    }

    fn make_target(device: &ID3D12Device, heap: &mut Small, tex: &Tex, shows: Shows, depth: bool, fast: bool) -> Result<Target, String> {
        debug_assert!(heap.next < heap.count, "room() was not asked for");
        let at = heap.at(heap.next, fast);
        let (words, part) = tex
            .target_view(shows.words.as_ref(), depth)
            .ok_or_else(|| format!("a target view the texture does not have: {:?} of {:?}", shows.words, tex.title))?;
        // SAFETY: a view of a live texture in a slot of ours.
        unsafe {
            if depth {
                device.CreateDepthStencilView(&tex.resource, Some(&as_desc::<D3D12_DEPTH_STENCIL_VIEW_DESC, 6>(&words)), at);
            } else {
                device.CreateRenderTargetView(&tex.resource, Some(&as_desc::<D3D12_RENDER_TARGET_VIEW_DESC, 6>(&words)), at);
            }
        }
        heap.next += 1;
        let bound = if depth {
            // The view says for each plane whether it is only tested against.
            let plane = |p: u32| (Range::of_part(&part, p), if words[2] >> p & 1 != 0 { Layout::DepthRead } else { Layout::Depth });
            match tex.planes.min(2) {
                0 => TargetBounds::empty(),
                1 => TargetBounds::one(plane(0)),
                _ => TargetBounds::two(plane(0), plane(1)),
            }
        } else {
            TargetBounds::one((Range::of_part(&part, part.plane), Layout::Target))
        };
        Ok(Target { shows, of: tex.id, list_epoch: 0, at, title: tex.title, bound })
    }

    /// Resets per-list validation epochs across all cached target views (only on 64-bit epoch wrap).
    #[cold]
    pub(crate) fn clear_list_epochs(&mut self) {
        for known in &mut self.known {
            for target in known.values_mut() {
                target.list_epoch = 0;
            }
        }
    }

    /// Resolves the engine's target view object `view` for the active list epoch `list_epoch`.
    ///
    /// On a per-list hit (`entry.list_epoch == list_epoch && entry.shows == shows`), skips
    /// `Textures::of` (avoiding global `Textures::live` `RwLock::read` and `Arc<Tex>` clone/drop)
    /// and returns `(None, &Target)`.
    ///
    /// On a miss, resolves `Arc<Tex>` via `Textures::of`, refreshes `known` if needed, stamps
    /// `list_epoch`, and returns `(Some(tex), &Target)` so the caller can register `tex` in
    /// `Tracker::states`.
    ///
    /// Callers MUST sample `textures.released_gen()` (`Acquire`) before resolving and advance
    /// `list_epoch` whenever `released_gen()` mismatches, on list reset, or on segment reset.
    ///
    /// # Safety
    /// `view` is a target (`depth`: depth) view of the engine's, alive.
    pub(crate) unsafe fn get_key(
        &mut self,
        textures: &Textures,
        view: usize,
        depth: bool,
        list_epoch: u64,
    ) -> Result<(Option<Arc<Tex>>, &Target), String> {
        debug_assert!(list_epoch != 0);
        // SAFETY: the caller's.
        let handle = unsafe { get::<u64>(view + 0x20) };
        // SAFETY: as above.
        let shows = unsafe { read(handle, depth) }.ok_or("a target view of nothing")?;
        let known = &mut self.known[usize::from(depth)];
        match known.entry(handle) {
            Entry::Occupied(entry) => {
                let entry = entry.into_mut();
                if entry.list_epoch == list_epoch && entry.shows == shows {
                    return Ok((None, &*entry));
                }
                let tex = textures.of(shows.object, &shows.shape).ok_or("a target without a texture")?;
                if entry.shows != shows || entry.of != tex.id {
                    let heap = if depth { &mut self.depth } else { &mut self.colour };
                    *entry = Self::make_target(&self.device, heap, &tex, shows, depth, self.fast)?;
                }
                entry.list_epoch = list_epoch;
                Ok((Some(tex), &*entry))
            }
            Entry::Vacant(entry) => {
                let tex = textures.of(shows.object, &shows.shape).ok_or("a target without a texture")?;
                let heap = if depth { &mut self.depth } else { &mut self.colour };
                let mut target = Self::make_target(&self.device, heap, &tex, shows, depth, self.fast)?;
                target.list_epoch = list_epoch;
                Ok((Some(tex), &*entry.insert(target)))
            }
        }
    }

    /// The texture of the engine's target view object `view`, and our view of it.
    ///
    /// # Safety
    /// `view` is a target (`depth`: depth) view of the engine's, alive.
    pub(crate) unsafe fn get(&mut self, textures: &Textures, view: usize, depth: bool) -> Result<(Arc<Tex>, &Target), String> {
        // SAFETY: the caller's.
        let handle = unsafe { get::<u64>(view + 0x20) };
        // SAFETY: as above.
        let shows = unsafe { read(handle, depth) }.ok_or("a target view of nothing")?;
        let tex = textures.of(shows.object, &shows.shape).ok_or("a target without a texture")?;
        let known = &mut self.known[usize::from(depth)];
        if !self.fast {
            if known.get(&handle).is_none_or(|t| t.shows != shows || t.of != tex.id) {
                let heap = if depth { &mut self.depth } else { &mut self.colour };
                let target = Self::make_target(&self.device, heap, &tex, shows, depth, false)?;
                known.insert(handle, target);
            }
            return Ok((tex, &known[&handle]));
        }
        let heap = if depth { &mut self.depth } else { &mut self.colour };
        let target = match known.entry(handle) {
            Entry::Occupied(entry) => {
                let entry = entry.into_mut();
                if entry.shows != shows || entry.of != tex.id {
                    *entry = Self::make_target(&self.device, heap, &tex, shows, depth, true)?;
                }
                &*entry
            }
            Entry::Vacant(entry) => {
                let target = Self::make_target(&self.device, heap, &tex, shows, depth, true)?;
                &*entry.insert(target)
            }
        };
        Ok((tex, target))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn fast_target_bind_toggle_respects_fps_precedence() {
        use larp_core::fps::{Tier, eval};
        assert!(eval(None, None, None, Tier::Tier0, true));
        assert!(eval(None, None, Some("1"), Tier::Tier0, true));
        assert!(eval(None, None, Some("on"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("0"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("off"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("false"), Tier::Tier0, true));
        assert!(!eval(Some("0"), None, Some("1"), Tier::Tier0, true));
        assert!(!eval(Some("off"), None, None, Tier::Tier0, true));
    }

    #[test]
    fn target_bounds_push_0_1_2_plane_on_vs_off_parity() {
        let r0 = Range { mips: [0, 1], slices: [0, 1], planes: [0, 1] };
        let r1 = Range { mips: [1, 2], slices: [2, 3], planes: [1, 1] };
        let cases = [
            (TargetBounds::empty(), 0usize, 0usize, 0usize),
            (TargetBounds::one((r0, Layout::Target)), 1, 0, 1),
            (TargetBounds::one((r0, Layout::Depth)), 1, 0, 1),
            (TargetBounds::two((r0, Layout::Depth), (r1, Layout::DepthRead)), 2, 1, 2),
        ];

        for (bounds, expected_len, expected_fast_clones, expected_slow_clones) in cases {
            assert_eq!(bounds.len(), expected_len);
            assert_eq!(bounds.is_empty(), expected_len == 0);
            assert_eq!(bounds.as_slice().len(), expected_len);
            assert_eq!(bounds.get(0).is_some(), expected_len >= 1);
            assert_eq!(bounds.get(1).is_some(), expected_len >= 2);
            assert_eq!(bounds.get(2), None);

            let base = Arc::new(42u32);
            let fast_clones = Cell::new(0usize);
            let slow_clones = Cell::new(0usize);
            let mut out_on: Vec<(Arc<u32>, Range, Layout)> = Vec::new();
            let mut out_off: Vec<(Arc<u32>, Range, Layout)> = Vec::new();

            bounds.push_into(
                Arc::clone(&base),
                &mut out_on,
                true,
                |item| {
                    fast_clones.set(fast_clones.get() + 1);
                    Arc::clone(item)
                },
                |item, range, layout| (item, range, layout),
            );
            bounds.push_into(
                Arc::clone(&base),
                &mut out_off,
                false,
                |item| {
                    slow_clones.set(slow_clones.get() + 1);
                    Arc::clone(item)
                },
                |item, range, layout| (item, range, layout),
            );

            assert_eq!(fast_clones.get(), expected_fast_clones);
            assert_eq!(slow_clones.get(), expected_slow_clones);
            assert_eq!(out_on.len(), expected_len);
            assert_eq!(out_off.len(), expected_len);
            for (a, b) in out_on.iter().zip(&out_off) {
                assert!(Arc::ptr_eq(&a.0, &b.0));
                assert!(Arc::ptr_eq(&a.0, &base));
                assert_eq!(a.1, b.1);
                assert_eq!(a.2, b.2);
            }
            assert_eq!(Arc::strong_count(&base), 1 + 2 * expected_len);
        }
    }

    #[test]
    fn targets_get_and_push_bounds_on_vs_off_device_parity() {
        let Some(device) = crate::d3d::tests::device() else { return };
        let textures = Textures::new(&device).unwrap();
        let shape = [3, 0, 0, 0, 16, 0, 16, 1 | 1 << 16, 28, 1, 0, 0, super::super::textures::TARGET, 0];
        let obj_a = crate::render::resources::tests::plain(shape, 0);
        let obj_b = crate::render::resources::tests::plain(shape, 0);
        let mut record_buf = [0u64; 16];
        let record_addr = record_buf.as_mut_ptr() as u64;
        let mut view_buf = [0u64; 8];
        view_buf[4] = record_addr; // offset +0x20
        let view_addr = view_buf.as_mut_ptr() as usize;

        let mut on = Targets::new(&device).unwrap();
        let mut off = Targets::new(&device).unwrap();
        on.fast = true;
        off.fast = false;

        // Cached Small::start must match live GetCPUDescriptorHandleForHeapStart().
        for n in 0..8 {
            assert_eq!(on.colour.at(n, true).ptr, on.colour.at(n, false).ptr);
            assert_eq!(on.depth.at(n, true).ptr, on.depth.at(n, false).ptr);
        }

        // First miss, cache hit, then stale-entry overwrite for a new object at the same handle.
        for (obj, expected_next) in [(obj_a, 1u32), (obj_a, 1u32), (obj_b, 2u32)] {
            let words = [28u32, 4, 0, 0, 0, 0];
            // SAFETY: 128-byte aligned record buffer and view buffer live for this test.
            unsafe { write(record_addr, false, obj, Some(&words)) };
            // SAFETY: `view_addr` holds `record_addr` at +0x20.
            let (tex_on, t_on) = unsafe { on.get(&textures, view_addr, false) }.unwrap();
            let (tex_off, t_off) = unsafe { off.get(&textures, view_addr, false) }.unwrap();
            assert_eq!(tex_on.id, tex_off.id);
            assert_eq!(t_on.format(), t_off.format());
            assert_eq!(t_on.bound, t_off.bound);

            let mut bound_on = Vec::new();
            let mut bound_off = Vec::new();
            t_on.push_bounds_with(Arc::clone(&tex_on), &mut bound_on, true);
            t_off.push_bounds_with(Arc::clone(&tex_off), &mut bound_off, false);
            assert_eq!(on.colour.next, expected_next);
            assert_eq!(off.colour.next, expected_next);
            assert_eq!(bound_on.len(), bound_off.len());
            for (a, b) in bound_on.iter().zip(&bound_off) {
                assert!(Arc::ptr_eq(&a.tex, &b.tex));
                assert_eq!(a.range, b.range);
                assert_eq!(a.layout, b.layout);
            }
        }

        // Depth mismatch returns Err identically on both paths.
        // SAFETY: `view_addr` holds a colour record, not depth.
        assert!(unsafe { on.get(&textures, view_addr, true) }.is_err());
        assert!(unsafe { off.get(&textures, view_addr, true) }.is_err());
    }

    #[test]
    fn targets_list_cache_toggle_respects_fps_precedence() {
        use larp_core::fps::{Tier, eval};
        assert!(eval(None, None, None, Tier::Tier0, true));
        assert!(eval(None, None, Some("1"), Tier::Tier0, true));
        assert!(eval(None, None, Some("on"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("0"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("off"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("false"), Tier::Tier0, true));
        assert!(!eval(Some("0"), None, Some("1"), Tier::Tier0, true));
        assert!(!eval(Some("off"), None, None, Tier::Tier0, true));
    }

    #[test]
    fn targets_get_key_hits_without_arc_clone_and_invalidates_on_epoch_and_shows() {
        let Some(device) = crate::d3d::tests::device() else { return };
        let textures = Textures::new(&device).unwrap();
        let shape = [3, 0, 0, 0, 32, 0, 32, 1 | 1 << 16, 28, 1, 0, 0, super::super::textures::TARGET, 0];
        let obj_a = crate::render::resources::tests::plain(shape, 0);
        let obj_b = crate::render::resources::tests::plain(shape, 0);
        let mut record_buf = [0u64; 16];
        let record_addr = record_buf.as_mut_ptr() as u64;
        let mut view_buf = [0u64; 8];
        view_buf[4] = record_addr; // offset +0x20
        let view_addr = view_buf.as_mut_ptr() as usize;

        let mut on = Targets::new(&device).unwrap();
        let mut off = Targets::new(&device).unwrap();
        let words = [28u32, 4, 0, 0, 0, 0];
        // SAFETY: 128-byte record buffer and view buffer live for this test.
        unsafe { write(record_addr, false, obj_a, Some(&words)) };

        // First call in epoch 1 misses and returns `Some(tex)` matching stock `Targets::get`.
        // SAFETY: `view_addr` holds `record_addr` at +0x20.
        let (tex_first, t_on) = unsafe { on.get_key(&textures, view_addr, false, 1) }.unwrap();
        let (tex_off, t_off) = unsafe { off.get(&textures, view_addr, false) }.unwrap();
        let tex_first = tex_first.expect("first get_key must resolve Arc<Tex>");
        assert!(Arc::ptr_eq(&tex_first, &tex_off));
        assert_eq!(t_on.of, t_off.of);
        assert_eq!(t_on.title, tex_off.title);
        assert_eq!(t_on.format(), t_off.format());
        assert_eq!(t_on.bound, t_off.bound);

        let mut keys = Vec::new();
        t_on.push_bound_keys(&mut keys);
        let mut bounds = Vec::new();
        t_off.push_bounds(Arc::clone(&tex_off), &mut bounds);
        assert_eq!(keys, bounds.iter().map(BoundKey::of).collect::<Vec<_>>());

        // Second call in epoch 1 is a lock-free cache hit: returns `None` and zero Arc clones.
        let refs_before = Arc::strong_count(&tex_first);
        // SAFETY: `view_addr` holds `record_addr` at +0x20.
        let (tex_hit, t_hit) = unsafe { on.get_key(&textures, view_addr, false, 1) }.unwrap();
        assert!(tex_hit.is_none());
        assert_eq!(Arc::strong_count(&tex_first), refs_before);
        assert_eq!(t_hit.of, t_off.of);
        assert_eq!(t_hit.bound, t_off.bound);
        assert_eq!(on.colour.next, 1);

        // Advancing `list_epoch` (simulating list reset) forces re-resolution while reusing the RTV slot.
        // SAFETY: `view_addr` holds `record_addr` at +0x20.
        let (tex_reval, t_reval) = unsafe { on.get_key(&textures, view_addr, false, 2) }.unwrap();
        assert!(Arc::ptr_eq(&tex_reval.expect("epoch bump must re-resolve"), &tex_first));
        assert_eq!(t_reval.of, t_off.of);
        assert_eq!(on.colour.next, 1);

        // Overwriting the record at the same handle with a different object misses even within epoch 2.
        // SAFETY: 128-byte record buffer lives for this test.
        unsafe { write(record_addr, false, obj_b, Some(&words)) };
        // SAFETY: `view_addr` holds `record_addr` at +0x20.
        let (tex_b, t_b) = unsafe { on.get_key(&textures, view_addr, false, 2) }.unwrap();
        let tex_b = tex_b.expect("shows change must miss cache");
        assert_ne!(tex_b.id, tex_first.id);
        assert_eq!(t_b.of, tex_b.id);
        assert_eq!(on.colour.next, 2);

        // `clear_list_epochs` resets validation cleanly.
        on.clear_list_epochs();
        // SAFETY: `view_addr` holds `record_addr` at +0x20.
        let (tex_after_clear, _) = unsafe { on.get_key(&textures, view_addr, false, 2) }.unwrap();
        assert!(tex_after_clear.is_some());
    }

    #[test]
    fn targets_get_key_concurrent_released_gen_invalidation_barrier() {
        use std::sync::Barrier;

        let Some(device) = crate::d3d::tests::device() else { return };
        let textures = Arc::new(Textures::new(&device).unwrap());
        let shape = [3, 0, 0, 0, 32, 0, 32, 1 | 1 << 16, 28, 1, 0, 0, super::super::textures::TARGET, 0];
        let obj = crate::render::resources::tests::plain(shape, 0);
        let mut record_buf = [0u64; 16];
        let record_addr = record_buf.as_mut_ptr() as u64;
        let mut view_buf = [0u64; 8];
        view_buf[4] = record_addr; // offset +0x20
        let view_addr = view_buf.as_mut_ptr() as usize;
        let words = [28u32, 4, 0, 0, 0, 0];
        // SAFETY: 128-byte record buffer lives for this test.
        unsafe { write(record_addr, false, obj, Some(&words)) };

        // Seed texture so initial gen is stable before the recorder thread starts.
        let initial = textures.of(obj, &shape).unwrap();
        let initial_id = initial.id;
        drop(initial);

        let barrier = Arc::new(Barrier::new(2));
        let mutator_textures = Arc::clone(&textures);
        let mutator_barrier = Arc::clone(&barrier);
        let mutator = std::thread::spawn(move || {
            // Wait until recorder has populated and hit its cache.
            mutator_barrier.wait();
            mutator_textures.let_go(obj, 0);
            // Release recorder to observe `released_gen()` mismatch.
            mutator_barrier.wait();
        });

        let mut targets = Targets::new(&device).unwrap();
        let mut epoch = 1u64;
        let cached_gen = textures.released_gen();

        // Miss -> populate cache in epoch 1.
        // SAFETY: `view_addr` holds `record_addr` at +0x20.
        let (first, t1) = unsafe { targets.get_key(&textures, view_addr, false, epoch) }.unwrap();
        assert_eq!(first.expect("miss").id, initial_id);
        assert_eq!(t1.of, initial_id);
        // Hit in same epoch while `released_gen` unchanged.
        assert_eq!(textures.released_gen(), cached_gen);
        // SAFETY: as above.
        let (hit, t_hit) = unsafe { targets.get_key(&textures, view_addr, false, epoch) }.unwrap();
        assert!(hit.is_none());
        assert_eq!(t_hit.of, initial_id);

        // Let mutator call `let_go(obj, 0)` (bumping `released_gen` with Release).
        barrier.wait();
        barrier.wait();

        let new_gen = textures.released_gen();
        assert!(new_gen > cached_gen, "expected released_gen bump ({new_gen} <= {cached_gen})");
        epoch += 1;
        // SAFETY: as above.
        let (reborn, t2) = unsafe { targets.get_key(&textures, view_addr, false, epoch) }.unwrap();
        let reborn = reborn.expect("invalidated cache must re-resolve");
        assert_ne!(reborn.id, initial_id);
        assert_eq!(t2.of, reborn.id);
        mutator.join().unwrap();
    }
}
