//! The benchmark's recorder of frames, one record per real (engine's) frame the window shows,
//! taken where the renderer counts them (`render/frames.rs`, `shown`).
//!
//! The route runner ([`super`]) arms it, opens a scene with [`begin_scene`] and closes it with
//! [`end_scene`], which hands the frames over. Nothing is recorded outside a scene: with the
//! benchmark off a picture costs two relaxed loads more ([`frame`]); armed, it keeps when it was
//! ([`since_present`]).
//!
//! Each record keeps the real frame's time between pictures (microseconds), how many generated
//! ones were shown with it (a count, not a time of their own), the pipelines still wanted, the
//! runner's flags at that moment and the draws since the frame before.
//!
//! Taken over from the FAVELA engine that translates the title (`larp-gpu`, `bench`,
//! GPL-3.0-or-later). What it asks of this renderer is in `render/ferramenta.rs`.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub(crate) use crate::render::ferramenta::{facts, in_use, limited_by, waited_us};
use crate::render::ferramenta;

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
static BEGIN_US: AtomicU64 = AtomicU64::new(0);
static FRAMES: Mutex<Vec<Frame>> = Mutex::new(Vec::new());
static SAID: AtomicBool = AtomicBool::new(false);
/// When the last real frame was presented once armed ([`now_us`]; 0: none).
static LAST_PRESENT_US: AtomicU64 = AtomicU64::new(0);

/// The draws' count at the last real frame presented once armed .
static LAST_DRAWN: AtomicU64 = AtomicU64::new(0);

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
    SCENE.store(id.max(1), Relaxed);
    t
}

/// The scene ends now: its frames, handed over (the room for the next one
/// is taken here, between scenes).
pub fn end_scene() -> Recorded {
    // (Before the lock: [`frame`] reads it when the lock is taken.)
    SCENE.swap(0, SeqCst);
    let end_us = now_us();
    let room = CAPACITY.load(Relaxed);
    let mut f = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    let frames = std::mem::replace(&mut *f, Vec::with_capacity(room));
    Recorded {
        frames,
        begin_us: BEGIN_US.load(Relaxed),
        end_us,
        overflow: OVERFLOW.load(Relaxed),
        missed: MISSED.load(Relaxed),
    }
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
    ferramenta::pipelines_wanted()
}

/// FAVELA (20/12): `LARP_BENCH_PRODUTO=1`: this opening is the player's benchmark
/// ([`super`]). The input is the benchmark's alone, the card's clock runs, and nothing
/// of ours but the benchmark's panel is drawn. Read once.
pub fn product() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_BENCH_PRODUTO").is_ok_and(|v| v.trim() == "1"))
}

/// The window closed before the title could be asked to end: the player's benchmark takes it as a cancel.
static CLOSED_EARLY: AtomicBool = AtomicBool::new(false);

/// Whether [`CLOSED_EARLY`] since it was last asked.
pub fn closed_early() -> bool {
    CLOSED_EARLY.swap(false, std::sync::atomic::Ordering::AcqRel)
}

/// Real frames presented since the recorder was armed, for the panel's rate.
static COUNTED: AtomicU64 = AtomicU64::new(0);

/// [`COUNTED`] as of now.
pub fn presented() -> u64 {
    COUNTED.load(Relaxed)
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

/// A real frame was presented at `now`, `interval_us` after the one before
/// (none for the first of the run): recorded inside a scene, else nothing.
pub(crate) fn frame(now: Instant, interval_us: Option<u32>) {
    if SCENE.load(Relaxed) == 0 {
        // (Armed: the runner asks when the title last presented, [`since_present`].)
        if CAPACITY.load(Relaxed) != 0 {
            COUNTED.fetch_add(1, Relaxed);
            LAST_PRESENT_US.store(us_of(now).max(1), Relaxed);
            LAST_DRAWN.store(ferramenta::draws(), Relaxed);
        }
        return;
    }
    LAST_PRESENT_US.store(us_of(now).max(1), Relaxed);
    COUNTED.fetch_add(1, Relaxed);
    let drawn = ferramenta::draws();
    let draws = drawn.saturating_sub(LAST_DRAWN.swap(drawn, Relaxed)).min(u64::from(u32::MAX)) as u32;
    let Some(interval_us) = interval_us else { return };
    let pipelines = ferramenta::pipelines_wanted().min(u64::from(u32::MAX)) as u32;
    let mut flags = FLAGS.load(Relaxed);
    if pipelines > 0 {
        flags |= PIPELINES;
    }
    let record = Frame { t_us: us_of(now), interval_us, generated: ferramenta::generated_now(), flags, pipelines, draws };
    match FRAMES.try_lock() {
        Ok(mut f) if f.len() < f.capacity() => f.push(record),
        Ok(_) => {
            if OVERFLOW.fetch_add(1, Relaxed) == 0 && !SAID.swap(true, Relaxed) {
                tracing::warn!("bench: the frame record is full; later frames are counted as lost");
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

}
