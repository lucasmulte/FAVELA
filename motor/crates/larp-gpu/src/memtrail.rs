//! FAVELA (22/12): the card's memory over the last two minutes, for the report of a device
//! removal (`crate::host::log_removal_context`): whether the use climbed to the budget before the
//! card was lost, or stood well under it, is what tells a full card from a hang.
//!
//! The figures are the ones the layer reads anyway (`crate::cardmem`), kept once a second in a
//! fixed ring: nothing is asked of the system for it, and nothing is said unless the card is lost.
//! `LARP_MEMORY_TRAIL=0` keeps none.
//!
//! The idea is VIctory Bogdy 2.7.0's (GPL-3.0-only), whose crash report says the memory of its
//! last minutes; written here from the idea alone.

use std::collections::VecDeque;
use std::fmt::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// One figure a second, for two minutes.
const EVERY: Duration = Duration::from_secs(1);
const MOST: usize = 120;

/// When, the budget and the use, in MB.
type Sample = (Instant, u32, u32);

#[derive(Default)]
struct Trail(VecDeque<Sample>);

impl Trail {
    /// Keeps the figures of `now` if the last kept are [`EVERY`] old. Whether they were kept.
    fn note(&mut self, now: Instant, budget: u64, used: u64) -> bool {
        if self.0.back().is_some_and(|&(at, ..)| now.saturating_duration_since(at) < EVERY) {
            return false;
        }
        if self.0.len() == MOST {
            self.0.pop_front();
        }
        let mb = |bytes: u64| u32::try_from(bytes >> 20).unwrap_or(u32::MAX);
        self.0.push_back((now, mb(budget), mb(used)));
        true
    }

    /// The line of the report: the most used and how near the budget that was, then the use every
    /// ten seconds, oldest first.
    fn text(&self, now: Instant) -> Option<String> {
        let ago = |at: Instant| now.saturating_duration_since(at).as_secs();
        let &(most_at, most_budget, most) = self.0.iter().max_by_key(|s| s.2)?;
        let &(_, budget, used) = self.0.back()?;
        let over = self.0.iter().filter(|s| s.2 > s.1).count();
        let mut text = format!(
            "the card's memory in the last {} s: {used} MB of a budget of {budget} MB at the end; the most {most} of \
             {most_budget} MB, {} s before; over the budget in {over} of {} looks; every 10 s, oldest first:",
            self.0.front().map_or(0, |s| ago(s.0)),
            ago(most_at),
            self.0.len(),
        );
        // From the newest back, so that the last figure is always there.
        let mut picked: Vec<u32> = self.0.iter().rev().step_by(10).map(|s| s.2).collect();
        picked.reverse();
        for used in picked {
            let _ = write!(text, " {used}");
        }
        Some(text)
    }
}

static TRAIL: Mutex<Trail> = Mutex::new(Trail(VecDeque::new()));

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_MEMORY_TRAIL") != Some(false))
}

/// The figures just read. A thread that finds another in here leaves its own out.
pub(crate) fn note(budget: u64, used: u64) {
    if on()
        && let Ok(mut trail) = TRAIL.try_lock()
        && trail.note(Instant::now(), budget, used)
    {
        drop(trail);
        crate::safestart::alive();
    }
}

/// What to say at a device removal; `None`: no figures were kept.
pub(crate) fn text() -> Option<String> {
    TRAIL.try_lock().ok()?.text(Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn one_figure_a_second_for_two_minutes() {
        let start = Instant::now();
        let mut trail = Trail::default();
        for ms in (0..200_000).step_by(100) {
            trail.note(start + Duration::from_millis(ms), 8 * GB, GB);
        }
        assert_eq!(trail.0.len(), MOST);
        let oldest = trail.0.front().unwrap().0.duration_since(start).as_secs();
        assert_eq!(oldest, 80, "the oldest seconds go");
    }

    #[test]
    fn the_report_says_the_climb() {
        let start = Instant::now();
        let mut trail = Trail::default();
        assert_eq!(trail.text(start), None);
        for s in 0..=30 {
            trail.note(start + Duration::from_secs(s), 8 * GB, (6000 + 100 * s) << 20);
        }
        let text = trail.text(start + Duration::from_secs(30)).unwrap();
        assert!(text.contains("in the last 30 s: 9000 MB of a budget of 8192 MB at the end"), "{text}");
        assert!(text.contains("over the budget in 9 of 31 looks"), "{text}");
        assert!(text.ends_with("oldest first: 6000 7000 8000 9000"), "{text}");
    }
}
