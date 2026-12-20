//! Mouse and keyboard as one gamepad (`LARP_MNK=1`; off unless set).
//!
//! Ported from Darner (GPL-3.0, TrustNo1, git.gtahub.st/trustno1/Darner,
//! release v2026.12.04.01: `crates/darner-hle/src/modules/gameinput.rs` and
//! `mnk.rs`, `crates/darner-core/src/pad.rs`), so a player gets the same keys
//! and the same mouse as there:
//!
//! - the mouse turns the title's camera 1:1 (`crate::mousehook`): Windows raw
//!   input, no pointer speed or acceleration, `LARP_MOUSE_SENS` radians per
//!   count (default 0.0015) times the title's own zoom scale, `[` and `]` a
//!   step of 15% down and up while playing (logged, not saved),
//!   `LARP_MOUSE_INVERT_Y=1` turns up and down around;
//! - the mouse is captured (hidden, kept in the window) while the world is
//!   played, and let go on pause menus, the map, the F10 menu, the title's
//!   own menus, when the window loses focus, and with F6 (F6 again, or a
//!   click in the window, takes it back);
//! - the mouse buttons by seat: on foot, as a passenger and flying, left =
//!   RT (fire), right = LT (aim); driving, left = RB, right = LB; middle = R3
//!   everywhere;
//! - the keys: Darner's stand-in table (WASD move, I/J/K/L look, Z/X
//!   triggers while the mouse is not taken, Space, Shift and Ctrl, the
//!   letters by where they are on
//!   the keyboard) plus `bindings.ini` (`LARP_MNK_BINDINGS`, Darner's file
//!   format; unset: `bindings.ini` in the package's folder or `bin\`, else
//!   Darner's own default): a key the file binds drives
//!   only what the file says. `LARP_BINDINGS_ONLY=1`: the file's keys alone.
//!   In the driver's seat W and S are throttle and brake (RT, LT);
//! - the weapon wheel: while it is open the mouse pushes the right stick
//!   toward where it moves (`LARP_WHEEL_SENS`, default 0.008).
//!
//! FAVELA (09/12, the player's report "the click does nothing"):
//! - the mouse buttons are read as they are (`GetAsyncKeyState`) while the
//!   mouse is taken and the window is in front, as Darner does, not from the
//!   window's messages alone (a click another window of ours took never
//!   reached the pad); Mouse4/Mouse5, the wheel (one short press per notch:
//!   `WheelUp`/`WheelDown`) and Mouse3 are keys `bindings.ini` can bind;
//! - the default keys are those of the PC game the player knows, on this
//!   title's Default pad scheme (Space jumps, Shift runs, Ctrl crouches, B
//!   and Mouse3 hit, F/E enter, Q cover, Tab the weapon wheel, C looks back,
//!   T the phone, M/V the map, the wheel the weapon): the "GTA 5" preset of
//!   larpcity-larp's controls profiles (ab2b8f9, GPL-3.0, as ours);
//! - on foot and unarmed the left button also presses X, this title's punch
//!   (`LARP_LMB_MELEE=0`: not), the weapon read from the player's ped as
//!   larpcity-larp does (ab2b8f9);
//! - in the driver's seat Space is the handbrake (A, this title's Default
//!   scheme, as larpcity-larp and Darner have it), E the horn (L3) and Q the
//!   radio (D-pad left); neither fires (RB is the left button's drive-by);
//! - Windows' "switch primary and secondary buttons" is followed (the
//!   buttons are read as the mouse has them, then swapped as Windows does).
//!
//! Left out from Darner: the world map's mouse cursor and drag, mouse hover
//! and clicks in the title's menus, the vehicle camera auto-center bypass and
//! the F1 settings rows. The keyboard keeps pressing the pad when a host pad
//! is in use as well.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Instant;

use larp_core::pad::{PadControl, letter_in_layout};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};
use crate::mousehook::{self, VehicleSeat};

const DEFAULT_MOUSE_SENS: f32 = 0.0015;
const MIN_MOUSE_SENS: f32 = 0.00005;
const MAX_MOUSE_SENS: f32 = 0.05;
const DEFAULT_WHEEL_SENS: f32 = 0.008;
const WHEEL_DEADZONE: f32 = 0.28;
/// The key that lets the mouse go and takes it back (F7 to F10 are the layer's own).
pub(crate) const VK_TOGGLE: u32 = 0x75; // F6
pub(crate) const VK_SENS_DOWN: u32 = 0xDB; // [
pub(crate) const VK_SENS_UP: u32 = 0xDD; // ]

fn var_is(name: &str, value: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v == value)
}

fn var_f32(name: &str) -> Option<f32> {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
}

static ON: LazyLock<bool> = LazyLock::new(|| var_is("LARP_MNK", "1"));
static NATIVE_MOUSE_ON: LazyLock<bool> = LazyLock::new(|| *ON && !var_is("LARP_NATIVE_MOUSE", "0"));
static MOUSE_INVERT_Y: LazyLock<bool> = LazyLock::new(|| var_is("LARP_MOUSE_INVERT_Y", "1"));
static BINDINGS_ONLY: LazyLock<bool> = LazyLock::new(|| var_is("LARP_BINDINGS_ONLY", "1"));
static MOUSE_SENS_BITS: LazyLock<AtomicU32> = LazyLock::new(|| {
    let sens = var_f32("LARP_MOUSE_SENS")
        .unwrap_or(DEFAULT_MOUSE_SENS)
        .clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS);
    AtomicU32::new(sens.to_bits())
});
static WHEEL_SENS: LazyLock<f32> = LazyLock::new(|| {
    var_f32("LARP_WHEEL_SENS")
        .unwrap_or(DEFAULT_WHEEL_SENS)
        .clamp(0.0005, 0.1)
});

/// Mouse and keyboard is on (`LARP_MNK=1`).
pub fn enabled() -> bool {
    *ON
}

/// The mouse turns the camera (on with mouse and keyboard; `LARP_NATIVE_MOUSE=0` off).
pub fn native_mouse_enabled() -> bool {
    *NATIVE_MOUSE_ON
}

pub fn mouse_sensitivity() -> f32 {
    f32::from_bits(MOUSE_SENS_BITS.load(Ordering::Relaxed))
}

pub fn mouse_invert_y() -> bool {
    *MOUSE_INVERT_Y
}

/// Sensitivity times `factor` (`[`, `]`), within its bounds; logged.
pub fn adjust_mouse_sensitivity(factor: f32) -> f32 {
    let next = (mouse_sensitivity() * factor).clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS);
    MOUSE_SENS_BITS.store(next.to_bits(), Ordering::Relaxed);
    tracing::info!(
        sensitivity = format_args!("{next:.5}"),
        "mouse and keyboard: mouse sensitivity (LARP_MOUSE_SENS) now"
    );
    next
}

/// Contract C11 (F10 input plan, 16/12): `vk` is one of the mouse's
/// sensitivity keys (today `[` and `]` by their virtual key; P1 moves them
/// to the character, for ABNT2), no player switching device.
pub fn is_sensitivity_key(vk: u8) -> bool {
    matches!(u32::from(vk), VK_SENS_DOWN | VK_SENS_UP)
}

/// Contract C4 (M-K2): the pointer over our own menus (the F10 menu, the
/// small window while it takes the input).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    /// Where, as fractions of the window's client area (0 to 1).
    pub x: f32,
    pub y: f32,
    /// The left and the right button went down since the last call.
    pub left: bool,
    pub right: bool,
    /// The wheel's notches since the last call (up is positive).
    pub wheel: i32,
}

/// Contract C4: the pointer, while one of our menus wants it. None yet:
/// P1 fills it in from the window's messages.
pub fn overlay_pointer() -> Option<Pointer> {
    None
}

/// Contract C9 (F10 input plan, 16/12; M-K1): mouse and keyboard's options
/// set live by the F10 menu. Each is kept here, read by nothing yet: P1
/// moves the `LazyLock`s of the variables onto these.
pub mod live {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    /// 1.0 as bits: `f32::to_bits(1.0)`.
    const ONE: u32 = 0x3F80_0000;

    static SENSITIVITY: AtomicU32 = AtomicU32::new(ONE);
    static AIM_MULT: AtomicU32 = AtomicU32::new(ONE);
    static INVERT_Y: AtomicBool = AtomicBool::new(false);
    static INVERT_WHEEL: AtomicBool = AtomicBool::new(false);
    static LMB_MELEE: AtomicBool = AtomicBool::new(true);
    static IGNORE_WITH_PAD: AtomicBool = AtomicBool::new(false);
    static WALK_TOGGLE: AtomicBool = AtomicBool::new(false);
    static STEER_RAMP: AtomicBool = AtomicBool::new(false);

    /// The mouse's sensitivity as a multiplier (1.0 = 0.0015 rad a count).
    pub fn set_sensitivity(mult: f32) {
        SENSITIVITY.store(mult.to_bits(), Ordering::Relaxed);
    }

    /// The sensitivity's multiplier while aiming.
    pub fn set_aim_mult(mult: f32) {
        AIM_MULT.store(mult.to_bits(), Ordering::Relaxed);
    }

    pub fn set_invert_y(on: bool) {
        INVERT_Y.store(on, Ordering::Relaxed);
    }

    pub fn set_invert_wheel(on: bool) {
        INVERT_WHEEL.store(on, Ordering::Relaxed);
    }

    /// The left click hits on foot with no weapon out.
    pub fn set_lmb_melee(on: bool) {
        LMB_MELEE.store(on, Ordering::Relaxed);
    }

    /// Mouse and keyboard ignored while a pad is in use (but F6, F9, F10).
    pub fn set_ignore_with_pad(on: bool) {
        IGNORE_WITH_PAD.store(on, Ordering::Relaxed);
    }

    /// Walking slowly (left Alt) toggles instead of being held.
    pub fn set_walk_toggle(on: bool) {
        WALK_TOGGLE.store(on, Ordering::Relaxed);
    }

    /// A and D steer through a short ramp while driving.
    pub fn set_steer_ramp(on: bool) {
        STEER_RAMP.store(on, Ordering::Relaxed);
    }

    /// The variable `name` is set (not empty): the option it sets is locked
    /// to it, and the menu says so.
    pub fn env_locked(name: &str) -> bool {
        std::env::var_os(name).is_some_and(|v| !v.is_empty())
    }
}
pub use live::env_locked;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

// ---------------------------------------------------------------------------
// Keys: Darner's stand-in table and `bindings.ini`.
// ---------------------------------------------------------------------------

const VK_ESCAPE: u8 = 0x1B;
const VK_TAB: u8 = 0x09;
const VK_RETURN: u8 = 0x0D;
const VK_BACK: u8 = 0x08;
const VK_UP: u8 = 0x26;
const VK_DOWN: u8 = 0x28;
const VK_LEFT: u8 = 0x25;
const VK_RIGHT: u8 = 0x27;

/// The stand-in pad's keys (Darner's table): key, button. The letters are
/// read by where they are on the keyboard ([`pad_key`]).
/// FAVELA: without Darner's X, Y, E, H and R (and Z/C as the triggers),
/// which pressed what the PC keys do not (C fired, R crouched).
const FALLBACK_BUTTONS: [(u8, u32); 15] = [
    (VK_ESCAPE, MENU),
    (VK_TAB, VIEW),
    (VK_RETURN, A),
    (VK_BACK, B),
    (VK_UP, UP),
    (VK_DOWN, DOWN),
    (VK_LEFT, LEFT),
    (VK_RIGHT, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'F', LEFT_STICK),
    (0x20, A),           // Space
    (0xA0, LEFT_STICK),  // LShift
    (0xA1, LEFT_STICK),  // RShift
    (0xA2, RIGHT_STICK), // LCtrl
    (0xA3, RIGHT_STICK), // RCtrl
];
const KEY_MOVE_UP: u8 = b'W';
const KEY_MOVE_DOWN: u8 = b'S';
const KEY_MOVE_LEFT: u8 = b'A';
const KEY_MOVE_RIGHT: u8 = b'D';
const KEY_LOOK_UP: u8 = b'I';
const KEY_LOOK_DOWN: u8 = b'K';
const KEY_LOOK_LEFT: u8 = b'J';
const KEY_LOOK_RIGHT: u8 = b'L';

/// Where the table's letters are (scan code, set 1) and the letter a US
/// layout prints there: the same keys under the fingers on every layout.
const LETTER_POSITIONS: [(u32, u8); 23] = [
    (0x10, b'Q'),
    (0x11, b'W'),
    (0x12, b'E'),
    (0x13, b'R'),
    (0x14, b'T'),
    (0x15, b'Y'),
    (0x19, b'P'),
    (0x22, b'G'),
    (0x2F, b'V'),
    (0x30, b'B'),
    (0x32, b'M'),
    (0x17, b'I'),
    (0x1E, b'A'),
    (0x1F, b'S'),
    (0x20, b'D'),
    (0x21, b'F'),
    (0x23, b'H'),
    (0x24, b'J'),
    (0x25, b'K'),
    (0x26, b'L'),
    (0x2C, b'Z'),
    (0x2D, b'X'),
    (0x2E, b'C'),
];

/// Which of the table's keys `key` is: a letter by its place, other keys by
/// their virtual key; 0 for a letter in none of the table's places.
fn pad_key(key: &KeyState) -> u8 {
    match LETTER_POSITIONS
        .iter()
        .find(|(scan, _)| *scan == key.scan_code)
    {
        Some(&(_, letter)) => letter,
        None if key.virtual_key.is_ascii_uppercase() => 0,
        None => key.virtual_key,
    }
}

/// Whether a held key is the one a binding names: the same key, or the left
/// or right one of a binding to plain Shift, Ctrl or Alt.
fn same_key(bound: u8, held: u8) -> bool {
    bound == held
        || matches!(
            (bound, held),
            (0x10, 0xA0 | 0xA1) | (0x11, 0xA2 | 0xA3) | (0x12, 0xA4 | 0xA5)
        )
}

const BUTTON_NAMES: &[(&str, u32)] = &[
    ("A", A),
    ("B", B),
    ("X", X),
    ("Y", Y),
    ("LB", LEFT_SHOULDER),
    ("RB", RIGHT_SHOULDER),
    ("LS", LEFT_STICK),
    ("RS", RIGHT_STICK),
    ("Menu", MENU),
    ("View", VIEW),
    ("DpadUp", UP),
    ("DpadDown", DOWN),
    ("DpadLeft", LEFT),
    ("DpadRight", RIGHT),
];
/// The triggers, the left stick's four ways, the right stick's.
const AXES: [&str; 10] = [
    "LT",
    "RT",
    "MoveLeft",
    "MoveRight",
    "MoveDown",
    "MoveUp",
    "LookLeft",
    "LookRight",
    "LookDown",
    "LookUp",
];

/// The keys for when `LARP_MNK_BINDINGS` names no file: the PC game's, on this
/// title's Default pad scheme (A jumps, L3 runs, B crouches, X hits, Y enters,
/// RB covers, LB the weapon wheel, R3 looks back, L3+R3 focus, D-pad up the
/// phone). larpcity-larp's "GTA 5" preset (ab2b8f9, GPL-3.0), with Enter and
/// Backspace kept for the menus and the wheel on the D-pad's sides.
const DEFAULT_BINDINGS: &str = "\
Sensitivity = 0.135
MoveUp = W
MoveDown = S
MoveLeft = A
MoveRight = D
RT = Mouse1
LT = Mouse2
A = Space, Enter
B = Ctrl, Backspace
X = B, Mouse3
Y = F, E
LB = Tab
RB = Q
LS = Shift, CapsLock
RS = C, CapsLock
Menu = Esc, P
View = V, M
DpadUp = Up, T
DpadDown = Down
DpadLeft = Left, WheelUp
DpadRight = Right, WheelDown
";

struct Bindings {
    buttons: Vec<(u8, u32)>,
    axes: [Vec<u8>; 10],
}

fn key(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_uppercase();
    if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(name.as_bytes()[0]);
    }
    if let Some(hex) = name.strip_prefix("0X") {
        return u8::from_str_radix(hex, 16)
            .ok()
            .filter(|v| *v > 0 && *v < 255);
    }
    Some(match name.as_str() {
        // The mouse buttons and the wheel's notches, as the keys
        // `mouse_keys` gives (the left and right buttons are also the seat's
        // triggers, see `mouse_pad`).
        "MOUSE1" => 1,
        "MOUSE2" => 2,
        "MOUSE3" => 4,
        "MOUSE4" => 5,
        "MOUSE5" => 6,
        "WHEELUP" => WHEEL_UP,
        "WHEELDOWN" => WHEEL_DOWN,
        "CAPSLOCK" => 0x14,
        "BACKSPACE" => 8,
        "TAB" => 9,
        "ENTER" => 13,
        "SHIFT" => 16,
        "CTRL" => 17,
        "ALT" => 18,
        "ESC" => 27,
        "SPACE" => 32,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        _ => return None,
    })
}

fn parse(file: &str) -> Result<Bindings, String> {
    let mut b = Bindings {
        buttons: Vec::new(),
        axes: Default::default(),
    };
    for (i, line) in file.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let err = || format!("line {}: {}", i + 1, line);
        let (out, input) = line.split_once('=').ok_or_else(err)?;
        let out = out.trim();
        // The old stick mode's setting; the native mouse has its own.
        if out.eq_ignore_ascii_case("Sensitivity") {
            continue;
        }
        let keys = input
            .split(',')
            .map(|k| key(k).ok_or_else(err))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some((_, bit)) = BUTTON_NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(out))
        {
            b.buttons.extend(keys.into_iter().map(|k| (k, *bit)));
        } else {
            let index = AXES
                .iter()
                .position(|s| s.eq_ignore_ascii_case(out))
                .ok_or_else(err)?;
            b.axes[index].extend(keys);
        }
    }
    Ok(b)
}

static BINDINGS: LazyLock<Bindings> = LazyLock::new(|| {
    let (from, text) = match std::env::var_os("LARP_MNK_BINDINGS") {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => (path.to_string_lossy().into_owned(), text),
            Err(e) => {
                tracing::warn!(path = %path.to_string_lossy(), error = %e, "mouse and keyboard: bindings file not read, Darner's defaults used");
                ("the defaults".to_owned(), DEFAULT_BINDINGS.to_owned())
            }
        },
        // Unset: `bindings.ini` in the package's folder (beside `series-x.cmd`), then in
        // `bin\`, if there is one; else Darner's defaults.
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| {
                let bin = exe.parent()?.to_path_buf();
                let root = bin.parent().map(std::path::Path::to_path_buf);
                root.into_iter().chain(Some(bin)).map(|dir| dir.join("bindings.ini")).find(|f| f.is_file())
            })
            .and_then(|file| std::fs::read_to_string(&file).ok().map(|text| (file.display().to_string(), text)))
            .unwrap_or_else(|| ("the defaults".to_owned(), DEFAULT_BINDINGS.to_owned())),
    };
    match parse(&text) {
        Ok(b) => {
            tracing::info!(
                from,
                buttons = b.buttons.len(),
                bindings_only = *BINDINGS_ONLY,
                "mouse and keyboard: key bindings"
            );
            b
        }
        Err(e) => {
            tracing::warn!(
                from,
                error = e,
                "mouse and keyboard: a binding is wrong, Darner's defaults used"
            );
            parse(DEFAULT_BINDINGS).unwrap_or(Bindings {
                buttons: Vec::new(),
                axes: Default::default(),
            })
        }
    }
});

/// The keys bound to each gamepad control, first choice first, for the keyboard
/// prompts (`larp_game::prompts::use_bound_keys`); `None` while mouse and keyboard
/// is off. The right stick is the mouse, so a look way without a key has none.
/// Ported from Darner (`mnk::prompt_keys`).
pub fn prompt_keys() -> Option<Vec<(PadControl, Vec<u8>)>> {
    enabled().then(|| bound_controls(&BINDINGS))
}

/// [`prompt_keys`] for one set of bindings.
fn bound_controls(b: &Bindings) -> Vec<(PadControl, Vec<u8>)> {
    const BUTTON_CONTROLS: [(u32, PadControl); 14] = [
        (A, PadControl::A),
        (B, PadControl::B),
        (X, PadControl::X),
        (Y, PadControl::Y),
        (LEFT_SHOULDER, PadControl::LeftShoulder),
        (RIGHT_SHOULDER, PadControl::RightShoulder),
        (LEFT_STICK, PadControl::LeftStick),
        (RIGHT_STICK, PadControl::RightStick),
        (MENU, PadControl::Menu),
        (VIEW, PadControl::View),
        (UP, PadControl::Up),
        (DOWN, PadControl::Down),
        (LEFT, PadControl::Left),
        (RIGHT, PadControl::Right),
    ];
    // In `AXES`' order.
    const AXIS_CONTROLS: [PadControl; 10] = [
        PadControl::LeftTrigger,
        PadControl::RightTrigger,
        PadControl::LeftStickLeft,
        PadControl::LeftStickRight,
        PadControl::LeftStickDown,
        PadControl::LeftStickUp,
        PadControl::RightStickLeft,
        PadControl::RightStickRight,
        PadControl::RightStickDown,
        PadControl::RightStickUp,
    ];
    let buttons = BUTTON_CONTROLS.iter().map(|&(bit, control)| {
        let keys = b
            .buttons
            .iter()
            .filter(|&&(_, on)| on == bit)
            .map(|&(key, _)| key);
        (control, keys.collect())
    });
    let axes = AXIS_CONTROLS
        .iter()
        .zip(&b.axes)
        .enumerate()
        .filter(|(i, (_, keys))| *i < 6 || !keys.is_empty())
        .map(|(_, (&control, keys))| (control, keys.clone()));
    buttons.chain(axes).collect()
}

/// For the keyboard prompts: the letter the player's layout prints where the US
/// layout has each of A to Z (Z for W on AZERTY). From Darner.
pub fn printed_letters() -> [u8; 26] {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, MAPVK_VSC_TO_VK, MapVirtualKeyExW,
    };
    // SAFETY: plain queries of the calling thread's layout; no pointers.
    let layout = unsafe { GetKeyboardLayout(0) };
    std::array::from_fn(|i| {
        letter_in_layout(b'A' + i as u8, |scan| unsafe {
            MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK, layout)
        })
    })
}

/// The pad from `bindings.ini` alone (`LARP_BINDINGS_ONLY=1`). Driving, MoveUp
/// and MoveDown also press the right and left triggers.
fn bound_only_pad(keys: &[KeyState], b: &Bindings, driving: bool) -> PadState {
    let held = |vk: u8| {
        keys.iter()
            .any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key))
    };
    // Driving, the left and right buttons are the seat's RB and LB
    // (`mouse_pad`), not the throttle and brake a `RT = Mouse1` would make.
    let axis_skip = |i: usize, skip_mouse: bool| -> f32 {
        if b.axes[i].iter().any(|&vk| !(skip_mouse && matches!(vk, 1 | 2)) && held(vk)) {
            1.0
        } else {
            0.0
        }
    };
    let axis = |i: usize| axis_skip(i, false);
    let buttons = b
        .buttons
        .iter()
        .fold(0, |all, &(vk, bit)| if held(vk) { all | bit } else { all });
    let (lt, rt, left_x, up, down) = (axis_skip(0, driving), axis_skip(1, driving), axis(3) - axis(2), axis(5), axis(4));
    let (left_trigger, right_trigger, left_y) = if driving {
        (lt.max(down), rt.max(up), 0.0)
    } else {
        (lt, rt, up - down)
    };
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x: axis(7) - axis(6),
        right_y: axis(9) - axis(8),
    }
}

/// The keys' pad: the table, and the file's buttons, a key the file binds
/// driving only that. Driving: W and S are the triggers, Shift and Ctrl
/// pitch (the table's stick clicks on them are off).
fn stand_in_pad(keys: &[KeyState], seat: VehicleSeat) -> PadState {
    stand_in_pad_with(keys, seat, &BINDINGS, *BINDINGS_ONLY, mouse_captured())
}

/// The keys used for the triggers on foot while the mouse is not taken
/// (`LARP_NATIVE_MOUSE=0`, F6): Darner's Z, and X (C is the look back now).
const KEY_LT_LOOSE: u8 = b'Z';
const KEY_RT_LOOSE: u8 = b'X';

/// [`stand_in_pad`] with its bindings, `LARP_BINDINGS_ONLY` and whether the
/// mouse is taken given. Pure.
fn stand_in_pad_with(keys: &[KeyState], seat: VehicleSeat, b: &Bindings, bindings_only: bool, captured: bool) -> PadState {
    let driving = seat == VehicleSeat::Driver;
    if bindings_only {
        return bound_only_pad(keys, b, driving);
    }
    let on_key = |vk: u8| -> f32 {
        if keys.iter().any(|k| pad_key(k) == vk) {
            1.0
        } else {
            0.0
        }
    };
    let rebound = |vk: u8| b.buttons.iter().any(|&(key, _)| same_key(key, vk));
    let on = |vk: u8| if rebound(vk) { 0.0 } else { on_key(vk) };
    // Driving: Shift and Ctrl pitch, E is the horn and Q the radio (the PC
    // game's), whatever the file gives them on foot. Space stays the file's
    // A: this title's handbrake (RB is the drive-by's fire, the left button).
    let driving_own = |vk: u8| driving && (matches!(vk, 0x10 | 0x11 | 0xA0..=0xA3) || vk == b'Q' || vk == b'E');
    let buttons = FALLBACK_BUTTONS
        .iter()
        .filter(|&&(vk, _)| !driving_own(vk) && !rebound(vk) && on_key(vk) != 0.0)
        .fold(0, |all, (_, bit)| all | bit);
    let buttons = b.buttons.iter().fold(buttons, |all, &(vk, bit)| {
        if !driving_own(vk)
            && keys
                .iter()
                .any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key))
        {
            all | bit
        } else {
            all
        }
    });
    let buttons = if driving {
        let pressed = |letter: u8| keys.iter().any(|k| pad_key(k) == letter || k.virtual_key == letter);
        buttons | if pressed(b'E') { LEFT_STICK } else { 0 } | if pressed(b'Q') { LEFT } else { 0 }
    } else {
        buttons
    };
    // On foot the triggers are the mouse's, and the file's LT and RT keys;
    // with the mouse not taken (`LARP_NATIVE_MOUSE=0`, F6) Z and X too.
    // Driving, W and S.
    let (left_trigger, right_trigger, left_y) = if driving {
        (on(KEY_MOVE_DOWN), on(KEY_MOVE_UP), on_key(0xA0) - on_key(0xA2))
    } else {
        let bound = |vk: u8| keys.iter().any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key));
        let axis = |i: usize| -> f32 { if b.axes[i].iter().any(|&vk| bound(vk)) { 1.0 } else { 0.0 } };
        let loose = |vk: u8| if captured { 0.0 } else { on(vk) };
        (
            axis(0).max(loose(KEY_LT_LOOSE)),
            axis(1).max(loose(KEY_RT_LOOSE)),
            on(KEY_MOVE_UP) - on(KEY_MOVE_DOWN),
        )
    };
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x: on(KEY_MOVE_RIGHT) - on(KEY_MOVE_LEFT),
        left_y,
        right_x: on(KEY_LOOK_RIGHT) - on(KEY_LOOK_LEFT),
        right_y: on(KEY_LOOK_UP) - on(KEY_LOOK_DOWN),
    }
}

// ---------------------------------------------------------------------------
// The mouse.
// ---------------------------------------------------------------------------

static GAME_HWND: AtomicUsize = AtomicUsize::new(0);
static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
/// The player has not let the mouse go with F6.
static USER_WANTS: AtomicBool = AtomicBool::new(true);
/// The mouse buttons the window's messages have seen down (bit = virtual key 1, 2, 4).
static LATCHED: AtomicU32 = AtomicU32::new(0);
/// The wheel's motion not yet turned into notches (120 a notch; up positive).
static WHEEL_DELTA: AtomicI32 = AtomicI32::new(0);
/// The wheel's notches as short presses, [`wheel_step`].
static WHEEL_PRESS: Mutex<WheelPress> = Mutex::new(WheelPress { pending: 0, key: 0, until: 0, rest_until: 0 });
/// The first button that reached the pad was told of (the log says the
/// mouse's clicks reach the title).
static FIRST_CLICK: AtomicBool = AtomicBool::new(false);
/// `LARP_LMB_MELEE` (on unless "0"): unarmed on foot, the left button also hits.
static LMB_MELEE: LazyLock<bool> = LazyLock::new(|| !var_is("LARP_LMB_MELEE", "0"));
/// Buttons held when the mouse was taken: not given to the title until let go.
static SWALLOWED: AtomicU32 = AtomicU32::new(0);
/// The block and time of the last delta handed out, and the delta: both of
/// the title's look cameras may ask within one frame.
static BLEND_LATCH: Mutex<(usize, u64, i32, i32)> = Mutex::new((0, 0, 0, 0));
/// The weapon wheel's stick, from the mouse, and whether the wheel was open.
static WHEEL: Mutex<(f32, f32, bool)> = Mutex::new((0.0, 0.0, false));

pub fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

/// The mouse's motion since the last call, for the look hook; repeated for
/// the second camera that asks within 1.5 ms.
pub fn take_mouse_delta_for_block(block: usize) -> (i32, i32) {
    if !mouse_captured() {
        RAW_DX.store(0, Ordering::Relaxed);
        RAW_DY.store(0, Ordering::Relaxed);
        return (0, 0);
    }
    let now = now_us();
    let mut latch = lock(&BLEND_LATCH);
    let (last_block, last_us, last_dx, last_dy) = *latch;
    if block != 0 && last_block != 0 && block != last_block && now.saturating_sub(last_us) < 1_500 {
        return (last_dx, last_dy);
    }
    let dx = RAW_DX.swap(0, Ordering::AcqRel);
    let dy = RAW_DY.swap(0, Ordering::AcqRel);
    *latch = (block, now, dx, dy);
    // FAVELA: the motion this tick takes, for Frame Warp (once: not the
    // second camera's repeat above); one relaxed load while it is off.
    larp_gpu::framewarp::mouse_taken(dx, dy);
    (dx, dy)
}

/// FAVELA: the mouse's motion no look pull has taken yet, for Frame Warp
/// (`larp_gpu::framewarp`); none while the mouse is not captured.
pub fn pending_mouse_delta() -> (i32, i32) {
    if !mouse_captured() {
        return (0, 0);
    }
    (RAW_DX.load(Ordering::Relaxed), RAW_DY.load(Ordering::Relaxed))
}

/// The title's window gets raw mouse input ([`register_raw_mouse`]).
static RAW_MOUSE: AtomicBool = AtomicBool::new(false);

/// Asks for raw mouse input on the title's window (its own thread).
pub(crate) fn register_raw_mouse(hwnd: HWND) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    if !native_mouse_enabled() || hwnd.is_null() {
        return;
    }
    // SAFETY: a plain query.
    if !unsafe { wm::GetParent(hwnd) }.is_null() {
        return;
    }
    GAME_HWND.store(hwnd as usize, Ordering::Relaxed);
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: 0,
        hwndTarget: hwnd,
    };
    // SAFETY: one valid entry for `hwnd`.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "mouse and keyboard: RegisterRawInputDevices failed");
    } else {
        RAW_MOUSE.store(true, Ordering::Relaxed);
        tracing::info!("mouse and keyboard: raw mouse input on the title's window");
    }
}

/// What one `WM_INPUT` of the mouse holds.
struct RawMouse {
    /// FAVELA: input with no device is injected (SendInput: a remapper's or
    /// Steam Input's mouse from a pad's touchpad, our own hooks'); it moves
    /// the camera but does not pick the key caps.
    from_a_mouse: bool,
    /// The wheel's turn, if it turned.
    wheel: Option<i16>,
    /// Relative motion, if any. Absolute pointers (tablets, remote desktop)
    /// give positions, not motion: left out.
    motion: Option<(i32, i32)>,
}

/// Reads the mouse's `WM_INPUT` at `lparam`; `None` for another device's,
/// or one that cannot be read. Reading leaves the input to the window's
/// other readers.
fn read_raw_mouse(lparam: isize) -> Option<RawMouse> {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTHEADER, RID_INPUT,
        RIM_TYPEMOUSE,
    };
    let mut buf = [0u64; 8];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: a buffer large enough for a mouse's `RAWINPUT` (48 bytes).
    let read = unsafe {
        GetRawInputData(
            lparam as HRAWINPUT,
            RID_INPUT,
            buf.as_mut_ptr().cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
        return None;
    }
    // SAFETY: 8-byte aligned, holds at least the header.
    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return None;
    }
    // SAFETY: a mouse's data.
    let mouse = unsafe { &raw.data.mouse };
    // SAFETY: the button fields of the same data (a union of two views of one u32).
    let (flags, data) = unsafe { (mouse.Anonymous.Anonymous.usButtonFlags, mouse.Anonymous.Anonymous.usButtonData) };
    let relative = (mouse.usFlags & MOUSE_MOVE_ABSOLUTE) == 0 && (mouse.lLastX != 0 || mouse.lLastY != 0);
    Some(RawMouse {
        from_a_mouse: !raw.header.hDevice.is_null(),
        wheel: (flags & RI_MOUSE_WHEEL != 0).then_some(data as i16),
        motion: relative.then_some((mouse.lLastX, mouse.lLastY)),
    })
}

/// Whether `raw` is the player's hand on a mouse: a wheel turned, or a
/// deliberate move ([`motion_is_the_players`]) with no pad in hand; both
/// from a mouse, not injected. Injected motion never reaches the count.
fn raw_mouse_is_the_players(raw: &RawMouse) -> bool {
    if !raw.from_a_mouse {
        return false;
    }
    let moved = raw.motion.is_some_and(|(dx, dy)| {
        motion_is_the_players(&mut lock(&RAW_MOTION), dx, dy, now_us())
            && super::device::mouse_motion_counts(super::now())
    });
    raw.wheel.is_some() || moved
}

/// `WM_INPUT`: the mouse's motion, while captured.
pub(crate) fn on_raw_input(lparam: isize) {
    let Some(raw) = read_raw_mouse(lparam) else {
        return;
    };
    if let Some(turn) = raw.wheel {
        WHEEL_DELTA.fetch_add(i32::from(turn), Ordering::Relaxed);
    }
    if let Some((dx, dy)) = raw.motion {
        RAW_DX.fetch_add(dx, Ordering::Relaxed);
        RAW_DY.fetch_add(dy, Ordering::Relaxed);
    }
    // Native camera motion bypasses the emulated pad, but must still
    // select keyboard and mouse prompts: a real move, not a desk that
    // shakes under a pad's rumble, nor one while a pad is in hand.
    // FAVELA (12/12): motion alone not while a host pad is connected,
    // nothing under the loading screen (`super::note_mouse_used`).
    if raw_mouse_is_the_players(&raw) {
        super::note_mouse_used(raw.wheel.is_none());
    }
}

/// FAVELA: `WM_INPUT` with the mouse let go (menus, the map, the phone):
/// only whether the player took the mouse, by the same rules as while
/// captured. The title sees the message as before.
pub(crate) fn on_raw_input_released(lparam: isize) {
    if let Some(raw) = read_raw_mouse(lparam).filter(raw_mouse_is_the_players) {
        super::note_mouse_used(raw.wheel.is_none());
    }
}

/// The raw motion counted toward [`motion_is_the_players`]: since when, how much.
static RAW_MOTION: Mutex<(u64, i32)> = Mutex::new((0, 0));
/// This many counts (|dx| + |dy|) within [`MOTION_WINDOW_US`] are the
/// player's hand; fewer are noise (the order of [`POINTER_MOVE`]'s pixels).
const MOTION_COUNTS: i32 = 16;
const MOTION_WINDOW_US: u64 = 150_000;

/// Adds a raw move to `acc` (window start, counts); whether the window now
/// holds enough motion to be the player's. Pure.
fn motion_is_the_players(acc: &mut (u64, i32), dx: i32, dy: i32, now: u64) -> bool {
    if acc.1 == 0 || now.saturating_sub(acc.0) > MOTION_WINDOW_US {
        *acc = (now, 0);
    }
    acc.1 = acc.1.saturating_add(dx.saturating_abs().saturating_add(dy.saturating_abs()));
    acc.1 >= MOTION_COUNTS
}

// M-K5: check on the existing input poll, never spin or add a timer thread.
static NEXT_CLIP_CHECK: AtomicU64 = AtomicU64::new(0);
static CLIP_WRITE: Mutex<()> = Mutex::new(());

fn claim_clip_check(next: &AtomicU64, now: u64) -> bool {
    let due = next.load(Ordering::Relaxed);
    now >= due && next.compare_exchange(due, now.saturating_add(50_000), Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

fn client_clip(left: i32, top: i32, right: i32, bottom: i32) -> Option<RECT> {
    let w = right.checked_sub(left)?;
    let h = bottom.checked_sub(top)?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let inset = i32::from(w > 4 && h > 4);
    Some(RECT { left: left + inset, top: top + inset, right: right - inset, bottom: bottom - inset })
}

fn same_clip(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Restore only a lost or displaced clip, including on monitors left of the primary.
pub(crate) fn refresh_cursor_clip(hwnd: HWND) {
    if !mouse_captured() || hwnd.is_null() || !focused() {
        return;
    }
    let mut rect = RECT::default();
    let mut origin = POINT { x: 0, y: 0 };
    // SAFETY: output pointers are local. Never hold the write lock across window geometry queries.
    unsafe {
        if wm::IsIconic(hwnd) != 0 || wm::GetClientRect(hwnd, &mut rect) == 0
            || ClientToScreen(hwnd, &mut origin) == 0 {
            return;
        }
        let Some(target) = client_clip(origin.x, origin.y,
            origin.x.saturating_add(rect.right), origin.y.saturating_add(rect.bottom)) else { return };
        let _guard = lock(&CLIP_WRITE);
        if !mouse_captured() || GAME_HWND.load(Ordering::Relaxed) != hwnd as usize || !focused() {
            return;
        }
        if wm::GetClipCursor(&mut rect) == 0 || !same_clip(&rect, &target) {
            wm::ClipCursor(&target);
        }
    }
}

#[cfg(test)]
mod k5_tests {
    use super::*;
    #[test]
    fn checks_once_per_interval() {
        let next = AtomicU64::new(0);
        assert!(claim_clip_check(&next, 0));
        assert!(!claim_clip_check(&next, 49_999));
        assert!(claim_clip_check(&next, 50_000));
        assert!(!claim_clip_check(&next, 50_000));
    }
    #[test]
    fn negative_origin_and_drift() {
        let a = client_clip(-1920, -100, 0, 980).unwrap();
        assert_eq!((a.left,a.top,a.right,a.bottom),(-1919,-99,-1,979));
        assert!(same_clip(&a,&a));
        assert!(!same_clip(&a,&client_clip(-1920,-100,1,980).unwrap()));
    }
    #[test]
    fn no_empty_clip() {
        assert!(client_clip(0,0,0,20).is_none());
        assert!(client_clip(0,0,20,-1).is_none());
        assert_eq!(client_clip(0,0,2,2).unwrap().right,2);
    }
}

/// Asks the window's thread to set its cursor again (hidden while captured).
fn notify_window_cursor(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: a posted message to a window of ours.
    unsafe {
        wm::PostMessageW(
            hwnd,
            wm::WM_SETCURSOR,
            hwnd as usize,
            (wm::HTCLIENT as isize) | ((wm::WM_MOUSEMOVE as isize) << 16),
        );
    }
}

/// FAVELA: when the mouse was last moved by hand and the pad last used
/// ([`now_us`]; 0 never), where the pointer was then, and whether it is shown.
static POINTER_MOVED: AtomicU64 = AtomicU64::new(0);
static PAD_USED: AtomicU64 = AtomicU64::new(0);
static POINTER_AT: Mutex<Option<(i32, i32)>> = Mutex::new(None);
static POINTER_SHOWN: AtomicBool = AtomicBool::new(false);

/// How long the pointer stays once the mouse is still.
const POINTER_STAYS_US: u64 = 3_000_000;
/// A move of fewer pixels is not the player's: a desk that shakes, and the
/// move the system tells of when a window comes under a still pointer.
const POINTER_MOVE: i32 = 4;

/// The pointer is shown while the mouse is in use and the pad was not used since.
fn pointer_wanted(moved: u64, pad: u64, now: u64) -> bool {
    moved != 0 && moved > pad && now.saturating_sub(moved) < POINTER_STAYS_US
}

/// Whether the pointer is seen over the game where the mouse is not taken.
pub(crate) fn pointer_shown() -> bool {
    POINTER_SHOWN.load(Ordering::Relaxed)
}

fn refresh_pointer() {
    let wanted = !mouse_captured()
        && focused()
        && pointer_wanted(POINTER_MOVED.load(Ordering::Relaxed), PAD_USED.load(Ordering::Relaxed), now_us());
    if POINTER_SHOWN.swap(wanted, Ordering::Relaxed) != wanted {
        notify_window_cursor(GAME_HWND.load(Ordering::Relaxed) as HWND);
    }
}

/// The player pressed something of a pad.
pub(super) fn pad_used() {
    PAD_USED.store(now_us(), Ordering::Relaxed);
    refresh_pointer();
}

/// The pointer moved over the game's window, or the system says so.
pub(crate) fn on_pointer_moved() {
    if mouse_captured() || !focused() {
        return;
    }
    let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    // SAFETY: a plain query into our structure.
    if unsafe { wm::GetCursorPos(&mut at) } == 0 {
        return;
    }
    let mut last = lock(&POINTER_AT);
    let (x, y) = *last.get_or_insert((at.x, at.y));
    if (at.x - x).abs() < POINTER_MOVE && (at.y - y).abs() < POINTER_MOVE {
        return;
    }
    *last = Some((at.x, at.y));
    drop(last);
    POINTER_MOVED.store(now_us().max(1), Ordering::Relaxed);
    // FAVELA: the key caps go by the raw mouse (`on_raw_input_released`),
    // which tells a mouse from injected motion; the cursor only where there
    // is no raw mouse (`LARP_NATIVE_MOUSE=0`, or it was refused).
    if !RAW_MOUSE.load(Ordering::Relaxed) && super::device::mouse_motion_counts(super::now()) {
        super::note_mouse_used(true);
    }
    refresh_pointer();
}

/// Takes the mouse or lets it go.
fn apply_capture(capture: bool) {
    let capture = capture && native_mouse_enabled();
    if CAPTURED.swap(capture, Ordering::SeqCst) == capture {
        return;
    }
    RAW_DX.store(0, Ordering::Relaxed);
    RAW_DY.store(0, Ordering::Relaxed);
    // The wheel turned in a menu or the map is not a weapon change after it,
    // nor a press left over a D-pad press in the menu.
    forget_wheel();
    *lock(&RAW_MOTION) = (0, 0);
    let hwnd = GAME_HWND.load(Ordering::Relaxed) as HWND;
    if capture {
        POINTER_MOVED.store(0, Ordering::Relaxed);
        *lock(&POINTER_AT) = None;
        refresh_pointer();
        // Buttons already down (the click that took it) stay the player's own,
        // also one whose message the window has still to see: the click that
        // brings the window to the front does so before its message.
        SWALLOWED.store(LATCHED.load(Ordering::Relaxed) | buttons_down(), Ordering::Relaxed);
        NEXT_CLIP_CHECK.store(now_us().saturating_add(50_000), Ordering::Relaxed);
        refresh_cursor_clip(hwnd);
        tracing::info!("mouse and keyboard: mouse captured");
    } else {
        SWALLOWED.store(0, Ordering::Relaxed);
        let _guard = lock(&CLIP_WRITE);
        if mouse_captured() {
            return;
        }
        // SAFETY: lets the cursor go.
        unsafe { wm::ClipCursor(std::ptr::null()) };
        tracing::info!(
            cause = mousehook::menu_or_paused_cause(),
            "mouse and keyboard: mouse let go"
        );
    }
    notify_window_cursor(hwnd);
}

/// The mouse buttons that are down now, as in [`LATCHED`].
fn buttons_down() -> u32 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
    let buttons = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON];
    // SAFETY: plain queries.
    let down = buttons.into_iter().filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0);
    logical(down.fold(0, |bits, vk| bits | 1 << vk), buttons_swapped())
}

/// Windows' "switch primary and secondary buttons" is on.
fn buttons_swapped() -> bool {
    // SAFETY: a plain query.
    unsafe { wm::GetSystemMetrics(wm::SM_SWAPBUTTON) != 0 }
}

/// The buttons as the window's messages have them from those the mouse
/// itself has (`GetAsyncKeyState` reads the physical ones): with `swapped`
/// the left and right exchanged, the middle and side buttons as they are. Pure.
fn logical(physical: u32, swapped: bool) -> u32 {
    if !swapped {
        return physical;
    }
    let (left, right) = (physical & 1 << 1, physical & 1 << 2);
    (physical & !(1 << 1 | 1 << 2)) | left << 1 | right >> 1
}

fn focused() -> bool {
    let hwnd = GAME_HWND.load(Ordering::Relaxed);
    // SAFETY: a plain query.
    hwnd != 0 && unsafe { wm::GetForegroundWindow() } as usize == hwnd
}

/// The window's mouse button messages (the title's thread). Returns true
/// for a click the title is not to see: the one that takes the mouse back.
pub(crate) fn on_button(message: u32) -> bool {
    let (bit, down) = match message {
        wm::WM_LBUTTONDOWN => (1 << 1, true),
        wm::WM_LBUTTONUP => (1 << 1, false),
        wm::WM_RBUTTONDOWN => (1 << 2, true),
        wm::WM_RBUTTONUP => (1 << 2, false),
        wm::WM_MBUTTONDOWN => (1 << 4, true),
        wm::WM_MBUTTONUP => (1 << 4, false),
        _ => return false,
    };
    if down {
        LATCHED.fetch_or(bit, Ordering::Relaxed);
        // FAVELA: a click picks the key caps, the mouse taken or not (not
        // under the loading screen: `super::note_mouse_used`).
        super::note_mouse_used(false);
    } else {
        LATCHED.fetch_and(!bit, Ordering::Relaxed);
        SWALLOWED.fetch_and(!bit, Ordering::Relaxed);
    }
    // A left click in the window while the player let the mouse go takes it back.
    if message == wm::WM_LBUTTONDOWN && !mouse_captured() && !USER_WANTS.load(Ordering::Relaxed) {
        USER_WANTS.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

/// The window lost the focus: no button-up messages are coming.
pub(crate) fn on_focus_lost() {
    LATCHED.store(0, Ordering::Relaxed);
    forget_wheel();
    POINTER_MOVED.store(0, Ordering::Relaxed);
    *lock(&POINTER_AT) = None;
    apply_capture(false);
    refresh_pointer();
}

/// F6: let the mouse go, or take it back.
pub(crate) fn toggle_capture() {
    let wants = !USER_WANTS.load(Ordering::Relaxed);
    USER_WANTS.store(wants, Ordering::Relaxed);
    tracing::info!(wants, "mouse and keyboard: F6");
}

/// `RI_MOUSE_WHEEL`: the raw data's wheel flag.
const RI_MOUSE_WHEEL: u16 = 0x0400;
/// The keys the wheel's notches are (`WheelUp`, `WheelDown` in `bindings.ini`).
const WHEEL_UP: u8 = 0x0E;
const WHEEL_DOWN: u8 = 0x0F;
/// A notch's press, and the rest after it: the title reads its pads every
/// frame, so a press it is sure to see and a release it is sure to see.
const WHEEL_PRESS_US: u64 = 70_000;
const WHEEL_REST_US: u64 = 50_000;
/// At most this many notches wait (a fast spin is not a minute of presses).
const WHEEL_MOST: i32 = 3;

/// The wheel's notches being pressed: those to come (+ up, - down), the key
/// held and until when, the rest after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct WheelPress {
    pending: i32,
    key: u8,
    until: u64,
    rest_until: u64,
}

/// The wheel's key this poll from the motion in `delta` (whole notches
/// only; what is left of a partial one stays for the next). With the mouse
/// not taken the wheel is the menu's: its motion and the presses still to
/// come are dropped.
fn wheel_poll(w: &mut WheelPress, delta: &AtomicI32, captured: bool, now: u64) -> u8 {
    if !captured {
        delta.store(0, Ordering::Relaxed);
        *w = WheelPress::default();
        return 0;
    }
    let notches = delta.load(Ordering::Relaxed) / 120;
    if notches != 0 {
        delta.fetch_sub(notches * 120, Ordering::Relaxed);
    }
    wheel_step(w, notches, now)
}

/// Drops the wheel's motion and the presses still to come.
fn forget_wheel() {
    WHEEL_DELTA.store(0, Ordering::Relaxed);
    *lock(&WHEEL_PRESS) = WheelPress::default();
}

/// Adds `notches` and gives the wheel's key held at `now` (0: none). Pure.
fn wheel_step(w: &mut WheelPress, notches: i32, now: u64) -> u8 {
    w.pending = (w.pending + notches).clamp(-WHEEL_MOST, WHEEL_MOST);
    if w.key != 0 && now < w.until {
        return w.key;
    }
    if w.key != 0 {
        w.key = 0;
        w.rest_until = now + WHEEL_REST_US;
    }
    if w.pending == 0 || now < w.rest_until {
        return 0;
    }
    let up = w.pending > 0;
    w.pending -= if up { 1 } else { -1 };
    w.key = if up { WHEEL_UP } else { WHEEL_DOWN };
    w.until = now + WHEEL_PRESS_US;
    w.key
}

/// The mouse buttons down now (bits as in [`LATCHED`], plus 1 << 5 and 1 << 6
/// for the side buttons), as the mouse itself has them, swapped as Windows does.
fn buttons_held() -> u32 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
    };
    let buttons = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];
    // SAFETY: plain queries.
    let down = buttons.into_iter().filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0);
    logical(down.fold(0, |bits, vk| bits | 1 << vk), buttons_swapped())
}

/// The buttons the title gets from `physical` (down now) and `latched` (the
/// window's messages): the mouse's own while the window is in front, not
/// those `swallowed` (down when the mouse was taken, until let go). Pure.
fn buttons_for_title(physical: u32, latched: u32, swallowed: u32, front: bool) -> u32 {
    (if front { physical } else { latched }) & !swallowed
}

/// What the left button presses on foot: RT, and X too unarmed with the
/// weapon wheel shut (this title hits with X). Pure.
fn left_button_on_foot(lmb: bool, unarmed: Option<bool>, wheel: bool, melee: bool) -> (f32, u32) {
    let hit = lmb && melee && !wheel && unarmed == Some(true);
    (if lmb { 1.0 } else { 0.0 }, if hit { X } else { 0 })
}

/// The mouse's buttons and wheel as keys (virtual keys 1, 2, 4, 5, 6 and
/// [`WHEEL_UP`]/[`WHEEL_DOWN`]) for the bindings.
fn mouse_keys(held: u32, wheel_key: u8) -> impl Iterator<Item = KeyState> {
    [1u8, 2, 4, 5, 6]
        .into_iter()
        .filter(move |vk| held & 1 << vk != 0)
        .chain((wheel_key != 0).then_some(wheel_key))
        .map(|virtual_key| KeyState { virtual_key, ..Default::default() })
}

/// The mouse buttons as the pad, by seat, and the weapon wheel's stick; also
/// the buttons held (for the bindings).
fn mouse_pad(seat: VehicleSeat) -> (PadState, u32) {
    let mut pad = PadState::default();
    let wheel = mouse_captured() && mousehook::is_radial_wheel_active();
    {
        let mut w = lock(&WHEEL);
        if wheel {
            let (dx, dy) = (
                RAW_DX.swap(0, Ordering::AcqRel),
                RAW_DY.swap(0, Ordering::AcqRel),
            );
            let (mut x, mut y) = (w.0 + dx as f32 * *WHEEL_SENS, w.1 - dy as f32 * *WHEEL_SENS);
            let len = (x * x + y * y).sqrt();
            if len > 1.0 {
                (x, y) = (x / len, y / len);
            }
            *w = (x, y, true);
            if len >= WHEEL_DEADZONE {
                // Pushed all the way toward the sector.
                (pad.right_x, pad.right_y) = (x / len, y / len);
            }
        } else if w.2 {
            // The wheel closed: what the mouse did on it does not turn the camera.
            *w = (0.0, 0.0, false);
            RAW_DX.store(0, Ordering::Relaxed);
            RAW_DY.store(0, Ordering::Relaxed);
        }
    }
    if !mouse_captured() {
        return (pad, 0);
    }
    let physical = buttons_held();
    // A button taken with the mouse is the player's again once let go.
    SWALLOWED.fetch_and(physical | LATCHED.load(Ordering::Relaxed), Ordering::Relaxed);
    let held = buttons_for_title(physical, LATCHED.load(Ordering::Relaxed), SWALLOWED.load(Ordering::Relaxed), focused());
    if held != 0 && !FIRST_CLICK.swap(true, Ordering::Relaxed) {
        tracing::info!(buttons = held, ?seat, "mouse and keyboard: a mouse button reaches the pad");
    }
    let (lmb, rmb) = (held & 1 << 1 != 0, held & 1 << 2 != 0);
    if seat == VehicleSeat::Driver {
        if !wheel {
            if rmb {
                pad.buttons |= LEFT_SHOULDER;
            }
            if lmb {
                pad.buttons |= RIGHT_SHOULDER;
            }
        }
    } else {
        let unarmed = if lmb && seat == VehicleSeat::None && *LMB_MELEE { mousehook::is_unarmed() } else { None };
        let (rt, hit) = left_button_on_foot(lmb, unarmed, wheel, *LMB_MELEE && seat == VehicleSeat::None);
        pad.left_trigger = if rmb { 1.0 } else { 0.0 };
        pad.right_trigger = rt;
        pad.buttons |= hit;
    }
    (pad, held)
}

/// One poll's stand-in pad from the keys and the mouse; also takes the mouse
/// or lets it go for what is on the screen.
pub(super) fn pad(keys: &[KeyState]) -> PadState {
    let blocked = if !USER_WANTS.load(Ordering::Relaxed) {
        Some("released by player")
    } else if !focused() {
        Some("game window out of focus")
    } else if crate::settings::is_open() {
        Some("settings")
    } else if larp_gpu::splash::holds_input() {
        Some("loading screen")
    } else {
        mousehook::menu_or_paused_cause()
    };
    #[cfg(feature = "diagnostics")]
    {
        // Record why capture never starts as well as why it was released.
        static LAST_BLOCK: Mutex<Option<&str>> = Mutex::new(None);
        let mut last = lock(&LAST_BLOCK);
        if *last != blocked {
            *last = blocked;
            tracing::info!(reason = blocked.unwrap_or("none"), "mouse and keyboard: capture blocker changed");
        }
    }
    apply_capture(blocked.is_none());
    if mouse_captured() && claim_clip_check(&NEXT_CLIP_CHECK, now_us()) {
        refresh_cursor_clip(GAME_HWND.load(Ordering::Relaxed) as HWND);
    }
    refresh_pointer();
    let seat = mousehook::vehicle_seat();
    let (m, held) = mouse_pad(seat);
    let wheel_key = wheel_poll(&mut lock(&WHEEL_PRESS), &WHEEL_DELTA, mouse_captured(), now_us());
    let k = if held != 0 || wheel_key != 0 {
        let all: Vec<KeyState> = keys.iter().copied().chain(mouse_keys(held, wheel_key)).collect();
        stand_in_pad(&all, seat)
    } else {
        stand_in_pad(keys, seat)
    };
    let further = |a: f32, b: f32| if b.abs() > a.abs() { b } else { a };
    PadState {
        buttons: k.buttons | m.buttons,
        left_trigger: further(k.left_trigger, m.left_trigger),
        right_trigger: further(k.right_trigger, m.right_trigger),
        left_x: k.left_x,
        left_y: k.left_y,
        right_x: further(k.right_x, m.right_x),
        right_y: further(k.right_y, m.right_y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(vks: &[u8]) -> Vec<KeyState> {
        vks.iter()
            .map(|&vk| KeyState {
                virtual_key: vk,
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn the_pointer_is_shown_for_the_mouse_and_hidden_for_the_pad() {
        const S: u64 = 1_000_000;
        assert!(!pointer_wanted(0, 0, 5 * S));
        assert!(pointer_wanted(5 * S, 0, 6 * S));
        assert!(!pointer_wanted(5 * S, 0, 8 * S));
        assert!(!pointer_wanted(5 * S, 5 * S + 1, 6 * S));
        assert!(pointer_wanted(7 * S, 6 * S, 8 * S));
    }

    #[test]
    fn the_default_file_parses() {
        let b = parse(DEFAULT_BINDINGS).unwrap();
        assert!(b.buttons.contains(&(0x20, A)));
        assert!(b.buttons.contains(&(4, X)));
        assert!(b.buttons.contains(&(WHEEL_UP, LEFT)));
        assert_eq!(b.axes[5], vec![b'W']);
    }

    #[test]
    fn the_pc_keys_press_this_titles_default_pad() {
        let pressed = |vk: u8| stand_in_pad(&held(&[vk]), VehicleSeat::None).buttons;
        assert_eq!(pressed(0x20), A, "Space jumps");
        assert_eq!(pressed(0xA0), LEFT_STICK, "Shift runs");
        assert_eq!(pressed(0xA2), B, "Ctrl crouches");
        assert_eq!(pressed(b'B'), X, "B hits");
        assert_eq!(pressed(b'F'), Y, "F enters");
        assert_eq!(pressed(b'E'), Y, "E interacts");
        assert_eq!(pressed(b'Q'), RIGHT_SHOULDER, "Q covers");
        assert_eq!(pressed(VK_TAB), LEFT_SHOULDER, "Tab: the weapon wheel");
        assert_eq!(pressed(b'C'), RIGHT_STICK, "C looks back");
        assert_eq!(pressed(b'T'), UP, "T: the phone");
        assert_eq!(pressed(b'M'), VIEW, "M: the map");
        assert_eq!(pressed(0x14), LEFT_STICK | RIGHT_STICK, "CapsLock: focus");
        assert_eq!(pressed(b'R'), 0, "R: nothing (it crouched)");
        let c = stand_in_pad(&held(&[b'C']), VehicleSeat::None);
        assert_eq!(c.right_trigger, 0.0, "C no longer fires");
    }

    #[test]
    fn the_mouse_and_its_wheel_are_keys_too() {
        let keys: Vec<KeyState> = mouse_keys(1 << 4 | 1 << 5, WHEEL_DOWN).collect();
        let pad = stand_in_pad(&keys, VehicleSeat::None);
        // Mouse3 hits; Mouse4 is bound to nothing; a notch down is the D-pad's right.
        assert_eq!(pad.buttons, X | RIGHT);
    }

    fn defaults() -> Bindings {
        parse(DEFAULT_BINDINGS).unwrap()
    }

    #[test]
    fn driving_space_is_the_handbrake_a_and_e_the_horn() {
        let pad = stand_in_pad(&held(&[0x20, b'E']), VehicleSeat::Driver);
        assert_eq!(pad.buttons, A | LEFT_STICK, "Space: A, this title's handbrake; E: the horn");
        assert_eq!(pad.buttons & RIGHT_SHOULDER, 0, "Space does not fire the drive-by");
        let q = stand_in_pad(&held(&[b'Q']), VehicleSeat::Driver);
        assert_eq!(q.buttons, LEFT, "Q: the radio, not RB's fire");
        let shift = stand_in_pad(&held(&[0xA0]), VehicleSeat::Driver);
        assert_eq!((shift.buttons, shift.left_y), (0, 1.0), "Shift pitches, presses nothing");
        // Not driving, Q is still cover.
        assert_eq!(stand_in_pad(&held(&[b'Q']), VehicleSeat::Passenger).buttons, RIGHT_SHOULDER);
    }

    #[test]
    fn with_the_mouse_loose_z_and_x_are_the_triggers_on_foot() {
        let b = defaults();
        let key = |scan_code: u32, virtual_key: u8| [KeyState { scan_code, virtual_key, ..Default::default() }];
        let (z, x) = (key(0x2C, b'Z'), key(0x2D, b'X'));
        let loose = |keys: &[KeyState], seat| stand_in_pad_with(keys, seat, &b, false, false);
        assert_eq!(loose(&z, VehicleSeat::None).left_trigger, 1.0, "Z aims");
        assert_eq!(loose(&x, VehicleSeat::None).right_trigger, 1.0, "X fires");
        assert_eq!(loose(&x, VehicleSeat::Passenger).right_trigger, 1.0);
        // With the mouse taken the buttons are the triggers: Z and X press nothing.
        let taken = stand_in_pad_with(&z, VehicleSeat::None, &b, false, true);
        assert_eq!((taken.left_trigger, taken.right_trigger), (0.0, 0.0));
        // C stays the look back.
        let c = loose(&key(0x2E, b'C'), VehicleSeat::None);
        assert_eq!((c.right_trigger, c.buttons), (0.0, RIGHT_STICK));
        // A file's own LT and RT keys work, taken or not.
        let mine = parse("LT = Z\nRT = 0x45\n").unwrap();
        let taken = stand_in_pad_with(&z, VehicleSeat::None, &mine, false, true);
        assert_eq!(taken.left_trigger, 1.0);
        let e = stand_in_pad_with(&held(&[0x45]), VehicleSeat::None, &mine, false, true);
        assert_eq!(e.right_trigger, 1.0);
        // The mouse's buttons as keys (taken): the same trigger `mouse_pad` gives.
        let lmb: Vec<KeyState> = mouse_keys(1 << 1, 0).collect();
        assert_eq!(stand_in_pad_with(&lmb, VehicleSeat::None, &b, false, true).right_trigger, 1.0);
        // Driving: W and S, never the mouse.
        assert_eq!(stand_in_pad_with(&lmb, VehicleSeat::Driver, &b, false, true).right_trigger, 0.0);
    }

    #[test]
    fn bindings_only_driving_the_buttons_are_not_throttle_and_brake() {
        let b = defaults();
        let lmb: Vec<KeyState> = mouse_keys(1 << 1, 0).collect();
        let rmb: Vec<KeyState> = mouse_keys(1 << 2, 0).collect();
        assert_eq!(bound_only_pad(&lmb, &b, true).right_trigger, 0.0, "left click: RB (mouse_pad), no throttle");
        assert_eq!(bound_only_pad(&rmb, &b, true).left_trigger, 0.0, "right click: LB, no brake");
        assert_eq!(bound_only_pad(&lmb, &b, false).right_trigger, 1.0, "on foot: fires");
        assert_eq!(bound_only_pad(&rmb, &b, false).left_trigger, 1.0, "on foot: aims");
        let w = [KeyState { scan_code: 0x11, virtual_key: b'W', ..Default::default() }];
        assert_eq!(bound_only_pad(&w, &b, true).right_trigger, 1.0, "W still the throttle");
        // A mouse button bound to a button still presses it.
        let mine = parse("A = Mouse1\n").unwrap();
        assert_eq!(bound_only_pad(&lmb, &mine, true).buttons, A);
    }

    #[test]
    fn swapped_buttons_are_read_as_windows_gives_them() {
        assert_eq!(logical(0b0010, false), 0b0010);
        assert_eq!(logical(0b0010, true), 0b0100, "the physical left is the secondary");
        assert_eq!(logical(0b0100, true), 0b0010);
        assert_eq!(logical(0b0110, true), 0b0110);
        let others = 1 << 4 | 1 << 5 | 1 << 6;
        assert_eq!(logical(others | 0b0010, true), others | 0b0100, "middle and side buttons kept");
    }

    #[test]
    fn the_wheel_turned_with_the_mouse_loose_is_dropped() {
        let delta = AtomicI32::new(5 * 120);
        let mut w = WheelPress { pending: 2, ..Default::default() };
        // In the map: nothing pressed, and nothing left for later.
        assert_eq!(wheel_poll(&mut w, &delta, false, 0), 0);
        assert_eq!((delta.load(Ordering::Relaxed), w), (0, WheelPress::default()));
        // Back in the world: no weapon change from it.
        assert_eq!(wheel_poll(&mut w, &delta, true, 1_000_000), 0);
        // Taken: a notch is a press, a partial one waits.
        delta.store(120 + 60, Ordering::Relaxed);
        assert_eq!(wheel_poll(&mut w, &delta, true, 2_000_000), WHEEL_UP);
        assert_eq!(delta.load(Ordering::Relaxed), 60);
        // A press under way when the mouse is let go does not reach the menu.
        assert_eq!(wheel_poll(&mut w, &delta, false, 2_010_000), 0);
        assert_eq!(w, WheelPress::default());
    }

    #[test]
    fn a_shaking_desk_is_not_the_player_moving_the_mouse() {
        let mut acc = (0, 0);
        // One or a few counts now and then: noise.
        assert!(!motion_is_the_players(&mut acc, 1, 0, 1_000_000));
        assert!(!motion_is_the_players(&mut acc, 0, -2, 1_050_000));
        assert!(!motion_is_the_players(&mut acc, 3, 0, 1_500_000), "a new window");
        assert!(!motion_is_the_players(&mut acc, 1, 1, 3_000_000));
        // A real move: many counts within the window.
        let mut acc = (0, 0);
        assert!(!motion_is_the_players(&mut acc, 6, 2, 5_000_000));
        assert!(motion_is_the_players(&mut acc, -7, 3, 5_020_000));
        assert!(motion_is_the_players(&mut acc, 1, 0, 5_030_000), "still moving");
    }

    #[test]
    fn injected_mouse_input_never_counts_nor_adds_to_the_players_motion() {
        // A remapper's or Steam Input's mouse (no device): however large,
        // it never picks the key caps, and leaves the count of a real
        // mouse's motion as it was.
        let before = *lock(&RAW_MOTION);
        let injected = RawMouse {
            from_a_mouse: false,
            wheel: Some(120),
            motion: Some((500, -500)),
        };
        assert!(!raw_mouse_is_the_players(&injected));
        assert_eq!(*lock(&RAW_MOTION), before);
        // A real mouse's wheel turned is the player's hand.
        let wheel = RawMouse {
            from_a_mouse: true,
            wheel: Some(-120),
            motion: None,
        };
        assert!(raw_mouse_is_the_players(&wheel));
    }

    #[test]
    fn the_buttons_are_the_mouses_own_while_in_front() {
        // In front: the mouse's state, whatever the messages saw.
        assert_eq!(buttons_for_title(0b10, 0, 0, true), 0b10);
        // Not in front: the messages.
        assert_eq!(buttons_for_title(0b10, 0, 0, false), 0);
        assert_eq!(buttons_for_title(0, 0b100, 0, false), 0b100);
        // The click that took the mouse is not the title's.
        assert_eq!(buttons_for_title(0b10, 0b10, 0b10, true), 0);
    }

    #[test]
    fn the_left_button_hits_unarmed_on_foot() {
        assert_eq!(left_button_on_foot(true, Some(true), false, true), (1.0, X));
        assert_eq!(left_button_on_foot(true, Some(false), false, true), (1.0, 0), "armed: fires");
        assert_eq!(left_button_on_foot(true, None, false, true), (1.0, 0), "not known: fires only");
        assert_eq!(left_button_on_foot(true, Some(true), true, true), (1.0, 0), "the wheel open");
        assert_eq!(left_button_on_foot(true, Some(true), false, false), (1.0, 0), "LARP_LMB_MELEE=0");
        assert_eq!(left_button_on_foot(false, Some(true), false, true), (0.0, 0));
    }

    #[test]
    fn each_wheel_notch_is_one_short_press() {
        let mut w = WheelPress::default();
        assert_eq!(wheel_step(&mut w, 2, 0), WHEEL_UP);
        assert_eq!(wheel_step(&mut w, 0, 60_000), WHEEL_UP, "held for its length");
        assert_eq!(wheel_step(&mut w, 0, 70_000), 0, "then let go");
        assert_eq!(wheel_step(&mut w, 0, 100_000), 0, "a rest the title sees");
        assert_eq!(wheel_step(&mut w, 0, 120_000), WHEEL_UP, "the second notch");
        assert_eq!(wheel_step(&mut w, 0, 190_000), 0);
        assert_eq!(wheel_step(&mut w, 0, 400_000), 0, "nothing left");
        assert_eq!(wheel_step(&mut w, -9, 500_000), WHEEL_DOWN, "down, and a fast spin is capped");
        assert_eq!(w.pending, -(WHEEL_MOST - 1));
    }

    #[test]
    fn driving_w_is_the_throttle() {
        let w = [KeyState {
            scan_code: 0x11,
            virtual_key: b'W',
            ..Default::default()
        }];
        let on_foot = stand_in_pad(&w, VehicleSeat::None);
        assert_eq!((on_foot.left_y, on_foot.right_trigger), (1.0, 0.0));
        let driving = stand_in_pad(&w, VehicleSeat::Driver);
        assert_eq!((driving.left_y, driving.right_trigger), (0.0, 1.0));
    }
}
