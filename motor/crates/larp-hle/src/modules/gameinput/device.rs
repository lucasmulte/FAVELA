//! FAVELA: which device the player is using, for the button pictures that
//! follow it (`super::last_used`, `larp_game::prompts::hook`). The idea of
//! following the last device used, prompts on screen included, is
//! larpcity/larp 69cb4e3 (PR #3135, GPL-3.0-or-later); the checks here are
//! ours, for this tree's sources (XInput, SDL3 with the DualSense and the
//! DualShock 4 over USB and Bluetooth, native HID).
//!
//! A pad counts as used on a change of the player's hand, not on a level:
//! a button newly down, or a stick or trigger pushed out past a line from
//! inside a nearer one (hysteresis). A stick that drifts, or rests off its
//! centre when the pad connects, never counts; a stuck button counts once.
//! A key counts when it goes down. Mouse motion counts only as the player's
//! hand (`mnk::motion_is_the_players`), and not while a pad is being moved
//! ([`PAD_HOLDS_MOUSE_US`]): a desk shaken by the pad's rumble or the
//! player's arm is not the mouse in use.
//!
//! Pure but for the stamp of the pad's last movement ([`PAD_STIRRED`]).

use std::sync::atomic::{AtomicU64, Ordering};

use super::{PadState, Used};

/// A stick counts as moved out past this (of 1) from inside
/// [`STICK_REARM`]: drift of a worn stick stays inside it.
const STICK_FIRE: f32 = 0.5;
/// A stick may count again once back inside this.
const STICK_REARM: f32 = 0.25;
/// The same for a trigger (0 to 1).
const TRIGGER_FIRE: f32 = 0.3;
const TRIGGER_REARM: f32 = 0.1;
/// A change of an axis smaller than this is the pad's noise, not a hand.
const AXIS_NOISE: f32 = 0.08;

/// The axes of a pad: left x and y, right x and y, left and right trigger.
const AXES: usize = 6;

fn axes(pad: &PadState) -> [f32; AXES] {
    [pad.left_x, pad.left_y, pad.right_x, pad.right_y, pad.left_trigger, pad.right_trigger]
}

/// The out and back lines of axis `index` of [`axes`].
fn lines(index: usize) -> (f32, f32) {
    if index >= 4 { (TRIGGER_FIRE, TRIGGER_REARM) } else { (STICK_FIRE, STICK_REARM) }
}

/// What one read of a pad shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Read {
    /// The player used the pad: a button newly down, or an axis pushed out.
    pub(super) used: bool,
    /// The pad moved at all since the last read (a hand on it).
    pub(super) stirred: bool,
}

/// One pad's state at the last read, and which axes may count again.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PadWatch {
    seen: bool,
    buttons: u32,
    axes: [f32; AXES],
    armed: [bool; AXES],
}

impl PadWatch {
    /// Reads `pad`. The first read of a pad only learns how it rests: a
    /// button held or a stick off centre as it connects is not the player.
    pub(super) fn read(&mut self, pad: &PadState) -> Read {
        let now = axes(pad);
        if !self.seen {
            *self = Self {
                seen: true,
                buttons: pad.buttons,
                axes: now,
                armed: std::array::from_fn(|i| now[i].abs() < lines(i).1),
            };
            return Read::default();
        }
        let pressed = pad.buttons & !self.buttons != 0;
        let mut pushed = false;
        let mut stirred = pad.buttons != self.buttons;
        for (i, &value) in now.iter().enumerate() {
            let (fire, rearm) = lines(i);
            let far = value.abs();
            if self.armed[i] && far > fire {
                self.armed[i] = false;
                pushed = true;
            } else if far < rearm {
                self.armed[i] = true;
            }
            // Drift wanders inside the inner line: a hand takes it out.
            stirred |= far >= rearm && (value - self.axes[i]).abs() > AXIS_NOISE;
        }
        self.buttons = pad.buttons;
        self.axes = now;
        Read {
            used: pressed || pushed,
            stirred,
        }
    }

    /// The pad went: the next one in its place starts afresh.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Keys that are no player switching device: Windows, Print Screen, the
/// media and volume keys, Alt (held as the window comes back with
/// Alt+Tab), and mouse and keyboard's own keys: F6 lets the mouse go or
/// takes it (`mnk::VK_TOGGLE`), and the mouse's sensitivity keys
/// (B16: `mnk::is_sensitivity_key`, contract C11, which follows the
/// keyboard's layout; ABNT2's are not US's `[` and `]`).
fn players_key(virtual_key: u8) -> bool {
    !matches!(virtual_key, 0x5B | 0x5C | 0x2C | 0xA6..=0xB7 | 0x12 | 0xA4 | 0xA5 | 0x75) && !super::mnk::is_sensitivity_key(virtual_key)
}

/// Alt or Windows held: what goes down with them is a shortcut of the
/// system's (Alt+Tab, Alt+F4, Win+G), not the player's game.
pub(super) fn system_shortcut(down: impl IntoIterator<Item = u8>) -> bool {
    down.into_iter().any(|key| matches!(key, 0x12 | 0xA4 | 0xA5 | 0x5B | 0x5C))
}

/// The keys down at the last read.
#[derive(Debug, Default)]
pub(super) struct KeyWatch {
    down: Vec<u8>,
}

impl KeyWatch {
    /// Whether a player's key went down since the last read of `down` (the
    /// virtual keys held now). A key held on does not count again, nor one
    /// that goes down with Alt or Windows held ([`system_shortcut`]).
    pub(super) fn pressed(&mut self, down: impl IntoIterator<Item = u8>) -> bool {
        let now: Vec<u8> = down.into_iter().collect();
        let new = !system_shortcut(now.iter().copied()) && now.iter().any(|key| players_key(*key) && !self.down.contains(key));
        self.down = now;
        new
    }
}

/// How long after a pad last moved mouse motion is not the player's
/// (microseconds, `super::now`).
pub(super) const PAD_HOLDS_MOUSE_US: u64 = 300_000;

/// When a pad last moved (`super::now`, 0 never).
static PAD_STIRRED: AtomicU64 = AtomicU64::new(0);

/// A pad moved at `now`.
pub(super) fn pad_stirred(now: u64) {
    PAD_STIRRED.store(now.max(1), Ordering::Relaxed);
}

/// Whether mouse motion at `now` may count as the mouse in use: no pad
/// moved within [`PAD_HOLDS_MOUSE_US`] before it.
pub(super) fn mouse_motion_counts(now: u64) -> bool {
    motion_counts(PAD_STIRRED.load(Ordering::Relaxed), now)
}

fn motion_counts(stirred: u64, now: u64) -> bool {
    stirred == 0 || now.saturating_sub(stirred) >= PAD_HOLDS_MOUSE_US
}

/// FAVELA (12/12): whether something the mouse did picks the key caps.
/// Nothing does while the loading screen covers the game (the keys are not
/// read then either: `keys()`), and motion alone does not while a host pad
/// is connected: a mouse slid on the desk, or moved out of the way, is no
/// switch away from the pad. A click or the wheel still is, and any key.
/// (12/12, the user's run of 11/12: a stray mouse move under the loading
/// screen, 0.8 s after the DualSense was listed, picked the key caps just
/// before the HUD loaded its button pictures, and its hints kept them.)
pub(super) fn mouse_picks_keys(motion_only: bool, covering: bool, pad_connected: bool) -> bool {
    !covering && !(motion_only && pad_connected)
}

/// FAVELA (12/12): the device to show before anything is used, from what
/// is connected: a PlayStation pad's symbols, another pad's (Xbox)
/// pictures, the key caps with no pad at all. `None` until the host's pads
/// have been listed.
pub(super) fn at_start(playstation: bool, pad: bool, listed: bool) -> Option<Used> {
    if playstation {
        Some(Used::PlayStation)
    } else if !listed {
        None
    } else if pad {
        Some(Used::Pad)
    } else {
        Some(Used::Keys)
    }
}

/// SDL3's `SDL_GamepadType` values of the PlayStation pads (`SDL_gamepad.h`):
/// PS3, PS4, PS5.
const SDL_TYPE_PLAYSTATION: [i32; 3] = [4, 5, 6];
/// Sony's USB vendor id, which SDL gives over USB and Bluetooth alike.
const SONY: u16 = 0x054C;

/// Whether a pad SDL lists is a PlayStation pad (DualSense, DualSense Edge,
/// DualShock 4, DualShock 3): by its vendor, by the type SDL gives it, or,
/// should a Bluetooth driver hide both, by its name.
pub(super) fn sdl_playstation(vendor: u16, kind: i32, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    vendor == SONY
        || SDL_TYPE_PLAYSTATION.contains(&kind)
        || ["dualsense", "dualshock", "ps5 controller", "ps4 controller", "ps3 controller"]
            .iter()
            .any(|known| name.contains(known))
}

#[cfg(test)]
mod tests {
    use super::{KeyWatch, PadWatch, Read, at_start, motion_counts, mouse_picks_keys, sdl_playstation};
    use super::super::{PadState, Used, pad_in_use};

    #[test]
    fn a_mouse_moved_with_a_pad_connected_or_under_the_loading_screen_is_no_switch() {
        // motion_only, covering, pad_connected
        assert!(!mouse_picks_keys(true, false, true), "a stray move with the DualSense connected");
        assert!(mouse_picks_keys(true, false, false), "keyboard and mouse only: a move is the player");
        assert!(mouse_picks_keys(false, false, true), "a click or the wheel switches, pad or not");
        for (motion_only, pad) in [(true, true), (true, false), (false, true), (false, false)] {
            assert!(!mouse_picks_keys(motion_only, true, pad), "loading screen: {motion_only} {pad}");
        }
    }

    #[test]
    fn before_anything_is_used_the_prompts_show_what_is_connected() {
        // playstation, pad, listed
        assert_eq!(at_start(true, true, true), Some(Used::PlayStation), "the DualSense (and its XInput copy)");
        assert_eq!(at_start(true, false, false), Some(Used::PlayStation), "found over HID before the poll");
        assert_eq!(at_start(false, true, true), Some(Used::Pad), "an Xbox pad: its own pictures");
        assert_eq!(at_start(false, false, true), Some(Used::Keys), "no pad: the keyboard");
        assert_eq!(at_start(false, false, false), None, "pads not listed yet: the start style");
        assert_eq!(at_start(false, true, false), None);
    }

    const A: u32 = 0x4;
    const B: u32 = 0x8;

    fn stick(x: f32, y: f32) -> PadState {
        PadState {
            left_x: x,
            left_y: y,
            ..PadState::default()
        }
    }

    fn buttons(buttons: u32) -> PadState {
        PadState {
            buttons,
            ..PadState::default()
        }
    }

    /// A watch that has seen `rest` once.
    fn watching(rest: &PadState) -> PadWatch {
        let mut watch = PadWatch::default();
        assert_eq!(watch.read(rest), Read::default(), "the first read learns the rest");
        watch
    }

    #[test]
    fn a_button_counts_when_it_goes_down_not_while_held() {
        let mut watch = watching(&buttons(0));
        assert!(watch.read(&buttons(A)).used);
        assert!(!watch.read(&buttons(A)).used, "held");
        assert!(watch.read(&buttons(A | B)).used, "another one");
        assert!(!watch.read(&buttons(B)).used, "a release is no press");
        assert!(!watch.read(&buttons(0)).used);
        assert!(watch.read(&buttons(A)).used, "pressed again");
    }

    #[test]
    fn a_pad_that_connects_with_a_button_held_does_not_count_until_pressed_again() {
        let mut watch = watching(&buttons(A));
        assert!(!watch.read(&buttons(A)).used);
        assert!(!watch.read(&buttons(0)).used);
        assert!(watch.read(&buttons(A)).used);
    }

    #[test]
    fn stick_drift_never_counts() {
        // A worn stick wandering inside the outer line, crossing the inner
        // one back and forth: no count, however long.
        let mut watch = watching(&stick(0.0, 0.0));
        for step in 0..1000 {
            let wobble = 0.1 + 0.35 * ((step % 7) as f32 / 6.0);
            assert!(!watch.read(&stick(wobble, -wobble * 0.5)).used, "{wobble}");
        }
    }

    #[test]
    fn a_stick_resting_off_centre_at_connection_does_not_count() {
        // Drift past the outer line: it is how the pad rests.
        let mut watch = watching(&stick(0.6, 0.0));
        assert!(!watch.read(&stick(0.62, 0.0)).used);
        assert!(!watch.read(&stick(0.58, 0.0)).used);
        // Back to the centre, then pushed: the player.
        assert!(!watch.read(&stick(0.0, 0.0)).used);
        assert!(watch.read(&stick(0.9, 0.0)).used);
    }

    #[test]
    fn a_push_counts_once_until_the_stick_comes_back_inside_the_inner_line() {
        let mut watch = watching(&stick(0.0, 0.0));
        assert!(watch.read(&stick(0.0, 0.8)).used);
        assert!(!watch.read(&stick(0.0, 1.0)).used, "held out");
        // Back past the outer line but not the inner: still the same push.
        assert!(!watch.read(&stick(0.0, 0.4)).used);
        assert!(!watch.read(&stick(0.0, 0.9)).used);
        assert!(!watch.read(&stick(0.0, 0.1)).used);
        assert!(watch.read(&stick(0.0, -0.7)).used, "a new push");
    }

    #[test]
    fn triggers_count_past_their_own_line() {
        let mut watch = watching(&PadState::default());
        let trigger = |value: f32| PadState {
            right_trigger: value,
            ..PadState::default()
        };
        assert!(!watch.read(&trigger(0.2)).used);
        assert!(watch.read(&trigger(0.5)).used);
        assert!(!watch.read(&trigger(0.2)).used);
        assert!(!watch.read(&trigger(0.05)).used);
        assert!(watch.read(&trigger(0.35)).used);
    }

    #[test]
    fn a_forgotten_pad_starts_afresh() {
        let mut watch = watching(&buttons(0));
        watch.forget();
        assert_eq!(watch.read(&buttons(A)), Read::default(), "a new pad held A as it came");
    }

    #[test]
    fn a_pad_stirs_on_a_hand_and_not_on_noise_or_drift() {
        let mut watch = watching(&stick(0.0, 0.0));
        assert!(!watch.read(&stick(0.05, -0.05)).stirred, "noise");
        assert!(!watch.read(&stick(0.2, 0.0)).stirred, "drift inside the inner line");
        assert!(!watch.read(&stick(0.0, 0.1)).stirred, "drift inside the inner line");
        assert!(watch.read(&stick(0.4, 0.0)).stirred, "a hand, short of a push");
        assert!(!watch.read(&stick(0.42, 0.0)).stirred, "held there");
        assert!(watch.read(&buttons(B)).stirred);
    }

    #[test]
    fn mouse_motion_waits_for_the_pad_to_be_still() {
        assert!(motion_counts(0, 5), "no pad moved yet");
        assert!(!motion_counts(1_000_000, 1_000_000));
        assert!(!motion_counts(1_000_000, 1_299_999));
        assert!(motion_counts(1_000_000, 1_300_000));
    }

    #[test]
    fn a_key_counts_when_it_goes_down() {
        let mut keys = KeyWatch::default();
        assert!(keys.pressed([0x46])); // F
        assert!(!keys.pressed([0x46]), "held");
        assert!(keys.pressed([0x46, 0x57]), "W too");
        assert!(!keys.pressed([]));
        assert!(keys.pressed([0x46]));
    }

    #[test]
    fn alt_tab_windows_and_media_keys_are_no_switch() {
        let mut keys = KeyWatch::default();
        for key in [0x12, 0xA4, 0xA5, 0x5B, 0x2C, 0xAF] {
            assert!(!keys.pressed([key]), "{key:#x}");
            assert!(!keys.pressed([]));
        }
        // Shortcuts of the system: what goes down with Alt or Windows held.
        assert!(!keys.pressed([0xA4]), "Alt");
        assert!(!keys.pressed([0xA4, 0x09]), "Alt+Tab");
        assert!(!keys.pressed([0x12, 0x09]), "Alt+Tab (VK_MENU)");
        assert!(!keys.pressed([]));
        assert!(!keys.pressed([0x5B, 0x47]), "Win+G");
        assert!(!keys.pressed([0x47]), "G held on as Windows is let go");
        assert!(!keys.pressed([]));
        // Mouse and keyboard's own keys: F6, and the sensitivity's (B16:
        // whichever keys the layout makes them, C11).
        let sensitivity = (0..=255u8).filter(|&k| super::super::mnk::is_sensitivity_key(k));
        for key in std::iter::once(0x75).chain(sensitivity) {
            assert!(!keys.pressed([key]), "{key:#x}");
            assert!(!keys.pressed([]));
        }
        assert!(keys.pressed([0x09]), "Tab on its own is a key");
    }

    #[test]
    fn the_dualsense_and_the_dualshock_are_playstation_pads_over_usb_and_bluetooth() {
        // As SDL 3 lists them: Sony's vendor id over USB and Bluetooth.
        assert!(sdl_playstation(0x054C, 6, "DualSense Wireless Controller"));
        assert!(sdl_playstation(0x054C, 6, "PS5 Controller"));
        assert!(sdl_playstation(0x054C, 5, "PS4 Controller"));
        assert!(sdl_playstation(0x054C, 0, ""), "by the vendor alone");
        // A Bluetooth driver that hides the vendor: the type, or the name.
        assert!(sdl_playstation(0, 6, ""));
        assert!(sdl_playstation(0, 0, "DualSense Wireless Controller"));
        assert!(sdl_playstation(0, 0, "Sony DualShock 4"));
        // Xbox pads and others are not.
        assert!(!sdl_playstation(0x045E, 3, "Xbox Series X Controller"));
        assert!(!sdl_playstation(0x045E, 2, "Xbox 360 Controller"));
        assert!(!sdl_playstation(0x057E, 7, "Nintendo Switch Pro Controller"));
        assert!(!sdl_playstation(0, 1, "Wireless Controller"), "too generic a name");
    }

    #[test]
    fn a_remappers_xbox_copy_of_the_dualsense_does_not_switch_to_xbox() {
        let mut last = None;
        // The DualSense pressed, and a virtual Xbox copy of it a little later.
        assert_eq!(pad_in_use(true, true, 1000, &mut last), Some(Used::PlayStation));
        assert_eq!(pad_in_use(false, true, 1100, &mut last), None);
        // Long after, the Xbox pad on its own is another pad.
        assert_eq!(pad_in_use(false, true, 2000, &mut last), Some(Used::Pad));
    }
}
