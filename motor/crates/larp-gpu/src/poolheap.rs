//! The title's alias pool on the host: its resources' host copies share
//! memory where the title has them share physical pages.
//!
//! The title's render targets, the other textures its passes write and its
//! pass-lifetime buffers lie in one reservation, the alias pool, whose
//! address pages show few physical pages: resources whose passes do not
//! overlap are given the same pages.
//! A drive as a Series S had 1,739 MiB of addresses over 360 MiB of pages.
//! A host copy of memory of its own for each resource holds what the
//! addresses come to, not what the pages do: 1,072 MiB for the 530
//! resources used in one run, 1,645 for all 644.
//!
//! Here the pool's resources are placed in one heap, and two of them
//! overlap in it only if the title has them share a physical page. That
//! restriction is what makes the title's own records enough: the title
//! takes a resource into use by a barrier from the undefined layout, with
//! the discard flag or a clear behind it for a texture, and at that barrier
//! puts every resource that shares a page with it back to undefined
//! (`crate::barriers` passes them unchanged), which is what D3D12 asks of
//! resources that share memory. Two resources the title does not have
//! share get no such barriers between them, however far apart their passes
//! are, so they never overlap here. The title's pages cannot be followed
//! page by page: it gives a resource pages that are not next to each
//! other, and a placed resource is one range of its heap. So the layer
//! packs them itself under the restriction, which came to 387 MiB for
//! those 530 resources and 476 for the 644.
//!
//! **The members** are the title's objects at addresses in the pool
//! ([`member`], at `crate::resource` `create_at_address`; [`gone`] at their
//! end). The title places the pool and creates every object of it before
//! any is used, at start-up and again at a frame reset, where it frees the
//! reservation and takes a new one.
//!
//! **The layout** of a reservation is made at the first host copy asked
//! for in it ([`texture`], [`buffer`]): each member's size and alignment
//! from the device, the physical pages under it from `larp_hle`
//! (`crate::regions::pool_pages`), the members packed largest first at the
//! lowest offset where everything they would overlap shares a page with
//! them, and a heap of what that comes to. A host whose heaps hold one kind
//! of resource gets a heap for targets, one for other textures and one for
//! buffers. A member made after the layout, or whose description is not
//! the one laid out, gets memory of its own as before (counted).
//!
//! A placed resource holds its heap (private data), so a layout whose
//! reservation the title freed is dropped here and its heap goes with the
//! last resource in it.
//!
//! Sharing is for a card that has no room for a host copy each
//! (`crate::cardmem::share_pool`); with room, nothing here is used.
//!
//! Lock order: [`STATE`] is taken under a texture's own lock
//! (`crate::resource` `hosted`); a buffer's copy asks for its place with no
//! lock of `crate::shadow`'s held. Under it only the reservations' lock
//! (`crate::regions`) is taken, and `larp_hle`'s table of pages is
//! asked without waiting for it. A place is fixed per member and nothing
//! is reserved by asking: a copy made and let go unused (another thread's
//! was stored first) leaves nothing behind.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS, D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_FLAGS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_HEAP_TIER_2, ID3D12Heap,
    ID3D12Resource,
};

const PAGE: usize = 64 << 10;

/// A title object at an address of the pool.
struct Member {
    /// The object (several may be made at one address; the last is the
    /// member).
    object: usize,
    /// The end of its title memory.
    end: usize,
    /// Its host copy's description (a buffer's: its bytes on 64 KiB), and
    /// the formats a texture's host copy is made castable to
    /// (`crate::formatviews::casts_for`).
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
}

/// Where a member's host copy lies.
struct Place {
    heap: usize,
    offset: u64,
    desc: D3D12_RESOURCE_DESC,
}

/// A reservation's layout.
struct Layout {
    range: (usize, usize),
    /// Which placement of the pool it is of
    /// (`crate::regions::pool_placements`).
    placement: u64,
    heaps: Vec<ID3D12Heap>,
    places: HashMap<usize, Place>,
}

#[derive(Default)]
struct State {
    /// By address.
    members: BTreeMap<usize, Member>,
    layouts: Vec<Layout>,
    /// Reservations (with their placement) no heap could be made for, or
    /// that need not share (`Why::Room`): not tried again.
    refused: Vec<(usize, usize, u64)>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// Since the start.
const LAID_OUT: usize = 0;
const PLACED_TEXTURES: usize = 1;
const PLACED_BUFFERS: usize = 2;
/// A host copy asked for at a pool address that the layout does not have
/// (made after it), and one whose description is not the one laid out.
const LATE: usize = 3;
const UNLIKE: usize = 4;
/// The pages could not be asked without waiting; a heap was refused; a
/// placement was refused (the caller then makes the copy on its own).
const BUSY: usize = 5;
const NO_HEAP: usize = 6;
const REFUSED: usize = 7;
const COUNTS: usize = 8;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Of the layout made last: members, the bytes of a host copy each, the
/// heaps' bytes.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The title made `object`, of host description `desc`, at `[address,
/// end)` (a buffer's: its bytes on 64 KiB): a member, if the address is in
/// the pool.
/// `casts`: the formats a texture's host copy is made castable to.
pub(crate) fn member(object: usize, address: usize, end: usize, desc: D3D12_RESOURCE_DESC, casts: Box<[u32]>) {
    if crate::regions::pool_range_of(address).is_none() {
        return;
    }
    state().get_or_insert_with(State::default).members.insert(address, Member { object, end, desc, casts });
}

/// `object` at `address` ended.
pub(crate) fn gone(object: usize, address: usize) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    if s.members.get(&address).is_some_and(|m| m.object == object) {
        s.members.remove(&address);
    }
}

/// Where the host copy of the texture at `address`, of host description
/// `desc`, is placed: the heap and the offset. `None`: it is made with
/// memory of its own.
pub(crate) fn texture(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, desc);
    if found.is_some() {
        COUNT[PLACED_TEXTURES].fetch_add(1, Relaxed);
    }
    found
}

/// As [`texture`], for the host copy of the buffer at `address` of `size`
/// bytes (on 64 KiB).
pub(crate) fn buffer(address: usize, size: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, &buffer_desc(size));
    if found.is_some() {
        COUNT[PLACED_BUFFERS].fetch_add(1, Relaxed);
    }
    found
}

/// A placement the host refused: the caller made the copy on its own.
pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Relaxed);
}

/// `resource`, placed in `heap`, holds it until the host destroys it.
/// `false` where it cannot be made to (said once): the caller lets the
/// resource go and makes the copy on its own.
pub(crate) fn hold(resource: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    // {8E0B2F64-6C1D-4E57-9A33-51D0C7A4E2B9}
    const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x8e0b2f64_6c1d_4e57_9a33_51d0c7a4e2b9);
    // SAFETY: a plain call on a live object; the host takes a reference of
    // its own to the heap and releases it when it destroys the resource.
    match unsafe { resource.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => true,
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(error = %e, "alias pool: a resource placed in its heap could not be made to hold the heap: made on its own (said once)"));
            false
        }
    }
}

/// The description of a host buffer of `size` bytes, as
/// `Host::uav_buffer_from` makes it.
pub(crate) fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

fn same(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    (a.Dimension, a.Width, a.Height, a.DepthOrArraySize, a.MipLevels, a.Format, a.SampleDesc.Count, a.SampleDesc.Quality, a.Flags)
        == (b.Dimension, b.Width, b.Height, b.DepthOrArraySize, b.MipLevels, b.Format, b.SampleDesc.Count, b.SampleDesc.Quality, b.Flags)
}

fn place(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let range = crate::regions::pool_range_of(address)?;
    // (Asked before the lock: it may look at the card's figures.)
    let over = crate::cardmem::share_pool()?;
    let room = crate::cardmem::overlap_room();
    let placement = crate::regions::pool_placements();
    let mut g = state();
    let s = g.as_mut()?;
    if !s.layouts.iter().any(|l| l.range == range && l.placement == placement) {
        // The layouts of placements before this one go, and of reservations
        // the title freed: their heaps stay with what is still placed in
        // them.
        let live = crate::regions::pool_ranges();
        s.layouts.retain(|l| l.placement == placement && live.contains(&l.range));
        s.refused.retain(|r| r.2 == placement && live.contains(&(r.0, r.1)));
        if s.refused.contains(&(range.0, range.1, placement)) {
            return None;
        }
        match lay_out(&s.members, range, placement, over, room) {
            Ok(layout) => s.layouts.push(layout),
            Err(Why::Busy) => {
                COUNT[BUSY].fetch_add(1, Relaxed);
                return None;
            }
            Err(Why::NoHeap) => {
                COUNT[NO_HEAP].fetch_add(1, Relaxed);
                s.refused.push((range.0, range.1, placement));
                return None;
            }
            Err(Why::Room) => {
                s.refused.push((range.0, range.1, placement));
                return None;
            }
        }
    }
    let layout = s.layouts.iter().find(|l| l.range == range && l.placement == placement)?;
    let Some(place) = layout.places.get(&address) else {
        COUNT[LATE].fetch_add(1, Relaxed);
        return None;
    };
    if !same(&place.desc, desc) {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    }
    Some((layout.heaps[place.heap].clone(), place.offset))
}

enum Why {
    Busy,
    NoHeap,
    /// The card has room for a host copy each (`crate::cardmem::share_pool`).
    Room,
}

/// Which heap a resource of `desc` goes in on a host whose heaps hold one
/// kind: targets, other textures, buffers.
fn kind(desc: &D3D12_RESOURCE_DESC) -> usize {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        2
    } else if (desc.Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)).0 != 0 {
        0
    } else {
        1
    }
}

/// `LARP_ALIAS_OVERLAP_LIMIT` (FAVELA, port of larp-more-better v0.8.1 82a3657a, GPL-3.0; since
/// 22/12 by itself where it takes no more than `crate::cardmem::overlap_room` more memory,
/// UNTESTED: only a card short of memory shares the pool; `1` whatever it takes, `0` never): two
/// members overlap in the heap by no more than what they share of the title's
/// memory ([`allowed_overlap`]). Two that share one page of many are placed over each other
/// whole without it, and the one writes over bytes of the other the title still reads.
fn overlap_limit() -> Option<bool> {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| larp_core::switch::asked("LARP_ALIAS_OVERLAP_LIMIT"))
}

/// Whether heaps of `limited` bytes, with the overlap's limit or in several, are taken where one
/// of `plain` would do: as `asked`, else by the room there is.
fn limit_taken(asked: Option<bool>, plain: u64, limited: u64, room: u64) -> bool {
    asked.unwrap_or(limited <= plain.saturating_add(room))
}

/// A part of a member on a physical page: the page, and from and to where in it.
type Span = ([usize; 2], usize, usize);

/// The bytes each two members have in common, by the parts of pages they lie on.
fn common_bytes(spans: &[Vec<Span>]) -> Vec<Vec<u64>> {
    let mut on_page: HashMap<[usize; 2], Vec<(usize, usize, usize)>> = HashMap::new();
    for (i, its) in spans.iter().enumerate() {
        for &(page, from, to) in its {
            on_page.entry(page).or_default().push((i, from, to));
        }
    }
    let mut common = vec![vec![0u64; spans.len()]; spans.len()];
    for there in on_page.values() {
        for &(i, a, b) in there {
            for &(j, c, d) in there {
                if i != j {
                    common[i][j] += b.min(d).saturating_sub(a.max(c)) as u64;
                }
            }
        }
    }
    common
}

/// The most two members with `common` bytes of the title's memory in common may overlap here,
/// where each has its own bytes there and its own size here: the smaller of the two shares.
fn allowed_overlap(common: u64, a: (u64, u64), b: (u64, u64)) -> u64 {
    let of = |(bytes, size): (u64, u64)| (u128::from(common.min(bytes)) * u128::from(size) / u128::from(bytes.max(1))) as u64;
    of(a).min(of(b))
}

/// The lowest of `ends`, at `alignment`, where `size` bytes overlap each placed (`from`, `to`,
/// which) by as much as `may` says of it and the bytes of the overlap.
fn lowest(there: &[(u64, u64, usize)], ends: &[u64], size: u64, alignment: u64, may: impl Fn(usize, u64) -> bool) -> u64 {
    ends.iter()
        .map(|&end| end.next_multiple_of(alignment))
        .find(|&at| {
            there.iter().all(|&(from, to, j)| {
                let over = to.min(at + size).saturating_sub(from.max(at));
                over == 0 || may(j, over)
            })
        })
        .unwrap_or(0)
}

/// `LARP_ALIAS_HEAP_MAX_MB` (by itself [`HEAP_MOST_MB`], UNTESTED on a card this small; `0`, one
/// heap of any size as before): the most bytes of one heap of the pool. On a card whose memory is
/// in pieces the system takes a heap of several GB, says nothing, and keeps it in the PC's memory.
/// The idea and the switch are from VGLALALA/vodka-rdna `c020da70`, GPL-3.0; written here anew.
/// Members in two heaps share nothing, so by itself it is done only where it has room
/// (`crate::cardmem::overlap_room`). With whether it was asked for by hand.
fn heap_most() -> (u64, bool) {
    static MOST: std::sync::OnceLock<(u64, bool)> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| {
        let value = std::env::var("LARP_ALIAS_HEAP_MAX_MB").ok();
        let by_hand = value.as_deref().is_some_and(|v| v.trim().parse::<u64>().is_ok());
        (most_of(value.as_deref(), larp_core::switch::pc_rules()), by_hand)
    })
}

/// The most MB of a heap of the pool where nothing was asked ([`heap_most`]).
const HEAP_MOST_MB: u64 = 512;

fn most_of(value: Option<&str>, rules: bool) -> u64 {
    let by_itself = if rules { HEAP_MOST_MB } else { 0 };
    value.map(str::trim).filter(|v| !v.is_empty()).map_or(by_itself, |v| v.parse().unwrap_or(by_itself)).min(1 << 20) << 20
}

/// A heap being laid out: the kind of its resources ([`kind`]; 0 where a heap holds any), what
/// lies in it (`from`, `to`, which) and the ends of those, with 0.
struct Bin {
    kind: usize,
    there: Vec<(u64, u64, usize)>,
    ends: Vec<u64>,
}

/// Which of `bins` takes `size` bytes of `kind`, and where: the one that grows least by it, then
/// the first; none where each would pass `most` (0: no limit). With no limit, the only one.
fn bin_for(bins: &[Bin], kind: usize, size: u64, alignment: u64, most: u64, may: impl Fn(usize, u64) -> bool) -> Option<(usize, u64)> {
    bins.iter()
        .enumerate()
        .filter(|(_, b)| b.kind == kind)
        .filter_map(|(n, b)| {
            let at = lowest(&b.there, &b.ends, size, alignment, &may);
            let top = b.ends.last().copied().unwrap_or(0);
            (most == 0 || at + size <= most).then(|| ((at + size).saturating_sub(top), n, at))
        })
        .min()
        .map(|(_, n, at)| (n, at))
}

/// Lays `items` (size, alignment, [`Bin::kind`]) out in the order `order`, each at the lowest
/// offset (0, or the end of one placed) where `may` lets it overlap all it would (it, the other,
/// the bytes): the heaps, and for each item its heap and offset.
fn pack(items: &[(u64, u64, usize)], order: &[usize], most: u64, may: impl Fn(usize, usize, u64) -> bool) -> (Vec<Bin>, Vec<(usize, u64)>) {
    let mut bins: Vec<Bin> = Vec::new();
    let mut offsets = vec![(0usize, 0u64); items.len()];
    for &i in order {
        let (size, alignment, kind) = items[i];
        let found = bin_for(&bins, kind, size, alignment, most, |j, over| may(i, j, over));
        let (n, at) = found.unwrap_or_else(|| {
            bins.push(Bin { kind, there: Vec::new(), ends: vec![0] });
            (bins.len() - 1, 0)
        });
        offsets[i] = (n, at);
        let bin = &mut bins[n];
        let end = at + size;
        bin.there.push((at, end, i));
        if let Err(spot) = bin.ends.binary_search(&end) {
            bin.ends.insert(spot, end);
        }
    }
    (bins, offsets)
}

/// The bytes of heaps laid out by [`pack`].
fn bytes_of(bins: &[Bin]) -> u64 {
    bins.iter().map(|b| b.ends.last().copied().unwrap_or(0)).sum()
}

/// The layout of reservation `range`, the pool's `placement`th, for
/// `members` (module comment), if they come to more than `over` bytes with
/// memory of their own each; `room`, the bytes more it may take by itself for a limited overlap
/// and for several heaps.
fn lay_out(members: &BTreeMap<usize, Member>, range: (usize, usize), placement: u64, over: u64, room: u64) -> Result<Layout, Why> {
    let host = crate::host::host().ok_or(Why::NoHeap)?;
    let pages = crate::regions::pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    // (The pages come in address order.)
    let under = |from: usize, to: usize| {
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        pages[first..].iter().take_while(move |p| p.0 < to).map(|p| p.1)
    };
    struct One {
        address: usize,
        desc: D3D12_RESOURCE_DESC,
        size: u64,
        alignment: u64,
        heap: usize,
        /// The title's bytes of it.
        bytes: u64,
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: a plain query into a structure of the size given.
    let one_heap = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            (&raw mut options).cast(),
            size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS>() as u32,
        )
    }
    .is_ok()
        && options.ResourceHeapTier.0 >= D3D12_RESOURCE_HEAP_TIER_2.0;
    let mut ones: Vec<One> = Vec::new();
    let mut by_page: HashMap<[usize; 2], Vec<usize>> = HashMap::new();
    for (&address, m) in members.range(range.0..range.1) {
        // One the title gave no pages has no memory of the pool's.
        let mut any = false;
        for page in under(address, m.end) {
            by_page.entry(page).or_default().push(ones.len());
            any = true;
        }
        if !any {
            continue;
        }
        let (size, alignment) = if m.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            (m.desc.Width.next_multiple_of(PAGE as u64), PAGE as u64)
        } else {
            // SAFETY: a plain query on a live device.
            let info = unsafe { host.device.GetResourceAllocationInfo(0, &[m.desc]) };
            if info.SizeInBytes == u64::MAX || info.Alignment == 0 {
                by_page.values_mut().for_each(|v| v.retain(|&i| i != ones.len()));
                continue;
            }
            // What it takes made castable, where the host says: no less
            // than that.
            let castable = castable_info(host, &m.desc, &m.casts);
            (
                info.SizeInBytes.max(castable.map_or(0, |c| c.0)),
                info.Alignment.max(castable.map_or(0, |c| c.1)).max(PAGE as u64),
            )
        };
        ones.push(One { address, desc: m.desc, size, alignment, heap: if one_heap { 0 } else { kind(&m.desc) }, bytes: (m.end - address) as u64 });
    }
    let own: u64 = ones.iter().map(|o| o.size).sum();
    if over != 0 {
        // Decided once for the placement, before any host copy of it is made.
        let shares = own > over;
        tracing::info!(
            target: "larp_gpu::host",
            shares,
            "alias pool: {} members, {} MB with memory of their own each, shared from {} MB on (LARP_ALIAS_SHARE=need)",
            ones.len(),
            own >> 20,
            over >> 20
        );
        if !shares {
            return Err(Why::Room);
        }
        crate::cardmem::share_from_now();
    }
    let mut shares: Vec<Vec<bool>> = vec![vec![false; ones.len()]; ones.len()];
    for there in by_page.values() {
        for &i in there {
            for &j in there {
                shares[i][j] = i != j;
            }
        }
    }
    // (With `LARP_ALIAS_OVERLAP_LIMIT`: by no more than the two share.)
    let limit = overlap_limit();
    let common = (limit != Some(false)).then(|| {
        let spans: Vec<Vec<Span>> = ones
            .iter()
            .map(|one| {
                let (from, to) = (one.address, one.address + one.bytes as usize);
                let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
                pages[first..]
                    .iter()
                    .take_while(|p| p.0 < to)
                    .map(|&(at, page)| (page, from.max(at) - at, to.min(at + PAGE) - at))
                    .collect()
            })
            .collect();
        common_bytes(&spans)
    });
    // Largest first, each at the lowest offset (0, or the end of one
    // placed) where everything placed that it would overlap shares a page
    // with it. (Another heap once those there are would pass `heap_most`.)
    let mut order: Vec<usize> = (0..ones.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(ones[i].size), ones[i].address));
    let (most, most_by_hand) = heap_most();
    let items: Vec<(u64, u64, usize)> = ones.iter().map(|o| (o.size, o.alignment, o.heap)).collect();
    let lay = |most: u64, limited: bool| {
        pack(&items, &order, most, |i, j, over| {
            shares[i][j]
                && common.as_ref().filter(|_| limited).is_none_or(|c| {
                    over <= allowed_overlap(c[i][j], (ones[i].bytes, ones[i].size), (ones[j].bytes, ones[j].size))
                })
        })
    };
    // As the title's pages alone say, in one heap; then what the picture and the system want of
    // it, each while all of it together takes no more than `room` over that.
    let mut laid = lay(0, false);
    let plain = bytes_of(&laid.0);
    let (mut limited, mut limited_bytes, mut split, mut split_bytes) = (false, plain, false, plain);
    if common.is_some() {
        let other = lay(0, true);
        limited_bytes = bytes_of(&other.0);
        limited = limit_taken(limit, plain, limited_bytes, room);
        if limited {
            laid = other;
        }
    }
    if most != 0 {
        let other = lay(most, limited);
        split_bytes = bytes_of(&other.0);
        split = limit_taken(most_by_hand.then_some(true), plain, split_bytes, room);
        if split {
            laid = other;
        }
    }
    tracing::info!(
        target: "larp_gpu::host",
        limited,
        split,
        plain_mb = plain >> 20,
        limited_mb = limited_bytes >> 20,
        split_mb = split_bytes >> 20,
        room_mb = room >> 20,
        most_mb = most >> 20,
        "alias pool: members overlap by no more than they share (LARP_ALIAS_OVERLAP_LIMIT), in heaps of a most \
         (LARP_ALIAS_HEAP_MAX_MB), each where it has room; UNTESTED on a card this small"
    );
    let (bins, offsets) = laid;
    let flags: [D3D12_HEAP_FLAGS; 3] = if one_heap {
        [D3D12_HEAP_FLAG_NONE; 3]
    } else {
        [D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS]
    };
    let mut heaps: Vec<ID3D12Heap> = Vec::new();
    let mut held = 0u64;
    for (n, Bin { kind, there, .. }) in bins.iter().enumerate() {
        let top = there.iter().map(|p| p.1).max().unwrap_or(0).max(PAGE as u64).next_multiple_of(PAGE as u64);
        let alignment = there.iter().map(|p| ones[p.2].alignment).max().unwrap_or(PAGE as u64);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: top.next_multiple_of(alignment),
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: alignment,
            Flags: flags[*kind],
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(
                error = ?made.err(),
                bytes = desc.SizeInBytes,
                "alias pool: no heap for its host copies: each gets memory of its own"
            );
            return Err(Why::NoHeap);
        };
        crate::hostmem::heap(crate::hostmem::Pool::AliasPool, &heap);
        crate::host::name(&heap, || format!("the alias pool {:#x}+{:#x}, heap {n}", range.0, range.1 - range.0));
        keep_on_card(host, &heap);
        held += desc.SizeInBytes;
        heaps.push(heap);
    }
    COUNT[LAID_OUT].fetch_add(1, Relaxed);
    LAST[0].store(ones.len() as u64, Relaxed);
    LAST[1].store(own, Relaxed);
    LAST[2].store(held, Relaxed);
    tracing::debug!(
        "alias pool: {:#x}+{:#x} laid out on the host: {} members of {} with pages under them, {} MB with memory of its \
         own each, {} MB in {} heap(s), members overlapping only where the title has them share a page",
        range.0,
        range.1 - range.0,
        ones.len(),
        members.range(range.0..range.1).count(),
        own >> 20,
        held >> 20,
        heaps.len(),
    );
    let places = ones
        .iter()
        .enumerate()
        .map(|(i, o)| (o.address, Place { heap: offsets[i].0, offset: offsets[i].1, desc: o.desc }))
        .collect();
    Ok(Layout { range, placement, heaps, places })
}

/// FAVELA (22/12): a pool's heap is asked to be the last the system moves to
/// the PC's memory. It holds the title's render targets and depth in one piece
/// of about half a GB, which the system moves first when a new heap needs
/// room on a full card, and every frame then waits for the bus.
/// `LARP_RESIDENCY_ALIAS_POOL`: unset, on a card with less than
/// [`FIRST_UNDER`] of its own memory; `1`, on any; `0`, never. The idea and
/// the switch's name are from skuza-oss/vodka 0.9.0
/// (`crates/larp-gpu/src/poolheap.rs`, there on every card),
/// GPL-3.0-or-later; written from D3D12's documentation. Changes where
/// memory lies, no byte of it.
fn keep_on_card(host: &crate::host::Host, heap: &ID3D12Heap) {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESIDENCY_PRIORITY_HIGH, ID3D12Device1, ID3D12Pageable};
    use windows::core::Interface;
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        let asked = crate::vendor_profile::asked(std::env::var("LARP_RESIDENCY_ALIAS_POOL").ok().as_deref());
        let memory = host.adapter_memory();
        let on = kept(asked, memory, crate::cardcaps::is_shared_memory(&host.device));
        tracing::info!(
            target: "larp_gpu::host",
            on,
            card_mb = memory >> 20,
            "alias pool: its heaps the last the system moves to the PC's memory (LARP_RESIDENCY_ALIAS_POOL)"
        );
        on
    });
    if !on {
        return;
    }
    let asked = host.device.cast::<ID3D12Device1>().and_then(|device| {
        let objects = [Some(heap.cast::<ID3D12Pageable>()?)];
        let priorities = [D3D12_RESIDENCY_PRIORITY_HIGH];
        // SAFETY: one live object and its one priority, for the call.
        unsafe { device.SetResidencyPriority(1, objects.as_ptr(), priorities.as_ptr()) }
    });
    if let Err(e) = asked {
        tracing::info!(target: "larp_gpu::host", error = %e, "alias pool: the system refused the priority of a heap: as before");
    }
}

/// A card with less of its own memory than this keeps the pool's heaps first
/// ([`keep_on_card`]).
const FIRST_UNDER: u64 = 10 << 30;

/// [`keep_on_card`]'s rule: `memory` 0 is an unknown card; an integrated GPU's
/// memory is the PC's already.
fn kept(asked: Option<bool>, memory: u64, integrated: bool) -> bool {
    asked.unwrap_or(memory != 0 && memory < FIRST_UNDER && !integrated)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_pool_is_kept_on_small_cards_only() {
        const GB: u64 = 1 << 30;
        assert!(super::kept(None, 8 * GB, false));
        // 12 GB, the RTX 5090 Laptop, an unknown card, an integrated GPU.
        for (memory, integrated) in [(12 * GB, false), (24 * GB, false), (0, false), (8 * GB, true)] {
            assert!(!super::kept(None, memory, integrated), "{memory} {integrated}");
        }
        assert!(super::kept(Some(true), 24 * GB, false));
        assert!(!super::kept(Some(false), 8 * GB, false));
    }
}

/// The size and alignment of a texture of `desc` made castable to `casts`,
/// where there are any and the host has the call that says.
pub(crate) fn castable_info(host: &crate::host::Host, desc: &D3D12_RESOURCE_DESC, casts: &[u32]) -> Option<(u64, u64)> {
    use windows::Win32::Graphics::Direct3D12::{D3D12_MIP_REGION, D3D12_RESOURCE_DESC1, ID3D12Device12};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    use windows::core::Interface;
    if casts.is_empty() {
        return None;
    }
    let device: ID3D12Device12 = host.device.cast().ok()?;
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: desc.Dimension,
        Alignment: desc.Alignment,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: desc.DepthOrArraySize,
        MipLevels: desc.MipLevels,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Layout: desc.Layout,
        Flags: desc.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    let formats: Vec<DXGI_FORMAT> = casts.iter().map(|&f| DXGI_FORMAT(f as i32)).collect();
    let (count, list) = (formats.len() as u32, formats.as_ptr());
    // SAFETY: one description, its one list of `count` formats.
    let info = unsafe { device.GetResourceAllocationInfo3(0, 1, &desc1, Some(&count), Some(&list), None) };
    (info.SizeInBytes != u64::MAX && info.Alignment != 0).then_some((info.SizeInBytes, info.Alignment))
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let members = state().as_ref().map_or(0, |s| s.members.len());
    tracing::debug!(
        "memory of the alias pool, shared on the host (on: {}): {members} title objects in it now; layouts made {}, the last \
         of {} members, {} MB with memory of its own each, {} MB in its heaps; host copies placed in a heap since the start: \
         {} textures, {} buffers; made with memory of their own: {} not in the layout (made after it), {} of another \
         description than laid out, {} whose placement the host refused (each expected 0); layouts put off because the \
         pages' table was busy {}, heaps refused {}",
        u8::from(crate::cardmem::share_pool().is_some()),
        c[LAID_OUT],
        LAST[0].load(Relaxed),
        LAST[1].load(Relaxed) >> 20,
        LAST[2].load(Relaxed) >> 20,
        c[PLACED_TEXTURES],
        c[PLACED_BUFFERS],
        c[LATE],
        c[UNLIKE],
        c[REFUSED],
        c[BUSY],
        c[NO_HEAP],
    );
}

#[cfg(test)]
mod overlap_tests {
    use super::{Bin, HEAP_MOST_MB, PAGE, allowed_overlap, bin_for, bytes_of, common_bytes, limit_taken, lowest, most_of, pack};

    const P: u64 = PAGE as u64;

    #[test]
    fn the_most_of_a_heap_is_as_asked_or_the_pcs_rule() {
        for by_rule in [None, Some(""), Some("many")] {
            assert_eq!((most_of(by_rule, true), most_of(by_rule, false)), (HEAP_MOST_MB << 20, 0), "{by_rule:?}");
        }
        assert_eq!((most_of(Some("0"), true), most_of(Some(" 256 "), false)), (0, 256 << 20));
        // (No overflow of the shift.)
        assert_eq!(most_of(Some("18446744073709551615"), true), 1 << 40);
    }

    #[test]
    fn the_limit_is_taken_by_itself_only_where_it_has_room() {
        assert!(limit_taken(None, 400, 440, 40) && !limit_taken(None, 400, 441, 40));
        assert!(limit_taken(Some(true), 400, 4000, 40) && !limit_taken(Some(false), 400, 400, 40));
    }

    #[test]
    fn members_are_packed_over_each_other_and_split_by_the_most() {
        // Three of four pages: the first two may lie on each other, the third on neither.
        let items = [(4 * P, P, 0), (4 * P, P, 0), (4 * P, P, 0)];
        let may = |i: usize, j: usize, _: u64| i + j == 1;
        let (bins, at) = pack(&items, &[0, 1, 2], 0, may);
        assert_eq!((bins.len(), bytes_of(&bins), at), (1, 8 * P, vec![(0, 0), (0, 0), (0, 4 * P)]));
        let (bins, at) = pack(&items, &[0, 1, 2], 6 * P, may);
        assert_eq!((bins.len(), bytes_of(&bins), at), (2, 8 * P, vec![(0, 0), (0, 0), (1, 0)]));
    }

    #[test]
    fn a_heap_that_would_pass_the_most_leaves_the_member_to_another() {
        let bin = |kind, there: &[(u64, u64, usize)]| Bin {
            kind,
            there: there.to_vec(),
            ends: std::iter::once(0).chain(there.iter().map(|t| t.1)).collect(),
        };
        let bins = [bin(0, &[(0, 6 * P, 0)]), bin(1, &[]), bin(0, &[(0, 2 * P, 1)])];
        // No limit: every one of its kind takes it, and as all grow alike the first does.
        assert_eq!(bin_for(&bins, 0, 4 * P, P, 0, |_, _| false), Some((0, 6 * P)));
        // The first would pass eight pages; the second of its kind has room.
        assert_eq!(bin_for(&bins, 0, 4 * P, P, 8 * P, |_, _| false), Some((2, 2 * P)));
        // Over what it may share a heap grows by nothing.
        assert_eq!(bin_for(&bins, 0, 4 * P, P, 8 * P, |j, _| j == 0), Some((0, 0)));
        // None has room: another heap, for a member larger than the most too.
        assert_eq!(bin_for(&bins, 0, 7 * P, P, 8 * P, |_, _| false), None);
        assert_eq!(bin_for(&bins, 0, 9 * P, P, 8 * P, |_, _| true), None);
        assert_eq!(bin_for(&bins, 2, P, P, 0, |_, _| true), None);
    }

    /// Two members of four pages that share one of them: over each other whole by the pages
    /// alone, by one page with the limit.
    #[test]
    fn members_overlap_by_no_more_than_they_share() {
        let page = |n: usize| ([n, 0], 0, PAGE);
        let spans = [vec![page(0), page(1), page(2), page(3)], vec![page(3), page(4), page(5), page(6)], vec![page(9)]];
        let common = common_bytes(&spans);
        assert_eq!((common[0][1], common[1][0], common[0][2], common[0][0]), (P, P, 0, 0));
        let there = [(0, 4 * P, 0)];
        // (The second's ends: the start, and the end of the first; one more a page before it.)
        let ends = [0, 3 * P, 4 * P];
        assert_eq!(lowest(&there, &ends, 4 * P, P, |_, _| true), 0);
        let most = allowed_overlap(common[0][1], (4 * P, 4 * P), (4 * P, 4 * P));
        assert_eq!(lowest(&there, &ends, 4 * P, P, |_, over| over <= most), 3 * P);
        assert_eq!(lowest(&there, &ends, P, P, |_, _| false), 4 * P);
    }

    #[test]
    fn a_page_two_members_lie_on_without_a_byte_in_common_gives_no_overlap() {
        let spans = [vec![([1, 0], 0, 0x4000)], vec![([1, 0], 0x4000, PAGE)], vec![([1, 0], 0x2000, 0x6000)]];
        let common = common_bytes(&spans);
        assert_eq!((common[0][1], common[0][2], common[1][2]), (0, 0x2000, 0x2000));
    }

    #[test]
    fn the_share_is_scaled_to_the_size_here() {
        const M: u64 = 1 << 20;
        // Half of the second in common; the second is half as large again here.
        assert_eq!(allowed_overlap(M, (4 * M, 4 * M), (2 * M, 3 * M)), M);
        assert_eq!(allowed_overlap(2 * M, (4 * M, 4 * M), (2 * M, 2 * M)), 2 * M);
        assert_eq!(allowed_overlap(0, (4 * M, 4 * M), (2 * M, 2 * M)), 0);
        assert_eq!(allowed_overlap(M, (0, M), (M, M)), 0);
    }
}
