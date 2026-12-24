// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente linha do tempo (23/12/2026). Desenho e codigo nossos.
//
//! `LARP_FRAME_TIMELINE=<frames>`: what each thread did in the last frames of a benchmark scene,
//! from when to when, and who woke whom (off unless given; a measurement switch).
//!
//! The layer's other clocks say how much: what the draws, the copies, the calls and the waits of
//! a frame take, added up (`crate::cpustages`, `crate::framewaits`, `crate::framechain`,
//! `crate::cardzones`, and the tasks' clock in `apps/larp`). None says what the frame waited
//! for: a stretch that runs beside a longer one costs nothing. Here the stretches themselves are
//! kept, on one clock ([`now`]), with the wakes between the threads, so that a frame can be
//! followed back from its present to the one before, through whoever was waited for.
//!
//! What is kept is in [`What`], noted where the other clocks already look. The title's waits and
//! wakes are its imports (`larp_hle::modules::waits`), its tasks the calls of its recording
//! threads (`apps/larp`, `subrender/waves.rs`). The title's calls into the layer and what the card
//! ran are there with `LARP_CARD_TIMES_LITE` (or `LARP_CARD_TIMES`), whose clocks those are.
//!
//! **What it costs.** A thread writes into a ring of its own ([`Ring`]), with no lock and nothing
//! shared: two looks at the clock and five stores an event, some 70 ns. The threads a frame waits
//! for have a few hundred of them a frame. Off, and outside a scene, an event is one relaxed load.
//!
//! **What it writes.** As the scene ends, `timeline-<scene>.bin` in `LARP_FRAME_TIMELINE_DIR`, or
//! where the benchmark writes: a line of JSON that names everything, then each thread's events,
//! four words each ([`file`]).

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// What an event is; the numbers are the file's. `a` and `b` are what else is kept with it (`b`
/// has 56 bits). An event with no length of its own begins and ends at one time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum What {
    /// A place in the frame's life (`crate::framechain::At`): the place; the frame's number.
    Place = 1,
    /// The render thread goes through the frame's phases.
    Phases,
    /// A recording thread's task: its phase's number over 32 bits and its function in the title's
    /// image; when the thread took it, before it waited for what the task depends on.
    Task,
    /// A title thread waited for a handle, or for a critical section another was in: the handle, or
    /// the section's address; where in the title's image it did, and [`TIMED_OUT`].
    Wait,
    /// Somebody is woken, or finds the way free: the handle, the critical section, or the address
    /// of a queue of ours; where in the title's image, and [`SEMAPHORE`] with how many over 32 bits,
    /// [`MUTEX`] or [`FENCE`].
    Wake,
    /// The title's `Sleep`: where in its image, and the milliseconds over 32 bits; the calls. The
    /// passes of one polling loop are one event ([`slept`]).
    Sleep,
    /// A call of the title's into the layer (`crate::framewaits::Call`): which.
    Call,
    /// A stage of the sends inside such a call (`crate::cpustages::Stage`): which.
    Stage,
    /// The title reset a list: the list.
    Opened,
    /// The title closed a list: the list; the draws and dispatches its thread made since the last
    /// it closed.
    Closed,
    /// A thread made so many draws and dispatches more: the list of the last one; how many.
    Drew,
    /// The title sent a list to a queue: the list; its place among the call's.
    Sent,
    /// The title signalled a fence: where its value lies; the value.
    Signalled,
    /// A fence has its value: where that lies; the value.
    Reached,
    /// A long range of the graphics heap was taken in (`crate::heapfeed::Event`): which; its
    /// bytes.
    Announced,
    /// A thread waited for the feed's lock.
    Locked,
    /// The title's call that builds ray tracing structures: how many.
    Build,
    /// A thread of ours did work it was given: the address of the queue it came from; how much.
    Worker,
    /// A thread waited for such work: the address of the queue.
    WorkerWait,
    /// The layer sends a submission to the card: its number; its queue, and the waits put before
    /// it over 8 bits (`crate::cardzones`, `WAIT_`).
    Send,
    /// The card ran a list: its submission's number; its queue, and what it did longest over 8
    /// bits, by its place among the names.
    Card,
    /// The title waited for a fence (its own function for it, `apps/larp`, `hooks.rs`): where the
    /// fence's value lies; the value. Next to no time where it was there already.
    Fence,
}

/// The kinds with their names, in the order of their numbers.
const KINDS: [(What, &str); 22] = [
    (What::Place, "place"),
    (What::Phases, "phases"),
    (What::Task, "task"),
    (What::Wait, "wait"),
    (What::Wake, "wake"),
    (What::Sleep, "sleep"),
    (What::Call, "call"),
    (What::Stage, "stage"),
    (What::Opened, "opened"),
    (What::Closed, "closed"),
    (What::Drew, "drew"),
    (What::Sent, "sent"),
    (What::Signalled, "signalled"),
    (What::Reached, "reached"),
    (What::Announced, "announced"),
    (What::Locked, "locked"),
    (What::Build, "build"),
    (What::Worker, "worker"),
    (What::WorkerWait, "workerwait"),
    (What::Send, "send"),
    (What::Card, "card"),
    (What::Fence, "fence"),
];

/// Of [`What::Wait`]'s `b`: the time asked for ran out, and nobody woke the thread.
pub const TIMED_OUT: u64 = 1 << 40;
/// Of [`What::Wake`]'s `b`: each wake lets one thread through, and they add up (an event is on or
/// off).
pub const SEMAPHORE: u64 = 1 << 48;
/// Of [`What::Wake`]'s `b`: what was held is let go of.
pub const MUTEX: u64 = 2 << 48;
/// Of [`What::Wake`]'s `b`: a fence has the value the title asked an event for.
pub(crate) const FENCE: u64 = 3 << 48;

/// An event as it is kept: when it began and ended, `a`, and the kind over `b`.
type Event = [u64; 4];

const B_BITS: u32 = 56;

fn packed(what: What, b: u64) -> u64 {
    (what as u64) << B_BITS | b & ((1 << B_BITS) - 1)
}

/// The kind's number and `b` ([`packed`]).
fn unpacked(word: u64) -> (u64, u64) {
    (word >> B_BITS, word & ((1 << B_BITS) - 1))
}

// ---- what is asked for ----

/// The most frames kept, and what a bare "on" asks for.
const FRAMES_MOST: u32 = 1000;
const FRAMES_ON: u32 = 200;

/// `LARP_FRAME_TIMELINE`: the frames to keep of each scene; 0 is off.
pub fn frames() -> u32 {
    static ASKED: OnceLock<u32> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let frames = frames_of(std::env::var("LARP_FRAME_TIMELINE").ok().as_deref());
        if frames != 0 {
            tracing::info!(
                target: "larp_gpu::host",
                frames,
                card = crate::cardzones::times(),
                "LARP_FRAME_TIMELINE: what each thread does in the last frames of a benchmark scene is kept, and written as \
                 the scene ends (a measurement switch; the title's calls and the card's lists only with LARP_CARD_TIMES_LITE)"
            );
        }
        frames
    })
}

fn frames_of(said: Option<&str>) -> u32 {
    let said = said.map(str::trim).unwrap_or_default().to_ascii_lowercase();
    match said.as_str() {
        "1" | "on" | "true" | "yes" => FRAMES_ON,
        said => said.parse::<u32>().unwrap_or(0).min(FRAMES_MOST),
    }
}

/// A scene is being kept.
static KEEPS: AtomicBool = AtomicBool::new(false);
/// The frames kept of the last scene that began ([`begins_with`]).
static OF_SCENE: AtomicU32 = AtomicU32::new(0);

/// Whether events are kept now.
#[inline(always)]
pub fn keeps() -> bool {
    KEEPS.load(Relaxed)
}

/// The timeline's clock: nanoseconds, never 0.
pub fn now() -> u64 {
    crate::framechain::now()
}

// ---- the rings ----

/// The events a thread is expected to have in a frame, at most; with more, its oldest frames go.
const EVENTS_A_FRAME: usize = 1024;
/// The events of a piece of a ring, made as they are reached: most of the title's threads need
/// one or two.
const CHUNK: usize = 1 << 12;

type Words = [AtomicU64; 4];

/// A thread's events. Its thread alone writes them; they are read once none are kept any more.
struct Ring {
    tid: u32,
    /// The events the thread has had. The next goes to this place, modulo the ring's length.
    head: AtomicU64,
    /// [`Ring::head`] as the scene began.
    from: AtomicU64,
    chunks: Box<[AtomicPtr<Words>]>,
}

/// What a ring has of a scene.
#[derive(Debug, PartialEq, Eq)]
struct Kept {
    /// In the order they ended.
    events: Vec<Event>,
    /// None that was asked for has been written over.
    whole: bool,
    /// The events the scene had in all.
    all: u64,
}

impl Ring {
    /// One with room for `events` at least.
    fn new(tid: u32, events: usize) -> Ring {
        let chunks = events.div_ceil(CHUNK).next_power_of_two();
        Ring {
            tid,
            head: AtomicU64::new(0),
            from: AtomicU64::new(0),
            chunks: (0..chunks).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(),
        }
    }

    fn len(&self) -> usize {
        self.chunks.len() * CHUNK
    }

    /// The place of the thread's event `at`: for the ring's thread, or for one it has had.
    fn place(&self, at: u64) -> &Words {
        let at = at as usize & (self.len() - 1);
        let chunk = &self.chunks[at / CHUNK];
        let mut first = chunk.load(Acquire);
        if first.is_null() {
            let words: Vec<Words> = (0..CHUNK).map(|_| [const { AtomicU64::new(0) }; 4]).collect();
            first = Box::leak(words.into_boxed_slice()).as_mut_ptr();
            chunk.store(first, Release);
        }
        // SAFETY: one of the CHUNK places of a chunk kept for the process's life.
        unsafe { &*first.add(at % CHUNK) }
    }

    /// The thread's next event. For the ring's thread.
    fn write(&self, event: Event) {
        let at = self.head.load(Relaxed);
        for (to, word) in self.place(at).iter().zip(event) {
            to.store(word, Relaxed);
        }
        self.head.store(at + 1, Release);
    }

    /// The scene's last event so far. For the ring's thread.
    fn last(&self) -> Option<&Words> {
        let head = self.head.load(Relaxed);
        (head > self.from.load(Relaxed)).then(|| self.place(head - 1))
    }

    /// The scene's events that ended at `cut` or later, as far back as the ring still has them.
    fn kept(&self, cut: u64) -> Kept {
        let (from, head) = (self.from.load(Relaxed), self.head.load(Acquire));
        let first = from.max(head.saturating_sub(self.len() as u64));
        let read = |at: u64| self.place(at).each_ref().map(|word| word.load(Relaxed));
        // (One torn by the end of the scene may end before it began.)
        let events = (first..head).map(read).filter(|event| event[1] >= cut && event[1] >= event[0]).collect();
        Kept { events, whole: first == from || read(first)[1] < cut, all: head - from }
    }
}

static RINGS: Mutex<Vec<&'static Ring>> = Mutex::new(Vec::new());

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static MINE: Cell<Option<&'static Ring>> = const { Cell::new(None) };
    /// The draws this thread has made since its last [`What::Drew`], and since it closed a list.
    static DREW: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

/// This thread's ring; none while the thread ends.
fn mine() -> Option<&'static Ring> {
    let made = || {
        // SAFETY: a plain call.
        let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let events = OF_SCENE.load(Relaxed).max(1) as usize * EVENTS_A_FRAME;
        let ring: &'static Ring = Box::leak(Box::new(Ring::new(tid, events)));
        locked(&RINGS).push(ring);
        ring
    };
    MINE.try_with(|mine| {
        let ring = mine.get().unwrap_or_else(made);
        mine.set(Some(ring));
        ring
    })
    .ok()
}

// ---- what is kept ----

/// Something this thread did from `began` to `ended` ([`now`]).
pub fn put(what: What, began: u64, ended: u64, a: u64, b: u64) {
    if keeps()
        && let Some(ring) = mine()
    {
        ring.write([began, ended, a, packed(what, b)]);
    }
}

/// Something this thread does at one time, now.
#[inline]
pub fn mark(what: What, a: u64, b: u64) {
    if keeps() {
        let at = now();
        put(what, at, at, a, b);
    }
}

/// Now, for an [`until_now`] once it is over; 0 where nothing is kept.
#[inline]
pub fn begins() -> u64 {
    if keeps() { now() } else { 0 }
}

/// Something this thread did since `began` ([`begins`]; nothing for 0).
#[inline]
pub fn until_now(what: What, began: u64, a: u64, b: u64) {
    if began != 0 {
        put(what, began, now(), a, b);
    }
}

/// Something this thread does until this is dropped.
#[must_use = "it ends as it is dropped"]
pub struct Span {
    began: u64,
    what: What,
    a: u64,
    b: u64,
}

/// This thread does something from now until what is returned is dropped.
#[inline]
pub fn span(what: What, a: u64, b: u64) -> Span {
    Span { began: begins(), what, a, b }
}

impl Drop for Span {
    #[inline]
    fn drop(&mut self) {
        until_now(self.what, self.began, self.a, self.b);
    }
}

/// The name of a queue of ours in [`What::Worker`], [`What::WorkerWait`] and [`What::Wake`].
pub(crate) fn whose<T>(queue: &T) -> u64 {
    std::ptr::from_ref(queue) as usize as u64
}

/// Two calls of `Sleep` from one place are passes of one loop when the second comes this soon
/// after the first (as `crate::framewaits` has it).
const LOOP_GAP: u64 = 100_000;

/// The title slept since `began` ([`begins`]), asked for `ms` at `place` in its image.
#[inline]
pub(crate) fn slept(place: usize, ms: u32, began: u64) {
    if began != 0
        && keeps()
        && let Some(ring) = mine()
    {
        slept_on(ring, place as u64 & u64::from(u32::MAX) | u64::from(ms) << 32, began, now());
    }
}

fn slept_on(ring: &Ring, a: u64, began: u64, ended: u64) {
    if let Some(last) = ring.last() {
        let calls = last[3].load(Relaxed);
        let again = calls >> B_BITS == What::Sleep as u64 && last[2].load(Relaxed) == a;
        if again && began.saturating_sub(last[1].load(Relaxed)) < LOOP_GAP {
            last[1].store(ended, Relaxed);
            last[3].store(calls + 1, Relaxed);
            return;
        }
    }
    ring.write([began, ended, a, packed(What::Sleep, 1)]);
}

/// The draws between two [`What::Drew`].
const DREW_EACH: u32 = 64;

/// The title draws or dispatches into the list `list`.
#[inline]
pub(crate) fn drew(list: usize) {
    if !keeps() {
        return;
    }
    let (since, on_list) = DREW.get();
    if since + 1 < DREW_EACH {
        return DREW.set((since + 1, on_list + 1));
    }
    DREW.set((0, on_list + 1));
    mark(What::Drew, list as u64, u64::from(DREW_EACH));
}

/// The title resets the list `list`.
#[inline]
pub(crate) fn opened(list: usize) {
    mark(What::Opened, list as u64, 0);
}

/// The title closes the list `list`.
#[inline]
pub(crate) fn closed(list: usize) {
    if keeps() {
        let (since, on_list) = DREW.get();
        DREW.set((since, 0));
        mark(What::Closed, list as u64, u64::from(on_list));
    }
}

/// The title sends `lists` to a queue.
pub(crate) fn sent<T>(lists: &[*const T]) {
    if keeps() {
        let at = now();
        for (place, &list) in lists.iter().enumerate() {
            put(What::Sent, at, at, list as usize as u64, place as u64);
        }
    }
}

/// When the title's last presents began: those of the frames written, and a few before them for
/// what those began with.
static PRESENTS: Mutex<VecDeque<u64>> = Mutex::new(VecDeque::new());
const PRESENTS_BEFORE: usize = 6;

/// The title presents.
pub(crate) fn presents() {
    if keeps() {
        let mut presents = locked(&PRESENTS);
        presents.push_back(now());
        if presents.len() > OF_SCENE.load(Relaxed) as usize + PRESENTS_BEFORE {
            presents.pop_front();
        }
    }
}

/// What the card's lists did, by the place each was first named in.
static NAMES: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);

/// The place of `name` among the names (one for all the last, with too many).
fn named(name: &str) -> u64 {
    let mut names = locked(&NAMES);
    let names = names.get_or_insert_default();
    let next = names.len().min(usize::from(u16::MAX));
    match names.get(name) {
        Some(&at) => at as u64,
        None => *names.entry(name.to_owned()).or_insert(next) as u64,
    }
}

/// How the card's clock stands to ours: what it read, how many ticks it has a second, and what
/// ours read then.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CardClock {
    pub(crate) ticks: u64,
    pub(crate) hz: u64,
    pub(crate) at: u64,
}

impl CardClock {
    pub(crate) const UNREAD: CardClock = CardClock { ticks: 0, hz: 0, at: 0 };

    /// When the card's clock read `ticks`, on ours; none where it was never read.
    fn when(self, ticks: u64) -> Option<u64> {
        if self.ticks == 0 || self.hz == 0 || self.at == 0 {
            return None;
        }
        let since = i128::from(ticks) - i128::from(self.ticks);
        u64::try_from(i128::from(self.at) + since * 1_000_000_000 / i128::from(self.hz)).ok()
    }
}

/// Submission `submission` is about to go to host queue `queue`, behind the waits `behind`; the
/// card's clock was just read as `clock` (ticks, ticks a second).
pub(crate) fn sends(submission: u64, queue: usize, behind: u8, clock: Option<(u64, u64)>) -> CardClock {
    if !keeps() {
        return CardClock::UNREAD;
    }
    let at = now();
    put(What::Send, at, at, submission, queue as u64 | u64::from(behind) << 8);
    clock.map_or(CardClock::UNREAD, |(ticks, hz)| CardClock { ticks, hz, at })
}

/// The card ran a list of submission `submission` on `queue` from `began` to `ended` of its
/// clock, and `name` is what it did longest.
pub(crate) fn card<S: AsRef<str>>(
    queue: usize,
    submission: u64,
    clock: CardClock,
    (began, ended): (u64, u64),
    name: impl FnOnce() -> S,
) {
    if keeps()
        && let (Some(began), Some(ended)) = (clock.when(began), clock.when(ended))
    {
        put(What::Card, began, ended.max(began), submission, queue as u64 | named(name().as_ref()) << 8);
    }
}

// ---- the scene, and the file ----

/// A benchmark scene begins to be measured.
pub(crate) fn scene_begins() {
    if frames() != 0 {
        begins_with(frames());
    }
}

/// Scene `scene` is over: its last frames are written before this returns.
pub(crate) fn scene_ends(scene: u32) {
    if frames() != 0 {
        ends_in(scene, folder().as_deref());
    }
}

/// Events are kept from now on, for the last `frames` frames before [`ends_in`].
fn begins_with(frames: u32) {
    KEEPS.store(false, Relaxed);
    OF_SCENE.store(frames, Relaxed);
    locked(&PRESENTS).clear();
    for ring in locked(&RINGS).iter() {
        ring.from.store(ring.head.load(Relaxed), Relaxed);
    }
    KEEPS.store(true, Release);
}

/// No event is kept any more, and scene `scene`'s are written to `folder`.
fn ends_in(scene: u32, folder: Option<&Path>) {
    if !KEEPS.swap(false, Relaxed) {
        return;
    }
    // (An event under way is written to its end.)
    std::thread::sleep(std::time::Duration::from_millis(2));
    let cut = std::mem::take(&mut *locked(&PRESENTS)).front().copied().unwrap_or(0);
    let threads: Vec<Thread> = locked(&RINGS)
        .iter()
        .map(|ring| Thread { tid: ring.tid, name: name_of(ring.tid), kept: ring.kept(cut) })
        .filter(|thread| !thread.kept.events.is_empty())
        .collect();
    let names = in_order(locked(&NAMES).as_ref());
    let Some(folder) = folder else {
        tracing::warn!(target: "larp_gpu::host", "LARP_FRAME_TIMELINE: no folder to write to (LARP_FRAME_TIMELINE_DIR, LARP_BENCH_OUT)");
        return;
    };
    let to = folder.join(format!("timeline-{scene}.bin"));
    let written = || std::fs::write(&to, file(scene, OF_SCENE.load(Relaxed), &threads, &names));
    match std::fs::create_dir_all(folder).and_then(|()| written()) {
        Ok(()) => tracing::info!(
            target: "larp_gpu::host",
            scene,
            threads = threads.len(),
            events = threads.iter().map(|thread| thread.kept.events.len()).sum::<usize>(),
            cut_short = threads.iter().filter(|thread| !thread.kept.whole).count(),
            file = %to.display(),
            "LARP_FRAME_TIMELINE: the scene's last frames are written (cut_short: threads whose oldest events were written over)"
        ),
        Err(e) => tracing::warn!(target: "larp_gpu::host", scene, error = %e, "LARP_FRAME_TIMELINE: not written"),
    }
}

/// One scene is kept at a time: for the tests, which run beside each other.
static ONE: Mutex<()> = Mutex::new(());

/// What this thread did while `work` ran, as a scene keeps it: for the tests of the crates that
/// note things here. Each event is its kind's number, `a`, `b`, and the nanoseconds it took.
#[doc(hidden)]
pub fn kept_while(work: impl FnOnce()) -> Vec<[u64; 4]> {
    let _one = locked(&ONE);
    begins_with(1);
    work();
    KEEPS.store(false, Relaxed);
    let events = MINE.get().map(|ring| ring.kept(0).events).unwrap_or_default();
    let told = |[began, ended, a, word]: Event| {
        let (what, b) = unpacked(word);
        [what, a, b, ended - began]
    };
    events.into_iter().map(told).collect()
}

/// `LARP_FRAME_TIMELINE_DIR`, or where the benchmark writes (`larp_hle::bench`).
fn folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("LARP_FRAME_TIMELINE_DIR")
        .or_else(|| var("LARP_BENCH_OUT"))
        .or_else(|| Some(var("LARP_DATA_DIR")?.join("benchmark")))
}

fn in_order(names: Option<&HashMap<String, usize>>) -> Vec<String> {
    let mut names: Vec<(&String, &usize)> = names.into_iter().flatten().collect();
    names.sort_by_key(|&(_, at)| at);
    names.into_iter().map(|(name, _)| name.clone()).collect()
}

/// What thread `tid` calls itself, or its maker called it; empty for none.
fn name_of(tid: u32) -> String {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::System::Threading::{GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    // SAFETY: plain calls; the text ends in a zero and is ours to give back.
    unsafe {
        let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid);
        if thread.is_null() {
            return String::new();
        }
        let mut text = std::ptr::null_mut();
        let got = GetThreadDescription(thread, &mut text);
        CloseHandle(thread);
        if got < 0 || text.is_null() {
            return String::new();
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        name
    }
}

/// A thread's part of the file.
struct Thread {
    tid: u32,
    name: String,
    kept: Kept,
}

const MAGIC: &[u8; 8] = b"LARPTL01";

/// The file: [`MAGIC`], the header's length in four bytes, the header (JSON), then the events of
/// each thread in the header's order, four little-endian words each: when it began and ended, `a`,
/// and the kind over the 56 bits of `b`.
fn file(scene: u32, frames: u32, threads: &[Thread], names: &[String]) -> Vec<u8> {
    let list = |of: &mut dyn Iterator<Item = String>| of.collect::<Vec<_>>().join(",");
    let kinds = list(&mut KINDS.iter().map(|&(what, name)| format!("[{},{}]", what as u8, quoted(name))));
    let words = |of: &[&str]| list(&mut of.iter().map(|word| quoted(word.trim())));
    let told = list(&mut threads.iter().map(|Thread { tid, name, kept }| {
        let (whole, had, events) = (kept.whole, kept.all, kept.events.len());
        format!("{{\"tid\":{tid},\"name\":{},\"whole\":{whole},\"had\":{had},\"events\":{events}}}", quoted(name))
    }));
    let header = format!(
        "{{\"version\":1,\"scene\":{scene},\"frames\":{frames},\"kinds\":[{kinds}],\"places\":[{}],\"calls\":[{}],\"stages\":[{}],\
         \"card\":[{}],\"threads\":[{told}]}}",
        words(&crate::framechain::NAMES),
        words(&crate::framewaits::NAMES),
        words(&crate::cpustages::NAMES),
        list(&mut names.iter().map(|name| quoted(name))),
    );
    let events: usize = threads.iter().map(|thread| thread.kept.events.len()).sum();
    let mut out = Vec::with_capacity(MAGIC.len() + 4 + header.len() + events * size_of::<Event>());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(header.as_bytes());
    for word in threads.iter().flat_map(|thread| &thread.kept.events).flatten() {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out
}

/// `text` as a JSON string.
fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_off_unless_a_number_of_frames_is_given() {
        for said in [None, Some(""), Some("0"), Some("off"), Some("no"), Some("-5"), Some("many")] {
            assert_eq!(frames_of(said), 0, "{said:?}");
        }
        for said in ["1", "on", " TRUE "] {
            assert_eq!(frames_of(Some(said)), FRAMES_ON, "{said:?}");
        }
        assert_eq!(frames_of(Some(" 60 ")), 60);
        assert_eq!(frames_of(Some("100000")), FRAMES_MOST);
    }

    #[test]
    fn the_kinds_are_told_by_their_numbers() {
        for (place, (what, name)) in KINDS.iter().enumerate() {
            assert_eq!(*what as usize, place + 1, "{name}");
        }
        // The last one is there, so none is missing.
        assert_eq!(KINDS.len(), What::Fence as usize);
    }

    #[test]
    fn a_word_holds_the_kind_and_the_low_bits_of_b() {
        assert_eq!(packed(What::Card, 7), 21 << 56 | 7);
        assert_eq!(packed(What::Place, u64::MAX), 1 << 56 | (1 << 56) - 1);
        // What is said in `b` above a place in the image fits.
        assert_eq!(packed(What::Wake, MUTEX | 9), 5 << 56 | 2 << 48 | 9);
        assert_eq!(unpacked(packed(What::Wake, MUTEX | 9)), (5, MUTEX | 9));
    }

    fn at(time: u64) -> Event {
        [time, time + 1, time * 10, packed(What::Call, time)]
    }

    #[test]
    fn a_ring_has_the_last_events_in_order() {
        let ring = Ring::new(7, CHUNK + 1);
        assert_eq!(ring.len(), 2 * CHUNK);
        assert!(ring.last().is_none());
        let all = 5 * CHUNK as u64 + 3;
        for time in 1..=all {
            ring.write(at(time));
        }
        let kept = ring.kept(0);
        assert_eq!((kept.events.len(), kept.whole, kept.all), (2 * CHUNK, false, all));
        assert_eq!(kept.events[0], at(all - 2 * CHUNK as u64 + 1));
        assert_eq!(kept.events[kept.events.len() - 1], at(all));
        // Only from a time on, which the ring reaches back to.
        assert_eq!(ring.kept(all), Kept { events: vec![at(all - 1), at(all)], whole: true, all });
        // A scene has none of the scene before.
        ring.from.store(ring.head.load(Relaxed), Relaxed);
        assert!(ring.last().is_none());
        ring.write(at(9));
        assert_eq!(ring.kept(0), Kept { events: vec![at(9)], whole: true, all: 1 });
    }

    #[test]
    fn an_event_that_ends_before_it_began_is_left_out() {
        let ring = Ring::new(7, 1);
        ring.write([50, 40, 1, packed(What::Wait, 0)]);
        ring.write(at(60));
        assert_eq!(ring.kept(0), Kept { events: vec![at(60)], whole: true, all: 2 });
    }

    #[test]
    fn the_passes_of_a_polling_loop_are_one_sleep() {
        let ring = Ring::new(7, 1);
        let place = 0x4FB_0E99;
        slept_on(&ring, place, 1000, 2000);
        slept_on(&ring, place, 2100, 3000);
        slept_on(&ring, place, 3000 + LOOP_GAP - 1, 200_000);
        // Later, elsewhere, and behind something else.
        slept_on(&ring, place, 200_000 + LOOP_GAP, 400_000);
        slept_on(&ring, 5, 400_001, 400_002);
        ring.write(at(400_003));
        slept_on(&ring, 5, 400_005, 400_006);
        let sleep = |began, ended, a, calls| [began, ended, a, packed(What::Sleep, calls)];
        let want = [
            sleep(1000, 200_000, place, 3),
            sleep(200_000 + LOOP_GAP, 400_000, place, 1),
            sleep(400_001, 400_002, 5, 1),
            at(400_003),
            sleep(400_005, 400_006, 5, 1),
        ];
        assert_eq!(ring.kept(0).events, want);
    }

    #[test]
    fn the_cards_times_are_put_on_our_clock() {
        let clock = CardClock { ticks: 5000, hz: 1_000_000, at: 80_000_000 };
        assert_eq!(clock.when(5000), Some(80_000_000));
        assert_eq!(clock.when(5003), Some(80_003_000));
        // A list that began before the clock was read.
        assert_eq!(clock.when(4000), Some(79_000_000));
        for never in [CardClock::UNREAD, CardClock { ticks: 0, ..clock }, CardClock { hz: 0, ..clock }] {
            assert_eq!(never.when(5000), None);
        }
    }

    #[test]
    fn nothing_is_kept_outside_a_scene() {
        let _one = locked(&ONE);
        // (Off in the tests: no frames are asked for, so the benchmark's scenes keep nothing either.)
        scene_begins();
        assert!(!keeps());
        assert_eq!(begins(), 0);
        drop(span(What::Build, 1, 2));
        mark(What::Wake, 1, 2);
        slept(1, 0, 5);
        drew(3);
        opened(3);
        closed(3);
        sent(&[std::ptr::null::<u8>()]);
        presents();
        card(0, 1, CardClock { ticks: 1, hz: 1, at: 1 }, (1, 2), || "x");
        assert_eq!(sends(1, 0, 0, Some((1, 1))).at, 0);
        scene_ends(0);
        assert!(MINE.get().is_none(), "a ring was made");
        assert_eq!(DREW.get(), (0, 0));
        assert!(locked(&PRESENTS).is_empty());
    }

    /// The clock goes on before this returns: what is noted next has a later time than what was
    /// noted last.
    fn later() {
        let at = now();
        while now() == at {
            std::hint::spin_loop();
        }
    }

    /// An event's kind by its number, `a` and `b`.
    type Told = (u64, u64, u64);

    /// What the file at `path` has: its header, and of each thread its part of the header, from its
    /// number on, and its events.
    fn read(path: &Path) -> (String, Vec<(String, Vec<Told>)>) {
        let file = std::fs::read(path).unwrap();
        assert_eq!(&file[..8], MAGIC);
        let len = u32::from_le_bytes(file[8..12].try_into().unwrap()) as usize;
        let header = String::from_utf8(file[12..12 + len].to_vec()).unwrap();
        let mut words = file[12 + len..].chunks(8).map(|word| u64::from_le_bytes(word.try_into().unwrap()));
        let mut threads = Vec::new();
        for told in header.split("{\"tid\":").skip(1) {
            let events = told.split("\"events\":").nth(1).and_then(|rest| rest.split('}').next()).unwrap();
            let mut had = Vec::new();
            for _ in 0..events.parse::<usize>().unwrap() {
                let [began, ended, a, word]: Event = std::array::from_fn(|_| words.next().unwrap());
                assert!(began <= ended);
                let (what, b) = unpacked(word);
                had.push((what, a, b));
            }
            threads.push((told.to_owned(), had));
        }
        assert!(words.next().is_none());
        (header, threads)
    }

    #[test]
    fn a_scene_is_kept_of_every_thread_and_cut_at_its_last_presents() {
        let _one = locked(&ONE);
        let folder = std::env::temp_dir().join(format!("favela-timeline-{}", std::process::id()));
        begins_with(2);
        assert!(keeps());
        let named_so = "timeline test: the scene";
        // The two threads take turns, and are there until the scene is written (their names are read then).
        let (turn, done, over) = (std::sync::Barrier::new(2), std::sync::Barrier::new(3), std::sync::Barrier::new(3));
        std::thread::scope(|scope| {
            let title = || {
                turn.wait();
                for frame in 0..10 {
                    mark(What::Place, 5, frame);
                    later();
                    presents();
                    later();
                }
                opened(0x10);
                for _ in 0..2 * DREW_EACH + 2 {
                    drew(0x10);
                }
                closed(0x10);
                closed(0x20);
                sent(&[0x10 as *const u8, 0x20 as *const u8]);
                turn.wait();
                done.wait();
                over.wait();
            };
            let worker = || {
                mark(What::Wake, 1, 0);
                later();
                turn.wait();
                turn.wait();
                drop(span(What::Build, 7, 9));
                slept(0x4FB, 1, begins());
                let clock = sends(41, 1, 3, Some((5000, 1_000_000)));
                card(1, 41, clock, (5000, 5003), || named_so);
                // (Its clock was never read: a list sent before the scene.)
                card(1, 40, CardClock::UNREAD, (4000, 4001), || named_so);
                done.wait();
                over.wait();
            };
            std::thread::Builder::new().name("timeline title".into()).spawn_scoped(scope, title).unwrap();
            std::thread::Builder::new().name("timeline worker".into()).spawn_scoped(scope, worker).unwrap();
            done.wait();
            ends_in(4, Some(&folder));
            over.wait();
        });
        assert!(!keeps());
        // Another scene has none of the last one's.
        begins_with(1);
        ends_in(5, Some(&folder));
        let ((header, threads), (after, of_after)) =
            (read(&folder.join("timeline-4.bin")), read(&folder.join("timeline-5.bin")));
        std::fs::remove_dir_all(&folder).unwrap();

        assert!(header.contains("\"scene\":4,\"frames\":2,"), "{header}");
        let of = |name: &str| {
            let part = format!(",\"name\":\"{name}\",");
            let mut found = threads.iter().filter(|(told, _)| told.contains(&part));
            let (told, events) = found.next().unwrap_or_else(|| panic!("{name} not in {header}"));
            assert!(found.next().is_none(), "{name} twice in {header}");
            (told.as_str(), events.as_slice())
        };
        let is = |what: What, a: u64, b: u64| -> Told { (what as u64, a, b) };
        // The first present kept is the third of the ten: what ended before it is cut off.
        let (told, events) = of("timeline title");
        let mut want: Vec<_> = (3..10).map(|frame| is(What::Place, 5, frame)).collect();
        want.extend([
            is(What::Opened, 0x10, 0),
            is(What::Drew, 0x10, 64),
            is(What::Drew, 0x10, 64),
            is(What::Closed, 0x10, 130),
            is(What::Closed, 0x20, 0),
            is(What::Sent, 0x10, 0),
            is(What::Sent, 0x20, 1),
        ]);
        assert_eq!(events, want);
        assert!(told.contains("\"whole\":true,\"had\":17,\"events\":14}"), "{told}");
        let (told, events) = of("timeline worker");
        let name = named(named_so);
        let want = [
            is(What::Build, 7, 9),
            is(What::Sleep, 0x4FB | 1 << 32, 1),
            is(What::Send, 41, 1 | 3 << 8),
            is(What::Card, 41, 1 | name << 8),
        ];
        assert_eq!(events, want);
        assert!(told.contains("\"whole\":true,\"had\":5,\"events\":4}"), "{told}");
        assert!(header.contains(&quoted(named_so)), "{header}");

        assert!(after.contains("\"scene\":5,\"frames\":1,"), "{after}");
        assert!(of_after.iter().all(|(told, _)| !told.contains("\"timeline title\"") && !told.contains("\"timeline worker\"")));
    }

    #[test]
    fn the_file_is_the_header_and_the_threads_events() {
        let thread = |tid, name: &str, whole: bool, events: Vec<Event>| Thread {
            tid,
            name: name.to_owned(),
            kept: Kept { all: events.len() as u64 + u64::from(!whole), whole, events },
        };
        let threads = [thread(11, "render \"main\"", false, vec![at(1), at(2)]), thread(12, "", true, vec![at(3)])];
        let out = file(4, 60, &threads, &["dispatches".into(), "draws [a\\b]".into()]);
        assert_eq!(&out[..8], MAGIC);
        let len = u32::from_le_bytes(out[8..12].try_into().unwrap()) as usize;
        let header = std::str::from_utf8(&out[12..12 + len]).unwrap();
        for part in [
            "\"version\":1,\"scene\":4,\"frames\":60,",
            "[3,\"task\"]",
            "\"places\":[\"tick\",",
            "\"card\":[\"dispatches\",\"draws [a\\\\b]\"]",
            "{\"tid\":11,\"name\":\"render \\\"main\\\"\",\"whole\":false,\"had\":3,\"events\":2}",
            "{\"tid\":12,\"name\":\"\",\"whole\":true,\"had\":1,\"events\":1}]}",
        ] {
            assert!(header.contains(part), "{part} not in {header}");
        }
        let words: Vec<u64> = out[12 + len..].chunks(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect();
        assert_eq!(words, [at(1), at(2), at(3)].concat());
    }

    #[test]
    fn names_come_back_in_the_order_they_were_given() {
        let first = named("timeline test: one");
        assert_eq!(named("timeline test: two"), named("timeline test: two"));
        assert_eq!(named("timeline test: one"), first);
        let names = in_order(locked(&NAMES).as_ref());
        assert_eq!(names[first as usize], "timeline test: one");
    }
}
