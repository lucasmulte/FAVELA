// SPDX-License-Identifier: GPL-3.0-or-later
//! What the card's driver may do with the title's programs while the game runs
//! (`LARP_D3D12_BACKGROUND`).
//!
//! A driver may make a program again on threads of the runtime's once it has seen how it is used,
//! and run the better one from then on. A program says how much of that it wants through
//! `ID3D12Device6::SetBackgroundProcessingMode`. Until 22/12 the layer only ever switched it off:
//! one crash of 07/12 ended inside NVIDIA's driver while four of those threads were compiling.
//! What that costs on the card was never measured, so the ways are here side by side.
//!
//! A program that says nothing does not get all of it either: NVIDIA writes that its driver stops
//! the work by itself where it sees a risk that the processor's share holds the frame rate back
//! ("In-Game GPU Profiling for DirectX 12 Using SetBackgroundProcessingMode"), which is most of
//! this title. `keep` is the call that page gives to have the driver go on whatever it sees.
//! What the driver makes gives the same picture: it is its own compiler, run a second time.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{BOOL, Interface};

/// What `LARP_D3D12_BACKGROUND` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    /// Nothing said, or `0`: none (needs Windows' developer mode).
    Off,
    /// `1`: as the driver sees fit, which is what a program gets that says nothing.
    Left,
    /// `keep`: the driver measures and makes programs again for as long as the game runs, even
    /// where it would stop by itself for the processor's sake.
    Keep,
    /// `train`, or `train:<seconds>`: as `keep` for so many seconds from the start; then the driver
    /// makes its programs again from what it saw, and is left to itself.
    Train(Duration),
    /// `swing:<seconds>`, for measuring: none and `keep` by turns, so many seconds each, none first.
    /// One run then holds both sides at the same place, which two runs never do.
    Swing(Duration),
}

/// How long `train` measures when no time is given: past the title screen and some way into the world.
const TRAIN: u64 = 300;

/// How long each turn of `swing` is when no time is given.
const SWING: u64 = 100;

/// Between two looks at whether the driver has settled, and the most lines that says so.
const LOOK: Duration = Duration::from_secs(10);
const LINES: u32 = 40;

fn parse(text: Option<&str>) -> Work {
    let text = text.map(str::trim).unwrap_or_default();
    let (word, seconds) = text.split_once(':').map_or((text, None), |(w, s)| (w.trim(), s.trim().parse().ok()));
    match word.to_ascii_lowercase().as_str() {
        "1" => Work::Left,
        "keep" => Work::Keep,
        "train" => Work::Train(Duration::from_secs(seconds.unwrap_or(TRAIN).clamp(30, 3600))),
        "swing" => Work::Swing(Duration::from_secs(seconds.unwrap_or(SWING).clamp(20, 3600))),
        _ => Work::Off,
    }
}

const ALLOWED: D3D12_BACKGROUND_PROCESSING_MODE = D3D12_BACKGROUND_PROCESSING_MODE_ALLOWED;
const MEASURE: D3D12_BACKGROUND_PROCESSING_MODE = D3D12_BACKGROUND_PROCESSING_MODE_ALLOW_INTRUSIVE_MEASUREMENTS;
const KEEP: D3D12_MEASUREMENTS_ACTION = D3D12_MEASUREMENTS_ACTION_KEEP_ALL;

/// Tells the runtime what the driver may do in the background, once, on the device the title draws with.
pub(crate) fn start(device: &ID3D12Device) {
    let work = parse(std::env::var("LARP_D3D12_BACKGROUND").ok().as_deref());
    let Ok(device) = device.cast::<ID3D12Device6>() else {
        tracing::warn!("host device: this Windows has no say over the driver's background shader work");
        return;
    };
    match work {
        Work::Off => match set(&device, D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK, KEEP, None) {
            Ok(_) => tracing::info!("host device: the driver's background shader work is switched off"),
            Err(error) => tracing::warn!(
                %error,
                "host device: the driver's background shader work could not be switched off (Windows' developer mode is needed)"
            ),
        },
        Work::Left => {
            tracing::info!("host device: the driver's background shader work is left on (LARP_D3D12_BACKGROUND=1)");
            watch(device, ALLOWED, None);
        }
        Work::Keep => {
            tracing::info!("host device: the driver's background shader work is kept on (LARP_D3D12_BACKGROUND=keep)");
            watch(device, MEASURE, None);
        }
        Work::Train(time) => {
            tracing::info!(
                seconds = time.as_secs(),
                "host device: the driver measures the title's shaders for a while (LARP_D3D12_BACKGROUND=train)"
            );
            watch(device, MEASURE, Some(time));
        }
        Work::Swing(turn) => {
            tracing::info!(
                seconds = turn.as_secs(),
                supported = supported(&device),
                "host device: the driver's background shader work off and on by turns (LARP_D3D12_BACKGROUND=swing), for measuring only"
            );
            if let Err(error) = std::thread::Builder::new().name("larp-driver-work".into()).spawn(move || swing(&device, turn)) {
                tracing::warn!(%error, "host device: no thread for the turns of the driver's background shader work");
            }
        }
    }
}

/// None and `keep` by turns, for as long as the game runs; the log has a line at each turn. What
/// the driver had learned is thrown away as a turn without it begins, so that each starts alike.
fn swing(device: &ID3D12Device6, turn: Duration) {
    loop {
        for (on, mode, action) in [
            (false, D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK, D3D12_MEASUREMENTS_ACTION_DISCARD_PREVIOUS),
            (true, MEASURE, KEEP),
        ] {
            match set(device, mode, action, None) {
                Ok(_) => tracing::info!(on, "host device: the driver's background shader work: its turn"),
                Err(error) => {
                    tracing::warn!(on, %error, "host device: the driver's background shader work: the turn was refused; no more of them");
                    return;
                }
            }
            let ends = Instant::now() + turn;
            let mut settled = false;
            while Instant::now() < ends {
                std::thread::sleep(Duration::from_secs(5));
                // (asked with the turn's own mode: the answer changes nothing)
                if on && !settled && set(device, mode, KEEP, None).is_ok_and(|more| !more) {
                    settled = true;
                    tracing::info!("host device: the driver's background shader work: settled");
                }
            }
        }
    }
}

/// Asks for `mode`, and from then on says in the log when the driver has settled and when it is at
/// work again. `end`: for so long only, then [`trained`].
fn watch(device: ID3D12Device6, mode: D3D12_BACKGROUND_PROCESSING_MODE, end: Option<Duration>) {
    let mut wants = match set(&device, mode, KEEP, None) {
        Ok(wants) => wants,
        Err(error) => {
            tracing::warn!(%error, "host device: the driver does not take this way of its background shader work");
            return;
        }
    };
    tracing::info!(supported = supported(&device), at_work = wants, "host device: the driver's background shader work asked for");
    let look = move || {
        let began = Instant::now();
        let mut lines = 0;
        loop {
            std::thread::sleep(LOOK);
            if end.is_some_and(|end| began.elapsed() >= end) {
                trained(&device);
                return;
            }
            match set(&device, mode, KEEP, None) {
                Ok(now) if now != wants && lines < LINES => {
                    wants = now;
                    lines += 1;
                    tracing::info!(
                        at_work = now,
                        seconds = began.elapsed().as_secs(),
                        "host device: the driver's background shader work: {}",
                        if now { "at work again" } else { "settled" }
                    );
                }
                Ok(_) => {}
                Err(_) => return,
            }
        }
    };
    if let Err(error) = std::thread::Builder::new().name("larp-driver-work".into()).spawn(look) {
        tracing::warn!(%error, "host device: no thread to follow the driver's background shader work; it goes on");
    }
}

/// The end of `train`: the driver makes its programs again from what it saw, first in the queue
/// where Windows allows it (developer mode), and the log says how long that took.
fn trained(device: &ID3D12Device6) {
    // SAFETY: an event of our own, closed below.
    let done = unsafe { CreateEventW(None, true, false, None) }.ok();
    let began = Instant::now();
    let asked = set(device, ALLOWED, D3D12_MEASUREMENTS_ACTION_COMMIT_RESULTS_HIGH_PRIORITY, done)
        .or_else(|_| set(device, ALLOWED, D3D12_MEASUREMENTS_ACTION_COMMIT_RESULTS, done));
    match asked {
        Ok(_) => {
            tracing::info!("host device: the driver's measuring is over; it makes its shaders again from what it saw");
            if let Some(done) = done {
                // SAFETY: the event is open until the end of this function.
                let ended = unsafe { WaitForSingleObject(done, 1_200_000) } == WAIT_OBJECT_0;
                tracing::info!(ended, seconds = began.elapsed().as_secs(), "host device: the driver's shaders made again after its measuring");
                if !ended {
                    // Left open: the runtime still holds it.
                    return;
                }
            }
        }
        Err(error) => tracing::warn!(%error, "host device: the driver did not take the end of its measuring"),
    }
    if let Some(done) = done {
        // SAFETY: ours; signalled, or never given to the runtime.
        let _ = unsafe { CloseHandle(done) };
    }
}

/// Whether the driver has any background work of this kind at all.
fn supported(device: &ID3D12Device6) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
    // SAFETY: the size is the structure's own, and it outlives the call.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS6, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    asked.is_ok() && options.BackgroundProcessingSupported.as_bool()
}

/// One call; `true` while the driver compiles or would like to see more frames. The event is only
/// for the end of a measuring: the runtime refuses one with any other action.
fn set(
    device: &ID3D12Device6,
    mode: D3D12_BACKGROUND_PROCESSING_MODE,
    action: D3D12_MEASUREMENTS_ACTION,
    done: Option<HANDLE>,
) -> windows::core::Result<bool> {
    let mut more = BOOL(0);
    // SAFETY: the event, when there is one, stays open until it is signalled; `more` outlives the call.
    unsafe { device.SetBackgroundProcessingMode(mode, action, done, Some(&raw mut more))? };
    Ok(more.as_bool())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_background_work_asked_for() {
        assert_eq!(parse(None), Work::Off);
        assert_eq!(parse(Some("")), Work::Off);
        assert_eq!(parse(Some("0")), Work::Off);
        assert_eq!(parse(Some("yes")), Work::Off, "only what the page of the switches says");
        assert_eq!(parse(Some(" 1 ")), Work::Left);
        assert_eq!(parse(Some("Keep")), Work::Keep);
        assert_eq!(parse(Some("train")), Work::Train(Duration::from_secs(TRAIN)));
        assert_eq!(parse(Some("Train:180")), Work::Train(Duration::from_secs(180)));
        assert_eq!(parse(Some("train:5")), Work::Train(Duration::from_secs(30)), "never so short that it sees nothing");
        assert_eq!(parse(Some("train:x")), Work::Train(Duration::from_secs(TRAIN)));
        assert_eq!(parse(Some("swing")), Work::Swing(Duration::from_secs(SWING)));
        assert_eq!(parse(Some("swing: 105")), Work::Swing(Duration::from_secs(105)));
    }
}
