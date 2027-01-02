//! Structures rays are traced through (`docs/PC_RENDER.md`, "Structures").
//!
//! The engine describes geometry, asks how big a structure of it gets, takes memory for it, and has it built, updated and made smaller by the
//! console's builder. Here the card's own builder does that, and the engine deals in the card's own addresses: the memory it takes for
//! structures is a [`Field`] of ours. So what it writes into its lists of instances, binds, compares and gives back is right as it stands, and
//! nothing is looked up or exchanged on the way.
//!
//! Three things a PC's builder does not know are done for it here and in the recorder's part ([`super::recorder`], `structures.rs`):
//!
//! * Triangles whose corners are packed in blocks and positions in 8 bytes are unpacked just before a build ([`Geometry`]).
//! * A structure that comes finished in one of the game's files is the console's own. The geometry it was made of comes with it, and it is
//!   built from that.
//! * A program that hit something reads the triangle's corners out of the console's structure. They are kept in a pool beside ours.
use std::cell::{Cell, LazyCell};
use std::collections::BTreeMap;
use std::hash::Hasher;
use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockWriteGuard, Weak};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
use windows::core::{Interface, w};

use super::card::Radeon;
use super::fast::{Map, Sum};
use super::field::{ALIGN, Field};
use super::mapper::Mapper;
use super::reaper::Reaper;
use super::scenes::Change;
use super::views::Mapped;
use crate::d3d::err;
use crate::title::get;

pub(super) mod bvh_mem_eh;
mod numbers;
mod stream;
pub(super) use stream::PositionStream;
mod prebuild;
pub(super) use prebuild::{MAX_GEOMETRIES, Prebuild};
pub(super) mod room;

#[path = "../journal/taps/rays.rs"]
pub(crate) mod tap;

/// LARP_PC_RT_V2=0 restores RC2 sizing, decode lookup, bindings and build ordering.
pub(super) fn rt_v2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RT_V2"))
}

pub(super) fn structures_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_STRUCTURES_OPT").map_or(true, |v| enabled(&v)))
}

/// Roll back batch-local input sharing, binding and build command optimizations together.
pub(super) fn rt_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RT_OPT"))
}

pub(super) fn cpu_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RAYS_CPU_OPT"))
}

/// `LARP_PC_RT_CPU_OPT2=0` restores the previous per-frame lists, locking, dispatch order and unlimited trims of [`Field`].
pub(super) fn cpu_opt2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RT_CPU_OPT2"))
}

/// `TEQUILA_RT_SHARED_SCRATCH=0` (or `TEQUILA_FPS_ALL=0`) falls back to stock per-recorder / pooled
/// 32 MiB RT build scratch allocation instead of a single shared 64 MiB graphics-queue scratch buffer.
/// Default ON (Tier 0). Adapted from Darner `4cc5eefa` + `ec2e9cd3` (GPL-3.0-or-later).
pub(crate) fn rt_shared_scratch_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::fps::enabled("TEQUILA_RT_SHARED_SCRATCH", larp_core::fps::Tier::Tier0, true))
}

/// Initial size of the shared graphics-queue RT build scratch buffer (Darner `ec2e9cd3`).
pub(super) const SHARED_GRAPHICS_BENCH: u64 = 64 << 20;

/// Target size for a shared graphics-queue RT build scratch buffer serving `bytes`.
pub(super) fn shared_bench_size(bytes: u64) -> u64 {
    bytes.max(1).next_power_of_two().max(SHARED_GRAPHICS_BENCH)
}

/// Shared graphics-queue RT build scratch buffer owned by [`Rays`].
/// Never shared with async compute or deferred `Beside` build queues.
pub(super) struct SharedBench {
    pub(super) buffer: ID3D12Resource,
    pub(super) va: u64,
    pub(super) bytes: u64,
}

// SAFETY: D3D12 resources are free-threaded; immutable metadata after creation.
unsafe impl Send for SharedBench {}
// SAFETY: as above.
unsafe impl Sync for SharedBench {}

struct RetiredSlot<T> {
    item: Arc<T>,
    cutoff: Option<Instant>,
}

/// Advances fence-tracked retirement for detached scratch buffers.
/// A retired buffer receives a completion timestamp only after every active recorder lease has been
/// dropped (`Arc::strong_count == 1`), and is released only once `through(cutoff)` proves every
/// command list opened at or before `cutoff` has completed on the GPU.
fn poll_retired_slots<T>(retired: &mut Vec<RetiredSlot<T>>, now: Instant, through: impl Fn(Instant) -> bool) -> Vec<Arc<T>> {
    retired
        .extract_if(.., |slot| {
            if slot.cutoff.is_none() && Arc::strong_count(&slot.item) == 1 {
                slot.cutoff = Some(now);
            }
            slot.cutoff.is_some_and(&through)
        })
        .map(|slot| slot.item)
        .collect()
}

struct SharedScratch {
    current: Option<Arc<SharedBench>>,
    retired: Vec<RetiredSlot<SharedBench>>,
}

impl Default for SharedScratch {
    fn default() -> Self {
        Self { current: None, retired: Vec::new() }
    }
}

// The engine asks for sizes on several threads. Each lends its own lists to the next call.
thread_local! {
    static ASKED: Cell<Vec<Geometry>> = const { Cell::new(Vec::new()) };
    static DESCRIBED: Cell<Vec<D3D12_RAYTRACING_GEOMETRY_DESC>> = const { Cell::new(Vec::new()) };
}
/// Entries a lent list may keep room for.
const LENT: usize = 256;

fn lend<T, R>(from: &'static std::thread::LocalKey<Cell<Vec<T>>>, reuse: bool, with: impl FnOnce(&mut Vec<T>) -> R) -> R {
    let mut list = if reuse { from.take() } else { Vec::new() };
    let answer = with(&mut list);
    if reuse && list.capacity() <= LENT {
        list.clear();
        from.set(list);
    }
    answer
}

// VODKA Continued 60cd241d, 02f5dba5, 01ed6c77 (zx3467, Eduard Suroviy), 9014952c, f104f689, 71f0785a and 37ebf2c1 (Alexey Ivanov), GPL-3.0-or-later.
/// An address goes from one structure to the next: what was prepared for the first must not end in the second, and a file gives back its own alone.
/// `LARP_PC_RT_OWNERS=0`: whatever lies at an address is taken for the one that is meant, as before.
fn owners() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RT_OWNERS"))
}

/// Whose structure out of one of the game's files: the record of its geometry, which its entry carries along between the engine's tables, and where its bytes
/// lie packed (0: not known here).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    pub(super) record: usize,
    pub(super) source: u64,
}

impl Owner {
    fn matches(self, other: Self) -> bool {
        // A record can be copied, and its memory used again. Where both packed places are known they say which one it is.
        if self.source != 0 && other.source != 0 { self.source == other.source } else { self.record == other.record }
    }
}

/// What lay at an address when somebody began to work on it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    /// Of all memory for structures, which one that was ([`Taken::generation`]).
    generation: u64,
    pub(super) room: u64,
    pub(super) built: Option<Built>,
}

impl Target {
    /// Whether it still lies there.
    fn still(&self, t: &Taken) -> bool {
        !owners() || t.generation == self.generation
    }
}

/// What the engine deals out by itself.
#[derive(Default)]
struct Dealt {
    /// The stretches: where each begins, and its bytes.
    stretches: Vec<(u64, u64)>,
    /// The pieces that are in use: where each begins and ends. None begins in another.
    live: BTreeMap<u64, u64>,
}

impl Dealt {
    /// Whether a piece can lie there: all of it in one stretch, and in no other piece. One that begins where another does takes its place.
    fn fits(&self, at: u64, bytes: u64) -> bool {
        let inside = self.stretches.iter().any(|&(from, len)| at >= from && bytes <= len && at - from <= len - bytes);
        // (Only the last one that begins before its end can reach into it.)
        at.is_multiple_of(ALIGN) && inside && self.live.range(..at + bytes).next_back().is_none_or(|(&from, &to)| from == at || to <= at)
    }
}

/// Reserve matching process addresses and distinguish live structures from gaps in the field.
fn separate_addresses() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RT_ADDRESSES"))
}

/// Addresses for structures; and for what is kept beside them, which programs reach by 32 bits.
const SPAN: u64 = 2 << 30;
const POOL: u64 = 4 << 30;
/// (Windows' software device, which tests can ask for, has no buffer of 4 GiB.)
fn pool_bytes() -> u64 {
    if cfg!(test) && std::env::var("TEQUILA_TEST_WARP").is_ok_and(|v| v == "1") { POOL / 4 } else { POOL }
}
/// "Nowhere", where a program looks for the triangles it hit.
pub(super) const NOWHERE: u32 = u32::MAX;
/// What the list of places says of a structure whose triangles are not kept. (Of memory without one it says [`NOWHERE`].)
const UNKEPT: u32 = NOWHERE - 1;

/// Kinds of structures, as the API numbers them: one of instances, one of geometry.
pub(super) const TOP: u32 = 0;
pub(super) const BOTTOM: u32 = 1;
pub(super) const ALLOW_UPDATE: u32 = 1;
pub(super) const ALLOW_COMPACTION: u32 = 2;
pub(super) const FAST_TRACE: u32 = 4;
pub(super) const FAST_BUILD: u32 = 8;
const PERFORM_UPDATE: u32 = 0x20;
/// The flags a PC has. (The engine's others are the console's own.)
const KNOWN: u32 = 0x3f;

/// Formats the console has and a PC does not: numbers of corners packed in blocks (a PC's "16 bits of any kind"), positions in 8 bytes (a
/// PC's two floats).
const PACKED: u32 = 53;
const SMALL: u32 = 16;
pub(super) const NUMBERS_16: u32 = 57;
const NUMBERS_32: u32 = 42;
pub(super) const FLOATS_3: u32 = 6;
/// The bytes in front of positions in 8 bytes that say how to read them.
pub(super) const SMALL_HEAD: u64 = 32;
/// Words before a packed buffer's blocks, and the least it has behind them.
pub(super) const PACKED_HEAD: u64 = 12;

/// What a structure is made of: the API's description of it, as the engine has written it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Inputs {
    pub(super) kind: u32,
    pub(super) flags: u32,
    /// Geometries, or instances.
    pub(super) count: u32,
    /// Geometries: one behind the other (0), or an address for each.
    layout: u32,
    /// Where they are.
    pub(super) at: u64,
}

/// `LARP_PC_RENDER_TOP_BUILD=1` (a trial): structures of instances are built the way the engine asks for, fast to build.
fn as_asked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_PC_RENDER_TOP_BUILD").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("PC renderer: structures of instances are built as the engine asks");
        }
        on
    })
}

impl Inputs {
    /// A structure rays go through without hitting anything.
    pub(super) fn of_nothing() -> Inputs {
        Inputs { kind: BOTTOM, flags: FAST_TRACE, count: 0, layout: 0, at: 0 }
    }

    pub(super) fn new(kind: u32, flags: u32, count: u32, at: u64) -> Inputs {
        Inputs { kind, flags, count, layout: 0, at }
    }

    /// The flags for the card's builder. Rays go through the structures of instances many times a frame, and they are small: they are built to
    /// be traced fast, not to be built fast.
    pub(super) fn wanted(&self) -> u32 {
        let flags = self.flags & KNOWN & !PERFORM_UPDATE;
        if self.kind == TOP && flags & FAST_BUILD != 0 && !as_asked() { flags & !FAST_BUILD | FAST_TRACE } else { flags }
    }

    /// The geometries of a structure (none of one of instances).
    ///
    /// # Safety
    /// The engine's own, alive for the call.
    #[cfg(test)]
    pub(super) unsafe fn geometries(&self) -> Vec<Geometry> {
        let mut out = Vec::new();
        // SAFETY: the caller's.
        unsafe { self.geometries_into(&mut out) };
        out
    }

    /// As for geometries(), reusing caller-owned memory between jobs.
    pub(super) unsafe fn geometries_into(&self, out: &mut Vec<Geometry>) {
        out.clear();
        if self.kind == TOP || self.at == 0 {
            return;
        }
        // SAFETY: the caller's: so many descriptions, or addresses of them, of seven words each.
        out.extend((0..self.count as usize).map(|i| unsafe {
            Geometry(if self.layout == 0 { get(self.at as usize + 56 * i) } else { get(get::<usize>(self.at as usize + 8 * i)) })
        }));
    }

    /// A number for all that must be the same for a structure to be brought up to date and not built anew.
    pub(super) fn sum(&self, geometries: &[Geometry]) -> u64 {
        let mut sum = Sum::default();
        sum.write_u32(self.kind);
        sum.write_u32(self.wanted());
        // (Instances come and go: a structure of them is always built.)
        sum.write_u32(if self.kind == TOP { 0 } else { self.count });
        for g in geometries {
            let [kind, transform, formats, counts, ..] = g.0;
            [kind, u64::from(transform != 0), formats, counts].iter().for_each(|&w| sum.write_u64(w));
        }
        sum.finish()
    }
}

/// One geometry of a structure: the API's description with the console's formats in it. In words of 8 bytes: what it is and its flags; where
/// it is moved to (an address of 3 rows of 4 floats, or 0); the formats of the corners' numbers and of the corners; how many of each; where the
/// numbers are; where the corners are; from one to the next. Boxes have how many, where, and from one to the next from the second word on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Geometry(pub(super) [u64; 7]);

impl Geometry {
    /// (Everything else the API knows is boxes.)
    pub(super) fn of_triangles(&self) -> bool {
        self.0[0] as u32 == 0
    }
    pub(super) fn transform(&self) -> u64 {
        if self.of_triangles() { self.0[1] } else { 0 }
    }
    /// The formats of the corners' numbers and of the corners.
    fn formats(&self) -> (u32, u32) {
        (self.0[2] as u32, (self.0[2] >> 32) as u32)
    }
    /// How many numbers of corners and how many corners there are.
    pub(super) fn counts(&self) -> (u32, u32) {
        let (numbers, corners) = (self.0[3] as u32, (self.0[3] >> 32) as u32);
        (if self.formats().0 == 0 { 0 } else { numbers }, corners)
    }
    pub(super) fn numbers_at(&self) -> u64 {
        self.0[4]
    }
    /// Where the corners (or the boxes) are.
    pub(super) fn corners_at(&self) -> u64 {
        if self.of_triangles() { self.0[5] } else { self.0[2] }
    }
    /// Bytes from one corner (or box) to the next. (The highest of the 16 bits the console has for it says something else.)
    pub(super) fn stride(&self) -> u64 {
        if self.of_triangles() { self.0[6] & 0x7fff } else { self.0[3] }
    }
    /// A packed triangle's first and last corner change places.
    pub(super) fn turned(&self) -> bool {
        self.of_triangles() && self.0[6] & 0x8000 != 0
    }
    pub(super) fn packed(&self) -> bool {
        self.of_triangles() && self.formats().0 == PACKED
    }
    pub(super) fn small(&self) -> bool {
        self.of_triangles() && self.formats().1 == SMALL
    }

    pub(super) fn triangles(&self) -> u32 {
        if !self.of_triangles() {
            return 0;
        }
        let (numbers, corners) = self.counts();
        (if self.formats().0 == 0 { corners } else { numbers }) / 3
    }

    /// The bytes its corners' numbers take when they are unpacked (two triangles at a time), and its corners.
    pub(super) fn unpacked(&self) -> [u64; 2] {
        let numbers = if self.packed() { 12 * u64::from(self.triangles().div_ceil(2)) } else { 0 };
        let corners = if self.small() { 12 * u64::from(self.counts().1) } else { 0 };
        [numbers, corners].map(|n| n.next_multiple_of(ALIGN))
    }

    /// The bytes of its corners' numbers and of its corners, as the engine has them, at least.
    pub(super) fn bytes(&self) -> [u64; 2] {
        let (numbers, corners) = self.counts();
        let of_numbers = match self.formats().0 {
            0 => 0,
            PACKED => PACKED_HEAD + 4 * u64::from(self.triangles()),
            NUMBERS_32 => 4 * u64::from(numbers),
            _ => 2 * u64::from(numbers),
        };
        let all = if self.of_triangles() { u64::from(corners) } else { self.0[1] };
        [of_numbers, all * self.stride()]
    }

    /// For the card: `places` are where it is moved to, its corners' numbers and its corners (or boxes), the way the card takes them.
    pub(super) fn for_card(&self, places: [u64; 3]) -> D3D12_RAYTRACING_GEOMETRY_DESC {
        let [transform, numbers_at, corners_at] = places;
        let flags = D3D12_RAYTRACING_GEOMETRY_FLAGS((self.0[0] >> 32) as i32 & 3);
        if !self.of_triangles() {
            let boxes = D3D12_RAYTRACING_GEOMETRY_AABBS_DESC {
                AABBCount: self.0[1],
                AABBs: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: corners_at, StrideInBytes: self.stride() },
            };
            return D3D12_RAYTRACING_GEOMETRY_DESC {
                Type: D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS,
                Flags: flags,
                Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 { AABBs: boxes },
            };
        }
        let (numbers, corners) = self.counts();
        let (of_numbers, of_corners) = self.formats();
        let triangles = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
            Transform3x4: transform,
            IndexFormat: DXGI_FORMAT(if self.packed() { NUMBERS_16 } else { of_numbers } as i32),
            VertexFormat: DXGI_FORMAT(self.corners_format() as i32),
            IndexCount: if self.packed() { 3 * self.triangles() } else { numbers },
            VertexCount: corners,
            IndexBuffer: numbers_at,
            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: corners_at, StrideInBytes: if of_corners == SMALL { 12 } else { self.stride() } },
        };
        D3D12_RAYTRACING_GEOMETRY_DESC { Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES, Flags: flags, Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 { Triangles: triangles } }
    }

    /// The format of its corners on the card.
    pub(super) fn corners_format(&self) -> u32 {
        if self.small() { FLOATS_3 } else { self.formats().1 }
    }
    /// The bytes of one of its corners' numbers on the card.
    pub(super) fn number_bytes(&self) -> u32 {
        match self.formats().0 {
            0 => 0,
            NUMBERS_32 => 4,
            _ => 2,
        }
    }
}

/// What a structure was built as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Built {
    pub(super) flags: u32,
    /// See [`Inputs::sum`].
    pub(super) sum: u64,
    /// Made smaller since.
    pub(super) small: bool,
}

/// Cached unpacked 16-bit index buffer for an updatable BLAS sub-geometry.
#[derive(Clone, Debug)]
struct CachedIb {
    key: (u64, u32, u32, bool),
    off: u64,
    bytes: u64,
    /// Recording list (`listing::number()`) that scheduled `Step::Triangles` into `off`.
    list: u64,
    /// Flipped to `true` once `list` is handed over to a GPU queue ([`ran`]).
    /// Entries whose list has not been handed over (or was discarded before submission) only
    /// hit on `list` itself, so another list re-unpacks instead of reading an unfilled buffer.
    ready: Arc<AtomicBool>,
}

/// Lists that recorded an unpacked index buffer into `ib_cache` and have not yet been handed over.
/// Weak references expire automatically if an entry is replaced, cleared, or its structure is freed.
static PENDING_IBS: Mutex<Vec<(u64, Weak<AtomicBool>)>> = Mutex::new(Vec::new());
static HAS_PENDING_IB: AtomicBool = AtomicBool::new(false);

fn pending_ib_ready(list: u64) -> Arc<AtomicBool> {
    let mut pending = PENDING_IBS.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|(_, w)| w.strong_count() > 0);
    if let Some((_, w)) = pending.iter().find(|(n, _)| *n == list)
        && let Some(ready) = w.upgrade()
    {
        return ready;
    }
    let ready = Arc::new(AtomicBool::new(false));
    pending.push((list, Arc::downgrade(&ready)));
    HAS_PENDING_IB.store(true, Release);
    ready
}

/// List `list` has been handed over to a GPU queue: any unpacked index buffers recorded in it
/// now count as filled for subsequent `PERFORM_UPDATE` refits.
pub(super) fn ran(list: u64) {
    if !HAS_PENDING_IB.load(Acquire) {
        return;
    }
    let mut pending = PENDING_IBS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = pending.iter().position(|(n, _)| *n == list) {
        let (_, w) = pending.swap_remove(i);
        if let Some(ready) = w.upgrade() {
            ready.store(true, Release);
        }
    }
    pending.retain(|(_, w)| w.strong_count() > 0);
    if pending.is_empty() {
        HAS_PENDING_IB.store(false, Release);
    }
}

/// Memory of one structure.
#[derive(Clone, Debug, Default)]
struct Taken {
    /// No other has the same number, wherever it lies.
    generation: u64,
    len: u64,
    /// Of one of the game's files: whose.
    file: Option<Owner>,
    /// It lies in the stretch the engine deals out by itself.
    dealt: bool,
    /// It lies among all others in place of a piece of the stretch that begins there ([`bvh_mem_eh`]), and goes with that at the latest.
    instead: Option<u64>,
    built: Option<Built>,
    /// The lookup table publishes a geometry offset here (instances publish NOWHERE).
    geometry: bool,
    /// What is kept beside it, in the pool: where, and how much.
    beside: Option<(u64, u64)>,
    /// Cached `UpdateScratchDataSizeInBytes` from the build's prebuild query.
    update_scratch: u64,
    /// Per-geometry cached unpacked 16-bit index buffers in [`Rays::ib_cache`].
    unpacked_ibs: Vec<Option<CachedIb>>,
}

impl Taken {
    fn built_instances(&self) -> Option<u64> {
        self.built?;
        self.beside.filter(|_| !self.geometry).map(|(place, _)| place)
    }
}

/// Programs of ours that run for builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Program {
    Triangles,
    Corners,
    Positions,
    Instances,
}

const CODE: [&[u8]; 4] = [
    include_bytes!("../../shaders/rays_triangles.dxil"),
    include_bytes!("../../shaders/rays_corners.dxil"),
    include_bytes!("../../shaders/rays_positions.dxil"),
    include_bytes!("../../shaders/rays_instances.dxil"),
];

// Select once at pipeline creation. The original binaries remain the reference for GPU comparisons.
const VECTOR_CODE: [(&str, &[u8]); 4] = [
    ("LARP_PC_RT_TRIANGLES", include_bytes!("../../shaders/rays_triangles_vector.dxil")),
    ("LARP_PC_RT_CORNERS", include_bytes!("../../shaders/rays_corners_vector.dxil")),
    ("LARP_PC_RT_POSITIONS", include_bytes!("../../shaders/rays_positions_vector.dxil")),
    ("LARP_PC_RT_INSTANCES", include_bytes!("../../shaders/rays_instances_vector.dxil")),
];

pub(super) fn enabled(value: &str) -> bool {
    ["1", "on", "true", "yes"].iter().any(|on| value.trim().eq_ignore_ascii_case(on))
}

pub(super) fn pipeline(device: &ID3D12Device, signature: &ID3D12RootSignature, code: &[u8]) -> Result<ID3D12PipelineState, String> {
    let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: code and signature live through creation. Drop our extra reference on both paths.
    unsafe {
        let made = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        made.map_err(err("a program for builds"))
    }
}

/// Since the start.
#[derive(Default)]
pub(crate) struct Counts {
    pub(super) built: AtomicU64,
    pub(super) updated: AtomicU64,
    /// Those the engine wanted brought up to date, but there was nothing the same to start from.
    pub(super) anew: AtomicU64,
    pub(super) of_files: AtomicU64,
    /// Matching metadata alone cannot prove that the source bytes stayed the same.
    pub(super) repeated_files: AtomicU64,
    pub(super) indices_reused: [AtomicU64; 2],
    pub(super) of_instances: AtomicU64,
    pub(super) instances: AtomicU64,
    pub(super) made_small: AtomicU64,
    /// Those of them that were copied at their full size.
    pub(super) kept_whole: AtomicU64,
    /// Those that should have been, but the engine had too little room for them: made smaller all the same.
    pub(super) no_room: AtomicU64,
    /// Updates of a copy, at its full size or a smaller one.
    pub(super) small_updated: AtomicU64,
    pub(super) unpacked: AtomicU64,
    pub(super) triangles: AtomicU64,
    pub(super) position_runs: AtomicU64,
    pub(super) f32_runs: AtomicU64,
    pub(super) reused_transforms: AtomicU64,
    /// Lists of builds that ran beside the graphics queue, times builds were recorded in the engine's order, and the bytes the first kind had
    /// copied to read them undisturbed.
    pub(super) apart: AtomicU64,
    pub(super) in_line: AtomicU64,
    pub(super) copied: AtomicU64,
    /// Recorder calls by route. Several eligible calls can share a list, or be drained inline before it closes.
    pub(super) eligible: AtomicU64,
    pub(super) on_compute: AtomicU64,
    pub(super) disabled: AtomicU64,
    pub(super) listed: AtomicU64,
    pub(super) no_queue: AtomicU64,
    /// Driver size queries after both caches, memory taken and given back, and failures.
    pub(super) asked: AtomicU64,
    taken: AtomicU64,
    given_back: AtomicU64,
    refused: AtomicU64,
    /// Files' structures whose address had come to be another's, and were given one of their own.
    pub(super) reassigned: AtomicU64,
    /// Builds and copies that were dropped because what they were for no longer lay there.
    pub(super) lost: AtomicU64,
    /// Programs that were given one that has memory, but was never built: they get the one with nothing in it.
    pub(super) early: AtomicU64,
    /// The engine's room for the corners of moving objects.
    pub(super) corners: room::Fill,
    /// Cumulative scratch pool diagnostics, recorded only when explicitly requested.
    pub(super) bench_requested_max: AtomicU64,
    pub(super) bench_hits: AtomicU64,
    pub(super) bench_misses: AtomicU64,
    pub(super) bench_allocated: AtomicU64,
    pub(super) bench_allocated_bytes: AtomicU64,
    pub(super) bench_returns: AtomicU64,
    pub(super) bench_returned_bytes: AtomicU64,
    pub(super) bench_trimmed: AtomicU64,
    pub(super) bench_trimmed_bytes: AtomicU64,
}

/// Batches that wait behind the one being freed, at the most.
const DROPS_WAITING: usize = 4;

/// Frees what no list uses any more on a thread of its own: Windows can take long to take a big buffer's memory back.
struct Drops<T> {
    send: SyncSender<Vec<T>>,
    worker: std::thread::JoinHandle<()>,
}

impl<T: Send + 'static> Drops<T> {
    fn new() -> Option<Self> {
        let (send, receive) = sync_channel::<Vec<T>>(DROPS_WAITING);
        match std::thread::Builder::new().name("pc-rays-drop".into()).spawn(move || receive.into_iter().for_each(drop)) {
            Ok(worker) => Some(Self { send, worker }),
            Err(why) => {
                tracing::warn!("PC renderer: cannot free buffers of builds in the background: {why}");
                None
            }
        }
    }

    /// Never waits, and never keeps more than the queue has room for: what does not fit is freed here.
    fn release(&self, batch: Vec<T>) {
        match self.send.try_send(batch) {
            Ok(()) => {}
            Err(TrySendError::Full(batch)) => drop(batch),
            Err(TrySendError::Disconnected(batch)) => {
                tracing::warn!("PC renderer: the thread that frees buffers of builds has stopped, freeing them here");
                drop(batch);
            }
        }
    }

    /// Everything handed over is freed when this returns.
    fn finish(self) {
        drop(self.send);
        if self.worker.join().is_err() {
            tracing::warn!("PC renderer: the thread that frees buffers of builds panicked");
        }
    }
}

/// See the module.
pub(crate) struct Rays {
    device: ID3D12Device5,
    prebuild: prebuild::Shared,
    structures: Field,
    _numbers: Option<numbers::Numbers>,
    /// Where the triangles of a structure's geometry are kept, and for one of instances where each instance's are.
    pool: Field,
    /// Persistent unpacked 16-bit index buffers for updatable bottom-level structures.
    ib_cache: Field,
    /// For every [`ALIGN`] bytes of the structures' memory: where in the pool the triangles of the one that begins there are.
    places: Mapped,
    /// By their places. Each belongs to whoever took it, until it is given back.
    taken: RwLock<Map<u64, Taken>>,
    shared_reads: bool,
    /// (Locked before `taken`, where both are.)
    dealt: Mutex<Dealt>,
    pub(super) signature: ID3D12RootSignature,
    programs: [ID3D12PipelineState; 4],
    pub(super) positions_f32: Option<ID3D12PipelineState>,
    pub(super) position_delta: bool,
    pub(super) position_stream: Option<PositionStream>,
    /// A structure with no instances, for programs whose own is not there.
    pub(super) nothing: u64,
    /// The bytes a structure without geometry takes.
    pub(super) least: u64,
    // Darner f45d664 and 667a533 (GPL-3.0-or-later).
    /// The card can build structures at all.
    builds: bool,
    /// Structures are built (else rays hit nothing: [`super::light::rays`]).
    on: bool,
    /// Flags a structure is not brought up to date with, though it was built with them.
    not_again: u32,
    /// Structures that take updates keep their full size: see [`Self::kept_whole`].
    keep_whole: bool,
    /// One of AMD's cards: see [`Self::may_be_updated`] and [`Self::at_once`].
    radeon: Option<Radeon>,
    frame: AtomicU64,
    /// Buffers given up, and in which frame: lists in flight may still use them.
    old: Mutex<Vec<(u64, ID3D12Resource)>>,
    /// Single shared graphics-queue RT build scratch buffer and its fence-retired predecessors.
    shared_bench: Mutex<SharedScratch>,
    has_retired_shared_bench: AtomicBool,
    reaper: Option<Arc<Reaper>>,
    /// Keep the original four-batch worker for rollback and startup failure.
    drops: Option<Drops<ID3D12Resource>>,
    /// What became of each structure, if somebody looks at them ([`super::listing::follows_rays`]): when, what, its address, and a number.
    past: Mutex<Vec<(u64, &'static str, u64, u64)>>,
    tell: std::sync::OnceLock<Box<dyn Fn(Change) + Send + Sync>>,
    pub(super) counts: Counts,
}

// SAFETY: D3D12 objects are free-threaded; the rest is atomics and mutexes.
unsafe impl Send for Rays {}
// SAFETY: as above.
unsafe impl Sync for Rays {}

impl Drop for Rays {
    fn drop(&mut self) {
        // This runs before any field goes, the device among them: no buffer is left to the thread after it.
        {
            let shared = self.shared_bench.get_mut().unwrap_or_else(|e| e.into_inner());
            shared.current = None;
            shared.retired.clear();
        }
        if let Some(reaper) = &self.reaper {
            reaper.flush();
        }
        if let Some(drops) = self.drops.take() {
            drops.finish();
        }
        self.old.get_mut().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// The dependency at each point in a batch. Geometry and instance descriptions are ordinary
/// buffers (SRV at build time), scratch and postbuild sizes are UAVs, and only the AS itself
/// uses AS access. Inline ray queries can come from graphics shaders on a direct list.
#[derive(Clone, Copy)]
pub(super) enum Edge {
    Unpacked { dispatch: bool, copy: bool },
    BeforeBuild,
    Built,
    Compacted,
    SizesCopied,
}

fn scoped(edge: Edge, compute: bool) -> D3D12_GLOBAL_BARRIER {
    let shader = if compute { D3D12_BARRIER_SYNC_COMPUTE_SHADING } else { D3D12_BARRIER_SYNC_ALL_SHADING };
    let compute = D3D12_BARRIER_SYNC_COMPUTE_SHADING;
    let copy = D3D12_BARRIER_SYNC_COPY;
    let build = D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE;
    let compact = D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE;
    let structures = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE;
    let buffers = D3D12_BARRIER_ACCESS_SHADER_RESOURCE | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
    let copies = D3D12_BARRIER_ACCESS_COPY_SOURCE | D3D12_BARRIER_ACCESS_COPY_DEST;
    // BUILD alone doesn't cover SRV/UAV access. Include compute on both sides of a build
    // and COPY for ordinary buffer copies, distinct from CopyRaytracingAccelerationStructure.
    let ((before, from), (after, to)) = match edge {
        Edge::Unpacked { dispatch, copy: taken } => {
            let writes = match (dispatch, taken) {
                (true, true) => (compute | copy, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS | D3D12_BARRIER_ACCESS_COPY_DEST),
                (true, false) => (compute, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS),
                (false, true) => (copy, D3D12_BARRIER_ACCESS_COPY_DEST),
                (false, false) => unreachable!("nothing to unpack"),
            };
            (writes, (compute | build, buffers | structures))
        }
        // A BLAS can be an update, or input to a TLAS. Wait for earlier inline queries too.
        Edge::BeforeBuild => ((shader | build | compact | copy, structures | buffers | copies), (build | compute, structures | buffers)),
        // The next group can reuse the bench or copy compacted sizes out of it.
        Edge::Built => ((build | compute, structures | buffers), (shader | build | compact | copy, structures | buffers | copies)),
        Edge::Compacted => ((compact, structures), (shader | build | compact, structures)),
        Edge::SizesCopied => ((copy, copies), (compute | build | copy, buffers | structures | copies)),
    };
    D3D12_GLOBAL_BARRIER { SyncBefore: before, SyncAfter: after, AccessBefore: from, AccessAfter: to }
}

/// `compute` describes the list itself, including builds deferred from a graphics recorder.
pub(super) fn build_barrier(list: &ID3D12GraphicsCommandList7, edge: Edge, compute: bool) {
    static SCOPED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SCOPED.get_or_init(|| super::dlss_inputs::says("LARP_PC_RAYS_SCOPED_BARRIER")) {
        emit(list, &[scoped(edge, compute)]);
    } else {
        barrier(list);
    }
}

/// The general wait is also used for overlap copies and late readback, outside the build sequence.
pub(super) fn barrier(list: &ID3D12GraphicsCommandList7) {
    let structures = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE | D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
        AccessAfter: D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
    };
    let memory = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    };
    emit(list, &[memory, structures]);
}

/// Narrow barrier after unpacking compute passes (`Triangles`, `Corners`, `Instances`): makes UAV
/// writes visible to BuildRaytracingAccelerationStructure and Positions SRVs without draining
/// unrelated graphics or ray-tracing work via SYNC_ALL.
pub(super) fn barrier_after_unpack(list: &ID3D12GraphicsCommandList7) {
    let unpacked = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
        SyncAfter: D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE | D3D12_BARRIER_SYNC_COMPUTE_SHADING,
        AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        AccessAfter: D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
    };
    emit(list, &[unpacked]);
}

pub(super) fn emit(list: &ID3D12GraphicsCommandList7, all: &[D3D12_GLOBAL_BARRIER]) {
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: all.len() as u32,
        Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: all.as_ptr() },
    };
    // SAFETY: a list of the caller's; the barriers live for the call.
    unsafe { list.Barrier(&[group]) };
}

/// The API's description of a build's inputs. (`descriptions` has to live as long as it is used.)
pub(super) fn inputs(kind: u32, flags: u32, count: u32, instances: u64, descriptions: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE(kind as i32),
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(flags as i32),
        NumDescs: count,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if kind == TOP {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: descriptions.as_ptr() }
        },
    }
}

/// How much a structure takes, a build's own notes, and an update's.
pub(super) fn ask(device: &ID3D12Device5, inputs: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> [u64; 3] {
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: a description that lives for the call, and our own answer.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(inputs, &mut info) };
    [info.ResultDataMaxSizeInBytes, info.ScratchDataSizeInBytes, info.UpdateScratchDataSizeInBytes].map(|n| n.max(1).next_multiple_of(ALIGN))
}

/// A buffer of the card's own memory that builds work in: programs of ours and the builder read some of it and write some at the same time.
/// (It is made without a state for the whole of it, which would be one or the other.)
pub(super) fn own_buffer(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let properties = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let device: ID3D12Device10 = device.cast().map_err(err("the device is no ID3D12Device10"))?;
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource3(&properties, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_UNDEFINED, None, None, None, &mut made) }
        .map_err(err("a buffer for builds"))?;
    let made = made.ok_or("no buffer for builds")?;
    // SAFETY: a name for whoever looks at a capture.
    let _ = unsafe { made.SetName(w!("the builds' bench")) };
    Ok(made)
}

impl Rays {
    /// `mapper`: who puts memory behind the structures' addresses.
    pub(crate) fn new(device: &ID3D12Device, mapper: &Arc<Mapper>) -> Result<Rays, String> {
        Rays::on_a_card(device, mapper, super::card::rays_of(device), super::card::radeon(), super::dlss_inputs::says("LARP_PC_RAYS_ASYNC_DROP"))
    }

    /// `tier`: how much of ray tracing the card has. Below 1.1 rays hit nothing, below 1.0 nothing is ever built. `async_drop`: see [`Drops`].
    fn on_a_card(device: &ID3D12Device, mapper: &Arc<Mapper>, tier: i32, radeon: Option<Radeon>, async_drop: bool) -> Result<Rays, String> {
        let builds = tier >= D3D12_RAYTRACING_TIER_1_0.0;
        let own: ID3D12Device5 = device.cast().map_err(err("the device's ray tracing"))?;
        // SAFETY: plain creations; programs of ours, whose root signature stands in each of them.
        let (queue, signature, programs) = unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .map_err(err("the structures' queue"))?;
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE[0]).map_err(err("the builds' root signature"))?;
            let make = |i: usize| {
                let (name, vector) = VECTOR_CODE[i];
                // Index 1 (`rays_corners.dxil`) already runs the faster 4-corner kernel by default; keep `LARP_PC_RT_CORNERS` opt-in.
                let use_vector = if i == 1 {
                    std::env::var(name).is_ok_and(|v| enabled(&v))
                } else {
                    super::dlss_inputs::says(name)
                };
                let code = if use_vector {
                    if i == 1 {
                        tracing::info!("PC renderer: {name}=1");
                    }
                    vector
                } else {
                    CODE[i]
                };
                let code = if i == Program::Positions as usize && super::renewed::normals::kept() { super::renewed::normals::WRITES } else { code };
                pipeline(device, &signature, code)
            };
            let programs = [make(0)?, make(1)?, make(2)?, make(3)?];
            (queue, signature, programs)
        };
        let make = || Field::new(device, mapper, SPAN, builds);
        let (structures, reserved) = if separate_addresses() {
            numbers::apart(SPAN, make, |field| field.va)?
        } else {
            (make()?, None)
        };
        let pool = Field::new(device, mapper, pool_bytes(), false)?;
        let ib_cache = Field::new(device, mapper, 128 << 20, false)?;
        let places = Mapped::new(device, SPAN / ALIGN * 4)?;
        // SAFETY: the whole mapping, which is ours.
        unsafe { std::ptr::write_bytes(places.cpu as *mut u8, 0xff, places.bytes as usize) };
        let least = if builds { ask(&own, &inputs(BOTTOM, FAST_TRACE, 0, 0, &[]))[0] } else { NOBODY };
        // (Without builds an address with memory behind it, which no program looks at.)
        let nothing = if builds { empty(device, &own, &queue, &structures, mapper)? } else { structures.va + structures.take(NOBODY)? };
        // (The first of the pool is nobody's and stays noughts: where a program is led there, no triangle is found.)
        pool.take(ALIGN)?;
        let reaper = if async_drop { Reaper::shared() } else { None };
        // LARP_PC_RT_FLOAT3=1 specializes all-float3 position batches without changing their math.
        // (It writes corners and nothing else, so it is not for a run that keeps directions: `renewed/normals.rs`.)
        let positions_f32 = if builds && std::env::var("LARP_PC_RT_FLOAT3").as_deref() == Ok("1")
            && super::dlss_inputs::says("LARP_PC_RT_POSITIONS")
            && !super::renewed::normals::kept()
        {
            match pipeline(device, &signature, POSITIONS_F32) {
                Ok(pso) => {
                    tracing::info!("PC renderer: float3 position pipeline available");
                    Some(pso)
                }
                Err(e) => {
                    tracing::warn!("PC renderer: float3 positions unavailable, using standard shader: {e}");
                    None
                }
            }
        } else {
            None
        };
        // LARP_PC_RT_STREAM=1 batches position dispatches through ExecuteIndirect.
        let position_stream = if builds && std::env::var("LARP_PC_RT_STREAM").as_deref() == Ok("1") {
            PositionStream::new(device, &signature).inspect_err(|e| {
                tracing::warn!("PC renderer: RT stream unavailable, using direct dispatch: {e}");
            }).ok()
        } else { None };
        let keep_whole = keeps_whole(of_nvidia(device), crate::panels::f1::base::rig::on_wine(), std::env::var("LARP_PC_RT_KEEP_WHOLE").ok().as_deref());
        tracing::info!("PC renderer: ray structures that take updates {} (LARP_PC_RT_KEEP_WHOLE)", if keep_whole { "keep their full size" } else { "are made smaller when the engine asks" });
        Ok(Rays {
            position_stream,
            positions_f32,
            // LARP_PC_RT_MATRIX_DELTA=1 keeps bit-identical transforms between consecutive position dispatches.
            position_delta: std::env::var("LARP_PC_RT_MATRIX_DELTA").as_deref() == Ok("1"),
            device: own,
            prebuild: prebuild::Shared::new(builds && rt_v2() && structures_opt()),
            nothing,
            least,
            on: super::light::rays() && tier >= D3D12_RAYTRACING_TIER_1_1.0,
            builds,
            not_again: if of_nvidia(device) { ALLOW_COMPACTION } else { 0 },
            keep_whole,
            radeon,
            structures,
            pool,
            ib_cache,
            places,
            _numbers: reserved,
            taken: RwLock::default(),
            shared_reads: super::dlss_inputs::says("LARP_PC_RT_SHARED_READS"),
            dealt: Mutex::default(),
            signature,
            programs,
            frame: AtomicU64::new(0),
            old: Mutex::default(),
            shared_bench: Mutex::default(),
            has_retired_shared_bench: AtomicBool::new(false),
            drops: if async_drop && reaper.is_none() { Drops::new() } else { None },
            reaper,
            past: Mutex::default(),
            tell: Default::default(),
            counts: Counts::default(),
        })
    }

    /// Structures are built.
    pub(super) fn on(&self) -> bool {
        self.on
    }

    /// Whether a structure built with the flags `was` may be brought up to date with `now`, by its card. On AMD's a structure of instances is built
    /// anew instead (the update can stop the card for good), and any other whose smaller copy is wanted now and was not then, or the other way
    /// round. (From VODKA, GPL-3.0-or-later: VGLALALA and iceboerg00.)
    pub(super) fn may_be_updated(&self, top: bool, was: u32, now: u32) -> bool {
        self.radeon.is_none() || !top && (was ^ now) & ALLOW_COMPACTION == 0
    }

    /// So many builds run beside each other at the most, if there is a limit. RX 6000 cards are lost in long rows of them; there nothing of ours runs
    /// beside them either. (VODKA's, too.)
    pub(super) fn at_once(&self) -> Option<usize> {
        (self.radeon == Some(Radeon::Rdna2)).then_some(4)
    }

    /// Whether a structure built with `flags` keeps its full size where the engine wants it smaller. The engine shrinks what moves and then updates the
    /// shrunken copy where it lies. On NVIDIA through vkd3d-proton such updates can end in reads from addresses nothing was ever bound to, and the card
    /// is lost. The size the engine is told and the kind of copy have to agree. (After dekrom, larpcity/larp #4021, and lysergia25, #6204.)
    pub(super) fn kept_whole(&self, flags: u32) -> bool {
        const BOTH: u32 = ALLOW_COMPACTION | ALLOW_UPDATE;
        self.keep_whole && flags & BOTH == BOTH
    }

    /// The flags a structure built with `flags` is brought up to date with.
    pub(super) fn again(&self, flags: u32) -> u32 {
        flags & !self.not_again | PERFORM_UPDATE
    }

    pub(super) fn program(&self, which: Program) -> &ID3D12PipelineState {
        &self.programs[which as usize]
    }

    fn taken(&self) -> RwLockWriteGuard<'_, Map<u64, Taken>> {
        self.taken.write().unwrap_or_else(|e| e.into_inner())
    }

    // Nerr / beef-71 0950df6 (GPL-3.0-or-later). No guard escapes the lookup, including in the exclusive fallback.
    fn inspect<T>(&self, read: impl FnOnce(&Map<u64, Taken>) -> T) -> T {
        if self.shared_reads {
            read(&self.taken.read().unwrap_or_else(|e| e.into_inner()))
        } else {
            read(&self.taken())
        }
    }

    fn dealt(&self) -> MutexGuard<'_, Dealt> {
        self.dealt.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The card's address of the pool, and what programs that look instances up in it want to know of the structures' memory.
    pub(super) fn pool(&self) -> u64 {
        self.pool.va
    }
    pub(super) fn places(&self) -> (u64, [u32; 3]) {
        (self.places.va, [self.structures.va as u32, (self.structures.va >> 32) as u32, (SPAN / ALIGN) as u32])
    }

    /// An address lies in the structures' memory.
    pub(crate) fn holds(&self, at: u64) -> bool {
        at.wrapping_sub(self.structures.va) < SPAN
    }

    // -----------------------------------------------------------------------
    // What the engine asks.
    // -----------------------------------------------------------------------

    /// The hook has no recorder. A recorder miss can often use the very answer
    /// that sized the allocation, even when a different worker made the call.
    pub(super) fn sizes(&self, of: &Inputs, geometries: &[Geometry]) -> [u64; 3] {
        self.prebuild.get(of, geometries, || self.raw_sizes(of, geometries))
    }

    /// How big a structure gets, directly from this device.
    pub(super) fn raw_sizes(&self, of: &Inputs, geometries: &[Geometry]) -> [u64; 3] {
        self.counts.asked.fetch_add(1, Relaxed);
        if !self.builds {
            return [NOBODY; 3];
        }
        // (The builder looks whether an address is there, not where it is.)
        let there = |address: u64| if address != 0 { ALIGN } else { 0 };
        lend(&DESCRIBED, cpu_opt2(), |all| {
            all.extend(geometries.iter().map(|g| g.for_card([there(g.transform()), if g.counts().0 != 0 { ALIGN } else { 0 }, ALIGN])));
            ask(&self.device, &inputs(of.kind, of.wanted(), if of.kind == TOP { of.count } else { all.len() as u32 }, ALIGN, all))
        })
    }

    /// The same for a description of the engine's. Where none are built those of geometry take nothing: that is the engine's own word for none, and it
    /// takes no memory and builds nothing then.
    ///
    /// # Safety
    /// It and its geometries are alive for the call.
    pub(crate) unsafe fn sizes_of(&self, description: usize) -> [u64; 3] {
        // SAFETY: the caller's.
        unsafe {
            let of = get::<Inputs>(description);
            if !self.on && of.kind != TOP {
                return [0; 3];
            }
            lend(&ASKED, cpu_opt2(), |geometries| {
                of.geometries_into(geometries);
                self.sizes(&of, geometries)
            })
        }
    }

    /// How much to take where the engine asks for `bytes`, or nothing: with ray tracing off a structure of geometry is as big as none ([`Rays::sizes_of`]).
    ///
    /// Whoever asks for a piece of the engine's stretch goes on without an address then. The heap for everything (`of_heap`) is asked by one function alone,
    /// `+0x56ABF90`, and that one ends the game without one (a breakpoint, 0x80000003 at `+0x56ABFA5`). Its callers are the stretch, structures of instances,
    /// which have a size either way, and the engine's own cubes and quads (`+0x5C0C3B0`), which have none. So those get the least there is. Nothing is built
    /// in it, and it is given back as any other.
    pub(crate) fn room_for(&self, bytes: u64, of_heap: bool) -> Option<u64> {
        match bytes {
            0 if !self.on => of_heap.then_some(self.least),
            _ => Some(bytes),
        }
    }

    /// Memory for a structure: its address.
    pub(crate) fn take(&self, bytes: u64) -> Option<u64> {
        self.take_for(bytes, None)
    }

    /// The same for one of the game's files.
    pub(super) fn take_for(&self, bytes: u64, file: Option<Owner>) -> Option<u64> {
        match self.structures.take(bytes) {
            Ok(at) => {
                let generation = self.counts.taken.fetch_add(1, Relaxed);
                self.notes("taken", at, bytes);
                self.taken().insert(at, Taken { generation, len: bytes, file, ..Default::default() });
                Some(self.structures.va + at)
            }
            Err(_) => {
                self.counts.refused.fetch_add(1, Relaxed);
                None
            }
        }
    }

    /// A stretch the engine deals out by itself: memory comes behind the pieces.
    pub(crate) fn take_stretch(&self, bytes: u64) -> Option<u64> {
        let at = self.structures.take_bare(bytes)?;
        self.dealt().stretches.push((at, bytes));
        Some(self.structures.va + at)
    }

    /// The engine dealt out a piece of its stretch. `false`: there is no memory for it.
    pub(crate) fn piece(&self, address: u64, bytes: u64) -> bool {
        if !self.holds(address) || bytes == 0 {
            return false;
        }
        let at = address - self.structures.va;
        let mut dealt = self.dealt();
        if owners() && !dealt.fits(at, bytes) || self.structures.back(at, bytes).is_err() {
            self.counts.refused.fetch_add(1, Relaxed);
            return false;
        }
        let generation = self.counts.taken.fetch_add(1, Relaxed);
        self.notes("dealt out", at, bytes);
        let before = self.taken().insert(at, Taken { generation, len: bytes, dealt: true, ..Default::default() });
        dealt.live.insert(at, at + bytes);
        drop(dealt);
        // (One that began there and that nobody told us the end of.)
        if let Some(t) = before {
            self.leaves(at, &t, self.frame.load(Relaxed));
        }
        true
    }

    /// The engine gives an address back (`why`: for whoever looks at it later). `true`: it was ours to deal out, and nobody else has to hear
    /// of it.
    pub(crate) fn given_back(&self, address: u64, why: &'static str) -> bool {
        self.release(address, why, false)
    }

    /// The same where one of the game's files gives its structure back, and has nothing but the address to name it: if another's lies there by now, that stays.
    pub(super) fn file_back(&self, address: u64, why: &'static str) -> bool {
        self.release(address, why, owners())
    }

    /// The engine copies a file's structure into memory of its own, and forgets where the first one was.
    pub(super) fn copied_away(&self, from: u64, to: u64) {
        if !owners() || from != to {
            self.file_back(from, "copied away");
        }
    }

    fn release(&self, address: u64, why: &'static str, file: bool) -> bool {
        if !self.holds(address) {
            return false;
        }
        let at = address - self.structures.va;
        let now = self.frame.load(Relaxed);
        let mut dealt = self.dealt();
        // (The first piece of a stretch begins where the stretch does. The engine gives the stretch back when nothing of it is used.)
        let gone = {
            let mut taken = self.taken();
            if owners() && taken.get(&at).is_some_and(|t| t.file.is_some() != file) {
                // (It is over already, and the address is no longer its to give back. The engine must not touch it either.)
                return true;
            }
            taken.remove(&at)
        };
        if let Some(t) = gone {
            if t.dealt {
                dealt.live.remove(&at);
            }
            drop(dealt);
            self.notes(why, at, 0);
            self.leaves(at, &t, now);
            return !t.dealt;
        }
        if file {
            return true;
        }
        self.notes(why, at, 0);
        if let Some(i) = dealt.stretches.iter().position(|s| s.0 == at) {
            let (at, bytes) = dealt.stretches.swap_remove(i);
            let left: Vec<_> = self.taken().extract_if(|a, t| (at..at + bytes).contains(a) || t.instead == Some(at)).collect();
            dealt.live.retain(|from, _| !(at..at + bytes).contains(from));
            left.iter().for_each(|(at, t)| self.leaves(*at, t, now));
            self.structures.leave_bare(at, bytes, now);
            return true;
        }
        // (A piece nobody told us of is the engine's own to give back.)
        !dealt.stretches.iter().any(|&(from, bytes)| (from..from + bytes).contains(&at))
    }

    fn notes(&self, what: &'static str, at: u64, number: u64) {
        if super::listing::follows_rays() {
            self.past.lock().unwrap_or_else(|e| e.into_inner()).push((self.frame.load(Relaxed), what, at, number));
        }
    }

    /// What became of each structure, a line each: the frame, what, its address, and a number (bytes, an entry, flags, or another address).
    pub(super) fn past(&self) -> String {
        let all = self.past.lock().unwrap_or_else(|e| e.into_inner());
        let mut text = format!("now {}\n", self.frame.load(Relaxed));
        all.iter().for_each(|(frame, what, at, number)| text.push_str(&format!("{frame} {what} {:#x} {number:#x}\n", self.structures.va + at)));
        text
    }

    /// Who wants to hear of structures of instances.
    pub(super) fn on_change(&self, tell: Box<dyn Fn(Change) + Send + Sync>) {
        let _ = self.tell.set(tell);
    }

    fn tells(&self, change: Change) {
        if let Some(tell) = self.tell.get() {
            tell(change);
        }
    }

    /// (Never called with `taken` locked.)
    fn leaves(&self, at: u64, t: &Taken, now: u64) {
        self.counts.given_back.fetch_add(1, Relaxed);
        if t.built.is_some() && !t.geometry {
            self.tells(Change::Left(self.structures.va + at));
        }
        // (From here on no structure of instances is built with it.)
        self.places.put((at / ALIGN) as u32, NOWHERE);
        if let Some((place, bytes)) = t.beside {
            self.pool.leave(place, bytes, now);
        }
        for entry in t.unpacked_ibs.iter().flatten() {
            self.ib_cache.leave(entry.off, entry.bytes, now);
        }
        if t.dealt {
            self.structures.leave_memory(at, t.len, now);
        } else {
            self.structures.leave(at, t.len, now);
        }
    }

    // -----------------------------------------------------------------------
    // What the recorder does.
    // -----------------------------------------------------------------------

    /// Whether a file's structure has its memory at `address` already. (A streamed file can have the same numerical address as unused space inside the field, or
    /// name what was its own once and is another's now.)
    pub(super) fn known(&self, address: u64, file: Owner) -> bool {
        if owners() || separate_addresses() { self.target(address, Some(file)).is_some() } else { self.holds(address) }
    }

    /// What lies at an address now, for whoever is going to build there. `file`: only if it is this one's.
    pub(super) fn target(&self, address: u64, file: Option<Owner>) -> Option<Target> {
        if !self.holds(address) {
            return None;
        }
        let file = file.filter(|_| owners());
        self.inspect(|taken| {
            let t = taken.get(&(address - self.structures.va))?;
            file.is_none_or(|file| t.file.is_some_and(|whose| file.matches(whose))).then_some(Target { generation: t.generation, room: t.len, built: t.built })
        })
    }

    /// How much memory a structure's address has, and what was built there.
    pub(super) fn at(&self, address: u64) -> Option<(u64, Option<Built>)> {
        if !self.holds(address) {
            return None;
        }
        self.inspect(|taken| taken.get(&(address - self.structures.va)).map(|t| (t.len, t.built)))
    }

    /// The same for what rays go through: none is built there where it is one of geometry. (An address goes from one structure to the next, and a view of the
    /// first may still name it. What a card does with one of geometry in its place nobody says: Mandy cc0e5787, GPL-3.0-or-later.)
    pub(super) fn traced_at(&self, address: u64) -> Option<(u64, Option<Built>)> {
        if !self.holds(address) {
            return None;
        }
        self.inspect(|taken| taken.get(&(address - self.structures.va)).map(|t| (t.len, t.built.filter(|_| !t.geometry))))
    }

    /// For diagnostics: what lies at an address where no structure's memory begins.
    pub(super) fn whereabouts(&self, address: u64) -> String {
        if !self.holds(address) {
            return format!("{address:#x}, not among the structures");
        }
        let at = address - self.structures.va;
        if let Some((from, len)) = self.inspect(|taken| taken.iter().map(|(from, t)| (*from, t.len)).find(|&(from, len)| (from..from + len).contains(&at))) {
            return format!("{address:#x}, {} bytes into one of {len}", at - from);
        }
        let dealt = self.dealt().stretches.iter().any(|&(from, len)| (from..from + len).contains(&at));
        format!("{address:#x}, {}", if dealt { "in a stretch of the engine's, dealt out to nobody" } else { "given back or never dealt out" })
    }

    /// Get both ends under one guard. A compaction must see the built source and the destination together.
    pub(super) fn ends(&self, from: u64, to: u64) -> Option<(Target, Target)> {
        let base = self.structures.va;
        self.inspect(|taken| {
            let at = |address: u64| taken.get(&address.checked_sub(base)?).map(|t| Target { generation: t.generation, room: t.len, built: t.built });
            Some((at(from)?, at(to)?))
        })
    }

    #[cfg(test)]
    pub(super) fn compaction(&self, from: u64, to: u64) -> Option<(Built, u64)> {
        self.ends(from, to).and_then(|(source, target)| Some((source.built?, target.room)))
    }

    /// A rebuild or refit with unchanged metadata needs neither a new allocation nor a
    /// write to the mapped offset table. Recheck the kind and size under the same guard.
    /// This only reuses storage. The GPU still builds and writes the new contents.
    pub(super) fn updated_in(&self, address: u64, target: &Target, built: Built, beside: u64, top: bool) -> Option<u32> {
        let at = address.wrapping_sub(self.structures.va);
        let place = self.inspect(|taken| {
            let t = taken.get(&at).filter(|t| target.still(t))?;
            let (place, bytes) = t.beside?;
            (t.geometry != top && t.built == Some(built) && serves(bytes, beside)).then_some(place as u32)
        });
        if let Some(place) = place {
            self.notes("built", at, built.flags.into());
            return Some(place);
        }
        // Re-lookup under the writer lock, including on a previous allocation failure.
        self.built_in(address, target, built, beside, top)
    }

    /// The same two for what lies there now.
    #[cfg(test)]
    pub(super) fn updated(&self, address: u64, built: Built, beside: u64, top: bool) -> u32 {
        self.target(address, None).and_then(|target| self.updated_in(address, &target, built, beside, top)).unwrap_or(NOWHERE)
    }

    #[cfg(test)]
    pub(super) fn built(&self, address: u64, built: Built, beside: u64, varies: bool) -> u32 {
        self.target(address, None).and_then(|target| self.built_in(address, &target, built, beside, varies)).unwrap_or(NOWHERE)
    }

    /// A structure is built at an address from here on. `beside`: the bytes that are kept beside it, `varies`: next time it may be some more, for it is one of
    /// instances.
    /// Where they go (the same place as before if it serves), or [`NOWHERE`]. `None`: what the build was for (`target`) no longer lies there, and nothing is to be
    /// built.
    pub(super) fn built_in(&self, address: u64, target: &Target, built: Built, beside: u64, varies: bool) -> Option<u32> {
        let at = address.wrapping_sub(self.structures.va);
        let now = self.frame.load(Relaxed);
        let room = if varies { beside + beside / 4 } else { beside };
        let mut taken = self.taken();
        // The pool may have to create heaps for it. Nobody who only looks a structure up should stand still for that.
        let mut fresh = None;
        if cpu_opt2() && beside != 0 && taken.get(&at).is_some_and(|t| target.still(t) && !t.beside.is_some_and(|(_, bytes)| serves(bytes, beside))) {
            drop(taken);
            fresh = Some(self.pool.take(room).ok().map(|place| (place, room)));
            taken = self.taken();
        }
        let Some(t) = taken.get_mut(&at).filter(|t| target.still(t)) else {
            // (Given back meanwhile.)
            if let Some((place, bytes)) = fresh.flatten() {
                self.pool.leave(place, bytes, now);
            }
            return (!owners()).then_some(NOWHERE);
        };
        self.notes("built", at, built.flags.into());
        if let Some((place, bytes)) = t.beside.filter(|&(_, bytes)| !serves(bytes, beside)) {
            self.pool.leave(place, bytes, now);
            t.beside = None;
        }
        if t.beside.is_none() && beside != 0 {
            t.beside = fresh.take().unwrap_or_else(|| self.pool.take(room).ok().map(|place| (place, room)));
        }
        // (Somebody else built there meanwhile, and that place serves.)
        if let Some((place, bytes)) = fresh.flatten() {
            self.pool.leave(place, bytes, now);
        }
        let was_top = t.built.is_some() && !t.geometry;
        t.built = Some(built);
        t.geometry = !varies;
        let place = t.beside.map(|(place, _)| place as u32);
        // (One of instances may lie where one of geometry was that an old instance still names. To such a list it is no structure: a builder that was
        // given it, or the very one it builds, has every ray miss everything.)
        self.places.put((at / ALIGN) as u32, if varies { NOWHERE } else { place.unwrap_or(UNKEPT) });
        // (Whoever hears of it writes views, and takes locks of its own.)
        drop(taken);
        if varies {
            self.tells(Change::Built(address));
        } else if was_top {
            self.tells(Change::Replaced(address));
        }
        Some(place.unwrap_or(NOWHERE))
    }

    #[cfg(test)]
    pub(super) fn made_small(&self, from: u64, to: u64) {
        let (source, target) = self.ends(from, to).expect("both ends");
        assert!(self.made_small_in(from, &source, to, &target, || {}));
    }

    /// A structure is made smaller (`record` puts the copy into a list): what is kept beside it goes along. (The first one's lists still find it where it was.)
    /// `false`: one of the two is no longer the one that was looked at, and nothing was done. Once recorded, a copy cannot be taken back.
    pub(super) fn made_small_in(&self, from: u64, source: &Target, to: u64, target: &Target, record: impl FnOnce()) -> bool {
        let [from, to] = [from, to].map(|a| a.wrapping_sub(self.structures.va));
        let mut taken = self.taken();
        if owners() {
            let lies = |at: &u64, was: &Target| taken.get(at).filter(|t| was.still(t)).map(|t| t.built);
            if from == to || lies(&from, source) != Some(source.built) || lies(&to, target).is_none() {
                return false;
            }
        }
        record();
        self.notes("made smaller at", from, self.structures.va + to);
        let Some(source) = taken.get(&from).cloned() else { return true };
        if !taken.contains_key(&to) {
            return true;
        }
        if let Some(t) = taken.get_mut(&from) {
            t.beside = None;
            t.unpacked_ibs.clear();
        }
        if let Some(t) = taken.get_mut(&to) {
            let now = self.frame.load(Relaxed);
            if let Some((place, bytes)) = t.beside.take() {
                self.pool.leave(place, bytes, now);
            }
            for entry in t.unpacked_ibs.drain(..).flatten() {
                self.ib_cache.leave(entry.off, entry.bytes, now);
            }
            t.geometry = source.geometry;
            (t.built, t.beside) = (source.built.map(|b| Built { small: true, ..b }), source.beside);
            (t.update_scratch, t.unpacked_ibs) = (source.update_scratch, source.unpacked_ibs);
        }
        self.places.put((to / ALIGN) as u32, source.beside.map_or(UNKEPT, |(place, _)| place as u32));
        drop(taken);
        if source.built.is_some() && !source.geometry {
            self.tells(Change::Built(self.structures.va + to));
        }
        true
    }

    /// The scratch bytes an update of the structure at `address` takes, as last asked. 0: not known.
    pub(super) fn update_scratch(&self, address: u64) -> u64 {
        self.inspect(|taken| taken.get(&address.wrapping_sub(self.structures.va)).map_or(0, |t| t.update_scratch))
    }

    pub(super) fn set_update_scratch(&self, address: u64, bytes: u64) {
        let at = address.wrapping_sub(self.structures.va);
        if self.update_scratch(address) != bytes
            && let Some(t) = self.taken().get_mut(&at)
        {
            t.update_scratch = bytes;
        }
    }

    /// The index buffer [`Self::cached_ib`] has filled for these numbers, without taking a place when there is none.
    pub(super) fn cached_ib_hit(&self, address: u64, geom_idx: usize, key: (u64, u32, u32, bool), bytes: u64, list: u64) -> Option<u64> {
        if !self.holds(address) || bytes == 0 {
            return None;
        }
        self.inspect(|taken| {
            let entry = taken.get(&(address - self.structures.va))?.unpacked_ibs.get(geom_idx)?.as_ref()?;
            (entry.key == key && entry.bytes >= bytes && (entry.ready.load(Acquire) || entry.list == list)).then(|| self.ib_cache.va + entry.off)
        })
    }

    /// Gives back one sub-geometry's place: its build reads the output of another, so nothing fills its own.
    pub(super) fn forget_cached_ib(&self, address: u64, geom_idx: usize) {
        if !self.holds(address) {
            return;
        }
        let now = self.frame.load(Relaxed);
        if let Some(entry) = self.taken().get_mut(&(address - self.structures.va)).and_then(|t| t.unpacked_ibs.get_mut(geom_idx)?.take()) {
            self.ib_cache.leave(entry.off, entry.bytes, now);
        }
    }

    /// Returns `(gpu_va, hit)` for an unpacked 16-bit index buffer belonging to `address` sub-geometry
    /// `geom_idx`. When `allow_hit` is true, `(title_va, triangles, vertices, turned)` matches, and
    /// the list that recorded `Step::Triangles` has already been handed over to a queue ([`ran`]) —
    /// or is `list` itself — returns `(va, true)` so the unpack dispatch can be skipped on
    /// `PERFORM_UPDATE` refits.
    pub(super) fn cached_ib(&self, address: u64, geom_idx: usize, key: (u64, u32, u32, bool), bytes: u64, allow_hit: bool, list: u64) -> Option<(u64, bool)> {
        if !self.holds(address) || bytes == 0 {
            return None;
        }
        if allow_hit && let Some(va) = self.cached_ib_hit(address, geom_idx, key, bytes, list) {
            return Some((va, true));
        }
        let at = address - self.structures.va;
        let now = self.frame.load(Relaxed);
        let mut taken = self.taken();
        let t = taken.get_mut(&at)?;
        if t.unpacked_ibs.len() <= geom_idx {
            t.unpacked_ibs.resize(geom_idx + 1, None);
        }
        if let Some(old) = t.unpacked_ibs[geom_idx].take() {
            self.ib_cache.leave(old.off, old.bytes, now);
        }
        let off = self.ib_cache.take(bytes).ok()?;
        let ready = pending_ib_ready(list);
        t.unpacked_ibs[geom_idx] = Some(CachedIb { key, off, bytes, list, ready });
        Some((self.ib_cache.va + off, false))
    }

    /// Releases any previously cached unpacked index buffers for `address`.
    pub(super) fn clear_cached_ibs(&self, address: u64) {
        if !self.holds(address) {
            return;
        }
        let at = address - self.structures.va;
        if !self.inspect(|taken| taken.get(&at).is_some_and(|t| !t.unpacked_ibs.is_empty())) {
            return;
        }
        let now = self.frame.load(Relaxed);
        if let Some(t) = self.taken().get_mut(&at) {
            for entry in t.unpacked_ibs.drain(..).flatten() {
                self.ib_cache.leave(entry.off, entry.bytes, now);
            }
        }
    }

    /// For a structure of instances: where in the pool it is said where each one's triangles are.
    pub(super) fn beside(&self, address: u64) -> Option<u64> {
        self.inspect(|taken| taken.get(&address.wrapping_sub(self.structures.va))?.beside.map(|(place, _)| place))
    }

    /// Acquires the single shared graphics-queue RT build scratch buffer with capacity for at least
    /// `bytes`, starting at 64 MiB (`SHARED_GRAPHICS_BENCH`) and growing on demand. Any replaced
    /// smaller buffer is retired strictly after all active leases drop and GPU completion is verified
    /// via [`Self::poll_retired_shared_bench`]. Returns `(bench, allocated_new)`.
    pub(super) fn shared_bench(&self, bytes: u64) -> Result<(Arc<SharedBench>, bool), String> {
        {
            let state = self.shared_bench.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(current) = &state.current
                && bytes <= current.bytes
            {
                return Ok((current.clone(), false));
            }
        }
        let target = shared_bench_size(bytes);
        let buffer = own_buffer(&self.device, target)?;
        // SAFETY: plain GPU VA query on a freshly created default-heap buffer.
        let va = unsafe { buffer.GetGPUVirtualAddress() };
        let made = Arc::new(SharedBench { buffer, va, bytes: target });
        let (chosen, allocated, unused) = {
            let mut state = self.shared_bench.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(current) = &state.current
                && bytes <= current.bytes
            {
                (current.clone(), false, Some(made))
            } else {
                if let Some(old) = state.current.replace(made.clone()) {
                    state.retired.push(RetiredSlot { item: old, cutoff: None });
                    self.has_retired_shared_bench.store(true, Release);
                }
                (made, true, None)
            }
        };
        // Drop any redundant allocation off-lock.
        drop(unused);
        Ok((chosen, allocated))
    }

    /// Lock-free check for whether any grown shared graphics-queue bench is awaiting GPU completion.
    #[inline]
    pub(super) fn has_retired_shared_bench(&self) -> bool {
        self.has_retired_shared_bench.load(Acquire)
    }

    /// Releases grown shared graphics-queue benches strictly after every active recorder lease is
    /// dropped and `through(cutoff)` confirms all lists opened at or before `cutoff` completed on GPU.
    pub(super) fn poll_retired_shared_bench(&self, through: impl Fn(Instant) -> bool) -> usize {
        if !self.has_retired_shared_bench.load(Acquire) {
            return 0;
        }
        let done = {
            let mut state = self.shared_bench.lock().unwrap_or_else(|e| e.into_inner());
            let done = poll_retired_slots(&mut state.retired, Instant::now(), through);
            if state.retired.is_empty() {
                self.has_retired_shared_bench.store(false, Release);
            }
            done
        };
        let count = done.len();
        if count == 0 {
            return 0;
        }
        let buffers: Vec<ID3D12Resource> = done.into_iter().filter_map(|b| Arc::try_unwrap(b).ok().map(|b| b.buffer)).collect();
        if buffers.is_empty() {
            return count;
        }
        if let Some(reaper) = &self.reaper
            && !super::card::short()
        {
            let back = reaper.buffers(buffers);
            drop(back);
            return count;
        }
        match &self.drops {
            Some(drops) => drops.release(buffers),
            None => drop(buffers),
        }
        count
    }

    /// VIPT caches addresses across lists. Check the build, kind and table under
    /// one guard so address reuse cannot pair a TLAS with a BLAS's triangle data.
    pub(super) fn built_instances(&self, address: u64) -> Option<u64> {
        self.inspect(|taken| taken.get(&address.wrapping_sub(self.structures.va))?.built_instances())
    }

    /// A buffer the lists recorded so far still use.
    pub(super) fn no_longer(&self, buffer: ID3D12Resource) {
        self.old.lock().unwrap_or_else(|e| e.into_inner()).push((self.frame.load(Relaxed), buffer));
    }

    pub(super) fn frame(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        // Windows is asked at most once a frame, and only if one of them has memory to give back.
        let tight = LazyCell::new(super::field::pressure_trim);
        self.structures.collect(now, || *tight);
        self.pool.collect(now, || *tight);
        self.ib_cache.collect(now, || *tight);
        // (The lock goes at the end of the statement. Recorders that give a buffer up do not wait until others are freed.)
        let done: Vec<_> = self.old.lock().unwrap_or_else(|e| e.into_inner()).extract_if(.., |(since, _)| *since + super::field::FRAMES <= now).map(|(_, buffer)| buffer).collect();
        if done.is_empty() {
            return;
        }
        if let Some(reaper) = &self.reaper && !super::card::short() {
            let back = reaper.buffers(done);
            if !back.is_empty() {
                // These have already aged through FRAMES. Retry on the next
                // sweep, without another grace period or a synchronous release.
                self.old.lock().unwrap_or_else(|e| e.into_inner()).extend(back.into_iter().map(|buffer| (0, buffer)));
            }
            return;
        }
        match &self.drops {
            Some(drops) => drops.release(done),
            None => drop(done),
        }
    }

    /// The buffers programs look a hit's triangle up in, for files: what their names end in, and the bytes that are used.
    pub(super) fn all(&self) -> [(&'static str, &ID3D12Resource, u64); 2] {
        [("-corners.bin", self.pool.resource(), self.pool.end()), ("-places.bin", &self.places.resource, self.places.bytes)]
    }

    /// Every structure in a line: its address, how much memory it has, what it was built as, and what is kept beside it.
    pub(super) fn text(&self) -> String {
        let mut lines: Vec<(u64, Taken)> = self.inspect(|taken| taken.iter().map(|(&at, t)| (at, t.clone())).collect());
        lines.sort_unstable_by_key(|(at, _)| *at);
        let mut text = format!("from {:#x}\n", self.structures.va);
        for (at, t) in lines {
            let built = t.built.map_or("not built".into(), |b| format!("flags {:#x}{}", b.flags, if b.small { " made smaller" } else { "" }));
            let beside = t.beside.map_or("nothing beside".into(), |(place, bytes)| format!("beside {place:#x}+{bytes:#x}"));
            text.push_str(&format!("{:#x} {:#x} {built} {beside}\n", self.structures.va + at, t.len));
        }
        text
    }

    /// Bytes of memory the structures have, and the triangles kept beside them.
    pub(super) fn bytes_there(&self) -> u64 {
        self.structures.bytes().1 + self.pool.bytes().1
    }

    /// The counters in one line.
    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let (mut alive, mut pieces, mut instead, mut built) = (0u64, 0u64, 0u64, 0u64);
        self.inspect(|taken| {
            for t in taken.values() {
                alive += 1;
                pieces += if t.dealt { t.len } else { 0 };
                instead += if t.instead.is_some() { t.len } else { 0 };
                built += u64::from(t.built.is_some());
            }
        });
        let stretch: u64 = self.dealt().stretches.iter().map(|s| s.1).sum();
        let ((taken, memory), (kept, pool)) = (self.structures.bytes(), self.pool.bytes());
        format!(
            "structures: {} built ({} of the game's files, {} in place of an update), {} brought up to date, {} of instances ({} instances), {} made smaller; {} buffers unpacked, \
             {} triangles kept; {} lists of builds beside the graphics queue with {} KiB copied for them, {} times in its order; {alive} there ({built} built), {} MiB in pieces of the engine's {} MiB, {} MiB in all with {} MiB of memory, triangles beside them {} of {} MiB; \
             {} sizes asked, {} taken, {} given back, {} without memory; {} of files given an address of their own, {} dropped whose address was another's by then; {} times one was named before it was built; \
             build calls: {} compute context, {} graphics with async off, {} captured, {} without a compute queue, {} eligible for async{}; \
             {} file builds with matching metadata, packed indices reused {} on builds and {} on refits; \
             {} of those made smaller kept their full size, {} had no room for it; {} updates of such copies, full or smaller; {} MiB among all others in place of pieces; \
             float3 dispatches={} checked={} transforms_reused={} rt_enabled={} f32_enabled={} delta_enabled={} stream_enabled={} stream_batches={} stream_runs={} stream_full={}",
            n(&c.built),
            n(&c.of_files),
            n(&c.anew),
            n(&c.updated),
            n(&c.of_instances),
            n(&c.instances),
            n(&c.made_small),
            n(&c.unpacked),
            n(&c.triangles),
            n(&c.apart),
            n(&c.copied) >> 10,
            n(&c.in_line),
            pieces >> 20,
            stretch >> 20,
            taken >> 20,
            memory >> 20,
            kept >> 20,
            pool >> 20,
            n(&c.asked),
            n(&c.taken),
            n(&c.given_back),
            n(&c.refused),
            n(&c.reassigned),
            n(&c.lost),
            n(&c.early),
            n(&c.on_compute),
            n(&c.disabled),
            n(&c.listed),
            n(&c.no_queue),
            n(&c.eligible),
            c.corners.line(),
            n(&c.repeated_files),
            n(&c.indices_reused[0]),
            n(&c.indices_reused[1]),
            n(&c.kept_whole),
            n(&c.no_room),
            n(&c.small_updated),
            instead >> 20,
            n(&c.f32_runs),
            n(&c.position_runs),
            n(&c.reused_transforms),
            self.on,
            self.positions_f32.is_some(),
            self.position_delta,
            self.position_stream.is_some(),
            self.position_stream.as_ref().map_or(0, |s| s.batches.load(Relaxed)),
            self.position_stream.as_ref().map_or(0, |s| s.runs.load(Relaxed)),
            self.position_stream.as_ref().map_or(0, |s| s.full.load(Relaxed)),
        )
    }
}

fn serves(have: u64, beside: u64) -> bool {
    beside != 0 && have >= beside && have <= 2 * beside.next_multiple_of(4096)
}

#[test]
fn vipt_requires_a_built_tlas_at_a_reused_address() {
    let mut taken = Taken { beside: Some((64, 512)), ..Default::default() };
    assert_eq!(taken.built_instances(), None);
    taken.built = Some(Built { flags: 0, sum: 42, small: false });
    assert_eq!(taken.built_instances(), Some(64));
    taken.geometry = true;
    assert_eq!(taken.built_instances(), None);
    taken.geometry = false;
    taken.beside = None;
    assert_eq!(taken.built_instances(), None);
}

#[test]
fn recording_workers_share_the_same_built_structure_and_compaction_room() {
    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let mapper = Mapper::new(&gpu.device).unwrap();
    let r = Rays::new(&gpu.device, &mapper).unwrap();
    let file = Owner { record: 22, source: 200 };
    let (a, b) = (r.take_for(4096, Some(file)).unwrap(), r.take(2048).unwrap());
    assert_eq!(r.known(a + ALIGN, file), !owners() && !separate_addresses());
    assert!(r.known(a, file) && r.compaction(a, b).is_none());
    let built = Built { flags: ALLOW_COMPACTION, sum: 42, small: false };
    let beside = r.built(a, built, 1024, false);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..256 {
                    assert_eq!(r.updated(a, built, 1024, false), beside);
                    assert_eq!(r.compaction(a, b), Some((built, 2048)));
                    assert_eq!(r.beside(a), Some(u64::from(beside)));
                }
            });
        }
    });
    let changed = Built { sum: 43, ..built };
    assert_eq!(r.updated(a, changed, 512, false), beside);
    assert_eq!(r.at(a), Some((4096, Some(changed))));
    assert_ne!(r.updated(a, changed, 8192, false), beside);
    // A TLAS needs a private instance table, but must never publish it as geometry.
    let instances = r.updated(a, changed, 8192, true);
    let offset = ((a - r.structures.va) / ALIGN * 4) as usize;
    // SAFETY: the test owns this mapping and all recording workers have joined.
    let entry = || unsafe { ((r.places.cpu + offset) as *const u32).read() };
    assert_eq!(entry(), NOWHERE);
    assert_eq!(r.updated(a, changed, 8188, true), instances);
    let larger = r.updated(a, changed, 16384, true);
    assert_ne!(larger, instances);
    assert_eq!(entry(), NOWHERE);
    assert_eq!(r.updated(a, changed, 16384, false), larger);
    assert_eq!(entry(), larger);
    assert!(r.file_back(a, "test"));
    assert!(r.compaction(a, b).is_none());
    assert!(r.given_back(b, "test"));
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Whether the card is one of NVIDIA's. (Its driver may stop for good where a structure that can be made smaller is brought up to date as one.)
fn keeps_whole(nvidia: bool, wine: bool, setting: Option<&str>) -> bool {
    nvidia && wine && setting.is_none_or(|s| s.trim() != "0")
}

#[test]
fn updated_structures_stay_whole_on_nvidia_under_wine_alone() {
    assert!(keeps_whole(true, true, None) && keeps_whole(true, true, Some("1")));
    assert!(!keeps_whole(true, true, Some(" 0 ")));
    assert!(!keeps_whole(true, false, Some("1")) && !keeps_whole(false, true, None));
}

fn of_nvidia(device: &ID3D12Device) -> bool {
    // SAFETY: plain queries.
    unsafe {
        let of = |f: IDXGIFactory4| f.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid())?.GetDesc1();
        CreateDXGIFactory1().and_then(of).is_ok_and(|d| d.VendorId == 0x10DE)
    }
}

/// What a structure takes on a card that builds none: the engine keeps memory for it, and nobody ever fills or reads it.
const NOBODY: u64 = 1024;

/// What the structure without instances holds on AMD's cards: a structure of one triangle that no ray meets, still to be built.
struct Far {
    /// Where the triangle's structure goes.
    bottom: u64,
    /// The instance of it; [`super::vendor::INSTANCE`] before that the corners.
    instances: u64,
    scratch: ID3D12Resource,
    /// (Until the card has read them.)
    _corners: ID3D12Resource,
}

fn far_under(device: &ID3D12Device, own: &ID3D12Device5, structures: &Field) -> Result<Far, String> {
    use super::vendor::{INSTANCE, far_triangle, geometry};
    let what = "the corners of a triangle no ray meets";
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: 256,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut made) }.map_err(err(what))?;
    let corners = made.ok_or(what)?;
    // SAFETY: a live buffer.
    let at = unsafe { corners.GetGPUVirtualAddress() };
    let geometry = [geometry(at)];
    let [bytes, notes, _] = ask(own, &inputs(BOTTOM, FAST_TRACE, 1, 0, &geometry));
    let bottom = structures.va + structures.take(bytes)?;
    let bytes = far_triangle(bottom);
    // SAFETY: a buffer of ours the CPU writes, larger than that, which nobody reads yet.
    unsafe {
        let mut data = std::ptr::null_mut();
        corners.Map(0, None, Some(&mut data)).map_err(err(what))?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data.cast::<u8>(), bytes.len());
        corners.Unmap(0, None);
    }
    Ok(Far { bottom, instances: at + INSTANCE, scratch: own_buffer(device, notes)?, _corners: corners })
}

/// Builds a structure without instances, and waits for it: its address.
fn empty(device: &ID3D12Device, own: &ID3D12Device5, queue: &ID3D12CommandQueue, structures: &Field, mapper: &Mapper) -> Result<u64, String> {
    // (AMD's: one triangle that no ray meets, [`super::vendor`].)
    let far = if super::vendor::triangle() { Some(far_under(device, own, structures)?) } else { None };
    let of = inputs(TOP, FAST_TRACE, far.is_some().into(), far.as_ref().map_or(0, |f| f.instances), &[]);
    let [bytes, notes, _] = ask(own, &of);
    let at = structures.va + structures.take(bytes)?;
    let scratch = own_buffer(device, notes)?;
    // SAFETY: a list of our own with one build into memory of ours, run to its end before anything of it goes.
    unsafe {
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(err("an allocator"))?;
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).map_err(err("a list"))?;
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: at,
            Inputs: of,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        if let Some(far) = &far {
            let geometry = [super::vendor::geometry(far.instances - super::vendor::INSTANCE)];
            let under = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: far.bottom,
                Inputs: inputs(BOTTOM, FAST_TRACE, 1, 0, &geometry),
                SourceAccelerationStructureData: 0,
                ScratchAccelerationStructureData: far.scratch.GetGPUVirtualAddress(),
            };
            list.BuildRaytracingAccelerationStructure(&under, None);
            super::vendor::built(&list);
        }
        list.BuildRaytracingAccelerationStructure(&desc, None);
        list.Close().map_err(err("the empty structure's list"))?;
        mapper.before(queue)?;
        queue.ExecuteCommandLists(&[Some(list.cast().map_err(err("a list"))?)]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("a fence"))?;
        queue.Signal(&fence, 1).map_err(err("a signal"))?;
        fence.SetEventOnCompletion(1, Default::default()).map_err(err("a wait"))?;
        device.GetDeviceRemovedReason().map_err(err("the card, after an empty structure"))?;
    }
    Ok(at)
}

pub(super) const POSITIONS_F32: &[u8] = include_bytes!("../../shaders/rays_positions_f32.dxil");

#[cfg(test)]
#[path = "rays_tests.rs"]
mod tests;

#[cfg(test)]
mod vector_tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    /// Run the two embedded programs on the same SRVs, with disjoint, identically initialized
    /// outputs. Compare all bytes, including untouched pool headers, padding and the second UAV.
    fn compare(gpu: &Gpu, which: Program) -> impl Fn(&[u32], &[u32], &[u32], u32, usize, usize) {
        compare_pair(gpu, which, [CODE[which as usize], VECTOR_CODE[which as usize].1])
    }

    fn compare_pair(gpu: &Gpu, which: Program, binaries: [&[u8]; 2]) -> impl Fn(&[u32], &[u32], &[u32], u32, usize, usize) {
        // SAFETY: the original binary contains the shared root signature.
        let signature = unsafe { gpu.device.CreateRootSignature(0, CODE[0]) }.unwrap();
        let programs = binaries.map(|bytes| pipeline(&gpu.device, &signature, bytes).unwrap());
        move |source, other, constants, threads, out, beside| {
            let second = source.len().next_multiple_of(4);
            let mut input = source.to_vec();
            input.resize(second, 0);
            input.extend_from_slice(other);
            let bytes: Vec<_> = input.iter().flat_map(|w| w.to_le_bytes()).collect();
            let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
            gpu.write_buffer(&from, 0, &bytes);
            let offset = 4 * out.next_multiple_of(4) + 16;
            let size = offset + 4 * beside.next_multiple_of(4) + 16;
            let to = own_buffer(&gpu.device, 2 * size as u64).unwrap();
            gpu.write_buffer(&to, 0, &vec![0xcd; 2 * size]);
            // SAFETY: all root addresses are aligned, inputs live through execution, and the UAV regions are disjoint.
            gpu.run(|list| unsafe {
                list.SetComputeRootSignature(&signature);
                list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
                list.SetComputeRootShaderResourceView(1, from.GetGPUVirtualAddress());
                list.SetComputeRootShaderResourceView(2, from.GetGPUVirtualAddress() + 4 * second as u64);
                for (i, program) in programs.iter().enumerate() {
                    let base = to.GetGPUVirtualAddress() + (i * size) as u64;
                    list.SetPipelineState(program);
                    list.SetComputeRootUnorderedAccessView(3, base);
                    list.SetComputeRootUnorderedAccessView(4, base + offset as u64);
                    list.Dispatch(threads.div_ceil(64).max(1), 1, 1);
                }
            });
            let bytes = gpu.read_buffer(&to, 0, 2 * size as u64);
            let (original, vector) = bytes.split_at(size);
            if let Some(n) = original.iter().zip(vector).position(|(a, b)| a != b) {
                panic!("{which:?} {constants:x?} byte {n}: original {:02x}, vector {:02x}", original[n], vector[n]);
            }
            let said = gpu.complaints();
            assert!(said.is_empty(), "{}", said.join(" | "));
        }
    }

    fn gpu() -> Option<Gpu> {
        let gpu = Gpu::get();
        if std::env::var("TEQUILA_REQUIRE_TEST_GPU").as_deref() == Ok("1") {
            assert!(gpu.is_some(), "D3D12 GPU required");
        }
        let gpu = gpu?;
        if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer required");
        }
        Some(gpu)
    }

    #[test]
    fn packed_geometry_matches_the_original_bytes() {
        let Some(gpu) = gpu() else { return };
        let triangles = compare(&gpu, Program::Triangles);
        let corners = compare(&gpu, Program::Corners);
        for shift in 0..4 {
            let at = 4 * shift;
            // One block starts above 65535. Include an invalid block, missing halves, odd counts and a short last wave.
            let mut input = vec![0; shift as usize];
            input.extend([2, 259, 0, 0, 1, 0, 0, 1 << 14, 3, 0, 0]);
            input.extend((0..259).map(|i| ((i % 3) << 21) | ((i * 7919) & 0x1fffff)));
            let numbers = 4 * input.len() as u32;
            input.extend((0..32834u32).map(|i| i.wrapping_mul(0x8731_7a45)));
            for end in [at, at + 4, numbers - 4, numbers, numbers + 8, 4 * input.len() as u32] {
                for count in [127u32, 263] {
                    let threads = count.div_ceil(2);
                    triangles(&input, &[0], &[count, at, end, 60000, shift & 1], threads, 3 * threads as usize, 0);
                }
            }
            let stride = 8 + 4 * shift;
            let mut input = vec![0; shift as usize];
            input.extend([-1.125f32, 3.7, 0.01].map(f32::to_bits));
            input.push(shift);
            input.extend([0.037f32, -0.003, 1.23, 0.0].map(f32::to_bits));
            input.extend((0..131 * stride / 4).map(|i| i.wrapping_mul(0xf31a_b28d)));
            let full = 4 * input.len() as u32;
            for end in [at, at + 12, at + 24, at + 28, at + 36, full - stride + 4, full] {
                corners(&input, &[0], &[131, at, end, stride, 0], 131, 3 * 131, 0);
            }
            input[shift as usize] = f32::NAN.to_bits();
            corners(&input, &[0], &[131, at, full, stride, 0], 131, 3 * 131, 0);
        }
    }

    #[test]
    fn position_pool_float3_is_byte_identical() {
        let Some(gpu) = gpu() else { return };
        let check = compare_pair(&gpu, Program::Positions, [VECTOR_CODE[Program::Positions as usize].1, POSITIONS_F32]);
        let source: Vec<_> = (0..1024u32).map(|i| i.wrapping_mul(0xb127_faa3)).collect();
        let indices: Vec<_> = (0..256u32).map(|i| (i * 113) % 211).collect();
        let halves: Vec<_> = indices.chunks_exact(2).map(|w| w[0] | w[1] << 16).collect();
        for count in [0, 1, 63, 64, 65, 67] {
            for (stride, offset) in [(12, 4), (16, 0)] {
                for (width, at, numbers) in [(0, 0, &indices), (2, 0, &halves), (2, 2, &halves), (4, 12, &indices)] {
                    let mut words = [0.7f32, -1.1, 1.3, 0.9, 3.5, 0.33, -0.8, 5.0, 2.3, 9.8, 4.0, -0.2].map(f32::to_bits).to_vec();
                    words.extend([count, 0, 0, 1, 6, stride, offset, 193, width, at, 16, count]);
                    check(&source, numbers, &words, count, 8 + 9 * 67, 0);
                }
            }
        }
    }

    #[test]
    fn position_pool_matches_for_all_formats_and_index_widths() {
        let Some(gpu) = gpu() else { return };
        let positions = compare(&gpu, Program::Positions);
        let input: Vec<_> = (0..1024u32).map(|i| i.wrapping_mul(0xb127_faa3)).collect();
        let indices: Vec<_> = (0..256u32).map(|i| (i * 113) % 211).collect();
        let halves: Vec<_> = indices.chunks_exact(2).map(|w| w[0] | w[1] << 16).collect();
        for (format, stride, offset) in [
            (6, 12, 4), (6, 16, 0), (10, 8, 2), (11, 8, 0), (13, 8, 6), (13, 8, 1), (34, 4, 2), (35, 4, 4), (37, 4, 0),
            (24, 4, 8), (28, 4, 3), (28, 4, 1), (31, 4, 0), (31, 4, 2), (49, 2, 1), (51, 2, 0),
        ] {
            for (width, at, numbers) in [(0, 0, &indices), (2, 0, &halves), (2, 2, &halves), (4, 12, &indices)] {
                let mut words = [0.7f32, -1.1, 1.3, 0.9, 3.5, 0.33, -0.8, 5.0, 2.3, 9.8, 4.0, -0.2].map(f32::to_bits).to_vec();
                // Nontrivial transform, out-of-range indices, and a nonzero pool offset.
                words.extend([67, 3, 1, 2, format, stride, offset, 193, width, at, 16, 70]);
                positions(&input, numbers, &words, 67, 8 + 9 * 70, 0);
            }
        }
    }

    #[test]
    fn instance_descriptions_and_answers_match_across_a_32_bit_carry() {
        let Some(gpu) = gpu() else { return };
        let instances = compare(&gpu, Program::Instances);
        let base = 0x71_ffff_fc00u64;
        let table = [NOWHERE, UNKEPT, 0, 0x100, 0x500, 0x600, 0x800, 0x900];
        let mut input = vec![0; 3];
        for i in 0..145u32 {
            let address = match i % 12 {
                8 => base - 256,
                9 => base + 8 * 256,
                10 => base + 4,
                11 => base + (1 << 32) + 512,
                n => base + 256 * u64::from(n),
            };
            let mut row = [i.wrapping_mul(0x832e_ac97); 16];
            if i % 5 == 0 {
                row[i as usize % 12] = [0x7fc00001, 0xff800000, 0x7f800000, 0xff800001][i as usize % 4];
            }
            row[14] = address as u32;
            row[15] = (address >> 32) as u32;
            input.extend(row);
        }
        for answers in [16, NOWHERE] {
            for entries in [0, table.len() as u32] {
                instances(&input, &table, &[145, 12, answers, base as u32, (base >> 32) as u32, entries], 145, 4 + 145, 16 * 145);
            }
        }
    }
}

#[test]
fn inline_build_barriers_cover_unpacking_and_the_position_pass() {
    for compute in [false, true] {
        let b = scoped(Edge::BeforeBuild, compute);
        // ALL_SHADING on a direct list includes compute, but has its own bit.
        let mut before = b.SyncBefore;
        if before & D3D12_BARRIER_SYNC_ALL_SHADING == D3D12_BARRIER_SYNC_ALL_SHADING {
            before |= D3D12_BARRIER_SYNC_COMPUTE_SHADING;
        }
        for (dispatch, copy) in [(true, false), (false, true), (true, true)] {
            let u = scoped(Edge::Unpacked { dispatch, copy }, compute);
            assert_eq!(before & u.SyncBefore, u.SyncBefore);
            assert_eq!(b.SyncAfter & u.SyncAfter, u.SyncAfter);
            assert_eq!(b.AccessBefore & u.AccessBefore, u.AccessBefore);
            assert_eq!(b.AccessAfter & u.AccessAfter, u.AccessAfter);
        }
        // Positions reads the same SRVs as the BLAS and writes a separate UAV.
        // Both must finish before the next scratch use or a shader reading the pool.
        let done = scoped(Edge::Built, compute);
        let stages = D3D12_BARRIER_SYNC_COMPUTE_SHADING | D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE;
        let access = D3D12_BARRIER_ACCESS_SHADER_RESOURCE | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE;
        assert_eq!(done.SyncBefore & stages, stages);
        assert_eq!(done.AccessBefore & access, access);
        let readers = if compute { D3D12_BARRIER_SYNC_COMPUTE_SHADING } else { D3D12_BARRIER_SYNC_ALL_SHADING };
        assert_eq!(done.SyncAfter & readers, readers);
        assert_eq!(done.AccessAfter & D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);
    }
}

#[test]
fn build_barriers_close_on_both_kinds_of_list() {
    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    println!("ray barrier validation, debug layer active: {}", gpu.device.cast::<ID3D12InfoQueue>().is_ok());
    for compute in [false, true] {
        let kind = if compute { D3D12_COMMAND_LIST_TYPE_COMPUTE } else { D3D12_COMMAND_LIST_TYPE_DIRECT };
        // SAFETY: a fresh list of the given kind with its own allocator, never submitted.
        unsafe {
            let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, kind, &allocator, None).unwrap();
            for edge in [
                Edge::Unpacked { dispatch: true, copy: false },
                Edge::Unpacked { dispatch: false, copy: true },
                Edge::Unpacked { dispatch: true, copy: true },
                Edge::BeforeBuild, Edge::Built, Edge::Compacted, Edge::SizesCopied,
            ] {
                emit(&list, &[scoped(edge, compute)]);
            }
            let closed = list.Close();
            let said = gpu.complaints();
            assert!(closed.is_ok() && said.is_empty(), "{closed:?} {said:?}");
        }
    }
}

#[test]
fn shared_graphics_scratch_sizing_starts_at_64mib_and_rounds_pow2() {
    assert_eq!(SHARED_GRAPHICS_BENCH, 64 << 20);
    assert_eq!(shared_bench_size(0), 64 << 20);
    assert_eq!(shared_bench_size(1), 64 << 20);
    assert_eq!(shared_bench_size(32 << 20), 64 << 20);
    assert_eq!(shared_bench_size(64 << 20), 64 << 20);
    assert_eq!(shared_bench_size((64 << 20) + 1), 128 << 20);
    assert_eq!(shared_bench_size(96 << 20), 128 << 20);
    assert_eq!(shared_bench_size(128 << 20), 128 << 20);
    assert_eq!(shared_bench_size((128 << 20) + 1), 256 << 20);
}

#[test]
fn retired_shared_bench_waits_for_leases_and_gpu_fence_before_drop() {
    let t0 = Instant::now();
    let t1 = t0 + std::time::Duration::from_millis(10);
    let t2 = t1 + std::time::Duration::from_millis(10);
    let old = Arc::new(64u64 << 20);
    let recorder_lease = old.clone();
    let mut retired = vec![RetiredSlot { item: old, cutoff: None }];

    // Active recorder lease prevents stamping a GPU completion cutoff.
    assert!(poll_retired_slots(&mut retired, t0, |_| panic!("must not check fence while leased")).is_empty());
    assert_eq!(retired.len(), 1);
    assert!(retired[0].cutoff.is_none());

    // Dropping the lease stamps cutoff = t1, but an incomplete GPU fence must still keep the buffer alive.
    drop(recorder_lease);
    assert!(poll_retired_slots(&mut retired, t1, |when| {
        assert_eq!(when, t1);
        false
    }).is_empty());
    assert_eq!(retired.len(), 1);
    assert_eq!(retired[0].cutoff, Some(t1));

    // Subsequent polls preserve cutoff = t1 (never reset forward) until GPU completes.
    assert!(poll_retired_slots(&mut retired, t2, |when| when < t1).is_empty());
    assert_eq!(retired[0].cutoff, Some(t1));

    // Once GPU fence passes t1, the retired bench is extracted cleanly for off-lock release.
    let done = poll_retired_slots(&mut retired, t2, |when| when <= t1);
    assert!(retired.is_empty());
    assert_eq!(done.len(), 1);
    assert_eq!(*done[0], 64 << 20);
}

#[test]
fn shared_graphics_bench_reuses_grows_and_fence_retires_on_gpu() {
    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let mapper = Mapper::new(&gpu.device).unwrap();
    let r = Rays::new(&gpu.device, &mapper).unwrap();

    // First acquisition allocates 64 MiB; second graphics caller reuses the exact same VA.
    let (a, alloc_a) = r.shared_bench(1).unwrap();
    let (b, alloc_b) = r.shared_bench(SHARED_GRAPHICS_BENCH).unwrap();
    assert!(alloc_a && !alloc_b);
    assert_eq!((a.va, a.bytes, b.va, b.bytes), (b.va, SHARED_GRAPHICS_BENCH, a.va, SHARED_GRAPHICS_BENCH));
    assert!(!r.has_retired_shared_bench());

    // Growth above 64 MiB allocates 128 MiB and moves the 64 MiB bench to fence-tracked retirement.
    let (grown, alloc_g) = r.shared_bench(SHARED_GRAPHICS_BENCH + 1).unwrap();
    assert!(alloc_g);
    assert_ne!(grown.va, a.va);
    assert_eq!(grown.bytes, 2 * SHARED_GRAPHICS_BENCH);
    assert!(r.has_retired_shared_bench());
    assert_eq!(r.shared_bench(1).unwrap().0.va, grown.va);

    // While leases `a` and `b` are still held, retirement cannot proceed.
    assert_eq!(r.poll_retired_shared_bench(|_| true), 0);
    assert!(r.has_retired_shared_bench());

    // Dropping leases allows stamping the cutoff, but an uncompleted GPU fence still holds it.
    drop((a, b));
    assert_eq!(r.poll_retired_shared_bench(|_| false), 0);
    assert!(r.has_retired_shared_bench());

    // Once GPU completion is signaled, the 64 MiB predecessor retires cleanly.
    assert_eq!(r.poll_retired_shared_bench(|_| true), 1);
    assert!(!r.has_retired_shared_bench());
    assert!(gpu.complaints().is_empty());
}
