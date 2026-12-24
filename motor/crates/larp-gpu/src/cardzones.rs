//! Where the card's time goes: as zones in the profiler (builds that are
//! its client, `larp_tracy::ON`), and in any build with
//! `LARP_CARD_TIMES` set as sums by what ran, printed with the frame
//! line ([`report`]). Nothing otherwise.
//!
//! A host list recorded while a profiler is connected, or with the sums
//! on, takes a timestamp
//! of the card's clock at its start ([`START`]) and wherever the work
//! recorded into it becomes another kind ([`mark`]): draws into another set of targets, dispatches of
//! another program, work of the layer's own, the title's next render
//! phase ([`title_records`]). Each of these places ends the host's render
//! pass anyway, or follows a call that did. The list's close takes the last
//! one and copies them all into a buffer of the list's that stays mapped.
//!
//! Nothing waits for them. When the list's flight lands
//! ([`landed`], the thread that lands flights) the values are there, and
//! each stretch between two of them goes to the profiler as a zone on the
//! row of the host queue that ran the list, inside a zone for the title's
//! phase where one was named.
//!
//! What a zone's length is: the time between two timestamps on one queue.
//! The card runs both queues at once, so a zone holds whatever the other
//! queue's work took from it.
//! A list holds at most [`limit`] marks; what it records past them is in
//! the last zone.
//!
//! The layer's own lists, those no title list is recorded into, take
//! timestamps the same way ([`layer`]): each is one kind of work under a
//! name of its own, its first timestamp at its start, the last at its
//! close ([`layer_close`]). They are the sends ahead of a submission's
//! lists on the graphics queue (uploads into texture objects, the texture
//! events' uploads, readback objects' bytes,
//! card copies brought up to date, copies between card copies), and among
//! its lists on its queue the title's waits recorded again, the state
//! preludes, the copies back behind the lists, the compare of card copies,
//! and the present's copy. Their marks are kept on the thread that
//! prepares the submission ([`LAYERS`]) and go with its flight
//! ([`layers_sent`]), whose landing lands them in the order the queues ran
//! them ([`layers_landed`]). The time between two lists' zones on a queue
//! is the card idle, or lists that take no timestamps: the copy queue's
//! (below), those of the layer's that are no flight's (the relay's fetch of card
//! copies' pieces, frame generation's), and every list of a submission
//! that was waited for at once, which lands nothing.
//!
//! The copy queue's lists take none. Its timestamps are a query heap of
//! their own kind, and under vkd3d-proton the copy queue is the card's
//! transfer-only queue family where it has one (`device.c`,
//! `VKD3D_QUEUE_FAMILY_TRANSFER`), while the runtime resets and reads a
//! timestamp heap with `vkCmdResetQueryPool` and
//! `vkCmdCopyQueryPoolResults` in the list's own command buffer
//! (`command.c`, `d3d12_command_list_EndQuery`, `_ResolveQueryData`),
//! commands Vulkan allows on graphics and compute queues only. With them
//! on the copy queue's lists the card stopped at the third frame on the
//! NVIDIA driver. What the copy queue costs the host queues is in the time
//! their submissions stand behind a wait for it ([`behind`]).
//!
//! The sums (`LARP_CARD_TIMES`, [`times`]): each stretch between two
//! timestamps is added to its mark's name when the list lands, by queue, and
//! the frame line is followed by the heaviest forty. Dispatches go under
//! their program, and with the sums on so do draws, under their pipeline's
//! programs (not their set of targets, the profiler's coarser zones): a
//! timestamp wherever the draws change pipeline. Under vkd3d-proton that
//! does not end its render pass: a timestamp whose index the list has not
//! used yet is written inside the open pass, its reset moved to the list's
//! start (`d3d12_command_list_EndQuery`). A stretch runs to the
//! next mark, so it holds what the title recorded after the work it is
//! named for (clears, copies, barriers) and the layer's own work there.
//! Marks a full list could not take are counted ([`FULL`]): their work is
//! in the stretch of the list's last mark. With the sums on, the time
//! between the end of one list and the start of the next on a queue goes
//! there too ([`BETWEEN`], [`between`]): what no timestamp accounts for.
//! It is told apart by how the next list came to the queue ([`sending`]):
//! between two lists of one submission, which the queue had together;
//! before a submission's first list, the part before the submission was
//! sent, where the queue had nothing to run, and the part after, where it
//! had the list and did not begin it, by the waits the queue was told to
//! make ahead of the submission ([`behind`]: for the copy queue's fence,
//! the other queue's, the relay's fetch), with how long the submission
//! had been sent when the list ahead of it ended: one sent long before
//! did not stand for work that was sent just ahead of it. What else stands where the queue
//! had the list: lists that take no timestamps, the host's own step from
//! one list to the next, and the read-back of the list before, which is
//! behind its last timestamp. That last is measured: one
//! close in [`PROBE_EVERY`] reads its timestamps back twice with a
//! timestamp between, and the report scales what the first took.

use crate::host::HostList;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_READBACK, D3D12_QUERY_HEAP_DESC,
    D3D12_QUERY_HEAP_TYPE_TIMESTAMP, D3D12_QUERY_TYPE_TIMESTAMP, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12GraphicsCommandList, ID3D12QueryHeap,
    ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

/// The mark at the start of a list ([`own`]): what the title records before
/// its first draw or dispatch there (clears, copies, barriers).
pub(crate) const START: &str = "list start, before a draw or dispatch";

/// Whether the card's time is summed by what ran (`LARP_CARD_TIMES` on, in
/// the switch words of `larp_core::switch`: `set LARP_CARD_TIMES=0 && ...`
/// stores `"0 "`, which is off).
/// FAVELA (16/12, D2 plano B): also on with `LARP_CARD_TIMES_LITE`
/// ([`lite`]), the same sums with the marks by pass only.
pub fn times() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_CARD_TIMES") || lite())
}

/// FAVELA (16/12, D2 plano B), measurement only (`LARP_CARD_TIMES_LITE=1`;
/// off unless set, and nothing with `LARP_CARD_TIMES` on, which keeps its
/// marks by pipeline): the sums of [`times`] with a mark only where the
/// pass or phase changes: a list's start, draws into another set of
/// targets, dispatches after other work ([`DISPATCHES`], not by program),
/// work of the layer's own (upscaler, frame generation, the other
/// layers), the title's next render phase. No mark where only the
/// pipeline changes: far fewer timestamps, so a cost that does not hide
/// what it measures (the time between lists above all).
pub fn lite() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_CARD_TIMES_LITE") && !larp_core::switch::on("LARP_CARD_TIMES");
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_CARD_TIMES_LITE=1: the card's time summed by pass, no mark by pipeline (measurement only)");
        }
        on
    })
}

/// The name dispatches are marked by with [`lite`]: one mark for a run of
/// dispatches, whatever their programs.
pub(crate) const DISPATCHES: &str = "dispatches";

/// Whether lists take timestamps at all in this run.
#[inline(always)]
fn on() -> bool {
    larp_tracy::ON || times()
}

/// Whether a draw is marked by its pipeline and not by its targets.
#[inline(always)]
pub(crate) fn draws_by_pipeline() -> bool {
    times() && !lite()
}

/// Marks a list keeps: one timestamp each and one at the close. By
/// pipeline a list marks far more often than for the profiler's zones.
fn limit() -> usize {
    if draws_by_pipeline() { 4095 } else if times() { 1023 } else { 255 }
}

/// Marks not taken since the last report because their list was full.
static FULL: AtomicU64 = AtomicU64::new(0);

/// Frames presented since the last report: what the sums are divided by.
/// (The frame line's own count is of its last second only, and the line
/// and the report come every five.)
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// At each frame presented.
#[inline(always)]
pub(crate) fn frame() {
    if times() {
        FRAMES.fetch_add(1, Ordering::Relaxed);
    }
}

thread_local! {
    /// What the title is recording on this thread ([`title_records`]).
    static SCOPE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Says what the title records on this thread from here on (`None`:
/// nothing named), and what was said before: the name of a zone around
/// the work recorded meanwhile. For a hook around a stretch of the
/// title's recording, which puts back what it got.
pub fn title_records(what: Option<&'static str>) -> Option<&'static str> {
    SCOPE.replace(what)
}

/// The timestamps of a list and where they are read.
struct Stamps {
    heap: ID3D12QueryHeap,
    /// Room for the heap's timestamps twice: a close reads them back into
    /// the first half, and a close that measures the read-back
    /// ([`PROBE_EVERY`]) into the second half first.
    back: ID3D12Resource,
    /// `back`, mapped for as long as it lives.
    at: *const u64,
    /// The heap's timestamps: the bytes of half of `back`, over 8.
    count: u32,
}

/// A place in a list where its work became another kind.
struct Mark {
    scope: Option<&'static str>,
    name: Cow<'static, str>,
}

#[derive(Default)]
struct Marks {
    stamps: Option<Stamps>,
    /// Mark `i` is at timestamp `i`.
    marks: Vec<Mark>,
    /// Whether this recording takes timestamps: a profiler was connected
    /// at its first mark.
    on: bool,
    /// Timestamps the close copied out (0: none): one for each mark and
    /// the close's.
    closed: usize,
    /// The close measured its read-back ([`PROBE_EVERY`]): one more
    /// timestamp is behind those, taken after a read-back.
    probed: bool,
}

// SAFETY: the pointer is into a mapped buffer the struct owns.
unsafe impl Send for Marks {}

/// A host list's marks.
#[derive(Default)]
pub(crate) struct OnList {
    /// What the last mark was for (0: none since the reset).
    key: AtomicU64,
    marks: Mutex<Marks>,
    /// With [`census`]: where the list's recording came from (an
    /// `ORIGIN_`, 0: not said), set where it is opened ([`origin`]).
    origin: AtomicU8,
    /// With [`census`]: whether the recording charged an indirect budget
    /// (`HostList::budget`), said at its close ([`close`]).
    budget: AtomicBool,
    /// While a measured scene alternates switches (`crate::bench::working`):
    /// when the recording was opened, at its first mark, and closed
    /// (`crate::bench::now_us`; 0: not said), and the blocks it was so in.
    when: [AtomicU64; 2],
    blocks: [AtomicU32; 2],
}

impl OnList {
    fn marks(&self) -> std::sync::MutexGuard<'_, Marks> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// For a list taken into use again.
    pub(crate) fn reset(&self) {
        if !on() {
            return;
        }
        self.key.store(0, Ordering::Relaxed);
        if census() {
            self.origin.store(ORIGIN_NONE, Ordering::Relaxed);
            self.budget.store(false, Ordering::Relaxed);
        }
        let mut m = self.marks();
        m.marks.clear();
        (m.on, m.closed, m.probed) = (false, 0, false);
    }

    /// The recording's place `at` (0: opened, 1: closed) is now.
    fn passes(&self, at: usize) {
        let now = if crate::bench::working() { crate::bench::now_us().max(1) } else { 0 };
        self.when[at].store(now, Ordering::Relaxed);
        self.blocks[at].store(if now == 0 { 0 } else { crate::alternate::block_now() }, Ordering::Relaxed);
    }

    /// How a list of the title's was recorded, sent as `sent`: none where that
    /// was not all noted.
    fn recording(&self, sent: &Sending) -> Option<crate::bench::Recording> {
        let [opened_us, closed_us] = self.when.each_ref().map(|t| t.load(Ordering::Relaxed));
        (opened_us != 0 && closed_us != 0 && sent.at_us != 0).then(|| crate::bench::Recording {
            opened_us,
            closed_us,
            blocks: self.blocks.each_ref().map(|b| b.load(Ordering::Relaxed)),
            sent_us: sent.at_us,
        })
    }
}

/// FAVELA (13/12, M7 of `integ/BOLHAS-PLACA-PLANO-1213.md`), measurement
/// only, with `LARP_CARD_TIMES` (`LARP_LIST_CENSUS=1`; off unless set):
/// each landed list is counted by where its recording came from (an
/// `ORIGIN_`, [`origin`]), whether it held a draw or dispatch, and whether
/// it charged an indirect budget; a line per report ([`census_line`]).
pub(crate) fn census() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_LIST_CENSUS");
        let on = asked && times();
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_LIST_CENSUS=1: landed lists are counted by origin (measurement only)");
        } else if asked {
            tracing::warn!(target: "larp_gpu::host", "LARP_LIST_CENSUS=1 does nothing without LARP_CARD_TIMES=1");
        }
        on
    })
}

/// Where a list's recording came from ([`origin`]): not said.
pub(crate) const ORIGIN_NONE: u8 = 0;
/// The title's reset of its list (`crate::list`'s `reset`).
pub(crate) const ORIGIN_RESET: u8 = 1;
/// The part after a wait for a memory value (`crate::list`'s `cut`).
pub(crate) const ORIGIN_WAIT: u8 = 2;
/// The part after a bottom-of-pipe value write (`crate::list`'s `end_at_write`).
pub(crate) const ORIGIN_WRITE: u8 = 3;
/// The layer's state preludes ([`layer`], "layer: preludes").
pub(crate) const ORIGIN_PRELUDE: u8 = 4;
/// The title's waits recorded again ([`layer`], the sync list).
pub(crate) const ORIGIN_SYNC: u8 = 5;
/// Any other list of the layer's own ([`layer`]).
pub(crate) const ORIGIN_LAYER: u8 = 6;
/// Frame generation's ([`own_open`]).
pub(crate) const ORIGIN_OWN: u8 = 7;
/// How many `ORIGIN_`s there are.
const ORIGINS: usize = 8;

/// The names of the `ORIGIN_`s, for [`census_line`].
const ORIGIN_NAMES: [&str; ORIGINS] = [
    "not said",
    "the title's reset",
    "parts after a wait",
    "parts after a write",
    "preludes",
    "sync",
    "the layer's own",
    "frame generation's",
];

/// The `ORIGIN_` of a list of the layer's own named `name` ([`layer`]).
fn layer_origin(name: &str) -> u8 {
    match name {
        "layer: preludes" => ORIGIN_PRELUDE,
        "layer: title's waits for earlier work, recorded again" => ORIGIN_SYNC,
        OWN_GENERATION | OWN_SHOWS | OWN_PRELUDE => ORIGIN_OWN,
        _ => ORIGIN_LAYER,
    }
}

/// With [`census`]: `list`'s recording, opened now, came from `origin` (an
/// `ORIGIN_`).
#[inline(always)]
pub(crate) fn origin(list: &HostList, origin: u8) {
    if census() {
        list.zones.origin.store(origin, Ordering::Relaxed);
    }
}

/// Since the last report, per `ORIGIN_`: lists landed, of them those with
/// no draw or dispatch, and those that charged an indirect budget.
static CENSUS: [[AtomicU64; 3]; ORIGINS] = [const { [const { AtomicU64::new(0) }; 3] }; ORIGINS];

/// Where a landed list goes in [`CENSUS`]: its origin (one past the last is
/// read as not said) and whether it held no draw or dispatch, its marks
/// being `marks` (a title list's first is [`START`], and only a draw or
/// dispatch, or work of the layer's own, marks again; a list of the
/// layer's own holds none by what it is).
fn census_class<'a>(origin: u8, mut marks: impl Iterator<Item = &'a str>) -> (usize, bool) {
    let origin = if usize::from(origin) < ORIGINS { usize::from(origin) } else { usize::from(ORIGIN_NONE) };
    let layers = matches!(origin as u8, ORIGIN_PRELUDE | ORIGIN_SYNC | ORIGIN_LAYER | ORIGIN_OWN);
    (origin, layers || marks.all(|m| m == START))
}

/// With [`census`], behind the report: the line of [`CENSUS`].
fn census_line(frames: f64) {
    let c: [[u64; 3]; ORIGINS] = std::array::from_fn(|o| std::array::from_fn(|k| CENSUS[o][k].swap(0, Ordering::Relaxed)));
    if !census() {
        return;
    }
    let n = |v: u64| v as f64 / frames;
    let all: u64 = c.iter().map(|o| o[0]).sum();
    let bare: u64 = c.iter().map(|o| o[1]).sum();
    let budget: u64 = c.iter().map(|o| o[2]).sum();
    let by: Vec<String> = c
        .iter()
        .zip(ORIGIN_NAMES)
        .filter(|(o, _)| o[0] > 0)
        .map(|(o, name)| format!("{name} {:.1} ({:.1} without a draw or dispatch, {:.1} with an indirect budget)", n(o[0]), n(o[1]), n(o[2])))
        .collect();
    tracing::info!(
        target: "larp_gpu::host",
        "lists per frame (LARP_LIST_CENSUS) over {frames:.0} frames: {:.1}; without a draw or dispatch {:.1}; with an indirect \
         budget {:.1}; by origin: {}",
        n(all),
        n(bare),
        n(budget),
        by.join("; ")
    );
}

/// Discards any recorded marks on a list that is skipped without submission,
/// so `landed` does not read stale or unpopulated GPU timestamps for it.
pub(crate) fn discard(list: &HostList) {
    list.zones.reset();
}

/// A heap of `count` timestamps for a list and its read-back buffer: one
/// for each mark the list may take, the close's, and the one a close that
/// measures its read-back takes.
fn stamps(count: u32) -> Option<Stamps> {
    let device = &crate::host::host()?.device;
    let mut heap: Option<ID3D12QueryHeap> = None;
    let mut back: Option<ID3D12Resource> = None;
    let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: u64::from(count) * 8 * 2,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut at = std::ptr::null_mut();
    // SAFETY: plain object creation; a read-back buffer may stay mapped.
    unsafe {
        device
            .CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 },
                &mut heap,
            )
            .ok()?;
        device
            .CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)
            .ok()?;
        back.as_ref()?.Map(0, None, Some(&mut at)).ok()?;
    }
    crate::hostmem::committed(crate::hostmem::Pool::Diagnostics, &readback, back.as_ref()?);
    Some(Stamps { heap: heap?, back: back?, at: at.cast(), count })
}

/// Before work of kind `what` (not 0) is recorded into `list`: a mark
/// named by `name` if the last one was for another kind or under another
/// phase of the title's.
#[inline(always)]
pub(crate) fn mark(list: &HostList, what: u64, name: impl FnOnce() -> Cow<'static, str>) {
    if !on() {
        return;
    }
    let scope = SCOPE.get();
    let key = (what ^ scope.map_or(0, |s| (s.as_ptr() as u64).rotate_left(32))) | 1;
    if list.zones.key.load(Ordering::Relaxed) != key {
        marked(&list.list, &list.zones, key, scope, name());
    }
}

/// [`mark`] before a dispatch with pipeline `p`: by its program, or with
/// [`lite`] one mark for a run of dispatches ([`DISPATCHES`]). Off, the
/// one check [`mark`] makes.
#[inline(always)]
pub(crate) fn dispatch(list: &HostList, p: &crate::pipeline::host::HostPipeline) {
    if !on() {
        return;
    }
    if lite() {
        own(list, DISPATCHES);
    } else {
        mark(list, p.pso.as_raw() as u64, || pipeline(p));
    }
}

/// [`mark`] for work of the layer's own, by its name.
#[inline(always)]
pub(crate) fn own(list: &HostList, name: &'static str) {
    mark(list, name.as_ptr() as u64, || Cow::Borrowed(name));
}

/// A mark of `zones`, the marks of `list`, open.
fn marked(
    list: &ID3D12GraphicsCommandList,
    zones: &OnList,
    key: u64,
    scope: Option<&'static str>,
    name: Cow<'static, str>,
) {
    zones.key.store(key, Ordering::Relaxed);
    let mut m = zones.marks();
    if m.marks.is_empty() {
        zones.passes(0);
        m.on = times() || larp_tracy::connected();
        if m.on && m.stamps.is_none() {
            m.stamps = stamps(limit() as u32 + 2);
            m.on = m.stamps.is_some();
        }
    }
    if !m.on {
        return;
    }
    if m.marks.len() == limit() {
        FULL.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let at = m.marks.len() as u32;
    if let Some(stamps) = &m.stamps {
        // SAFETY: an open list and its own heap.
        unsafe { list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, at) };
    }
    m.marks.push(Mark { scope, name });
}

/// At the close of `list`, behind everything recorded into it: the last
/// timestamp, and all of them into the list's buffer.
pub(crate) fn close(list: &HostList) {
    if !on() {
        return;
    }
    if census() {
        list.zones.budget.store(list.budget_charged(), Ordering::Relaxed);
    }
    list.zones.passes(1);
    close_on(&list.list, &list.zones);
}

/// [`close`] of `list`, whose marks are `zones`.
fn close_on(list: &ID3D12GraphicsCommandList, zones: &OnList) {
    let mut m = zones.marks();
    let count = m.marks.len() as u32;
    if !m.on || count == 0 {
        return;
    }
    let Some(stamps) = &m.stamps else {
        return;
    };
    // One close in so many measures what the read-back takes: the same
    // read-back first, into the buffer's second half, and a timestamp
    // behind it. The read-back that counts then takes that timestamp too.
    let probed = times() && PROBES.fetch_add(1, Ordering::Relaxed) % PROBE_EVERY == 0;
    // SAFETY: an open list, its own heap and read-back buffer.
    unsafe {
        list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, count);
        if probed {
            let half = u64::from(stamps.count) * 8;
            list.ResolveQueryData(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, count + 1, &stamps.back, half);
            list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, count + 1);
        }
        list.ResolveQueryData(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, count + 1 + u32::from(probed), &stamps.back, 0);
    }
    (m.closed, m.probed) = (count as usize + 1, probed);
}

/// A list's read-back of its timestamps is on the card behind its last
/// timestamp, in the time before the next list ([`between`]). One close in
/// this many measures it, on lists as they come.
const PROBE_EVERY: u64 = 8;

/// The closes since the start, for [`PROBE_EVERY`].
static PROBES: AtomicU64 = AtomicU64::new(0);

/// What the measured read-backs took since the last report, per host queue.
static READ_BACKS: [Mutex<Sum>; 2] = [const { Mutex::new(Sum { stretches: 0, ticks: 0, longest: 0 }) }; 2];

/// A list of the layer's own ([`layer`]), one recording of it: its one
/// mark, the host queue that runs it, and where among its submission's
/// lists it runs.
pub(crate) struct Layer {
    /// The list, for [`layer_close`] to find it by.
    list: usize,
    zones: OnList,
    queue: usize,
    /// Sent to the graphics queue at once, ahead of its submission's
    /// lists; else among them, on the submission's queue.
    ahead: bool,
    /// Among them: before the submission's title list of this place in
    /// the order they run (their number: behind all of them). Set by
    /// [`layers_before`].
    at: Option<usize>,
    /// Sent ahead: how it was sent, a submission of its own. Among the
    /// submission's lists, it is sent as they are.
    sent: Sending,
}

thread_local! {
    /// The layer's own lists recorded on this thread for the submission
    /// it prepares, in the order they were closed ([`layers_sent`] takes
    /// them).
    static LAYERS: RefCell<Vec<Layer>> = const { RefCell::new(Vec::new()) };
}

/// Layers whose runs were read, or will not be: their timestamps are
/// used again by the next [`layer`].
static SPARE: Mutex<Vec<Layer>> = Mutex::new(Vec::new());

/// At the start of `list`, a list of the layer's own, open and recorded
/// while a submission is prepared on this thread (or, the present's copy,
/// right before it): its first timestamp, under `name`. `ahead`: the list
/// goes to the graphics queue at once, ahead of the submission's lists;
/// else it runs among them. [`layer_close`] takes its last.
pub(crate) fn layer(list: &ID3D12GraphicsCommandList, ahead: bool, name: &'static str) {
    if !on() || !(times() || larp_tracy::connected()) {
        return;
    }
    let Some(layer) = layer_open(list, ahead, name) else {
        return;
    };
    LAYERS.with(|l| l.borrow_mut().push(layer));
}

/// A [`Layer`] for `list` (spare, or with timestamps of its own), its first
/// timestamp taken under `name`.
fn layer_open(list: &ID3D12GraphicsCommandList, ahead: bool, name: &'static str) -> Option<Layer> {
    let spare = SPARE.lock().unwrap_or_else(|e| e.into_inner()).pop();
    let mut layer = match spare {
        Some(layer) => layer,
        None => {
            // One mark, the close's, and a measured read-back's.
            let stamps = stamps(3)?;
            let zones = OnList::default();
            zones.marks().stamps = Some(stamps);
            Layer { list: 0, zones, queue: 0, ahead: false, at: None, sent: Sending::default() }
        }
    };
    layer.zones.reset();
    (layer.list, layer.queue, layer.ahead, layer.at) = (list.as_raw() as usize, crate::queues::GRAPHICS, ahead, None);
    layer.sent = Sending::default();
    if census() {
        layer.zones.origin.store(layer_origin(name), Ordering::Relaxed);
    }
    marked(list, &layer.zones, name.as_ptr() as u64 | 1, None, Cow::Borrowed(name));
    Some(layer)
}

/// The zone of frame generation's lists that make the generated pictures
/// ([`own_open`]).
pub(crate) const OWN_GENERATION: &str = "layer: frame generation (DLSS-G)";
/// The zone of frame generation's lists that show a picture.
pub(crate) const OWN_SHOWS: &str = "layer: frame generation's shows";
/// FAVELA (13/12, `LARP_FG_COMPUTE`): the zone of frame generation's list on
/// the graphics queue that copies the title's picture and readies ours
/// before the evaluations run on frame generation's own compute queue
/// (`crate::dlssfg`); the evaluations stay under [`OWN_GENERATION`], on the
/// compute queue's row.
pub(crate) const OWN_PRELUDE: &str = "layer: frame generation's picture copy (before its compute queue)";

/// With [`own_times`]: at the start of `list`, a list of frame generation's
/// (`crate::dlssfg`, no flight's), open: its first timestamp, under `name`
/// ([`OWN_GENERATION`], [`OWN_SHOWS`]). [`own_close`] takes its last before
/// the list closes; [`own_sending_on`] and [`own_sent`] note how it went to
/// the graphics queue, and [`own_landed`] reads it once its fence passed
/// it ([`own_unread`] if it did not run).
pub(crate) fn own_open(list: &ID3D12GraphicsCommandList, name: &'static str) -> Option<Layer> {
    if !own_times() {
        return None;
    }
    let layer = layer_open(list, true, name)?;
    if census() {
        layer.zones.origin.store(ORIGIN_OWN, Ordering::Relaxed);
    }
    Some(layer)
}

/// Before `list`, a list [`own_open`] began as `layer`, closes: its last
/// timestamp, and all of them into its buffer.
pub(crate) fn own_close(list: &ID3D12GraphicsCommandList, layer: &Layer) {
    close_on(list, &layer.zones);
}

/// Right before a list of ours goes to the graphics queue: how it was sent,
/// a submission of its own, read as [`Sending::now`] reads it but leaving
/// the waits put on the queue to the title's next submission (taking only
/// [`UNTIMED`]). FAVELA (`LARP_FG_COMPUTE`): for a list whose timestamps go
/// to host queue `queue`'s row (frame generation's own compute queue lands
/// on the compute queue's row; the card's timestamp clock is one for all
/// its queues), with the waits `waits` (`WAIT_` bits) put on the queue
/// right ahead of it by the sender itself ([`WAIT_FG`]).
pub(crate) fn own_sending_on(host: &crate::host::Host, queue: usize, waits: u8) -> Sending {
    Sending::next(host, queue, || untimed_taken(queue) | waits, 0)
}

/// `layer` ([`own_open`]) is of a list that runs on a queue whose
/// timestamps go to host queue `queue`'s row, not the graphics queue's.
pub(crate) fn own_on_queue(layer: &mut Layer, queue: usize) {
    layer.queue = queue;
}

/// `layer` ([`own_open`]) went to the graphics queue as `sent`
/// ([`own_sending_on`]).
pub(crate) fn own_sent(layer: &mut Layer, sent: Sending) {
    layer.sent = sent;
}

/// Once the fence of the list `layer` timed ([`own_open`]) passed its
/// value: its stretch, as [`landed`] lands a list's, on the graphics queue;
/// its timestamps are used again.
pub(crate) fn own_landed(layer: Layer) {
    census_add(&layer.zones);
    landed_on(layer.queue, &layer.zones, layer.sent);
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).push(layer);
}

/// A list `layer` timed did not run: its timestamps are used again unread.
pub(crate) fn own_unread(layer: Layer) {
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).push(layer);
}

/// Before `list`, a list of the layer's own that [`layer`] began, is
/// closed: [`close`] for it.
pub(crate) fn layer_close(list: &ID3D12GraphicsCommandList) {
    if !on() {
        return;
    }
    let at = list.as_raw() as usize;
    LAYERS.with(|layers| {
        if let Some(layer) = layers.borrow_mut().iter_mut().rev().find(|x| x.list == at && x.zones.marks().closed == 0) {
            close_on(list, &layer.zones);
            // (A send ahead goes to its queue right after its close.)
            if layer.ahead
                && times()
                && let Some(host) = crate::host::host()
            {
                layer.sent = Sending::now(host, crate::queues::GRAPHICS);
            }
        }
    });
}

/// A wait a host queue was told to make before it runs what is sent to it
/// from then on ([`behind`]): for the copy queue's fence.
pub(crate) const WAIT_COPY: u8 = 1;
/// For the other host queue's fence.
pub(crate) const WAIT_OTHER: u8 = 2;
/// The compute queue's, for the relay's fetch of card copies.
pub(crate) const WAIT_FETCH: u8 = 4;
/// FAVELA (13/12, `LARP_FG_COMPUTE`): frame generation's own compute queue,
/// waited for by the graphics queue ahead of the list that shows the first
/// generated picture of a frame (`crate::dlssfg`).
pub(crate) const WAIT_FG: u8 = 16;
/// Not a wait: lists of ours without timestamps or a `Present` went to the
/// queue since its last submission ([`untimed_sent`], with
/// [`own_times`] only). Kept apart from [`WAITS`], which [`sending`]
/// clears on another thread, in [`UNTIMED_SENT`].
pub(crate) const UNTIMED: u8 = 8;

/// FAVELA 20/12, measurement only, with `LARP_CARD_TIMES`
/// (`LARP_CARD_TIMES_ALL=1`; off unless set): the report says every compute
/// program's time, not the heaviest forty kinds alone ([`every_compute`]).
fn all_programs() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_CARD_TIMES_ALL");
        let on = asked && times() && !lite();
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_CARD_TIMES_ALL=1: every compute program's time is said (measurement only)");
        } else if asked {
            tracing::warn!(target: "larp_gpu::host", "LARP_CARD_TIMES_ALL=1 does nothing without LARP_CARD_TIMES=1");
        }
        on
    })
}

/// The line of [`all_programs`]: of `all` (ms a frame, stretches a frame, the
/// longest stretch in ms, the name; heaviest first) the compute programs.
fn every_compute(all: &[(f64, f64, f64, String)], frames: f64) -> String {
    let of: Vec<_> = all.iter().filter(|(.., name)| name.starts_with("compute ") || name.contains("[compute ")).collect();
    let sum: f64 = of.iter().map(|(ms, ..)| ms).sum();
    let each: Vec<String> = of.iter().map(|(ms, n, longest, name)| format!("{name} {ms:.4} ({n:.1}, {longest:.3})")).collect();
    format!(
        "every compute program's time on the card (LARP_CARD_TIMES_ALL), per frame over {frames:.0} frames: {sum:.3} ms in {} \
         programs, as ms a frame (stretches a frame, the longest stretch in ms): {}",
        of.len(),
        each.join("; ")
    )
}

/// FAVELA (13/12, M5 of `integ/BOLHAS-PLACA-PLANO-1213.md`), measurement
/// only, with `LARP_CARD_TIMES` (`LARP_CARD_TIMES_OWN=1`; off unless set):
/// frame generation's lists on the graphics queue take timestamps
/// ([`own_open`]), landed when their own fence passes them ([`own_landed`]:
/// they are no flight), under "layer: frame generation (DLSS-G)" and
/// "layer: frame generation's shows"; and a submission sent behind lists of
/// ours without timestamps or a `Present` on its queue is told apart in the
/// time between lists ([`UNTIMED`]).
pub(crate) fn own_times() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_CARD_TIMES_OWN");
        let on = asked && times();
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_CARD_TIMES_OWN=1: frame generation's lists take timestamps (measurement only)");
        } else if asked {
            tracing::warn!(target: "larp_gpu::host", "LARP_CARD_TIMES_OWN=1 does nothing without LARP_CARD_TIMES=1");
        }
        on
    })
}

/// Per host queue: lists of ours without timestamps or a `Present` went to
/// it since its last submission's first lists ([`untimed_sent`]); taken by
/// the next [`Sending::now`] or [`own_sending_on`] with a swap, so that no
/// other thread's clearing of [`WAITS`] loses it.
static UNTIMED_SENT: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

/// Host queue `queue` was sent a list of ours that takes no timestamps, or
/// a swap chain presenting on it was presented ([`UNTIMED`]). With
/// [`own_times`] only.
pub(crate) fn untimed_sent(queue: usize) {
    if own_times() {
        UNTIMED_SENT[queue].store(true, Ordering::Release);
    }
}

/// [`UNTIMED`] if [`untimed_sent`] marked `queue` since it was last taken.
fn untimed_taken(queue: usize) -> u8 {
    if UNTIMED_SENT[queue].swap(false, Ordering::AcqRel) { UNTIMED } else { 0 }
}

/// The waits (`WAIT_`) and their copy-class attribution for each host queue
/// since a submission's first lists were last sent to it. Low eight bits are
/// wait flags; high eight bits are the classes of copies behind `WAIT_COPY`.
/// One atomic word makes recording, taking and clearing one indivisible
/// snapshot: a concurrent producer belongs wholly to the old or new snapshot.
/// (larpcity/larp #6532 by ExzoTikStyle, GPL-3.0.)
static WAITS: [AtomicU16; 2] = [const { AtomicU16::new(0) }; 2];

/// How many sets of copy-class bits the report tells apart.
const COPY_WAIT_SETS: usize = crate::host::COPY_WAIT_SETS;
const _: () = assert!(COPY_WAIT_SETS <= (u8::MAX as usize) + 1);

fn record_copy_wait(waits: &AtomicU16, classes: u8) {
    waits.fetch_or(u16::from(WAIT_COPY) | (u16::from(classes) << 8), Ordering::Relaxed);
}

fn record_queue_wait(waits: &AtomicU16, what: u8) {
    waits.fetch_or(u16::from(what), Ordering::Relaxed);
}

fn take_queue_waits(waits: &AtomicU16) -> (u8, u8) {
    let snapshot = waits.swap(0, Ordering::Relaxed);
    (snapshot as u8, (snapshot >> 8) as u8)
}

fn clear_queue_waits(waits: &AtomicU16) {
    waits.store(0, Ordering::Relaxed);
}

/// Host queue `queue` was told to wait for the copy queue's fence, at a
/// value whose copies not yet run carried `classes`
/// (`crate::host::copy_wait_classes_name` bits). With the sums on only.
pub(crate) fn behind_copies(queue: usize, classes: u8) {
    if times() {
        record_copy_wait(&WAITS[queue], classes);
    }
}

/// Host queue `queue` was told to make the wait `what` (a `WAIT_`): the
/// next submission sent to it stands behind it. With the sums on only.
pub(crate) fn behind(queue: usize, what: u8) {
    if times() {
        record_queue_wait(&WAITS[queue], what);
    }
}

/// What a submission stood behind, for the report: the waits `behind`
/// (`WAIT_` bits) put on its queue ahead of it.
fn behind_name(behind: u8) -> &'static str {
    match behind {
        0 => "no wait put on the queue",
        WAIT_COPY => "behind a wait for the copy queue",
        WAIT_OTHER => "behind a wait for the other queue",
        WAIT_FETCH => "behind a wait for the relay's fetch",
        WAIT_FG => "behind a wait for frame generation's compute queue",
        UNTIMED => "no wait put on the queue, behind lists of ours without timestamps or a present",
        b if b == WAIT_FG | UNTIMED => {
            "behind a wait for frame generation's compute queue and lists of ours without timestamps or a present"
        }
        b if b & UNTIMED != 0 => "behind waits of several kinds and lists of ours without timestamps or a present",
        _ => "behind waits of several kinds",
    }
}

/// How many submissions [`Sending`] numbered so far.
static SUBMISSIONS: AtomicU64 = AtomicU64::new(0);

/// How lists came to their queue: the submission they were sent as, by a
/// number of its own (0: none taken); what the queue's clock read before
/// the call that sent its first lists (0: not read); and the waits put on
/// the queue ahead of them (`WAIT_` bits); and the title's frame it was
/// sent in ([`long_frames`]).
#[derive(Clone, Copy, Default)]
pub(crate) struct Sending {
    submission: u64,
    clock: u64,
    behind: u8,
    /// Of a wait for the copy queue among `behind`: what its copies not
    /// yet run carried (larpcity/larp #6532).
    copies: u8,
    frame: u64,
    /// The same clock for the timeline (`LARP_FRAME_TIMELINE`).
    kept: crate::timeline::CardClock,
    /// When it was sent, while a measured scene alternates switches
    /// (`crate::bench::now_us`; else 0).
    at_us: u64,
}

impl Sending {
    /// A submission about to go to host queue `queue`.
    fn now(host: &crate::host::Host, queue: usize) -> Self {
        let (behind, copies) = take_queue_waits(&WAITS[queue]);
        Sending::next(host, queue, || behind | untimed_taken(queue), copies)
    }

    /// The next number, for a submission to host queue `queue` behind the waits `behind` tells of,
    /// asked once the clock is read.
    fn next(host: &crate::host::Host, queue: usize, behind: impl FnOnce() -> u8, copies: u8) -> Self {
        let submission = SUBMISSIONS.fetch_add(1, Ordering::Relaxed) + 1;
        let clock = host.queue_clock(queue);
        let behind = behind();
        Sending {
            submission,
            clock: clock.map_or(0, |(now, _)| now),
            behind,
            copies,
            frame: crate::frame::current(),
            kept: crate::timeline::sends(submission, queue, behind, clock),
            at_us: if crate::bench::working() { crate::bench::now_us() } else { 0 },
        }
    }
}

/// No submission.
const UNSENT: Sending =
    Sending { submission: 0, clock: 0, behind: 0, copies: 0, frame: 0, kept: crate::timeline::CardClock::UNREAD, at_us: 0 };

thread_local! {
    /// How the submission this thread prepares was sent, from its first
    /// lists' send on.
    static SENT: Cell<Sending> = const { Cell::new(UNSENT) };
}

/// Before lists of the submission this thread prepares go to host queue
/// `queue`: noted at the first of them, for the time between lists
/// ([`between`]). With the sums on only.
pub(crate) fn sending(host: &crate::host::Host, queue: usize) {
    if !times() {
        return;
    }
    if SENT.get().submission == 0 {
        SENT.set(Sending::now(host, queue));
    } else {
        // A wait put between a submission's sends holds lists inside it,
        // not the next submission.
        clear_queue_waits(&WAITS[queue]);
    }
}

/// What [`sending`] noted for the submission this thread prepared, for its
/// flight, which lands its lists with it ([`landed`]).
pub(crate) fn sent_at() -> Sending {
    SENT.take()
}

/// In a submission's preparing on host queue `queue`, once the lists of
/// the layer's own that run before its title list of place `run` (in the
/// order they run) are recorded: those not placed yet are placed there.
pub(crate) fn layers_before(run: usize, queue: usize) {
    if !on() {
        return;
    }
    LAYERS.with(|layers| {
        for layer in layers.borrow_mut().iter_mut().filter(|x| !x.ahead && x.at.is_none()) {
            (layer.at, layer.queue) = (Some(run), queue);
        }
    });
}

/// At the end of a submission's preparing on host queue `queue`, with
/// `runs` title lists: the lists of the layer's own it recorded, those not
/// placed yet behind every title list, in the order the queues run them
/// (the sends ahead first). For its flight, which lands them
/// ([`layers_landed`]).
pub(crate) fn layers_sent(runs: usize, queue: usize) -> Vec<Layer> {
    if !on() {
        return Vec::new();
    }
    layers_before(runs, queue);
    let mut layers = LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    layers.sort_by_key(|l| (l.at.unwrap_or(0), !l.ahead));
    layers
}

/// At the end of a submission waited for at once, once it has run: the
/// lists of the layer's own it recorded are not read, as its title lists
/// are not.
pub(crate) fn layers_unread() {
    if !on() {
        return;
    }
    SENT.take();
    let layers = LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).extend(layers);
}

/// As a flight lands, before its title list of place `run` in the order
/// they ran (`usize::MAX`: behind the last): its lists of the layer's own
/// that ran before it ([`layers_sent`]), each as [`landed`] lands a list.
/// `sent`: the flight's [`sent_at`].
pub(crate) fn layers_landed(layers: &mut Vec<Layer>, run: usize, sent: Sending) {
    if layers.is_empty() {
        return;
    }
    let n = layers.iter().take_while(|l| l.at.unwrap_or(0) <= run).count();
    let done: Vec<Layer> = layers.drain(..n).collect();
    for layer in &done {
        census_add(&layer.zones);
        landed_on(layer.queue, &layer.zones, if layer.ahead { layer.sent } else { sent });
    }
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).extend(done);
}

/// A host queue's row in the profiler, and when the profiler was last told
/// what the queue's clock reads.
struct Row {
    row: larp_tracy::CardRow,
    synced: Mutex<std::time::Instant>,
}

/// Host queue `queue`'s row, made at its first use; the profiler is told
/// the clock's reading again every second.
fn row(queue: usize) -> Option<&'static larp_tracy::CardRow> {
    static ROWS: [OnceLock<Option<Row>>; 2] = [const { OnceLock::new() }; 2];
    let host = crate::host::host()?;
    let row = ROWS[queue]
        .get_or_init(|| {
            let made = host.queue_clock(queue).and_then(|(now, hz)| {
                let name = ["card: graphics queue", "card: compute queue"][queue];
                larp_tracy::CardRow::new(name, now as i64, (1e9 / hz.max(1) as f64) as f32)
            });
            if made.is_none() {
                tracing::warn!(queue, "card time zones: none for this queue; its clock could not be read against ours");
            }
            made.map(|row| Row { row, synced: Mutex::new(std::time::Instant::now()) })
        })
        .as_ref()?;
    let mut synced = row.synced.lock().unwrap_or_else(|e| e.into_inner());
    if synced.elapsed().as_secs() >= 1
        && let Some((now, _)) = host.queue_clock(queue)
    {
        row.row.sync(now as i64);
        *synced = std::time::Instant::now();
    }
    Some(&row.row)
}

/// After the card ran `list` on host queue `queue`, lists in the order it
/// ran them: the list's zones, to the profiler. `sent`: how the list's
/// submission was sent ([`sent_at`]).
pub(crate) fn landed(queue: usize, list: &HostList, sent: Sending) {
    if !on() {
        return;
    }
    census_add(&list.zones);
    if let Some(recording) = list.zones.recording(&sent) {
        crate::bench::list_recorded(sent.frame, recording);
    }
    landed_on(queue, &list.zones, sent);
}

/// With [`census`]: a landed list whose marks are `zones`, counted
/// ([`CENSUS`]), timed or not.
fn census_add(zones: &OnList) {
    if !census() {
        return;
    }
    let (origin, bare) = {
        let m = zones.marks();
        census_class(zones.origin.load(Ordering::Relaxed), m.marks.iter().map(|k| k.name.as_ref()))
    };
    CENSUS[origin][0].fetch_add(1, Ordering::Relaxed);
    if bare {
        CENSUS[origin][1].fetch_add(1, Ordering::Relaxed);
    }
    if zones.budget.load(Ordering::Relaxed) {
        CENSUS[origin][2].fetch_add(1, Ordering::Relaxed);
    }
}

/// [`landed`] for a list whose marks are `zones`.
fn landed_on(queue: usize, zones: &OnList, sent: Sending) {
    let m = zones.marks();
    let Some(stamps) = m.stamps.as_ref().filter(|_| m.closed == m.marks.len() + 1) else {
        return;
    };
    // SAFETY: the mapped buffer the list's run copied `closed` timestamps
    // into; the run is over.
    let t = unsafe { std::slice::from_raw_parts(stamps.at, m.closed + usize::from(m.probed)) };
    if times() {
        sum(queue, &m.marks, t);
        sum_frame(queue, sent.frame, &m.marks, t);
        crate::bench::list_ran(sent.frame, queue, t[0], t[m.closed - 1]);
        // The list's end: its close, or behind the read-back a close that
        // measured it took first, so that the time to the next list holds
        // one read-back as any list's does.
        let mut end = t[m.closed - 1];
        if m.probed {
            READ_BACKS[queue].lock().unwrap_or_else(|e| e.into_inner()).add(t[m.closed].saturating_sub(end));
            end = end.max(t[m.closed]);
        }
        // (Named by what it did longest.)
        crate::timeline::card(queue, sent.submission, sent.kept, (t[0], end), || {
            let longest = (0..m.marks.len()).max_by_key(|&k| t[k + 1].saturating_sub(t[k])).unwrap_or(0);
            m.marks[longest].name.clone()
        });
        SPANS[queue].lock().unwrap_or_else(|e| e.into_inner()).spans.push(Span {
            start: t[0],
            end,
            sent,
            last: m.marks[m.marks.len() - 1].name.clone(),
        });
    }
    if !larp_tracy::ON || !larp_tracy::connected() {
        return;
    }
    let Some(row) = row(queue) else {
        return;
    };
    let same = |a: Option<&str>, b: Option<&str>| a.map(str::as_ptr) == b.map(str::as_ptr);
    let mut i = 0;
    while i < m.marks.len() {
        let scope = m.marks[i].scope;
        let end = (i + 1..m.marks.len()).find(|&j| !same(m.marks[j].scope, scope)).unwrap_or(m.marks.len());
        if let Some(scope) = scope {
            row.begin(scope, t[i] as i64);
        }
        for k in i..end {
            row.begin(&m.marks[k].name, t[k] as i64);
            row.end(t[k + 1] as i64);
        }
        if scope.is_some() {
            row.end(t[end] as i64);
        }
        i = end;
    }
}

/// What the card's time by what ran holds of one kind of work on one queue
/// since the last report: its stretches, their ticks, the longest one's.
#[derive(Default, Clone, Copy)]
struct Sum {
    stretches: u64,
    ticks: u64,
    longest: u64,
}

/// [`Sum`]s by mark name, per host queue.
static SUMS: [Mutex<Option<std::collections::HashMap<String, Sum>>>; 2] = [const { Mutex::new(None) }; 2];

/// Adds a landed list's stretches to the sums of `queue`.
fn sum(queue: usize, marks: &[Mark], t: &[u64]) {
    let mut sums = SUMS[queue].lock().unwrap_or_else(|e| e.into_inner());
    let sums = sums.get_or_insert_with(Default::default);
    for (k, mark) in marks.iter().enumerate() {
        let ticks = t[k + 1].saturating_sub(t[k]);
        let s = match sums.get_mut(mark.name.as_ref()) {
            Some(s) => s,
            None => sums.entry(mark.name.as_ref().to_owned()).or_default(),
        };
        s.stretches += 1;
        s.ticks += ticks;
        s.longest = s.longest.max(ticks);
    }
}

/// Where a stretch of a frame's work goes: the host queue, the title's
/// phase (its name's address, 0 for none) and the work's name (its hash).
type Work = (usize, usize, u64);

/// The card's time of one frame of the title's, by [`Work`]: ticks and
/// stretches.
type OfFrame = std::collections::HashMap<Work, (u64, u32)>;

/// The frames landed since the last report, and the names behind the
/// numbers of [`Work`].
#[derive(Default)]
struct ByFrame {
    frames: std::collections::BTreeMap<u64, OfFrame>,
    phases: std::collections::HashMap<usize, &'static str>,
    names: std::collections::HashMap<u64, String>,
}

static BY_FRAME: Mutex<Option<ByFrame>> = Mutex::new(None);

/// Adds a landed list's stretches to the frame it was sent in.
fn sum_frame(queue: usize, frame: u64, marks: &[Mark], t: &[u64]) {
    use std::hash::BuildHasher;
    static HASHER: OnceLock<std::hash::RandomState> = OnceLock::new();
    if frame == 0 {
        return;
    }
    let hasher = HASHER.get_or_init(Default::default);
    let mut by = BY_FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let ByFrame { frames, phases, names } = by.get_or_insert_with(Default::default);
    let of = frames.entry(frame).or_default();
    for (k, mark) in marks.iter().enumerate() {
        let name = hasher.hash_one(mark.name.as_ref());
        names.entry(name).or_insert_with(|| mark.name.as_ref().to_owned());
        let phase = mark.scope.map_or(0, |s| {
            phases.insert(s.as_ptr() as usize, s);
            s.as_ptr() as usize
        });
        let s = of.entry((queue, phase, name)).or_default();
        s.0 += t[k + 1].saturating_sub(t[k]);
        s.1 += 1;
    }
}

/// Frames not read yet at a report: their last lists may still land.
const FRAMES_OPEN: usize = 8;

/// A frame this much over the median of the card's time is a long one.
const LONG_MS: f64 = 8.0;

/// The frames of `totals` (ms on the graphics queue) that are long, and
/// those up to the median: what [`long_frames`] compares.
fn long_and_short(totals: &[f64]) -> (f64, Vec<usize>, Vec<usize>) {
    let mut sorted = totals.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
    let of = |f: &dyn Fn(f64) -> bool| totals.iter().enumerate().filter(|(_, t)| f(**t)).map(|(i, _)| i).collect();
    (median, of(&|t| t >= median + LONG_MS), of(&|t| t <= median))
}

/// The families [`every_phase`] splits a phase's work into.
fn family(name: &str) -> &'static str {
    if name.starts_with("draws") {
        "draws"
    } else if name.starts_with("compute ") || name == DISPATCHES || name.contains(" [compute ") {
        "compute"
    } else if name.starts_with("layer:") {
        "layer"
    } else {
        "list starts"
    }
}

/// The lines of [`all_programs`] by the title's phase: per phase the card's
/// time of its draws, compute, layer's work and list starts, all of it; then
/// every kind of work of [`PHASE_LEAST_MS`] or more, with its phase.
fn every_phase(
    frames: &[OfFrame],
    phases: &std::collections::HashMap<usize, &'static str>,
    names: &std::collections::HashMap<u64, String>,
    ms: impl Fn(usize, u64) -> f64,
) {
    if frames.is_empty() {
        return;
    }
    let mut by_family: std::collections::HashMap<(usize, &'static str), (f64, f64)> = Default::default();
    let mut by_work: std::collections::HashMap<Work, (f64, f64)> = Default::default();
    let count = frames.len() as f64;
    for (&work, &(ticks, n)) in frames.iter().flatten() {
        let add = (ms(work.0, ticks) / count, f64::from(n) / count);
        let name = names.get(&work.2).map_or("?", String::as_str);
        for into in [by_family.entry((work.1, family(name))).or_default(), by_work.entry(work).or_default()] {
            into.0 += add.0;
            into.1 += add.1;
        }
    }
    let phase = |p: usize| phases.get(&p).copied().unwrap_or("no phase named");
    let line = |mut all: Vec<(String, (f64, f64))>| {
        all.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
        all.iter().map(|(name, (ms, n))| format!("{name} {ms:.4} ({n:.1})")).collect::<Vec<_>>().join("; ")
    };
    tracing::info!(
        target: "larp_gpu::host",
        "every phase's time on the card (LARP_CARD_TIMES_ALL), per frame over {count:.0} frames, as ms a frame (stretches a frame): {}",
        line(by_family.into_iter().map(|((p, f), v)| (format!("[{}] {f}", phase(p)), v)).collect())
    );
    tracing::info!(
        target: "larp_gpu::host",
        "every kind of work from {PHASE_LEAST_MS} ms a frame with its phase (LARP_CARD_TIMES_ALL), the same way: {}",
        line(
            by_work
                .into_iter()
                .filter(|(_, v)| v.0 >= PHASE_LEAST_MS)
                .map(|((_, p, n), v)| (format!("[{}] {}", phase(p), names.get(&n).map_or("?", String::as_str)), v))
                .collect()
        )
    );
}

/// The least a kind of work takes a frame to be said by [`every_phase`].
const PHASE_LEAST_MS: f64 = 0.01;

/// What the title's long frames have more of than its short ones, by its
/// phases and by phase and program: the sums of [`report`] mix the frames,
/// and one in seven to ten takes half as long again (07/12). With
/// `LARP_CARD_TIMES`; `hz`: the queues' clocks.
fn long_frames(hz: [f64; 2]) {
    let (frames, phases, names) = {
        let mut by = BY_FRAME.lock().unwrap_or_else(|e| e.into_inner());
        let Some(by) = by.as_mut() else { return };
        let Some(&open) = by.frames.keys().rev().nth(FRAMES_OPEN - 1) else { return };
        let later = by.frames.split_off(&open);
        (std::mem::replace(&mut by.frames, later), by.phases.clone(), by.names.clone())
    };
    let ms = |queue: usize, ticks: u64| if hz[queue] > 0.0 { ticks as f64 * 1e3 / hz[queue] } else { 0.0 };
    let frames: Vec<OfFrame> = frames.into_values().collect();
    let totals: Vec<f64> = frames
        .iter()
        .map(|f| f.iter().filter(|(w, _)| w.0 == crate::queues::GRAPHICS).map(|(w, s)| ms(w.0, s.0)).sum())
        .collect();
    if all_programs() {
        every_phase(&frames, &phases, &names, ms);
    }
    let (median, long, short) = long_and_short(&totals);
    if long.is_empty() || short.is_empty() {
        tracing::info!("long frames (LARP_CARD_TIMES): none of {} over the median of {median:.1} ms by {LONG_MS} ms", frames.len());
        return;
    }
    // Per kind of work: ms and stretches a frame in the long ones and in
    // the short ones.
    let mut by_phase: std::collections::HashMap<(usize, usize), [f64; 4]> = Default::default();
    let mut by_work: std::collections::HashMap<Work, [f64; 4]> = Default::default();
    for (at, which) in [&long, &short].into_iter().enumerate() {
        for &i in which {
            for (&work, &(ticks, n)) in &frames[i] {
                let add = [ms(work.0, ticks) / which.len() as f64, f64::from(n) / which.len() as f64];
                for into in [by_phase.entry((work.0, work.1)).or_default(), by_work.entry(work).or_default()] {
                    into[at * 2] += add[0];
                    into[at * 2 + 1] += add[1];
                }
            }
        }
    }
    let queue = |q: usize| ["", " (compute queue)"][q];
    let phase = |p: usize| phases.get(&p).copied().unwrap_or("no phase named");
    let line = |mut all: Vec<(String, [f64; 4])>, most: usize| {
        all.sort_by(|a, b| (b.1[0] - b.1[2]).abs().total_cmp(&(a.1[0] - a.1[2]).abs()));
        all.iter()
            .take(most)
            .map(|(name, v)| format!("{name} {:+.2} ({:.2} against {:.2}; {:.0} stretches against {:.0})", v[0] - v[2], v[0], v[2], v[1], v[3]))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let apart: Vec<String> = long.windows(2).map(|w| (w[1] - w[0]).to_string()).collect();
    tracing::info!(
        "long frames (LARP_CARD_TIMES): {} of {} take the card {LONG_MS} ms or more over the median of {median:.1} ms, {:.1} on \
         average; frames from one to the next: {}; ms a frame more than in the {} up to the median, by the title's phase: {}",
        long.len(),
        frames.len(),
        long.iter().map(|&i| totals[i]).sum::<f64>() / long.len() as f64,
        apart.join(" "),
        short.len(),
        line(by_phase.into_iter().map(|((q, p), v)| (format!("{}{}", phase(p), queue(q)), v)).collect(), 16),
    );
    tracing::info!(
        "long frames (LARP_CARD_TIMES): the same by phase and program: {}",
        line(
            by_work
                .into_iter()
                .map(|((q, p, n), v)| (format!("[{}] {}{}", phase(p), names.get(&n).map_or("?", |n| n), queue(q)), v))
                .collect(),
            30
        ),
    );
}

/// The name of the time on a queue between its lists ([`between`]).
const BETWEEN: &str = "between lists";

/// The zone of the copies back behind a submission's lists
/// (`crate::host`'s `record_behind`), for [`own_times`]'s line.
const COPIES_BACK: &str = "layer: copies back behind the lists";

/// A list landed on a host queue: its first and last timestamp, how it was
/// sent, and the name of its last mark.
struct Span {
    start: u64,
    end: u64,
    sent: Sending,
    last: Cow<'static, str>,
}

/// A host queue's lists landed since the last report, and of those before
/// the one that reached furthest: its last timestamp, its last mark and
/// its submission.
struct Spans {
    spans: Vec<Span>,
    reach: u64,
    last: Cow<'static, str>,
    submission: u64,
}

/// [`Spans`] per host queue.
static SPANS: [Mutex<Spans>; 2] =
    [const { Mutex::new(Spans { spans: Vec::new(), reach: 0, last: Cow::Borrowed(""), submission: 0 }) }; 2];

/// The time on a host queue that no landed list's timestamps cover
/// ([`between`]).
struct Gaps {
    all: Sum,
    /// Between two lists of one submission.
    inside: Sum,
    /// Before a submission's first list, until the submission was sent:
    /// the queue had nothing to run.
    unsent: Sum,
    /// Before a submission's first list, from when it was sent; and by the
    /// waits put on the queue ahead of the submission (`WAIT_` bits).
    sent: Sum,
    sent_behind: [Sum; 32],
    /// Of `sent_behind`, the stretches before a submission sent less than
    /// [`SENT_LATE_MS`] before the list ahead of it ended, or after: what
    /// the queue was told to wait for may still have been running.
    sent_late: [Sum; 32],
    /// By the same waits: how long a submission had been sent when the
    /// list ahead of it ended, of those sent before that.
    sent_lead: [Sum; 32],
    /// Of `sent_behind` with a wait for the copy queue among the waits:
    /// by what the copies the queue waited for and the copy queue had not
    /// run yet carried, and of them the stretches as in `sent_late`
    /// (larpcity/larp #6532).
    copy_by: [Sum; COPY_WAIT_SETS],
    copy_late: [Sum; COPY_WAIT_SETS],
    /// Before a submission's first list, when it was sent not read.
    unknown: Sum,
    /// `inside` and `sent`, by the last kind of work before the stretch.
    after: std::collections::HashMap<String, Sum>,
}

impl Default for Gaps {
    fn default() -> Self {
        Self {
            all: Sum::default(),
            inside: Sum::default(),
            unsent: Sum::default(),
            sent: Sum::default(),
            sent_behind: [Sum::default(); 32],
            sent_late: [Sum::default(); 32],
            sent_lead: [Sum::default(); 32],
            copy_by: [Sum::default(); COPY_WAIT_SETS],
            copy_late: [Sum::default(); COPY_WAIT_SETS],
            unknown: Sum::default(),
            after: std::collections::HashMap::new(),
        }
    }
}

fn copy_wait_set_index(classes: u8) -> usize {
    usize::from(classes) % COPY_WAIT_SETS
}

impl Sum {
    fn add(&mut self, ticks: u64) {
        if ticks > 0 {
            self.stretches += 1;
            self.ticks += ticks;
            self.longest = self.longest.max(ticks);
        }
    }
}

/// A submission sent less than this before the list ahead of it ended is
/// counted apart ([`Gaps`]): the copies and the other queue's work it was
/// put behind are sent just ahead of it, and take about this long or less.
const SENT_LATE_MS: u64 = 1;

/// The time on host queue `queue` since the last report that no landed
/// list's timestamps cover: each stretch from the end of one list to the
/// start of the next, in the order of their timestamps, by how the next
/// came to the queue ([`Gaps`]). The clock at a send is read on the
/// sending thread before the call that sends, so what the host's own
/// queueing of the call takes counts as time the queue had the list.
/// `late`: [`SENT_LATE_MS`] in the queue's ticks.
fn between(queue: usize, late: u64) -> Gaps {
    let mut spans = SPANS[queue].lock().unwrap_or_else(|e| e.into_inner());
    between_of(&mut spans, late)
}

/// [`between`] over `spans`, a host queue's.
fn between_of(spans: &mut Spans, late: u64) -> Gaps {
    let mut landed = std::mem::take(&mut spans.spans);
    landed.sort_unstable_by_key(|s| s.start);
    let mut gaps = Gaps::default();
    for s in landed {
        if spans.reach != 0 && s.start > spans.reach {
            let gap = s.start - spans.reach;
            gaps.all.add(gap);
            let had = if s.sent.submission != 0 && s.sent.submission == spans.submission {
                gaps.inside.add(gap);
                gap
            } else if s.sent.clock == 0 {
                gaps.unknown.add(gap);
                0
            } else {
                let cut = s.sent.clock.clamp(spans.reach, s.start);
                gaps.unsent.add(cut - spans.reach);
                gaps.sent.add(s.start - cut);
                let behind = usize::from(s.sent.behind & 31);
                gaps.sent_behind[behind].add(s.start - cut);
                let lead = spans.reach.saturating_sub(s.sent.clock);
                gaps.sent_lead[behind].add(lead);
                if lead < late {
                    gaps.sent_late[behind].add(s.start - cut);
                }
                if s.sent.behind & WAIT_COPY != 0 {
                    let set = copy_wait_set_index(s.sent.copies);
                    gaps.copy_by[set].add(s.start - cut);
                    if lead < late {
                        gaps.copy_late[set].add(s.start - cut);
                    }
                }
                s.start - cut
            };
            if had > 0 {
                match gaps.after.get_mut(spans.last.as_ref()) {
                    Some(sum) => sum.add(had),
                    None => gaps.after.entry(spans.last.as_ref().to_owned()).or_default().add(had),
                }
            }
        }
        if s.end >= spans.reach {
            (spans.reach, spans.last, spans.submission) = (s.end, s.last, s.sent.submission);
        }
    }
    gaps
}

/// With `LARP_CARD_TIMES`, behind the frame line: the card's time since
/// the last report by what ran, over the frames presented since. Per queue the sum of all
/// stretches a frame and the marks full lists did not take; then the
/// heaviest forty kinds of both queues with their milliseconds a frame,
/// stretches a frame and longest stretch, the time between lists
/// ([`between`]) among them but not in the queue's sum (all of it, its
/// parts, what the lists' read-backs took by those measured, and on the
/// graphics queue the three heaviest kinds of work that the time a list
/// was the queue's and not begun followed); then the draws
/// summed over all pipelines by the program of their last stage, the
/// heaviest thirty.
pub(crate) fn report() {
    if !times() {
        return;
    }
    let frames = FRAMES.swap(0, Ordering::Relaxed).max(1) as f64;
    // (A queue with nothing landed since the last report: none of it ran.)
    FG_COMPUTE_MS[1].store(0f64.to_bits(), Ordering::Relaxed);
    if own_times() {
        FG_COMPUTE_MS[0].store(0f64.to_bits(), Ordering::Relaxed);
    }
    let mut all: Vec<(f64, f64, f64, String)> = Vec::new();
    let mut queues = [(0.0, 0); 2];
    // The draws again by the program of their last stage: one pixel
    // program is in many pipelines, each too light for the forty.
    let mut last_stage: std::collections::HashMap<String, f64> = Default::default();
    // Per queue, by the waits put on it: how its submissions stood.
    let mut stood: Vec<String> = Vec::new();
    // With `LARP_CARD_TIMES_OWN`, its line ([`own_times`]).
    let mut own_line: Option<String> = None;
    for queue in 0..2 {
        let hz = crate::host::host().and_then(|h| h.queue_clock(queue)).map(|(_, hz)| hz).filter(|&hz| hz != 0);
        let gaps = between(queue, hz.map_or(0, |hz| hz * SENT_LATE_MS / 1000));
        let Some(sums) = SUMS[queue].lock().unwrap_or_else(|e| e.into_inner()).take() else {
            continue;
        };
        let Some(hz) = hz else {
            continue;
        };
        let ms = |ticks: u64| ticks as f64 * 1e3 / hz as f64;
        queues[queue] = (sums.values().map(|s| ms(s.ticks)).sum::<f64>() / frames, sums.len());
        let tag = ["", " (compute queue)"][queue];
        // A disjoint breakdown of the full queue, before adding gaps and
        // alternative views of the same spans to the top 40 display.
        let mut classes = [0u64; 7];
        for (name, s) in &sums {
            // (With `LARP_CARD_TIMES_LITE` draws are named by their
            // targets, "draws 3840x2160, 1 target"; `DRAWS` covers both.)
            let category = if name.starts_with("draws") {
                0
            } else if name.starts_with("compute ") || name == "dispatches" || name.contains(" [compute ") {
                1
            } else if name == OWN_GENERATION || name == OWN_SHOWS {
                2
            } else if name.starts_with("layer: upscaler") {
                3
            } else if name.starts_with("layer:") {
                4
            } else if name == START {
                5
            } else {
                6
            };
            classes[category] += s.ticks;
            if let Some(programs) = name.strip_prefix(DRAWS) {
                let last = programs.rsplit(" + ").next().unwrap_or(programs);
                *last_stage.entry(last.to_owned()).or_default() += ms(s.ticks) / frames;
            }
        }
        let [draw, dispatch, fg, upscale, layer, start, other] = classes.map(|t| ms(t) / frames);
        tracing::info!(
            "full GPU breakdown, queue {queue}, {frames:.0} frames, ms/frame: draw {draw:.3}, dispatch {dispatch:.3}, FG {fg:.3}, upscale {upscale:.3}, other layer {layer:.3}, start {start:.3}, other {other:.3}"
        );
        // FAVELA (`LARP_FG_COMPUTE`): frame generation's evaluations on its
        // own compute queue (timed with `LARP_CARD_TIMES_OWN`), and the time
        // the graphics queue stood at its wait for them, for its line.
        if queue == crate::queues::COMPUTE && own_times() {
            let made = sums.get(OWN_GENERATION).copied().unwrap_or_default();
            FG_COMPUTE_MS[0].store((ms(made.ticks) / frames).to_bits(), Ordering::Relaxed);
        }
        if queue == crate::queues::GRAPHICS {
            let stood: u64 = gaps
                .sent_behind
                .iter()
                .enumerate()
                .filter(|(b, _)| *b as u8 & WAIT_FG != 0)
                .map(|(_, s)| s.ticks)
                .sum();
            FG_COMPUTE_MS[1].store((ms(stood) / frames).to_bits(), Ordering::Relaxed);
        }
        if queue == crate::queues::GRAPHICS && own_times() {
            let of = |name: &str| sums.get(name).copied().unwrap_or_default();
            let (made, shows) = (of(OWN_GENERATION), of(OWN_SHOWS));
            let mut untimed = Sum::default();
            for s in gaps.sent_behind.iter().enumerate().filter(|(b, _)| *b as u8 & UNTIMED != 0).map(|(_, s)| s) {
                (untimed.stretches, untimed.ticks, untimed.longest) =
                    (untimed.stretches + s.stretches, untimed.ticks + s.ticks, untimed.longest.max(s.longest));
            }
            let back = gaps.after.get(COPIES_BACK).copied().unwrap_or_default();
            own_line = Some(format!(
                "lists of ours without timestamps on the graphics queue (LARP_CARD_TIMES_OWN), per frame over {frames:.0} \
                 frames: frame generation's evaluations {:.3} ms in {:.1} lists (longest {:.3}), its shows {:.3} ms in {:.1}; \
                 between lists behind lists of ours or a present {:.3} ms in {:.1} stretches; left after \"{COPIES_BACK}\" \
                 {:.3} ms in {:.1} stretches",
                ms(made.ticks) / frames,
                made.stretches as f64 / frames,
                ms(made.longest),
                ms(shows.ticks) / frames,
                shows.stretches as f64 / frames,
                ms(untimed.ticks) / frames,
                untimed.stretches as f64 / frames,
                ms(back.ticks) / frames,
                back.stretches as f64 / frames,
            ));
        }
        all.extend(
            sums.into_iter()
                .map(|(name, s)| (ms(s.ticks) / frames, s.stretches as f64 / frames, ms(s.longest), format!("{name}{tag}"))),
        );
        let mut gap = |s: Sum, name: String| {
            if s.stretches > 0 {
                all.push((ms(s.ticks) / frames, s.stretches as f64 / frames, ms(s.longest), name));
            }
        };
        gap(gaps.all, format!("{BETWEEN}{tag}"));
        gap(gaps.inside, format!("{BETWEEN}: lists of one submission{tag}"));
        gap(gaps.unsent, format!("{BETWEEN}: a submission not yet sent{tag}"));
        gap(gaps.sent, format!("{BETWEEN}: a submission sent and not begun{tag}"));
        for (behind, s) in gaps.sent_behind.into_iter().enumerate() {
            if s.stretches > 0 {
                let (late, lead) = (gaps.sent_late[behind], gaps.sent_lead[behind]);
                stood.push(format!(
                    "{}{tag} {:.3} ms in {:.1} stretches, of them {:.3} ms in {:.1} before a submission sent under \
                     {SENT_LATE_MS} ms before the list ahead of it ended or after; {:.1} were sent before that, by {:.2} \
                     ms on average and {:.2} at most",
                    behind_name(behind as u8),
                    ms(s.ticks) / frames,
                    s.stretches as f64 / frames,
                    ms(late.ticks) / frames,
                    late.stretches as f64 / frames,
                    lead.stretches as f64 / frames,
                    ms(lead.ticks) / lead.stretches.max(1) as f64,
                    ms(lead.longest),
                ));
            }
            gap(s, format!("{BETWEEN}: a submission sent and not begun, {}{tag}", behind_name(behind as u8)));
        }
        for (set, s) in gaps.copy_by.into_iter().enumerate() {
            if s.stretches > 0 {
                let late = gaps.copy_late[set];
                let what = crate::host::copy_wait_classes_name(set as u8);
                stood.push(format!(
                    "of the waits for the copy queue, for copies {what}{tag} {:.3} ms in {:.1} stretches, of them \
                     {:.3} ms in {:.1} before a submission sent under {SENT_LATE_MS} ms before the list ahead of it \
                     ended or after",
                    ms(s.ticks) / frames,
                    s.stretches as f64 / frames,
                    ms(late.ticks) / frames,
                    late.stretches as f64 / frames,
                ));
                gap(
                    s,
                    format!(
                        "{BETWEEN}: a submission sent and not begun, behind a wait for the copy queue, for copies \
                         {what}{tag}"
                    ),
                );
            }
        }
        gap(gaps.unknown, format!("{BETWEEN}: when a submission was sent not read{tag}"));
        // What the read-backs of all the lists took, by those measured.
        let mut read = std::mem::take(&mut *READ_BACKS[queue].lock().unwrap_or_else(|e| e.into_inner()));
        (read.ticks, read.stretches) = (read.ticks * PROBE_EVERY, read.stretches * PROBE_EVERY);
        gap(read, format!("{BETWEEN}: the lists' read-backs of their timestamps, by one in {PROBE_EVERY} measured{tag}"));
        if queue == crate::queues::GRAPHICS {
            let mut after: Vec<(String, Sum)> = gaps.after.into_iter().collect();
            after.sort_by_key(|(_, s)| std::cmp::Reverse(s.ticks));
            for (name, s) in after.into_iter().take(3) {
                gap(s, format!("{BETWEEN}: a list the queue had and not begun, after {name}"));
            }
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    if all_programs() {
        tracing::info!(target: "larp_gpu::host", "{}", every_compute(&all, frames));
    }
    let heaviest: Vec<String> =
        all.iter().take(40).map(|(ms, n, longest, name)| format!("{name} {ms:.3} ({n:.1}, {longest:.3})")).collect();
    let mut last_stage: Vec<(String, f64)> = last_stage.into_iter().collect();
    last_stage.sort_by(|a, b| b.1.total_cmp(&a.1));
    let draws: Vec<String> = last_stage.iter().take(30).map(|(name, ms)| format!("{name} {ms:.3}")).collect();
    tracing::info!(
        "the card's time by what ran (LARP_CARD_TIMES), per frame over {frames:.0} frames: graphics queue {:.2} ms in {} kinds, compute \
         queue {:.2} ms in {} kinds, {:.1} marks not taken (list full); the heaviest as ms a frame (stretches a \
         frame, the longest stretch in ms): {}; the draws of all pipelines by their last stage's program (the pixel \
         program where there is one), the heaviest thirty of {} as ms a frame: {}",
        queues[0].0,
        queues[0].1,
        queues[1].0,
        queues[1].1,
        FULL.swap(0, Ordering::Relaxed) as f64 / frames,
        heaviest.join("; "),
        last_stage.len(),
        draws.join("; ")
    );
    long_frames([0, 1].map(|queue| crate::host::host().and_then(|h| h.queue_clock(queue)).map_or(0.0, |(_, hz)| hz as f64)));
    crate::framewaits::report(frames);
    crate::tablefill::report(frames);
    crate::descriptor::stage::ways::report(frames);
    crate::barriers::merge::report(frames);
    crate::rt::hold::report(frames);
    crate::rt::census::report(frames);
    shader_passes();
    census_line(frames);
    if let Some(line) = own_line {
        tracing::info!(target: "larp_gpu::host", "{line}");
    }
    if !stood.is_empty() {
        tracing::info!(
            "the time submissions stood sent and not begun (LARP_CARD_TIMES), per frame over {frames:.0} frames, by the \
             waits put on their queue ahead of them: {}",
            stood.join("; ")
        );
    }
}

/// FAVELA (`LARP_FG_COMPUTE`): at the last [`report`], ms a frame of frame
/// generation's evaluations on its own compute queue (with
/// `LARP_CARD_TIMES_OWN`) and of the graphics queue standing at its wait
/// for them ([`WAIT_FG`]); NaN until measured.
static FG_COMPUTE_MS: [AtomicU64; 2] = [const { AtomicU64::new(0x7FF8_0000_0000_0000) }; 2];

/// [`FG_COMPUTE_MS`]: none of either not measured (no `LARP_CARD_TIMES`, or
/// for the evaluations no `LARP_CARD_TIMES_OWN`).
pub(crate) fn fg_compute_ms() -> [Option<f64>; 2] {
    FG_COMPUTE_MS.each_ref().map(|v| Some(f64::from_bits(v.load(Ordering::Relaxed))).filter(|v| v.is_finite()))
}

/// The opt-in passes of the shader translator (`LARP_SHADER_OPT` 128 LICM,
/// 256 BARRIERS; `LARP_MOVREL_WATERFALL=1`): what they did since the start,
/// in the translations made in this run (those read from the disk cache
/// run no pass). Said only when one of them is asked for. FAVELA: `LARP_EARLY_READS`' in a line
/// of its own, when it names a program, or `LARP_EARLY_READS_MESH` does (of both together).
fn shader_passes() {
    // FAVELA s28-pixel: `LARP_MASK_BY_PATH`, `LARP_PS_KILL` and `LARP_PS_HALVES`, in a line of their own
    let done = larp_shader::emit::pixel_masks_done();
    if done != [0; 8] {
        let [programs, whole, left, at_once, last, together, inputs, nans] = done;
        tracing::info!(
            target: "larp_gpu::host",
            "LARP_MASK_BY_PATH, LARP_PS_KILL and LARP_PS_HALVES, since the start, in the translations made in this run: \
             {programs} programs, {whole} steps of lane masks made as {left}; {at_once} kills discarded at once, {last} whose \
             quad was not asked, {together} places where dead quads leave; {inputs} interpolated halves without the bit path, \
             {nans} halves with the host's NaN"
        );
    }
    let named = [
        ("LARP_EARLY_READS", larp_shader::emit::early_reads()),
        ("LARP_EARLY_READS_MESH", larp_shader::emit::early_reads_mesh()),
    ];
    let named: Vec<&str> = named.iter().filter(|x| *x.1 != larp_shader::emit::Programs::None).map(|x| x.0).collect();
    if !named.is_empty() {
        let [programs, anyway, guessed, with] = larp_shader::emit::early_reads_done();
        tracing::info!(
            target: "larp_gpu::host",
            "{}, since the start, in the translations made in this run: {programs} programs changed, {anyway} \
             reads that were made anyway and {guessed} of branches that may not be taken went up, {with} instructions of \
             their places with them",
            named.join(" and ")
        );
    }
    if crate::meshcuts::on() {
        crate::meshcuts::say();
    }
    const LICM_OR_BARRIERS: u32 = 128 | 256;
    let (all, list) = larp_shader::emit::mesh_fold_jam();
    if *all || !list.is_empty() {
        let j = larp_shader::emit::mesh_fold_jams();
        tracing::info!(
            "the meshes whose passes run in pairs (LARP_MESH_FOLD_JAM; LARP_CARD_TIMES), in the translations made in this run: \
             {} programs ({} of them four at a time), {} reads made once for both lanes and {} once for each, {} first-lane loops \
             run once; left as they were: {:?}",
            j.programs, j.four, j.once, j.each, j.loops_once, j.refused
        );
    }
    let asked = larp_shader::emit::mesh_fold_once();
    if asked.all || !asked.programs.is_empty() {
        let o = larp_shader::emit::mesh_fold_onces();
        tracing::info!(
            "the meshes whose passes share what they compute alike (LARP_MESH_FOLD_ONCE; LARP_CARD_TIMES), in the translations made \
             in this run: {} programs; {} memory reads in the text of their passes before, {} now, {} ahead of the passes; {} registers \
             kept through them; left as they were: {:?}",
            o.programs, o.reads, o.left, o.ahead, o.kept, o.refused
        );
    }
    if larp_shader::emit::finite_sources().asked() {
        let f = larp_shader::emit::finite_done();
        tracing::info!(
            "infinities stopped where they are made (LARP_FINITE_SOURCES; LARP_CARD_TIMES), in the translations made in this run: \
             {} programs; {} sources stopped by {} instructions, {} left because something asks for the infinity and {} because \
             the program makes a NaN of it; of {} products \
             under the zero rule {} plain ({} with + 0), {} with one factor asked, {} asked of the product, {} as they were; {} \
             values written may be an infinity still; left as they were: the programs {:?}",
            f.programs, f.sources, f.clamps, f.asked, f.nans, f.ruled, f.plain, f.signed, f.one, f.after, f.left, f.leaks, f.refused
        );
    }
    let asked = larp_shader::emit::raw_align();
    if asked.all || !asked.programs.is_empty() {
        let [programs, always, guarded, tests] = larp_shader::emit::raw_align_done();
        tracing::info!(
            "the raw reads that say what they begin on (LARP_RAW_ALIGN; LARP_CARD_TIMES), in the translations made in this run: \
             {programs} programs; {always} reads always say it, {guarded} on one side of {tests} tests of a view's shift"
        );
    }
    if larp_shader::emit::row_views_wanted() {
        let [programs, reads, dwords, rows, tests] = larp_shader::emit::row_views_done();
        tracing::info!(
            "the title's heap read by whole rows (LARP_ROW_VIEWS; LARP_CARD_TIMES), in the translations made in this run: {programs} \
             programs; {reads} reads behind {tests} tests of a list's word, {dwords} dwords fetched as {rows} rows where it names a \
             place in the heap"
        );
    }
    if larp_shader::emit::zero_rule_once().asked() {
        let z = larp_shader::emit::zero_rules();
        tracing::info!(
            "the zero rule asked once (LARP_ZERO_RULE_ONCE; LARP_CARD_TIMES), in the translations made in this run: {} programs, \
             {} products with nothing to ask, {} asked about by {} questions of {} values ({} of both with a zero made + 0), \
             {} instructions in the copies, {} memory reads brought ahead; with a rule of their own: {} products ({} with the \
             zero asked of the product); left as they were: the programs {:?}",
            z.programs, z.plain, z.asked, z.questions, z.values, z.signed, z.again, z.ahead, z.left, z.after, z.refused
        );
    }
    if larp_shader::emit::first_lane_once() {
        let [programs, loops] = larp_shader::emit::first_lanes_once();
        tracing::info!(
            "the loops that serve the lanes by the first one's value (LARP_FIRST_LANE_ONCE; LARP_CARD_TIMES), in the translations \
             made in this run: {loops} of them run once now, in {programs} programs"
        );
    }
    if larp_shader::emit::short_recipes() != 0 {
        let [norm, rcp, rtz, rne] = larp_shader::emit::short_recipes_written();
        tracing::info!(
            "the console's conversions written short (LARP_SHORT_RECIPES; LARP_CARD_TIMES), in the translations made in this run: \
             {norm} normalized codes, {rcp} reciprocals, {rtz} halves toward zero, {rne} halves to nearest"
        );
    }
    let hits = larp_shader::emit::opt_hits();
    let movrel = std::env::var_os("LARP_MOVREL_WATERFALL").is_some_and(|v| v == "1");
    if larp_shader::emit::shader_opt() & LICM_OR_BARRIERS == 0 && !movrel {
        return;
    }
    tracing::info!(
        "the translator's opt-in passes (LARP_SHADER_OPT 128/256, LARP_MOVREL_WATERFALL; LARP_CARD_TIMES), since the start, in the \
         translations made in this run: {} moved out of loops ({} entry edges split, {} divisions by a constant, {} constant \
         buffer rows, {} handles), {} barriers left out, {} M0 waterfall loops run once per lane",
        hits[0], hits[1], hits[2], hits[3], hits[4], hits[5], hits[6]
    );
}

/// What the name of a graphics pipeline's work starts with ([`pipeline`];
/// [`report`] finds the draws by it).
const DRAWS: &str = "draws: ";

/// What a pipeline's work goes under: its programs, each by [`program`]
/// and joined by " + ". Made once per pipeline and kept.
pub(crate) fn pipeline(p: &crate::pipeline::host::HostPipeline) -> Cow<'static, str> {
    Cow::Borrowed(p.card_name.get_or_init(|| {
        let programs: Vec<Cow<'static, str>> = p.stages.iter().map(|s| program(s.shader.stage, &s.shader.hash)).collect();
        let text = match (p.compute, programs.is_empty()) {
            (true, true) => "dispatches".to_owned(),
            (true, false) => programs.join(" + "),
            (false, true) => "draws".to_owned(),
            (false, false) => format!("{DRAWS}{}", programs.join(" + ")),
        };
        Box::leak(text.into_boxed_str())
    }))
}

/// A program's name in a mark: the name the names file gives its hash
/// (`LARP_SHADER_NAMES`: a file of lines `hash<TAB>name`, read once),
/// else its stage and hash. With the sums on, the stage and hash follow a
/// name: the sums are read to find a program by.
pub(crate) fn program(stage: &str, hash: &str) -> Cow<'static, str> {
    static NAMES: OnceLock<std::collections::HashMap<String, String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let text = std::env::var_os("LARP_SHADER_NAMES").and_then(|path| std::fs::read_to_string(path).ok());
        text.iter()
            .flat_map(|t| t.lines())
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let (hash, name) = (columns.next()?, columns.next()?);
                (!name.is_empty()).then(|| (hash.to_owned(), name.to_owned()))
            })
            .collect()
    });
    match names.get(hash) {
        Some(name) if times() => Cow::Owned(format!("{name} [{stage} {hash}]")),
        Some(name) => Cow::Owned(name.clone()),
        None => Cow::Owned(format!("{stage} {hash}")),
    }
}

#[cfg(test)]
mod tests {
    use super::long_and_short;

    #[test]
    fn long_frames_are_those_well_over_the_median() {
        let (median, long, short) = long_and_short(&[30.0, 31.0, 47.0, 29.0, 30.0, 33.0, 45.0]);
        assert_eq!((median, long, short), (31.0, vec![2, 6], vec![0, 1, 3, 4]));
    }

    #[test]
    fn no_frames_have_no_long_ones() {
        assert_eq!(long_and_short(&[]), (0.0, vec![], vec![]));
    }

    use super::{
        ORIGIN_LAYER, ORIGIN_NONE, ORIGIN_OWN, ORIGIN_PRELUDE, ORIGIN_RESET, ORIGIN_WAIT, ORIGINS, START, Sending, Span, Spans,
        UNSENT, UNTIMED, WAIT_COPY, between_of, census_class, layer_origin,
    };
    use std::borrow::Cow;

    /// A list landed from `start` to `end`, of submission `submission` sent
    /// at clock `clock` behind `behind`, its last mark `last`.
    fn span(start: u64, end: u64, submission: u64, clock: u64, behind: u8, last: &'static str) -> Span {
        Span { start, end, sent: Sending { submission, clock, behind, ..UNSENT }, last: Cow::Borrowed(last) }
    }

    fn spans(landed: Vec<Span>) -> Spans {
        Spans { spans: landed, reach: 0, last: Cow::Borrowed(""), submission: 0 }
    }

    /// Two submissions: the second's first list sent at 250 behind
    /// `behind`, 100 ticks after the first's last list ended at 200.
    fn two(behind: u8) -> Spans {
        spans(vec![
            span(100, 200, 1, 50, 0, "layer: copies back behind the lists"),
            span(300, 400, 2, 250, behind, "list start, before a draw or dispatch"),
        ])
    }

    #[test]
    fn without_the_untimed_mark_the_time_between_is_as_before() {
        let gaps = between_of(&mut two(0), 0);
        assert_eq!((gaps.all.ticks, gaps.unsent.ticks, gaps.sent.ticks), (100, 50, 50));
        assert_eq!((gaps.sent_behind[0].ticks, gaps.sent_behind[0].stretches), (50, 1));
        assert!(gaps.sent_behind[1..].iter().all(|s| s.stretches == 0));
        assert_eq!(gaps.after["layer: copies back behind the lists"].ticks, 50);
        let gaps = between_of(&mut two(WAIT_COPY), 0);
        assert_eq!(gaps.sent_behind[usize::from(WAIT_COPY)].ticks, 50);
        assert_eq!(gaps.sent_behind[0].stretches, 0);
    }

    #[test]
    fn the_untimed_mark_goes_to_buckets_of_its_own() {
        let gaps = between_of(&mut two(UNTIMED), 0);
        assert_eq!(gaps.sent.ticks, 50);
        assert_eq!(gaps.sent_behind[0].stretches, 0);
        assert_eq!((gaps.sent_behind[usize::from(UNTIMED)].ticks, gaps.sent_behind[usize::from(UNTIMED)].stretches), (50, 1));
        assert_eq!(gaps.sent_lead[usize::from(UNTIMED)].stretches, 0);
        // With a wait too: neither the wait's bucket nor the mark's alone.
        let gaps = between_of(&mut two(UNTIMED | WAIT_COPY), 0);
        assert_eq!(gaps.sent_behind[usize::from(UNTIMED | WAIT_COPY)].ticks, 50);
        assert_eq!(gaps.sent_behind[usize::from(WAIT_COPY)].stretches, 0);
        assert_eq!(gaps.sent_behind[usize::from(UNTIMED)].stretches, 0);
        // What came before is said as before.
        assert_eq!(gaps.after["layer: copies back behind the lists"].ticks, 50);
    }

    #[test]
    fn a_timed_list_of_ours_takes_its_stretch_out_of_the_time_between() {
        // Frame generation's list (its own submission, timed) between the two.
        let mut with = two(UNTIMED);
        with.spans.push(span(220, 280, 3, 210, 0, super::OWN_GENERATION));
        let gaps = between_of(&mut with, 0);
        assert_eq!(gaps.all.ticks, 20 + 20);
        assert_eq!(gaps.after["layer: copies back behind the lists"].ticks, 10);
        assert_eq!(gaps.after[super::OWN_GENERATION].ticks, 20);
    }

    #[test]
    fn every_compute_program_is_said_and_summed() {
        let of = |ms: f64, name: &str| (ms, 1.0, ms, name.to_owned());
        let all = [
            of(3.0, "draws: mesh 0a + pixel 0b"),
            of(2.0, "compute 0c"),
            of(1.0, "Light [compute 0d]"),
            of(0.5, "layer: upscaler (DLSS RR)"),
            of(0.0001, "compute 0e"),
        ];
        let line = super::every_compute(&all, 10.0);
        assert!(line.contains("3.000 ms in 3 programs"), "{line}");
        assert!(line.ends_with("compute 0c 2.0000 (1.0, 2.000); Light [compute 0d] 1.0000 (1.0, 1.000); compute 0e 0.0001 (1.0, 0.000)"), "{line}");
    }

    #[test]
    fn the_census_classes() {
        let start = [START];
        assert_eq!(census_class(ORIGIN_RESET, start.iter().copied()), (usize::from(ORIGIN_RESET), true));
        assert_eq!(census_class(ORIGIN_RESET, [START, "draws: vs 1 + ps 2"].into_iter()), (usize::from(ORIGIN_RESET), false));
        assert_eq!(census_class(ORIGIN_WAIT, std::iter::empty()), (usize::from(ORIGIN_WAIT), true));
        assert_eq!(census_class(ORIGIN_WAIT, ["cs 3"].into_iter()), (usize::from(ORIGIN_WAIT), false));
        assert_eq!(census_class(ORIGIN_PRELUDE, ["layer: preludes"].into_iter()), (usize::from(ORIGIN_PRELUDE), true));
        assert_eq!(census_class(ORIGINS as u8, start.iter().copied()), (usize::from(ORIGIN_NONE), true));
        assert_eq!(layer_origin("layer: preludes"), ORIGIN_PRELUDE);
        assert_eq!(layer_origin("layer: title's waits for earlier work, recorded again"), super::ORIGIN_SYNC);
        assert_eq!(layer_origin(super::OWN_SHOWS), ORIGIN_OWN);
        assert_eq!(layer_origin("layer: inline buffer copies"), ORIGIN_LAYER);
    }
}

// larpcity/larp #6532 (ExzoTikStyle), without the loom models.
#[cfg(test)]
mod copy_wait_tests {
    use super::{
        COPY_WAIT_SETS, WAIT_COPY, WAIT_OTHER, clear_queue_waits, copy_wait_set_index, record_copy_wait,
        record_queue_wait, take_queue_waits,
    };
    use std::sync::atomic::AtomicU16;

    #[test]
    fn copy_wait_sets_preserve_all_class_and_truncation_bits() {
        for bits in 0..COPY_WAIT_SETS {
            assert_eq!(copy_wait_set_index(bits as u8), bits);
        }
        let flags = crate::host::COPY_BEHIND_TILES | crate::host::COPY_WAIT_TRUNCATED;
        assert!(usize::from(flags) < COPY_WAIT_SETS);
        assert_eq!(copy_wait_set_index(flags), usize::from(flags));
        let max_mask = u8::try_from(COPY_WAIT_SETS - 1).expect("6-bit mask fits in u8");
        let name = crate::host::copy_wait_classes_name(max_mask);
        assert!(name.contains("truncated"), "{name}");
        assert!(name.ends_with("tile mappings on the graphics queue)"), "{name}");
    }

    #[test]
    fn intra_submission_reset_clears_stale_copy_wait_classes() {
        let waits = AtomicU16::new(0);

        record_copy_wait(&waits, 0b0010_0101);
        clear_queue_waits(&waits);
        assert_eq!(take_queue_waits(&waits), (0, 0));

        record_queue_wait(&waits, WAIT_OTHER);
        assert_eq!(take_queue_waits(&waits), (WAIT_OTHER, 0));

        record_copy_wait(&waits, 0b1000);
        assert_eq!(take_queue_waits(&waits), (WAIT_COPY, 0b1000));
        assert_eq!(take_queue_waits(&waits), (0, 0));
    }
}
