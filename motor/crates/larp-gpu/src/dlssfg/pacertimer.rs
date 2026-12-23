//! `LARP_FG_PACER_TIMER` (by itself on AMD's and Intel's cards, UNTESTED
//! there): the pacer of the layer's own generator waits on a high-resolution
//! timer.
//!
//! The pacer shows each generated picture, and the title's own after it, at
//! its time. It waits on its condition variable, whose time-out is whole
//! milliseconds and can end late; at 2x of 60 fps a picture is due every
//! 8.3 ms, so that lateness is unevenness of the shown frames. Here it
//! waits on a timer of the system's high resolution up to a little before
//! the time (`Clock::spin`), then watches the clock, with nothing of the
//! presenting side held in either. The pictures and their times are the
//! same.
//!
//! Only this path has it: FSR's generator (any maker's card, and what an
//! RTX 20/30 has) and DLSS's without Streamline. Streamline and XeSS pace
//! their own.
//!
//! Adapted from skuza-oss/vodka 0.9.0 (`PacerTimer`, eb7f416;
//! GPL-3.0-or-later).

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
    SetWaitableTimer, TIMER_MODIFY_STATE, WaitForMultipleObjects,
};

/// How long before the time the timer ends and the clock is watched, in
/// microseconds (VODKA's; `LARP_FG_PACER_SPIN_US`).
const SPIN_US: u64 = 750;
const SPIN_US_MOST: u64 = 3_000;

pub(super) struct Clock {
    timer: OwnedHandle,
    /// Set by [`wake`]; resets itself when a wait takes it, so one set
    /// before the wait began ends it at once.
    wake: OwnedHandle,
    spin: Duration,
}

/// The pacer's clock: none with the switch off, or where the system has no
/// such timer (before Windows 10 1803), which leaves the wait as it was.
pub(super) fn clock() -> Option<&'static Clock> {
    static CLOCK: OnceLock<Option<Clock>> = OnceLock::new();
    CLOCK
        .get_or_init(|| {
            let on = larp_core::switch::asked_by_pc("LARP_FG_PACER_TIMER")
                .unwrap_or_else(|| by_itself(crate::vendor_profile::vendor(), larp_core::processor::usable()));
            if !on {
                return None;
            }
            let spin = spin_of(std::env::var("LARP_FG_PACER_SPIN_US").ok().as_deref());
            let clock = Clock::new(spin);
            tracing::info!(
                target: "larp_gpu::host",
                spin_us = spin.as_micros() as u64,
                made = clock.is_some(),
                "frame generation: LARP_FG_PACER_TIMER: the pacer waits on a high-resolution timer (UNTESTED on AMD's and Intel's cards)"
            );
            clock
        })
        .as_ref()
}

/// Unasked (22/12): on a card of `vendor` AMD or Intel, which generates with
/// FSR's unless XeSS is chosen, with more than eight usable hardware
/// `threads`: watching the clock takes part of one for each shown picture.
fn by_itself(vendor: u32, threads: usize) -> bool {
    matches!(vendor, crate::amdgen::VENDOR_AMD | crate::amdgen::VENDOR_INTEL) && threads > 8
}

/// What waits may have changed: the pacer looks again. Nothing with the
/// switch off.
pub(super) fn wake() {
    if let Some(clock) = clock() {
        clock.wake();
    }
}

fn spin_of(value: Option<&str>) -> Duration {
    Duration::from_micros(value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(SPIN_US).min(SPIN_US_MOST))
}

fn owned(raw: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: a handle just made, owned here once.
    (!raw.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(raw) })
}

impl Clock {
    fn new(spin: Duration) -> Option<Self> {
        // SAFETY: an unnamed timer of the default security; no pointer of ours is read.
        let timer = owned(unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
            )
        })?;
        // SAFETY: as above: an event that resets itself, not set.
        let wake = owned(unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) })?;
        Some(Self { timer, wake, spin })
    }

    fn wake(&self) {
        // SAFETY: our event, alive.
        unsafe { SetEvent(self.wake.as_raw_handle()) };
    }

    /// Returns at `at`, or as soon as [`wake`] is called before the last
    /// `spin`. Never with a lock held: the caller looks at what waits again
    /// afterwards.
    pub(super) fn wait_until(&self, at: Instant) {
        let sleep = at.saturating_duration_since(Instant::now()).saturating_sub(self.spin);
        if !sleep.is_zero() && !self.sleep(sleep) {
            return;
        }
        while Instant::now() < at {
            std::hint::spin_loop();
        }
    }

    /// About `time`, or less where woken, on the timer alone: for a look taken
    /// again and again (at the card's progress), where watching the clock
    /// would take a core for milliseconds.
    pub(super) fn nap(&self, time: Duration) {
        self.sleep(time);
    }

    /// Whether the timer ran out; not when woken, or when the system refused
    /// (the caller looks again).
    fn sleep(&self, time: Duration) -> bool {
        let handles = [self.timer.as_raw_handle(), self.wake.as_raw_handle()];
        // Relative, in 100 ns; the time-out is only for a timer that never ends.
        let due = -i64::try_from(time.as_nanos().div_ceil(100)).unwrap_or(i64::MAX);
        let most = u32::try_from(time.as_millis()).unwrap_or(1_000).saturating_add(50);
        // SAFETY: our two handles, alive through the call; `due` is read by it alone. Only the pacer arms the timer.
        unsafe {
            if SetWaitableTimer(handles[0], &due, 0, None, std::ptr::null(), 0) == 0 {
                std::thread::sleep(time.min(Duration::from_millis(1)));
                return false;
            }
            WaitForMultipleObjects(2, handles.as_ptr(), 0, most) == WAIT_OBJECT_0
        }
    }
}

#[cfg(test)]
mod pacertimer_tests {
    use super::{Clock, Duration, Instant, by_itself, spin_of};

    /// Never on NVIDIA's (the PC this project is measured on), nor where a
    /// watched clock would take an eighth of the processor.
    #[test]
    fn unasked_only_on_amds_and_intels_cards_beside_enough_threads() {
        assert!(by_itself(0x1002, 12) && by_itself(0x8086, 16));
        assert!(!by_itself(0x1002, 8) && !by_itself(0x10de, 24) && !by_itself(0, 24));
    }

    #[test]
    fn the_spin_is_bounded_and_has_a_default() {
        assert_eq!(spin_of(None), Duration::from_micros(750));
        assert_eq!(spin_of(Some("fast")), Duration::from_micros(750));
        assert_eq!(spin_of(Some(" 0 ")), Duration::ZERO);
        assert_eq!(spin_of(Some("9000")), Duration::from_micros(3_000));
    }

    #[test]
    fn a_wait_is_never_short_and_a_wake_before_it_ends_it() {
        let Some(clock) = Clock::new(Duration::from_micros(750)) else { return };
        let at = Instant::now() + Duration::from_millis(6);
        clock.wait_until(at);
        assert!(Instant::now() >= at);
        // One already past.
        clock.wait_until(at);
        // Woken between the look at what waits and the wait.
        clock.wake();
        let began = Instant::now();
        clock.wait_until(began + Duration::from_secs(5));
        assert!(began.elapsed() < Duration::from_secs(4));
        // The wake was taken: the next wait runs whole.
        let at = Instant::now() + Duration::from_millis(3);
        clock.wait_until(at);
        assert!(Instant::now() >= at);
    }

    #[test]
    fn a_wake_from_another_thread_ends_the_wait() {
        let Some(clock) = Clock::new(Duration::ZERO) else { return };
        let began = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(20));
                clock.wake();
            });
            clock.wait_until(began + Duration::from_secs(5));
        });
        assert!(began.elapsed() < Duration::from_secs(4));
    }
}
