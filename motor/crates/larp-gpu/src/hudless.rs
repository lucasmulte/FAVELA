//! The colour of a presented frame without the title's interface, for
//! frame generation's UI exclusion (DLSS-G's `DLSSG.HUDLess`, FSR's
//! `hudless`): where the interface is drawn into the texture the title
//! presents by one triangle of the interface composite, the texture as it
//! is before that draw is copied into one of our textures in front of it,
//! and the present after the list's submission tags the frame with the
//! copy. Mirrors `victory-gpu`'s `streamline.rs` hudless capture.
//!
//! A copy is recorded by [`before_target_draw`], called from
//! `crate::draw` before a draw into a single colour target with no
//! depth, while frame generation is on ([`wanted`]): the target is one
//! the title presents ([`SHOWN`]) and the draw is the title's interface
//! composite ([`INTERFACE_COMPOSITE`]; `triangle`: one triangle, one
//! instance). One copy a list ([`crate::host::HostList::hudless`]); a
//! list that recorded one has it taken at its submission
//! ([`submitted`], from `crate::host`), and the present of its target
//! ([`presented`], from `crate::dlssfg`) takes the first copy submitted
//! for it since the target's last present.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST,
    ID3D12Resource,
};
use windows::core::Interface;

use crate::host::HostList;
use crate::object::This;
use crate::pipeline::host::HostPipeline;

/// The title's interface composite where the interface is no plane of the
/// present: one triangle that blends the interface target over the
/// frame's colour, the frame's last draw into the texture it presents.
/// The hashes are the shaders' content hashes (`pipeline.rs` `Shader::hash`,
/// blake3's first 16 hex digits), as `victory-gpu` names the same draw.
pub(crate) const INTERFACE_COMPOSITE: [&str; 2] = ["0602c2384acbb3b2", "a78d088fa55aa495"];

/// Whether draws are looked at for the colour without the interface:
/// frame generation is on (`crate::dlssfg`), and the capture has not been
/// switched off with `LARP_FG_HUDLESS=0` (the escape hatch if the composite
/// detection ever misbehaves on a machine: frame generation then works
/// exactly as it did before this capture existed).
#[inline]
pub(crate) fn wanted() -> bool {
    // DLSS 5 runs in front of the same draw.
    copy_wanted() || crate::nr_final::wanted()
}

/// [`wanted`], for the copy itself.
#[inline]
fn copy_wanted() -> bool {
    static OFF: AtomicBool = AtomicBool::new(false);
    static CHECKED: AtomicBool = AtomicBool::new(false);
    if !CHECKED.load(Ordering::Relaxed) {
        let off = std::env::var("LARP_FG_HUDLESS")
            .is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"));
        OFF.store(off, Ordering::Relaxed);
        CHECKED.store(true, Ordering::Relaxed);
        if off {
            tracing::info!("hudless: LARP_FG_HUDLESS=0, interface capture off");
        }
    }
    // FAVELA: or Frame Warp, which warps the colour without the interface
    // and keeps the interface as it is (`crate::framewarp`).
    // FAVELA: or Streamline's frame generation with `LARP_SL_TAG_NOW=1` and
    // `LARP_SL_HUDLESS=1` (`crate::slfg::wants_hudless`).
    !OFF.load(Ordering::Relaxed)
        && (crate::dlssfg::generated_each() != 0
            || crate::framewarp::wants_inputs()
            || crate::slfg::wants_hudless()
            || crate::xefg::wants_hudless())
}

/// FAVELA: `LARP_UI_PLANE_4K=1` (`apps/larp` hooks' `ui_plane_4k`): 0 not
/// asked, 1 the title's 4K interface plane is on (its pool grown), 2 asked
/// and not on. Said in the proof line [`presented`] gives once.
static UI_PLANE_4K: AtomicU32 = AtomicU32::new(0);

/// FAVELA: `LARP_UI_PLANE_4K=1` was asked, and whether the title's 4K
/// interface plane is on for this run (port of skuza-oss/vodka#1402 part 1,
/// vht24531, bdd815f, GPL-3.0): with it the interface is composited by the
/// triangle [`before_target_draw`] copies in front of, at 3840x2160 too.
pub fn ui_plane_4k(on: bool) {
    UI_PLANE_4K.store(if on { 1 } else { 2 }, Ordering::Relaxed);
}

/// FAVELA: the title has presented its interface as a plane of its own over
/// the scene's: the picture never has it, and no copy without it is needed.
static PLANE_OVER: AtomicBool = AtomicBool::new(false);

pub(crate) fn plane_over_seen() {
    PLANE_OVER.store(true, Ordering::Relaxed);
}

pub(crate) fn plane_over() -> bool {
    PLANE_OVER.load(Ordering::Relaxed)
}

/// FAVELA: presents with the colour without the interface wanted, and
/// those tagged with a copy, until the proof line ([`HUD_PROOF_AFTER`]).
static HUD_PROOF: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// The presents with frame generation on after which the proof line says
/// whether the copy is taken (about ten seconds at 60).
const HUD_PROOF_AFTER: u32 = 600;

/// The words of the proof line: whether the copy is taken at 4K.
fn hud_proof_words(size: [u32; 2], tagged: u32, plane: u32, over: bool) -> &'static str {
    if tagged == 0 && over {
        return "not needed (the title presents its interface as a plane of its own, laid over the scene afterwards)";
    }
    let at_4k = size == [3840, 2160];
    match (at_4k, tagged > 0, plane) {
        (false, true, _) => "taken (the output is not 4K)",
        (false, false, _) => "not taken (the output is not 4K)",
        (true, true, 1) => "taken at 4K (LARP_UI_PLANE_4K: the title's 4K interface plane is on)",
        (true, true, _) => "taken at 4K",
        (true, false, 1) => "not taken at 4K although the 4K interface plane is on (no interface composite seen)",
        (true, false, 2) => "not taken at 4K (LARP_UI_PLANE_4K asked, the plane is off: see the hook's line)",
        (true, false, _) => "not taken at 4K (the title draws the interface into the picture; LARP_UI_PLANE_4K=1 gives it a plane)",
    }
}

/// The host textures of the last presents (their addresses): the textures
/// the title presents (it has two, in turn).
static SHOWN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static SHOWN_NEXT: AtomicU32 = AtomicU32::new(0);

/// Port of larpcity/larp#4335 (naitangs), GPL-3.0: a texture of the ring
/// is not written again while the present that reads it may still run.
/// [`presented`] hands out the copy with a lease on its texture, and
/// `crate::dlssfg` keeps it with what its list names until that list has
/// run; the ring has six textures for it. `LARP_FG_HUDLESS_LEASE=0`: as
/// before, four textures, free again as soon as the present has taken the
/// copy. Read once.
fn lease_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var("LARP_FG_HUDLESS_LEASE").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"));
        if off {
            tracing::info!("hudless: LARP_FG_HUDLESS_LEASE=0, four textures, free at the present (as before)");
        }
        !off
    })
}

/// The textures of the ring: [`HUD_RING`] with the lease, 4 without.
fn ring_count() -> usize {
    if lease_on() { HUD_RING } else { 4 }
}

/// Textures in the ring with the lease (larpcity/larp#4335): lists being
/// recorded, lists submitted and not presented, and presents whose list
/// has not run yet.
pub(crate) const HUD_RING: usize = 6;

/// A copy of the colour without the interface with a lease on its texture
/// in the ring: the texture is not written again while any clone of this
/// is alive (a pending or submitted copy, or what a present's list names).
#[derive(Clone)]
pub(crate) struct CopyLease<T> {
    pub(crate) texture: T,
    _lease: Arc<()>,
}

pub(crate) type HudlessCopy = CopyLease<ID3D12Resource>;

struct RingSlot<T> {
    texture: T,
    lease: Weak<()>,
}

struct RingSet<T> {
    size: [u32; 2],
    format: i32,
    slots: Vec<RingSlot<T>>,
}

/// A copy of a presented texture taken in front of the interface composite.
struct Copied<T> {
    id: u64,
    /// The host texture copied (its address).
    target: usize,
    copy: CopyLease<T>,
}

/// The ring's textures, the copies recorded in lists not submitted yet, and
/// those submitted and not presented yet (in submission order), under one
/// lock (larpcity/larp#4335).
struct HudlessRing<T> {
    set: Option<RingSet<T>>,
    pending: Vec<Copied<T>>,
    submitted: Vec<Copied<T>>,
}

impl<T: Clone> HudlessRing<T> {
    const fn new() -> Self {
        Self { set: None, pending: Vec::new(), submitted: Vec::new() }
    }

    /// The first texture, from `id` on, no lease holds (the ring of `count`
    /// made again by `alloc` at another size or format; old leases keep
    /// their own textures alive); `None` if every one is held.
    fn acquire(
        &mut self,
        size: [u32; 2],
        format: i32,
        id: u64,
        count: usize,
        alloc: impl FnOnce() -> Option<Vec<T>>,
    ) -> Option<CopyLease<T>> {
        if self.set.as_ref().is_none_or(|s| s.size != size || s.format != format || s.slots.len() != count) {
            let textures = alloc()?;
            if textures.len() != count {
                return None;
            }
            let slots = textures.into_iter().map(|texture| RingSlot { texture, lease: Weak::new() }).collect();
            self.set = Some(RingSet { size, format, slots });
        }
        let slots = &mut self.set.as_mut()?.slots;
        let n = slots.len();
        for i in 0..n {
            let pick = (id as usize + i) % n;
            if slots[pick].lease.strong_count() == 0 {
                let lease = Arc::new(());
                slots[pick].lease = Arc::downgrade(&lease);
                return Some(CopyLease { texture: slots[pick].texture.clone(), _lease: lease });
            }
        }
        None
    }

    fn record_pending(&mut self, id: u64, target: usize, copy: CopyLease<T>) {
        self.pending.retain(|c| id.saturating_sub(c.id) < 16);
        self.pending.push(Copied { id, target, copy });
    }

    fn submitted(&mut self, id: u64) {
        if id == 0 {
            return;
        }
        let Some(i) = self.pending.iter().position(|c| c.id == id) else { return };
        let copied = self.pending.swap_remove(i);
        if self.submitted.len() >= 8 {
            self.submitted.remove(0);
        }
        self.submitted.push(copied);
    }

    /// A pending copy whose list was reset or dropped without being
    /// submitted: its texture is free again at once.
    fn cancel(&mut self, id: u64) {
        if id == 0 {
            return;
        }
        if let Some(i) = self.pending.iter().position(|c| c.id == id) {
            self.pending.swap_remove(i);
        }
    }

    /// The first copy submitted for `shown_addr`, the others for it let go
    /// of. `hold`: the copy keeps its lease (else, as before the lease, its
    /// texture is free again at once).
    fn presented(&mut self, shown_addr: usize, hold: bool) -> Option<CopyLease<T>> {
        let first = self.submitted.iter().position(|c| c.target == shown_addr).map(|i| self.submitted.remove(i));
        self.submitted.retain(|c| c.target != shown_addr);
        first.map(|c| if hold { c.copy } else { CopyLease { texture: c.copy.texture, _lease: Arc::new(()) } })
    }
}

static HUD_RING_STATE: Mutex<HudlessRing<ID3D12Resource>> = Mutex::new(HudlessRing::new());
static HUD_NEXT_ID: AtomicU64 = AtomicU64::new(0);

// Since the last line about it (every ten seconds): copies recorded,
// presents tagged with one, presents with frame generation on that had
// none, composite draws, those after a copy in their list, draws of other
// pipelines into a presented texture, copies with no free texture.
static HUD_COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const HUD_COPIES: usize = 0;
const HUD_TAGGED: usize = 1;
const HUD_MISSING: usize = 2;
const HUD_COMPOSITES: usize = 3;
const HUD_AGAIN: usize = 4;
const HUD_OTHERS: usize = 5;
const HUD_BUSY: usize = 6;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Before a draw of `pipeline` into `target` alone (no depth), with frame
/// generation: if `target` is a texture the title presents and the draw is
/// the title's interface composite ([`INTERFACE_COMPOSITE`]; `triangle`:
/// one triangle, one instance), the target as it is now, the frame
/// without the interface, is copied into a texture of ours, recorded into
/// `list` in front of the draw; the present after the list's submission
/// takes it as the colour without the interface. One copy a list. Other
/// pipelines that draw into a presented texture are named in the log once
/// each with their shader hashes: the interface is in the copy if one of
/// them draws it before the composite, and the hashes say whether the
/// composite's are [`INTERFACE_COMPOSITE`]'s.
pub(crate) fn before_target_draw(list: &HostList, target: This, pipeline: &HostPipeline, triangle: bool) {
    let Some(texture) = crate::resource::host_resource(target) else { return };
    let shown = texture.as_raw() as usize;
    if !SHOWN.iter().any(|s| s.load(Ordering::Relaxed) == shown) {
        return;
    }
    let composite =
        triangle && INTERFACE_COMPOSITE.iter().all(|hash| pipeline.stages.iter().any(|s| s.shader.hash == *hash));
    if !composite {
        HUD_COUNTS[HUD_OTHERS].fetch_add(1, Ordering::Relaxed);
        // FAVELA 13/12: a pipeline looked at once is not again (it took a
        // global lock every interface draw into the presented texture).
        if pipeline.hud_seen.swap(true, Ordering::Relaxed) {
            return;
        }
        static SEEN: Mutex<Vec<usize>> = Mutex::new(Vec::new());
        let key = std::ptr::from_ref(pipeline) as usize;
        let mut seen = lock(&SEEN);
        if !seen.contains(&key) && seen.len() < 24 {
            seen.push(key);
            let hashes: Vec<&str> = pipeline.stages.iter().map(|s| s.shader.hash.as_str()).collect();
            tracing::info!(
                pipeline = %pipeline.name,
                state = %pipeline.state,
                triangle,
                hashes = ?hashes,
                after_the_copy_in_its_list = list.hudless() != 0,
                "frame generation: this pipeline draws into the texture the title presents (the scene's \
                 composite does; an interface drawn here before the interface composite would be in the \
                 colour without the interface)"
            );
        }
        return;
    }
    HUD_COUNTS[HUD_COMPOSITES].fetch_add(1, Ordering::Relaxed);
    if list.hudless() != 0 {
        HUD_COUNTS[HUD_AGAIN].fetch_add(1, Ordering::Relaxed);
        return;
    }
    let id = HUD_NEXT_ID.fetch_add(1, Ordering::Relaxed) + 1;
    // The target's host copy and the layout it is in at this point of the
    // list's recording: the copy's barriers bracket from and back to it.
    let Some(host_texture) = crate::resource::host_copy(target) else { return };
    let Some(layout) = list.layout_now(&host_texture) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "frame generation: the presented texture has more than one subresource; no colour without \
                 the interface is copied for it (said once)"
            );
        }
        return;
    };
    // DLSS 5 on the finished frame, in front of the copy and of the interface.
    if crate::nr_final::wanted() {
        crate::nr_final::before_composite(list, texture, layout);
        list.hold(Box::new(host_texture.clone()));
        if !copy_wanted() {
            return;
        }
    }
    let Some(copy) = hudless_texture(texture, id) else { return };
    // To a layout that holds the copy's read, the copy, back to the layout
    // the draw's own preparation finds it in.
    let [to, back] = crate::barriers::around(texture, crate::barriers::WHOLE, layout, crate::barriers::ACCESS_COPY_SOURCE);
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&to));
    // SAFETY: an open list; the source is in a copy-source layout in it,
    // ours is a copy's destination; same size, one level, formats of one
    // family.
    unsafe { list.list.CopyResource(&copy.texture, texture) };
    crate::barriers::record_textures(&list.list, std::slice::from_ref(&back));
    list.keep(&copy.texture);
    // The host copy outlives the title's release of its resource until the
    // list has run.
    list.hold(Box::new(host_texture));
    lock(&HUD_RING_STATE).record_pending(id, shown, copy);
    list.mark_hudless(id);
    HUD_COUNTS[HUD_COPIES].fetch_add(1, Ordering::Relaxed);
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Ordering::Relaxed) {
        // SAFETY: a live texture.
        let desc = unsafe { texture.GetDesc() };
        tracing::info!(
            width = desc.Width,
            height = desc.Height,
            format = desc.Format.0,
            pipeline = %pipeline.name,
            state = %pipeline.state,
            "frame generation: the colour without the interface is copied in front of the title's \
             interface composite (first time)"
        );
    }
}

/// One of the textures of the ring the colour without the interface is
/// copied to (the first of them, from `id` on, no lease holds: no pending
/// or submitted copy, nor a present's list not run yet), made like `target`
/// in the swap chain's format; `None` if `target` is no plain 2D texture of
/// a format that is shown, or all are in use.
fn hudless_texture(target: &ID3D12Resource, id: u64) -> Option<HudlessCopy> {
    // SAFETY: a live texture.
    let desc = unsafe { target.GetDesc() };
    let plain = desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.DepthOrArraySize == 1
        && desc.MipLevels == 1
        && desc.SampleDesc.Count == 1;
    let format = crate::host::swap_format(desc.Format).filter(|_| plain);
    let Some(format) = format else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                format = desc.Format.0,
                levels = desc.MipLevels,
                samples = desc.SampleDesc.Count,
                "frame generation: the presented texture cannot be copied for the colour without the \
                 interface; none is tagged (said once)"
            );
        }
        return None;
    };
    let size = [desc.Width as u32, desc.Height];
    let count = ring_count();
    let copy = lock(&HUD_RING_STATE).acquire(size, format.0, id, count, || {
        let mut ours = desc;
        ours.Format = format;
        ours.Flags = D3D12_RESOURCE_FLAG_NONE;
        ours.Alignment = 0;
        (0..count).map(|_| crate::dlssfg::texture(&ours, D3D12_RESOURCE_STATE_COPY_DEST)).collect::<Option<Vec<_>>>()
    });
    if copy.is_none() {
        HUD_COUNTS[HUD_BUSY].fetch_add(1, Ordering::Relaxed);
    }
    copy
}

/// A host list that recorded copy `id` of the colour without the interface
/// is submitted (in submission order, before the present that follows it).
pub(crate) fn submitted(id: u64) {
    if id != 0 {
        lock(&HUD_RING_STATE).submitted(id);
    }
}

/// Port of larpcity/larp#4335 (naitangs), GPL-3.0: a host list that
/// recorded copy `id` is reset or dropped without being submitted; the
/// copy's texture is free again at once.
pub(crate) fn cancel(id: u64) {
    if id != 0 {
        lock(&HUD_RING_STATE).cancel(id);
    }
}

/// The host texture at `shown` is one the title presents ([`SHOWN`]).
pub(crate) fn note_shown(shown: usize) {
    if !SHOWN.iter().any(|s| s.load(Ordering::Relaxed) == shown) {
        SHOWN[SHOWN_NEXT.fetch_add(1, Ordering::Relaxed) as usize % SHOWN.len()].store(shown, Ordering::Relaxed);
    }
}

/// At a present of host texture `shown`: it is one the title presents
/// ([`SHOWN`]), and the first copy of it submitted since its last present,
/// if any, is the frame's colour without the interface, with a lease on its
/// texture until the last clone is dropped (`crate::dlssfg` keeps one until
/// its list has run). Called for every present, frame generation or not: a
/// copy is never left for a later frame's present to take.
pub(crate) fn presented(shown: &ID3D12Resource) -> Option<HudlessCopy> {
    let shown_addr = shown.as_raw() as usize;
    note_shown(shown_addr);
    let first = lock(&HUD_RING_STATE).presented(shown_addr, lease_on());
    if first.is_some() {
        HUD_COUNTS[HUD_TAGGED].fetch_add(1, Ordering::Relaxed);
    } else if wanted() {
        HUD_COUNTS[HUD_MISSING].fetch_add(1, Ordering::Relaxed);
    }
    // FAVELA: once, after HUD_PROOF_AFTER presents that want the copy:
    // whether it is taken, and at what size (LARP_UI_PLANE_4K's proof).
    if HUD_PROOF[0].load(Ordering::Relaxed) < HUD_PROOF_AFTER && (first.is_some() || wanted()) {
        let tagged = HUD_PROOF[1].fetch_add(u32::from(first.is_some()), Ordering::Relaxed) + u32::from(first.is_some());
        if HUD_PROOF[0].fetch_add(1, Ordering::Relaxed) + 1 == HUD_PROOF_AFTER {
            // SAFETY: a live texture.
            let desc = unsafe { shown.GetDesc() };
            let size = [desc.Width as u32, desc.Height];
            let plane = UI_PLANE_4K.load(Ordering::Relaxed);
            tracing::info!(
                target: "larp_gpu::host",
                "frame generation: colour without the interface {} ({}x{}, {tagged} of {HUD_PROOF_AFTER} presents tagged, ui_plane_4k={})",
                hud_proof_words(size, tagged, plane, plane_over()),
                size[0],
                size[1],
                ["not asked", "on", "off"][plane.min(2) as usize]
            );
        }
    }
    // Every ten seconds: where the copies stand.
    static REPORT: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut report = lock(&REPORT);
    let now = std::time::Instant::now();
    if report.is_none_or(|last| now.duration_since(last) >= std::time::Duration::from_secs(10)) {
        *report = Some(now);
        drop(report);
        let take = |n: usize| HUD_COUNTS[n].swap(0, Ordering::Relaxed);
        tracing::debug!(
            copies = take(HUD_COPIES),
            tagged = take(HUD_TAGGED),
            missing = take(HUD_MISSING),
            composites = take(HUD_COMPOSITES),
            again = take(HUD_AGAIN),
            others = take(HUD_OTHERS),
            busy = take(HUD_BUSY),
            "frame generation: hudless copies, last ten seconds"
        );
    }
    first
}

// Port of larpcity/larp#4335 (naitangs), GPL-3.0: its tests, on a ring of
// plain numbers for textures.
#[cfg(test)]
mod tests {
    use super::{CopyLease, HUD_RING, HudlessRing, hud_proof_words};

    fn alloc_with(start: u32) -> impl FnOnce() -> Option<Vec<u32>> {
        move || Some((0..HUD_RING as u32).map(|i| start + i).collect())
    }

    #[test]
    fn the_proof_line_says_whether_the_copy_is_taken_at_4k() {
        assert_eq!(hud_proof_words([3840, 2160], 600, 1, false), "taken at 4K (LARP_UI_PLANE_4K: the title's 4K interface plane is on)");
        assert!(hud_proof_words([3840, 2160], 0, 0, false).starts_with("not taken at 4K"));
        assert!(hud_proof_words([3840, 2160], 0, 2, false).contains("the plane is off"));
        assert!(hud_proof_words([3840, 2160], 0, 1, true).starts_with("not needed"), "two planes: no copy is no failure");
        assert!(hud_proof_words([3840, 2160], 5, 1, true).starts_with("taken at 4K"));
        assert!(hud_proof_words([2560, 1440], 12, 0, false).starts_with("taken (the output is not 4K)"));
    }

    #[test]
    fn active_lease_blocks_slot_reuse_until_dropped() {
        let mut ring = HudlessRing::new();
        let copy1 = ring.acquire([1920, 1080], 28, 1, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(copy1.texture, 11);
        ring.record_pending(1, 0xA, copy1);
        ring.submitted(1);

        let present_copy = ring.presented(0xA, true).unwrap();
        assert_eq!(present_copy.texture, 11);
        let retired_hold: CopyLease<u32> = present_copy.clone();
        drop(present_copy);

        // The present's list not run yet keeps texture 11 held.
        let copy2 = ring.acquire([1920, 1080], 28, 1, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(copy2.texture, 12);

        drop(copy2);
        drop(retired_hold);

        let copy3 = ring.acquire([1920, 1080], 28, 1, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(copy3.texture, 11);
    }

    #[test]
    fn without_the_lease_the_texture_is_free_at_the_present() {
        // `LARP_FG_HUDLESS_LEASE=0`: as before, free once presented.
        let mut ring = HudlessRing::new();
        let copy = ring.acquire([1920, 1080], 28, 1, HUD_RING, alloc_with(10)).unwrap();
        ring.record_pending(1, 0xA, copy);
        ring.submitted(1);
        let presented = ring.presented(0xA, false).unwrap();
        assert_eq!(presented.texture, 11);
        let again = ring.acquire([1920, 1080], 28, 1, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(again.texture, 11);
    }

    #[test]
    fn ring_exhaustion_returns_none_until_a_lease_is_released() {
        let mut ring = HudlessRing::new();
        let mut leases = Vec::new();
        for id in 0..HUD_RING as u64 {
            leases.push(ring.acquire([1920, 1080], 28, id, HUD_RING, alloc_with(10)).unwrap());
        }
        assert!(ring.acquire([1920, 1080], 28, 0, HUD_RING, alloc_with(10)).is_none());

        let freed = leases.remove(2).texture;
        let reused = ring.acquire([1920, 1080], 28, 0, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(reused.texture, freed);
    }

    #[test]
    fn resize_replaces_ring_safely_while_old_leases_remain_valid() {
        let mut ring = HudlessRing::new();
        let old = ring.acquire([1920, 1080], 28, 0, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(old.texture, 10);

        let new_copy = ring.acquire([2560, 1440], 28, 0, HUD_RING, alloc_with(100)).unwrap();
        assert_eq!(new_copy.texture, 100);
        assert_eq!(old.texture, 10);

        drop(old);
        let next = ring.acquire([2560, 1440], 28, 0, HUD_RING, alloc_with(100)).unwrap();
        assert_eq!(next.texture, 101);
    }

    #[test]
    fn presented_discards_extra_submitted_copies_for_same_target() {
        let mut ring = HudlessRing::new();
        let first = ring.acquire([1920, 1080], 28, 0, HUD_RING, alloc_with(10)).unwrap();
        let second = ring.acquire([1920, 1080], 28, 1, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!((first.texture, second.texture), (10, 11));

        ring.record_pending(1, 0xA, first);
        ring.record_pending(2, 0xA, second);
        ring.submitted(1);
        ring.submitted(2);

        let kept = ring.presented(0xA, true).unwrap();
        assert_eq!(kept.texture, 10);

        // Texture 11, let go of, is free again; 10 stays held by `kept`.
        let next = ring.acquire([1920, 1080], 28, 0, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(next.texture, 11);
    }

    #[test]
    fn cancelling_abandoned_pending_copies_frees_ring_slots() {
        let mut ring = HudlessRing::new();
        for id in 1..=HUD_RING as u64 {
            let copy = ring.acquire([1920, 1080], 28, id, HUD_RING, alloc_with(10)).unwrap();
            ring.record_pending(id, 0xA, copy);
        }
        assert!(ring.acquire([1920, 1080], 28, 99, HUD_RING, alloc_with(10)).is_none());

        ring.cancel(2);
        let recovered = ring.acquire([1920, 1080], 28, 100, HUD_RING, alloc_with(10)).unwrap();
        assert_eq!(recovered.texture, 12);
    }
}
