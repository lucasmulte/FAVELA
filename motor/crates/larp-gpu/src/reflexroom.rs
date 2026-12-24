//! FAVELA (23/12): the limit on Reflex's sleep that leaves the game tick its
//! room (`LARP_REFLEX_SLEEP_ROOM_US`, [`crate::reflex`]).
//!
//! The title's update thread sleeps, runs its update, flips the frame heaps
//! once the render thread is free, and the next tick comes: a frame is its
//! sleep, the time from there to its flip and the 1.7 ms (0.5 to 3.9) between
//! the flip and the next tick. (So in the 5554 windows of 5 s that the logs up
//! to 22/12 have of the world, whatever the limit.) The time to the flip has
//! the wait for the render thread in it: 18.4 ms in the middle window. What
//! the update takes itself shows only where it does not wait, 9.5 to 10 ms, in
//! 1850 of the windows and all but one of them without a limit; with the limit
//! of 15 ms the time to the flip was never under 12.5. So that a frame under a
//! light load stands at its sleep, 10 ms and 1.7 is deduced, not measured. The
//! driver's own sleep is 0 to 9 ms less than a frame takes from its flip to
//! its present, which is too much where the render thread takes about as long
//! as the card. The light profiles of 20/12 (the card 18 to 23 ms, the render
//! thread 20 to 25) stood in it for 16 to 21 ms, and the card stood empty 3.6
//! to 6.3 ms of a frame of 25 to 32; a frame of 15 ms has the same shape. A
//! fixed limit of 15 ms does not reach there: with the update it is a frame of
//! 26 ms.
//!
//! This limit follows the frame: the sleep may take what the tick's time to
//! its flip leaves over a room for the update. Where the render thread or the
//! card is the longest, that time is theirs and the update waits at its end:
//! a sleep that ends before the update has to begin costs the frame nothing,
//! and the input is read as late as that allows. Where the frame waits for
//! the sleep itself, the time is the sleep and the update; with a room larger
//! than the update each limit is shorter than the one before, until something
//! else is the longest.
//!
//! The room is given, not measured: an update that waits for the render
//! thread takes that wait in, and a pace that took the time anew went to no
//! sleep at all that way ([`crate::reflexpace`]). A room smaller than a
//! scene's update leaves that scene as it was: this only ever makes the sleep
//! shorter than the settings' limit.
//!
//! And only where the frame gets shorter by it ([`Gate`]). Where the card is
//! the longest the sleep is what keeps its queue short: a shorter one gives
//! the frame nothing, and the input waits in the queue instead (the tests'
//! pipe has 39 to 66 ms from the pad to the card's end at the posto of 22/12,
//! for half a millisecond of the frame). Where the room is kept that queue is
//! its price: 4 to 6 ms from the pad to the card's end while the card takes up
//! to 1.5 ms longer than the render thread, 14 to 25 from 2 ms on (12 to 17
//! between the two), of which only 4 to 6 show at the present. What the frame
//! gains by it is measured again from time to time, for another scene may
//! have come.

use std::time::Instant;

/// Ticks the limit is taken from.
const KEPT: usize = 16;
/// Of them, from the shortest: the end of the lower quarter counts. A long
/// frame says nothing of the next, and where some ticks sleep and some do not
/// ([`crate::reflex`], behind a sleep still under way) the short ones tell.
const QUARTER: usize = KEPT / 4;
/// A tick this long to its flip is a load or a stop, not a frame.
const BREAK_US: u64 = 250_000;
/// A sleep shorter than this is none: the wake-up alone takes as much.
const LEAST_US: u64 = 1_000;

/// Ticks in a window of the gate: everything is decided on a window's numbers.
const WINDOW: usize = 16;
/// Of them, the longest and the shortest that count for nothing: a hitch is
/// not the frame's time, nor is the short tick behind it. (The mean of the
/// others, not the middle one: ticks that sleep and ticks that do not come by
/// turns, with the card empty in every other one.)
const ENDS: usize = 2;
/// The card's empty time per frame from which the room is kept. (With the
/// monitor on, the desktop's compositor takes 0.3 to 0.45 ms of it.)
const HUNGRY_US: u64 = 2_000;
/// The least the frame must be shorter by for the room to stay.
const GAIN_US: u64 = 1_500;
/// Windows until the limit has come down and the frame shows it.
const SETTLE: u32 = 4;
/// Windows without the room after one that gave too little: at first and at
/// most.
const REST: u32 = 8;
const REST_MOST: u32 = 32;
/// Windows the room is kept until it is let go for the frame to be measured
/// without it again: where the frame has changed by [`GAIN_US`] since (another
/// scene, and the time without the room is the first one's), and where not.
const AGAIN: u32 = 64;
const AGAIN_MOST: u32 = 256;
/// Windows to let pass for that: the driver's sleep is back at once.
const BACK: u32 = 1;

pub(crate) struct Room {
    /// Microseconds from a tick's start, before its sleep, to its flip.
    spans: [u64; KEPT],
    /// How many were told since the last break.
    told: usize,
    /// The start of the tick under way, until it flips.
    came: Option<Instant>,
}

impl Room {
    pub(crate) const fn new() -> Self {
        Self { spans: [0; KEPT], told: 0, came: None }
    }

    /// A tick comes at `now` and is to keep `room` microseconds for its
    /// update: the longest its sleep may be, `None` before enough ticks.
    pub(crate) fn tick(&mut self, now: Instant, room: u64) -> Option<u64> {
        self.came = Some(now);
        self.most(room)
    }

    /// The tick's frame heaps flip at `now`. (A tick that builds no frame
    /// tells nothing.)
    pub(crate) fn flip(&mut self, now: Instant) {
        if let Some(came) = self.came.take() {
            self.took(now.saturating_duration_since(came).as_micros() as u64);
        }
    }

    fn took(&mut self, span: u64) {
        if span >= BREAK_US {
            self.told = 0;
            return;
        }
        self.spans[self.told % KEPT] = span;
        self.told += 1;
    }

    fn most(&self, room: u64) -> Option<u64> {
        if self.told < KEPT {
            return None;
        }
        let mut spans = self.spans;
        spans.sort_unstable();
        let most = spans[QUARTER].saturating_sub(room);
        Some(if most < LEAST_US { 0 } else { most })
    }
}

/// A change of the gate, worth a line in the log. In microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// The card stood empty for `idle` of a frame: the room is kept.
    Kept { frame: u64, idle: u64 },
    /// The frame's time before the room and with it: too little, let go.
    LetGo { before: u64, with: u64 },
    /// Let go to measure the frame without the room again: its time with it.
    Again { with: u64 },
}

/// Whether the room is kept: from where the card stands empty without it to
/// where the frame is no shorter than it was then.
pub(crate) struct Gate {
    /// Since the tick before, and of it the card with nothing of ours to run.
    ticks: [(u64, u64); WINDOW],
    count: usize,
    /// While the room is kept: the frame's time before.
    before: Option<u64>,
    /// And the windows judged since, with the frame's time in the first.
    held: u32,
    first: u64,
    /// Windows to let pass.
    wait: u32,
    rest: u32,
}

impl Gate {
    pub(crate) const fn new() -> Self {
        Self { ticks: [(0, 0); WINDOW], count: 0, before: None, held: 0, first: 0, wait: 0, rest: REST }
    }

    pub(crate) fn kept(&self) -> bool {
        self.before.is_some()
    }

    /// A tick `interval` microseconds after the one before, the card empty for
    /// `idle` of them.
    pub(crate) fn tick(&mut self, interval: u64, idle: u64) -> Option<Said> {
        if interval >= BREAK_US {
            self.count = 0;
            return None;
        }
        self.ticks[self.count] = (interval, idle.min(interval));
        self.count += 1;
        if self.count < WINDOW {
            return None;
        }
        self.count = 0;
        if self.wait > 0 {
            self.wait -= 1;
            return None;
        }
        let mut ticks = self.ticks;
        ticks.sort_unstable();
        let mean = |of: fn(&(u64, u64)) -> u64| ticks[ENDS..WINDOW - ENDS].iter().map(of).sum::<u64>() / (WINDOW - 2 * ENDS) as u64;
        let (frame, idle) = (mean(|t| t.0), mean(|t| t.1));
        match self.before {
            None if idle >= HUNGRY_US => {
                (self.before, self.held, self.wait) = (Some(frame), 0, SETTLE);
                Some(Said::Kept { frame, idle })
            }
            None => None,
            Some(before) if frame + GAIN_US > before => {
                (self.before, self.wait) = (None, self.rest);
                self.rest = (self.rest * 2).min(REST_MOST);
                Some(Said::LetGo { before, with: frame })
            }
            Some(_) => {
                self.rest = REST;
                if self.held == 0 {
                    self.first = frame;
                }
                self.held += 1;
                let least = if frame.abs_diff(self.first) >= GAIN_US { AGAIN } else { AGAIN_MOST };
                if self.held < least {
                    return None;
                }
                (self.before, self.wait) = (None, BACK);
                Some(Said::Again { with: frame })
            }
        }
    }
}

/// The room and its gate as [`crate::reflex`] has them for the title's
/// ticks, and what its line says.
pub(crate) struct Roomed {
    room: Room,
    gate: Gate,
    /// The start of the tick before, and the card's empty time so far then.
    last: Option<(Instant, u64)>,
    line: Line,
}

/// Since the last line: ticks, those the room was kept in, those whose
/// shortest limit was the room's, and the microseconds of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) ticks: u64,
    pub(crate) kept: u64,
    pub(crate) ours: u64,
    pub(crate) most: u64,
}

impl Line {
    const NONE: Self = Self { ticks: 0, kept: 0, ours: 0, most: 0 };
}

impl Roomed {
    pub(crate) const fn new() -> Self {
        Self { room: Room::new(), gate: Gate::new(), last: None, line: Line::NONE }
    }

    /// A tick comes at `came`, the card empty for `idle` microseconds so far,
    /// and is to keep `room` for its update; `set` is the limit there is
    /// without it. The longest its sleep may be, and the gate's change.
    pub(crate) fn tick(&mut self, came: Instant, idle: u64, room: u64, set: Option<u64>) -> (Option<u64>, Option<Said>) {
        let said = match self.last.replace((came, idle)) {
            Some((last, was)) => self.gate.tick(came.saturating_duration_since(last).as_micros() as u64, idle.saturating_sub(was)),
            None => None,
        };
        let most = self.room.tick(came, room);
        let ours = if self.gate.kept() { most } else { None };
        self.line.ticks += 1;
        self.line.kept += u64::from(self.gate.kept());
        if let Some(most) = ours
            && set.is_none_or(|set| most < set)
        {
            self.line.ours += 1;
            self.line.most += most;
        }
        (shorter(set, ours), said)
    }

    /// The tick's frame heaps flip at `now`.
    pub(crate) fn flip(&mut self, now: Instant) {
        self.room.flip(now);
    }

    pub(crate) fn line(&mut self) -> Line {
        std::mem::replace(&mut self.line, Line::NONE)
    }
}

/// The shorter of two limits, where either is one.
pub(crate) fn shorter(one: Option<u64>, other: Option<u64>) -> Option<u64> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (one, other) => one.or(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn told(room: &mut Room, span: u64, times: usize) {
        for _ in 0..times {
            room.took(span);
        }
    }

    #[test]
    fn the_sleep_is_what_the_tick_leaves_over_the_room() {
        let mut room = Room::new();
        told(&mut room, 24_500, KEPT - 1);
        assert_eq!(room.most(14_000), None);
        told(&mut room, 24_500, 1);
        assert_eq!(room.most(14_000), Some(10_500));
        // Under a millisecond over it, or none: no sleep.
        assert_eq!(room.most(23_600), Some(0));
        assert_eq!(room.most(30_000), Some(0));
    }

    #[test]
    fn a_tick_is_told_from_its_start_to_its_flip_once() {
        let start = Instant::now();
        let mut room = Room::new();
        for n in 0..KEPT as u32 {
            let came = start + Duration::from_millis(26) * n;
            assert_eq!(room.tick(came, 14_000), None);
            room.flip(came + Duration::from_millis(24));
            // (a second flip of the tick, and one of no tick)
            room.flip(came + Duration::from_millis(25));
        }
        // A tick that built no frame counts for nothing.
        assert_eq!(room.tick(start + Duration::from_secs(1), 14_000), Some(10_000));
        assert_eq!(room.tick(start + Duration::from_secs(2), 14_000), Some(10_000));
    }

    #[test]
    fn a_long_frame_changes_nothing_and_a_load_begins_anew() {
        let mut room = Room::new();
        told(&mut room, 24_500, KEPT);
        for hitch in [60_000, 90_000, 40_000] {
            room.took(hitch);
            assert_eq!(room.most(14_000), Some(10_500), "{hitch}");
        }
        room.took(BREAK_US);
        assert_eq!(room.most(14_000), None);
        told(&mut room, 20_000, KEPT);
        assert_eq!(room.most(14_000), Some(6_000));
    }

    #[test]
    fn the_shorter_limit_counts_and_one_alone_too() {
        assert_eq!(shorter(None, None), None);
        assert_eq!(shorter(Some(15_000), None), Some(15_000));
        assert_eq!(shorter(None, Some(9_000)), Some(9_000));
        assert_eq!(shorter(Some(15_000), Some(9_000)), Some(9_000));
        assert_eq!(shorter(Some(4_000), Some(9_000)), Some(4_000));
    }

    /// The title's threads and the card one behind the other, in
    /// microseconds, with the times the logs of 22/12 have
    /// (`LARP_FRAME_CHAIN`): the update thread sleeps, updates and flips once
    /// the render thread is free; that one records the frame, its lists going
    /// to the card meanwhile, and ends it once the card has the one before
    /// (the title's two fences); the driver holds a tick to the last present,
    /// or up to `early` before it, and a sleep left at a limit goes on, with
    /// none asked for until it ends. `idle`: the card's empty time so far.
    struct Pipe {
        began: Instant,
        own: i64,
        render: i64,
        card: i64,
        early: i64,
        seed: u64,
        now: i64,
        render_free: i64,
        card_free: i64,
        driver: i64,
        slept: i64,
        idle: i64,
    }

    impl Pipe {
        fn new([own, render, card]: [i64; 3], early: i64) -> Self {
            Self { began: Instant::now(), own, render, card, early, seed: 1, now: 0, render_free: 0, card_free: 0, driver: 0, slept: 0, idle: 0 }
        }

        fn at(&self, us: i64) -> Instant {
            self.began + Duration::from_micros(us as u64)
        }

        /// Up to `most` either way, the middle more often.
        fn jump(&mut self, most: i64) -> i64 {
            let mut one = || {
                self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (self.seed >> 33) as i64 % (2 * most + 1) - most
            };
            (one() + one()) / 2
        }

        /// A tick whose sleep may be `most` long: from its start to its flip.
        fn tick(&mut self, most: Option<u64>) -> u64 {
            let came = self.now;
            // (the present is the render thread's end here)
            let ends = (self.render_free - self.early + self.jump(2_500)).max(came);
            let slept = match most {
                None => ends - came,
                Some(0) => 0,
                Some(_) if self.driver > came => 0,
                Some(most) => {
                    self.driver = ends;
                    (ends - came).min(most as i64)
                }
            };
            let flip = (came + slept + self.own + self.jump(1_500)).max(self.render_free);
            let begun = flip + 1_700;
            let recorded = begun + self.render + self.jump(1_500);
            let mut card = self.card_free;
            for list in 0..8 {
                let sent = begun + 2_000 + (recorded - begun - 2_000) * list / 7;
                self.idle += (sent - card).max(0);
                card = card.max(sent) + self.card / 8;
            }
            self.render_free = recorded.max(self.card_free);
            self.card_free = card;
            self.slept = slept;
            self.now = flip + 1_600;
            (flip - came) as u64
        }
    }

    const ROOM: u64 = 14_000;
    /// The driver's sleep of the heavy scenes, of the light ones and the
    /// shortest seen.
    const EARLY: [i64; 3] = [0, 4_500, 9_000];

    /// Ticks of a scene under the settings' limit, with the room as
    /// [`crate::reflex`] keeps it or without: the frame, and the time from the
    /// end of a sleep, where the update reads the pad, to the card's end, over
    /// the later half and in microseconds.
    fn run(pipe: &mut Pipe, held: &mut Roomed, limit: Option<u64>, keeps: bool) -> (i64, i64) {
        const TICKS: i64 = 2_000;
        let (mut from, mut delay) = (0, 0);
        for n in 0..TICKS {
            if n == TICKS / 2 {
                (from, delay) = (pipe.now, 0);
            }
            let came = pipe.now;
            let most = if keeps { held.tick(pipe.at(came), pipe.idle as u64, ROOM, limit).0 } else { limit };
            let span = pipe.tick(most);
            held.flip(pipe.at(came + span as i64));
            delay += pipe.card_free - came - pipe.slept;
        }
        ((pipe.now - from) / (TICKS / 2), delay / (TICKS / 2))
    }

    fn alone(scene: [i64; 3], early: i64, limit: Option<u64>, keeps: bool) -> (i64, i64) {
        run(&mut Pipe::new(scene, early), &mut Roomed::new(), limit, keeps)
    }

    fn frame(scene: [i64; 3], early: i64, limit: Option<u64>, keeps: bool) -> i64 {
        alone(scene, early, limit, keeps).0
    }

    /// The scene this is for: the render thread 13 ms and the card 14.5, and
    /// the sleep and the update hold the frame at 19 to 24 with the driver's
    /// sleep and with the limit of 15 ms.
    #[test]
    fn a_frame_of_fifteen_milliseconds_is_not_held_by_the_sleep() {
        let goal = [9_500, 13_000, 14_500];
        for (early, held) in [(0, 23_000), (4_500, 19_000)] {
            for limit in [None, Some(15_000)] {
                let (was, now) = (frame(goal, early, limit, false), frame(goal, early, limit, true));
                assert!(was > held, "{early} {limit:?}: {was}");
                assert!(now < 15_200, "{early} {limit:?}: {now}");
            }
        }
        for card in [18_000, 20_000, 22_000] {
            let scene = [9_500, card - 2_000, card];
            let (was, now) = (frame(scene, 0, Some(15_000), false), frame(scene, 0, Some(15_000), true));
            assert!(was > 25_000, "{card}: {was}");
            assert!(now < card + 300, "{card}: {now}");
        }
    }

    /// The posto of the Xbox One and the Series S profiles of 20/12: 24.9 and
    /// 27.3 ms a frame with the driver's whole sleep, as the pipe has them.
    #[test]
    fn a_light_profile_is_as_long_as_its_longest_thread() {
        for (scene, measured, longest) in [([8_200, 19_000, 19_600], 24_900, 20_700), ([9_300, 19_900, 22_900], 27_300, 22_900)] {
            let (was, now) = (frame(scene, 4_500, None, false), frame(scene, 4_500, None, true));
            assert!(was.abs_diff(measured) < 1_500, "{scene:?}: {was}");
            assert!(now.abs_diff(longest) < 300, "{scene:?}: {now}");
        }
    }

    /// The posto, the varanda, the deque and the patio of 20/12, a menu, and
    /// updates as long as the room and longer.
    #[test]
    fn no_scene_is_longer_by_it() {
        for scene in [
            [9_500, 21_500, 23_500],
            [9_500, 26_000, 28_500],
            [9_500, 29_500, 24_500],
            [9_500, 27_200, 35_000],
            [3_000, 3_000, 6_000],
            [14_000, 13_000, 14_500],
            [14_000, 29_500, 28_000],
            [17_000, 13_000, 14_500],
            [17_000, 20_000, 24_000],
        ] {
            for early in EARLY {
                for limit in [None, Some(15_000)] {
                    let (was, now) = (frame(scene, early, limit, false), frame(scene, early, limit, true));
                    assert!(now <= was + 100, "{scene:?} {early} {limit:?}: {was} to {now}");
                }
            }
        }
    }

    /// The posto and the varanda of 22/12 under the limit of 15 ms, the card
    /// the longest: the sleep is left as it is, and so is the time from the
    /// pad to the screen, which a shorter one takes to 45 and to 65 ms.
    #[test]
    fn the_cards_queue_is_not_filled_for_nothing() {
        for (scene, least) in [([9_500, 21_500, 25_600], 60_000), ([9_500, 24_000, 25_600], 43_000), ([9_500, 26_000, 28_500], 0)] {
            for early in [0, 4_500] {
                let limit = Some(15_000);
                assert_eq!(alone(scene, early, limit, true), alone(scene, early, limit, false), "{scene:?} {early}");
                // The room without the gate.
                let (mut pipe, mut room) = (Pipe::new(scene, early), Room::new());
                let mut delay = 0;
                for n in 0..2_000 {
                    let came = pipe.now;
                    let span = pipe.tick(shorter(limit, room.most(ROOM)));
                    room.took(span);
                    if n >= 1_000 {
                        delay += (pipe.card_free - came - pipe.slept) / 1_000;
                    }
                }
                assert!(delay > least, "{scene:?} {early}: {delay}");
            }
        }
    }

    /// What the room costs, from the pad to the card's end under the limit of
    /// 15 ms: little while the card and the render thread are about as long,
    /// a queue of the card's where it is 2 ms the longer or more.
    #[test]
    fn the_room_costs_a_queue_where_the_card_is_the_longest() {
        for ([render, card], least, most) in [
            ([13_000, 14_500], 3_500, 5_000),
            ([14_500, 16_000], 5_000, 6_500),
            ([12_500, 14_500], 13_000, 15_000),
            ([16_000, 18_000], 18_000, 19_500),
            ([19_000, 21_000], 21_000, 22_500),
            ([21_500, 23_500], 23_500, 25_500),
        ] {
            for early in [0, 4_500] {
                let scene = [9_500, render, card];
                let (was, now) = (alone(scene, early, Some(15_000), false), alone(scene, early, Some(15_000), true));
                assert!(now.0 < was.0 - 1_500, "{scene:?} {early}: {} to {}", was.0, now.0);
                assert!((least..most).contains(&(now.1 - was.1)), "{scene:?} {early}: {} to {}", was.1, now.1);
            }
        }
    }

    /// From one scene into the next: each is as short as it is alone, and the
    /// pad as far from the card's end.
    #[test]
    fn scenes_after_one_another_are_each_as_short_as_alone() {
        let scenes = [[9_500, 13_000, 14_500], [9_500, 21_500, 25_600], [9_500, 29_500, 24_500], [8_200, 19_000, 19_600], [9_500, 26_000, 28_500], [9_500, 14_500, 16_000]];
        for early in EARLY {
            for limit in [None, Some(15_000)] {
                let (mut pipe, mut held) = (Pipe::new(scenes[0], early), Roomed::new());
                for scene in scenes {
                    [pipe.own, pipe.render, pipe.card] = scene;
                    let (now, own) = (run(&mut pipe, &mut held, limit, true), alone(scene, early, limit, true));
                    assert!(now.0 < own.0 + 700, "{scene:?} {early} {limit:?}: {} and {}", now.0, own.0);
                    assert!(now.1 < own.1 + 1_000, "{scene:?} {early} {limit:?}: {} and {} to the card's end", now.1, own.1);
                }
            }
        }
    }

    /// A heavy scene takes the room, and then comes the posto, which the
    /// driver's sleep hardly holds: shorter than the scene before with the
    /// room or without, so only the frame without it tells. (Kept there, the
    /// room is 23 ms from the pad to the card's end for half a millisecond.)
    #[test]
    fn a_room_kept_in_another_scene_is_not_kept_for_good() {
        let posto = [9_500, 21_500, 23_500];
        let own = alone(posto, 9_000, None, false);
        let (mut pipe, mut held) = (Pipe::new([14_000, 29_500, 28_000], 9_000), Roomed::new());
        run(&mut pipe, &mut held, None, true);
        assert!(held.gate.kept());
        [pipe.own, pipe.render, pipe.card] = posto;
        let now = run(&mut pipe, &mut held, None, true);
        assert!(!held.gate.kept());
        assert!(now.0 < own.0 + 200 && now.1 < own.1 + 500, "{now:?} and {own:?}");
    }

    /// The frame is measured without the room again, and that costs the
    /// scene this is for next to nothing.
    #[test]
    fn a_scene_that_stays_is_measured_again_for_little() {
        let goal = [9_500, 13_000, 14_500];
        for early in [0, 4_500] {
            let (mut pipe, mut held) = (Pipe::new(goal, early), Roomed::new());
            let (mut again, mut ticks, mut from) = (0, 0, 0);
            for n in 0..12_000 {
                if n == 2_000 {
                    (from, ticks) = (pipe.now, 0);
                }
                let (most, said) = held.tick(pipe.at(pipe.now), pipe.idle as u64, ROOM, Some(15_000));
                again += u32::from(matches!(said, Some(Said::Again { .. })));
                let came = pipe.now;
                let span = pipe.tick(most);
                held.flip(pipe.at(came + span as i64));
                ticks += 1;
            }
            let frame = (pipe.now - from) / ticks;
            assert!(frame < 14_900, "{early}: {frame}");
            assert_eq!(again, 2, "{early}");
        }
    }

    /// The gate's own numbers, window by window.
    #[test]
    fn the_room_is_kept_where_the_card_stands_empty_and_the_frame_gets_shorter() {
        let window = |gate: &mut Gate, frame: u64, idle: u64| {
            let mut said = None;
            for n in 0..WINDOW {
                // A hitch in every window, the card empty all through it.
                let (frame, idle) = if n == 3 { (80_000, 70_000) } else { (frame, idle) };
                said = said.or(gate.tick(frame, idle));
            }
            said
        };
        let mut gate = Gate::new();
        assert_eq!(window(&mut gate, 26_000, 1_900), None);
        assert!(!gate.kept());
        assert_eq!(window(&mut gate, 24_900, 4_600), Some(Said::Kept { frame: 24_900, idle: 4_600 }));
        // Not judged before the limit has come down, then held.
        for frame in [24_900, 24_000, 22_000, 21_000, 20_700, 20_700, 23_300] {
            assert_eq!(window(&mut gate, frame, 0), None, "{frame}");
            assert!(gate.kept());
        }
        // A heavier scene, no shorter than the frame was without the room.
        assert_eq!(window(&mut gate, 23_500, 0), Some(Said::LetGo { before: 24_900, with: 23_500 }));
        for _ in 0..REST {
            assert_eq!(window(&mut gate, 33_000, 6_000), None);
        }
        // The processor's scene: the card empty whatever the sleep, tried ever less.
        let mut tries = 0;
        for _ in 0..400 {
            tries += u32::from(matches!(window(&mut gate, 33_000, 6_000), Some(Said::Kept { .. })));
        }
        assert!((9..=14).contains(&tries), "{tries}");
        // A load begins the window anew.
        let mut gate = Gate::new();
        for _ in 0..WINDOW - 1 {
            assert_eq!(gate.tick(24_900, 4_600), None);
        }
        assert_eq!(gate.tick(BREAK_US, BREAK_US), None);
        assert_eq!(gate.tick(24_900, 4_600), None);
        assert!(!gate.kept());
        // Ticks with a sleep and without one by turns, the card empty in the first.
        let mut gate = Gate::new();
        let said = (0..WINDOW as u64).fold(None, |said, n| said.or(if n % 2 == 0 { gate.tick(26_000, 6_000) } else { gate.tick(12_000, 0) }));
        assert_eq!(said, Some(Said::Kept { frame: 19_000, idle: 3_000 }));
    }

    /// Kept, the room is let go to be measured again: soon where the frame is
    /// another than at first, late where it is the same.
    #[test]
    fn a_kept_room_is_measured_again() {
        let window = |gate: &mut Gate, frame: u64, idle: u64| (0..WINDOW).fold(None, |said, _| said.or(gate.tick(frame, idle)));
        let mut gate = Gate::new();
        assert_eq!(window(&mut gate, 24_900, 4_600), Some(Said::Kept { frame: 24_900, idle: 4_600 }));
        for n in 1..SETTLE + AGAIN_MOST {
            assert_eq!(window(&mut gate, 20_700 + u64::from(n % 2) * 1_400, 0), None, "{n}");
        }
        assert_eq!(window(&mut gate, 20_700, 0), Some(Said::Again { with: 20_700 }));
        assert!(!gate.kept());
        // The next window is the pipe's; the one behind it tells.
        assert_eq!(window(&mut gate, 24_900, 4_600), None);
        assert_eq!(window(&mut gate, 24_900, 4_600), Some(Said::Kept { frame: 24_900, idle: 4_600 }));
        for n in 1..SETTLE + AGAIN {
            assert_eq!(window(&mut gate, if n < SETTLE + 9 { 20_700 } else { 15_000 }, 0), None, "{n}");
        }
        assert_eq!(window(&mut gate, 15_000, 0), Some(Said::Again { with: 15_000 }));
        // The card is not empty without the room here: it stays away.
        for _ in 0..300 {
            assert_eq!(window(&mut gate, 15_200, 300), None);
        }
        assert!(!gate.kept());
    }

    /// Of the limit there is and the room's the shorter one counts, the
    /// room's only while the gate keeps it, and the line says which it was.
    #[test]
    fn a_tick_takes_the_shorter_limit_and_the_line_says_whose() {
        let start = Instant::now();
        let mut held = Roomed::new();
        let tick = |held: &mut Roomed, n: u64, idle: u64, set: Option<u64>| {
            let came = start + Duration::from_millis(25) * n as u32;
            let told = held.tick(came, idle * n, 14_000, set);
            held.flip(came + Duration::from_millis(23));
            told
        };
        // The card is empty 4 ms of each frame: kept once a window is full.
        for n in 0..WINDOW as u64 {
            assert_eq!(tick(&mut held, n, 4_000, Some(15_000)), (Some(15_000), None), "{n}");
        }
        let n = WINDOW as u64;
        assert_eq!(tick(&mut held, n, 4_000, Some(15_000)), (Some(9_000), Some(Said::Kept { frame: 25_000, idle: 4_000 })));
        assert_eq!(tick(&mut held, n + 1, 4_000, None), (Some(9_000), None));
        assert_eq!(tick(&mut held, n + 2, 4_000, Some(3_000)), (Some(3_000), None));
        assert_eq!(held.line(), Line { ticks: n + 3, kept: 3, ours: 2, most: 18_000 });
        assert_eq!(held.line(), Line::NONE);
        // Without a gate that keeps it the limit is what there was, or none.
        let mut held = Roomed::new();
        for n in 0..3 * WINDOW as u64 {
            let set = (n % 2 == 0).then_some(15_000);
            assert_eq!(tick(&mut held, n, 100, set), (set, None), "{n}");
        }
        assert_eq!(held.line(), Line { ticks: 3 * WINDOW as u64, ..Line::NONE });
    }

    /// Where the frame is the render thread's or the card's, the sleep is
    /// what is left before the update has to begin, not none.
    #[test]
    fn the_input_is_still_read_late_where_the_frame_is_longer() {
        for (scene, least) in [([9_500, 18_000, 20_000], 3_000), ([9_500, 26_000, 28_500], 10_000)] {
            let (mut pipe, mut room) = (Pipe::new(scene, 0), Room::new());
            for _ in 0..500 {
                let most = shorter(Some(15_000), room.most(ROOM));
                let span = pipe.tick(most);
                room.took(span);
            }
            assert!(room.most(ROOM).unwrap() > least, "{scene:?}: {:?}", room.most(ROOM));
        }
    }
}
