//! FAVELA: the title's sound output, watched, and opened again when it is lost.
//!
//! The title does not play through XAudio2 (only its Bink videos do): its own mixer fills
//! rings that an audio thread pumps into an `ISpatialAudioClient` stream on the default
//! playback device, all the host's own COM. On a device change (an `IMMNotificationClient`
//! of the title's) its recovery thread closes and opens the output until that succeeds. When
//! the list of playback devices is empty at some moment in between (a monitor with the only
//! active output is unplugged), the audio thread also enters the mode without an output,
//! in which the mixer writes zeros; the recovery thread then finds the next device, but
//! leaves that mode only when the setup had failed at the title's *start*
//! (`AudioOutput::boot_failed`). So the title stays silent until it is restarted.
//!
//! [`title_gave_up`] marks the mode as the start's failure does, so that the title's own
//! recovery leaves it; a thread here asks the title for another reopening, the way its
//! notification does, when the output is found lost in another way ([`judge`]). Nothing is
//! asked while the sound works (`LARP_AUDIO_RECOVER=0`: never).
//!
//! The watch (`LARP_AUDIO_WATCH=0`: off) counts late and dry periods of the pump, looks at the
//! samples on their way out (silence, NaN), reads Windows' own meter of this process, and
//! logs changes only.
//!
//! Which device that output is opened on, and the speaker layout the title mixes for, are
//! chosen in [`route`] (`LARP_AUDIO_DEVICE`, `LARP_AUDIO_LAYOUT`; `LARP_AUDIO_ROUTE=0`: none
//! of it).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use larp_game::hooks::AudioOutput;
use larp_loader::callhook::{Before, Regs, hook_entry};

use judge::{DeviceCheck, Event, Judge, Look, Reason, State};

mod judge;
pub(crate) mod no_output_pace;
mod patience;
pub mod route;
mod windows_audio;
pub(crate) mod xaudio;

/// A gap between two pumps of the output from which it counts as late (Windows asks for a
/// period every 10 ms).
const LATE_MS: u32 = 30;
/// How often the pump looks at the samples.
const SCAN_MS: u32 = 200;

/// Whether the title's output is opened again when it is lost (`LARP_AUDIO_RECOVER`; on).
fn recover_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_AUDIO_RECOVER").unwrap_or(true))
}

/// Whether the output is watched (`LARP_AUDIO_WATCH`; on).
fn watch_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_AUDIO_WATCH").unwrap_or(true))
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static LAYOUT: OnceLock<&'static AudioOutput> = OnceLock::new();
/// The mode without an output was entered because no playback device was active (not by the
/// title's suspension, which uses the same mode).
static NO_DEVICE: AtomicBool = AtomicBool::new(false);
/// Changes of Windows' playback devices, as its notifications count them.
static DEVICE_CHANGES: AtomicU32 = AtomicU32::new(0);

/// A byte of the title's, which its own threads write.
///
/// # Safety
/// `at` is mapped, writable and stays so.
unsafe fn byte(at: usize) -> &'static AtomicU8 {
    // SAFETY: the caller's byte.
    unsafe { AtomicU8::from_ptr(at as *mut u8) }
}

/// A 32-bit word of the title's, as [`byte`].
///
/// # Safety
/// As [`byte`], and aligned to 4.
unsafe fn word(at: usize) -> &'static AtomicU32 {
    // SAFETY: the caller's word.
    unsafe { AtomicU32::from_ptr(at as *mut u32) }
}

/// The title's state of its output.
///
/// # Safety
/// `engine` is the title's audio engine, of the build `o` is for.
unsafe fn read_state(engine: usize, o: &AudioOutput) -> State {
    // SAFETY: fields of the live engine.
    unsafe {
        let on = |at: usize| byte(engine + at).load(Ordering::Acquire) & 1 != 0;
        State {
            no_output: on(o.no_output),
            elsewhere: on(o.paused) || on(o.background),
            open: on(o.open),
            devices: word(engine + o.devices).load(Ordering::Acquire),
            asked: on(o.asked),
            reopening: on(o.reopening),
            done: on(o.done),
        }
    }
}

/// Asks the title to open its output again, as its own notification does (nothing while it
/// already does). With `leave_mode`, its recovery also leaves the mode without an output.
///
/// # Safety
/// As [`read_state`]; `base` is the title's image.
unsafe fn ask(base: usize, engine: usize, o: &AudioOutput, leave_mode: bool) -> bool {
    // SAFETY: fields of the live engine and a byte of the image's data.
    unsafe {
        let state = read_state(engine, o);
        if state.reopening || !state.done {
            return false;
        }
        if leave_mode {
            byte(base + o.boot_failed).store(1, Ordering::Release);
        }
        byte(engine + o.asked).store(1, Ordering::Release);
    }
    true
}

/// Entering the mode without an output: whether it is for want of a playback device. If so and
/// with `recover`, the title's recovery thread is made to leave the mode once it has one.
///
/// # Safety
/// As [`ask`].
unsafe fn mark_gave_up(base: usize, engine: usize, o: &AudioOutput, recover: bool) -> bool {
    // SAFETY: the caller's.
    unsafe {
        let none = word(engine + o.devices).load(Ordering::Acquire) == 0;
        if none && recover {
            byte(base + o.boot_failed).store(1, Ordering::Release);
        }
        none
    }
}

/// The title enters its mode without an output (called before it does).
pub fn title_gave_up(engine: usize) {
    let Some(o) = LAYOUT.get() else { return };
    let base = BASE.load(Ordering::Acquire);
    if base != 0 && engine != 0 {
        // SAFETY: the title's engine, passed to its own function.
        let none = unsafe { mark_gave_up(base, engine, o, recover_on()) };
        NO_DEVICE.store(none, Ordering::Release);
    }
}

/// The title leaves its mode without an output.
pub fn title_recovered() {
    NO_DEVICE.store(false, Ordering::Release);
}

// What the title's audio thread leaves for the watch.
static MANAGER: AtomicUsize = AtomicUsize::new(0);
static LAST_PUMP: AtomicU32 = AtomicU32::new(0);
static LAST_SCAN: AtomicU32 = AtomicU32::new(0);
static LAST_READS: AtomicU32 = AtomicU32::new(0);
static READS: AtomicU32 = AtomicU32::new(0);
static PUMPS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU32 = AtomicU32::new(0);
static DRY: AtomicU32 = AtomicU32::new(0);
static WORST: AtomicU32 = AtomicU32::new(0);
static PEAK: AtomicU32 = AtomicU32::new(0);
static BAD: AtomicU32 = AtomicU32::new(0);
static SCANS: AtomicU32 = AtomicU32::new(0);

/// Entered at the output's pump (`rcx` the stream manager), on the title's audio thread.
unsafe extern "C" fn before_pump(regs: *mut Regs) {
    let Some(o) = LAYOUT.get() else { return };
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the thunk's registers; the manager is the title's, live in its own function,
    // and its rings are only freed while this thread does not pump.
    unsafe {
        let manager = (*regs).rcx as usize;
        MANAGER.store(manager, Ordering::Relaxed);
        let pump = word(base + o.last_pump_ms).load(Ordering::Relaxed);
        let before = LAST_PUMP.swap(pump, Ordering::Relaxed);
        if pump == before {
            return;
        }
        PUMPS.fetch_add(1, Ordering::Release);
        let reads = READS.load(Ordering::Relaxed);
        let read = LAST_READS.swap(reads, Ordering::Relaxed) != reads;
        if before != 0 {
            let gap = pump.wrapping_sub(before);
            if (LATE_MS..1 << 31).contains(&gap) {
                LATE.fetch_add(1, Ordering::Relaxed);
                WORST.fetch_max(gap, Ordering::Relaxed);
            }
            if !read && word(manager + o.channels).load(Ordering::Relaxed) != 0 {
                DRY.fetch_add(1, Ordering::Relaxed);
            }
        }
        if pump.wrapping_sub(LAST_SCAN.load(Ordering::Relaxed)) < SCAN_MS {
            return;
        }
        LAST_SCAN.store(pump, Ordering::Relaxed);
        for i in 0..(word(manager + o.streams).load(Ordering::Relaxed) as usize).min(2) {
            let ring = manager + o.rings + i * o.ring_size;
            let data = (ring as *const usize).read();
            let bytes = word(ring + 8).load(Ordering::Relaxed) as usize;
            if data != 0 && data.is_multiple_of(4) && bytes <= 1 << 20 {
                let (peak, bad) = look_at(std::slice::from_raw_parts(data as *const AtomicU32, bytes / 4));
                PEAK.fetch_max(peak.to_bits(), Ordering::Relaxed);
                BAD.fetch_add(bad, Ordering::Relaxed);
            }
        }
        SCANS.fetch_add(1, Ordering::Release);
    }
}

/// Entered at a ring's read (`rcx` the ring, `r9d` the channel): one per channel for each
/// period there are samples for, so a pump without one had none (a gap in the sound).
unsafe extern "C" fn before_ring_read(regs: *mut Regs) {
    let Some(o) = LAYOUT.get() else { return };
    // SAFETY: the thunk's registers.
    let (ring, channel) = unsafe { ((*regs).rcx as usize, (*regs).r9 as u32) };
    let manager = MANAGER.load(Ordering::Relaxed);
    if channel == 0 && manager != 0 && ring == manager + o.rings {
        READS.fetch_add(1, Ordering::Relaxed);
    }
}

/// The highest magnitude of the finite samples, and how many are not finite.
fn look_at(samples: &[AtomicU32]) -> (f32, u32) {
    let (mut peak, mut bad) = (0u32, 0u32);
    for s in samples {
        // Magnitudes of finite floats compare as their bits do.
        let m = s.load(Ordering::Relaxed) & 0x7FFF_FFFF;
        if m >= 0x7F80_0000 {
            bad += 1;
        } else {
            peak = peak.max(m);
        }
    }
    (f32::from_bits(peak), bad)
}

/// Starts the watch of the title's output in the image at `base`. Call before the title runs.
pub fn install(base: usize, layout: &'static AudioOutput) {
    if larp_gpu::prep_only::on() {
        return;
    }
    patience::install(base, layout);
    route::install(base, layout);
    if !(recover_on() || watch_on()) || LAYOUT.set(layout).is_err() {
        return;
    }
    BASE.store(base, Ordering::Release);
    no_output_pace::tell();
    if watch_on() {
        // Both loops' pumps: the PCs seen so far run the one after a wait.
        let pumps = [(&layout.pump_after_wait, before_pump as Before), (&layout.pump, before_pump as Before)];
        for (f, before) in std::iter::once((&layout.ring_read, before_ring_read as Before)).chain(pumps) {
            // SAFETY: the table is for this exact image, mapped at `base`, and no title code
            // runs yet; `hook_entry` checks the prologue (pushes only).
            if let Err(e) = unsafe { hook_entry(base + f.rva, f.entry, before) } {
                // Without the reads every pump would look dry: the pump goes unwatched too.
                tracing::warn!("hook: the sound output at title+{:#x} not watched: {e}", f.rva);
                break;
            }
        }
    }
    let spawned = std::thread::Builder::new().name("favela-audio-watch".into()).spawn(move || run(base, layout));
    tracing::info!(
        target: "larp_gpu::host",
        recover = recover_on(),
        watch = watch_on(),
        thread = spawned.is_ok(),
        "audio: the title's sound output is watched, and opened again if lost (LARP_AUDIO_WATCH, LARP_AUDIO_RECOVER)"
    );
}

fn run(base: usize, o: &'static AudioOutput) {
    let started = Instant::now();
    let mut judge = Judge::new(recover_on());
    let mut check = DeviceCheck::default();
    let mut windows = windows_audio::Watch::new();
    let (mut meter_at, mut changes_told, mut stalls_at) = (0u64, 0u32, 0u64);
    // A reopening of ours is under way (asked and not yet seen over).
    let mut ours = false;
    // The device or the layout chosen changed (F10, the launcher): a reopening is owed.
    let mut chosen_anew = false;
    // The layout and the channels last told.
    let mut mix_told = None;
    while !crate::modules::lifecycle::title_ending() {
        std::thread::sleep(Duration::from_millis(200));
        let now = started.elapsed().as_millis() as u64;
        // SAFETY: the title's own global, in its mapped image.
        let engine = unsafe { AtomicUsize::from_ptr((base + o.engine) as *mut usize) }.load(Ordering::Acquire);
        if engine == 0 {
            continue;
        }
        // SAFETY: the engine lives until the process ends.
        let state = unsafe { read_state(engine, o) };
        chosen_anew |= route::take_changed();
        // SAFETY: as above; nothing is asked while the title already reopens.
        if chosen_anew && unsafe { ask(base, engine, o, false) } {
            chosen_anew = false;
            ours = true;
            windows.forget();
            tracing::info!(target: "larp_gpu::host", "audio: the title's sound output is opened again: the device or the layout chosen changed (audio_device, audio_layout)");
        }
        if state.settled() && !state.no_output {
            // SAFETY: the title's own dwords, in its image and in the manager its pump gave.
            let mix = unsafe {
                let manager = MANAGER.load(Ordering::Relaxed);
                let channels = if manager == 0 { 0 } else { word(manager + o.channels).load(Ordering::Relaxed) };
                (word(base + o.layout_active).load(Ordering::Relaxed), channels)
            };
            if mix.1 != 0 && mix_told.replace(mix) != Some(mix) {
                tracing::info!(
                    target: "larp_gpu::host",
                    layout = route::title_layout_name(mix.0),
                    index = mix.0,
                    channels = mix.1,
                    "audio: the title mixes for this speaker layout (its own mix: one 32-bit float channel each, as static objects of Windows' spatial sound; LARP_AUDIO_LAYOUT)"
                );
            }
        }
        let changes = DEVICE_CHANGES.load(Ordering::Acquire);
        let mut other_device = false;
        if check.due(now, changes, state.settled()) {
            let same = windows.title_on_default(engine + o.device_id);
            other_device = same == Some(false);
            check.compared(now, !other_device);
            if std::mem::replace(&mut changes_told, changes) != changes {
                tracing::info!(
                    target: "larp_gpu::host",
                    changes,
                    devices = state.devices,
                    title_on_default = ?same,
                    silent_mode = state.no_output,
                    "audio: Windows' playback devices changed"
                );
            }
        }
        let scanned = SCANS.swap(0, Ordering::AcqRel) > 0;
        let samples = scanned.then(|| (f32::from_bits(PEAK.swap(0, Ordering::Relaxed)), BAD.swap(0, Ordering::Relaxed)));
        let pumps = PUMPS.load(Ordering::Acquire);
        let mut meter = None;
        if watch_on() && now >= meter_at {
            meter_at = now + 1_000;
            xaudio::tell();
            if pumps > 0 && state.settled() {
                meter = windows.meter(engine + o.device_id, now);
            }
        }
        let look = Look {
            now,
            state,
            no_device: NO_DEVICE.load(Ordering::Acquire),
            pumps,
            late: LATE.swap(0, Ordering::Relaxed),
            dry: DRY.swap(0, Ordering::Relaxed),
            worst: WORST.swap(0, Ordering::Relaxed),
            samples,
            meter,
            other_device,
        };
        if now >= stalls_at {
            stalls_at = now + 10_000;
            let (ridden, longest, reopened) = patience::taken();
            if ridden + reopened > 0 {
                tracing::info!(
                    target: "larp_gpu::host",
                    stalls = ridden,
                    longest_ms = longest,
                    reopened,
                    "audio: the title's sound stream stalled and went on without reopening its output (reopened: stalls past the patience; LARP_AUDIO_PATIENCE)"
                );
            }
        }
        for event in judge.look(&look) {
            match event {
                Event::Reopen(reason) => {
                    // SAFETY: as above.
                    let taken = unsafe { ask(base, engine, o, reason == Reason::StuckSilent) };
                    ours |= taken;
                    windows.forget();
                    tracing::warn!(target: "larp_gpu::host", taken, "audio: the title's sound output is opened again: {}", reason.words());
                }
                Event::Reopened { ms } => {
                    windows.forget();
                    let by = if std::mem::take(&mut ours) { "the watch (LARP_AUDIO_RECOVER)" } else { "the title itself" };
                    tracing::info!(target: "larp_gpu::host", ms, by, "audio: the title opened its sound output again");
                }
                _ => event.tell(),
            }
        }
    }
}

#[cfg(test)]
mod tests;
