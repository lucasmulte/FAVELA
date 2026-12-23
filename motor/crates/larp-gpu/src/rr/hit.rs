//! FAVELA (`LARP_RR_HIT_SOURCE`, off): the specular hit distance Ray
//! Reconstruction is given, copied into a texture of ours where the title's
//! passes read it, in place of the address noted until now.
//!
//! What was handed over so far (`surface`, table 1 dword 56 of the spatial
//! filter `63381c3250b287fa`) is no hit distance: it is the surface's linear
//! depth, written by the pre-pass `7168dd781ca7efb9` ahead of every ray; and
//! only its address was kept, of a texture the title releases before the
//! frame ends and takes again with a discard. Both were found by
//! skuza-oss/vodka issue 4000 and PR 4029 (GPL-3.0). Ours over them:
//! - `rays`: the filter's own input, table 1 dword 16 of it (and of its other
//!   variant `ff6fdf23ce0b9048`): the rays' raw length in red, exactly of the
//!   traced size, negative where a ray met nothing or none was sent;
//! - `resolve`: vodka's source, table 1 dword 16 of the temporal resolve
//!   `71883e40620a567a` (the filter's output). Its sign is a flag, not a
//!   distance (the resolve takes the modulus, and so do we), and only the
//!   traced corner of it is written. vodka reads the traced size from the
//!   constants on the CPU; on this engine the card fills those, so it is the
//!   size of the resolve's table 1 dword 48, a texture of the traced size.
//!
//! The copy is recorded ahead of the dispatch that reads the texture, where
//! the title holds it readable. A copy is handed out once ([`take`]), and
//! its texture is written again only once no list holds it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, LAYOUT_SHADER_RESOURCE, WHOLE};
use crate::host::HostList;

/// The distance of a ray that met nothing, and the most one is given: the
/// title's filter's own (`0x461c4000`).
pub(super) const FAR: f32 = 10_000.0;
/// The most textures of ours at once; past it a frame goes without.
const MOST: usize = 8;

/// Where the specular hit distance comes from (`LARP_RR_HIT_SOURCE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Source {
    /// The surface's depth by its address, as ever (the default).
    #[default]
    Surface,
    /// The rays' raw lengths, the spatial filter's input.
    Rays,
    /// The spatial filter's output, as vodka PR 4029 takes it.
    Resolve,
}

impl Source {
    fn of(word: Option<&str>) -> Result<Source, String> {
        match word.map(|w| w.trim().to_ascii_lowercase()).as_deref() {
            None | Some("" | "surface") => Ok(Source::Surface),
            Some("rays") => Ok(Source::Rays),
            Some("resolve") => Ok(Source::Resolve),
            Some(other) => Err(other.to_owned()),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Source::Surface => "surface",
            Source::Rays => "rays",
            Source::Resolve => "resolve",
        }
    }

    /// Where a compute dispatch of program `hash` reads this source's
    /// texture: the dwords of table 1 of the texture, and of the one whose
    /// size is the traced one (none: the texture's own size is).
    pub(crate) fn read_by(self, hash: &str) -> Option<(u32, Option<u32>)> {
        let is = |h: &str| hash.eq_ignore_ascii_case(h);
        match self {
            Source::Rays if is("63381c3250b287fa") || is("ff6fdf23ce0b9048") => Some((16, None)),
            Source::Resolve if is("71883e40620a567a") => Some((16, Some(48))),
            _ => None,
        }
    }
}

/// The run's source; read once.
pub(crate) fn source() -> Source {
    static SOURCE: OnceLock<Source> = OnceLock::new();
    *SOURCE.get_or_init(|| match Source::of(std::env::var("LARP_RR_HIT_SOURCE").ok().as_deref()) {
        Ok(Source::Surface) => Source::Surface,
        Ok(on) => {
            tracing::info!(
                target: "larp_gpu::host",
                "Ray Reconstruction: the specular hit distance is to be copied from `{}` (LARP_RR_HIT_SOURCE)",
                on.name()
            );
            on
        }
        Err(word) => {
            tracing::warn!(
                target: "larp_gpu::host",
                "LARP_RR_HIT_SOURCE: `{word}` is not surface, rays or resolve; surface, as without it"
            );
            Source::Surface
        }
    })
}

/// The typed format a texture of format `own` is copied as, if it is one of
/// the two the title keeps these distances in (R16G16, R16G16B16A16 floats).
fn typed(own: u32) -> Option<DXGI_FORMAT> {
    match own {
        33 | 34 => Some(DXGI_FORMAT_R16G16_FLOAT),
        9 | 10 => Some(DXGI_FORMAT_R16G16B16A16_FLOAT),
        _ => None,
    }
}

/// The traced size, of a texture of size `whole`: its own, or that of the
/// texture `beside` it.
fn traced(whole: [u32; 2], beside: Option<[u32; 2]>) -> Option<[u32; 2]> {
    let size = beside.unwrap_or(whole);
    (size[0] > 0 && size[1] > 0 && size[0] <= whole[0] && size[1] <= whole[1]).then_some(size)
}

/// A texture of ours with a frame's distances; a list that names it holds it.
struct Texture {
    texture: ID3D12Resource,
}
// SAFETY: a D3D12 resource is free-threaded.
unsafe impl Send for Texture {}
// SAFETY: as above.
unsafe impl Sync for Texture {}

/// The textures copied into, all of one `shape`, and the last copy made.
struct Ring<T, S> {
    shape: Option<S>,
    made: Vec<Arc<T>>,
    last: Option<Copied<T>>,
}

struct Copied<T> {
    texture: Arc<T>,
    frame: u64,
    /// The list's number and the title texture: the filter's second variant
    /// in the same list reads what the first one did.
    key: (u64, usize),
    taken: bool,
}

impl<T, S: PartialEq> Ring<T, S> {
    const fn new() -> Ring<T, S> {
        Ring { shape: None, made: Vec::new(), last: None }
    }

    /// Whether the last copy was made of `key` at `frame`.
    fn has(&self, key: (u64, usize), frame: u64) -> bool {
        self.last.as_ref().is_some_and(|l| l.key == key && l.frame == frame)
    }

    /// A texture of `shape` nothing else holds, made by `make` if there is
    /// none; `Ok(None)` with [`MOST`] held. The last copy's is held by it.
    fn free<E>(&mut self, shape: S, make: impl FnOnce() -> Result<T, E>) -> Result<Option<Arc<T>>, E> {
        if self.shape.as_ref() != Some(&shape) {
            // (Lists that name the old ones hold them.)
            self.made.clear();
            self.last = None;
            self.shape = Some(shape);
        }
        if let Some(free) = self.made.iter().find(|t| Arc::strong_count(t) == 1) {
            // A list's release (after its run) before our next write.
            std::sync::atomic::fence(Acquire);
            return Ok(Some(free.clone()));
        }
        if self.made.len() >= MOST {
            return Ok(None);
        }
        let made = Arc::new(make()?);
        self.made.push(made.clone());
        Ok(Some(made))
    }

    /// The last copy, once, if it is of frame `now` or the one before (a
    /// present may be counted between the filter's recording and the
    /// upscaler's), and whether it is of `now`. A copy already handed out is
    /// another frame's: never given again.
    fn take(&mut self, now: u64) -> Option<(Arc<T>, bool)> {
        let last = self.last.as_mut().filter(|l| !l.taken && now.saturating_sub(l.frame) <= 1)?;
        last.taken = true;
        Some((last.texture.clone(), last.frame == now))
    }
}

static RING: Mutex<Ring<Texture, ([u32; 2], i32)>> = Mutex::new(Ring::new());
/// Upscaler dispatches given a copy of their frame, one counted at the frame
/// before, and none; and copies not made.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The last copy forgotten, unless it is of frame `keep`.
pub(super) fn reset(keep: Option<u64>) {
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    let _ = ring.last.take_if(|l| Some(l.frame) != keep);
}

/// The last copy forgotten, unless it is of frame `first` or later.
pub(super) fn keep_from(first: Option<u64>) {
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    let _ = ring.last.take_if(|l| first.is_none_or(|first| l.frame < first));
}

/// The textures let go (lists that name them hold them until they have run).
pub(super) fn release() {
    let gone = std::mem::replace(&mut *RING.lock().unwrap_or_else(|e| e.into_inner()), Ring::new());
    drop(gone);
}

/// Copies title texture `resource`, which the dispatch about to be recorded
/// into `list` reads, as the distances of frame `frame`; `sized` is a texture
/// of the traced size where `resource` may be larger than it.
pub(super) fn seen(list: &HostList, resource: usize, sized: Option<usize>, frame: u64) {
    if let Err(why) = copy(list, resource, sized, frame) {
        COUNTS[3].fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                target: "larp_gpu::host",
                "Ray Reconstruction: the specular hit distance was not copied: {why} (said once)"
            );
        }
    }
}

fn copy(list: &HostList, resource: usize, sized: Option<usize>, frame: u64) -> Result<(), String> {
    let key = (list.id(), resource);
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    if ring.has(key, frame) {
        return Ok(());
    }
    let host = crate::host::host().ok_or("no host device")?;
    let side = |at: usize| {
        crate::resource::host_side_ref(at as crate::object::This)
            .map(|(copy, _)| copy)
            .ok_or("a texture with no host copy")
    };
    let from = side(resource)?;
    // SAFETY: live textures: the dispatch at hand reads them.
    let desc = |t: &ID3D12Resource| unsafe { t.GetDesc() };
    let own = desc(&from.texture);
    if own.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || own.SampleDesc.Count != 1 || own.DepthOrArraySize != 1 {
        return Err("not a plain 2D texture".to_owned());
    }
    // (One of the layer's own rests in a legacy state, which `uses` below
    // would leave it in: no copy's read. The title's is never one.)
    if from.rest().is_some() {
        return Err("a texture of the layer's own".to_owned());
    }
    let format = typed(own.Format.0 as u32).ok_or_else(|| format!("a texture of format {}", own.Format.0))?;
    let whole = [own.Width as u32, own.Height];
    let beside = match sized {
        Some(at) => {
            let d = desc(&side(at)?.texture);
            Some([d.Width as u32, d.Height])
        }
        None => None,
    };
    let size = traced(whole, beside).ok_or_else(|| format!("{beside:?} traced in a texture of {whole:?}"))?;
    // The title reads the texture next: its layout holds a copy's read, but
    // where `LARP_KEEP_SRV_LAYOUT` keeps it apart. There the list itself must
    // have set it (none is guessed), and the title sets the rays' in an
    // earlier list: `rays` copies nothing with that switch on.
    let (there, back, _) = crate::barriers::bracket_in_list(list, from, ACCESS_COPY_SOURCE)
        .ok_or("its layout was set in another list (LARP_KEEP_SRV_LAYOUT)")?;
    let to = ring
        .free((size, format.0), || {
            super::convert::create_texture(&host.device, size, format).map(|texture| Texture { texture })
        })
        .map_err(|e| format!("no texture of ours: {e}"))?
        .ok_or_else(|| format!("{MOST} of ours are still held by lists"))?;

    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    list.uses(resource as crate::object::This, from, NON_PIXEL_SHADER_RESOURCE);
    crate::barriers::flush_held(list);
    crate::cardzones::own(list, "layer: Ray Reconstruction hit distance copy (ours)");
    let [ours_to, ours_back] =
        crate::barriers::around(&to.texture, WHOLE, LAYOUT_SHADER_RESOURCE, ACCESS_COPY_DEST);
    let into: Vec<_> = there.into_iter().chain([ours_to]).collect();
    let out: Vec<_> = back.into_iter().chain([ours_back]).collect();
    let part = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let corner = D3D12_BOX { left: 0, top: 0, front: 0, right: size[0], bottom: size[1], back: 1 };
    crate::barriers::record_textures(&list.list, &into);
    // SAFETY: an open list outside a render pass (a dispatch follows), live
    // textures of one format family in the layouts just set, the box in both.
    unsafe {
        list.list.CopyTextureRegion(&part(&to.texture), 0, 0, 0, &part(&from.texture), Some(&corner));
    }
    crate::barriers::record_textures(&list.list, &out);
    list.hold(Box::new(to.clone()));
    ring.last = Some(Copied { texture: to, frame, key, taken: false });
    drop(ring);

    type Shape = ([u32; 2], i32);
    static SAID: Mutex<(Option<Shape>, u32)> = Mutex::new((None, 0));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.0 != Some((size, format.0)) && said.1 < 8 {
        *said = (Some((size, format.0)), said.1 + 1);
        tracing::info!(
            target: "larp_gpu::host",
            frame,
            "Ray Reconstruction: the specular hit distance copied from `{}`: {}x{} traced, of a texture of {}x{} \
             format {} (LARP_RR_HIT_SOURCE; said when it changes, 8 times at most)",
            source().name(),
            size[0],
            size[1],
            whole[0],
            whole[1],
            own.Format.0
        );
    }
    Ok(())
}

/// A copy taken for one upscaler dispatch, and whether it is of its frame.
pub(super) struct Taken(Option<(Arc<Texture>, bool)>);

/// The copy for the upscaler dispatch at frame `now`. Asked at each one, also
/// where Super Resolution is then to run it: a copy left there would be the
/// next frame's, whose own passes may not have run.
pub(super) fn take(now: u64) -> Taken {
    Taken(RING.lock().unwrap_or_else(|e| e.into_inner()).take(now))
}

/// The distances `taken` for the upscaler dispatch on `list`, held by the
/// list; none: the guide is not given (never an older one in its place).
pub(super) fn given(list: &HostList, taken: Taken) -> Option<ID3D12Resource> {
    let got = taken.0;
    COUNTS[got.as_ref().map_or(2, |(_, same)| usize::from(!same))].fetch_add(1, Relaxed);
    let [same, before, none, failed] = [0, 1, 2, 3].map(|i: usize| COUNTS[i].load(Relaxed));
    let total = same + before + none;
    if total == 300 || total.is_multiple_of(18_000) {
        tracing::info!(
            target: "larp_gpu::host",
            this_frames = same,
            counted_a_frame_before = before,
            without = none,
            copies_not_made = failed,
            "Ray Reconstruction: the specular hit distances given from `{}` (said at 300 frames, then every 18000)",
            source().name()
        );
    }
    let (held, _) = got?;
    let texture = held.texture.clone();
    list.hold(Box::new(held));
    Some(texture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_is_the_surface_unless_asked() {
        for word in [None, Some(""), Some(" Surface ")] {
            assert_eq!(Source::of(word), Ok(Source::Surface));
        }
        assert_eq!(Source::of(Some("Rays")), Ok(Source::Rays));
        assert_eq!(Source::of(Some("resolve")), Ok(Source::Resolve));
        assert!(Source::of(Some("1")).is_err());
    }

    #[test]
    fn each_source_is_read_at_its_own_programs() {
        let programs = ["63381c3250b287fa", "FF6FDF23CE0B9048", "71883e40620a567a", "7168dd781ca7efb9"];
        assert_eq!(programs.map(|p| Source::Surface.read_by(p)), [None; 4]);
        assert_eq!(programs.map(|p| Source::Rays.read_by(p)), [Some((16, None)), Some((16, None)), None, None]);
        assert_eq!(programs.map(|p| Source::Resolve.read_by(p)), [None, None, Some((16, Some(48))), None]);
    }

    #[test]
    fn the_traced_size_is_half_at_high_and_whole_at_ultra() {
        let (half, whole) = ([1112, 624], [2224, 1248]);
        // The rays' texture is of the traced size itself.
        assert_eq!((traced(half, None), traced(whole, None)), (Some(half), Some(whole)));
        // The filter's output is whole at both: only its corner is traced at High.
        assert_eq!((traced(whole, Some(half)), traced(whole, Some(whole))), (Some(half), Some(whole)));
        assert_eq!((traced(half, Some(whole)), traced(whole, Some([0, 624]))), (None, None));
    }

    #[test]
    fn only_the_two_float_families_are_copied() {
        assert_eq!([33, 34].map(typed), [Some(DXGI_FORMAT_R16G16_FLOAT); 2]);
        assert_eq!([9, 10].map(typed), [Some(DXGI_FORMAT_R16G16B16A16_FLOAT); 2]);
        assert_eq!([0, 35, 41, 42, 54, 87].map(typed), [None; 6]);
    }

    fn copied(ring: &mut Ring<u32, u32>, frame: u64, key: (u64, usize)) -> Arc<u32> {
        let texture = ring.free(1, || Ok::<_, ()>(0)).unwrap().unwrap();
        ring.last = Some(Copied { texture: texture.clone(), frame, key, taken: false });
        texture
    }

    #[test]
    fn a_copy_is_given_once_and_never_an_old_one() {
        let mut ring = Ring::new();
        assert!(ring.take(5).is_none());
        drop(copied(&mut ring, 5, (1, 7)));
        assert!(ring.has((1, 7), 5), "the second variant in the list copies nothing");
        assert!(!ring.has((2, 7), 5) && !ring.has((1, 8), 5) && !ring.has((1, 7), 6));
        assert!(ring.take(5).unwrap().1);
        // The next frame's filter did not run: no guide, not the last one's.
        assert!(ring.take(5).is_none() && ring.take(6).is_none());
        // A present counted between the filter and the upscaler.
        drop(copied(&mut ring, 6, (2, 7)));
        assert!(!ring.take(7).unwrap().1);
        drop(copied(&mut ring, 7, (3, 7)));
        assert!(ring.take(9).is_none(), "two frames old");
    }

    #[test]
    fn a_texture_is_written_again_only_once_no_list_holds_it() {
        let mut ring = Ring::new();
        let lists: Vec<_> = (0..MOST as u64).map(|i| copied(&mut ring, i, (i, 7))).collect();
        assert_eq!(ring.made.len(), MOST);
        for (i, a) in lists.iter().enumerate() {
            assert!(lists[..i].iter().all(|b| !Arc::ptr_eq(a, b)), "two frames in flight share no texture");
        }
        assert!(ring.free(1, || Ok::<_, ()>(0)).unwrap().is_none(), "all held: the frame goes without");
        drop(lists);
        // (The last copy's texture is held by it, whatever the lists do.)
        let last = Arc::as_ptr(&ring.last.as_ref().unwrap().texture);
        let free = ring.free(1, || Err(())).unwrap().unwrap();
        assert!(Arc::as_ptr(&free) != last);
        drop(free);
        // Another size: none of the old ones, nor the copy in one of them.
        assert_eq!(*ring.free(2, || Ok::<_, ()>(9)).unwrap().unwrap(), 9);
        assert!(ring.made.len() == 1 && ring.last.is_none());
    }
}
