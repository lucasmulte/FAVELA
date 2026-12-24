// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente indice do RT (23/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_UPDATES_LEAN=1` (off unless given; needs `LARP_RT_BUILD_MERGE`, on; does nothing with
//! `LARP_RT_AHEAD` or `LARP_RT_TRAIL`, which take the same calls, nor where updates are recorded
//! otherwise ([`otherwise`]): on every card of AMD's, with `LARP_RT_BUILD_CENSUS`, in an engine
//! built with the feature `diagnostics`): the title's updates of standing bottom levels are made
//! ready, held and recorded with only what an update changes.
//!
//! An update moves vertices. Its structure keeps its place, its size, its copy of positions and
//! the layer's record of it, and its counts and formats are those of the build it stands on. The
//! layer went over all of that again at each of 945 updates a frame (the balcony, 22/12), on the
//! title's thread whose turn it was: some fifteen reads of title memory a geometry, the driver
//! asked for the sizes, the title's arena for the range, the scratch's host copy looked for, ten
//! searches of the records, the record made anew and six small allocations, to hold an update
//! and then record two or three commands. Here:
//!
//! - **The call** ([`Call::make`]): its descriptions are read at one go and the geometries of a
//!   structure at one, and become what the functions every build uses make of them
//!   ([`trail::described`], [`geometry`]). The sizes are the driver's of the same shape, asked for
//!   once ([`sizes`]: D3D12 looks at no address for them but whether it is null). The place is
//!   where the structure stands ([`Call::places`], as `LARP_RT_AHEAD` has it: an update in place
//!   writes the bytes it stands in, whatever more the title gave it). The scratch's host copy is
//!   looked for once a call ([`Call::scratches`]), and the length of a packed index buffer read
//!   once a making of the piece it lies in ([`packed`]).
//! - **What is held** ([`Batch`]) is flat: the updates, their geometries, what is to be decoded,
//!   one row each for all of them, whose memory the next batch has again ([`Batch::spare`]).
//! - **The recording** ([`record`]) finds each record once, writes the three fields in it an
//!   update can change ([`updated`]), and holds the memory of all for the list as one thing.
//!
//! **What the card gets is the same**, command by command: the same passes with the same
//! constants, the same builds in the same order, at the same flush ([`Batch::give`]), behind the
//! same barriers, which one function records for both ([`wait_for_inputs`], [`wait_before_builds`],
//! [`wait_for_builds`]). What is not such an update, or finds no memory, goes the old way whole,
//! and where builds held the old way wait already, the new ones join them as jobs, counted
//! ([`Batch::into_jobs`]). One count of the layer's report is not kept: the updates whose compacted
//! size changed. The tests run both recordings on a list of no card's (`lean/on_a_list.rs`).
//!
//! `LARP_RT_UPDATES_LEAN=check` records the old way, makes the same updates this way beside it,
//! and counts in what the two are not the same ([`check`]): not for times.

use super::hold::Taken;
use super::trail::{WHYS, Why};
use super::*;
use crate::host::{FastMap, FastSet};
use std::cell::RefCell;
use std::hash::Hasher;
use std::sync::RwLock;
use std::time::Instant;

pub(super) mod check;

/// How the title's updates go: as they always did, lean, or both ways to compare them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Old,
    Lean,
    Check,
}

/// `LARP_RT_UPDATES_LEAN`, whether it is on (`asked`) or `check`; `free`: nothing else takes the
/// calls or records them otherwise.
fn way_of(asked: bool, check: bool, free: bool) -> Way {
    match (free, check, asked) {
        (true, true, _) => Way::Check,
        (true, false, true) => Way::Lean,
        _ => Way::Old,
    }
}

/// What `LARP_RT_UPDATES_LEAN` says: whether it is on, and whether that is `check`.
fn said() -> (bool, bool) {
    static SAID: OnceLock<(bool, bool)> = OnceLock::new();
    *SAID.get_or_init(|| {
        let check = ahead::check::is_check(std::env::var("LARP_RT_UPDATES_LEAN").ok().as_deref());
        (check || larp_core::switch::on("LARP_RT_UPDATES_LEAN"), check)
    })
}

/// Whether the switch is on, whatever else keeps it from doing anything.
pub(crate) fn asked() -> bool {
    said().0
}

/// Why the updates are recorded otherwise than [`record`] does, if they are: a card that takes them
/// so ([`cards`]), or something that looks at each as it is recorded.
fn otherwise() -> Option<&'static str> {
    let why = [
        (cards::rdna2(), "an RDNA 2 card (LARP_RDNA2_RT)"),
        (cards::update_flags(), "a card of AMD's (LARP_RT_UPDATE_FLAGS)"),
        (census::on(), "LARP_RT_BUILD_CENSUS"),
        (cfg!(feature = "diagnostics"), "an engine built with the feature diagnostics"),
    ];
    why.into_iter().find_map(|(so, why)| so.then_some(why))
}

fn way() -> Way {
    static WAY: OnceLock<Way> = OnceLock::new();
    *WAY.get_or_init(|| {
        let (asked, check) = said();
        if !asked {
            return Way::Old;
        }
        let (merge, others, otherwise) = (hold::on(), ahead::on() || trail::on(), otherwise());
        let way = way_of(asked, check, merge && !others && otherwise.is_none());
        tracing::info!(
            target: "larp_gpu::host",
            ?way,
            merge,
            others,
            otherwise = otherwise.unwrap_or("no"),
            "LARP_RT_UPDATES_LEAN=1: the title's updates of standing bottom levels are made ready, held and recorded with only what an \
             update changes (needs LARP_RT_BUILD_MERGE; does nothing with LARP_RT_AHEAD or LARP_RT_TRAIL, nor where updates are \
             recorded otherwise: a card of AMD's, LARP_RT_BUILD_CENSUS, an engine built with the feature diagnostics)"
        );
        way
    })
}

// ---- the updates held ----

type Info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO;

/// One update.
#[derive(Clone, Copy)]
pub(super) struct One {
    dest: u64,
    flags: u32,
    /// Its geometries in [`Batch::geometries`]: the first, and how many.
    first: u32,
    many: u32,
    /// The buffer its structure lies in, of [`Batch::blocks`], and the bytes it stands in there.
    block: u32,
    size: u64,
    /// The bytes its copy of positions needs, and where in the pool the copy lies, known as it is
    /// recorded.
    copy: u64,
    at: u64,
    /// The host's sizes of it ([`Job::info`]).
    info: Info,
    /// The title's scratch for it ([`Job::scratch`]): none, it gets the layer's.
    scratch: Option<(u64, u64)>,
}

impl One {
    fn geometries(&self) -> std::ops::Range<usize> {
        self.first as usize..(self.first + self.many) as usize
    }

    /// Whether the card writes its compacted size.
    fn sized(&self) -> bool {
        self.flags & ALLOW_COMPACTION != 0
    }

    /// The bytes of the layer's scratch it gets.
    fn own_scratch(&self) -> u64 {
        if self.scratch.is_some() { 0 } else { self.info.UpdateScratchDataSizeInBytes.max(1).next_multiple_of(256) }
    }
}

/// What [`Job::decodes`], [`Job::positions`] and [`Job::transforms`] hold, the geometry by its
/// place in the batch.
type Decode = (u32, (u64, u64), u32, bool, u32);
type Quantised = (u32, (u64, u64), u32, u32);
type Placed = (u32, u64, [u32; 12]);

/// A host copy the updates read, with the title's range of it ([`COPIES`]).
pub(super) type HostCopy = (Arc<crate::shadow::Shadow>, u64, u64);

/// Updates in place of structures that stand, none twice, in the title's order. Each row but the
/// blocks rises with the updates.
#[derive(Default)]
#[cfg_attr(test, derive(Clone))]
pub(super) struct Batch {
    ones: Vec<One>,
    names: FastSet<u64>,
    geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,
    decodes: Vec<Decode>,
    positions: Vec<Quantised>,
    transforms: Vec<Placed>,
    /// The buffers the structures lie in, each once.
    blocks: Vec<ID3D12Resource>,
    /// The span each structure stands in.
    spans: Vec<Option<Arc<Span>>>,
}
// SAFETY: D3D12 objects are free-threaded, and the descriptions name card addresses, not memory of
// a thread.
unsafe impl Send for Batch {}

/// Those of `all`, which rise by their `geometry`, that are of the geometries `of`.
fn within<'a, T>(all: &'a [T], geometry: impl Fn(&T) -> u32, of: &std::ops::Range<usize>) -> &'a [T] {
    let up_to = |end: usize| all.partition_point(|t| (geometry(t) as usize) < end);
    &all[up_to(of.start)..up_to(of.end)]
}

/// Where `block` is in `blocks`, put there if it is not.
fn place_in(blocks: &mut Vec<ID3D12Resource>, block: &ID3D12Resource) -> u32 {
    let at = blocks.iter().rposition(|b| b.as_raw() == block.as_raw()).unwrap_or_else(|| {
        blocks.push(block.clone());
        blocks.len() - 1
    });
    at as u32
}

/// Batches recorded, whose memory the next ones have again.
static SPARE: Mutex<Vec<Batch>> = Mutex::new(Vec::new());
const MOST_SPARE: usize = 4;

impl Batch {
    pub(super) fn is_empty(&self) -> bool {
        self.ones.is_empty()
    }

    /// How many updates.
    pub(super) fn len(&self) -> usize {
        self.ones.len()
    }

    /// Whether one is of the structure `dest`.
    pub(super) fn writes(&self, dest: u64) -> bool {
        self.names.contains(&dest)
    }

    pub(super) fn names(&self) -> impl Iterator<Item = u64> {
        self.ones.iter().map(|o| o.dest)
    }

    fn clear(&mut self) {
        self.ones.clear();
        self.names.clear();
        self.geometries.clear();
        self.decodes.clear();
        self.positions.clear();
        self.transforms.clear();
        self.blocks.clear();
        self.spans.clear();
    }

    /// An empty one, with the memory of one recorded if one is at hand.
    fn spare() -> Batch {
        SPARE.lock().unwrap_or_else(|e| e.into_inner()).pop().unwrap_or_default()
    }

    /// Recorded: its memory is the next one's.
    fn back(mut self) {
        self.clear();
        let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
        if spare.len() < MOST_SPARE {
            spare.push(self);
        }
    }

    /// Adds the geometry `g` as every build has it ([`geometry`]), its transform's bytes `placed`;
    /// the host copies it reads go to `copies`. What is set in it later, as [`shape_of`] has it.
    fn geometry(&mut self, g: Described, placed: Option<[u32; 12]>, copies: &mut Vec<HostCopy>) -> Result<u64, Refusal> {
        let mut cleared = false;
        let (desc, decode, positions, transform, ..) = geometry(g, placed, copies, &mut cleared)?;
        if cleared {
            // (Not one that [`trail::described`] lets in.)
            return Err(Refusal::Unreadable);
        }
        let at = self.geometries.len() as u32;
        let mut later = 0;
        if let Some((from, triangles, swap, bytes)) = decode {
            self.decodes.push((at, from, triangles, swap, bytes));
            later |= INDICES;
        }
        if let Some((from, stride)) = positions {
            // SAFETY: triangle descriptions (`geometry` makes only those).
            let vertices = unsafe { desc.Anonymous.Triangles.VertexCount };
            self.positions.push((at, from, vertices, stride));
            later |= VERTICES;
        }
        if let Some((from, bytes)) = transform {
            self.transforms.push((at, from, bytes));
            later |= TRANSFORM;
        }
        self.geometries.push(desc);
        Ok(later)
    }

    /// `other`'s updates behind these; `other` is empty then.
    pub(super) fn append(&mut self, other: &mut Batch) {
        if self.ones.capacity() == 0 {
            *self = Batch::spare();
        }
        let before = self.geometries.len() as u32;
        for one in &mut other.ones {
            one.first += before;
            one.block = other.blocks.get(one.block as usize).map_or(0, |b| place_in(&mut self.blocks, b));
        }
        self.ones.append(&mut other.ones);
        self.names.extend(other.names.drain());
        self.geometries.append(&mut other.geometries);
        self.decodes.extend(other.decodes.drain(..).map(|d| (d.0 + before, d.1, d.2, d.3, d.4)));
        self.positions.extend(other.positions.drain(..).map(|p| (p.0 + before, p.1, p.2, p.3)));
        self.transforms.extend(other.transforms.drain(..).map(|t| (t.0 + before, t.1, t.2)));
        self.spans.append(&mut other.spans);
        other.blocks.clear();
    }

    /// The jobs [`call_jobs`] makes of these updates, for the old way to record.
    pub(super) fn jobs(&self) -> Vec<Job> {
        let job = |(one, span): (&One, &Option<Arc<Span>>)| {
            let header = Header { top: false, flags: one.flags, count: 0, descs: 0 };
            let mut job = job_of(one.dest, Ok(header), |_, _| Err(Refusal::Unreadable))?;
            let of = one.geometries();
            let in_job = |g: u32| g as usize - of.start;
            job.count = one.many;
            job.geometries = self.geometries[of.clone()].to_vec();
            job.decodes = within(&self.decodes, |d| d.0, &of).iter().map(|d| (in_job(d.0), d.1, d.2, d.3, d.4)).collect();
            job.positions = within(&self.positions, |p| p.0, &of).iter().map(|p| (in_job(p.0), p.1, p.2, p.3)).collect();
            job.transforms = within(&self.transforms, |t| t.0, &of).iter().map(|t| (in_job(t.0), t.1, t.2)).collect();
            job.info = one.info;
            job.block = self.blocks.get(one.block as usize).cloned();
            job.span = span.clone().map(|s| (s, one.size));
            job.range = one.size;
            job.scratch = one.scratch;
            Some(job)
        };
        self.ones.iter().zip(&self.spans).filter_map(job).collect()
    }

    /// [`Batch::jobs`] of updates that are held flat no more: a call held the old way stands among
    /// them, and all go its way (counted).
    pub(super) fn into_jobs(self) -> Vec<Job> {
        count(AS_JOBS, self.len() as u64);
        let jobs = self.jobs();
        self.back();
        jobs
    }

    /// Without the updates at the places `gone`, which rise.
    fn leave_out(&mut self, gone: &[usize]) {
        if gone.is_empty() {
            return;
        }
        let mut kept = Batch { blocks: std::mem::take(&mut self.blocks), ..Batch::default() };
        for (i, one) in self.ones.iter().enumerate().filter(|(i, _)| gone.binary_search(i).is_err()) {
            let (of, first) = (one.geometries(), kept.geometries.len() as u32);
            let moved = |g: u32| g - one.first + first;
            kept.geometries.extend_from_slice(&self.geometries[of.clone()]);
            kept.decodes.extend(within(&self.decodes, |d| d.0, &of).iter().map(|d| (moved(d.0), d.1, d.2, d.3, d.4)));
            kept.positions.extend(within(&self.positions, |p| p.0, &of).iter().map(|p| (moved(p.0), p.1, p.2, p.3)));
            kept.transforms.extend(within(&self.transforms, |t| t.0, &of).iter().map(|t| (moved(t.0), t.1, t.2)));
            kept.spans.push(self.spans[i].clone());
            kept.names.insert(one.dest);
            kept.ones.push(One { first, ..*one });
        }
        *self = kept;
    }

    /// The bytes the decoded indices and positions take.
    fn decoded_bytes(&self) -> u64 {
        let indices: u64 = self.decodes.iter().map(|d| decoded_indices(d.2)).sum();
        indices + self.positions.iter().map(|p| decoded_positions(p.2)).sum::<u64>()
    }

    /// The bytes of the layer's scratch they get.
    fn own_scratch(&self) -> u64 {
        self.ones.iter().map(One::own_scratch).sum()
    }
}

/// The bytes the positions of `vertices` vertices take decoded, on 256: 12 a vertex.
fn decoded_positions(vertices: u32) -> u64 {
    (u64::from(vertices) * 12).next_multiple_of(256)
}

/// The title's scratch for the updates of `batch`, or where one held has it already, the
/// layer's, as [`Taken::give`] says for every update held: how many get the layer's.
pub(super) fn on_titles(batch: &mut Batch, taken: &mut Taken) -> u64 {
    let mut own = 0;
    for one in &mut batch.ones {
        let Some(titles) = one.scratch else { continue };
        one.scratch = taken.give(titles, one.info.UpdateScratchDataSizeInBytes, Taken::take_behind);
        own += u64::from(one.scratch.is_none());
    }
    own
}

// ---- the call ----

/// A call being made ready, and what it is read into.
#[derive(Default)]
pub(super) struct Call {
    pub(super) batch: Batch,
    /// The host copies its geometries read, in their order, and its scratch's, each once.
    pub(super) copies: Vec<HostCopy>,
    pub(super) scratch: Vec<HostCopy>,
    /// Of each update its place in the title's scratch, and its triangles.
    asked: Vec<(u64, u64)>,
    /// The places in the scratch, rising.
    rising: Vec<u64>,
    descriptions: Vec<u8>,
    geometries: Vec<u8>,
    shape: Vec<u64>,
}

thread_local! {
    /// The thread's last call, empty: its memory is the next one's.
    static CALL: RefCell<Call> = RefCell::default();
}

impl Call {
    fn clear(&mut self) {
        self.batch.clear();
        self.copies.clear();
        self.scratch.clear();
        self.asked.clear();
    }

    /// The title's build call of `n` descriptions at `descs`, or why it goes the old way.
    fn make(&mut self, ready: &Ready, n: u64, descs: u64) -> Result<(), Why> {
        self.clear();
        if n == 0 {
            return Err(Why::Other);
        }
        let Call { batch, copies, asked, descriptions, geometries, shape, .. } = self;
        trail::bytes(descs, n as usize * 80, descriptions)?;
        for d in descriptions.chunks_exact(80) {
            let update = trail::asked(d)?;
            // (An update that leaves a structure taking no more of them, which D3D12 has none of: a
            // recording that finds no memory would not tell it from one gone meanwhile.)
            if update.flags & 0x1 == 0 {
                return Err(Why::Other);
            }
            if !batch.names.insert(update.dest) {
                return Err(Why::Twice);
            }
            trail::bytes(update.geometries, update.many as usize * 56, geometries)?;
            let first = batch.geometries.len();
            let mut triangles = 0;
            shape.clear();
            shape.push(u64::from(update.flags & !0x20) | u64::from(update.many) << 32);
            for g in geometries.chunks_exact(56) {
                let (g, placed) = trail::described(g)?;
                // (Its positions may be decoded later: whether it has any is told here.)
                triangles += u64::from(triangles_of(&g.desc));
                let later = batch.geometry(g, placed, copies).map_err(|_| Why::Geometry)?;
                shape.extend(batch.geometries.last().map_or([0; 3], |g| shape_of(g, later)));
            }
            let (own, shape) = (&batch.geometries[first..], &shape[..]);
            let info = sizes(shape, || driver_sizes(ready, update.flags, own, shape));
            asked.push((update.scratch, triangles));
            batch.ones.push(One {
                dest: update.dest,
                flags: update.flags,
                first: first as u32,
                many: update.many,
                block: 0,
                size: 0,
                copy: copy_bytes(u64::from(update.many), triangles),
                at: 0,
                info,
                scratch: None,
            });
        }
        self.places()?;
        self.scratches()
    }

    /// Where the structures stand, all of them, each taking its update in place and holding its
    /// copy of positions ([`trail::stands`]).
    fn places(&mut self) -> Result<(), Why> {
        let Call { batch, asked, .. } = self;
        let m = map_read();
        let m = m.as_ref().ok_or(Why::Standing)?;
        for (one, &(_, triangles)) in batch.ones.iter_mut().zip(asked.iter()) {
            let s = m.get(&one.dest).ok_or(Why::Standing)?;
            let at_name = s.gpu == one.dest && s.lease.is_none();
            let copy = s.range.as_ref().map(|r| r.len);
            // (With no triangle at all the record's copy would go.)
            if triangles == 0 || !trail::stands(s.top, s.updatable, at_name, s.cleared, copy, (one.copy, triangles)) {
                return Err(Why::Standing);
            }
            one.size = s.size;
            one.block = place_in(&mut batch.blocks, &s.resource);
            batch.spans.push(s.span.clone());
        }
        Ok(())
    }

    /// Each update's scratch, as [`title_scratch`] finds it: the host copy is looked for once for
    /// those that lie in it. A call with one the title gave too little goes the old way, which
    /// refuses that one.
    fn scratches(&mut self) -> Result<(), Why> {
        let Call { batch, scratch, asked, rising, .. } = self;
        rising.clear();
        rising.extend(asked.iter().map(|a| a.0));
        rising.sort_unstable();
        for (one, &(at, _)) in batch.ones.iter_mut().zip(asked.iter()) {
            if at == 0 {
                return Err(Why::Other);
            }
            if !scratch.last().is_some_and(|(copy, ..)| copy.offset_in(at).is_some()) {
                let copy = crate::shadow::find(at, 1).filter(|c| c.owned()).ok_or(Why::Other)?;
                let left = copy.left(at);
                scratch.push((copy, at, left));
            }
            let Some((copy, ..)) = scratch.last() else { return Err(Why::Other) };
            let (gpu, range) = (copy.gpu(at), range_from(rising, at, copy.left(at)));
            if !gpu.is_multiple_of(256) || one.info.UpdateScratchDataSizeInBytes > range {
                return Err(Why::Other);
            }
            one.scratch = Some((gpu, range));
        }
        Ok(())
    }
}

/// The bytes from `at` to the next of the places `rising`, or the `left` to the buffer's end.
fn range_from(rising: &[u64], at: u64, left: u64) -> u64 {
    rising.get(rising.partition_point(|&s| s <= at)).map_or(left, |&next| (next - at).min(left))
}

/// The title's build call of `n` descriptions at `descs` on its list `list`, held the lean way;
/// or (`false`) nothing was done with it, and it goes the old way.
pub(super) fn push(ready: &Ready, list: usize, n: u64, descs: u64) -> bool {
    if way() != Way::Lean {
        return false;
    }
    let started = Instant::now();
    // (Taken out: the flush of what is held may come between.)
    let mut call = CALL.take();
    let made = repeats::timed(repeats::JOB, || call.make(ready, n, descs));
    let (updates, geometries, decodes) = (call.batch.len(), call.batch.geometries.len(), call.batch.decodes.len());
    let held = made.and_then(|()| repeats::timed(repeats::HOLD, || hold::push_lean(list, &mut call)).then_some(()).ok_or(Why::List));
    call.clear();
    CALL.set(call);
    count(CALLS, 1);
    match held {
        Ok(()) => {
            count(UPDATES, updates as u64);
            count(GEOMETRIES, geometries as u64);
            count(DECODES, decodes as u64);
        }
        Err(why) => count(OLD + why as usize, 1),
    }
    count(CALL_NS, started.elapsed().as_nanos() as u64);
    due();
    held.is_ok()
}

// ---- what is asked for once ----

/// Bits of [`shape_of`]'s first word: the build has such an address.
const TRANSFORM: u64 = 1 << 32;
const INDICES: u64 = 1 << 33;
const VERTICES: u64 = 1 << 34;

/// All of the geometry `g` that the driver's sizes may depend on: every field but the addresses,
/// and of those whether the build has one (`later`: the bits of those set as it is recorded).
fn shape_of(g: &D3D12_RAYTRACING_GEOMETRY_DESC, later: u64) -> [u64; 3] {
    // SAFETY: triangle descriptions (`geometry` makes only those).
    let t = unsafe { g.Anonymous.Triangles };
    let given = [(t.Transform3x4, TRANSFORM), (t.IndexBuffer, INDICES), (t.VertexBuffer.StartAddress, VERTICES)];
    let has = given.iter().filter(|g| g.0 != 0).fold(later, |has, g| has | g.1);
    let byte = |n: i32| u64::from(n as u32 & 0xFF);
    [
        has | byte(g.Flags.0) | byte(t.IndexFormat.0) << 8 | byte(t.VertexFormat.0) << 16,
        u64::from(t.IndexCount) | u64::from(t.VertexCount) << 32,
        t.VertexBuffer.StrideInBytes,
    ]
}

/// The driver's sizes of the shapes asked for, by [`hash_of`] the shape.
#[allow(clippy::type_complexity)]
static SIZES: RwLock<Option<FastMap<u64, (Box<[u64]>, Info)>>> = RwLock::new(None);
/// The shapes kept at most: past them all are asked for again.
const MOST_SHAPES: usize = 1 << 14;

fn hash_of(shape: &[u64]) -> u64 {
    let mut h = crate::descriptor::stage::KeyHasher::default();
    shape.iter().for_each(|&w| h.write_u64(w));
    h.finish()
}

/// The sizes of a structure of `shape` (the build's flags and count, then [`shape_of`] each
/// geometry), asked for by `ask` where the shape is new.
fn sizes(shape: &[u64], ask: impl FnOnce() -> Info) -> Info {
    let name = hash_of(shape);
    {
        let known = SIZES.read().unwrap_or_else(|e| e.into_inner());
        if let Some((of, info)) = known.as_ref().and_then(|k| k.get(&name))
            && **of == *shape
        {
            return *info;
        }
    }
    count(SIZES_ASKED, 1);
    let info = ask();
    let mut known = SIZES.write().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_with(FastMap::default);
    if known.len() >= MOST_SHAPES {
        known.clear();
    }
    known.insert(name, (shape.into(), info));
    info
}

/// The driver's sizes of the update of the `geometries` with the title's `flags`, as [`size_job`]
/// asks for them; `shape`: which addresses the build has.
fn driver_sizes(ready: &Ready, flags: u32, geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC], shape: &[u64]) -> Info {
    let mut geometries = geometries.to_vec();
    for (g, words) in geometries.iter_mut().zip(shape[1..].chunks_exact(3)) {
        let at = |bit: u64| if words[0] & bit != 0 { ready.empty_gpu } else { 0 };
        // SAFETY: triangle descriptions (`geometry` makes only those).
        let t = unsafe { &mut g.Anonymous.Triangles };
        t.Transform3x4 = at(TRANSFORM);
        t.IndexBuffer = at(INDICES);
        t.VertexBuffer.StartAddress = at(VERTICES);
    }
    let inputs = host_inputs(false, flags & !0x20, geometries.len() as u32, &geometries, 0);
    let mut info = Info::default();
    // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
    unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    info
}

/// The lengths of the packed index buffers in pieces, by their address, each with what
/// [`crate::pieces::bytes_as_of`] answered before it was read.
static PACKED: Mutex<Option<FastMap<u64, (u32, u64)>>> = Mutex::new(None);
/// The lengths kept at most: past them all are read again.
const MOST_PACKED: usize = 1 << 15;

/// The length of the packed index buffer at `ib` ([`crate::bvh::packed_indices`]). It is read from
/// the block records the buffer begins with; those of a piece are the same until the piece is
/// written or released, so with the switch on it is read once until then.
pub(super) fn packed(ib: u64) -> u64 {
    let read = || crate::bvh::packed_indices(ib);
    match way() {
        Way::Old => read(),
        Way::Lean => remembered(ib, crate::pieces::bytes_as_of(ib), read),
        Way::Check => check::packed(ib, crate::pieces::bytes_as_of(ib), read),
    }
}

/// What `read` answers for the buffer at `ib`, asked again only once `now` moves (none: each time).
fn remembered(ib: u64, now: Option<u32>, read: impl FnOnce() -> u64) -> u64 {
    let known = || PACKED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(now) = now else { return read() };
    let before = known().as_ref().and_then(|k| k.get(&ib)).filter(|k| k.0 == now).map(|k| k.1);
    if let Some(len) = before {
        return len;
    }
    count(PACKED_READ, 1);
    let len = read();
    // (0: not readable, and not to be known.)
    if len != 0 {
        let mut known = known();
        let known = known.get_or_insert_with(FastMap::default);
        if known.len() >= MOST_PACKED {
            known.clear();
        }
        known.insert(ib, (now, len));
    }
    len
}

// ---- the recording ----

/// The parts of a recording, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// [`DECODE`], [`POSITIONS`]: before each, only where there is something for it.
    Indices,
    Positions,
    /// [`TRIANGLES`], behind the wait for what it and the builds read.
    Copies,
    Builds,
    /// Behind the builds: what reads the structures waits for them.
    End,
}

/// Where on the card what a recording's commands name begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Bases {
    /// The transforms, 48 bytes each.
    transforms: u64,
    /// The decoded indices, then the decoded positions.
    decoded: u64,
    /// The layer's scratch.
    scratch: u64,
    /// The compacted sizes, a qword each, where there is a buffer for them.
    sizes: Option<u64>,
    /// The pool of the copies of positions.
    pool: u64,
}

/// What takes the commands of a recording: the host list, or what keeps them to look at.
trait Card {
    fn begin(&mut self, part: Part);
    /// A pass of the part begun: its constants, what it reads and where it writes.
    fn dispatch(&mut self, constants: &[u32], from: &[u64], into: u64, groups: u32);
    /// A build, its compacted size written at `size`.
    fn build(&mut self, desc: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, size: Option<u64>);
}

impl Batch {
    /// Gives `card` the commands [`record_jobs`] gives the list for these updates, in its order.
    /// How many triangles the copies of positions hold.
    fn give(&mut self, at: &Bases, card: &mut impl Card) -> u64 {
        let Batch { ones, geometries, decodes, positions, transforms, .. } = self;
        for (place, &(g, ..)) in (at.transforms..).step_by(48).zip(transforms.iter()) {
            geometries[g as usize].Anonymous.Triangles.Transform3x4 = place;
        }
        let mut into = at.decoded;
        if !decodes.is_empty() {
            card.begin(Part::Indices);
        }
        for &(g, (from, bias), triangles, swap, bytes) in decodes.iter() {
            // SAFETY: triangle descriptions (`geometry` makes only those).
            let t = unsafe { &mut geometries[g as usize].Anonymous.Triangles };
            let constants: [u32; DECODE_ROOT.constants as usize] = [triangles, u32::from(swap), bias as u32, t.VertexCount, bytes];
            card.dispatch(&constants, &[from], into, triangles.div_ceil(2).div_ceil(64).max(1));
            t.IndexBuffer = into;
            into += decoded_indices(triangles);
        }
        if !positions.is_empty() {
            card.begin(Part::Positions);
        }
        for &(g, (from, bias), vertices, stride) in positions.iter() {
            let constants: [u32; POSITIONS_ROOT.constants as usize] = [vertices, stride, bias as u32, 0];
            card.dispatch(&constants, &[from], into, vertices.div_ceil(64).max(1));
            geometries[g as usize].Anonymous.Triangles.VertexBuffer.StartAddress = into;
            into += decoded_positions(vertices);
        }
        let geometries = &*geometries;
        card.begin(Part::Copies);
        let mut all = 0;
        for one in ones.iter() {
            let mut first = 0;
            for (g, d) in geometries[one.geometries()].iter().enumerate() {
                let (constants, from, groups) = copy_pass(d, (g as u32, one.many), first, at.pool, (0, 0));
                card.dispatch(&constants, &from, at.pool + one.at, groups);
                first += triangles_of(d);
            }
            all += u64::from(first);
        }
        card.begin(Part::Builds);
        let mut sizes = at.sizes.into_iter().flat_map(|s| (s..).step_by(8));
        let mut scratch = at.scratch;
        for one in ones.iter() {
            let own = scratch;
            scratch += one.own_scratch();
            let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: one.dest,
                Inputs: host_inputs(false, one.flags, one.many, &geometries[one.geometries()], 0),
                SourceAccelerationStructureData: one.dest,
                ScratchAccelerationStructureData: one.scratch.map_or(own, |s| s.0),
            };
            card.build(&desc, if one.sized() { sizes.next() } else { None });
        }
        card.begin(Part::End);
        all
    }
}

/// The host list, with what is made for the recording.
struct OnList<'a> {
    ready: &'a Ready,
    l: &'a HostList,
    decoded: &'a Option<Room>,
    scratch: &'a Option<Room>,
    post: Option<&'a Arc<PostBuild>>,
}

impl OnList<'_> {
    /// The waits before the copies and the builds, for what they read and for what they write, as
    /// [`record_jobs`] has them: the same functions record them.
    fn inputs(&self) {
        if let Some((decoded, _)) = self.decoded {
            wait_for_inputs(self.ready, self.l, std::iter::once(decoded));
        }
        let pooled = self.scratch.as_ref().filter(|s| s.1.is_some()).map(|s| &s.0);
        wait_before_builds(self.l, self.decoded.is_none(), pooled, self.post.map(|p| &p.resource));
    }
}

impl Card for OnList<'_> {
    fn begin(&mut self, part: Part) {
        match part {
            Part::Indices => self.ready.decode.bind(self.l),
            Part::Positions => self.ready.positions.bind(self.l),
            Part::Copies => {
                self.inputs();
                self.l.used_pipeline("[layer: host ray-tracing builds]");
                self.l.used_pipeline("[layer: position copies]");
                crate::cardzones::own(self.l, "layer: position copies for the builds");
                self.ready.copies.triangles.bind(self.l);
            }
            Part::Builds => crate::cardzones::own(self.l, "layer: ray-tracing structure builds"),
            Part::End => wait_for_builds(self.l, true),
        }
    }

    #[inline]
    fn dispatch(&mut self, constants: &[u32], from: &[u64], into: u64, groups: u32) {
        let list = &self.l.list;
        // SAFETY: an open list with the part's root signature ([`RootShape`]: the constants, what
        // is read, what is written); the buffers live while the list holds them or as long as the
        // process.
        unsafe {
            list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            for (i, &at) in (1..).zip(from) {
                list.SetComputeRootShaderResourceView(i, at);
            }
            list.SetComputeRootUnorderedAccessView(1 + from.len() as u32, into);
            list.Dispatch(groups, 1, 1);
        }
    }

    #[inline]
    fn build(&mut self, desc: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, size: Option<u64>) {
        let size = size.map(|at| D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
            DestBuffer: at,
            InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
        });
        // SAFETY: an open list; the structure, its scratch and its inputs live while the list
        // holds them, and the geometry descriptions through the call.
        unsafe { self.l.list7.BuildRaytracingAccelerationStructure(desc, size.as_ref().map(std::slice::from_ref)) };
    }
}

/// A buffer made for a recording, and what the list holds instead of it where it is of a pool
/// ([`take_rt_buffer`]).
type Room = (ID3D12Resource, Option<PooledRtBuffer>);

/// `bytes` of such: `None` where there is no memory for them.
fn room(bytes: u64, what: &'static str) -> Option<Option<Room>> {
    if bytes == 0 {
        return Some(None);
    }
    take_rt_buffer(bytes, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, what).map(Some)
}

fn begins(buffer: Option<&ID3D12Resource>) -> u64 {
    // SAFETY: a live buffer.
    buffer.map_or(0, |b| unsafe { b.GetGPUVirtualAddress() })
}

fn hold_room(l: &HostList, room: Option<Room>) {
    match room {
        Some((_, Some(pooled))) => l.hold(Box::new(pooled)),
        Some((buffer, None)) => l.keep(&buffer),
        None => {}
    }
}

/// What the structures of a recording stand in and their copies of positions, held by the list as
/// one thing.
struct Lying(#[allow(dead_code)] Vec<Option<Arc<Span>>>, #[allow(dead_code)] Vec<Arc<Range>>);

/// The records written under one lock of the map: others ask it meanwhile.
const TOGETHER: usize = 64;

/// A copy of positions that would not stay where it is.
struct Moves;

/// What an update with `flags` changes in the record `s` of its structure ([`record_jobs`] makes
/// it anew, the rest the same): `sized`, where the card writes its compacted size.
fn updated(s: &mut Structure, flags: u32, sized: Option<(Arc<PostBuild>, u32)>) {
    s.updatable = flags & 0x1 != 0;
    s.compactable = flags & ALLOW_COMPACTION != 0;
    s.updated = sized;
}

impl Batch {
    /// Leaves out the updates whose structure is gone or takes them no more, as
    /// [`hold::keep_standing`] does, and gives `each` the records of the others, with the
    /// update's flags and which of the `sizes`, if there are any, is its compacted one. Their
    /// copies of positions.
    fn stand(&mut self, sizes: bool, mut each: impl FnMut(&mut Structure, u32, Option<u32>)) -> Result<Vec<Arc<Range>>, Moves> {
        let mut copies = Vec::with_capacity(self.ones.len());
        let mut gone = Vec::new();
        let mut next = 0;
        for (part, ones) in self.ones.chunks_mut(TOGETHER).enumerate() {
            let mut m = map();
            for (i, one) in ones.iter_mut().enumerate() {
                let s = m.as_mut().and_then(|m| m.get_mut(&one.dest)).filter(|s| hold::takes_in_place(s, one.dest, false));
                let Some(s) = s else {
                    gone.push(part * TOGETHER + i);
                    continue;
                };
                let Some(range) = s.range.clone().filter(|r| r.len >= one.copy) else { return Err(Moves) };
                one.at = range.at;
                copies.push(range);
                let size = (sizes && one.sized()).then_some(next);
                next += u32::from(size.is_some());
                each(s, one.flags, size);
            }
        }
        self.leave_out(&gone);
        Ok(copies)
    }
}

/// Records the updates of `batch` on `l` as [`record_jobs`] records them: how many were left out,
/// their structures gone, and whether a pass of ours ran.
pub(super) fn record(ready: &Ready, l: &HostList, mut batch: Batch) -> (u64, bool) {
    let _zone = larp_tracy::zone!("ray tracing: updates recorded lean");
    let _part = crate::hitch::time(crate::hitch::Part::Structures);
    let started = Instant::now();
    let all = batch.len();
    let sized = batch.ones.iter().filter(|o| o.sized()).count() as u64;
    let post = (sized > 0).then(|| post_build(sized)).flatten();
    let copies = batch.stand(post.is_some(), |s, flags, size| updated(s, flags, post.clone().zip(size)));
    if batch.is_empty() {
        return (all as u64, false);
    }
    let transforms = match batch.transforms.len() {
        0 => Some((0, std::ptr::null_mut())),
        n => transforms_memory(l, n),
    };
    let scratch_len = batch.own_scratch();
    let decoded = room(batch.decoded_bytes(), "ray tracing decoded inputs");
    let scratch = room(scratch_len, "ray tracing scratch");
    let (Ok(copies), Some((transforms, data)), Some(decoded), Some(scratch)) = (copies, transforms, decoded, scratch) else {
        // (No memory for something, or a copy to be made: the old way says what comes of each.)
        count(RECORDED_OLD, 1);
        let mut jobs = batch.jobs();
        hold::keep_standing(&mut jobs);
        return ((all - jobs.len()) as u64, record_jobs(ready, l, jobs, false));
    };
    for (i, (_, _, bytes)) in batch.transforms.iter().enumerate() {
        // SAFETY: upload memory of 48 bytes for each, which the list holds until it is reset.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<u8>(), data.add(48 * i), 48) };
    }
    l.noted_barrier();
    let at = Bases {
        transforms,
        decoded: begins(decoded.as_ref().map(|r| &r.0)),
        scratch: begins(scratch.as_ref().map(|r| &r.0)),
        sizes: post.as_ref().map(|p| begins(Some(&p.resource))),
        pool: ready.copies.gpu,
    };
    let triangles = batch.give(&at, &mut OnList { ready, l, decoded: &decoded, scratch: &scratch, post: post.as_ref() });
    // What the commands name lives until the list is reset.
    batch.blocks.iter().for_each(|b| l.keep(b));
    l.hold(Box::new(Lying(std::mem::take(&mut batch.spans), copies)));
    hold_room(l, decoded);
    hold_room(l, scratch);
    if let Some(post) = &post {
        l.keep(&post.resource);
    }
    let n = batch.len() as u64;
    crate::hitch::tally(crate::hitch::Tally::StructuresUpdated, n);
    SCRATCH_MOST.fetch_max(scratch_len, Ordering::Relaxed);
    let vertices: u64 = batch.positions.iter().map(|p| u64::from(p.2)).sum();
    for (what, n) in [
        (C_UPDATES, n),
        (C_TRANSFORMS, batch.transforms.len() as u64),
        (C_DECODED, batch.decodes.len() as u64),
        (C_POSITIONS, batch.positions.len() as u64),
        (C_POSITION_VERTICES, vertices),
    ] {
        C[what].fetch_add(n, Ordering::Relaxed);
    }
    for (what, n) in [(X_IN_PLACE, n), (X_WRITTEN, n), (X_TRIANGLES, triangles)] {
        POS[what].fetch_add(n, Ordering::Relaxed);
    }
    batch.back();
    count(RECORDINGS, 1);
    count(RECORD_NS, started.elapsed().as_nanos() as u64);
    (all as u64 - n, true)
}

// ---- the report ----

const CALLS: usize = 0;
const UPDATES: usize = 1;
const GEOMETRIES: usize = 2;
const DECODES: usize = 3;
const CALL_NS: usize = 4;
const RECORDINGS: usize = 5;
const RECORD_NS: usize = 6;
/// Recordings the old way had to do.
const RECORDED_OLD: usize = 7;
const SIZES_ASKED: usize = 8;
const PACKED_READ: usize = 9;
/// Updates held flat that went the old way after all ([`Batch::into_jobs`]).
const AS_JOBS: usize = 10;
/// Calls the old way, by [`Why`].
const OLD: usize = 11;

/// Since the last report.
static N: [AtomicU64; OLD + WHYS] = [const { AtomicU64::new(0) }; OLD + WHYS];

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

/// The report, every five seconds of build calls.
fn due() {
    static LAST: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    let frame = crate::frame::current();
    let frames = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let Some((at, from)) = *last else {
            *last = Some((Instant::now(), frame));
            return;
        };
        if frame == from || at.elapsed().as_secs() < 5 {
            return;
        }
        *last = Some((Instant::now(), frame));
        (frame - from) as f64
    };
    let n: [f64; OLD + WHYS] = std::array::from_fn(|i| N[i].swap(0, Ordering::Relaxed) as f64 / frames);
    let old = &n[OLD..];
    tracing::info!(
        target: "larp_gpu::host",
        "the title's structure updates the lean way (LARP_RT_UPDATES_LEAN), per frame over {frames:.0} frames: {:.1} build calls, \
         {:.1} updates of {:.1} geometries held flat ({:.1} of packed indices), recorded {:.2} times ({:.2} the old way); calls the \
         old way: {:.2} unreadable, {:.2} not such updates, {:.2} a geometry, {:.2} one named twice, {:.2} none standing, {:.2} no \
         list; sizes asked of the driver {:.2}, packed index buffers read {:.2}; ms: the title's calls {:.3}, the recording {:.3}; \
         {:.1} of the updates held flat went the old way with a call held so",
        n[CALLS],
        n[UPDATES],
        n[GEOMETRIES],
        n[DECODES],
        n[RECORDINGS],
        n[RECORDED_OLD],
        old[0],
        old[1],
        old[2],
        old[3],
        old[4],
        old[5],
        n[SIZES_ASKED],
        n[PACKED_READ],
        n[CALL_NS] / 1e6,
        n[RECORD_NS] / 1e6,
        n[AS_JOBS],
    );
    check::report(frame);
}

#[cfg(test)]
pub(super) use tests::{name as update_name, some as some_updates};
#[cfg(all(test, not(feature = "diagnostics")))]
pub(super) mod on_a_list;
#[cfg(test)]
mod tests;
