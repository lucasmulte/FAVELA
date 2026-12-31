//! From FAVELA's own engine (`gameinput/mnk.rs`, GPL-3.0-or-later): what the player sets of keyboard and mouse beside `bindings.ini` (F10 >
//! Teclado e mouse): the mouse's speed while aiming, running by itself, how the slow walk's key works, a gentle steering, and no keyboard while a
//! pad is there. With nothing set all is as without this. And whether Steam Input stands between the pad and the game.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How much faster the mouse is while aiming, as `f32` bits (1.0).
static AIM: AtomicU32 = AtomicU32::new(0x3F80_0000);
static AIMING: AtomicBool = AtomicBool::new(false);
static AUTO_RUN: AtomicBool = AtomicBool::new(false);
static WALK_TOGGLES: AtomicBool = AtomicBool::new(false);
static STEER_RAMP: AtomicBool = AtomicBool::new(false);
static PAD_ALONE: AtomicBool = AtomicBool::new(false);

/// The mouse's speed while aiming, of its usual one (0.1 to 5).
pub fn set_aim_times(times: f32) {
    if times.is_finite() {
        AIM.store(times.clamp(0.1, 5.0).to_bits(), Relaxed);
    }
}

/// On foot the keys to walk run, and the key to run walks.
pub fn set_auto_run(on: bool) {
    AUTO_RUN.store(on, Relaxed);
}

/// A press of the slow walk's key (`Walk`) begins it and another ends it.
pub fn set_walk_toggles(on: bool) {
    WALK_TOGGLES.store(on, Relaxed);
}

/// Keys turn the wheel over a moment while driving.
pub fn set_steer_ramp(on: bool) {
    STEER_RAMP.store(on, Relaxed);
}

/// No keyboard and mouse for the game while a pad is connected.
pub fn set_pad_alone(on: bool) {
    PAD_ALONE.store(on, Relaxed);
}

pub(crate) fn note_aiming(on: bool) {
    AIMING.store(on, Relaxed);
}

/// What the mouse's speed is multiplied by now.
pub(crate) fn look_times() -> f32 {
    if AIMING.load(Relaxed) { f32::from_bits(AIM.load(Relaxed)) } else { 1.0 }
}

pub(crate) fn auto_run() -> bool {
    AUTO_RUN.load(Relaxed)
}

/// Whether the keyboard and the mouse are kept from the game. `pads`: whether one is connected, asked only where that counts.
pub(crate) fn pad_alone(pads: impl FnOnce() -> bool) -> bool {
    PAD_ALONE.load(Relaxed) && pads()
}

/// Whether the player walks slowly, on foot and once a frame. `held`: the key is down.
pub(crate) fn walks(held: bool) -> bool {
    static NOW: Mutex<Walk> = Mutex::new(Walk { on: false, was: false });
    NOW.lock().unwrap_or_else(PoisonError::into_inner).step(held, WALK_TOGGLES.load(Relaxed))
}

struct Walk {
    on: bool,
    was: bool,
}

impl Walk {
    fn step(&mut self, held: bool, toggles: bool) -> bool {
        if !toggles {
            *self = Walk { on: false, was: held };
            return held;
        }
        self.on ^= held && !self.was;
        self.was = held;
        self.on
    }
}

/// A whole turn of the wheel takes this long.
const STEER: Duration = Duration::from_millis(150);

/// The steering of a frame. `target`: what the keys say. Back to the middle at once.
pub(crate) fn steered(target: f32, now: Instant) -> f32 {
    static LAST: Mutex<(f32, Option<Instant>)> = Mutex::new((0.0, None));
    if !STEER_RAMP.load(Relaxed) {
        return target;
    }
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let since = last.1.map_or(Duration::ZERO, |at| now.duration_since(at).min(Duration::from_millis(100)));
    *last = (ramp(last.0, target, since), Some(now));
    last.0
}

fn ramp(now: f32, target: f32, since: Duration) -> f32 {
    if target == 0.0 {
        return 0.0;
    }
    let from = if now * target > 0.0 { now.abs() } else { 0.0 };
    (from + since.as_secs_f32() / STEER.as_secs_f32()).min(target.abs()).copysign(target)
}

/// Whether a device's name in Windows is the one of Steam Input's virtual pad.
fn is_steams(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    name.contains("VID_28DE") && name.contains("PID_11FF")
}

/// Whether Steam Input translates a pad now: its virtual one (28DE:11FF) is there. Looked at again after two seconds.
pub fn steam_input() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, is)) = *last
        && at.elapsed() < Duration::from_secs(2)
    {
        return is;
    }
    let is = device_names().iter().any(|name| is_steams(name));
    if last.is_none_or(|(_, was)| was != is) {
        tracing::info!(steam_input = is, "pads: whether Steam Input's virtual pad (28DE:11FF) is there");
    }
    *last = Some((Instant::now(), is));
    is
}

/// The names Windows has for the input devices.
fn device_names() -> Vec<String> {
    use windows_sys::Win32::UI::Input::{GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICENAME};
    let each = size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    // SAFETY: a question for the number alone.
    unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, each) };
    // SAFETY: plain data.
    let mut all: Vec<RAWINPUTDEVICELIST> = (0..count + 8).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut room = all.len() as u32;
    // SAFETY: `all` has room for as many as `room` says.
    let got = unsafe { GetRawInputDeviceList(all.as_mut_ptr(), &mut room, each) };
    if got == u32::MAX {
        return Vec::new();
    }
    let name = |device: &RAWINPUTDEVICELIST| {
        let mut text = [0u16; 512];
        let mut room = text.len() as u32;
        // SAFETY: a buffer of `room` letters.
        let got = unsafe { GetRawInputDeviceInfoW(device.hDevice, RIDI_DEVICENAME, text.as_mut_ptr().cast(), &mut room) };
        let got = usize::try_from(got as i32).ok()?.min(text.len());
        Some(String::from_utf16_lossy(&text[..got]))
    };
    all.iter().take(got as usize).filter_map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_of_the_walks_key_begins_it_and_another_ends_it() {
        let mut walk = Walk { on: false, was: false };
        let of = |walk: &mut Walk, toggles| [true, true, false, true, false].map(|held| walk.step(held, toggles));
        assert_eq!(of(&mut walk, false), [true, true, false, true, false]);
        assert_eq!(of(&mut walk, true), [true, true, true, false, false]);
    }

    #[test]
    fn the_wheel_turns_over_a_moment_and_is_back_at_once() {
        let step = Duration::from_millis(75);
        assert_eq!(ramp(0.0, 1.0, step), 0.5);
        assert_eq!(ramp(0.5, 1.0, step), 1.0);
        assert_eq!(ramp(1.0, -1.0, step), -0.5);
        assert_eq!(ramp(1.0, 0.0, Duration::ZERO), 0.0);
    }

    #[test]
    fn steams_pad_is_known_by_its_name() {
        assert!(is_steams(r"\\?\HID#VID_28DE&PID_11FF&IG_00#7&1&0&0000#{4d1e55b2}"));
        assert!(!is_steams(r"\\?\HID#VID_054C&PID_0CE6&MI_03#7&1"));
        assert!(!is_steams(r"\\?\HID#VID_28DE&PID_1205#7&1"));
        device_names();
    }

    #[test]
    fn the_mouse_is_slower_only_while_aiming() {
        if !crate::alone(concat!(module_path!(), "::the_mouse_is_slower_only_while_aiming"), &[]) {
            return;
        }
        set_aim_times(0.5);
        assert_eq!(look_times(), 1.0);
        note_aiming(true);
        assert_eq!(look_times(), 0.5);
        assert!(!pad_alone(|| panic!("asked only where it counts")));
    }
}
