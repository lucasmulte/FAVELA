//! Dynamic frame generation (FAVELA): the count of frames generated to each
//! of the title's follows the title's frame rate, so that the pictures shown
//! reach a target rate (the monitor's refresh, or one asked for) with the
//! fewest generated.
//!
//! The title's rate is measured over whole windows of [`WINDOW`] between its
//! presents. From it the count is the smallest `n` (1 up to the generator's
//! most) with `rate x (n + 1)` at least [`REACH`] of the target, so the
//! pictures shown never pass the target by more than one step. A change waits
//! [`HOLD`] after the last one, and a count goes down only to the smallest
//! one that clears the mark for going up by [`MARGIN`] more: a title at the
//! edge between two counts does not switch back and forth, and a title at an
//! exact part of the target (60 toward 120, 30 toward 60) always comes back
//! down after a drop.
//!
//! Pure logic, no card: [`super`] feeds it the title's presents. FAVELA's own
//! `crates/larp-gpu/src/dlssfg/dynamic.rs` (GPL-3.0-or-later), as it stands there.

use std::time::{Duration, Instant};

/// The window the title's frame rate is measured over.
pub(crate) const WINDOW: Duration = Duration::from_secs(1);

/// The least time between two changes of the count.
pub(crate) const HOLD: Duration = Duration::from_secs(2);

/// The part of the target the pictures shown are to reach.
pub(crate) const REACH: f64 = 0.95;

/// How much more than [`REACH`] of the target (a part of it) a smaller count
/// has to give before the count goes down to it. Under `1 / REACH - 1`
/// (5.3%): a title at an exact part of the target clears it.
pub(crate) const MARGIN: f64 = 0.03;

/// What a smaller count's pictures have to reach, as a part of the target,
/// for the count to go down to it.
const DOWN: f64 = REACH * (1.0 + MARGIN);

const _: () = assert!(DOWN < 1.0, "a title at an exact part of the target has to come back down");

/// A pause between two of the title's presents longer than this (a loading
/// screen, the window held) starts the measure anew.
const PAUSE: Duration = Duration::from_millis(500);

/// The lowest and the highest target taken.
pub(crate) const TARGET_LEAST: f64 = 30.0;
pub(crate) const TARGET_MOST: f64 = 1000.0;

/// The target where the monitor's refresh is not known.
pub(crate) const TARGET_UNKNOWN: f64 = 60.0;

/// The smallest count in `1..=most` whose pictures reach [`REACH`] of
/// `target` at the title's `rate`; `most` where none does. 0 where `most` is.
pub(crate) fn choose(rate: f64, target: f64, most: u32) -> u32 {
    if most == 0 {
        return 0;
    }
    if !(rate > 0.0) || !(target > 0.0) {
        return 1;
    }
    (1..=most).find(|n| rate * f64::from(n + 1) >= target * REACH).unwrap_or(most)
}

/// A change of the count: from, to, and the rate and target it was made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Change {
    pub from: u32,
    pub to: u32,
    pub rate: f64,
    pub target: f64,
}

/// The measure and the count.
#[derive(Debug)]
pub(crate) struct Dynamic {
    /// The start of the window being measured and the title's presents since.
    window: Option<(Instant, u32)>,
    /// The title's last present.
    last: Option<Instant>,
    /// The rate of the last whole window.
    rate: Option<f64>,
    /// The count now: 0 until the first is chosen.
    count: u32,
    /// When the count last changed.
    changed: Option<Instant>,
}

impl Dynamic {
    pub(crate) const fn new() -> Self {
        Self::starting(0)
    }

    /// As [`Self::new`], with `count` the count in use (0: none): it stays
    /// until the measure says otherwise, within the margin, with no hold.
    pub(crate) const fn starting(count: u32) -> Self {
        Self { window: None, last: None, rate: None, count, changed: None }
    }

    /// The count now (1 before any measure, the generator's most at most
    /// once [`Self::presented`] gave it).
    pub(crate) fn count(&self) -> u32 {
        self.count.max(1)
    }

    /// The title's rate as last measured.
    pub(crate) fn rate(&self) -> Option<f64> {
        self.rate
    }

    /// The title presents at `now`; `target` the rate the pictures shown are
    /// to reach, `most` the most frames the generator makes to one of the
    /// title's. The change of the count, if it changes.
    pub(crate) fn presented(&mut self, now: Instant, target: f64, most: u32) -> Option<Change> {
        let paused = self.last.is_some_and(|last| now.saturating_duration_since(last) > PAUSE);
        self.last = Some(now);
        if paused {
            self.window = None;
        }
        let (start, frames) = self.window.get_or_insert((now, 0));
        let elapsed = now.saturating_duration_since(*start);
        if elapsed >= WINDOW && *frames > 0 {
            self.rate = Some(f64::from(*frames) / elapsed.as_secs_f64());
            // (this present starts the next window)
            self.window = Some((now, 1));
        } else {
            *frames += 1;
        }
        let rate = self.rate?;
        self.decide(now, rate, target, most)
    }

    /// The count for the title's `rate`, within the hold and the margin.
    fn decide(&mut self, now: Instant, rate: f64, target: f64, most: u32) -> Option<Change> {
        let ideal = choose(rate, target, most);
        let from = self.count;
        // (A generator with a smaller most, FSR's one: down to it at once.)
        let over_most = most != 0 && from > most;
        if ideal == from || ideal == 0 {
            return None;
        }
        let held = self.changed.is_some_and(|at| now.saturating_duration_since(at) < HOLD);
        let mut to = ideal;
        if from != 0 && !over_most {
            if held {
                return None;
            }
            // Down only to the smallest count under this one that clears the
            // mark for going up by the margin (not only the ideal: a title
            // just over the ideal's edge still comes down part of the way).
            if ideal < from {
                to = (ideal..from).find(|&n| rate * f64::from(n + 1) >= target * DOWN)?;
            }
        }
        self.count = to;
        self.changed = Some(now);
        Some(Change { from, to, rate, target })
    }
}

/// The monitor's refresh `hz` where it is known and makes sense.
fn known_hz(hz: Option<f64>) -> Option<f64> {
    hz.filter(|hz| hz.is_finite() && *hz >= 1.0).map(|hz| hz.clamp(TARGET_LEAST, TARGET_MOST))
}

/// The target a setting asks for: `fps` itself within [`TARGET_LEAST`] to
/// [`TARGET_MOST`] and no more than the monitor's refresh `hz` where it is
/// known (pictures past it tear or are let go, and take the card's time from
/// the title); else (0: the monitor's) `hz`, else [`TARGET_UNKNOWN`].
pub(crate) fn target(fps: u32, hz: Option<f64>) -> f64 {
    let hz = known_hz(hz);
    if fps != 0 {
        let asked = f64::from(fps).clamp(TARGET_LEAST, TARGET_MOST);
        return hz.map_or(asked, |hz| asked.min(hz));
    }
    hz.unwrap_or(TARGET_UNKNOWN)
}

/// Whether the target `fps` asks for is held to the monitor's refresh `hz`.
pub(crate) fn held_to_monitor(fps: u32, hz: Option<f64>) -> bool {
    fps != 0 && target(fps, hz) < f64::from(fps).clamp(TARGET_LEAST, TARGET_MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_is_the_smallest_that_reaches_the_target() {
        // 60 fps toward 240: 4x (60 x 4 = 240).
        assert_eq!(choose(60.0, 240.0, 3), 3);
        // 80 toward 240: 3x (240), not 4x (320).
        assert_eq!(choose(80.0, 240.0, 3), 2);
        // 120 toward 240: 2x.
        assert_eq!(choose(120.0, 240.0, 3), 1);
        // 58 toward 240: 4x gives 232, at least 95% (228).
        assert_eq!(choose(58.0, 240.0, 3), 3);
        // 40 toward 240: none reaches it, the most.
        assert_eq!(choose(40.0, 240.0, 3), 3);
        // Above the target already: the least, 1.
        assert_eq!(choose(200.0, 144.0, 3), 1);
        // 50 toward 165: 3x (150) is under 95% (156.75), 4x (200).
        assert_eq!(choose(50.0, 165.0, 3), 3);
        // 55 toward 165: 3x (165).
        assert_eq!(choose(55.0, 165.0, 3), 2);
        // FSR makes one at most.
        assert_eq!(choose(40.0, 240.0, 1), 1);
        // No generator: none.
        assert_eq!(choose(60.0, 240.0, 0), 0);
        // Not measured: 1.
        assert_eq!(choose(0.0, 240.0, 3), 1);
    }

    #[test]
    fn never_past_the_target_by_more_than_a_step() {
        for rate in (20..=400).map(f64::from) {
            for target in [60.0, 90.0, 120.0, 144.0, 165.0, 240.0] {
                let n = choose(rate, target, 3);
                assert!((1..=3).contains(&n));
                if n > 1 {
                    // One fewer would not reach it.
                    assert!(rate * f64::from(n) < target * REACH, "rate {rate} target {target} n {n}");
                }
            }
        }
    }

    #[test]
    fn the_target_is_the_asked_or_the_monitors() {
        assert_eq!(target(0, Some(240.0)), 240.0);
        assert_eq!(target(0, Some(59.94)), 59.94);
        assert_eq!(target(0, None), TARGET_UNKNOWN);
        assert_eq!(target(0, Some(0.0)), TARGET_UNKNOWN);
        assert_eq!(target(144, Some(240.0)), 144.0);
        assert!(!held_to_monitor(144, Some(240.0)));
        // Asked past the monitor's refresh: held to it.
        assert_eq!(target(240, Some(144.0)), 144.0);
        assert!(held_to_monitor(240, Some(144.0)));
        assert_eq!(target(240, None), 240.0);
        assert!(!held_to_monitor(240, None));
        assert!(!held_to_monitor(0, Some(144.0)));
        assert_eq!(target(10, None), TARGET_LEAST);
        assert_eq!(target(5000, None), TARGET_MOST);
    }

    /// Presents at `fps` for `seconds` from `*now`, moving it; the changes.
    fn run(d: &mut Dynamic, now: &mut Instant, fps: f64, seconds: f64, target: f64, most: u32) -> Vec<Change> {
        let step = Duration::from_secs_f64(1.0 / fps);
        let mut changes = Vec::new();
        for _ in 0..(fps * seconds).round() as u32 {
            *now += step;
            changes.extend(d.presented(*now, target, most));
        }
        changes
    }

    #[test]
    fn it_follows_the_title_after_a_whole_window() {
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        assert_eq!(d.count(), 1);
        // Within the first window nothing is measured.
        assert!(run(&mut d, &mut now, 60.0, 0.9, 240.0, 3).is_empty());
        let changes = run(&mut d, &mut now, 60.0, 0.5, 240.0, 3);
        assert_eq!(changes.len(), 1);
        assert_eq!((changes[0].from, changes[0].to), (0, 3));
        assert!((changes[0].rate - 60.0).abs() < 1.5);
        assert_eq!(d.count(), 3);
        // The title speeds up to 110: 2x gives 220, under 228; 3x (2 generated) 330, and down from 3 to 2
        // needs 110 x 3 >= 240 x 0.95 x 1.03 (234.84): yes, once the hold is over.
        let changes = run(&mut d, &mut now, 110.0, 3.0, 240.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![2]);
        assert_eq!(d.count(), 2);
    }

    #[test]
    fn it_holds_between_changes() {
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        run(&mut d, &mut now, 60.0, 1.5, 240.0, 3);
        assert_eq!(d.count(), 3);
        // At once to 130 fps: the ideal is 1, but no change within the hold.
        let changes = run(&mut d, &mut now, 130.0, 1.5, 240.0, 3);
        assert!(changes.is_empty(), "{changes:?}");
        let changes = run(&mut d, &mut now, 130.0, 1.5, 240.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn at_the_edge_it_does_not_flicker() {
        // Toward 240 the edge between 3x (2) and 4x (3) is at 76 fps (76 x 3 = 228).
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        run(&mut d, &mut now, 70.0, 1.5, 240.0, 3);
        assert_eq!(d.count(), 3);
        // Over the edge by a little, back and forth: 4x stays (down needs 78.28 fps).
        let mut changes = Vec::new();
        for i in 0..20 {
            let fps = if i % 2 == 0 { 78.0 } else { 75.0 };
            changes.extend(run(&mut d, &mut now, fps, 1.2, 240.0, 3));
        }
        assert!(changes.is_empty(), "{changes:?}");
        assert_eq!(d.count(), 3);
        // Clearly over: down to 3x.
        let changes = run(&mut d, &mut now, 90.0, 4.0, 240.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![2]);
        // Just under the edge again: up at once after the hold (being short of the target shows).
        let changes = run(&mut d, &mut now, 74.0, 4.0, 240.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![3]);
    }

    #[test]
    fn never_above_the_generators_most() {
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        run(&mut d, &mut now, 40.0, 1.5, 240.0, 3);
        assert_eq!(d.count(), 3);
        // The generator becomes FSR (one at most): down to it at once, hold or not.
        let changes = run(&mut d, &mut now, 40.0, 0.1, 240.0, 1);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![1]);
        let changes = run(&mut d, &mut now, 30.0, 5.0, 240.0, 1);
        assert!(changes.is_empty());
        assert_eq!(d.count(), 1);
    }

    #[test]
    fn a_pause_starts_the_measure_anew() {
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        run(&mut d, &mut now, 60.0, 1.5, 240.0, 3);
        let rate = d.rate().unwrap();
        // A loading screen of 3 s, then one present: no rate of 1 frame in 3 s.
        now += Duration::from_secs(3);
        assert!(d.presented(now, 240.0, 3).is_none());
        assert_eq!(d.rate(), Some(rate));
        assert_eq!(d.count(), 3);
    }

    #[test]
    fn an_exact_part_of_the_target_comes_back_down() {
        // The title held at 60 toward 120: 2x (60 x 2 = 120).
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        run(&mut d, &mut now, 60.0, 1.5, 120.0, 3);
        assert_eq!(d.count(), 1);
        // A while at 50 (a loading screen, an explosion): up to 3x after the hold.
        let changes = run(&mut d, &mut now, 50.0, 3.0, 120.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![2]);
        // Back at 60: down to 2x once the hold is over (120 >= 117.42).
        let changes = run(&mut d, &mut now, 60.0, 4.0, 120.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![1]);
        assert_eq!(d.count(), 1);

        // At 30 toward a 60 Hz monitor: 2x; a window at 27 takes 3x, and back at 30, 2x again.
        let mut d = Dynamic::new();
        run(&mut d, &mut now, 30.0, 1.5, 60.0, 3);
        assert_eq!(d.count(), 1);
        let changes = run(&mut d, &mut now, 27.0, 3.0, 60.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![2]);
        let changes = run(&mut d, &mut now, 30.0, 4.0, 60.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn down_from_the_most_to_what_clears_the_mark() {
        // A menu at 50 toward 240: 4x.
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        run(&mut d, &mut now, 50.0, 1.5, 240.0, 3);
        assert_eq!(d.count(), 3);
        // Then 118: 2x gives 236, over the mark for going down (234.84):
        // down to 2x (maybe by 3x, from the window that saw both), not held
        // at 4x (472 fps toward 240).
        let changes = run(&mut d, &mut now, 118.0, 6.0, 240.0, 3);
        assert!(changes.iter().all(|c| c.to < c.from), "{changes:?}");
        assert_eq!(changes.last().map(|c| c.to), Some(1), "{changes:?}");
        assert_eq!(d.count(), 1);
        // Measured at 118 from 4x: straight to 2x.
        let mut e = Dynamic::starting(3);
        let changes = run(&mut e, &mut now, 118.0, 1.5, 240.0, 3);
        assert_eq!(changes.iter().map(|c| (c.from, c.to)).collect::<Vec<_>>(), vec![(3, 1)]);
        // Then 77: 2x (154) is short of 95% (228), 3x (231) reaches it: up to 3x.
        let changes = run(&mut d, &mut now, 77.0, 4.0, 240.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![2]);

        // From 4x at 115: 2x gives 230, short of the mark (234.84) though over
        // 95%: the count comes down part of the way, to 3x (345), not held at 4x.
        let mut d = Dynamic::new();
        run(&mut d, &mut now, 50.0, 1.5, 240.0, 3);
        assert_eq!(d.count(), 3);
        let changes = run(&mut d, &mut now, 115.0, 4.0, 240.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![2]);
        assert_eq!(d.count(), 2);
    }

    #[test]
    fn it_starts_from_the_count_in_use() {
        // 4x in use when dynamic is asked for, the title at 58 toward 240: 4x stays, no change.
        let mut d = Dynamic::starting(3);
        let mut now = Instant::now();
        assert_eq!(d.count(), 3);
        assert!(run(&mut d, &mut now, 58.0, 3.0, 240.0, 3).is_empty());
        assert_eq!(d.count(), 3);
        // At 125 it comes down at once (no change to hold from).
        let mut d = Dynamic::starting(3);
        let changes = run(&mut d, &mut now, 125.0, 1.5, 240.0, 3);
        assert_eq!(changes.iter().map(|c| (c.from, c.to)).collect::<Vec<_>>(), vec![(3, 1)]);
    }

    /// FAVELA: a 6x card (RTX 50, most 5): up to 5x and 6x where the title
    /// needs them; a 4x card (most 3) chooses as it always did.
    #[test]
    fn a_6x_card_reaches_5x_and_6x_and_a_4x_card_is_as_before() {
        // 40 toward 240: 6x (240); 48: 5x (240); 60: 4x, as on a 4x card.
        assert_eq!(choose(40.0, 240.0, 5), 5);
        assert_eq!(choose(48.0, 240.0, 5), 4);
        assert_eq!(choose(60.0, 240.0, 5), 3);
        // 30 toward 240: none reaches it, 6x.
        assert_eq!(choose(30.0, 240.0, 5), 5);
        // The same title on a 4x card: 4x.
        assert_eq!(choose(40.0, 240.0, 3), 3);
        assert_eq!(choose(48.0, 240.0, 3), 3);
        // On a 4x card the choice is a 6x card's, held to 4x: nothing else changes.
        for rate in (10..=400).map(f64::from) {
            for target in [60.0, 90.0, 120.0, 144.0, 165.0, 240.0, 360.0, 480.0] {
                let six = choose(rate, target, 5);
                assert!((1..=5).contains(&six));
                assert_eq!(choose(rate, target, 3), six.min(3), "rate {rate} target {target}");
                if six > 1 {
                    assert!(rate * f64::from(six) < target * REACH, "rate {rate} target {target} n {six}");
                }
            }
        }
    }

    #[test]
    fn on_a_6x_card_it_goes_up_to_6x_and_back_down() {
        let mut d = Dynamic::new();
        let mut now = Instant::now();
        run(&mut d, &mut now, 40.0, 1.5, 240.0, 5);
        assert_eq!(d.count(), 5);
        // 80 fps: 3x gives 240, over the mark for going down (234.84): down to 3x.
        let changes = run(&mut d, &mut now, 80.0, 4.0, 240.0, 5);
        assert_eq!(changes.last().map(|c| c.to), Some(2), "{changes:?}");
        assert!(changes.iter().all(|c| c.to < c.from), "{changes:?}");
        // 45: 5x (225) is short of 95% (228), 6x (270): up to 6x.
        let changes = run(&mut d, &mut now, 45.0, 4.0, 240.0, 5);
        assert_eq!(changes.last().map(|c| c.to), Some(5), "{changes:?}");
        assert!(changes.iter().all(|c| c.to > c.from), "{changes:?}");
        // The card's most drops to 4x (another generator, Streamline's step down): 4x at once.
        let changes = run(&mut d, &mut now, 45.0, 0.1, 240.0, 3);
        assert_eq!(changes.iter().map(|c| c.to).collect::<Vec<_>>(), vec![3]);
        assert_eq!(d.count(), 3);
    }
}
