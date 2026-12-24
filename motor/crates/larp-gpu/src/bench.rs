//! FAVELA (14/12/2026): the benchmark's recorder of frames, one record per
//! real (title) frame presented, taken where the frame meter already takes
//! the time between presents ([`crate::host`]'s `Meter::frame`, both present
//! paths: larp's own frame generation and the plain present).
//!
//! The route runner (`larp_hle::bench`, `LARP_BENCH_ROUTE`) arms it, opens a
//! scene with [`begin_scene`] and closes it with [`end_scene`], which hands
//! the frames over. Nothing is recorded outside a scene: with the benchmark
//! off a present costs two relaxed loads more ([`frame`]); armed, it keeps
//! when it was ([`since_present`]).
//!
//! Each record keeps the real frame's time between presents (microseconds,
//! the same clock and the same number the meter logs), how many generated
//! frames were shown with it (Streamline's and XeSS-FG's as they report it,
//! larp's own as it generates: a count, not a time of their own), the host
//! pipelines still queued, and the runner's flags at that moment (focus
//! lost, a pause, the title ending, the camera or the anchor lost) and
//! the draws recorded since the frame before, so a frame that should
//! not count is marked where it is.
//!
//! While a scene alternates switches, what the card and the recording threads
//! did for each frame of the title's is kept too ([`Work`]), as its lists run:
//! by the title's number of the frame, with the blocks it was recorded in.
//!
//! Our own code (GPL-3.0-or-later, as the rest of the engine).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// The window was not in front, or was minimised.
pub const FOCUS_LOST: u8 = 1;
/// The title was paused or showed a menu (or had no player).
pub const PAUSED: u8 = 2;
/// Host pipelines were still queued for making (set here, per frame).
pub const PIPELINES: u8 = 4;
/// The title was ending.
pub const ENDING: u8 = 8;
/// The benchmark's camera did not render where it was asked to.
pub const CAMERA: u8 = 16;

/// The player was not where the scene's anchor holds it.
pub const ANCHOR: u8 = 32;

/// One real frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// When its present returned, in microseconds since [`now_us`]'s start.
    pub t_us: u64,
    /// The time since the present before it, in microseconds.
    pub interval_us: u32,
    /// Generated frames shown with it (0 without frame generation).
    pub generated: u8,
    /// [`FOCUS_LOST`], [`PAUSED`], ... as they stood at its present.
    pub flags: u8,
    /// Host pipelines queued and not made yet at its present.
    pub pipelines: u32,
    /// Draws recorded for the host since the present before it.
    pub draws: u32,
    /// The title's frame, by the number its lists were sent under
    /// ([`crate::frame::current`]): the one its [`Work`] is kept by.
    pub number: u64,
    /// What it ran under while a switch is alternated ([`crate::alternate`]; else nothing).
    pub ab: crate::alternate::Mark,
}

/// What the card and the recording threads did for one frame of the title's,
/// by its number ([`Frame::number`]). Kept while a scene alternates switches,
/// and only with `LARP_CARD_TIMES` or `LARP_CARD_TIMES_LITE`, whose timestamps
/// these are ([`crate::cardzones`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The card's time in its lists, by host queue (graphics, compute), each
    /// list from its first timestamp to its last, in microseconds.
    pub card_us: [u32; 2],
    /// From the first list's start on the graphics queue to the last one's
    /// end there.
    pub span_us: u32,
    /// Its lists that ran, the layer's own among them.
    pub lists: u32,
    /// The first and the last block (`alternate::Mark::block`; 0: outside
    /// any) its lists of the title's were opened or closed in: the side it
    /// was recorded under, which a frame presented after a turn need not be
    /// presented under.
    pub blocks: [u32; 2],
    /// When the first of its lists of the title's was opened, the last closed,
    /// and the last submission of them sent ([`now_us`]; 0: not known).
    pub opened_us: u64,
    pub closed_us: u64,
    pub sent_us: u64,
}

/// [`Work`] as it is added up: the card's in its clock's ticks.
#[derive(Clone, Copy, Default)]
struct Adding {
    ticks: [u64; 2],
    /// The graphics queue's first start and last end.
    span: Option<(u64, u64)>,
    lists: u32,
    recorded: Option<Recording>,
}

/// How a list of the title's was recorded, or all those of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recording {
    pub(crate) opened_us: u64,
    pub(crate) closed_us: u64,
    /// The blocks it was opened and closed in.
    pub(crate) blocks: [u32; 2],
    /// When its submission was sent.
    pub(crate) sent_us: u64,
}

impl Adding {
    fn ran(&mut self, queue: usize, from: u64, to: u64) {
        let Some(ticks) = self.ticks.get_mut(queue) else { return };
        *ticks += to.saturating_sub(from);
        self.lists += 1;
        if queue == crate::queues::GRAPHICS {
            self.span = Some(self.span.map_or((from, to), |(a, b)| (a.min(from), b.max(to))));
        }
    }

    fn recorded(&mut self, list: Recording) {
        self.recorded = Some(self.recorded.map_or(list, |all| Recording {
            opened_us: all.opened_us.min(list.opened_us),
            closed_us: all.closed_us.max(list.closed_us),
            blocks: [all.blocks[0].min(list.blocks[0]), all.blocks[1].max(list.blocks[1])],
            sent_us: all.sent_us.max(list.sent_us),
        }));
    }

    /// `hz`: the queues' clocks (0: not read).
    fn told(&self, hz: [u64; 2]) -> Work {
        let us = |queue: usize, ticks: u64| {
            let us = u128::from(ticks) * 1_000_000 / u128::from(hz[queue].max(1));
            if hz[queue] == 0 { 0 } else { us.min(u128::from(u32::MAX)) as u32 }
        };
        let Recording { opened_us, closed_us, blocks, sent_us } = self.recorded.unwrap_or_default();
        Work {
            card_us: [us(0, self.ticks[0]), us(1, self.ticks[1])],
            span_us: self.span.map_or(0, |(from, to)| us(crate::queues::GRAPHICS, to.saturating_sub(from))),
            lists: self.lists,
            blocks,
            opened_us,
            closed_us,
            sent_us,
        }
    }
}

/// Whether [`Work`] is kept now: from the beginning of a scene that alternates
/// switches until it is taken ([`take_work`]).
static WORKING: AtomicBool = AtomicBool::new(false);
static WORK: Mutex<Option<HashMap<u64, Adding>>> = Mutex::new(None);

/// Whether what a list did is asked for ([`Work`]).
#[inline]
pub(crate) fn working() -> bool {
    WORKING.load(Relaxed)
}

fn of_frame(number: u64, add: impl FnOnce(&mut Adding)) {
    if working() && number != 0 {
        let mut work = WORK.lock().unwrap_or_else(|e| e.into_inner());
        add(work.get_or_insert_default().entry(number).or_default());
    }
}

/// A list of the title's frame `number` ran on host queue `queue`, from tick
/// `from` to tick `to` of the queue's clock.
pub(crate) fn list_ran(number: u64, queue: usize, from: u64, to: u64) {
    of_frame(number, |w| w.ran(queue, from, to));
}

/// A list of the title's own frame `number` was recorded as `list` says.
pub(crate) fn list_recorded(number: u64, list: Recording) {
    of_frame(number, |w| w.recorded(list));
}

/// The [`Work`] of the scene that ended, by the title's frame, and nothing is
/// kept any more. (A frame's lists run some milliseconds behind its present:
/// the runner waits for the last.)
pub fn take_work() -> HashMap<u64, Work> {
    WORKING.store(false, Relaxed);
    let work = WORK.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    if work.is_empty() {
        return HashMap::new();
    }
    let clock = |queue: usize| crate::host::host_if_made().and_then(|h| h.queue_clock(queue)).map_or(0, |(_, hz)| hz);
    let hz = [clock(crate::queues::GRAPHICS), clock(crate::queues::COMPUTE)];
    work.into_iter().map(|(number, w)| (number, w.told(hz))).collect()
}

/// What a scene recorded.
#[derive(Debug, Default)]
pub struct Recorded {
    pub frames: Vec<Frame>,
    /// When [`begin_scene`] and [`end_scene`] were called ([`now_us`]).
    pub begin_us: u64,
    pub end_us: u64,
    /// Frames not kept: the room armed was full.
    pub overflow: u32,
    /// Frames not kept: the record was being handed over (never in a scene).
    pub missed: u32,
}

static SCENE: AtomicU32 = AtomicU32::new(0);
static FLAGS: AtomicU8 = AtomicU8::new(0);
static OVERFLOW: AtomicU32 = AtomicU32::new(0);
static MISSED: AtomicU32 = AtomicU32::new(0);
static CAPACITY: AtomicUsize = AtomicUsize::new(0);
static BEGIN_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static FRAMES: Mutex<Vec<Frame>> = Mutex::new(Vec::new());
static SAID: AtomicBool = AtomicBool::new(false);
/// When the last real frame was presented once armed ([`now_us`]; 0: none).
static LAST_PRESENT_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The draws' count at the last real frame presented once armed ([`crate::draw::drawn`]).
static LAST_DRAWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// Microseconds since the recorder's clock began (the runner's events and
/// the frames share it).
pub fn now_us() -> u64 {
    epoch().elapsed().as_micros() as u64
}

fn us_of(t: Instant) -> u64 {
    t.saturating_duration_since(epoch()).as_micros() as u64
}

/// Room for `frames` records, taken now (before any scene): a scene's
/// records are never reallocated while it is measured; past the room they
/// are counted as lost ([`Recorded::overflow`]).
pub fn arm(frames: usize) {
    let _ = epoch();
    CAPACITY.store(frames, Relaxed);
    let mut f = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    f.clear();
    if f.capacity() < frames {
        f.reserve_exact(frames);
    }
}

/// Whether a scene is being recorded.
pub fn recording() -> bool {
    SCENE.load(Relaxed) != 0
}

/// Scene `id` (1 or more) begins now: the frames presented from now on are
/// its own. When it began ([`now_us`]).
pub fn begin_scene(id: u32) -> u64 {
    let mut f = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    f.clear();
    let room = CAPACITY.load(Relaxed);
    if f.capacity() < room {
        f.reserve_exact(room);
    }
    OVERFLOW.store(0, Relaxed);
    MISSED.store(0, Relaxed);
    let t = now_us();
    BEGIN_US.store(t, Relaxed);
    crate::alternate::begin(id.max(1), t);
    crate::timeline::scene_begins();
    SCENE.store(id.max(1), Relaxed);
    *WORK.lock().unwrap_or_else(|e| e.into_inner()) = None;
    WORKING.store(crate::alternate::block_now() != 0, Relaxed);
    t
}

/// The scene ends now: its frames, handed over (the room for the next one
/// is taken here, between scenes).
pub fn end_scene() -> Recorded {
    // (Before the lock: [`frame`] reads it when the lock is taken.)
    let scene = SCENE.swap(0, SeqCst);
    crate::alternate::end();
    let end_us = now_us();
    let room = CAPACITY.load(Relaxed);
    let mut f = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    let frames = std::mem::replace(&mut *f, Vec::with_capacity(room));
    let recorded = Recorded {
        frames,
        begin_us: BEGIN_US.load(Relaxed),
        end_us,
        overflow: OVERFLOW.load(Relaxed),
        missed: MISSED.load(Relaxed),
    };
    drop(f);
    // (Behind the scene's end: writing it is in no frame.)
    crate::timeline::scene_ends(scene);
    recorded
}

/// The runner's flags that hold now ([`FOCUS_LOST`], [`PAUSED`], [`ENDING`],
/// [`CAMERA`], [`ANCHOR`]); each frame presented takes them as they are.
pub fn set_flags(bits: u8) {
    FLAGS.store(bits & !PIPELINES, Relaxed);
}

/// How long ago the title last presented a real frame, once [`arm`]ed (in a
/// scene or not); `None` before the first. The runner's clock of the
/// camera's job stands still while the title presents nothing (a hitch).
pub fn since_present() -> Option<std::time::Duration> {
    let t = LAST_PRESENT_US.load(Relaxed);
    (t != 0).then(|| std::time::Duration::from_micros(now_us().saturating_sub(t)))
}

/// Host pipelines queued and not made yet (the runner waits for none
/// before it measures).
pub fn pipelines_queued() -> u64 {
    crate::pipeline::making()
}

/// Why a route that alternates `switches` cannot run for the folder of a
/// `LARP_SHADER_TWIN` among them (none: it can).
pub fn twins_cannot(switches: crate::alternate::Set) -> Option<String> {
    crate::pipeline::twin::cannot(switches)
}

/// From now on the host pipelines used are given twins of the programs in
/// `LARP_SHADER_TWIN`'s folder: before a scene that alternates them settles.
pub fn want_twins() {
    crate::pipeline::twin::want();
}

/// Host pipelines whose twins are not made yet (the runner waits for none
/// before it measures a scene that alternates them).
pub fn twins_pending() -> u64 {
    crate::pipeline::twin::pending()
}

/// What became of each folder's programs and what it took so far, a line a
/// folder.
pub fn twins_said() -> Vec<String> {
    crate::pipeline::twin::summaries().iter().map(ToString::to_string).collect()
}

/// FAVELA (20/12): `LARP_BENCH_PRODUTO=1`: this opening is the player's benchmark
/// (`larp_hle::bench`). The input is the benchmark's alone, the card's clock runs, and nothing
/// of ours but the benchmark's panel is drawn. Read once.
pub fn product() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_BENCH_PRODUTO").is_ok_and(|v| v.trim() == "1"))
}

/// A window of ours closed before the title could be asked to end (the start screen's X while the
/// game's device is not made yet): the player's benchmark takes it as a cancel.
static CLOSED_EARLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn note_closed_early() {
    CLOSED_EARLY.store(true, std::sync::atomic::Ordering::Release);
}

/// Whether [`CLOSED_EARLY`] since it was last asked.
pub fn closed_early() -> bool {
    CLOSED_EARLY.swap(false, std::sync::atomic::Ordering::AcqRel)
}

/// Real frames presented since the recorder was armed, for the panel's rate.
static COUNTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// [`COUNTED`] as of now.
pub fn presented() -> u64 {
    COUNTED.load(Relaxed)
}

/// Generated frames shown for each real frame now.
pub fn generated_each() -> u32 {
    u32::from(generated_now())
}

/// What the layer knows of the card and of the picture, for the benchmark's result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub card: String,
    /// The card's vendor and device numbers.
    pub ids: [u32; 2],
    pub card_memory: u64,
    /// The swap chain's buffers, width and height (0: none presented yet).
    pub output: (u32, u32),
    /// The title's picture before the upscaler, if known.
    pub render: Option<(u32, u32)>,
    pub hdr: bool,
    pub rays: &'static str,
    pub upscaler: &'static str,
    pub reconstruction: bool,
    /// What generates frames now, if anything does.
    pub generator: Option<&'static str>,
    /// The sync interval of our presents.
    pub sync: u32,
    /// Host pipelines made in this opening (not taken from the cache).
    pub pipelines_made: u64,
}

/// [`Facts`] as of now; never makes the device.
pub fn facts() -> Facts {
    let mut f = Facts { output: crate::splash::output_now(), hdr: crate::hdr::hdr_active(), ..Facts::default() };
    if let Some((name, ids, memory)) = crate::host::host_if_made().and_then(|h| h.card()) {
        (f.card, f.ids, f.card_memory) = (name, ids, memory);
    }
    f.render = crate::dlss::render_now(f.output);
    f.rays = match crate::rt::mode() {
        crate::RtMode::Off => "off",
        crate::RtMode::Emulated => "emulated",
        crate::RtMode::RtCores => "on",
    };
    f.upscaler = crate::dlss::word_now();
    f.reconstruction = crate::rr::used_now();
    f.generator = if crate::slfg::live() {
        (crate::slfg::shown_per_frame() > 1).then_some("dlss")
    } else if crate::xefg::live() {
        (crate::xefg::shown_per_frame() > 1).then_some("xess")
    } else {
        crate::dlssfg::running().map(|g| match g {
            crate::dlssfg::Generator::Dlss => "dlss",
            crate::dlssfg::Generator::Fsr => "fsr",
        })
    };
    f.sync = crate::present::sync().unwrap_or(0);
    f.pipelines_made = crate::pipeline::host_counts()[0];
    f
}

/// What is in use now, for the benchmark's second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Use {
    /// The share of the last second the graphics queue had work of ours, in %.
    pub card: Option<f32>,
    /// The process's resident memory, bytes.
    pub memory: Option<u64>,
    /// The card's own memory: the process's use and its budget; and the PC's shared with it.
    pub video: Option<[u64; 3]>,
}

pub fn in_use() -> Use {
    Use {
        card: crate::overlay::perf::busy_now(),
        memory: Some(crate::host::private_resident()).filter(|&b| b != 0),
        video: crate::host::host_if_made().and_then(|h| h.video_memory_groups()).map(|g| [g[0][1], g[0][0], g[1][1]]),
    }
}

/// What limits the frame now (`cpu`, `gpu`, `misto`, `ritmo`, `shaders`, `vram`; none: not
/// known), at `fps` real frames a second, with title threads waiting for pipelines `waited` of the
/// time and the presents held at `pace` a second, if they are.
pub fn limited_by(fps: f64, waited: f64, pace: Option<f64>) -> Option<&'static str> {
    crate::overlay::perf::limit_now(fps as f32, waited as f32, pace.map(|p| p as f32))
}

/// Microseconds title threads waited for pipelines not made yet, since the start.
pub fn waited_us() -> u64 {
    crate::pipeline::title_wait_us()
}

/// Generated frames shown for each real one now: Streamline's or XeSS-FG's
/// as they last reported it, else larp's own.
fn generated_now() -> u8 {
    let shown = if crate::slfg::live() {
        crate::slfg::shown_per_frame().saturating_sub(1)
    } else if crate::xefg::live() {
        crate::xefg::shown_per_frame().saturating_sub(1)
    } else {
        crate::dlssfg::generated_each()
    };
    shown.min(u32::from(u8::MAX)) as u8
}

/// A real frame was presented at `now`, `interval_us` after the one before
/// (none for the first of the run): recorded inside a scene, else nothing.
pub(crate) fn frame(now: Instant, interval_us: Option<u32>) {
    if SCENE.load(Relaxed) == 0 {
        // (Armed: the runner asks when the title last presented, [`since_present`].)
        if CAPACITY.load(Relaxed) != 0 {
            COUNTED.fetch_add(1, Relaxed);
            LAST_PRESENT_US.store(us_of(now).max(1), Relaxed);
            LAST_DRAWN.store(crate::draw::drawn(), Relaxed);
        }
        return;
    }
    LAST_PRESENT_US.store(us_of(now).max(1), Relaxed);
    COUNTED.fetch_add(1, Relaxed);
    let drawn = crate::draw::drawn();
    let draws = drawn.saturating_sub(LAST_DRAWN.swap(drawn, Relaxed)).min(u64::from(u32::MAX)) as u32;
    let Some(interval_us) = interval_us else { return };
    let pipelines = crate::pipeline::making().min(u64::from(u32::MAX)) as u32;
    let mut flags = FLAGS.load(Relaxed);
    if pipelines > 0 {
        flags |= PIPELINES;
    }
    let ab = crate::alternate::frame(us_of(now), interval_us);
    let number = crate::frame::current();
    let record = Frame { t_us: us_of(now), interval_us, generated: generated_now(), flags, pipelines, draws, number, ab };
    match FRAMES.try_lock() {
        Ok(mut f) if f.len() < f.capacity() => f.push(record),
        Ok(_) => {
            if OVERFLOW.fetch_add(1, Relaxed) == 0 && !SAID.swap(true, Relaxed) {
                tracing::warn!(target: "larp_gpu::host", "bench: the frame record is full; later frames are counted as lost");
            }
        }
        // (The lock is held by the runner only in [`end_scene`], which takes
        // the scene away first: a frame that meets it there is past the
        // scene's end, not one lost from it. Counting it would spoil a good
        // scene for a frame presented at its last microsecond.)
        Err(_) if SCENE.load(SeqCst) == 0 => {}
        Err(_) => {
            MISSED.fetch_add(1, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_kept_only_inside_a_scene_and_handed_over_at_its_end() {
        let _one = crate::alternate::ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        arm(4);
        let t = Instant::now();
        frame(t, Some(1000));
        assert!(!recording());
        // (Armed: when the title last presented is kept, scene or not.)
        assert!(since_present().is_some_and(|d| d < std::time::Duration::from_secs(5)));
        let begin = begin_scene(3);
        assert!(recording());
        set_flags(FOCUS_LOST | PIPELINES);
        frame(t, Some(33_000));
        frame(t, None);
        set_flags(0);
        frame(t, Some(34_000));
        let r = end_scene();
        assert!(!recording());
        assert_eq!(r.begin_us, begin);
        assert!(r.end_us >= begin);
        assert_eq!(r.frames.len(), 2);
        assert_eq!(r.frames[0].interval_us, 33_000);
        // (The runner's pipeline bit is not taken: the frame says it itself.)
        assert_eq!(r.frames[0].flags & FOCUS_LOST, FOCUS_LOST);
        assert_eq!(r.frames[1].flags & FOCUS_LOST, 0);
        // Past the room armed, frames are counted, never reallocated.
        begin_scene(4);
        for _ in 0..10 {
            frame(t, Some(1));
        }
        let r = end_scene();
        assert!(r.frames.len() >= 4 && r.frames.len() < 10);
        assert_eq!(r.frames.len() as u32 + r.overflow, 10);
        frame(t, Some(1));
        assert!(end_scene().frames.is_empty());
    }

    fn made(opened_us: u64, closed_us: u64, blocks: [u32; 2], sent_us: u64) -> Recording {
        Recording { opened_us, closed_us, blocks, sent_us }
    }

    /// A frame's lists add up: the card's time by queue, the graphics queue's
    /// span, and the recording from the first list opened to the last sent.
    #[test]
    fn a_frames_lists_add_up() {
        let mut w = Adding::default();
        assert_eq!(w.told([10_000_000; 2]), Work::default());
        w.ran(crate::queues::GRAPHICS, 5_000, 25_000);
        w.ran(crate::queues::GRAPHICS, 1_000, 3_000);
        w.ran(crate::queues::COMPUTE, 0, 40_000);
        // (Of the layer's own: no recording of the title's.)
        assert_eq!(w.told([10_000_000; 2]).blocks, [0; 2]);
        w.recorded(made(500, 900, [2, 2], 1_000));
        w.recorded(made(400, 800, [1, 2], 950));
        let told = Work {
            card_us: [2_200, 4_000],
            span_us: 2_400,
            lists: 3,
            blocks: [1, 2],
            opened_us: 400,
            closed_us: 900,
            sent_us: 1_000,
        };
        assert_eq!(w.told([10_000_000; 2]), told);
        // A clock that was not read: no time of the card's, and the rest.
        assert_eq!(w.told([0; 2]), Work { card_us: [0; 2], span_us: 0, ..told });
    }

    #[test]
    fn work_is_kept_only_for_a_scene_that_alternates() {
        let _one = crate::alternate::ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        let plan = crate::alternate::parse("LARP_BUILD_READS_DIRECT").unwrap();
        for armed in [None, Some(plan)] {
            crate::alternate::arm(crate::alternate::Pace::USUAL, 7, armed);
            begin_scene(1);
            assert_eq!(working(), armed.is_some());
            list_ran(9, crate::queues::GRAPHICS, 1, 5);
            list_ran(0, crate::queues::GRAPHICS, 1, 5);
            list_recorded(9, made(1, 2, [1, 1], 3));
            end_scene();
            // (The last lists land behind the last present.)
            list_ran(10, crate::queues::COMPUTE, 1, 5);
            let work = take_work();
            assert!(!working());
            let mut of: Vec<u64> = work.keys().copied().collect();
            of.sort_unstable();
            assert_eq!(of, if armed.is_some() { vec![9, 10] } else { vec![] });
            if armed.is_some() {
                assert_eq!((work[&9].lists, work[&9].blocks, work[&9].sent_us), (1, [1, 1], 3));
            }
            list_ran(11, crate::queues::GRAPHICS, 1, 5);
            assert!(take_work().is_empty());
        }
        crate::alternate::arm(crate::alternate::Pace::USUAL, 7, None);
    }
}
