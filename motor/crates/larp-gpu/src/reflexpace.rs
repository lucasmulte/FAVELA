//! FAVELA (20/12): a sleep of our own before the game tick, in place of the
//! driver's (`LARP_REFLEX_PACE=1`, `LARP_REFLEX_STEP=1`, [`crate::reflex`]).
//!
//! The driver lets a tick go some milliseconds after the last frame's
//! present. Where the title's update is long, the render thread and the card
//! then stand empty for as long as it runs: the frames go one behind the
//! other. A sleep shorter by that empty time overlaps them.
//!
//! The first pace (measured 20/12, log p24a) held a wait of the update for
//! the render thread, by what the update takes itself, and took that time
//! anew whenever the card stood empty for 2 ms. But the card stands empty
//! 1.6 to 2.4 ms a frame between submissions, however full its queue: the
//! time took the wait in (10.9 to 33 ms in 70 s) and the sleep went to
//! nothing. And no wait of the update tells of the frames behind it: from the
//! first five seconds on each stood 30 ms before the submit thread, which
//! stood 26 ms of each frame in the present, waiting for the card.
//!
//! So this holds what is wanted: the latency. Every frame that the card has
//! finished tells how long it took from its tick's start to its present and
//! to the card's end of it. Under the driver's sleep no frame waits for
//! another, and there alone both are taken as the reference. What a frame
//! takes over it is waiting, wherever it waited; [`TARGET_US`] of it keep the
//! card fed, and the time from tick to tick (the step) follows what there is
//! more or less. A reference that does not fit any more cannot be told from
//! a wait, so it is never adjusted: where the gain is gone the driver's
//! sleep is back, and the reference taken anew under it.
//!
//! The step counts from the tick before's start (`LARP_REFLEX_STEP`: ticks
//! stand on an even grid, whatever the update and the frame heaps' flip did)
//! or makes the sleep as long as the step less the update's own time
//! (`LARP_REFLEX_PACE`).

/// Ticks in a window.
const WINDOW: usize = 16;
/// How much longer than under the driver's sleep a frame is to take to the
/// card's end of it: enough that the card has the next one when it is done.
pub(crate) const TARGET_US: i64 = 4_000;
/// Of what a frame is off, the part the next step is longer or shorter by
/// (1/4: a step is seen two or three ticks later, more would swing), and its
/// bounds.
const PART: i64 = 4;
const SHORTER_US: i64 = 1_000;
const LONGER_US: i64 = 8_000;
/// The part that stays in the step (1/32), and the most a frame counts for.
const STAYS: i64 = 32;
const COUNTS_US: i64 = 2_000;
/// The shortest step.
const LEAST_US: i64 = 8_000;
/// The card's empty time per frame from which the pace begins, and from which
/// the step is shortened at once while nothing waits.
const HUNGRY_US: i64 = 3_000;
const EMPTY_US: i64 = 2_000;
/// More than the target by the first with the card empty for the second: the
/// reference is old. (3 ms would be 2 between submissions, which are the
/// scene's, and one hitch of 19 ms in the window: in the model's hour that
/// gave up a good reference 60 times.)
const OLD_US: i64 = 1_000;
const OLD_EMPTY_US: i64 = 4_500;
/// The most the step is shortened by at once (where the render thread is the
/// longest, most of the card's empty time is no sleep's to give).
const CUT_US: i64 = 10_000;
/// This much waiting in this many frames in a row: the latency has run away
/// (a step grown short in a light scene, then a heavy one). Not waited for
/// the window's end, nor for the step to come back by its parts. (In the
/// model's hour a hitch of 19 ms leaves 7 such frames at the most.)
const AWAY_US: i64 = 20_000;
const AWAY: u32 = 12;
/// The frames, less what they are seen to wait, shorter than the reference by
/// this: it is of a heavier scene, and would let them wait for the rest.
const LIGHTER_US: i64 = 9_000;
/// A pace given up before it had this many windows counts as one that gave
/// nothing, so that no scene is gone back and forth in.
const KEPT: u32 = 8;
/// Windows in a row with the gain gone, or the reference old, before the
/// driver's sleep is back.
const LOST: u32 = 2;
/// Frames a window must have for a reference.
const SEEN: usize = WINDOW / 2;
/// The least the frame must get shorter by.
const GAIN_US: i64 = 1_000;
/// Windows with the driver's sleep after a pace that gave nothing.
const REST: u32 = 16;
const REST_MOST: u32 = 256;
/// A tick this long after the one before is a load or a stop.
const BREAK_US: i64 = 250_000;

/// A frame the card has finished, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// From its tick's start, the sleep over, to the title's present.
    pub(crate) late: i64,
    /// And to the card's end of its picture; 0: not known.
    pub(crate) done: i64,
    /// It stood before the submit thread, which was in the frame before.
    pub(crate) queued: i64,
    /// The submit thread stood in its present.
    pub(crate) stood: i64,
}

/// What one tick tells, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tick {
    /// Since the tick before.
    pub(crate) interval: i64,
    /// Of it, the card with nothing of ours to run.
    pub(crate) idle: i64,
    /// The sleep before the tick.
    pub(crate) slept: i64,
    /// From the sleep's end to the frame heaps' flip.
    pub(crate) update: i64,
    /// The last frame finished, where there is a new one.
    pub(crate) seen: Option<Seen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Watching { hungry: bool },
    /// The frame's time before, until the first window has been judged, and
    /// windows in a row with nothing gained.
    Pacing { before: i64, judged: bool, lost: u32 },
    Resting { left: u32 },
}

/// A change worth a line in the log; times in microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// Ours begins with this step; the reference.
    Begun { step: i64, own: i64, late: i64, done: i64 },
    /// The first window: the frame before and with.
    Held { before: i64, with: i64 },
    /// It gave nothing: the same two.
    Refused { before: i64, with: i64 },
    /// The gain is gone, the reference old or the latency away: the same two.
    Released { before: i64, with: i64 },
}

/// The middle values under the driver's sleep.
#[derive(Clone, Copy, Debug)]
struct Reference {
    /// The update with nothing to wait for, and the tick's time beside it and
    /// the sleep.
    own: i64,
    rest: i64,
    late: i64,
    done: i64,
    stood: i64,
}

impl Reference {
    /// What `seen` waited.
    fn over(&self, seen: &Seen) -> i64 {
        let late = seen.late - self.late;
        if seen.done != 0 && self.done != 0 { late.max(seen.done - self.done) } else { late + (seen.stood - self.stood).max(0) }
    }
}

pub(crate) struct Pace {
    /// Whether the step counts from the tick before's start.
    pub(crate) even: bool,
    ticks: [Tick; WINDOW],
    count: usize,
    stage: Stage,
    /// The step from tick to tick that stays, and what the last frame seen
    /// was over the reference.
    step: i64,
    over: i64,
    reference: Reference,
    rest: u32,
    settle: u32,
    /// Frames in a row over [`AWAY_US`], and windows ours has had.
    away: u32,
    kept: u32,
}

/// A window's.
struct Numbers {
    frame: i64,
    update: i64,
    idle: i64,
    slept: i64,
}

/// For the log's line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Now {
    pub(crate) step: i64,
    pub(crate) own: i64,
    pub(crate) late: i64,
    pub(crate) over: i64,
}

fn middle(of: &mut [i64]) -> i64 {
    of.sort_unstable();
    let n = of.len();
    if n == 0 { 0 } else { (of[(n - 1) / 2] + of[n / 2]) / 2 }
}

impl Pace {
    pub(crate) const fn new() -> Self {
        Self {
            even: false,
            ticks: [Tick { interval: 0, idle: 0, slept: 0, update: 0, seen: None }; WINDOW],
            count: 0,
            stage: Stage::Watching { hungry: false },
            step: 0,
            over: 0,
            reference: Reference { own: 0, rest: 0, late: 0, done: 0, stood: 0 },
            rest: REST,
            settle: 0,
            away: 0,
            kept: 0,
        }
    }

    fn pacing(&self) -> bool {
        matches!(self.stage, Stage::Pacing { .. })
    }

    /// The next step.
    fn next(&self) -> i64 {
        self.step + ((self.over - TARGET_US) / PART).clamp(-SHORTER_US, LONGER_US)
    }

    /// Our sleep before the tick that comes `since` after the start of the
    /// one before, in microseconds; `None`: the driver's.
    pub(crate) fn sleep(&self, since: i64) -> Option<u64> {
        let gone = if self.even { since } else { self.reference.own + self.reference.rest };
        self.pacing().then(|| (self.next() - gone).max(0) as u64)
    }

    pub(crate) fn now(&self) -> Option<Now> {
        let of = self.reference;
        self.pacing().then(|| Now { step: self.next(), own: of.own, late: of.late, over: self.over })
    }

    pub(crate) fn tick(&mut self, tick: Tick) -> Option<Said> {
        if tick.interval >= BREAK_US {
            self.count = 0;
            self.watch();
            return None;
        }
        if let (Stage::Pacing { before, .. }, Some(seen)) = (self.stage, &tick.seen) {
            self.over = self.reference.over(seen);
            let off = (self.over - TARGET_US).clamp(-COUNTS_US, COUNTS_US);
            self.step = (self.step + off / STAYS).clamp(LEAST_US, before.max(LEAST_US));
            self.away = if self.over > AWAY_US { self.away + 1 } else { 0 };
            if self.away >= AWAY {
                self.count = 0;
                return Some(self.release(before, tick.interval));
            }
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

    /// No frame for `us`: from [`BREAK_US`] on a stop, as one long tick is.
    pub(crate) fn silent(&mut self, us: i64) {
        if us >= BREAK_US {
            self.count = 0;
            self.watch();
        }
    }

    fn watch(&mut self) {
        if self.pacing() {
            self.settle = 1;
        }
        // (one under way would have frames from before the stop in it)
        if !matches!(self.stage, Stage::Resting { .. }) {
            self.stage = Stage::Watching { hungry: false };
        }
    }

    /// The driver's sleep is back: to take the reference anew, or for longer
    /// where ours did not last.
    fn release(&mut self, before: i64, with: i64) -> Said {
        if self.kept < KEPT {
            self.give_up();
        } else {
            self.watch();
        }
        Said::Released { before, with }
    }

    fn give_up(&mut self) {
        self.stage = Stage::Resting { left: self.rest };
        self.rest = (self.rest * 2).min(REST_MOST);
        self.settle = 1;
    }

    fn numbers(&self) -> Numbers {
        let middle = |of: fn(&Tick) -> i64| middle(&mut self.ticks.each_ref().map(of));
        let mean = |of: fn(&Tick) -> i64| self.ticks.iter().map(of).sum::<i64>() / WINDOW as i64;
        Numbers {
            frame: middle(|t| t.interval),
            update: middle(|t| t.update),
            idle: mean(|t| t.idle.min(t.interval)),
            slept: mean(|t| t.slept),
        }
    }

    /// The middle of `of` over the window's frames seen, and how many.
    fn seen(&self, of: impl Fn(&Seen) -> i64) -> (i64, usize) {
        let (mut all, mut n) = ([0; WINDOW], 0);
        for seen in self.ticks.iter().filter_map(|t| t.seen.as_ref()) {
            all[n] = of(seen);
            n += 1;
        }
        (middle(&mut all[..n]), n)
    }

    /// The middle of the card's ends known; 0 where most are not (those count
    /// for nothing: between them and the others would be half a frame).
    fn done(&self) -> i64 {
        let (mut all, mut n) = ([0; WINDOW], 0);
        for seen in self.ticks.iter().filter_map(|t| t.seen.as_ref()).filter(|s| s.done != 0) {
            all[n] = seen.done;
            n += 1;
        }
        if n < SEEN { 0 } else { middle(&mut all[..n]) }
    }

    fn window(&mut self, now: &Numbers) -> Option<Said> {
        match self.stage {
            Stage::Watching { hungry } => {
                let (late, frames) = self.seen(|s| s.late);
                let is = now.idle >= HUNGRY_US && now.slept > now.idle && frames >= SEEN;
                if !(is && hungry) {
                    self.stage = Stage::Watching { hungry: is };
                    return None;
                }
                let of = Reference {
                    own: now.update,
                    rest: (now.frame - now.slept - now.update).max(0),
                    late,
                    done: self.done(),
                    stood: self.seen(|s| s.stood).0,
                };
                (self.reference, self.over) = (of, TARGET_US);
                self.step = (now.frame - now.idle.min(CUT_US)).max(LEAST_US);
                (self.away, self.kept) = (0, 0);
                self.settle = 1;
                self.stage = Stage::Pacing { before: now.frame, judged: false, lost: 0 };
                Some(Said::Begun { step: self.step, own: of.own, late, done: of.done })
            }
            Stage::Resting { left } => {
                self.stage = if left > 1 { Stage::Resting { left: left - 1 } } else { Stage::Watching { hungry: false } };
                None
            }
            Stage::Pacing { before, judged, lost } => self.pace(now, before, judged, lost),
        }
    }

    fn pace(&mut self, now: &Numbers, before: i64, judged: bool, lost: u32) -> Option<Said> {
        let gave = before - now.frame >= GAIN_US;
        if !judged && !gave {
            self.give_up();
            return Some(Said::Refused { before, with: now.frame });
        }
        let of = self.reference;
        let (over, frames) = self.seen(|s| of.over(s));
        let old = now.idle >= OLD_EMPTY_US && over > TARGET_US + OLD_US;
        // What waits before the submit thread and in the update is seen as it
        // is, whatever the reference says.
        let waits = self.seen(|s| s.queued).0 + (now.update - of.own).max(0);
        let lighter = frames > 0 && self.seen(|s| s.late).0 - waits < of.late - LIGHTER_US;
        self.kept = self.kept.saturating_add(1);
        // (no frame seen: there is nothing to hold the latency by)
        let lost = if !gave || old || lighter || frames == 0 { lost + 1 } else { 0 };
        if lost >= LOST {
            return Some(self.release(before, now.frame));
        }
        if self.kept == KEPT {
            self.rest = REST;
        }
        // It may only come down: an update that got longer looks as one that
        // waits.
        self.reference.own = of.own.min(now.update);
        if now.idle >= EMPTY_US && over < TARGET_US && frames > 0 {
            self.step = (self.step - (now.idle / 2).min(CUT_US / 4)).max(LEAST_US);
        }
        self.stage = Stage::Pacing { before, judged: true, lost };
        if judged {
            return None;
        }
        Some(Said::Held { before, with: now.frame })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card's empty time of P-Ritmo1 (20/12, log p24a), one figure a
    /// second from our sleep's begin at 15:01:41 on, in tenths of a ms: what
    /// it stands empty between submissions however full its queue.
    const RITMO1_IDLE: [i64; 78] = [
        26, 22, 26, 21, 22, 19, 17, 15, 13, 15, 13, 12, 11, 14, 15, 17, 18, 18, 17, 19, 20, 18, 21, 19, 18, 22, 22, 23, 20, 18,
        19, 16, 16, 17, 18, 18, 19, 21, 20, 22, 17, 15, 18, 22, 21, 17, 19, 17, 20, 16, 20, 20, 22, 20, 22, 20, 19, 21, 17, 21,
        26, 29, 23, 20, 26, 20, 27, 20, 24, 21, 22, 20, 21, 22, 22, 25, 23, 18,
    ];

    /// The title's threads and the card one behind the other, with the times
    /// of 20/12 (`LARP_FRAME_CHAIN`, log p24a), in microseconds: the update
    /// thread flips once the render thread is free; that one records the
    /// frame and ends with the submit thread's present before; the submit
    /// thread stands in a present until the card has the frame before; the
    /// card runs what it is sent in order. Let run free it gives what the log
    /// has of it: 77 ms from the tick to the present, 29 of them before the
    /// submit thread, 26 in the present.
    struct Pipe {
        own: i64,
        render: i64,
        card: i64,
        /// Either way, of `own` and `render`.
        jump: i64,
        /// A present returns at a multiple of this (0: at once).
        vsync: i64,
        /// Added to every 19th or 20th frame's `render`, as in every arm.
        hitch: i64,
        seed: u64,
        n: i64,
        now: i64,
        render_free: i64,
        submit_free: i64,
        card_free: i64,
        present: i64,
    }

    /// What became of one tick.
    #[derive(Clone, Copy, Debug)]
    #[allow(dead_code, reason = "not every test reads all")]
    struct Went {
        came: i64,
        awake: i64,
        flip: i64,
        begun: i64,
        present: i64,
        returned: i64,
        landed: i64,
        idle: i64,
    }

    impl Pipe {
        fn new() -> Self {
            Self {
                own: 9_500,
                render: 27_200,
                card: 35_000,
                jump: 2_500,
                vsync: 0,
                hitch: 19_000,
                seed: 1,
                n: 0,
                now: 0,
                render_free: 0,
                submit_free: 0,
                card_free: 0,
                present: 0,
            }
        }

        fn jump(&mut self, most: i64) -> i64 {
            let mut one = || {
                self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (self.seed >> 33) as i64 % (2 * most + 1) - most
            };
            (one() + one()) / 2
        }

        /// The driver's sleep of the tick that comes now: to 3.9 ms after the
        /// last present.
        fn driver(&self) -> i64 {
            (self.present + 3_900 - self.now).max(0)
        }

        fn tick(&mut self, slept: i64) -> Went {
            self.n += 1;
            let bubble = RITMO1_IDLE[(self.n / 27) as usize % RITMO1_IDLE.len()] * 100;
            let (came, awake) = (self.now, self.now + slept);
            let own = self.own + self.jump(self.jump);
            let hitch = if self.n * 2 / 39 != (self.n - 1) * 2 / 39 { self.hitch } else { 0 };
            let render = self.render + self.jump(self.jump) + hitch;
            let flip = (awake + own).max(self.render_free);
            let posted = flip + 1_700;
            let recorded = (posted + render).max(self.submit_free);
            let begun = posted.max(self.submit_free);
            let present = recorded.max(begun + 10_400);
            let mut returned = (present + 700).max(self.card_free);
            if self.vsync != 0 {
                returned = (returned + self.vsync - 1) / self.vsync * self.vsync;
            }
            let (mut idle, mut card) = (bubble, self.card_free + bubble);
            for send in 0..8 {
                let sent = begun + 3_000 + (present - begun - 3_000) * send / 7;
                idle += (sent - card).max(0);
                card = card.max(sent) + self.card / 8;
            }
            (self.render_free, self.submit_free, self.card_free) = (recorded, returned, card);
            self.present = present;
            self.now = (flip + 1_100).max(awake);
            Went { came, awake, flip, begun: begun - posted, present, returned, landed: card, idle }
        }
    }

    impl Went {
        fn seen(&self) -> Seen {
            Seen {
                late: self.present - self.awake,
                done: self.landed - self.awake,
                queued: self.begun,
                stood: self.returned - self.present,
            }
        }
    }

    struct Title {
        pace: Pace,
        pipe: Pipe,
        flying: std::collections::VecDeque<Went>,
        said: Vec<Said>,
        /// Whether the card's end of a frame is known.
        done: bool,
    }

    /// Means over the second half of a run; `even`: how far one frame's time
    /// at the card is from the one before, the middle of it.
    #[derive(Debug)]
    struct Ran {
        frame: i64,
        late: i64,
        update: i64,
        slept: i64,
        stood: i64,
        idle: i64,
        even: i64,
        paced: f64,
    }

    impl Title {
        fn new(even: bool) -> Self {
            let mut pace = Pace::new();
            pace.even = even;
            Self { pace, pipe: Pipe::new(), flying: Default::default(), said: Vec::new(), done: true }
        }

        fn run(&mut self, ticks: usize) -> Ran {
            let (mut sums, mut paced, mut lands) = ([0_i64; 6], 0, Vec::new());
            let mut woke = self.pipe.now;
            for i in 0..ticks {
                let ours = self.pace.sleep(self.pipe.now - woke);
                let slept = ours.map_or(self.pipe.driver(), |s| s as i64);
                let went = self.pipe.tick(slept);
                woke = went.awake;
                self.flying.push_back(went);
                let mut seen = None;
                while let Some(first) = self.flying.front()
                    && first.landed.max(first.returned) <= self.pipe.now
                {
                    seen = self.flying.pop_front().map(|w| w.seen());
                }
                if let Some(seen) = &mut seen
                    && !self.done
                {
                    seen.done = 0;
                }
                let interval = self.pipe.now - went.came;
                let update = went.flip - went.awake;
                self.said.extend(self.pace.tick(Tick { interval, idle: went.idle, slept, update, seen }));
                if i >= ticks / 2 {
                    let one = went.seen();
                    for (sum, one) in sums.iter_mut().zip([interval, one.late, update, slept, one.stood, went.idle]) {
                        *sum += one;
                    }
                    paced += usize::from(ours.is_some());
                    lands.push(went.landed);
                }
            }
            let half = ticks - ticks / 2;
            let [frame, late, update, slept, stood, idle] = sums.map(|s| s / half as i64);
            let times: Vec<i64> = lands.windows(2).map(|w| w[1] - w[0]).collect();
            let even = middle(&mut times.windows(2).map(|w| (w[1] - w[0]).abs()).collect::<Vec<_>>());
            Ran { frame, late, update, slept, stood, idle, even, paced: paced as f64 / half as f64 }
        }
    }

    const BOTH: [bool; 2] = [false, true];

    /// The run of 20/12 again (P-Ritmo1): the time held for the update went
    /// from 10.9 to 33 ms, our sleep to nothing, and the tick came 77 ms
    /// before its present.
    #[test]
    fn the_run_of_2012_keeps_its_latency() {
        for even in BOTH {
            let mut title = Title::new(even);
            let ran = title.run(135 * 25);
            println!("{even}: {ran:?} {:?} {:?}", title.pace.now(), title.said);
            assert!(title.pace.now().is_some_and(|now| now.own < 12_000), "{:?}", title.pace.now());
            assert!(ran.late <= 45_000 && ran.frame <= 38_500, "{ran:?}");
            assert!(ran.stood < 3_000, "{ran:?}");
            assert_eq!(ran.paced, 1.0);
            assert!(matches!(title.said[..], [Said::Begun { .. }, Said::Held { .. }]), "{:?}", title.said);
        }
    }

    /// The model against the log: the driver's sleep, and the ticks let run.
    #[test]
    fn the_model_gives_the_logs_numbers() {
        let run = |free: bool| {
            let (mut pipe, mut frame, mut late) = (Pipe::new(), 0, 0);
            for n in 0..4_000 {
                let slept = if free { 500 } else { pipe.driver() };
                let went = pipe.tick(slept);
                if n >= 2_000 {
                    frame += pipe.now - went.came;
                    late += went.present - went.awake;
                }
            }
            (frame / 2_000, late / 2_000)
        };
        let (driver, free) = (run(false), run(true));
        println!("{driver:?} {free:?}");
        assert!((41_500..44_500).contains(&driver.0) && (37_000..41_000).contains(&driver.1), "{driver:?}");
        assert!((36_000..38_000).contains(&free.0) && (72_000..84_000).contains(&free.1), "{free:?}");
    }

    #[test]
    fn the_sleep_does_not_drift_in_an_hour() {
        for even in BOTH {
            let mut title = Title::new(even);
            let first = title.run(8_000);
            let last = title.run(100_000);
            assert!((first.slept - last.slept).abs() < 700, "{first:?} {last:?}");
            assert!(last.late <= 45_000, "{last:?}");
            assert!(title.said.len() <= 4, "{:?}", title.said);
        }
    }

    /// Times that jump about by more than the log's.
    #[test]
    fn a_restless_title_keeps_its_latency_and_most_of_the_gain() {
        for even in BOTH {
            for jump in [4_000, 7_000] {
                let mut title = Title::new(even);
                title.pipe.jump = jump;
                let ran = title.run(20_000);
                println!("{even} {jump}: {ran:?}, {} changes", title.said.len());
                assert!(ran.late <= 45_000 && ran.frame <= 39_500, "{ran:?}");
                assert!(title.said.len() <= 8, "{:?}", title.said);
            }
        }
    }

    /// The update, the render thread and the card each longer and back.
    #[test]
    fn it_follows_the_scene() {
        for even in BOTH {
            let mut title = Title::new(even);
            title.run(3_000);
            let scenes =
                [(13_500, 27_200, 35_000), (6_000, 27_200, 35_000), (9_500, 27_200, 35_000), (9_500, 19_000, 27_000), (9_500, 27_200, 35_000)];
            for (own, render, card) in scenes {
                (title.pipe.own, title.pipe.render, title.pipe.card) = (own, render, card);
                let ran = title.run(4_000);
                println!("{even} {own} {render} {card}: {ran:?}");
                assert!(ran.frame < card + 3_800, "{ran:?}");
                // (by itself: the update, the hand-over, the render with its share of hitches)
                assert!(ran.late < own + 1_700 + render + 1_000 + 5_000, "{ran:?}");
            }
            // (the reference is taken anew where the scene is another)
            assert!(title.said.len() <= 24, "{:?}", title.said);
        }
    }

    /// Without the card's end of the frames the present and its wait do.
    #[test]
    fn the_latency_is_held_without_the_cards_end() {
        for even in BOTH {
            let mut title = Title::new(even);
            title.done = false;
            let ran = title.run(8_000);
            println!("{even}: {ran:?}");
            assert!(ran.late <= 46_000 && ran.frame < 40_000, "{ran:?}");
        }
    }

    /// The card is the longest by far: nothing to gain, the driver's sleep.
    #[test]
    fn a_full_card_keeps_the_drivers_sleep() {
        let mut title = Title::new(true);
        title.pipe.card = 46_000;
        let ran = title.run(10_000);
        assert_eq!((title.said.len(), ran.paced), (0, 0.0), "{:?}", title.said);
    }

    /// The card empty, but the frame is the processor's: no sleep helps.
    #[test]
    fn a_pace_that_gives_nothing_is_tried_ever_less() {
        let mut pace = Pace::new();
        let (mut said, mut paced) = (Vec::new(), 0);
        let seen = Some(Seen { late: 38_000, done: 50_000, queued: 0, stood: 700 });
        for _ in 0..16_000 {
            let ours = pace.sleep(0);
            paced += i32::from(ours.is_some());
            let slept = ours.map_or(20_000, |s| s as i64);
            said.extend(pace.tick(Tick { interval: 33_000, idle: 8_000, slept, update: 11_000, seen }));
        }
        let refused = said.iter().filter(|s| matches!(s, Said::Refused { .. })).count();
        assert!((4..=9).contains(&refused) && said.len() <= 2 * refused + 1, "{said:?}");
        assert!(paced < 500, "{paced}");
    }

    /// Frames that stay longer than the reference with the card empty: they
    /// do not wait, and the reference is taken anew under the driver's sleep,
    /// not from them.
    #[test]
    fn an_old_reference_gives_the_drivers_sleep_back() {
        let mut title = Title::new(true);
        title.run(3_000);
        let late = title.pace.reference.late;
        let seen = Some(Seen { late: late + 12_000, done: 70_000, queued: 0, stood: 700 });
        let said = (0..4 * WINDOW).find_map(|_| {
            let said = title.pace.tick(Tick { interval: 37_000, idle: 5_000, slept: 20_000, update: 15_000, seen });
            assert_eq!(title.pace.reference.late, late);
            said
        });
        assert!(matches!(said, Some(Said::Released { .. })), "{said:?}");
        assert_eq!(title.pace.sleep(0), None);
    }

    /// No frame seen any more: the latency is not held, so the pace ends.
    #[test]
    fn a_pace_that_sees_no_frames_ends() {
        let mut title = Title::new(false);
        title.run(3_000);
        for _ in 0..4 * WINDOW {
            title.pace.tick(Tick { interval: 37_000, idle: 1_800, slept: 24_000, update: 10_000, seen: None });
        }
        assert_eq!(title.pace.sleep(0), None);
    }

    #[test]
    fn a_load_gives_the_drivers_sleep_back() {
        let mut title = Title::new(false);
        title.run(3_000);
        assert!(title.pace.sleep(0).is_some());
        assert_eq!(title.pace.tick(Tick { interval: 900_000, ..Tick::default() }), None);
        assert_eq!(title.pace.sleep(0), None);
    }

    #[test]
    fn the_sleep_stays_in_its_bounds() {
        for even in BOTH {
            let mut pace = Pace::new();
            pace.even = even;
            for n in 0..50_000_u64 {
                let mix = (n.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as i64;
                let seen = (mix % 3 != 0).then_some(Seen { late: mix % 90_000, done: mix % 150_000, queued: mix % 40_000, stood: mix % 30_000 });
                pace.tick(Tick { interval: 8_000 + mix % 60_000, idle: mix % 20_000, slept: mix % 40_000, update: mix % 50_000, seen });
                assert!(pace.sleep(0).is_none_or(|s| (s as i64) <= 68_000 + LONGER_US), "{n}");
            }
        }
    }

    /// The title's update, render thread and card in a scene.
    type Scene = (i64, i64, i64);
    const PATIO: Scene = (9_500, 27_200, 35_000);

    impl Title {
        fn scene(&mut self, (own, render, card): Scene) {
            (self.pipe.own, self.pipe.render, self.pipe.card) = (own, render, card);
        }
    }

    /// The latency by the driver's sleep in a scene.
    fn drivers(scene: Scene, vsync: i64) -> i64 {
        let (mut pipe, mut late) = (Pipe::new(), 0);
        (pipe.own, pipe.render, pipe.card) = scene;
        pipe.vsync = vsync;
        for n in 0..4_000 {
            let slept = pipe.driver();
            let went = pipe.tick(slept);
            late += if n >= 2_000 { went.present - went.awake } else { 0 };
        }
        late / 2_000
    }

    /// A menu or a light scene and back: the reference of the heavy one does
    /// not stay (10 to 17 ms of waiting), and the step it was held by there
    /// does not let the ticks run where the heavy one is back (81 ms for 8 s).
    #[test]
    fn a_light_scene_and_back_does_not_let_the_latency_go() {
        for even in BOTH {
            for light in [(6_000, 10_000, 14_000), (2_000, 4_000, 6_000)] {
                let mut title = Title::new(even);
                title.run(3_000);
                title.scene(light);
                let ran = title.run(4_000);
                assert!(ran.late <= drivers(light, 0) + 6_000, "{even} {light:?}: {ran:?}");
                title.scene(PATIO);
                let ran = title.run(120);
                assert!(ran.late <= 47_000, "{even} {light:?}: {ran:?}");
                let ran = title.run(6_000);
                assert!(ran.late <= 45_000 && ran.frame <= 40_000, "{even} {light:?}: {ran:?}");
            }
        }
    }

    /// The card, or the render thread, all at once twice as long.
    #[test]
    fn a_sudden_drop_gives_the_drivers_latency_back() {
        for even in BOTH {
            for heavy in [(9_500, 27_200, 80_000), (9_500, 60_000, 35_000), (22_000, 40_000, 44_000)] {
                let mut title = Title::new(even);
                title.run(3_000);
                title.scene(heavy);
                let most = drivers(heavy, 0) + 6_000;
                title.run(40);
                for ticks in [80, 3_000] {
                    let ran = title.run(ticks);
                    assert!(ran.late <= most, "{even} {heavy:?} {ticks}: {ran:?}, {most}");
                }
            }
        }
    }

    /// Dynamic frame generation and the like: the card's work up and down
    /// every second or so.
    #[test]
    fn a_card_up_and_down_keeps_the_latency() {
        for even in BOTH {
            for every in [10, 30, 100] {
                let mut title = Title::new(even);
                let (mut late, mut turns) = (0, 0);
                for turn in 0..400 {
                    title.scene((9_500, 27_200, if turn % 2 == 0 { 31_000 } else { 41_000 }));
                    late += title.run(every).late;
                    turns += 1;
                }
                println!("{even} {every}: {} {}", late / turns, title.said.len());
                assert!(late / turns <= 45_000, "{even} {every}: {}", late / turns);
            }
        }
    }

    #[test]
    fn a_present_that_waits_for_the_screen_keeps_the_latency() {
        for even in BOTH {
            for vsync in [8_333, 16_667, 33_333] {
                let mut title = Title::new(even);
                title.pipe.vsync = vsync;
                let ran = title.run(12_000);
                let most = drivers(PATIO, vsync) + 6_000;
                println!("{even} {vsync}: {ran:?}, the driver's {}", most - 6_000);
                assert!(ran.late <= most, "{even} {vsync}: {ran:?}, {most}");
            }
        }
    }

    /// Half the card's ends known, half not: no reference from the middle
    /// between the two.
    #[test]
    fn ends_known_now_and_then_give_no_half_reference() {
        let mut pace = Pace::new();
        for n in 0..2 * WINDOW {
            let done = if n % 2 == 0 { 50_000 } else { 0 };
            let seen = Some(Seen { late: 38_000, done, queued: 0, stood: 700 });
            pace.tick(Tick { interval: 45_000, idle: 10_000, slept: 34_000, update: 9_600, seen });
        }
        assert!(pace.now().is_some());
        assert!(matches!(pace.reference.done, 0 | 50_000), "{}", pace.reference.done);
    }
}
