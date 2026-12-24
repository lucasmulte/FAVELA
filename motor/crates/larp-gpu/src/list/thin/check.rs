// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente gravacao fina (22/12/2026). Desenho e codigo nossos. A conferencia no
// envio (`LARP_THIN_LATE`): frente cpu15 (23/12/2026).
//
//! `LARP_THIN_CHECK=1`: what is written down, held against what today's path does.
//!
//! The calls of the chosen tasks are made as today, so the picture is today's, and written down
//! beside it. A translation makes the same calls of the same methods from the notes; so it
//! records the same commands wherever two things hold, and both are looked at as the task ends,
//! which is later than any translation would run:
//!
//! - the notes give each draw, dispatch and clear the state today's path had there. They are
//!   gone through on a draw state of their own, begun as a copy of the list's, and at each of
//!   them the two are compared ([`State::set_by_title`]).
//! - what the calls name in title memory is as it was. The tables of views just filled and the
//!   first bytes of each root view are hashed at the call and again. A difference here is not a
//!   fault by itself (a job may write what the card reads until the list is submitted, and the
//!   later bytes are what the console's card reads); it says where the two paths may differ.
//!
//! With `LARP_THIN_LATE=1` a list may be made as late as its submission, so the second is looked
//! at once more there ([`stand`], [`submitted`]).

use std::sync::Mutex;

use super::notes::{Chunk, Note};
use super::{C, count};
use crate::draw::{IndexView, State};
use crate::list::List;
use crate::object::This;

/// What today's path had, for the calls written down of one list since the last join.
pub(super) struct Proof {
    /// The state before the first of them; as they are gone through, what they made of it.
    dry: Box<State>,
    /// The state before each draw, dispatch and clear.
    works: Vec<u64>,
    looks: Vec<Look>,
}

/// What a call named: where, how many bytes, and what they were (none: they could not be read).
pub(super) type Look = (u64, u32, Option<u64>);

/// The draw state of the list `this`.
fn state<'a>(this: This) -> &'a State {
    // SAFETY: one of our lists, which this thread records and is in no other method of.
    unsafe { &*(&*this.cast::<List>()).state.get() }
}

/// The `len` bytes of title memory at `at` as one number; none where they cannot be read.
fn look(at: u64, len: u32) -> Option<u64> {
    use std::hash::Hasher;
    if at == 0 || len == 0 || !crate::texture::committed(at as *const u8, len as usize) {
        return None;
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    // SAFETY: committed title memory, read once.
    hash.write(unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) });
    Some(hash.finish())
}

/// What is at `at` now, to be looked at [`again`].
pub(super) fn look_at(at: u64, len: u32) -> Look {
    (at, len, look(at, len))
}

/// The bytes looked at of a root view: of one with no size the least a constant buffer is
/// likely to have, of any other no more than a few lines.
const VIEW_LEAST: u32 = 64;
const VIEW_MOST: u64 = 256;

impl Proof {
    /// Nothing is written of the list `this` yet.
    pub(super) fn begin(this: This) -> Self {
        Proof { dry: state(this).copy_of_set(), works: Vec::new(), looks: Vec::new() }
    }

    /// The last call of `chunk` was just written down, and is about to be made on `this` too.
    pub(super) fn written(&mut self, this: This, chunk: &Chunk) {
        match chunk.notes.last() {
            // (What writing it down took of this thread is there again for the call.)
            Some(&Note::Table { handle, layout, .. }) if layout != 0 => {
                crate::tablefill::again(handle, layout);
                self.look(handle, crate::tablefill::bytes(layout));
            }
            Some(&Note::View { compute, address, size, .. }) => {
                if size != 0 {
                    crate::rootsize::again(compute, address, size);
                }
                self.look(address, if size == 0 { VIEW_LEAST } else { size.min(VIEW_MOST) as u32 });
            }
            Some(note) if note.is_work() => self.works.push(state(this).set_by_title()),
            _ => {}
        }
    }

    fn look(&mut self, at: u64, len: u32) {
        self.looks.push(look_at(at, len));
    }

    /// The calls of `chunk`, all that was written since [`Proof::begin`], are gone through and
    /// compared. What they named that is as it was.
    pub(super) fn compare(self, chunk: &Chunk) -> Vec<Look> {
        let Proof { mut dry, works, looks } = self;
        // A fill this thread has made and not bound yet is its own.
        let fill = crate::tablefill::lift();
        let mut works = works.into_iter();
        for (at, note) in chunk.notes.iter().enumerate() {
            if note.is_work() {
                count(C::Compared, 1);
                if works.next() != Some(dry.set_by_title()) {
                    count(C::Unlike, 1);
                    unlike(at, note);
                }
            }
            apply(&mut dry, chunk, note);
        }
        crate::tablefill::again(fill.0, fill.1);
        let (looked, changed, same) = again(looks);
        count(C::Looked, looked);
        count(C::Changed, changed);
        same
    }
}

/// `looks` once more: how many there are, how many are other than they were, and those that are not.
fn again(looks: Vec<Look>) -> (u64, u64, Vec<Look>) {
    let looked = looks.len() as u64;
    // (What could not be read then says nothing now.)
    let mut same: Vec<Look> = looks.into_iter().filter(|look| look.2.is_some()).collect();
    let read = same.len();
    same.retain(|&(at, len, was)| look(at, len) == was);
    (looked, (read - same.len()) as u64, same)
}

/// What the calls of lists that are not submitted yet named and was as it had been at their join,
/// by list.
static STANDING: Mutex<Vec<(usize, Vec<Look>)>> = Mutex::new(Vec::new());

/// The most of them: a list the title made and never submits stays.
const MOST: usize = 1024;

/// `looks` are of the calls `chunk` made into `list`, compared just now: they are looked at again as
/// the list is submitted.
pub(super) fn stand(list: usize, chunk: &Chunk, looks: Vec<Look>) {
    let mut standing = STANDING.lock().unwrap_or_else(|e| e.into_inner());
    if chunk.notes.iter().any(|note| matches!(note, Note::Reset(_))) {
        // (A list that begins again leaves what it had.)
        standing.retain(|(of, _)| *of != list);
    }
    if standing.len() < MOST {
        standing.push((list, looks));
    }
}

/// `lists` go to a queue: no call of theirs is made later than this.
pub(super) fn submitted(lists: &[This]) {
    let looks: Vec<Look> = {
        let mut standing = STANDING.lock().unwrap_or_else(|e| e.into_inner());
        let mine = |of: usize| lists.iter().any(|&list| list as usize == of);
        standing.extract_if(.., |(of, _)| mine(*of)).flat_map(|(_, looks)| looks).collect()
    };
    let (looked, changed, _) = again(looks);
    count(C::LookedLate, looked);
    count(C::ChangedLate, changed);
}

/// The first of them are said.
fn unlike(at: usize, note: &Note) {
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 16 {
        tracing::warn!(
            target: "larp_gpu::host",
            at,
            ?note,
            "LARP_THIN_CHECK: the calls written down give this one another state than today's path had (the first 16 are said)"
        );
    }
}

/// What `note` makes of the state the title set: as the methods do, with no host list.
pub(super) fn apply(dry: &mut State, chunk: &Chunk, note: &Note) {
    // SAFETY (each `slice`): the runs were kept as these types by the calls of these notes
    // (`methods`).
    match *note {
        Note::Reset(pipeline) => dry.reset(pipeline as This),
        Note::Pipeline(pipeline) => dry.set_pipeline(pipeline as This),
        Note::Heaps(heaps) => dry.set_heaps(unsafe { chunk.slice(heaps) }),
        Note::Table { compute, slot, handle, layout } => {
            crate::tablefill::again(handle, layout);
            dry.set_table(compute, slot, handle);
            crate::tablefill::lift();
        }
        Note::Constants { compute, slot, offset, values } => {
            dry.set_constants(compute, slot, unsafe { chunk.slice(values) }, offset);
        }
        Note::View { compute, slot, address, size } => dry.set_view(compute, slot, address, size),
        Note::Index(view) => dry.set_index_buffer(unsafe { chunk.slice::<IndexView>(view) }.first()),
        Note::Vertices { start, views } => dry.set_vertex_buffers(start, unsafe { chunk.slice(views) }),
        Note::NoVertices { start, count } => dry.clear_vertex_buffers(start, count),
        Note::Topology(topology) => {
            dry.cache_topology(topology);
        }
        Note::Viewports(viewports) => {
            dry.cache_viewports(unsafe { chunk.slice(viewports) });
        }
        Note::Scissors(rects) => {
            dry.cache_scissors(unsafe { chunk.slice(rects) });
        }
        Note::Blend(factor) => {
            dry.cache_blend_factor(unsafe { chunk.slice::<[f32; 4]>(factor) }.first());
        }
        Note::Stencil(reference) => {
            dry.cache_stencil_ref(reference);
        }
        Note::DepthBounds([min, max]) => {
            dry.cache_depth_bounds(f32::from_bits(min), f32::from_bits(max));
        }
        Note::QuadMask(mask) => dry.set_quad_mask(mask),
        Note::Targets { handles, views } => {
            let (handles, views, depth, depth_view) = chunk.targets(handles, views);
            dry.keep_targets(handles, views, depth, depth_view);
        }
        // The rest sets nothing.
        Note::Close
        | Note::ClearColour { .. }
        | Note::ClearDepth { .. }
        | Note::Draw(_)
        | Note::DrawIndexed(_)
        | Note::Dispatch(_)
        | Note::DispatchX(_)
        | Note::Mesh(_)
        | Note::MeshX { .. }
        | Note::Indirect { .. }
        | Note::CopyBuffer(_)
        | Note::Barriers(_)
        | Note::Groups(_)
        | Note::Write32 { .. }
        | Note::Write64 { .. }
        | Note::SyncWait { .. } => {}
    }
}
