//! Reflex (NVIDIA's low latency mode): the driver holds the title's update
//! thread at the start of a game tick until the card can take the frame that
//! tick makes, so the frame's input is read as late as it can be and no
//! frame waits in the queue behind another.
//!
//! The driver needs two things from an application: a call in which it may
//! sleep, just before a frame's simulation reads its input, and markers that
//! say where a frame's simulation, its submission and its present begin and
//! end, each with the frame's number. The title has neither (a console has
//! no such driver), so the layer gives both from what it knows of the
//! title's frame:
//!
//! - The sleep and the simulation's markers stand around the title's
//!   in-game tick (`larp_game::hooks::Hooks::ingame_tick`), on its update
//!   thread: the tick runs the job graph that reads the pads, updates the
//!   game, then waits for the render thread and builds the frame's draws.
//! - The submission begins where the title's submit thread begins a frame
//!   (the origin event, [`crate::frame`]) and ends at its present; the
//!   present's markers stand around the layer's present of it. With frame
//!   generation that is where the frame is handed over: the driver puts the
//!   number on the swap chain's next present, whichever picture that shows.
//!
//! A frame's number is given at its tick and has to stand on its present,
//! which another thread makes a tick or two later. It goes there with the
//! frame, by the three places where the title hands a frame on:
//!
//! - The update thread flips the frame heaps once in the tick, when the
//!   render thread has finished the frame before and before it is let into
//!   this one ([`frame_built`]): the tick's number waits there for the
//!   render thread. A number still waiting from an earlier flip is of a
//!   frame the render thread never began.
//! - The render thread begins a frame by posting its token item to the
//!   submit thread ([`frame_posted`], `Hooks::post_frame_token`): the
//!   number joins a queue in the items' order, or with no number waiting
//!   (a frame no tick built: the loading screen) a new one does.
//! - The submit thread runs that item as the origin event and takes the
//!   queue's oldest number; the present that follows carries it.
//!
//! A tick that builds no frame (a change of the game's state) marks a
//! simulation whose number no present takes.
//!
//! The calls are NVAPI's (`nvapi64.dll`): the driver's own on Windows, and
//! under Proton dxvk-nvapi's, which hands them to vkd3d-proton's low latency
//! device (`VK_NV_low_latency2`). dxvk-nvapi numbers the frames anew in the
//! order it first sees each; vkd3d-proton takes the number 0 as none,
//! expects the presents' numbers to rise, and gives each submission the
//! lowest number of a simulation start above the last present's end. Numbers
//! from one counter, first marked at their ticks and presented in the ticks'
//! order, meet all of it; where frames of ticks and frames of none mix (into
//! and out of the loading screen) a present can come out of order, and
//! vkd3d-proton then leaves it without a number.
//!
//! The mode is asked for ([`set`]: off, on, or on with boost, which also
//! holds the card at its highest clock whatever the load) by the layer's
//! settings, at the start and from its menu while the title runs. What is
//! asked for is given to the driver by the title's thread that next comes
//! to a tick, an origin event or a present, so NVAPI is first called where
//! the host device is sure to be there, and is not loaded at all while the
//! mode stays off.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::core::Interface;

/// NVAPI's functions, by their numbers for `nvapi_QueryInterface`.
const INITIALIZE: u32 = 0x0150_E828;
const SET_SLEEP_MODE: u32 = 0xAC1C_A9E0;
const SLEEP: u32 = 0x852C_D1D2;
const SET_LATENCY_MARKER: u32 = 0xD998_4C05;

/// `NV_SET_SLEEP_MODE_PARAMS_V1`.
#[repr(C)]
struct SleepMode {
    version: u32,
    low_latency: u8,
    boost: u8,
    /// The shortest frame the driver's sleep allows, 0 for no limit.
    minimum_interval_us: u32,
    use_markers: u8,
    use_min_queue_time: u8,
    reserved: [u8; 30],
}

/// `NV_LATENCY_MARKER_PARAMS_V1`.
#[repr(C)]
struct Marker {
    version: u32,
    frame: u64,
    kind: u32,
    reserved0: u64,
    reserved: [u8; 56],
}

const _: () = assert!(size_of::<SleepMode>() == 44 && size_of::<Marker>() == 88);

/// A structure's version word: its size, and version 1 above it.
const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

/// `NV_LATENCY_MARKER_TYPE`.
#[derive(Clone, Copy)]
#[repr(u32)]
enum Kind {
    SimulationStart = 0,
    SimulationEnd = 1,
    SubmitStart = 2,
    SubmitEnd = 3,
    PresentStart = 4,
    PresentEnd = 5,
}

struct Api {
    /// Through Streamline (`crate::slfg`, whose frame generation needs its
    /// Reflex): the NVAPI fields are not used. (Ported from larpcity/larp
    /// d5b8b74784, GPL-3.0-or-later.)
    streamline: bool,
    /// The host device (it lives as long as the process), as NVAPI takes it.
    device: usize,
    /// Through Streamline: whether `set_sleep_mode` is NVAPI's all the same
    /// ([`min_queue`]).
    own_mode: bool,
    set_sleep_mode: unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
    sleep: unsafe extern "C" fn(*mut c_void) -> i32,
    marker: unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32,
}

/// What the driver's low latency mode is asked to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    On = 1,
    /// On, and the card held at its highest clock.
    Boost = 2,
}

/// NVAPI's calls, or why there are none; looked for when the mode is first
/// asked to be on.
static API: OnceLock<Result<Api, String>> = OnceLock::new();
/// The mode asked for, the one last given to the driver (`NONE` before the
/// first), and whether the driver has the mode on.
static WANTED: AtomicU8 = AtomicU8::new(Mode::On as u8);
static GIVEN: AtomicU8 = AtomicU8::new(NONE);
static ACTIVE: AtomicBool = AtomicBool::new(false);
const NONE: u8 = u8::MAX;
/// FAVELA (30/12): beside a mode that is on: how long a tick waits is our own reckoning ([`crate::reflexlead`], `LARP_PARALLEL_COMPUTE`).
const OURS: u8 = 4;
/// Behind Streamline the driver was told to hold nobody, and does ([`holds_nobody`]).
static HOLDS_NOBODY: AtomicBool = AtomicBool::new(false);

/// Whether ticks wait by our own reckoning now.
pub(crate) fn ours() -> bool {
    ACTIVE.load(Relaxed) && leads(GIVEN.load(Relaxed), API.get().is_some_and(|a| a.as_ref().is_ok_and(|a| a.streamline)), HOLDS_NOBODY.load(Relaxed))
}

/// The same, for a mode that is on. Behind Streamline only once the driver there holds nobody: else a tick would wait twice.
fn leads(given: u8, streamline: bool, holds_nobody: bool) -> bool {
    given != NONE && given & OURS != 0 && (!streamline || holds_nobody)
}

/// `mode`, with who sees to the wait: ours where it is on and `lead` says so.
fn waited(mode: u8, lead: bool) -> u8 {
    if lead && mode != Mode::Off as u8 { mode | OURS } else { mode }
}

/// The frame limit asked for, read once.
pub(crate) fn frame_limit_us_once() -> u32 {
    frame_limit()
}

/// Asks for `mode`, from any thread at any time.
pub fn set(mode: Mode) {
    WANTED.store(mode as u8, Relaxed);
}

/// Whether the mode is asked to be on (for [`crate::antilag`]'s choice).
pub(crate) fn asked() -> bool {
    WANTED.load(Relaxed) != Mode::Off as u8
}

/// The mode to give the driver: the one asked for, or off while AMD's
/// Anti-Lag 2 is asked for too and runs in its place (on an AMD card:
/// [`crate::antilag::choose`]). The two never run together.
fn wanted() -> u8 {
    let mut wanted = WANTED.load(Relaxed);
    // FAVELA: at least on while Streamline generates frames, which needs
    // Reflex (larpcity/larp d5b8b74784 `wanted_now`); never in a run
    // without Streamline (`crate::slfg::live`).
    if wanted == Mode::Off as u8 && crate::slfg::live() && crate::dlssfg::asked_any() {
        wanted = Mode::On as u8;
    }
    // FAVELA (14/12): off while XeSS-FG's swap chain presents: XeLL takes
    // its place (`crate::antilag::latency_with_xefg`).
    if crate::xefg::live() {
        return Mode::Off as u8;
    }
    if wanted != Mode::Off as u8 && crate::antilag::reflex_gives_way() {
        return Mode::Off as u8;
    }
    waited(wanted, crate::parallelpair::on() && crate::host::lead_watched())
}

/// For the settings menu: how the mode stands now.
pub fn status() -> String {
    if asked() && crate::antilag::reflex_gives_way() {
        return larp_core::i18n::text("status.reflex_gives_way").to_owned();
    }
    if asked() && crate::xefg::live() {
        return larp_core::i18n::text("status.latency_gives_way_xell").to_owned();
    }
    let wanted = wanted();
    if GIVEN.load(Relaxed) != wanted {
        return larp_core::i18n::text("status.reflex_next_frame").to_owned();
    }
    match API.get() {
        Some(Err(why)) if wanted != Mode::Off as u8 => larp_core::i18n::format("status.not_there", &[why]),
        _ if wanted != Mode::Off as u8 && !ACTIVE.load(Relaxed) => {
            larp_core::i18n::text("status.reflex_refused").to_owned()
        }
        _ => String::new(),
    }
}

/// The calls while the mode is on. A change of what is asked for is given
/// to the driver first.
fn api() -> Option<&'static Api> {
    let wanted = wanted();
    if GIVEN.load(Relaxed) != wanted {
        give(wanted);
    }
    if ACTIVE.load(Relaxed) { API.get()?.as_ref().ok() } else { None }
}

/// FAVELA (20/12): whether the driver may use our markers to choose its sleep
/// when Reflex goes through Streamline (`LARP_REFLEX_MARKERS_OPTIMIZE=1`; off
/// unless set, read once). NVAPI's own way here has always had it
/// (`SleepMode::use_markers`); Streamline's options leave it off, NVIDIA's
/// advice for most titles.
pub(crate) fn markers_optimize() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_REFLEX_MARKERS_OPTIMIZE");
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_REFLEX_MARKERS_OPTIMIZE=1: Streamline's Reflex may use our markers to choose the driver's sleep (useMarkersToOptimize)");
        }
        on
    })
}

/// FAVELA: whether the driver is asked to keep some work queued for the card
/// (`NV_SET_SLEEP_MODE_PARAMS::bUseMinQueueTime`, `LARP_REFLEX_MIN_QUEUE=1`;
/// off unless set, read once): a shorter sleep where the card would stand
/// empty within the frame, for a little more latency. Taken back for the run
/// where the driver refuses it. The field is NVAPI's public one; that a busy
/// scene gains by it is larp-more-better's finding, not measured here.
fn min_queue() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_REFLEX_MIN_QUEUE")) && !MIN_QUEUE_REFUSED.load(Relaxed)
}
static MIN_QUEUE_REFUSED: AtomicBool = AtomicBool::new(false);

/// Gives `mode` by `set` (NVAPI's status, 0 for taken); refused with the
/// minimum queue time asked for, again without it. The last status, and
/// whether the minimum queue time was taken.
fn set_with_queue(mode: &mut SleepMode, mut set: impl FnMut(&mut SleepMode) -> i32) -> (i32, bool) {
    let status = set(mode);
    if status == 0 || mode.use_min_queue_time == 0 {
        return (status, status == 0 && mode.use_min_queue_time != 0);
    }
    mode.use_min_queue_time = 0;
    (set(mode), false)
}

/// Streamline gave the driver a mode of its own (its frame generation was
/// changed): ours is given again before the next tick, where it holds what
/// Streamline's options have no word for.
pub(crate) fn mode_changed() {
    if min_queue() || crate::parallelpair::is_placed() {
        GIVEN.store(NONE, Relaxed);
    }
}

/// FAVELA (20/12): with Streamline, the submission's end and the present's
/// markers stand at the swap chain's `Present` itself
/// (`LARP_REFLEX_PRESENT_MARKS=1`; off unless set, read once), not around the
/// layer's whole present, whose copy into the back buffer goes to the card
/// after the first two.
fn marks_at_call() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_REFLEX_PRESENT_MARKS");
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_REFLEX_PRESENT_MARKS=1: with Streamline, Reflex's markers of the submission's end and of the present stand at the swap chain's Present");
        }
        on
    })
}

/// FAVELA (15/12, for 0.6.18): the frame limit the launcher asks for
/// (`LARP_REFLEX_LIMIT_US`: the shortest frame, in microseconds; the old
/// engine's `VICTORY_REFLEX_LIMIT_US` under this engine's name). Unset, 0
/// or a word that is not a number: no limit, as every build before. Read
/// at every give: the limit is part of the mode given to the driver (and
/// of Streamline's options, `crate::slfg::reflex_set`).
pub(crate) fn frame_limit_us() -> u32 {
    frame_limit_us_of(std::env::var("LARP_REFLEX_LIMIT_US").ok().as_deref())
}

fn frame_limit_us_of(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{AUTO, Asked, AtomicU64, LANDS_WITHIN, Lives, Mode, NONE, Pacer, Place, Relaxed, SleepMode, Sleeper, first_end, frame_limit_left, frame_limit_us_of, leads, limit_in_force, limit_uncut, limit_us, set_with_queue, sleep_most_of, version, waited};
    use crate::reflexpace::{Said, Seen};
    use std::time::{Duration, Instant};

    /// The mode as it is given, by a driver that refuses the minimum queue
    /// time, everything or nothing.
    #[test]
    fn a_refused_minimum_queue_time_is_given_again_without_it() {
        let give = |asked: u8, refuses: fn(&SleepMode) -> bool| {
            let mut mode = SleepMode {
                version: version::<SleepMode>(),
                low_latency: 1,
                boost: 0,
                minimum_interval_us: 0,
                use_markers: 1,
                use_min_queue_time: asked,
                reserved: [0; 30],
            };
            let mut given = Vec::new();
            let end = set_with_queue(&mut mode, |m| {
                given.push(m.use_min_queue_time);
                if refuses(m) { -5 } else { 0 }
            });
            (end, given)
        };
        assert_eq!(give(0, |_| false), ((0, false), vec![0]));
        assert_eq!(give(0, |_| true), ((-5, false), vec![0]));
        assert_eq!(give(1, |_| false), ((0, true), vec![1]));
        assert_eq!(give(1, |m| m.use_min_queue_time != 0), ((0, false), vec![1, 0]));
        assert_eq!(give(1, |_| true), ((-5, false), vec![1, 0]));
    }

    #[test]
    fn a_submission_ended_before_a_hold_is_not_ended_again() {
        let ended = AtomicU64::new(7);
        assert!(!first_end(&ended, 7));
        // Over then: the next frames end at their present.
        assert!(first_end(&ended, 8));
        // One whose present never came does not keep the next from its end.
        ended.store(9, Relaxed);
        assert!(first_end(&ended, 10));
        assert!(first_end(&ended, 0));
    }

    #[test]
    fn the_settings_limit_is_milliseconds_or_what_was_chosen() {
        assert_eq!(limit_us(0, 15_000), None);
        assert_eq!(limit_us(15, 0), Some(15_000));
        assert_eq!(limit_us(AUTO, 0), None);
        assert_eq!(limit_us(AUTO, 23_000), Some(23_000));
    }

    /// The driver paces the frame limit with the same sleep: cut, the limit
    /// would not hold.
    #[test]
    fn the_settings_limit_gives_way_to_a_frame_limit() {
        for limit in [0, 15, AUTO] {
            assert_eq!(limit_in_force(limit, 0), limit);
            assert_eq!(limit_in_force(limit, 33_333), 0);
        }
    }

    /// Not with `LARP_REFLEX_LIMIT_CUT`, which stands the frame limit itself,
    /// but with frame generation the driver paces the presents by it.
    #[test]
    fn a_frame_limit_takes_the_sleeps_limits_unless_it_is_kept_here() {
        assert_eq!(limit_uncut(33_333, false, false), 33_333);
        assert_eq!(limit_uncut(33_333, false, true), 33_333);
        assert_eq!(limit_uncut(33_333, true, false), 0);
        assert_eq!(limit_uncut(33_333, true, true), 33_333);
        assert_eq!(limit_in_force(15, limit_uncut(33_333, true, false)), 15);
        assert_eq!(limit_in_force(15, limit_uncut(33_333, true, true)), 0);
    }

    /// Frames shorter than the limit stand it whole and begin on its steps,
    /// their wake-ups' lateness not added up; one that is late begins at once
    /// and the next stands the limit from there.
    #[test]
    fn a_frame_limit_is_kept_behind_a_sleep_that_was_cut() {
        let limit = Duration::from_micros(16_667);
        let start = Instant::now();
        assert_eq!(frame_limit_left(None, limit, start), (Duration::ZERO, start));
        let mut began = Some(start);
        for n in 1..=120_u32 {
            // 9 ms of work and a sleep that woke 0.4 ms late.
            let came = start + limit * (n - 1) + Duration::from_micros(9_400);
            let (left, begins) = frame_limit_left(began, limit, came);
            assert_eq!((left, begins), (Duration::from_micros(7_267), start + limit * n), "{n}");
            began = Some(begins);
        }
        let on_time = start + limit * 121 + Duration::from_micros(700);
        assert_eq!(frame_limit_left(began, limit, on_time), (Duration::ZERO, start + limit * 121));
        let late = start + limit * 121 + Duration::from_millis(12);
        assert_eq!(frame_limit_left(began, limit, late), (Duration::ZERO, late));
        assert_eq!(frame_limit_left(Some(late), limit, late + Duration::from_millis(5)), (Duration::from_micros(11_667), late + limit));
    }

    #[test]
    fn the_longest_sleep_is_its_microseconds() {
        assert_eq!(sleep_most_of(None), None);
        assert_eq!(sleep_most_of(Some("")), None);
        assert_eq!(sleep_most_of(Some("soon")), None);
        assert_eq!(sleep_most_of(Some("0")), Some(0));
        assert_eq!(sleep_most_of(Some(" 4000 ")), Some(4000));
    }

    #[test]
    fn behind_streamline_the_wait_is_ours_only_once_the_driver_holds_nobody() {
        let on = waited(Mode::On as u8, true);
        assert!(leads(on, false, false) && leads(on, false, true));
        assert!(!leads(on, true, false) && leads(on, true, true));
        assert!(leads(waited(Mode::Boost as u8, true), false, false));
        // Off, the driver's own, or a mode to be given again: nobody waits by our reckoning.
        for given in [waited(Mode::Off as u8, true), waited(Mode::On as u8, false), waited(Mode::Boost as u8, false), NONE] {
            assert!(!leads(given, false, true) && !leads(given, true, true), "{given}");
        }
        assert_eq!([Mode::Off, Mode::On, Mode::Boost].map(|m| waited(m as u8, false)), [0, 1, 2], "without it the mode is as it was");
    }

    /// A sleep that ends in time gives its answer; one that does not is left,
    /// none is asked for while it goes on, and the next after it is.
    #[test]
    fn a_long_sleep_is_left_and_not_asked_for_twice() {
        static SLEEPER: Sleeper = Sleeper::new();
        std::thread::spawn(|| SLEEPER.run());
        let long = Duration::from_secs(20);
        assert_eq!(SLEEPER.ask(long, false, Box::new(|| true)), Asked::Ended(true));
        assert_eq!(SLEEPER.ask(long, false, Box::new(|| false)), Asked::Ended(false));
        let (end, ended) = std::sync::mpsc::channel::<()>();
        assert_eq!(SLEEPER.ask(Duration::from_millis(1), false, Box::new(move || ended.recv().is_ok())), Asked::Left);
        assert_eq!(SLEEPER.ask(long, false, Box::new(|| panic!("asked for behind one under way"))), Asked::Behind);
        end.send(()).unwrap();
        let state = SLEEPER.moved.wait_while(SLEEPER.state(), |s| s.busy).unwrap();
        assert!(state.ok);
        drop(state);
        assert_eq!(SLEEPER.ask(long, false, Box::new(|| true)), Asked::Ended(true));
    }

    /// The driver's sleep 35 ms, the limit 25, a tick right after the other:
    /// as it was some ticks do not sleep at all; with the whole limit every
    /// one stands 25 ms, and no more than that is asked for.
    #[test]
    fn the_whole_limit_is_slept_behind_a_sleep_under_way() {
        static AS_IT_WAS: Sleeper = Sleeper::new();
        static WHOLE: Sleeper = Sleeper::new();
        std::thread::spawn(|| AS_IT_WAS.run());
        std::thread::spawn(|| WHOLE.run());
        let most = Duration::from_millis(25);
        let ticks = |sleeper: &Sleeper, whole: bool| -> Vec<(Duration, Asked)> {
            let tick = |_| {
                let came = Instant::now();
                let asked = sleeper.ask(
                    most,
                    whole,
                    Box::new(|| {
                        std::thread::sleep(Duration::from_millis(35));
                        true
                    }),
                );
                (came.elapsed(), asked)
            };
            (0..12).map(tick).collect()
        };
        let was = ticks(&AS_IT_WAS, false);
        assert!(was.iter().any(|t| t.1 == Asked::Behind && t.0 < most / 2), "{was:?}");
        let now = ticks(&WHOLE, true);
        assert!(now.iter().all(|t| t.0 >= most), "{now:?}");
    }

    /// One that does not end within the limit: the tick stands the limit, and
    /// nothing is asked for behind it.
    #[test]
    fn the_whole_limit_ends_behind_a_sleep_that_does_not() {
        static SLEEPER: Sleeper = Sleeper::new();
        std::thread::spawn(|| SLEEPER.run());
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let most = Duration::from_millis(5);
        assert_eq!(SLEEPER.ask(most, true, Box::new(move || ended.recv().is_ok())), Asked::Left);
        let came = Instant::now();
        assert_eq!(SLEEPER.ask(most, true, Box::new(|| panic!("asked for behind one under way"))), Asked::Behind);
        assert!(came.elapsed() >= most);
        end.send(()).unwrap();
        assert_eq!(SLEEPER.ask(Duration::from_secs(20), true, Box::new(|| true)), Asked::Ended(true));
    }

    /// What the pace is told: the time between two ticks, the sleep and the
    /// update of the first, the card's empty time from one to the other; and
    /// nothing of a tick that built no frame.
    #[test]
    fn the_pace_is_told_of_the_tick_before() {
        let mut pacer = Pacer::new();
        let seen = Some(Seen { late: 38_000, done: 50_000, queued: 0, stood: 700 });
        let start = Instant::now();
        for n in 0..33_u32 {
            let (sleep, said) = pacer.came(start + Duration::from_millis(45) * n, 10_000 * u64::from(n), 4, seen);
            assert_eq!(pacer.ticks, u64::from(n));
            if n < 32 {
                assert_eq!((sleep, said), (None, None), "{n}");
            } else {
                // Two windows: 34 ms of sleep less the 10 the card stood empty.
                assert_eq!(sleep, Some(24_000));
                assert_eq!(said, Some(Said::Begun { step: 35_000, own: 9_600, late: 38_000, done: 50_000 }));
            }
            pacer.slept = 34_000;
            pacer.update = Some(9_600);
        }
        pacer.update = None;
        pacer.came(start + Duration::from_secs(2), 400_000, 4, seen);
        assert_eq!(pacer.ticks, 32);
    }

    /// Ticks go on through a load, none as long as a stop and none with a
    /// frame: the driver's sleep is back by the time there are frames again.
    #[test]
    fn ticks_without_a_frame_end_the_pace_as_a_stop_does() {
        let mut pacer = Pacer::new();
        let seen = Some(Seen { late: 38_000, done: 50_000, queued: 0, stood: 700 });
        let mut now = Instant::now();
        for n in 0..33_u32 {
            pacer.came(now, 10_000 * u64::from(n), 4, seen);
            (pacer.slept, pacer.update) = (34_000, Some(9_600));
            now += Duration::from_millis(45);
        }
        assert!(pacer.pace.now().is_some());
        for n in 0..8 {
            pacer.update = None;
            assert_eq!(pacer.came(now, 330_000, 4, None).0.is_some(), n < 5, "{n}");
            now += Duration::from_millis(45);
        }
    }

    /// A frame is told where it passed every place, with the card's end while
    /// the card's ends are seen and without it where they stop; one whose
    /// place another took is not.
    #[test]
    fn a_frame_is_told_once_it_is_finished() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let places = [(Place::Awake, 0), (Place::Posted, 11), (Place::Submit, 13), (Place::Present, 40), (Place::Returned, 42)];
        let mut lives = Lives::new();
        let pass = |lives: &mut Lives, frame: u64| {
            for (place, ms) in places {
                lives.pass(frame, place, at(ms));
            }
        };
        pass(&mut lives, 1);
        assert_eq!(lives.seen, None);
        lives.land(1, at(55));
        assert_eq!(lives.seen.take(), Some(Seen { late: 40_000, done: 55_000, queued: 2_000, stood: 2_000 }));
        pass(&mut lives, 1 + LANDS_WITHIN);
        assert_eq!(lives.seen, None);
        pass(&mut lives, 2 + LANDS_WITHIN);
        assert_eq!(lives.seen.take(), Some(Seen { late: 40_000, done: 0, queued: 2_000, stood: 2_000 }));
        lives.pass(17, Place::Awake, at(0));
        lives.land(17, at(55));
        lives.land(1, at(60));
        assert_eq!(lives.seen, None);
    }

    #[test]
    fn no_limit_without_a_number() {
        assert_eq!(frame_limit_us_of(None), 0);
        assert_eq!(frame_limit_us_of(Some("")), 0);
        assert_eq!(frame_limit_us_of(Some("0")), 0);
        assert_eq!(frame_limit_us_of(Some("soon")), 0);
    }

    #[test]
    fn a_limit_is_its_microseconds() {
        assert_eq!(frame_limit_us_of(Some("16667")), 16667);
        assert_eq!(frame_limit_us_of(Some(" 8333 ")), 8333);
    }
}

/// Gives the mode asked for to the driver: one thread at a time.
#[cold]
fn give(wanted: u8) {
    static GIVING: Mutex<()> = Mutex::new(());
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    if GIVEN.load(Relaxed) == wanted {
        return;
    }
    let given = wanted;
    let (wanted, ours) = (given & !OURS, given & OURS != 0);
    let on = wanted != Mode::Off as u8;
    // Off with NVAPI never loaded: nothing to tell the driver.
    let api = if on { Some(API.get_or_init(load)) } else { API.get() };
    let active = match api {
        None => false,
        Some(Err(why)) => {
            if on {
                tracing::info!("Reflex: not available: {why}");
            }
            false
        }
        Some(Ok(api)) => {
            // (The highest clock rests beside our own wait: asked for with the low latency mode off, it held pictures back on an RTX 40, by
            // Darner's finding.)
            let boost = wanted == Mode::Boost as u8 && !ours;
            let mut mode = SleepMode {
                version: version::<SleepMode>(),
                // (The driver's own wait would only come on top of ours, and its frame limit is a part of it: [`keep_frame_limit`].)
                low_latency: u8::from(on && !ours),
                boost: u8::from(boost),
                minimum_interval_us: if ours { 0 } else { frame_limit_us() },
                use_markers: 1,
                use_min_queue_time: u8::from(on && !ours && min_queue()),
                reserved: [0; 30],
            };
            let queue = mode.use_min_queue_time != 0;
            // SAFETY: the host device and a structure of the version it
            // names. The mode is the device's: a swap chain made later
            // takes it.
            let nvapi = |mode: &mut SleepMode| unsafe { (api.set_sleep_mode)(api.device as *mut c_void, mode) };
            let (status, queued) = if api.streamline {
                let status = crate::slfg::reflex_set(u32::from(on) + u32::from(boost));
                // The same mode again with the minimum queue time, the markers
                // as Streamline has them.
                mode.use_markers = u8::from(markers_optimize());
                let held = HOLDS_NOBODY.load(Relaxed);
                let queued = if status == 0 && ours {
                    let answer = if api.own_mode { nvapi(&mut mode) } else { -1 };
                    HOLDS_NOBODY.store(answer == 0, Relaxed);
                    holds_nobody_said(answer);
                    false
                } else {
                    // (Streamline may take a mode it gave before for given: said to the driver again, that it holds as before.)
                    HOLDS_NOBODY.store(false, Relaxed);
                    let again = status == 0 && api.own_mode && (queue || held);
                    again && set_with_queue(&mut mode, nvapi).1
                };
                (status, queued)
            } else {
                set_with_queue(&mut mode, nvapi)
            };
            if queue && status == 0 {
                if !queued {
                    MIN_QUEUE_REFUSED.store(true, Relaxed);
                }
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    if queued {
                        tracing::info!(target: "larp_gpu::host", "Reflex: minimum queue time on (LARP_REFLEX_MIN_QUEUE)");
                    } else {
                        tracing::warn!(target: "larp_gpu::host", "Reflex: minimum queue time not installed: the driver refused it, the mode stays as without it (LARP_REFLEX_MIN_QUEUE)");
                    }
                });
            }
            if status != 0 {
                tracing::warn!(status, "Reflex: NvAPI_D3D_SetSleepMode refused the low latency mode (status -3: the driver has none)");
                false
            } else if ours && api.streamline && !HOLDS_NOBODY.load(Relaxed) {
                // (Said already: the wait stays Streamline's.)
                true
            } else if ours {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::info!(target: "larp_gpu::host", "Reflex: low latency mode on, and how long a tick waits is our own reckoning; the driver's sleep and its limit rest (LARP_PARALLEL_COMPUTE)")
                });
                true
            } else if on && crate::parallelpair::is_placed() {
                tracing::debug!(boost, "Reflex: low latency mode on, the driver's sleep");
                true
            } else if on {
                tracing::info!(
                    boost,
                    "Reflex: low latency mode on; the update thread sleeps before each game tick for as long as the driver says"
                );
                true
            } else {
                tracing::info!("Reflex: low latency mode off");
                false
            }
        }
    };
    if ours {
        crate::reflexlead::anew();
    }
    ACTIVE.store(active, Relaxed);
    GIVEN.store(given, Relaxed);
}

/// The driver's answer to holding nobody behind Streamline, said once each.
fn holds_nobody_said(answer: i32) {
    static SAID: [std::sync::Once; 2] = [const { std::sync::Once::new() }; 2];
    SAID[usize::from(answer != 0)].call_once(|| {
        if answer == 0 {
            tracing::info!(target: "larp_gpu::host", "Reflex: Streamline has the mode on for its frame generation, and the driver behind it holds nobody (LARP_PARALLEL_COMPUTE)");
        } else {
            tracing::warn!(target: "larp_gpu::host", "Reflex: the wait stays Streamline's: the driver refuses to hold nobody: {answer} (LARP_PARALLEL_COMPUTE)");
        }
    });
}

fn load() -> Result<Api, String> {
    let host = crate::host::host().ok_or("no host device")?;
    let device = host.device.as_raw() as usize;
    if crate::slfg::reflex_ready() {
        unsafe extern "C" fn unused_mode(_: *mut c_void, _: *mut SleepMode) -> i32 {
            -1
        }
        unsafe extern "C" fn unused_sleep(_: *mut c_void) -> i32 {
            -1
        }
        unsafe extern "C" fn unused_marker(_: *mut c_void, _: *mut Marker) -> i32 {
            -1
        }
        tracing::info!("Reflex: through Streamline (its frame generation needs Streamline's Reflex and PCL markers)");
        let unused = Api { streamline: true, device: 0, own_mode: false, set_sleep_mode: unused_mode, sleep: unused_sleep, marker: unused_marker };
        if !min_queue() && !crate::parallelpair::is_placed() {
            return Ok(unused);
        }
        return Ok(match nvapi(device) {
            Ok(api) => Api { streamline: true, own_mode: true, ..api },
            Err(why) => {
                tracing::warn!(target: "larp_gpu::host", "Reflex: no NVAPI beside Streamline: {why} (LARP_REFLEX_MIN_QUEUE, LARP_PARALLEL_COMPUTE)");
                unused
            }
        });
    }
    nvapi(device)
}

/// NVAPI's own calls for `device`.
fn nvapi(device: usize) -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
    // SAFETY: a terminated name.
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    if module.is_null() {
        return Err("no nvapi64.dll: the card's driver is not NVIDIA's".into());
    }
    // SAFETY: a loaded module and a terminated name.
    let query = unsafe { GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) }
        .ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
    // SAFETY: NVAPI's one export, which takes a function's number and
    // returns the function or null.
    let query: unsafe extern "C" fn(u32) -> *mut c_void = unsafe { std::mem::transmute(query) };
    let find = |id: u32, name: &str| {
        // SAFETY: as above.
        let f = unsafe { query(id) };
        if f.is_null() { Err(format!("NVAPI has no {name}")) } else { Ok(f) }
    };
    // SAFETY: each is NVAPI's function of that number, with its signature
    // from NVAPI's header.
    let (initialize, set_sleep_mode, sleep, marker) = unsafe {
        (
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(find(INITIALIZE, "NvAPI_Initialize")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32>(find(
                SET_SLEEP_MODE,
                "NvAPI_D3D_SetSleepMode",
            )?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> i32>(find(SLEEP, "NvAPI_D3D_Sleep")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32>(find(
                SET_LATENCY_MARKER,
                "NvAPI_D3D_SetLatencyMarker",
            )?),
        )
    };
    // SAFETY: NVAPI's initialisation, which takes nothing.
    let status = unsafe { initialize() };
    if status != 0 {
        return Err(format!("NvAPI_Initialize: status {status}"));
    }
    Ok(Api { streamline: false, device, own_mode: true, set_sleep_mode, sleep, marker })
}

/// The counter the frames' numbers come from (the first is 1).
static LAST: AtomicU64 = AtomicU64::new(0);

fn number() -> u64 {
    LAST.fetch_add(1, Relaxed) + 1
}

/// The frame of the tick being run (only the update thread ticks), and the
/// last one whose heaps flipped.
static TICK: AtomicU64 = AtomicU64::new(0);
static FLIPPED: AtomicU64 = AtomicU64::new(0);

/// The frame the update thread has built and the render thread has not
/// begun, 0 for none.
static BUILT: AtomicU64 = AtomicU64::new(0);

/// A frame's number, and whether a tick gave it.
type Frame = (u64, bool);

/// Frames whose token item the render thread has posted and the submit
/// thread has not run, oldest first, and the frame the submit thread is in.
#[derive(Default)]
struct Submitting {
    posted: VecDeque<Frame>,
    current: Option<Frame>,
}

/// The render thread ends a frame only when the submit thread has made the
/// present before last (one present is in flight), so more posted frames
/// than this are of items that did not come to the origin event.
const POSTED: usize = 4;

fn submitting() -> std::sync::MutexGuard<'static, Submitting> {
    static SUBMITTING: OnceLock<Mutex<Submitting>> = OnceLock::new();
    SUBMITTING.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// Since the last line: sleeps, their microseconds and the longest; presents
/// that carried a tick's number and those that carried their own; built
/// frames the render thread did not begin and posted ones the submit thread
/// did not; calls NVAPI refused.
static SLEEPS: AtomicU64 = AtomicU64::new(0);
static SLEPT_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static OF_A_TICK: AtomicU64 = AtomicU64::new(0);
static OF_THEIR_OWN: AtomicU64 = AtomicU64::new(0);
static NOT_BEGUN: AtomicU64 = AtomicU64::new(0);
static NOT_RUN: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
/// FAVELA: sleeps left before their end, or not asked for behind one still
/// under way (`LARP_REFLEX_SLEEP_MOST_US`).
static CUT: AtomicU64 = AtomicU64::new(0);
/// FAVELA (20/12): those of [`CUT`] for which no sleep was asked at all, the
/// one before being still under way.
static BEHIND: AtomicU64 = AtomicU64::new(0);

/// FAVELA (20/12): the settings' `reflex_sleep_limit`: 0 none, [`AUTO`], else
/// the milliseconds.
static LIMIT: AtomicU8 = AtomicU8::new(0);
const AUTO: u8 = u8::MAX;
/// The automatic limit with what it was told last (a tick's start, the card's
/// empty time by then), and what it says now, 0 for none.
static CHOOSER: Mutex<Chooser> = Mutex::new(Chooser::new());
static CHOSEN: AtomicU64 = AtomicU64::new(0);

struct Chooser {
    auto: crate::reflexauto::Auto,
    last: Option<(Instant, u64)>,
}

impl Chooser {
    const fn new() -> Self {
        Self { auto: crate::reflexauto::Auto::new(), last: None }
    }
}

/// FAVELA (20/12): the settings' `reflex_sleep_limit`, from any thread at any
/// time: 0 as long as the driver says, a negative one automatic
/// ([`crate::reflexauto`]), else at most that many milliseconds.
pub fn set_sleep_limit(ms: f64) {
    let asked = if ms < 0.0 { AUTO } else { ms.min(100.0) as u8 };
    let mut chooser = CHOOSER.lock().unwrap_or_else(PoisonError::into_inner);
    if LIMIT.swap(asked, Relaxed) == asked {
        return;
    }
    *chooser = Chooser::new();
    CHOSEN.store(0, Relaxed);
    drop(chooser);
    let what = match asked {
        0 => "off: the driver's sleep before a game tick is as long as it says".to_owned(),
        AUTO => "auto: the driver's sleep before a game tick is cut where the card stands empty by it and the frame gets shorter".to_owned(),
        ms => format!("{ms}ms: the update thread stands at most {ms} ms in the driver's sleep before a game tick"),
    };
    let over = if sleep_most().is_some() {
        " (LARP_REFLEX_SLEEP_MOST_US is set and counts instead)"
    } else if frame_limit_uncut() != 0 {
        " (LARP_REFLEX_LIMIT_US is set: the driver keeps that frame limit with this sleep, so it is not cut)"
    } else {
        ""
    };
    tracing::info!(target: "larp_gpu::host", "reflex_sleep_limit={what}{over}");
}

/// [`frame_limit_us`], read once.
fn frame_limit() -> u32 {
    static US: OnceLock<u32> = OnceLock::new();
    *US.get_or_init(frame_limit_us)
}

/// The settings' limit as it counts: none with a frame limit, which the
/// driver keeps with this same sleep (cut, the frames would pass it, and the
/// automatic one would take that for its gain).
fn limit_in_force(limit: u8, frame_limit_us: u32) -> u8 {
    if frame_limit_us == 0 { limit } else { 0 }
}

/// FAVELA (23/12): whether the sleep keeps its limits with a frame limit too
/// (`LARP_REFLEX_LIMIT_CUT=1`, read once). The settings' limit gave way to a
/// frame limit because the driver keeps that one with the same sleep: a
/// scene longer than the frame limit then stood in the whole of it, the 7 to
/// 10 ms a frame that the limit of 15 ms was made for. With this the sleep is
/// cut as without a frame limit, and what is left of that one since the tick
/// before is stood here ([`keep_frame_limit`]).
fn limit_cut() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_REFLEX_LIMIT_CUT");
        if on && frame_limit() != 0 {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_REFLEX_LIMIT_CUT=1: with the frame limit of {} us the driver's sleep before a game tick keeps its own limit, and the update thread stands what is left of the frame limit itself",
                frame_limit()
            );
        }
        on
    })
}

/// The frame limit the sleep's limits give way to: none with [`limit_cut`],
/// but with frame generation, whose presents the driver paces by it.
fn frame_limit_uncut() -> u32 {
    match frame_limit() {
        0 => 0,
        limit => limit_uncut(limit, limit_cut(), crate::dlssfg::asked_any()),
    }
}

/// [`frame_limit_uncut`] of the frame limit `limit`, with [`limit_cut`] or
/// not and with frame generation asked for or not.
fn limit_uncut(limit: u32, cut: bool, generation: bool) -> u32 {
    if cut && !generation { 0 } else { limit }
}

/// What a tick at `now` still stands of the frame limit since the one before
/// began, and when it counts as begun: on the limit's own steps while it
/// keeps them (a sleep wakes a little late, and that is not to add up), else
/// now.
fn frame_limit_left(began: Option<Instant>, limit: Duration, now: Instant) -> (Duration, Instant) {
    let due = began.map_or(now, |began| began + limit);
    let late = now.saturating_duration_since(due);
    (due.saturating_duration_since(now), if late < Duration::from_millis(2) { due } else { now })
}

/// Behind a sleep that was cut ([`limit_cut`]) or was ours: the rest of the frame limit.
fn keep_frame_limit(ours: bool) {
    static BEGAN: Mutex<Option<Instant>> = Mutex::new(None);
    if frame_limit() == 0 || (!ours && frame_limit_uncut() != 0) {
        return;
    }
    let mut began = BEGAN.lock().unwrap_or_else(PoisonError::into_inner);
    let (left, begins) = frame_limit_left(*began, Duration::from_micros(u64::from(frame_limit())), Instant::now());
    *began = Some(begins);
    drop(began);
    // (std's sleep is on a high resolution timer)
    std::thread::sleep(left);
}

/// Whether the automatic limit is at work: it needs the card's clock.
pub(crate) fn sleep_limit_auto() -> bool {
    limit_in_force(LIMIT.load(Relaxed), frame_limit_uncut()) == AUTO && ACTIVE.load(Relaxed) && sleep_most().is_none() && !ours()
}

/// The longest the next sleep may be, in microseconds: the variable's, else
/// the settings'.
fn most_now() -> Option<u64> {
    sleep_most().or_else(|| limit_us(limit_in_force(LIMIT.load(Relaxed), frame_limit_uncut()), CHOSEN.load(Relaxed)))
}

/// FAVELA (23/12): the microseconds of a tick kept for its update
/// (`LARP_REFLEX_SLEEP_ROOM_US`, read once; unset or 0: none kept), which
/// the sleep never takes: [`crate::reflexroom`].
fn sleep_room() -> Option<u64> {
    static ROOM: OnceLock<Option<u64>> = OnceLock::new();
    *ROOM.get_or_init(|| {
        let room = sleep_most_of(std::env::var("LARP_REFLEX_SLEEP_ROOM_US").ok().as_deref()).filter(|&room| room != 0);
        if let Some(room) = room {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_REFLEX_SLEEP_ROOM_US={room}: where the card stands empty, the driver's sleep before a game tick ends at the latest {room} us before the time a tick takes to its flip, so that the frame is not held by the sleep and the update"
            );
        }
        room
    })
}

/// Whether that limit is at work: it needs the card's clock. (Without Reflex
/// no tick sleeps, and nobody would read it.)
pub(crate) fn sleep_room_asked() -> bool {
    sleep_room().is_some() && ACTIVE.load(Relaxed)
}

/// The ticks' times for that limit, and its line's counts.
static ROOM: Mutex<crate::reflexroom::Roomed> = Mutex::new(crate::reflexroom::Roomed::new());

fn roomed() -> std::sync::MutexGuard<'static, crate::reflexroom::Roomed> {
    ROOM.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The longest the sleep of the tick that comes at `came` may be. The room
/// gives way to a frame limit, which the driver keeps with the same sleep,
/// and to our own pace.
fn most_at(came: Instant) -> Option<u64> {
    let set = most_now();
    let Some(room) = sleep_room().filter(|_| frame_limit_uncut() == 0 && !pacing()) else { return set };
    let (most, said) = roomed().tick(came, crate::host::card_idle_us(), room, set);
    room_said(said);
    most
}

/// The room's gate opened or closed.
fn room_said(said: Option<crate::reflexroom::Said>) {
    use crate::reflexroom::Said;
    let ms = |us: u64| us as f64 / 1e3;
    match said {
        None => {}
        Some(Said::Kept { frame, idle }) => tracing::info!(
            target: "larp_gpu::host",
            "LARP_REFLEX_SLEEP_ROOM_US: the card stands empty {:.1} ms of a frame of {:.1} ms: the update's room is kept from here",
            ms(idle),
            ms(frame)
        ),
        Some(Said::LetGo { before, with }) => tracing::info!(
            target: "larp_gpu::host",
            "LARP_REFLEX_SLEEP_ROOM_US: a frame of {:.1} ms without the update's room and of {:.1} with it: the room is let go",
            ms(before),
            ms(with)
        ),
        Some(Said::Again { with }) => tracing::info!(
            target: "larp_gpu::host",
            "LARP_REFLEX_SLEEP_ROOM_US: a frame of {:.1} ms with the update's room: let go to measure it without the room again",
            ms(with)
        ),
    }
}

/// The room's line, with Reflex's own.
fn room_line() {
    let Some(room) = sleep_room() else { return };
    let crate::reflexroom::Line { ticks, kept, ours, most } = roomed().line();
    tracing::info!(
        target: "larp_gpu::host",
        "LARP_REFLEX_SLEEP_ROOM_US since the last line: kept in {kept} of {ticks} ticks, the shortest limit in {ours}, {:.1} ms on average ({:.1} ms kept for the update)",
        most as f64 / 1e3 / ours.max(1) as f64,
        room as f64 / 1e3
    );
}

fn limit_us(limit: u8, chosen: u64) -> Option<u64> {
    match limit {
        0 => None,
        AUTO => (chosen != 0).then_some(chosen),
        ms => Some(u64::from(ms) * 1000),
    }
}

/// Tells the automatic limit of the tick whose sleep began at `came`.
fn choose(came: Instant, slept_us: u64, cut: bool) {
    use crate::reflexauto::{Said, Tick};
    let idle = crate::host::card_idle_us();
    let said = {
        let mut chooser = CHOOSER.lock().unwrap_or_else(PoisonError::into_inner);
        if LIMIT.load(Relaxed) != AUTO {
            return;
        }
        let Some((last, was)) = chooser.last.replace((came, idle)) else { return };
        let said = chooser.auto.tick(Tick {
            interval_us: came.saturating_duration_since(last).as_micros() as u64,
            idle_us: idle.saturating_sub(was),
            slept_us,
            cut,
        });
        CHOSEN.store(chooser.auto.limit().unwrap_or(0), Relaxed);
        said
    };
    let ms = |us: u64| us as f64 / 1e3;
    match said {
        None => {}
        Some(Said::Held { before, with }) => tracing::info!(
            target: "larp_gpu::host",
            "reflex_sleep_limit=auto: the sleep is cut here: the frame went from {:.1} to {:.1} ms",
            ms(before),
            ms(with)
        ),
        Some(Said::Refused { before, with }) => tracing::info!(
            target: "larp_gpu::host",
            "reflex_sleep_limit=auto: a cut gave too little here ({:.1} to {:.1} ms): the driver's sleep is back",
            ms(before),
            ms(with)
        ),
        Some(Said::Released) => tracing::info!(
            target: "larp_gpu::host",
            "reflex_sleep_limit=auto: the driver's sleep is short here: no cut any more"
        ),
    }
}

/// For the settings menu: how the limit stands now.
pub fn sleep_limit_status() -> String {
    if sleep_most().is_some() {
        return larp_core::i18n::format("status.reflex_sleep_env", &[&"LARP_REFLEX_SLEEP_MOST_US"]);
    }
    let limit = LIMIT.load(Relaxed);
    if limit != 0 && !ACTIVE.load(Relaxed) {
        return larp_core::i18n::text("status.reflex_sleep_needs").to_owned();
    }
    if limit != 0 && frame_limit_uncut() != 0 {
        return larp_core::i18n::format("status.reflex_sleep_env", &[&"LARP_REFLEX_LIMIT_US"]);
    }
    if limit != AUTO {
        return String::new();
    }
    match CHOSEN.load(Relaxed) {
        0 => larp_core::i18n::text("status.reflex_sleep_auto_none").to_owned(),
        us => larp_core::i18n::format("status.reflex_sleep_auto", &[&(us / 1000)]),
    }
}

/// FAVELA (20/12): a sleep of our own before the tick, in place of the
/// driver's, where the card stands empty by that one (`LARP_REFLEX_PACE=1`,
/// or `LARP_REFLEX_STEP=1`: the same with the ticks on an even grid; off
/// unless set, read once; [`crate::reflexpace`]). `Some(true)`: the grid.
fn pace_asked() -> Option<bool> {
    static ON: OnceLock<Option<bool>> = OnceLock::new();
    *ON.get_or_init(|| {
        let (pace, step) = (larp_core::switch::on("LARP_REFLEX_PACE"), larp_core::switch::on("LARP_REFLEX_STEP"));
        let target = crate::reflexpace::TARGET_US as f64 / 1e3;
        if step {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_REFLEX_STEP=1: where the card stands empty by the driver's sleep, the game ticks begin one even step after the other, and the step follows the latency: {target:.1} ms over what it is under the driver's sleep"
            );
        } else if pace {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_REFLEX_PACE=1: where the card stands empty by the driver's sleep, a sleep of ours takes its place, as long as keeps the latency {target:.1} ms over what it is under the driver's sleep"
            );
        }
        (pace || step).then_some(step)
    })
}

/// Whether our own pace is at work. It gives way to a frame limit, which the
/// driver keeps with its sleep, and to a limit on that sleep.
pub(crate) fn pacing() -> bool {
    pace_asked().is_some() && !ours() && ACTIVE.load(Relaxed) && sleep_most().is_none() && LIMIT.load(Relaxed) == 0 && frame_limit() == 0
}

/// FAVELA (20/12): frames on their way from their tick to the card's end of
/// them, for our own pace ([`crate::reflexpace`]).
static LIVES: Mutex<Lives> = Mutex::new(Lives::new());

/// Frames followed at once, and how many may be presented with none seen to
/// land before they are taken without the card's end.
const LIVES_KEPT: usize = 16;
const LANDS_WITHIN: u64 = 8;

/// The places a frame passes; `None` where it has not yet.
#[derive(Clone, Copy)]
struct Life {
    frame: u64,
    at: [Option<Instant>; 5],
}

/// A place in [`Life::at`].
#[derive(Clone, Copy)]
enum Place {
    Awake,
    Posted,
    Submit,
    Present,
    Returned,
}

struct Lives {
    of: [Life; LIVES_KEPT],
    /// The last frame the card was seen to finish.
    landed: u64,
    /// The last one finished and not taken yet.
    seen: Option<crate::reflexpace::Seen>,
}

impl Lives {
    const fn new() -> Self {
        Self { of: [Life { frame: 0, at: [None; 5] }; LIVES_KEPT], landed: 0, seen: None }
    }

    fn pass(&mut self, frame: u64, place: Place, now: Instant) {
        let life = &mut self.of[frame as usize % LIVES_KEPT];
        if let Place::Awake = place {
            *life = Life { frame, at: [None; 5] };
        }
        if life.frame != frame {
            return;
        }
        life.at[place as usize] = Some(now);
        // (frames whose end nobody tells: the present and its wait do)
        if let Place::Returned = place
            && frame.saturating_sub(self.landed) > LANDS_WITHIN
        {
            self.finish(frame, None);
        }
    }

    fn land(&mut self, frame: u64, now: Instant) {
        self.landed = frame;
        self.finish(frame, Some(now));
    }

    fn finish(&mut self, frame: u64, landed: Option<Instant>) {
        let life = self.of[frame as usize % LIVES_KEPT];
        let [Some(awake), Some(posted), Some(submit), Some(present), returned] = life.at else { return };
        if life.frame != frame {
            return;
        }
        let us = |from: Instant, to: Instant| to.saturating_duration_since(from).as_micros() as i64;
        self.seen = Some(crate::reflexpace::Seen {
            late: us(awake, present),
            done: landed.map_or(0, |landed| us(awake, landed)),
            queued: us(posted, submit),
            stood: us(present, returned.unwrap_or(present)),
        });
    }
}

fn lives() -> std::sync::MutexGuard<'static, Lives> {
    LIVES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Frame `frame` (0: none) passes `place` now.
fn live(frame: u64, place: Place) {
    if frame != 0 && pacing() {
        lives().pass(frame, place, Instant::now());
    }
}

/// The card has finished the picture of frame `frame` (0: none).
pub(crate) fn landed(frame: u64) {
    crate::framechain::landed(frame);
    if frame != 0 && pacing() {
        lives().land(frame, Instant::now());
    }
}

static PACER: Mutex<Pacer> = Mutex::new(Pacer::new());

/// Our own pace, the tick under way, and the line's sums.
struct Pacer {
    pace: crate::reflexpace::Pace,
    /// The tick's start before its sleep, and after it; the card's empty time
    /// by the first; the sleep; from its end to the flip, once there.
    came: Option<Instant>,
    awake: Option<Instant>,
    /// When the last tick's sleep was over.
    woke: Option<Instant>,
    idle: u64,
    queued: u64,
    slept: u64,
    update: Option<u64>,
    /// Microseconds of ticks in a row that built no frame.
    silent: i64,
    /// Ticks since the last line, those with our sleep, and of these the
    /// microseconds slept, of update and of the card empty, and submissions
    /// in its queue.
    ticks: u64,
    ours: u64,
    sums: [u64; 4],
    /// Of the frames seen finished while ours ran: how many, and their
    /// [`crate::reflexpace::Seen`]'s in its order; those with the card's end.
    seen: u64,
    waits: [i64; 4],
    ended: u64,
}

impl Pacer {
    const fn new() -> Self {
        Self {
            pace: crate::reflexpace::Pace::new(),
            came: None,
            awake: None,
            woke: None,
            idle: 0,
            queued: 0,
            slept: 0,
            update: None,
            silent: 0,
            ticks: 0,
            ours: 0,
            sums: [0; 4],
            seen: 0,
            waits: [0; 4],
            ended: 0,
        }
    }

    /// A tick comes at `now`: what the one before was is told, with the last
    /// frame finished since, and our sleep before this one given (`None`: the
    /// driver's).
    fn came(&mut self, now: Instant, idle: u64, queued: u64, seen: Option<crate::reflexpace::Seen>) -> (Option<u64>, Option<crate::reflexpace::Said>) {
        let was = self.came.replace(now);
        let empty = idle.saturating_sub(std::mem::replace(&mut self.idle, idle));
        let queue = std::mem::replace(&mut self.queued, queued);
        let mut said = None;
        let interval = was.map_or(0, |was| now.saturating_duration_since(was).as_micros() as i64);
        // A tick that built no frame tells nothing but its time: a load runs
        // such ticks, and Reflex turned off for a while leaves one behind it.
        if self.update.is_none() && was.is_some() {
            self.silent = self.silent.saturating_add(interval);
            self.pace.silent(self.silent);
        }
        if let Some(update) = self.update.take() {
            self.silent = 0;
            self.ticks += 1;
            if self.pace.now().is_some() {
                self.ours += 1;
                for (sum, one) in self.sums.iter_mut().zip([self.slept, update, empty, queue]) {
                    *sum += one;
                }
                if let Some(seen) = &seen {
                    self.seen += 1;
                    self.ended += u64::from(seen.done != 0);
                    for (sum, one) in self.waits.iter_mut().zip([seen.late, seen.done, seen.queued, seen.stood]) {
                        *sum += one;
                    }
                }
            }
            said = self.pace.tick(crate::reflexpace::Tick {
                interval,
                idle: empty as i64,
                slept: self.slept as i64,
                update: update as i64,
                seen,
            });
        }
        let since = self.woke.map_or(0, |woke| now.saturating_duration_since(woke).as_micros() as i64);
        (self.pace.sleep(since), said)
    }
}

fn pacer() -> std::sync::MutexGuard<'static, Pacer> {
    PACER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Our sleep before the tick that comes at `came`, in microseconds; `None`:
/// the driver's.
fn pace_tick(came: Instant) -> Option<u64> {
    use crate::reflexpace::Said;
    if !pacing() {
        if pace_asked().is_some() {
            // (the menu has put a limit on the driver's sleep: from anew after)
            *pacer() = Pacer::new();
            *lives() = Lives::new();
        }
        return None;
    }
    let (idle, queued) = (crate::host::card_idle_us(), crate::host::card_queued());
    let seen = lives().seen.take();
    let (sleep, said) = {
        let mut pacer = pacer();
        pacer.pace.even = pace_asked() == Some(true);
        pacer.came(came, idle, queued, seen)
    };
    let ms = |us: i64| us as f64 / 1e3;
    match said {
        None => {}
        Some(Said::Begun { step, own, late, done }) => tracing::info!(
            target: "larp_gpu::host",
            "LARP_REFLEX_PACE: our sleep begins, a tick every {:.1} ms; under the driver's the update took {:.1} ms, a frame {:.1} ms from its tick to its present and {:.1} to the card's end of it (0: not known)",
            ms(step),
            ms(own),
            ms(late),
            ms(done)
        ),
        Some(Said::Held { before, with }) => tracing::info!(
            target: "larp_gpu::host",
            "LARP_REFLEX_PACE: held: the frame went from {:.1} to {:.1} ms",
            ms(before),
            ms(with)
        ),
        Some(Said::Refused { before, with }) => tracing::info!(
            target: "larp_gpu::host",
            "LARP_REFLEX_PACE: too little gained here ({:.1} to {:.1} ms): the driver's sleep is back",
            ms(before),
            ms(with)
        ),
        Some(Said::Released { before, with }) => tracing::info!(
            target: "larp_gpu::host",
            "LARP_REFLEX_PACE: the gain is gone, the latency's reference of another scene or the latency away (the frame {:.1} to {:.1} ms): the driver's sleep is back",
            ms(before),
            ms(with)
        ),
    }
    sleep
}

/// The sleep before the tick took `slept` and is over now.
fn pace_awake(slept: u64) {
    if pacing() {
        let mut pacer = pacer();
        let now = Some(Instant::now());
        (pacer.slept, pacer.awake, pacer.woke) = (slept, now, now);
    }
}

/// The tick's frame heaps flip.
fn pace_flip() {
    if pacing() {
        let mut pacer = pacer();
        if let Some(awake) = pacer.awake.take() {
            pacer.update = Some(awake.elapsed().as_micros() as u64);
        }
    }
}

/// The pace's line, with Reflex's own.
fn pace_line() {
    if !pacing() {
        return;
    }
    let (ticks, ours, sums, seen, waits, ended, now) = {
        let mut pacer = pacer();
        let now = pacer.pace.now();
        (
            std::mem::take(&mut pacer.ticks),
            std::mem::take(&mut pacer.ours),
            std::mem::take(&mut pacer.sums),
            std::mem::take(&mut pacer.seen),
            std::mem::take(&mut pacer.waits),
            std::mem::take(&mut pacer.ended),
            now,
        )
    };
    let of = |i: usize| sums[i] as f64 / ours.max(1) as f64;
    let wait = |i: usize, n: u64| waits[i] as f64 / n.max(1) as f64 / 1e3;
    let (own, late, step, over) = now.map_or((0, 0, 0, 0), |now| (now.own, now.late, now.step, now.over));
    tracing::info!(
        target: "larp_gpu::host",
        "LARP_REFLEX_PACE since the last line: {ours} of {ticks} ticks with our sleep, {:.1} ms on average (the next step {:.1}); \
         their update to the flip {:.1} ms, {:.1} of it waiting by the reference ({:.1}); the tick to the present {:.1} ms (reference {:.1}) \
         and to the card's end {:.1}, over {seen} frames, the last {:.1} over the reference; before the submit thread {:.1} ms, standing in the present {:.1}; \
         the card empty {:.1} ms a frame; {:.1} submissions in its queue as a tick comes",
        of(0) / 1e3,
        step as f64 / 1e3,
        of(1) / 1e3,
        if own == 0 { 0.0 } else { (of(1) - own as f64).max(0.0) / 1e3 },
        own as f64 / 1e3,
        wait(0, seen),
        late as f64 / 1e3,
        wait(1, ended),
        over as f64 / 1e3,
        wait(2, seen),
        wait(3, seen),
        of(2) / 1e3,
        of(3),
    );
}

fn mark(api: &Api, frame: u64, kind: Kind) {
    if api.streamline {
        if crate::slfg::pcl_marker(frame, kind as u32) != 0 {
            REFUSED.fetch_add(1, Relaxed);
        }
        return;
    }
    let mut marker = Marker { version: version::<Marker>(), frame, kind: kind as u32, reserved0: 0, reserved: [0; 56] };
    // SAFETY: the host device and a structure of the version it names.
    if unsafe { (api.marker)(api.device as *mut c_void, &mut marker) } != 0 {
        REFUSED.fetch_add(1, Relaxed);
    }
}

/// FAVELA (19/12): the longest the update thread stands in the driver's
/// sleep, in microseconds (`LARP_REFLEX_SLEEP_MOST_US`, read once); unset, as
/// long as the driver says. 0: the sleep is not asked for at all. The mode,
/// its markers and frame generation stay as they are; what changes is when
/// the tick begins: the frame's input is read earlier by as much as the sleep
/// was cut, and the title's work comes to the card sooner.
fn sleep_most() -> Option<u64> {
    static MOST: OnceLock<Option<u64>> = OnceLock::new();
    *MOST.get_or_init(|| {
        let most = sleep_most_of(std::env::var("LARP_REFLEX_SLEEP_MOST_US").ok().as_deref());
        if let Some(most) = most {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_REFLEX_SLEEP_MOST_US={most}: the update thread stands at most {most} us in Reflex's sleep before a game tick (0: no sleep)"
            );
        }
        most
    })
}

fn sleep_most_of(value: Option<&str>) -> Option<u64> {
    value.and_then(|v| v.trim().parse::<u64>().ok())
}

/// FAVELA (20/12): a limited sleep stands its whole limit where the driver's
/// sleep before it is still under way (`LARP_REFLEX_SLEEP_WHOLE_LIMIT=1`; off
/// unless set, read once). Without it such a tick does not sleep at all: it
/// reads its input early and then waits for the render thread.
fn whole_limit() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_REFLEX_SLEEP_WHOLE_LIMIT");
        if on {
            tracing::info!(target: "larp_gpu::host", "LARP_REFLEX_SLEEP_WHOLE_LIMIT=1: a limited sleep behind one still under way waits for it and sleeps the rest of its limit, not zero");
        }
        on
    })
}

/// What came of a sleep asked of the [`Sleeper`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    /// It ended in time, with what it gave back.
    Ended(bool),
    /// Left to run on.
    Left,
    /// Not asked for: the one before was still under way.
    Behind,
}

/// The driver's sleep on a thread of its own, left after a while: it has no
/// time limit and cannot be ended. While one is still under way the next is
/// not asked for.
struct Sleeper {
    state: Mutex<Sleeping>,
    moved: Condvar,
}

#[derive(Default)]
struct Sleeping {
    job: Option<Box<dyn FnOnce() -> bool + Send>>,
    busy: bool,
    /// What the last one gave back.
    ok: bool,
}

impl Sleeper {
    const fn new() -> Self {
        Self { state: Mutex::new(Sleeping { job: None, busy: false, ok: true }), moved: Condvar::new() }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Sleeping> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `job` on the sleeper's thread ([`Self::run`]) and waits for it at
    /// most `most`. With the one before still under way: nothing at once, or
    /// with `whole` that one is waited for first, out of the same `most`.
    fn ask(&self, most: Duration, whole: bool, job: Box<dyn FnOnce() -> bool + Send>) -> Asked {
        let came = Instant::now();
        let mut state = self.state();
        if state.busy && whole {
            state = self.moved.wait_timeout_while(state, most, |s| s.busy).unwrap_or_else(PoisonError::into_inner).0;
        }
        let left = if whole { most.saturating_sub(came.elapsed()) } else { most };
        if state.busy || left.is_zero() {
            return Asked::Behind;
        }
        state.busy = true;
        state.job = Some(job);
        self.moved.notify_all();
        let (state, _) = self.moved.wait_timeout_while(state, left, |s| s.busy).unwrap_or_else(PoisonError::into_inner);
        if state.busy { Asked::Left } else { Asked::Ended(state.ok) }
    }

    fn run(&self) {
        loop {
            let mut state = self.moved.wait_while(self.state(), |s| s.job.is_none()).unwrap_or_else(PoisonError::into_inner);
            let job = state.job.take();
            drop(state);
            let ok = job.is_some_and(|job| job());
            let mut state = self.state();
            state.ok = ok;
            state.busy = false;
            self.moved.notify_all();
        }
    }
}

static SLEEPER: Sleeper = Sleeper::new();
/// Whether [`SLEEPER`]'s thread was made; empty until a sleep first has a
/// limit.
static THREAD: OnceLock<bool> = OnceLock::new();

/// The driver's sleep with no limit: whether a call was refused. FAVELA
/// (20/12): once there was a limit (it went away, by the menu or by itself)
/// still on the sleeper's thread, so that it is never asked for beside one
/// left to run on.
fn sleep_whole(api: &'static Api, early: Option<u64>) -> bool {
    match THREAD.get() {
        Some(true) => sleep_at_most(api, early, 1_000_000),
        _ => !driver_sleep(api, early),
    }
}

/// The driver's sleep before frame `early` (Streamline's number), at most
/// `most` microseconds of it. Whether a call was refused.
fn sleep_at_most(api: &'static Api, early: Option<u64>, most: u64) -> bool {
    if most == 0 {
        return false;
    }
    if !*THREAD.get_or_init(|| std::thread::Builder::new().name("larp-reflex-sleep".into()).spawn(|| SLEEPER.run()).is_ok()) {
        return !driver_sleep(api, early);
    }
    match SLEEPER.ask(Duration::from_micros(most), whole_limit(), Box::new(move || driver_sleep(api, early))) {
        Asked::Ended(ok) => !ok,
        asked => {
            CUT.fetch_add(1, Relaxed);
            BEHIND.fetch_add(u64::from(asked == Asked::Behind), Relaxed);
            false
        }
    }
}

/// The driver's sleep, as long as it takes: whether it was taken.
fn driver_sleep(api: &Api, early: Option<u64>) -> bool {
    match early {
        Some(frame) => crate::slfg::reflex_sleep(frame) == 0,
        // SAFETY: the host device.
        None => (unsafe { (api.sleep)(api.device as *mut c_void) }) == 0,
    }
}

/// The longest Streamline's sleep may take beside our own wait, in microseconds.
const NOBODY_MOST_US: u64 = 5_000;

/// The title's update thread is about to run a game tick: the driver's
/// sleep, then the simulation of a new frame begins.
pub fn tick_begin() {
    let Some(api) = api() else { return };
    // Through Streamline the sleep is of the frame about to begin, so its
    // number comes first; NVAPI's takes none.
    let early = api.streamline.then(number);
    let ours = ours();
    // (Our own wait is of a frame too.)
    let waits = if ours { early.unwrap_or_else(number) } else { 0 };
    let came = if crate::framechain::on() { crate::framechain::now() } else { 0 };
    {
        let _zone = larp_tracy::zone!("Reflex: the driver's sleep before the game tick");
        let before = Instant::now();
        let cuts = CUT.load(Relaxed);
        let refused = if ours {
            crate::reflexlead::waits(waits);
            // (Streamline's sleep is told of each frame all the same; with a driver that holds nobody it ends at once, and no later than this.)
            api.streamline && sleep_at_most(api, early, NOBODY_MOST_US)
        } else {
            match (pace_tick(before), most_at(before)) {
                (Some(ours), _) => {
                    // (std's sleep is on a high resolution timer)
                    std::thread::sleep(Duration::from_micros(ours).saturating_sub(before.elapsed()));
                    false
                }
                (None, Some(most)) => sleep_at_most(api, early, most),
                (None, None) => sleep_whole(api, early),
            }
        };
        if refused {
            REFUSED.fetch_add(1, Relaxed);
        }
        keep_frame_limit(ours);
        let slept = before.elapsed().as_micros() as u64;
        SLEEPS.fetch_add(1, Relaxed);
        SLEPT_US.fetch_add(slept, Relaxed);
        LONGEST_US.fetch_max(slept, Relaxed);
        if sleep_limit_auto() {
            // (the log's line takes the count back to 0: a cut not seen then)
            choose(before, slept, CUT.load(Relaxed) > cuts);
        }
        pace_awake(slept);
    }
    let frame = if ours { waits } else { early.unwrap_or_else(number) };
    if ours {
        crate::reflexlead::begins(frame);
    }
    TICK.store(frame, Relaxed);
    live(frame, Place::Awake);
    crate::framechain::pass_at(frame, crate::framechain::At::Tick, came);
    crate::framechain::pass(frame, crate::framechain::At::Simulation);
    mark(api, frame, Kind::SimulationStart);
}

/// The game tick [`tick_begin`] opened has returned.
pub fn tick_end() {
    let frame = TICK.swap(0, Relaxed);
    if frame != 0
        && let Some(api) = api()
    {
        mark(api, frame, Kind::SimulationEnd);
    }
}

/// The update thread flips the frame heaps: the tick it is in has a frame
/// for the render thread. Outside a tick (the title's start and end) and at
/// a tick's second flip, nothing.
pub fn frame_built() {
    let frame = TICK.load(Relaxed);
    if frame != 0 && FLIPPED.swap(frame, Relaxed) != frame {
        crate::framechain::pass(frame, crate::framechain::At::Built);
        pace_flip();
        if ours() {
            crate::reflexlead::built(frame);
        }
        if sleep_room().is_some() {
            roomed().flip(Instant::now());
        }
        if BUILT.swap(frame, Relaxed) != 0 {
            NOT_BEGUN.fetch_add(1, Relaxed);
        }
    }
}

/// The render thread posts a frame's token item, with the token the frame's
/// record has: 0 for a new frame, whose item the submit thread runs as the
/// origin event. A record that has its token is shown again with no origin
/// event; its present takes a number of its own.
pub fn frame_posted(token: u64) {
    let built = BUILT.swap(0, Relaxed);
    if token != 0 {
        NOT_BEGUN.fetch_add(u64::from(built != 0), Relaxed);
        return;
    }
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let frame = if built != 0 { (built, true) } else { (number(), false) };
    if built != 0 && ours() {
        crate::reflexlead::drawn(built);
    }
    crate::framechain::pass(built, crate::framechain::At::Posted);
    live(built, Place::Posted);
    let mut submitting = submitting();
    submitting.posted.push_back(frame);
    while submitting.posted.len() > POSTED {
        submitting.posted.pop_front();
        NOT_RUN.fetch_add(1, Relaxed);
    }
}

/// The title's submit thread begins a frame at the origin event: the oldest
/// posted one, or with none posted one of its own.
pub(crate) fn submit_begin() {
    let Some(api) = api() else { return };
    let frame = {
        let mut submitting = submitting();
        let frame = submitting.posted.pop_front().unwrap_or_else(|| (number(), false));
        submitting.current = Some(frame);
        frame.0
    };
    crate::framechain::pass(frame, crate::framechain::At::Submit);
    live(frame, Place::Submit);
    mark(api, frame, Kind::SubmitStart);
}

/// The frame whose submission's end [`submit_end_before_pace`] marked already
/// (0: none).
static ENDED: AtomicU64 = AtomicU64::new(0);

/// The submission ends here, before our own hold of the title's flip
/// (`LARP_FRAME_PACING`, `crate::frame`), so the driver does not take the hold
/// for the submit thread's work. (skuza-oss/vodka 0.9.0, GPL-3.0-or-later.)
pub(crate) fn submit_end_before_pace() {
    let Some(api) = api() else { return };
    let Some((frame, _)) = submitting().current else { return };
    if frame != 0 && ENDED.swap(frame, Relaxed) != frame {
        mark(api, frame, Kind::SubmitEnd);
    }
}

/// The submission of `frame` ends, where it was not marked before a hold.
fn submit_ends(api: &Api, frame: u64) {
    if first_end(&ENDED, frame) {
        mark(api, frame, Kind::SubmitEnd);
    }
}

/// Whether `frame`'s end is still to be marked; what was marked is over then.
fn first_end(ended: &AtomicU64, frame: u64) -> bool {
    ended.swap(0, Relaxed) != frame || frame == 0
}

/// The title presents: the frame its submission ends and its present
/// begins with, for [`present_end`]; 0 without the mode.
pub(crate) fn present_begin() -> u64 {
    let Some(api) = api() else { return 0 };
    let (frame, ticked) = submitting().current.take().unwrap_or_else(|| (number(), false));
    if ticked { &OF_A_TICK } else { &OF_THEIR_OWN }.fetch_add(1, Relaxed);
    crate::framechain::pass(frame, crate::framechain::At::Present);
    live(frame, Place::Present);
    if api.streamline && marks_at_call() {
        TO_MARK.store(frame, Relaxed);
    } else {
        submit_ends(api, frame);
        mark(api, frame, Kind::PresentStart);
    }
    PRESENTING.store(frame, Relaxed);
    PRESENTING_TICKED.store(ticked, Relaxed);
    frame
}

/// FAVELA: whether the frame being presented has a tick's number (one a
/// game tick built), for `crate::framewarp`.
static PRESENTING_TICKED: AtomicBool = AtomicBool::new(false);

/// FAVELA: the number of the game tick the frame being presented was built
/// in, while the mode is on (`crate::framewarp` puts the frame beside the
/// input that tick took).
pub(crate) fn presenting_tick() -> Option<u64> {
    let frame = presenting();
    (frame != 0 && PRESENTING_TICKED.load(Relaxed)).then_some(frame)
}

/// FAVELA: the number of the game tick under way on the update thread (0:
/// none, or the mode off).
pub(crate) fn tick_now() -> u64 {
    TICK.load(Relaxed)
}

/// FAVELA: whether the driver has the low latency mode on.
pub(crate) fn active() -> bool {
    ACTIVE.load(Relaxed)
}

/// The number of the frame being presented (0: none, Reflex inactive), for
/// Streamline's tags of it (`crate::slfg`). (larpcity/larp d5b8b74784.)
static PRESENTING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn presenting() -> u64 {
    if ACTIVE.load(Relaxed) { PRESENTING.load(Relaxed) } else { 0 }
}

/// The frame whose submission's end and present wait to be marked at the swap
/// chain's `Present` ([`marks_at_call`]), the one marked there whose present's
/// end is not yet, and the last marked there to its end; 0 for none.
static TO_MARK: AtomicU64 = AtomicU64::new(0);
static AT_CALL: AtomicU64 = AtomicU64::new(0);
static CALLED: AtomicU64 = AtomicU64::new(0);

/// FAVELA (20/12): the swap chain's `Present` is about to be called.
pub(crate) fn call_begin() {
    let frame = TO_MARK.swap(0, Relaxed);
    if frame != 0
        && let Some(api) = api()
    {
        submit_ends(api, frame);
        mark(api, frame, Kind::PresentStart);
        AT_CALL.store(frame, Relaxed);
    }
}

/// FAVELA (20/12): it has returned.
pub(crate) fn call_end() {
    let frame = AT_CALL.swap(0, Relaxed);
    if frame != 0
        && let Some(api) = api()
    {
        mark(api, frame, Kind::PresentEnd);
        CALLED.store(frame, Relaxed);
    }
}

/// The present [`present_begin`] opened has been made.
pub(crate) fn present_end(frame: u64) {
    // (one that did not come to the swap chain's is marked here)
    call_begin();
    AT_CALL.store(0, Relaxed);
    live(frame, Place::Returned);
    // (All of the frame's lists are with the card, our own copy of it to the back buffer too.)
    if frame != 0 && ours() {
        crate::reflexlead::whole(frame);
    }
    if frame != 0
        && CALLED.load(Relaxed) != frame
        && let Some(api) = api()
    {
        mark(api, frame, Kind::PresentEnd);
    }
}

/// The log's line of what was counted since the last, while the mode is on.
pub(crate) fn line() {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let sleeps = SLEEPS.swap(0, Relaxed);
    let slept = SLEPT_US.swap(0, Relaxed);
    // (FAVELA 19/12: at info with the frame's chain, for a release's log.)
    let text = format!(
        "Reflex since the last line: {} sleeps before a game tick, {:.1} ms on average, the longest {:.1} ms; presents with a tick's frame number {} and with one of their own {}; built frames the render thread did not begin {} and posted ones the submit thread did not {}; calls refused {}; sleeps cut short {}, of them not asked for behind one still under way {}",
        sleeps,
        slept as f64 / 1e3 / sleeps.max(1) as f64,
        LONGEST_US.swap(0, Relaxed) as f64 / 1e3,
        OF_A_TICK.swap(0, Relaxed),
        OF_THEIR_OWN.swap(0, Relaxed),
        NOT_BEGUN.swap(0, Relaxed),
        NOT_RUN.swap(0, Relaxed),
        REFUSED.swap(0, Relaxed),
        CUT.swap(0, Relaxed),
        BEHIND.swap(0, Relaxed),
    );
    if crate::framechain::on() {
        tracing::info!(target: "larp_gpu::host", "{text}");
    } else {
        tracing::debug!("{text}");
    }
    pace_line();
    room_line();
    if let Some(text) = crate::reflexlead::line() {
        tracing::info!(target: "larp_gpu::host", "{text} (LARP_PARALLEL_COMPUTE)");
    }
}
