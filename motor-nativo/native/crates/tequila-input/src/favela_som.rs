//! From FAVELA's own engine (`gameinput/haptics.rs` and `haptics/bt.rs`, GPL-3.0-or-later): the voice at the other end of a phone call, and the
//! police radio, on the DualSense's speaker (F10 > Controle).
//!
//! The game has no way of its own from those voices to a pad: a call plays in one of its sixteen `SpchDsp` mix groups, the scanner in two groups of
//! its own. In front of the mixer's output step ([`crate::haptics`]) their frames are copied, added up and given to the speaker's ring; "on the pad
//! alone" then empties them in the game's mix, but only while a pad really takes the sound: one that went away gives it back to the PC by itself.
//! The phone's rings and the menus are not in these groups and stay where they are.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use crate::native_actions::joaat;

/// Samples per channel in a frame of the mixer's.
pub(crate) const FRAME: usize = 256;
/// A frame that no other group has added to for this long is complete.
const HOLD: Duration = Duration::from_millis(6);
/// How long after the pad last took sound a voice is still left to it alone.
const READY_MS: u64 = 150;
const MOST_CHANNELS: usize = 16;
const CALLS: usize = 16;

/// Where the voices are heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Pad,
    Pc,
    Both,
    Off,
}

/// How a DualSense without a cable gives the fine vibration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wireless {
    /// Its actuators play the game's haptic sounds (report 0x32).
    Fine,
    /// The same sounds as speeds of the two motors.
    Motors,
    /// Only what the game asks of the motors.
    Off,
}

static ROUTE: AtomicU8 = AtomicU8::new(0);
static ONLY_CALLS: AtomicBool = AtomicBool::new(false);
static VOLUME: AtomicU8 = AtomicU8::new(100);
/// Milliseconds of [`now_ms`] and 1 more when a pad last took the speaker's sound.
static READY: AtomicU64 = AtomicU64::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);
static WIRELESS: AtomicU8 = AtomicU8::new(0);

pub fn set_route(route: Route) {
    let to = match route {
        Route::Pad => 1,
        Route::Both => 2,
        Route::Pc | Route::Off => 0,
    };
    if ROUTE.swap(to, Relaxed) != to {
        crate::haptics::speaker_choice_changed();
    }
}

/// Only the calls, not the police radio.
pub fn set_only_calls(on: bool) {
    ONLY_CALLS.store(on, Relaxed);
}

/// The speaker's volume in percent; 0: silent, and then nothing is taken from the PC either.
pub fn set_volume(percent: u8) {
    let to = percent.min(100);
    if (VOLUME.swap(to, Relaxed) == 0) != (to == 0) {
        crate::haptics::speaker_choice_changed();
    }
}

pub(crate) fn volume() -> f32 {
    f32::from(VOLUME.load(Relaxed)) / 100.0
}

/// Whether the voices go to the pad.
pub(crate) fn takes() -> bool {
    ROUTE.load(Relaxed) != 0 && VOLUME.load(Relaxed) != 0
}

pub fn set_wireless(how: Wireless) {
    WIRELESS.store(1 + how as u8, Relaxed);
}

/// The words of `LARP_DS_BT_HAPTICS`; without them the fine one.
pub fn wireless_in(word: Option<&str>) -> Wireless {
    match word.map(|w| w.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => Wireless::Off,
        Some("rumble" | "motors") => Wireless::Motors,
        _ => Wireless::Fine,
    }
}

pub fn wireless() -> Wireless {
    static ASKED: LazyLock<Wireless> = LazyLock::new(|| wireless_in(std::env::var("LARP_DS_BT_HAPTICS").ok().as_deref()));
    match WIRELESS.load(Relaxed) {
        1 => Wireless::Fine,
        2 => Wireless::Motors,
        3 => Wireless::Off,
        _ => *ASKED,
    }
}

fn now_ms() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64
}

/// A pad has just taken the speaker's sound (or silence, there being none).
pub(crate) fn sounded() {
    READY.store(now_ms() + 1, Relaxed);
}

/// Whether what was copied is emptied in the game's mix.
fn silences(route: u8, copied: bool, ready_ago: Option<u64>) -> bool {
    route == 1 && copied && ready_ago.is_some_and(|ms| ms <= READY_MS)
}

/// Which of the speaker's groups this is: the calls' first, then the scanner's.
fn slot(hash: u32, only_calls: bool) -> Option<usize> {
    static ALL: LazyLock<Vec<u32>> =
        LazyLock::new(|| (0..CALLS).map(|n| joaat(&format!("SpchDsp_{n}"))).chain([joaat("ScannerPos"), joaat("ScannerFE")]).collect());
    ALL.iter().position(|&of| of == hash).filter(|&at| at < CALLS || !only_calls)
}

/// The groups of one frame of the mixer's, added up: the pad has one speaker, so both sides as one.
struct Mix {
    mono: [f32; FRAME],
    /// A bit for each group already in.
    seen: u32,
    since: Option<Instant>,
}

impl Mix {
    const EMPTY: Self = Self { mono: [0.0; FRAME], seen: 0, since: None };

    fn flush(&mut self, out: &mut dyn FnMut(&[f32; FRAME])) {
        if self.seen != 0 {
            out(&self.mono);
        }
        *self = Self::EMPTY;
    }

    fn add(&mut self, slot: usize, left: &[f32], right: &[f32], now: Instant, out: &mut dyn FnMut(&[f32; FRAME])) {
        if self.seen & (1 << slot) != 0 {
            self.flush(out);
        }
        for ((o, l), r) in self.mono.iter_mut().zip(left).zip(right) {
            *o += (l + r) * 0.5;
        }
        self.seen |= 1 << slot;
        self.since.get_or_insert(now);
    }

    fn flush_if_old(&mut self, now: Instant, out: &mut dyn FnMut(&[f32; FRAME])) {
        if self.since.is_some_and(|at| now.duration_since(at) >= HOLD) {
            self.flush(out);
        }
    }
}

static MIX: Mutex<Mix> = Mutex::new(Mix::EMPTY);

/// Any group of the mixer's before its output step, while [`takes`].
///
/// # Safety
/// `hash` and `channels` are the group's own, and `buffers` has that many pointers to [`FRAME`] samples each (or none), which the game reads only
/// after this.
pub(crate) unsafe fn pass(hash: u32, channels: usize, buffers: *const *mut f32) {
    let slot = slot(hash, ONLY_CALLS.load(Relaxed));
    if slot.is_none() && !PENDING.load(Relaxed) {
        return;
    }
    let mut out = |mono: &[f32; FRAME]| crate::haptics::speaker_frame(mono);
    let now = Instant::now();
    let mut mix = MIX.lock().unwrap_or_else(PoisonError::into_inner);
    mix.flush_if_old(now, &mut out);
    let mut copied = false;
    if let Some(slot) = slot
        && (1..=MOST_CHANNELS).contains(&channels)
    {
        // SAFETY: the caller's promise.
        let (left, right) = unsafe {
            let left = std::ptr::read_volatile(buffers);
            (left, if channels >= 2 { std::ptr::read_volatile(buffers.add(1)) } else { left })
        };
        if !left.is_null() && !right.is_null() {
            // SAFETY: as above.
            let (left, right) = unsafe { (std::slice::from_raw_parts(left, FRAME), std::slice::from_raw_parts(right, FRAME)) };
            mix.add(slot, left, right, now, &mut out);
            copied = true;
        }
    }
    PENDING.store(mix.seen != 0, Relaxed);
    drop(mix);
    let ready = READY.load(Relaxed).checked_sub(1).map(|at| now_ms().saturating_sub(at));
    if silences(ROUTE.load(Relaxed), copied, ready) {
        static SAID: Once = Once::new();
        SAID.call_once(|| tracing::info!("haptics: the call is heard on the pad alone, and silent on the PC (ds_audio_route = pad)"));
        for channel in 0..channels {
            // SAFETY: as above.
            unsafe {
                let buffer = std::ptr::read_volatile(buffers.add(channel));
                if !buffer.is_null() {
                    std::ptr::write_bytes(buffer, 0, FRAME);
                }
            }
        }
    }
}

/// The haptic sounds as speeds of the motors: each side's strength as a sine's peak. It rises at once and falls over a few reports; the left
/// actuator is the heavy motor, the right one the light.
#[derive(Debug, Default)]
pub(crate) struct Envelope {
    level: [f32; 2],
}

impl Envelope {
    const RELEASE: f32 = 0.7;
    const FLOOR: f32 = 0.02;
    const STEPS: f32 = 32.0;

    pub(crate) fn update(&mut self, block: &[[f32; 2]], gain: f32) -> (u16, u16) {
        for (side, level) in self.level.iter_mut().enumerate() {
            let sum: f32 = block.iter().map(|frame| frame[side] * frame[side]).sum();
            let peak = (sum / block.len().max(1) as f32).sqrt() * std::f32::consts::SQRT_2 * gain;
            let peak = if peak.is_finite() { peak.min(1.0) } else { 0.0 };
            let next = peak.max(*level * Self::RELEASE);
            *level = if next < Self::FLOOR { 0.0 } else { next };
        }
        let speed = |x: f32| ((x * Self::STEPS).round() / Self::STEPS * 65535.0) as u16;
        (speed(self.level[0]), speed(self.level[1]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_and_the_scanner_are_the_speakers_groups() {
        assert_eq!(slot(joaat("SpchDsp_0"), true), Some(0));
        assert_eq!(slot(joaat("spchdsp_15"), true), Some(15));
        assert_eq!((slot(joaat("ScannerFE"), true), slot(joaat("ScannerFE"), false)), (None, Some(17)));
        assert_eq!(slot(joaat("Speech"), false), None);
    }

    #[test]
    fn the_groups_of_a_frame_are_one_frame_of_the_speakers() {
        let mut got = Vec::new();
        let mut out = |mono: &[f32; FRAME]| got.push(mono[0]);
        let (mut mix, now) = (Mix::EMPTY, Instant::now());
        let (one, half, none) = ([1.0; FRAME], [0.5; FRAME], [0.0; FRAME]);
        mix.add(0, &one, &none, now, &mut out);
        mix.add(1, &half, &half, now, &mut out);
        mix.add(0, &one, &one, now, &mut out);
        mix.flush_if_old(now, &mut out);
        mix.flush_if_old(now + HOLD, &mut out);
        mix.flush_if_old(now + HOLD * 2, &mut out);
        assert_eq!(got, [1.0, 1.0]);
    }

    #[test]
    fn the_pc_is_silent_only_while_a_pad_takes_the_sound() {
        assert!(silences(1, true, Some(20)));
        assert!(!silences(1, true, Some(READY_MS + 1)));
        assert!(!silences(1, true, None));
        assert!(!silences(1, false, Some(0)));
        assert!(!silences(2, true, Some(0)));
    }

    #[test]
    fn a_groups_frame_is_copied_and_then_emptied_for_the_pad_alone() {
        if !crate::alone(concat!(module_path!(), "::a_groups_frame_is_copied_and_then_emptied_for_the_pad_alone"), &[]) {
            return;
        }
        let mut samples = [[0.5f32; FRAME]; 2];
        let buffers = samples.each_mut().map(|side| side.as_mut_ptr());
        let hash = joaat("SpchDsp_3");
        set_route(Route::Both);
        sounded();
        // SAFETY: two buffers of a frame each.
        unsafe { pass(hash, 2, buffers.as_ptr()) };
        assert_eq!(samples[1][200], 0.5);
        set_route(Route::Pad);
        // SAFETY: as above.
        unsafe { pass(joaat("Speech"), 2, buffers.as_ptr()) };
        assert_eq!(samples[1][200], 0.5);
        // SAFETY: as above.
        unsafe { pass(hash, 2, buffers.as_ptr()) };
        assert_eq!((samples[0][0], samples[1][200]), (0.0, 0.0));
        set_volume(0);
        assert!(!takes());
    }

    #[test]
    fn the_wireless_words_and_the_motors_speeds() {
        assert_eq!(wireless_in(None), Wireless::Fine);
        assert_eq!((wireless_in(Some("rumble")), wireless_in(Some("0")), wireless_in(Some("hd"))), (Wireless::Motors, Wireless::Off, Wireless::Fine));
        let mut envelope = Envelope::default();
        assert_eq!(envelope.update(&[[1.0, 0.0]; 8], 1.0), (65535, 0));
        let (falls, _) = envelope.update(&[[0.0; 2]; 8], 1.0);
        assert!(falls > 0 && falls < 65535);
        (0..20).for_each(|_| _ = envelope.update(&[[0.0; 2]; 8], 1.0));
        assert_eq!(envelope.update(&[[0.0; 2]; 8], 1.0), (0, 0));
    }
}
