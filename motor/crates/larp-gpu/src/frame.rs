//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::{Mutex, MutexGuard};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

mod framepace;

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// The flip event: the title's submit thread blocks on it before each present.
const FLIP: u32 = 2;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// The clock's interval in microseconds (0 before the first is set or
/// ticked), kept beside [`CLOCK`] for the performance panel's `Limit` row
/// ([`cap_fps`]) without its lock. (Porte de Androtim/MiniXS 49aed73,
/// PR #502, GPL-3.0-or-later.)
static INTERVAL_US: AtomicU64 = AtomicU64::new(0);
/// When the last frame began, for even pacing ([`even_pacing`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// `LARP_EVEN_PACING=1`: frames begin at least one interval apart, never
/// sooner to catch up (see [`wait`]). Off unless set. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_EVEN_PACING").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("frame pacing: even (a frame begins at least one interval after the last, never sooner to catch up)");
        }
        on
    })
}

/// The controller of the held flips and the title's interval it learned under
/// (`LARP_FRAME_PACING`, [`framepace`]; `None` until a flip is held, and again
/// while frame generation is asked for where that steps it aside).
static HELD: Mutex<Option<Held>> = Mutex::new(None);

struct Held {
    title_us: u64,
    pacer: framepace::Pacer,
}

/// A blocking flip under the controller: released at `until`, `extra` past the
/// title's own wait.
struct Paced {
    held: MutexGuard<'static, Option<Held>>,
    until: Instant,
    extra: Duration,
}

/// How far a wait of `wait` is held past its end for the controller's `hold`
/// (from the wait's start), never past the time the title gave it.
fn hold_past(hold: Option<Duration>, wait: Duration, limit: Duration) -> Duration {
    hold.unwrap_or_default().min(limit).saturating_sub(wait)
}

/// The blocking flip that ends in `wait`, under the controller; `None` where
/// it is off, steps aside for frame generation, or another thread is in it
/// (never waited for). Adapted from skuza-oss/vodka 0.9.0's `frame::wait`
/// (e71f45a; GPL-3.0-or-later).
fn paced(wait: Duration, limit: Duration) -> Option<Paced> {
    let mode = framepace::mode();
    if mode == framepace::Mode::Off {
        return None;
    }
    let mut held = HELD.try_lock().ok()?;
    if !mode.holds(crate::dlssfg::asked_any() || crate::xefg::live()) {
        *held = None;
        return None;
    }
    let title_us = interval_us();
    let now = Instant::now();
    if held.as_ref().is_none_or(|h| h.title_us != title_us) {
        *held = Some(Held { title_us, pacer: framepace::Pacer::default() });
    }
    let pacer = &mut held.as_mut()?.pacer;
    let extra = hold_past(pacer.arrived(now, title_us as u32), wait, limit);
    pacer.added(extra);
    Some(Paced { until: now + wait + extra, held, extra })
}

/// How much of a held flip's wait is spun: Windows wakes a sleep late by up
/// to about this (VODKA's margin).
const SPIN: Duration = Duration::from_micros(1500);

fn sleep_until(until: Instant) {
    let left = until.saturating_duration_since(Instant::now());
    if left > SPIN {
        std::thread::sleep(left - SPIN);
    }
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

/// `LARP_VSYNC_DIVISOR=1` (off by default, read once): `crate::host`'s
/// `vblanks`. Not with `LARP_FRAME_PACING`, whose controller times the same
/// flips.
pub(crate) fn vsync_divisor() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_VSYNC_DIVISOR") && framepace::mode() == framepace::Mode::Off;
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "presents: LARP_VSYNC_DIVISOR=1: with VSync, a cap that divides the screen's rate is held for whole refreshes"
            );
        }
        on
    })
}

/// The flips' own period while presents are held for whole refreshes, in
/// nanoseconds; 0: the clock's. A thousandth shorter than the refreshes, so
/// that the screen and not this clock says when a frame ends. The title's
/// interval ([`interval_us`]) stays as it is.
static FLIP_HOLD_NS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn hold_to_vblanks(hold: Option<Duration>) {
    FLIP_HOLD_NS.store(hold.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)), Ordering::Relaxed);
}

/// The flips' clock from their first hold on; none before it and after a
/// new interval, where the flips tick on [`CLOCK`]. Taken after [`CLOCK`].
static FLIPS: Mutex<Option<Clock>> = Mutex::new(None);

/// `flips` ticking at `base`'s interval or, held, at the shorter of it and
/// `hold_ns`; the time of the tick `last` stays where it was, so that a
/// session's ticks are never counted again at another period.
fn flip_clock(flips: Option<Clock>, base: &Clock, last: u64, hold_ns: u64) -> Option<Clock> {
    if flips.is_none() && hold_ns == 0 {
        return None;
    }
    let period = if hold_ns == 0 { base.interval } else { base.interval.min(Duration::from_nanos(hold_ns)) };
    let mut c = flips.unwrap_or(Clock { start: base.start, interval: base.interval, first: base.first });
    if c.interval != period {
        if let Ok(ticks) = u32::try_from(last.saturating_sub(c.first))
            && let Some(at) = c.interval.checked_mul(ticks).and_then(|span| c.start.checked_add(span))
        {
            c.start = at;
            c.first = c.first.max(last);
        }
        c.interval = period;
    }
    Some(c)
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    tracing::info!(?interval, "frame interval: asked by the title");
    // A new interval starts from now, after the last tick handed out.
    let first = LAST
        .iter()
        .map(|t| t.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    let mut guard = clock();
    *FLIPS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    INTERVAL_US.store(interval.as_micros().max(1) as u64, Ordering::Relaxed);
    *guard = Some(Clock {
        start: Instant::now(),
        interval,
        first,
    });
    S_OK
}

fn interval_us_to_fps(us: u64) -> Option<f32> {
    (us > 0).then(|| 1_000_000.0 / us as f32)
}

/// The rate the clock ticks at, frames per second (`None` before the title
/// set an interval or waited for a tick): the most the title's frames can
/// begin at.
pub(crate) fn cap_fps() -> Option<f32> {
    interval_us_to_fps(INTERVAL_US.load(Ordering::Relaxed))
}

/// The clock's interval now (a sixtieth before the title set one).
fn clock_interval() -> Duration {
    clock().as_ref().map_or(SIXTIETH, |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// The interval the title runs at, in microseconds (0 before the clock
/// has one).
pub(crate) fn interval_us() -> u64 {
    INTERVAL_US.load(Ordering::Relaxed)
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| {
        INTERVAL_US.store(SIXTIETH.as_micros() as u64, Ordering::Relaxed);
        Clock {
            start: Instant::now(),
            interval: SIXTIETH,
            first: 0,
        }
    });
    let mut flips = None;
    if kind == FLIP && vsync_divisor() {
        // (A generator's own presents never come by the present that would end the hold.)
        let generating = crate::dlssfg::asked_any() || crate::xefg::live() || crate::slfg::live();
        let hold_ns = if generating { 0 } else { FLIP_HOLD_NS.load(Ordering::Relaxed) };
        let mut held = FLIPS.lock().unwrap_or_else(|e| e.into_inner());
        *held = flip_clock(held.take(), c, last(kind).load(Ordering::Relaxed), hold_ns);
        flips = Some(held);
    }
    let c: &Clock = match flips.as_deref() {
        Some(Some(held)) => held,
        _ => c,
    };
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
    )
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < clock_interval() {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    let even = origin && even_pacing() && limit >= clock_interval();
    if even {
        // Even pacing (`LARP_EVEN_PACING=1`): a frame begins one interval after the last one
        // began, or at once if it is late, but never sooner. On the grid a late frame is
        // followed by one begun at once to catch up (presents 14 ms apart after 45 ms ones at a
        // 33 ms cap), which frame generation shows as a judder.
        let begun = *LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        wait = begun.map_or(Duration::ZERO, |b| (b + clock_interval()).saturating_duration_since(now));
    } else if limit >= wait
        && tick > last(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    // (Only a blocking flip that ends in time is held, `LARP_FRAME_PACING`.)
    let mut held = if kind == FLIP && limit >= clock_interval() && wait <= limit { paced(wait, limit) } else { None };
    let extra = held.as_ref().map_or(Duration::ZERO, |h| h.extra);
    crate::framewaits::slept((wait.min(limit) + extra).as_micros() as u64);
    let hr = if wait > limit {
        std::thread::sleep(limit);
        TIMEOUT
    } else {
        if let Some(Paced { held, until, extra }) = &mut held {
            if !extra.is_zero() {
                crate::reflex::submit_end_before_pace();
            }
            sleep_until(*until);
            if let Some(h) = held.as_mut() {
                h.pacer.released(Instant::now());
            }
        } else {
            std::thread::sleep(wait);
        }
        last(kind).fetch_max(tick, Ordering::Relaxed);
        if even {
            // The begin kept on the even schedule when on time (the sleep's few hundred
            // microseconds over do not add up), moved to now when late.
            let now = Instant::now();
            let mut begun = LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            let target = begun.map_or(now, |b| b + clock_interval());
            *begun = Some(if now.saturating_duration_since(target) < Duration::from_millis(2) { target } else { now });
        }
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, (wait.min(limit) + extra).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::texjobs::frame();
        crate::uploadcard::frame();
        crate::copyback::hop::frame();
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod cap_tests {
    use super::{Clock, Duration, Instant, flip_clock, hold_past, interval_us_to_fps, sleep_until};

    #[test]
    fn a_hold_only_lengthens_the_wait_and_never_past_the_titles_time_out() {
        let ms = Duration::from_millis;
        assert_eq!(hold_past(None, ms(5), ms(100)), ms(0));
        assert_eq!(hold_past(Some(ms(3)), ms(5), ms(100)), ms(0));
        assert_eq!(hold_past(Some(ms(12)), ms(5), ms(100)), ms(7));
        assert_eq!(hold_past(Some(ms(40)), ms(5), ms(20)), ms(15));
    }

    #[test]
    fn a_held_flip_is_not_released_early() {
        let until = Instant::now() + Duration::from_millis(4);
        sleep_until(until);
        assert!(Instant::now() >= until);
        // One already past does not wait.
        let now = Instant::now();
        sleep_until(now - Duration::from_millis(1));
        assert!(now.elapsed() < Duration::from_millis(2));
    }

    #[test]
    fn a_hold_shortens_the_flips_alone_and_its_end_brings_no_wait() {
        let start = Instant::now();
        let cap = Duration::from_micros(33_333);
        let held = Duration::from_micros(33_300);
        let base = Clock { start, interval: cap, first: 7 };
        assert!(flip_clock(None, &base, 7, 0).is_none(), "no hold yet: the title's clock");
        let c = flip_clock(None, &base, 7, held.as_nanos() as u64).unwrap();
        assert_eq!((c.start, c.interval, c.first), (start, held, 7));
        // An hour of held frames, then the hold ends: the next tick is one interval after the last, not seconds.
        let last = 7 + 108_000;
        let c = flip_clock(Some(c), &base, last, 0).unwrap();
        assert_eq!((c.start, c.interval, c.first), (start + held * 108_000, cap, last));
        // The same period again changes nothing, and a hold longer than the cap is the cap.
        let c = flip_clock(Some(c), &base, last + 50, u64::MAX).unwrap();
        assert_eq!((c.start, c.interval, c.first), (start + held * 108_000, cap, last));
        assert_eq!(base.interval, cap);
    }

    #[test]
    fn interval_us_to_fps_maps_common_caps_and_zero() {
        assert_eq!(interval_us_to_fps(0), None);
        let fps_60 = interval_us_to_fps(16_667).unwrap();
        assert!((fps_60 - 60.0).abs() < 0.05);
        let fps_30 = interval_us_to_fps(33_333).unwrap();
        assert!((fps_30 - 30.0).abs() < 0.05);
    }
}
