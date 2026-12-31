//! FAVELA (20/12): the limit on Reflex's sleep that chooses itself
//! (`reflex_sleep_limit = auto`, [`super::sleep_limit`]).
//!
//! The driver holds each game tick until about the last frame's present, and
//! the title's first submission comes some 11 ms after its tick begins: in
//! heavy scenes the card stands empty for those milliseconds at every frame.
//! A limit on the sleep gives them back and costs latency, so it is worth
//! having only where the frame does get shorter. This decides that from three
//! numbers of each tick: the time since the tick before, how long the card
//! had nothing of ours to run ([`super::tickhold`] follows it), and how long
//! the driver slept.
//!
//! - Watching: no limit. Where the card stands empty and the sleep is long
//!   for two windows, it tries the lowest limit.
//! - Trying: the frame must get shorter by enough, or the limit goes away and
//!   is not tried again for a while, longer each time.
//! - Holding: the limit climbs, for the latency, as long as the frame does
//!   not get longer by it, and comes down where the card stands empty again.
//!   Where it no longer cuts any sleep it goes away.
//!
//! From FAVELA's engine, `crates/larp-gpu/src/reflexauto.rs` (GPL-3.0-or-later), unchanged.

/// Ticks in a window: everything is decided on a window's numbers.
const WINDOW: usize = 16;
/// The lowest limit, measured: 10 ms gained nothing over 15 and cost more.
pub(crate) const LOWEST_US: u64 = 15_000;
/// The highest: above it the driver's own sleep is as good.
const HIGHEST_US: u64 = 30_000;
const STEP_US: u64 = 2_000;
/// The card's empty time per frame from which a limit is tried, from which a
/// held one comes down, and under which it climbs without waiting. (The first
/// was 5 ms: in the game the posto stood at 6 ms in one run and at 4 in
/// another, with the same frame and sleep, and the second was never tried.
/// A try that gives nothing is taken back, so a low one costs little.)
const HUNGRY_US: u64 = 3_000;
const SHORT_US: u64 = 4_000;
const FED_US: u64 = 2_000;
/// A sleep shorter than this is not worth a limit of [`LOWEST_US`].
const LONG_SLEEP_US: u64 = 20_000;
/// The least the frame must get shorter by for a try to be held.
const GAIN_US: u64 = 2_000;
/// The frame longer by this after a climb: the climb is taken back.
const LOSS_US: u64 = 700;
/// Windows without a try after one that gave nothing: at first and at most.
const REST: u32 = 16;
const REST_MOST: u32 = 256;
/// Windows between two climbs: in between, and after one taken back.
const CLIMB: u32 = 4;
const CLIMB_AGAIN: u32 = 16;
/// A tick this long after the one before is a load or a stop, not a frame.
const BREAK_US: u64 = 250_000;

/// What one tick tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tick {
    /// Since the tick before.
    pub(crate) interval_us: u64,
    /// Of it, the card with nothing of ours to run.
    pub(crate) idle_us: u64,
    /// The thread stood in the driver's sleep.
    pub(crate) slept_us: u64,
    /// The sleep was left before its end, or not asked for.
    pub(crate) cut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The frame's time of the window before, where that one was hungry.
    Watching { hungry: Option<u64> },
    /// Against the frame's time before.
    Trying { before: u64 },
    /// Windows until the next climb, and the frame's time before the last
    /// one where that is not judged yet.
    Holding { wait: u32, climbed: Option<u64> },
    Resting { left: u32 },
}

/// A change worth a line in the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// Held: the frame's time before and with the limit.
    Held { before: u64, with: u64 },
    /// Tried for nothing: the same two.
    Refused { before: u64, with: u64 },
    /// The limit cut no sleep any more.
    Released,
}

pub(crate) struct Auto {
    ticks: [Tick; WINDOW],
    count: usize,
    stage: Stage,
    /// 0: none.
    limit: u64,
    /// Windows to let pass after a change of the limit.
    settle: u32,
    rest: u32,
}

/// A window's.
struct Numbers {
    frame: u64,
    idle: u64,
    slept: u64,
    cuts: usize,
}

impl Auto {
    pub(crate) const fn new() -> Self {
        Self {
            ticks: [Tick { interval_us: 0, idle_us: 0, slept_us: 0, cut: false }; WINDOW],
            count: 0,
            stage: Stage::Watching { hungry: None },
            limit: 0,
            settle: 0,
            rest: REST,
        }
    }

    /// The limit for the next sleep, in microseconds; `None`: as long as the
    /// driver says.
    pub(crate) fn limit(&self) -> Option<u64> {
        (self.limit != 0).then_some(self.limit)
    }

    pub(crate) fn tick(&mut self, tick: Tick) -> Option<Said> {
        if tick.interval_us >= BREAK_US {
            self.count = 0;
            return None;
        }
        self.ticks[self.count] = tick;
        self.count += 1;
        if self.count < WINDOW {
            return None;
        }
        self.count = 0;
        if self.settle > 0 {
            self.settle -= 1;
            return None;
        }
        let numbers = self.numbers();
        self.window(&numbers)
    }

    fn numbers(&self) -> Numbers {
        let mut frames = self.ticks.map(|t| t.interval_us);
        frames.sort_unstable();
        let mean = |of: fn(&Tick) -> u64| self.ticks.iter().map(of).sum::<u64>() / WINDOW as u64;
        Numbers {
            // (the middle one: a hitch is not the frame's time)
            frame: (frames[WINDOW / 2 - 1] + frames[WINDOW / 2]) / 2,
            idle: mean(|t| t.idle_us.min(t.interval_us)),
            slept: mean(|t| t.slept_us),
            cuts: self.ticks.iter().filter(|t| t.cut).count(),
        }
    }

    fn set(&mut self, limit: u64) {
        self.limit = limit;
        self.settle = 1;
    }

    fn window(&mut self, now: &Numbers) -> Option<Said> {
        match self.stage {
            Stage::Watching { hungry } => {
                let is = now.idle >= HUNGRY_US && now.slept >= LONG_SLEEP_US;
                self.stage = match hungry {
                    Some(before) if is => {
                        self.set(LOWEST_US);
                        Stage::Trying { before: (before + now.frame) / 2 }
                    }
                    _ => Stage::Watching { hungry: is.then_some(now.frame) },
                };
                None
            }
            Stage::Trying { before } => {
                let with = now.frame;
                if before.saturating_sub(with) >= GAIN_US.max(before / 20) {
                    self.rest = REST;
                    self.stage = Stage::Holding { wait: 0, climbed: None };
                    Some(Said::Held { before, with })
                } else {
                    self.stage = Stage::Resting { left: self.rest };
                    self.rest = (self.rest * 2).min(REST_MOST);
                    self.set(0);
                    Some(Said::Refused { before, with })
                }
            }
            Stage::Resting { left } => {
                self.stage = if left > 1 { Stage::Resting { left: left - 1 } } else { Stage::Watching { hungry: None } };
                None
            }
            Stage::Holding { wait, climbed } => self.hold(now, wait, climbed),
        }
    }

    fn hold(&mut self, now: &Numbers, wait: u32, climbed: Option<u64>) -> Option<Said> {
        // (before the cuts: a climb past the driver's own sleep cuts nothing,
        // and where it cost the frame's gain it is taken back, not let go)
        let longer = climbed.is_some_and(|before| now.frame > before + LOSS_US);
        if now.cuts <= 1 && !longer {
            self.stage = Stage::Watching { hungry: None };
            self.set(0);
            return Some(Said::Released);
        }
        if longer || (now.idle >= SHORT_US && self.limit > LOWEST_US) {
            self.set(self.limit.saturating_sub(STEP_US).max(LOWEST_US));
            self.stage = Stage::Holding { wait: CLIMB_AGAIN, climbed: None };
            return None;
        }
        let mut wait = wait.saturating_sub(1);
        if climbed.is_some() && now.idle >= FED_US {
            wait = CLIMB;
        }
        let mut climbed = None;
        if wait == 0 && self.limit < HIGHEST_US {
            climbed = Some(now.frame);
            self.set((self.limit + STEP_US).min(HIGHEST_US));
        }
        self.stage = Stage::Holding { wait, climbed };
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scene, as the rulers of 20/12 measured them: the driver's own sleep,
    /// the frame with it, the frame with a low limit, the limit from which the
    /// frame grows toward the first, and the card's empty time with a low
    /// limit and with the whole sleep. (The knee and the empty times of the
    /// posto and the rodovia are guesses.)
    #[derive(Clone, Copy)]
    struct Scene {
        sleep: u64,
        frame: u64,
        best: u64,
        knee: u64,
        idle: [u64; 2],
    }

    const PATIO: Scene = Scene { sleep: 34_000, frame: 45_800, best: 35_400, knee: 25_000, idle: [1_500, 10_300] };
    const POSTO: Scene = Scene { sleep: 27_000, frame: 37_000, best: 29_700, knee: 19_000, idle: [1_500, 8_000] };
    const RODOVIA: Scene = Scene { sleep: 18_200, frame: 28_300, best: 27_600, knee: 17_000, idle: [2_500, 3_000] };

    impl Scene {
        fn tick(&self, limit: Option<u64>, n: u64) -> Tick {
            let slept = limit.unwrap_or(u64::MAX).min(self.sleep);
            let over = slept.saturating_sub(self.knee);
            let part = |low: u64, high: u64| low + (high - low) * over / (self.sleep - self.knee);
            // (a frame is never twice the same: up to 400 us either way)
            let noise = n * 7919 % 801;
            Tick {
                interval_us: part(self.best, self.frame) + noise - 400,
                idle_us: part(self.idle[0], self.idle[1]),
                slept_us: slept,
                cut: slept < self.sleep,
            }
        }
    }

    /// `windows` windows of `scene`: what was said, and the share of ticks
    /// whose sleep was cut.
    fn run(auto: &mut Auto, scene: Scene, windows: u64) -> (Vec<Said>, f64) {
        let ticks = windows * WINDOW as u64;
        let (mut said, mut cut) = (Vec::new(), 0_u64);
        for n in 0..ticks {
            let tick = scene.tick(auto.limit(), n);
            cut += u64::from(tick.cut);
            said.extend(auto.tick(tick));
        }
        (said, cut as f64 / ticks as f64)
    }

    #[test]
    fn the_patio_keeps_its_gain_at_the_highest_limit_that_has_it() {
        let mut auto = Auto::new();
        let (said, _) = run(&mut auto, PATIO, 5);
        assert!(matches!(said[..], [Said::Held { .. }]), "{said:?}");
        run(&mut auto, PATIO, 60);
        let mut worst = 0;
        for n in 0..200 * WINDOW as u64 {
            let tick = PATIO.tick(auto.limit(), n);
            worst = worst.max(tick.interval_us);
            assert_eq!(auto.tick(tick), None);
            let limit = auto.limit().unwrap();
            assert!((23_000..=27_000).contains(&limit), "{limit}");
        }
        assert!(worst < PATIO.best + 3_000, "{worst}");
    }

    #[test]
    fn the_road_has_no_limit_and_gets_its_latency_back() {
        let mut auto = Auto::new();
        assert_eq!(run(&mut auto, RODOVIA, 100), (vec![], 0.0));
        // Into it from the patio.
        run(&mut auto, PATIO, 60);
        assert!(auto.limit().is_some());
        assert_eq!(run(&mut auto, RODOVIA, 20).0, [Said::Released]);
        assert_eq!(run(&mut auto, RODOVIA, 200), (vec![], 0.0));
        // And even from the lowest limit, where every sleep is cut.
        auto.limit = LOWEST_US;
        auto.stage = Stage::Holding { wait: 0, climbed: None };
        assert_eq!(run(&mut auto, RODOVIA, 40).0, [Said::Released]);
    }

    #[test]
    fn a_limit_that_gives_nothing_is_tried_ever_less() {
        // The card empty and the sleep long, but the frame the processor's.
        let held = Scene { sleep: 26_000, frame: 33_000, best: 32_600, knee: 20_000, idle: [8_500, 9_000] };
        let mut auto = Auto::new();
        let (said, cut) = run(&mut auto, held, 1000);
        assert!(said.iter().all(|s| matches!(s, Said::Refused { .. })), "{said:?}");
        assert!((4..=8).contains(&said.len()), "{}", said.len());
        assert!(cut < 0.03, "{cut}");
    }

    #[test]
    fn scenes_after_one_another_change_it_a_bounded_number_of_times() {
        let mut auto = Auto::new();
        let mut said = Vec::new();
        for scene in [PATIO, RODOVIA, POSTO, RODOVIA, PATIO] {
            said.extend(run(&mut auto, scene, 100).0);
        }
        assert!(said.len() <= 8, "{said:?}");
        assert!(auto.limit().is_some());
    }

    /// The posto as one run of 20/12 had it: 36 ms, 26 of sleep, the card
    /// empty for 4 only (and 31 ms with the limit, in the run before).
    #[test]
    fn four_empty_milliseconds_are_worth_a_try() {
        let scene = Scene { sleep: 26_000, frame: 36_200, best: 30_900, knee: 19_000, idle: [700, 4_000] };
        let mut auto = Auto::new();
        let (said, _) = run(&mut auto, scene, 300);
        assert!(matches!(said[..], [Said::Held { .. }]), "{said:?}");
        assert!(auto.limit().is_some());
    }

    /// The gain lost only in the last step, past the driver's own sleep: the
    /// limit goes back under it, and is not let go and tried anew for ever.
    #[test]
    fn a_climb_past_the_sleep_that_costs_the_gain_is_taken_back() {
        let scene = Scene { sleep: 22_500, frame: 37_000, best: 30_000, knee: 21_500, idle: [1_500, 8_000] };
        let mut auto = Auto::new();
        let (said, _) = run(&mut auto, scene, 300);
        assert!(matches!(said[..], [Said::Held { .. }]), "{said:?}");
        assert!(auto.limit().is_some());
    }

    #[test]
    fn the_limit_stays_in_its_bounds() {
        let mut auto = Auto::new();
        for n in 0..20_000_u64 {
            let mix = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
            auto.tick(Tick {
                interval_us: 8_000 + mix % 60_000,
                idle_us: mix % 20_000,
                slept_us: mix % 40_000,
                cut: !mix.is_multiple_of(3),
            });
            assert!(auto.limit().is_none_or(|l| (LOWEST_US..=HIGHEST_US).contains(&l)));
        }
    }

    #[test]
    fn a_load_is_no_frame() {
        let mut auto = Auto::new();
        run(&mut auto, PATIO, 60);
        let limit = auto.limit();
        for _ in 0..100 {
            let load = Tick { interval_us: 900_000, idle_us: 900_000, slept_us: 0, cut: false };
            assert_eq!(auto.tick(load), None);
        }
        assert_eq!(auto.limit(), limit);
    }
}
