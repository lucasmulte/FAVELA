//! FAVELA: the title's sound threads while it has no playback device.
//!
//! The title mixes 256 samples a pass, 187.5 passes a second, held to that by the room in its
//! output's rings. With no stream open there is always room: it mixes on every pass of its loop
//! (about 230 a second seen), and its recovery thread tries to open an output each 100 ms for as
//! long as there is none. `LARP_AUDIO_NO_OUTPUT_PACE` (off) lengthens the `Sleep` calls behind
//! those two: `mix` holds the mixing to 187.5 a second, `retry` tries each 2 s, `1` does both.
//! Nothing changes while the title has an output. It needs the watch or the recovery on (both
//! are by default), whose table says where the calls are.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// 256 samples at 48 kHz, in thirds of a microsecond (5,333.3 us).
const PERIOD: u64 = 16_000;
/// Further behind than this many passes: the loop stood still, and nothing is caught up.
const BEHIND: u64 = 4 * PERIOD;
const RETRY_MS: u32 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Asked {
    mix: bool,
    retry: bool,
}

fn asked_in(value: Option<&str>) -> Asked {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("mix") => Asked { mix: true, retry: false },
        Some("retry") => Asked { mix: false, retry: true },
        Some("1" | "on" | "true" | "yes") => Asked { mix: true, retry: true },
        _ => Asked::default(),
    }
}

fn asked() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| asked_in(std::env::var("LARP_AUDIO_NO_OUTPUT_PACE").ok().as_deref()))
}

/// The mixing loop's clock: when its next pass is due, in thirds of a microsecond.
#[derive(Default)]
struct Pace {
    due: Option<u64>,
}

impl Pace {
    /// How long the sleep behind a pass takes at `now`, where the title asked for `ms`.
    fn sleep_ms(&mut self, now: u64, ms: u32) -> u32 {
        let due = match self.due {
            Some(due) if now <= due + PERIOD + BEHIND && due <= now + PERIOD => due + PERIOD,
            _ => now + PERIOD / 2,
        };
        self.due = Some(due);
        ms.max((due.saturating_sub(now) / 3_000) as u32)
    }
}

/// Says that the setting is on, before the title runs.
pub(super) fn tell() {
    let Asked { mix, retry } = asked();
    if mix || retry {
        tracing::info!(
            target: "larp_gpu::host",
            mix,
            retry,
            "audio: without a playback device the title mixes at its output's pace and looks for one less often (LARP_AUDIO_NO_OUTPUT_PACE)"
        );
    }
}

/// The title calls `Sleep(ms)`, returning to `place` in its image: how long to sleep.
pub(crate) fn sleep_ms(place: usize, ms: u32) -> u32 {
    let asked = asked();
    if asked == Asked::default() || !super::NO_DEVICE.load(Ordering::Relaxed) {
        return ms;
    }
    let Some(o) = super::LAYOUT.get() else { return ms };
    let paced = if asked.mix && place == o.mix_slept {
        static PACE: Mutex<Pace> = Mutex::new(Pace { due: None });
        static START: OnceLock<Instant> = OnceLock::new();
        let now = START.get_or_init(Instant::now).elapsed().as_micros() as u64 * 3;
        // Only the title's one mixing thread comes here.
        PACE.lock().unwrap_or_else(|e| e.into_inner()).sleep_ms(now, ms)
    } else if asked.retry && place == o.retry_slept {
        ms.max(RETRY_MS)
    } else {
        return ms;
    };
    static TOLD: AtomicBool = AtomicBool::new(false);
    if !TOLD.swap(true, Ordering::Relaxed) {
        tracing::info!(target: "larp_gpu::host", "audio: no playback device: the title's sound threads are paced (LARP_AUDIO_NO_OUTPUT_PACE)");
    }
    paced
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked() {
        for v in [None, Some(""), Some("0"), Some("off"), Some("maybe")] {
            assert_eq!(asked_in(v), Asked::default(), "{v:?}");
        }
        assert_eq!(asked_in(Some(" MIX ")), Asked { mix: true, retry: false });
        assert_eq!(asked_in(Some("retry")), Asked { mix: false, retry: true });
        assert_eq!(asked_in(Some("1")), Asked { mix: true, retry: true });
    }

    /// Passes a second of a loop whose pass takes `mix_us`, `Sleep(n)` taking `n` ms and
    /// `over_us`; the title asks for what is left of 4.333 ms.
    fn passes(mix_us: u64, over_us: u64, paced: bool) -> u64 {
        let (mut pace, mut now, mut n) = (Pace::default(), 0u64, 0);
        while now < 10_000_000 {
            now += mix_us;
            let ms = (4_333u64.saturating_sub(mix_us) / 1_000) as u32;
            let ms = if paced { pace.sleep_ms(now * 3, ms) } else { ms };
            now += u64::from(ms) * 1_000 + over_us;
            n += 1;
        }
        n / 10
    }

    #[test]
    fn the_mixing_keeps_the_outputs_pace() {
        for (mix, over) in [(2_700, 600), (2_500, 400), (1_200, 500), (3_900, 450)] {
            assert!(passes(mix, over, false) > 200, "{mix} {over}");
            let paced = passes(mix, over, true);
            assert!((186..=188).contains(&paced), "{mix} {over}: {paced}");
        }
    }

    #[test]
    fn a_stop_is_not_caught_up_and_no_sleep_gets_shorter() {
        let mut pace = Pace::default();
        pace.sleep_ms(0, 1);
        // Ten seconds later: no run of short sleeps to make up for them.
        let now = 30_000_000;
        pace.sleep_ms(now, 1);
        assert!(pace.due.is_some_and(|due| due > now));
        assert!(pace.sleep_ms(now, 9) >= 9);
    }
}
