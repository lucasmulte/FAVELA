// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente gravacao fina (22/12/2026). Desenho e codigo nossos.
//
//! What the title's calls into a list are written down as: a [`Note`] a call, in order, and in
//! the words of their [`Chunk`] a copy of what the call's pointers name.
//!
//! The console reads what a call's pointers name within the call, and the title may write there
//! again as it returns: arrays, barrier records, colours, and the view a render target's or a
//! depth target's handle names, are copied here. What a call names for the card (tables of
//! views, constants, vertices, indirect arguments) the card reads as the list runs: the title
//! leaves it as it is until then, and a translation made before the list is submitted reads the
//! same.

use super::super::{Barrier, Rect};
use crate::descriptor::RtvRecord;
use crate::object::{self, This};

/// A run of a chunk's words, and how many items it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Items {
    at: u32,
    pub(super) count: u32,
}

/// One call. The title's objects are told by their addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Note {
    /// The list begins again, with this pipeline.
    Reset(usize),
    Close,
    Pipeline(usize),
    Heaps(Items),
    /// The view table at `handle`, and the layout of the fill this bind took (0: none,
    /// `crate::tablefill`).
    Table { compute: bool, slot: u32, handle: u64, layout: u64 },
    Constants { compute: bool, slot: u32, offset: u32, values: Items },
    /// A root view, and the size the engine's setter had for it (`crate::rootsize`; 0: none).
    View { compute: bool, slot: u32, address: u64, size: u64 },
    /// The view, or nothing.
    Index(Items),
    Vertices { start: u32, views: Items },
    NoVertices { start: u32, count: u32 },
    Topology(u32),
    Viewports(Items),
    Scissors(Items),
    /// Four floats, or nothing.
    Blend(Items),
    Stencil(u32),
    /// The bits of the two bounds.
    DepthBounds([u32; 2]),
    QuadMask(u64),
    /// [`Page::targets`].
    Targets { handles: Items, views: Items },
    /// [`Page::clear_colour`].
    ClearColour { what: Items, rects: Items },
    /// [`Page::clear_depth`].
    ClearDepth { what: Items, rects: Items },
    Draw([u32; 4]),
    /// (the fourth: the base vertex, a signed number's bits)
    DrawIndexed([u32; 5]),
    Dispatch([u32; 3]),
    DispatchX([u32; 4]),
    Mesh([u32; 3]),
    MeshX { x: u32, indirect: u64 },
    /// The signature, the arguments and their offset, the count and its offset.
    Indirect { max: u32, what: Items },
    /// The destination and its offset, the source and its offset, the length.
    CopyBuffer(Items),
    Barriers(Items),
    /// [`Page::groups`].
    Groups(Items),
    Write32 { address: u64, value: u32 },
    Write64 { address: u64, value: u64, flags: u32 },
    SyncWait { flags: u32, control: u32 },
}

impl Note {
    /// Whether it is work the set state decides: what a translation takes its time for, and
    /// where `LARP_THIN_CHECK` compares the state.
    pub(super) fn is_work(&self) -> bool {
        matches!(
            self,
            Note::Draw(_)
                | Note::DrawIndexed(_)
                | Note::Dispatch(_)
                | Note::DispatchX(_)
                | Note::Mesh(_)
                | Note::MeshX { .. }
                | Note::Indirect { .. }
                | Note::ClearColour { .. }
                | Note::ClearDepth { .. }
        )
    }
}

/// What a chunk holds when it goes to the line: the work of about a tenth of a millisecond, or
/// as many calls without any as its room is made for.
const WORKS: u32 = 8;
const NOTES: usize = 1024;
const WORDS: usize = 4096;

/// Words of a view in a chunk: whether there is one, then its record.
const VIEW: usize = 1 + RtvRecord::WORDS;

/// The most groups a barrier call names, and the most records a group, for it to be written
/// down; what is made of any other is `crate::barriers`' to say.
const MOST_GROUPS: u32 = crate::barriers::MOST_GROUPS;
const MOST_RECORDS: u32 = crate::barriers::MOST_RECORDS;
/// Where a texture barrier's record names its texture (in words).
const TEXTURE_AT: usize = 3;

/// The words of one record of a barrier group of `kind`; none for a kind the title's groups do
/// not have.
const fn record_words(kind: u32) -> Option<usize> {
    match kind {
        crate::barriers::GROUP_TEXTURE => Some(8),
        crate::barriers::GROUP_BUFFER => Some(5),
        _ => None,
    }
}

/// Calls into one list, one behind the other.
#[derive(Default)]
pub(super) struct Chunk {
    pub(super) notes: Vec<Note>,
    words: Vec<u64>,
    /// How many of the notes are work ([`Note::is_work`]).
    pub(super) works: u32,
}

impl Chunk {
    /// Enough of it is written for another thread to begin.
    pub(super) fn full(&self) -> bool {
        self.works >= WORKS || self.notes.len() >= NOTES || self.words.len() >= WORDS
    }

    /// Emptied for the next calls, its room kept.
    pub(super) fn clear(&mut self) {
        self.notes.clear();
        self.words.clear();
        self.works = 0;
    }

    /// The bytes it takes.
    pub(super) fn bytes(&self) -> usize {
        size_of_val(self.notes.as_slice()) + size_of_val(self.words.as_slice())
    }

    /// The `count` items at `from`, copied; nothing where `from` is null, which is what the
    /// methods make of it.
    ///
    /// # Safety
    /// `from` is null or names `count` items of plain data.
    pub(super) unsafe fn keep<T>(&mut self, from: *const T, count: u32) -> Items {
        const { assert!(align_of::<T>() <= align_of::<u64>()) };
        let at = self.words.len();
        let bytes = if from.is_null() { 0 } else { size_of::<T>() * count as usize };
        if bytes == 0 {
            return Items { at: at as u32, count: 0 };
        }
        self.words.resize(at + bytes.div_ceil(size_of::<u64>()), 0);
        // SAFETY: the caller's word for what is read; the run was just made, as long or longer.
        unsafe {
            let to = self.words.as_mut_ptr().add(at).cast::<u8>();
            std::ptr::copy_nonoverlapping(from.cast::<u8>(), to, bytes);
        }
        Items { at: at as u32, count }
    }

    /// `words` as a run.
    pub(super) fn put(&mut self, words: &[u64]) -> Items {
        let at = self.words.len() as u32;
        self.words.extend_from_slice(words);
        Items { at, count: words.len() as u32 }
    }

    /// Where a run's items are, as the call named them: null for none.
    pub(super) fn items<T>(&self, items: Items) -> *const T {
        if items.count == 0 { std::ptr::null() } else { self.words[items.at as usize..].as_ptr().cast() }
    }

    /// The items of a run that was kept as `T`s.
    ///
    /// # Safety
    /// `items` came of [`Chunk::keep`] for `T`.
    pub(super) unsafe fn slice<T>(&self, items: Items) -> &[T] {
        let from = self.items::<T>(items);
        if from.is_null() {
            return &[];
        }
        // SAFETY: that many were copied there; any more or fewer the caller answers for.
        unsafe { std::slice::from_raw_parts(from, items.count as usize) }
    }

    /// A run of words.
    pub(super) fn words(&self, items: Items) -> &[u64] {
        &self.words[items.at as usize..][..items.count as usize]
    }

    /// A run that was put as `N` words.
    pub(super) fn told<const N: usize>(&self, items: Items) -> [u64; N] {
        self.words(items).try_into().expect("a run is read as it was put")
    }

    /// What [`Page::targets`] wrote: the handles, the view each named, the depth's handle and
    /// its view.
    pub(super) fn targets(
        &self,
        handles: Items,
        views: Items,
    ) -> (&[u64], impl Iterator<Item = Option<RtvRecord>>, u64, Option<RtvRecord>) {
        let (handles, views) = (self.words(handles), self.words(views));
        let (&depth, handles) = handles.split_last().expect("the depth's handle is always written");
        let (views, depth_view) = views.split_at(handles.len() * VIEW);
        (handles, views.chunks_exact(VIEW).map(view), depth, view(depth_view))
    }

    /// What [`Page::clear_colour`] or [`Page::clear_depth`] wrote: the view, and the words
    /// behind it.
    pub(super) fn cleared(&self, what: Items) -> (Option<RtvRecord>, &[u64]) {
        let (named, rest) = self.words(what).split_at(VIEW);
        (view(named), rest)
    }

    /// The groups of [`Page::groups`] as the call had them, each naming its records here:
    /// a kind and a count, then the address of the records.
    pub(super) fn groups(&self, groups: Items) -> Vec<[u64; 2]> {
        let told = self.words(Items { count: groups.count * 2, ..groups });
        let at = |word: u64| self.words[word as usize..].as_ptr() as u64;
        told.chunks_exact(2).map(|group| [group[0], at(group[1])]).collect()
    }
}

/// A view as [`Page::view`] wrote it.
fn view(words: &[u64]) -> Option<RtvRecord> {
    let (&there, record) = words.split_first()?;
    let record: [u64; RtvRecord::WORDS] = record.try_into().ok()?;
    (there != 0).then(|| RtvRecord::from_words(record))
}

/// Where a call is written: the chunk of its list, and what is kept for the calls of the task.
pub(super) struct Page<'a> {
    pub(super) chunk: &'a mut Chunk,
    pub(super) pins: &'a mut Pins,
}

impl Page<'_> {
    /// `note` is the call. True, for the call that ends with it: it is written down.
    pub(super) fn note(&mut self, note: Note) -> bool {
        self.chunk.works += u32::from(note.is_work());
        self.chunk.notes.push(note);
        true
    }

    /// The call names `object` (0: none).
    pub(super) fn pin(&mut self, object: usize) {
        self.pins.keep(object);
    }

    /// The call binds the view table at `table`, which no fill of this thread's came before.
    pub(super) fn bind(&mut self, table: u64) {
        self.pins.bind(table, || crate::tablefill::persistent_end(table));
    }

    /// A call's barriers.
    ///
    /// # Safety
    /// `barriers` names `count` of them.
    pub(super) unsafe fn barriers(&mut self, barriers: *const Barrier, count: u32) -> bool {
        // SAFETY: the caller's word.
        for b in unsafe { std::slice::from_raw_parts(barriers, count as usize) } {
            self.pin(b.first as usize);
            // (Only of an aliasing barrier is the second word an object.)
            if b.kind == 1 {
                self.pin(b.second as usize);
            }
        }
        // SAFETY: as above.
        let all = unsafe { self.chunk.keep(barriers, count) };
        self.note(Note::Barriers(all))
    }

    /// A call's barrier groups with their records: for each group its kind and count, and the
    /// word its records begin at. Nothing is written, and false, where one is not as the
    /// title's are.
    ///
    /// # Safety
    /// `groups` is null or names `count` groups, and each group its records.
    pub(super) unsafe fn groups(&mut self, groups: *const u8, count: u32) -> bool {
        if groups.is_null() || count > MOST_GROUPS {
            return false;
        }
        // Kind and count, then the records: read as the title wrote it, at no alignment.
        // SAFETY: the caller's word, for a group below `count`.
        let group = |i: u32| -> (u32, u32, *const u64) {
            let [told, records] = unsafe { groups.cast::<[u64; 2]>().add(i as usize).read_unaligned() };
            (told as u32, (told >> 32) as u32, records as *const u64)
        };
        let known = |i: u32| {
            let (kind, records, at) = group(i);
            !at.is_null() && (1..=MOST_RECORDS).contains(&records) && record_words(kind).is_some()
        };
        if !(0..count).all(known) {
            return false;
        }
        let first = self.chunk.words.len();
        self.chunk.words.resize(first + 2 * count as usize, 0);
        for i in 0..count {
            let (kind, records, from) = group(i);
            let words = record_words(kind).unwrap_or(0);
            // SAFETY: the caller's word: `records` records of this kind's length.
            let kept = unsafe { self.chunk.keep(from, records * words as u32) };
            if kind == crate::barriers::GROUP_TEXTURE {
                for record in 0..records as usize {
                    let texture = self.chunk.words[kept.at as usize + record * words + TEXTURE_AT];
                    self.pin(texture as usize);
                }
            }
            let at = first + 2 * i as usize;
            self.chunk.words[at] = u64::from(kind) | u64::from(records) << 32;
            self.chunk.words[at + 1] = u64::from(kept.at);
        }
        self.note(Note::Groups(Items { at: first as u32, count }))
    }

    /// The view a handle names, as it is now ([`VIEW`] words).
    fn view(&mut self, view: Option<RtvRecord>) {
        self.chunk.words.push(u64::from(view.is_some()));
        self.chunk.words.extend_from_slice(&view.map_or([0; RtvRecord::WORDS], |v| v.words()));
        if let Some(view) = view {
            self.pin(view.resource as usize);
        }
    }

    /// The targets a call sets: the handles, the depth's last, and the view each names now.
    pub(super) fn targets(
        &mut self,
        handles: &[u64],
        named: impl Fn(u64) -> Option<RtvRecord>,
        depth: u64,
        depth_named: Option<RtvRecord>,
    ) -> bool {
        let count = handles.len() as u32 + 1;
        let first = self.chunk.put(handles).at;
        self.chunk.words.push(depth);
        let at = self.chunk.words.len() as u32;
        for &handle in handles {
            self.view(named(handle));
        }
        self.view(depth_named);
        let views = Items { at, count: count * VIEW as u32 };
        self.note(Note::Targets { handles: Items { at: first, count }, views })
    }

    /// A clear of the target `view` to `colour`: the view, then the colour.
    ///
    /// # Safety
    /// `colour` names four floats, `rects` is null or names `count` rectangles.
    pub(super) unsafe fn clear_colour(
        &mut self,
        view: Option<RtvRecord>,
        colour: *const [f32; 4],
        rects: *const Rect,
        count: u32,
    ) -> bool {
        let at = self.chunk.words.len() as u32;
        self.view(view);
        // SAFETY: the caller's word. (Two words, right behind the view.)
        unsafe { self.chunk.keep(colour, 1) };
        let what = Items { at, count: self.chunk.words.len() as u32 - at };
        // SAFETY: the caller's word.
        let rects = unsafe { self.chunk.keep(rects, count) };
        self.note(Note::ClearColour { what, rects })
    }

    /// A clear of the depth target `view`: the view, the flags with the stencil above them, the
    /// depth's bits.
    ///
    /// # Safety
    /// `rects` is null or names `count` rectangles.
    pub(super) unsafe fn clear_depth(
        &mut self,
        view: Option<RtvRecord>,
        (flags, depth, stencil): (u32, f32, u8),
        rects: *const Rect,
        count: u32,
    ) -> bool {
        let at = self.chunk.words.len() as u32;
        self.view(view);
        self.chunk.put(&[u64::from(flags) | u64::from(stencil) << 32, u64::from(depth.to_bits())]);
        let what = Items { at, count: self.chunk.words.len() as u32 - at };
        // SAFETY: the caller's word.
        let rects = unsafe { self.chunk.keep(rects, count) };
        self.note(Note::ClearDepth { what, rects })
    }
}

/// What the calls written down name.
///
/// The objects, each with a reference of ours until those calls are made: the title lets go of
/// nothing a list names before the card has run the list, and one it let go of all the same is
/// still there for the translation, and counted.
///
/// The persistent tables of views (`crate::tablefill`), the one kind the title writes again after
/// lists were recorded with it.
pub(super) struct Pins {
    objects: Vec<usize>,
    /// Where each table begins and ends.
    tables: Vec<(u64, u64)>,
    /// The objects and tables named last, by some bits of their addresses: most calls name one of
    /// them.
    seen: [usize; SEEN],
}

const SEEN: usize = 64;

impl Default for Pins {
    fn default() -> Self {
        Pins { objects: Vec::new(), tables: Vec::new(), seen: [0; SEEN] }
    }
}

impl Pins {
    /// Whether what stands at `at` was named a moment ago; it is from now on.
    fn seen(&mut self, at: usize) -> bool {
        at == 0 || std::mem::replace(&mut self.seen[(at >> 5) & (SEEN - 1)], at) == at
    }

    /// A call binds the table at `table`, which ends at what `end` gives if it is a persistent one.
    pub(super) fn bind(&mut self, table: u64, end: impl FnOnce() -> Option<u64>) {
        if self.seen(table as usize) {
            return;
        }
        let Some(end) = end() else { return };
        if !self.tables.contains(&(table, end)) {
            self.tables.push((table, end));
        }
    }

    /// Whether `len` bytes at `at` meet a persistent table that one of the calls binds.
    pub(super) fn meets(&self, at: u64, len: u64) -> bool {
        self.tables.iter().any(|&(start, end)| at < end && at.saturating_add(len) > start)
    }

    /// Where the first of those tables begins and the last one ends; `None`: there is none.
    pub(super) fn span(&self) -> Option<(u64, u64)> {
        let start = self.tables.iter().map(|&(start, _)| start).min()?;
        let end = self.tables.iter().map(|&(_, end)| end).max()?;
        Some((start, end))
    }

    fn keep(&mut self, object: usize) {
        if self.seen(object) {
            return;
        }
        // (An object nobody counts, one of the layer's own, is not kept: letting go of it would
        // free it.)
        // SAFETY: an object of ours that the title names in this call: it is there through it.
        if unsafe { object::add_ref_alive(object as This) } {
            self.objects.push(object);
        }
    }

    /// Lets go of the objects: how many there were, and how many of them nobody else held. (The
    /// tables stay for the task: a list it goes on with has them bound for the calls after.)
    pub(super) fn let_go(&mut self) -> (u64, u64) {
        self.seen = [0; SEEN];
        let (all, mut last) = (self.objects.len() as u64, 0);
        for object in self.objects.drain(..) {
            let this = object as This;
            // SAFETY: there by the reference [`Pins::keep`] took; slot 2 of every table of ours
            // is its object's release.
            let release: extern "system" fn(This) -> u32 =
                unsafe { std::mem::transmute(*(*this).table().add(2)) };
            last += u64::from(release(this) == 0);
        }
        (all, last)
    }
}
