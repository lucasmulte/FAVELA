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
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADDLE_L1, PADDLE_L2,
    PADDLE_R1, PADDLE_R2, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW, X, Y,
};
use crate::mousehook::{self, VehicleSeat};

const DEFAULT_MOUSE_SENS: f32 = 0.0015;
const MIN_MOUSE_SENS: f32 = 0.00005;
const MAX_MOUSE_SENS: f32 = 0.05;
const DEFAULT_WHEEL_SENS: f32 = 0.008;
const WHEEL_DEADZONE: f32 = 0.28;
/// The key that lets the mouse go and takes it back (F7 to F10 are the layer's own).
pub(crate) const VK_TOGGLE: u32 = 0x75; // F6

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
static MOUSE_SENS_BITS: LazyLock<AtomicU32> = LazyLock::new(|| AtomicU32::new(sens_at_first().to_bits()));

/// The sensitivity while the player chose none: `LARP_MOUSE_SENS`, else the default.
fn sens_at_first() -> f32 {
    var_f32("LARP_MOUSE_SENS").map(sens_from_env).unwrap_or(DEFAULT_MOUSE_SENS).clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS)
}

/// B15 (F10 input plan, 16/12): `LARP_MOUSE_SENS` in either of its two
/// meanings, as radians a count: from 0.05 up a multiplier of the default
/// (the docs' 1.0 = 0.0015 rad), below it radians a count (Darner's own,
/// which the launcher's old files wrote). Pure.
pub(crate) fn sens_from_env(value: f32) -> f32 {
    if value >= 0.05 { value * DEFAULT_MOUSE_SENS } else { value }
}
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

/// Up and down turned around: the player's choice (M-K1), else `LARP_MOUSE_INVERT_Y`.
pub fn mouse_invert_y() -> bool {
    live::invert_y().unwrap_or_else(|| *MOUSE_INVERT_Y)
}

/// The sensitivity's factor now: the F10 menu's multiplier while aiming on
/// foot (M-K1), else 1.
pub fn aim_factor() -> f32 {
    if AIMING.load(Ordering::Relaxed) { live::aim_mult() } else { 1.0 }
}

/// The right button aims on foot now (set by the poll, read by the look hook).
static AIMING: AtomicBool = AtomicBool::new(false);

/// Sensitivity times `factor` (`[`, `]`), within its bounds; logged, and
/// shown over the game a moment (B16). The F10 menu keeps what the keys
/// made ([`live::sensitivity`], [`live::key_changes`]).
pub fn adjust_mouse_sensitivity(factor: f32) -> f32 {
    let next = (mouse_sensitivity() * factor).clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS);
    MOUSE_SENS_BITS.store(next.to_bits(), Ordering::Relaxed);
    live::note_key_change();
    tracing::info!(
        sensitivity = format_args!("{next:.5}"),
        multiplier = format_args!("{:.2}", next / DEFAULT_MOUSE_SENS),
        "mouse and keyboard: mouse sensitivity (LARP_MOUSE_SENS) now"
    );
    let value = format!("{:.2}x", next / DEFAULT_MOUSE_SENS);
    larp_gpu::overlay::notice_at_top(&[larp_core::i18n::text("mnk.sens.notice"), &value], 1_500);
    next
}

/// B16: what a key that prints `printed` does to the sensitivity, by the
/// character the player's layout gives it (`MapVirtualKeyW`'s
/// `MAPVK_VK_TO_CHAR`, its top bit a dead key): `[` down (`Some(false)`),
/// `]` up; a dead key (ABNT2's acute, on the US `[`) nothing. Pure.
pub(crate) fn sensitivity_step_of(printed: u32) -> Option<bool> {
    if printed & 0x8000_0000 != 0 {
        return None;
    }
    match char::from_u32(printed & 0xFFFF) {
        Some('[') => Some(false),
        Some(']') => Some(true),
        _ => None,
    }
}

/// B16: what key `vk` does to the sensitivity on the player's layout (on
/// ABNT2 `[` is 0xDD and `]` 0xDC; the acute, 0xDB, nothing).
pub(crate) fn sensitivity_step(vk: u32) -> Option<bool> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    // SAFETY: a plain query of the calling thread's layout.
    sensitivity_step_of(unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) })
}

/// Contract C11 (F10 input plan, 16/12): `vk` is one of the mouse's
/// sensitivity keys, by the character it prints (B16), no player switching
/// device.
pub fn is_sensitivity_key(vk: u8) -> bool {
    sensitivity_step(u32::from(vk)).is_some()
}

/// B16: the sensitivity keys and F6 are not the player's while the F10
/// menu is open or the small window takes the input (a letter with an
/// accent typed in its search is no step). Pure.
pub(crate) fn own_keys_wanted(menu_open: bool, window_takes: bool) -> bool {
    !menu_open && !window_takes
}

/// Whether mouse and keyboard's own keys (F6, `[`, `]`) act now: asked on
/// the window's thread, from what the last poll saw ([`OVERLAY_WANTED`]).
pub(crate) fn own_keys_act() -> bool {
    !OVERLAY_WANTED.load(Ordering::Relaxed)
}

/// Contract C4 (M-K2): the pointer over our own menus (the F10 menu, the
/// small window while it takes the input).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    /// Where, as fractions of the window's client area (0 to 1).
    pub x: f32,
    pub y: f32,
    /// The left and the right button went down since the last poll.
    pub left: bool,
    pub right: bool,
    /// The wheel's notches since the last poll (up is positive).
    pub wheel: i32,
}

/// One of our menus wants the pointer: the F10 menu is open or the small
/// window takes the input, as the last poll saw ([`overlay_poll`]). Read
/// without either's lock: their input runs under it and asks for the pointer.
static OVERLAY_WANTED: AtomicBool = AtomicBool::new(false);
/// The window the pointer is over (the title's top window), also without
/// `LARP_MNK` (the raw mouse registers none then).
static OVERLAY_HWND: AtomicUsize = AtomicUsize::new(0);
/// The window's messages since the last poll: the left (1) and right (2)
/// button down, the wheel's motion (120 a notch).
static OVERLAY_EDGES: AtomicU32 = AtomicU32::new(0);
static OVERLAY_WHEEL: AtomicI32 = AtomicI32::new(0);
/// What [`overlay_pointer`] gives until the next poll.
static OVERLAY_NOW: Mutex<Option<Pointer>> = Mutex::new(None);

/// The window's mouse messages for our menus (the title's thread), with or
/// without `LARP_MNK`. Nothing is taken from the title: while one of our
/// menus has the input the pads give it nothing anyway.
pub(crate) fn overlay_message(hwnd: HWND, message: u32, wparam: usize) {
    let edge = match message {
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK => 1,
        wm::WM_RBUTTONDOWN | wm::WM_RBUTTONDBLCLK => 2,
        wm::WM_MOUSEWHEEL => {
            if OVERLAY_WANTED.load(Ordering::Relaxed) {
                OVERLAY_WHEEL.fetch_add(i32::from((wparam >> 16) as u16 as i16), Ordering::Relaxed);
            }
            0
        }
        wm::WM_MOUSEMOVE => 0,
        _ => return,
    };
    // SAFETY: a plain query.
    if !hwnd.is_null() && unsafe { wm::GetParent(hwnd) }.is_null() {
        OVERLAY_HWND.store(hwnd as usize, Ordering::Relaxed);
    }
    if edge != 0 && OVERLAY_WANTED.load(Ordering::Relaxed) {
        OVERLAY_EDGES.fetch_or(edge, Ordering::Relaxed);
    }
}

/// The pointer as fractions of a client area `width` by `height` from its
/// position `x`, `y` in it; none for an empty area. Pure.
fn fraction_in(x: i32, y: i32, width: i32, height: i32) -> Option<(f32, f32)> {
    (width > 0 && height > 0).then(|| (x as f32 / width as f32, y as f32 / height as f32))
}

/// One poll's pointer for our menus (the hub's poll, before the menus'
/// input): `wanted`, whether the F10 menu is open or the small window
/// takes the input. The buttons' presses and the wheel's notches since the
/// last poll are taken once here, so the menu and the window, asking in
/// the same poll, see the same click.
pub(crate) fn overlay_poll(wanted: bool) {
    OVERLAY_WANTED.store(wanted, Ordering::Relaxed);
    let edges = OVERLAY_EDGES.swap(0, Ordering::Relaxed);
    let delta = OVERLAY_WHEEL.load(Ordering::Relaxed);
    let notches = delta / 120;
    OVERLAY_WHEEL.fetch_sub(notches * 120, Ordering::Relaxed);
    let pointer = wanted.then(overlay_position).flatten().map(|(x, y)| Pointer {
        x,
        y,
        left: edges & 1 != 0,
        right: edges & 2 != 0,
        wheel: if live::invert_wheel() { -notches } else { notches },
    });
    if pointer.is_none() {
        OVERLAY_WHEEL.store(0, Ordering::Relaxed);
    }
    *lock(&OVERLAY_NOW) = pointer;
    refresh_pointer();
}

/// Where the pointer is over the title's window, as fractions of its
/// client area; none without the window in front.
fn overlay_position() -> Option<(f32, f32)> {
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    let mut hwnd = OVERLAY_HWND.load(Ordering::Relaxed);
    if hwnd == 0 {
        hwnd = GAME_HWND.load(Ordering::Relaxed);
    }
    let hwnd = hwnd as HWND;
    // SAFETY: plain queries into our own structures.
    unsafe {
        if hwnd.is_null() || wm::GetForegroundWindow() != hwnd {
            return None;
        }
        let mut at = POINT { x: 0, y: 0 };
        let mut rect = RECT::default();
        if wm::GetCursorPos(&mut at) == 0 || ScreenToClient(hwnd, &mut at) == 0 || wm::GetClientRect(hwnd, &mut rect) == 0 {
            return None;
        }
        fraction_in(at.x, at.y, rect.right - rect.left, rect.bottom - rect.top)
    }
}

/// Contract C4 (M-K2): the pointer, while one of our menus wants it (the
/// F10 menu open, the small window taking the input) and the title's
/// window is in front; the same all through one poll. Also without
/// `LARP_MNK`.
pub fn overlay_pointer() -> Option<Pointer> {
    *lock(&OVERLAY_NOW)
}

/// Contract C9 (F10 input plan, 16/12; M-K1): mouse and keyboard's options
/// set live by the F10 menu and by the settings file. What the player chose
/// wins over the variables, which say what its default is.
pub mod live {
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

    use super::{DEFAULT_MOUSE_SENS, MAX_MOUSE_SENS, MIN_MOUSE_SENS, MOUSE_SENS_BITS};

    /// 1.0 as bits: `f32::to_bits(1.0)`.
    const ONE: u32 = 0x3F80_0000;

    static AIM_MULT: AtomicU32 = AtomicU32::new(ONE);
    /// (Each: 0 none chosen, 1 off, 2 on.)
    static INVERT_Y: AtomicU8 = AtomicU8::new(0);
    static INVERT_WHEEL: AtomicU8 = AtomicU8::new(0);
    static LMB_MELEE: AtomicU8 = AtomicU8::new(0);
    static IGNORE_WITH_PAD: AtomicBool = AtomicBool::new(false);
    static WALK_TOGGLE: AtomicBool = AtomicBool::new(false);
    static STEER_RAMP: AtomicBool = AtomicBool::new(false);
    static AUTO_SPRINT: AtomicBool = AtomicBool::new(false);
    /// The menu set a sensitivity (the legacy mouse follows it then).
    static SENS_SET: AtomicBool = AtomicBool::new(false);
    /// How many times `[` or `]` changed the sensitivity: the menu writes
    /// the new value to the settings when this moves.
    static KEY_CHANGES: AtomicU32 = AtomicU32::new(0);

    fn switch(of: &AtomicU8) -> Option<bool> {
        match of.load(Ordering::Relaxed) {
            0 => None,
            n => Some(n == 2),
        }
    }

    fn set_switch(of: &AtomicU8, to: Option<bool>) {
        of.store(to.map_or(0, |on| 1 + u8::from(on)), Ordering::Relaxed);
    }

    /// The mouse's sensitivity as a multiplier (1.0 = 0.0015 rad a count);
    /// `None`: as `LARP_MOUSE_SENS` says, else 1.0.
    pub fn set_sensitivity(mult: Option<f32>) {
        let mult = mult.filter(|m| m.is_finite());
        let rad = mult.map_or_else(super::sens_at_first, |m| (m * DEFAULT_MOUSE_SENS).clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS));
        MOUSE_SENS_BITS.store(rad.to_bits(), Ordering::Relaxed);
        SENS_SET.store(mult.is_some(), Ordering::Relaxed);
    }

    /// The sensitivity now, as the menu's multiplier (with `[`/`]`'s steps).
    pub fn sensitivity() -> f32 {
        super::mouse_sensitivity() / DEFAULT_MOUSE_SENS
    }

    /// Whether the menu set a sensitivity ([`set_sensitivity`]).
    pub fn sensitivity_set() -> bool {
        SENS_SET.load(Ordering::Relaxed)
    }

    pub(super) fn note_key_change() {
        KEY_CHANGES.fetch_add(1, Ordering::Relaxed);
    }

    /// How many times `[`/`]` changed the sensitivity since the start: the
    /// F10 menu writes [`sensitivity`] to the settings when it moves (B16).
    pub fn key_changes() -> u32 {
        KEY_CHANGES.load(Ordering::Relaxed)
    }

    /// The sensitivity's multiplier while aiming (0.1 to 5).
    pub fn set_aim_mult(mult: f32) {
        if mult.is_finite() {
            AIM_MULT.store(mult.clamp(0.1, 5.0).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn aim_mult() -> f32 {
        f32::from_bits(AIM_MULT.load(Ordering::Relaxed))
    }

    pub fn set_invert_y(on: Option<bool>) {
        set_switch(&INVERT_Y, on);
    }

    /// Up and down turned around, as the player chose.
    pub fn invert_y() -> Option<bool> {
        switch(&INVERT_Y)
    }

    /// The wheel turned around (B24); `None`: as `LARP_WHEEL_SCROLL_INVERT` says.
    pub fn set_invert_wheel(on: Option<bool>) {
        set_switch(&INVERT_WHEEL, on);
    }

    pub fn invert_wheel() -> bool {
        switch(&INVERT_WHEEL).unwrap_or_else(|| std::env::var("LARP_WHEEL_SCROLL_INVERT").is_ok_and(|v| v.trim() == "1"))
    }

    /// The left click hits on foot with no weapon out; `None`: as
    /// `LARP_LMB_MELEE` says ("0" off).
    pub fn set_lmb_melee(on: Option<bool>) {
        set_switch(&LMB_MELEE, on);
    }

    pub fn lmb_melee() -> bool {
        switch(&LMB_MELEE).unwrap_or_else(|| !std::env::var("LARP_LMB_MELEE").is_ok_and(|v| v.trim() == "0"))
    }

    /// Mouse and keyboard ignored while a pad is connected (but F6, F9, F10).
    pub fn set_ignore_with_pad(on: bool) {
        IGNORE_WITH_PAD.store(on, Ordering::Relaxed);
    }

    pub fn ignore_with_pad() -> bool {
        IGNORE_WITH_PAD.load(Ordering::Relaxed)
    }

    /// Walking slowly (left Alt) toggles instead of being held.
    pub fn set_walk_toggle(on: bool) {
        WALK_TOGGLE.store(on, Ordering::Relaxed);
    }

    pub fn walk_toggle() -> bool {
        WALK_TOGGLE.load(Ordering::Relaxed)
    }

    /// A and D steer through a short ramp while driving.
    pub fn set_steer_ramp(on: bool) {
        STEER_RAMP.store(on, Ordering::Relaxed);
    }

    pub fn steer_ramp() -> bool {
        STEER_RAMP.load(Ordering::Relaxed)
    }

    /// FAVELA (20/12): on foot the keyboard runs by itself, and the run key walks.
    pub fn set_auto_sprint(on: bool) {
        AUTO_SPRINT.store(on, Ordering::Relaxed);
    }

    pub fn auto_sprint() -> bool {
        AUTO_SPRINT.load(Ordering::Relaxed)
    }
}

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
/// The triggers, the left stick's four ways, the right stick's; then the
/// lean of a bike or a car in the air while driving (B23: Shift and Ctrl
/// unless a file names them; with `LARP_BINDINGS_ONLY` only these).
const AXES: [&str; 14] = [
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
    "LeanForward",
    "LeanBack",
    // FAVELA (20/12): the triggers half way, on foot (a key has no half of its
    // own, and some of the title's small games ask for it).
    "LTHalf",
    "RTHalf",
];
const AXIS_LT: usize = 0;
const AXIS_RT: usize = 1;
const AXIS_MOVE_LEFT: usize = 2;
const AXIS_MOVE_RIGHT: usize = 3;
const AXIS_MOVE_DOWN: usize = 4;
const AXIS_MOVE_UP: usize = 5;
const AXIS_LOOK_LEFT: usize = 6;
const AXIS_LOOK_RIGHT: usize = 7;
const AXIS_LOOK_DOWN: usize = 8;
const AXIS_LOOK_UP: usize = 9;
const AXIS_LEAN_FORWARD: usize = 10;
const AXIS_LEAN_BACK: usize = 11;
const AXIS_LT_HALF: usize = 12;
const AXIS_RT_HALF: usize = 13;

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

#[derive(Default)]
struct Bindings {
    buttons: Vec<(u8, u32)>,
    axes: [Vec<u8>; AXES.len()],
    /// The file has a `[foot]` section (19/12, full remapping): what it says
    /// is the whole scheme on foot. The table's buttons ([`FALLBACK_BUTTONS`])
    /// and the mouse's own triggers do not add to it.
    whole: bool,
    /// The stick's ways the file leaves without a key (`MoveUp = none`).
    still: [bool; AXES.len()],
    /// `[car]` and `[aircraft]`: the keys of every control in that seat,
    /// made by [`seat_whole`]; `None` without such a section.
    car: Option<SeatKeys>,
    aircraft: Option<SeatKeys>,
    /// `[pad]`: a control of the game and what presses it on the pad.
    pad: PadMap,
    /// 22/12: `[pad]` in a car and in an aircraft (its lines `Car.` and
    /// `Aircraft.`), made whole by [`pad_seat`]; `None` without such a line.
    pad_car: Option<PadMap>,
    pad_aircraft: Option<PadMap>,
}

/// What presses a control on the host's pad: one of its own buttons, or one
/// at the back ([`BACK_NAMES`]), which the title has no name for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Control(PadControl),
    Back(u32),
}

/// The pad's part of the file, for one seat.
#[derive(Debug, Clone, Default, PartialEq)]
struct PadMap {
    buttons: Vec<(PadControl, Vec<Press>)>,
    /// `Sticks = swapped`: the left stick does the right one's work and the
    /// right one the left's (their clicks are buttons, with lines of their own).
    swapped: Option<bool>,
}

impl PadMap {
    fn is_empty(&self) -> bool {
        self.buttons.is_empty() && self.swapped.is_none()
    }
}

/// The back buttons' names in the file: `LP1`, `RP1` (the paddles of the
/// DualSense Edge and the first ones of the Elite), `LP2`, `RP2` (the Edge's
/// function buttons, the Elite's second paddles).
const BACK_NAMES: [(&str, u32); 4] = [("lp1", PADDLE_L1), ("rp1", PADDLE_R1), ("lp2", PADDLE_L2), ("rp2", PADDLE_R2)];

/// What a name on the right side of a `[pad]` line presses.
fn press(name: &str) -> Option<Press> {
    let name = name.trim();
    if let Some(&(_, bit)) = BACK_NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(Press::Back(bit));
    }
    control(name).filter(|&c| on_a_pad(c)).map(Press::Control)
}

/// `[pad]`'s map in a seat with lines of its own: `own` over `base`. A
/// control it names is pressed by what it says alone, and those buttons press
/// nothing else in that seat; the rest is as `base` has it. Pure.
fn pad_seat(base: &PadMap, own: PadMap) -> PadMap {
    let taken: Vec<Press> = own.buttons.iter().flat_map(|(_, from)| from.iter().copied()).collect();
    let mut buttons: Vec<(PadControl, Vec<Press>)> = base
        .buttons
        .iter()
        .filter(|(to, _)| !own.buttons.iter().any(|(c, _)| c == to))
        .map(|(to, from)| (*to, from.iter().copied().filter(|f| !taken.contains(f)).collect()))
        .collect();
    buttons.extend(own.buttons);
    PadMap { buttons, swapped: own.swapped.or(base.swapped) }
}

/// The keys of each control in a seat.
type SeatKeys = Vec<(PadControl, Vec<u8>)>;

/// A part of `bindings.ini`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Foot,
    Car,
    Aircraft,
    Pad,
}

/// The section a header names. One not known (a file of before the sections)
/// is the first part, as it ever was.
fn section(header: &str) -> Section {
    match header.trim().trim_matches(['[', ']']).trim().to_lowercase().as_str() {
        "car" | "carro" | "vehicle" => Section::Car,
        "aircraft" | "aeronave" => Section::Aircraft,
        "pad" | "controle" => Section::Pad,
        _ => Section::Foot,
    }
}

/// A control by its name in the file: `BUTTON_NAMES`, `AXES` (leaning is the
/// left stick's up and down in a seat), and the PlayStation's names.
fn control(name: &str) -> Option<PadControl> {
    let name = name.trim().to_ascii_lowercase();
    Some(match name.as_str() {
        "a" | "cross" => PadControl::A,
        "b" | "circle" => PadControl::B,
        "x" | "square" => PadControl::X,
        "y" | "triangle" => PadControl::Y,
        "lb" | "l1" => PadControl::LeftShoulder,
        "rb" | "r1" => PadControl::RightShoulder,
        "ls" | "l3" => PadControl::LeftStick,
        "rs" | "r3" => PadControl::RightStick,
        "lt" | "l2" => PadControl::LeftTrigger,
        "rt" | "r2" => PadControl::RightTrigger,
        "menu" | "options" => PadControl::Menu,
        "view" | "create" | "touchpad" => PadControl::View,
        "dpadup" => PadControl::Up,
        "dpaddown" => PadControl::Down,
        "dpadleft" => PadControl::Left,
        "dpadright" => PadControl::Right,
        "moveup" | "leanforward" => PadControl::LeftStickUp,
        "movedown" | "leanback" => PadControl::LeftStickDown,
        "moveleft" => PadControl::LeftStickLeft,
        "moveright" => PadControl::LeftStickRight,
        "lookup" => PadControl::RightStickUp,
        "lookdown" => PadControl::RightStickDown,
        "lookleft" => PadControl::RightStickLeft,
        "lookright" => PadControl::RightStickRight,
        _ => return None,
    })
}

/// The button of a control, `None` for a trigger or a stick's way.
fn button_of(control: PadControl) -> Option<u32> {
    BUTTON_CONTROLS.iter().find(|(_, c)| *c == control).map(|&(bit, _)| bit)
}

/// Keys of the layer's own a file may not take (B22): F6 (the mouse), F9
/// (the performance panel), F10 (the menu), F12 (the menu's restart).
pub(crate) const RESERVED_KEYS: [u8; 4] = [0x75, 0x78, 0x79, 0x7B];

/// The virtual key a `bindings.ini` name stands for (B22, M-K6: also F1 to
/// F12, the numpad, the left and right modifiers, Ç and ABNT2's extra
/// keys); `None` for a name it does not know. Any case; `ç` too.
pub(crate) fn key(name: &str) -> Option<u8> {
    let name = name.trim().to_uppercase();
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.clone().next()) {
        if c.is_ascii_alphanumeric() {
            return Some(c as u8);
        }
        return Some(match c {
            'Ç' => 0xBA, // VK_OEM_1: Ç on ABNT2
            '-' => 0xBD,
            ',' => 0xBC,
            '.' => 0xBE,
            ';' => 0xBF, // ABNT2's ; (US /)
            '=' => 0xBB,
            '\'' => 0xC0,
            _ => return None,
        });
    }
    if let Some(hex) = name.strip_prefix("0X") {
        return u8::from_str_radix(hex, 16)
            .ok()
            .filter(|v| *v > 0 && *v < 255);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(0x6F + n);
    }
    if let Some(n) = name
        .strip_prefix("NUMPAD")
        .or_else(|| name.strip_prefix("NUM"))
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| *n <= 9)
    {
        return Some(0x60 + n);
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
        "LSHIFT" => 0xA0,
        "RSHIFT" => 0xA1,
        "LCTRL" => 0xA2,
        "RCTRL" => 0xA3,
        "LALT" => 0xA4,
        "RALT" | "ALTGR" => 0xA5,
        "ESC" => 27,
        "SPACE" => 32,
        "PGUP" | "PAGEUP" => 0x21,
        "PGDN" | "PAGEDOWN" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "MULTIPLY" | "NUMPADSTAR" => 0x6A,
        "ADD" | "NUMPADPLUS" => 0x6B,
        "SUBTRACT" | "NUMPADMINUS" => 0x6D,
        "DECIMAL" | "NUMPADDOT" => 0x6E,
        "DIVIDE" | "NUMPADSLASH" => 0x6F,
        "MINUS" => 0xBD,
        "PLUS" | "EQUALS" => 0xBB,
        "COMMA" => 0xBC,
        "PERIOD" | "DOT" => 0xBE,
        "CEDILHA" | "CEDILLA" | "OEM_1" => 0xBA,
        "ACUTE" | "AGUDO" => 0xDB,
        "TIL" | "TILDE" => 0xDE,
        "ABNT_C1" => 0xC1,
        "ABNT_C2" => 0xC2,
        _ => return None,
    })
}

/// A file's bindings, and what was wrong in it: a line that is not
/// understood, or a key the layer keeps, is left out alone (B22), each with
/// its line number for the log and the notice. 19/12: its sections
/// ([`Section`]), and `none` for a control without a key.
fn parse(file: &str) -> (Bindings, Vec<String>) {
    let mut b = Bindings::default();
    let mut wrong = Vec::new();
    let mut now = Section::Foot;
    let (mut car, mut aircraft) = (SeatKeys::new(), SeatKeys::new());
    let (mut pad_car, mut pad_aircraft) = (PadMap::default(), PadMap::default());
    for (i, line) in file.trim_start_matches('\u{FEFF}').lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            now = section(line);
            b.whole |= matches!(line.to_lowercase().trim_matches(['[', ']']).trim(), "foot" | "a pé" | "a pe");
            continue;
        }
        let mut bad = |why: &str| wrong.push(format!("line {}: {line}{why}", i + 1));
        let Some((out, input)) = line.split_once('=') else {
            bad("");
            continue;
        };
        let out = out.trim();
        // The old stick mode's setting; the native mouse has its own.
        if out.eq_ignore_ascii_case("Sensitivity") {
            continue;
        }
        let none = input.trim().eq_ignore_ascii_case("none");
        if now == Section::Pad {
            // 22/12: a line of one seat alone has its name before the control's (`Car.A = B`). Not
            // a section of its own: an engine from before it would read that one as keys on foot.
            let (map, out) = match out.split_once('.') {
                Some((seat, out)) if seat.trim().eq_ignore_ascii_case("car") => (&mut pad_car, out.trim()),
                Some((seat, out)) if seat.trim().eq_ignore_ascii_case("aircraft") => (&mut pad_aircraft, out.trim()),
                Some(_) => {
                    bad("");
                    continue;
                }
                None => (&mut b.pad, out),
            };
            if out.eq_ignore_ascii_case("Sticks") {
                match input.trim().to_ascii_lowercase().as_str() {
                    "swapped" => map.swapped = Some(true),
                    "normal" => map.swapped = Some(false),
                    _ => bad(""),
                }
                continue;
            }
            let from: Option<Vec<Press>> = if none { Some(Vec::new()) } else { input.split(',').map(press).collect() };
            match (control(out), from) {
                (Some(to), Some(from)) if on_a_pad(to) => put(&mut map.buttons, to, from),
                _ => bad(""),
            }
            continue;
        }
        let keys: Option<Vec<u8>> = if none { Some(Vec::new()) } else { input.split(',').map(key).collect() };
        let Some(keys) = keys else {
            bad("");
            continue;
        };
        if let Some(&reserved) = keys.iter().find(|k| RESERVED_KEYS.contains(k)) {
            bad(&format!(" (F{} is the layer's own)", reserved - 0x6F));
            continue;
        }
        if let Section::Car | Section::Aircraft = now {
            match control(out) {
                Some(c) => put(if now == Section::Car { &mut car } else { &mut aircraft }, c, keys),
                None => bad(""),
            }
            continue;
        }
        if let Some((_, bit)) = BUTTON_NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(out))
        {
            b.buttons.extend(keys.into_iter().map(|k| (k, *bit)));
        } else if let Some(index) = AXES.iter().position(|s| s.eq_ignore_ascii_case(out)) {
            b.still[index] = none;
            b.axes[index].extend(keys);
        } else {
            bad("");
        }
    }
    // (A file of seats or of the pad alone: on foot the defaults.)
    if b.buttons.is_empty() && b.axes.iter().all(Vec::is_empty)
        && !(b.pad.is_empty() && pad_car.is_empty() && pad_aircraft.is_empty() && car.is_empty() && aircraft.is_empty())
    {
        let defaults = parse(DEFAULT_BINDINGS).0;
        (b.buttons, b.axes, b.whole) = (defaults.buttons, defaults.axes, false);
    }
    b.car = (!car.is_empty()).then(|| seat_whole(&b, VehicleSeat::Driver, car));
    b.aircraft = (!aircraft.is_empty()).then(|| seat_whole(&b, VehicleSeat::AircraftPilot, aircraft));
    b.pad_car = (!pad_car.is_empty()).then(|| pad_seat(&b.pad, pad_car));
    b.pad_aircraft = (!pad_aircraft.is_empty()).then(|| pad_seat(&b.pad, pad_aircraft));
    (b, wrong)
}

/// Whether a pad has `control` to press: its buttons and its triggers.
fn on_a_pad(control: PadControl) -> bool {
    button_of(control).is_some() || matches!(control, PadControl::LeftTrigger | PadControl::RightTrigger)
}

/// `control` set to `to` in a table: a second line of it adds.
fn put<T>(table: &mut Vec<(PadControl, Vec<T>)>, control: PadControl, to: Vec<T>) {
    match table.iter_mut().find(|(c, _)| *c == control) {
        Some(entry) => entry.1.extend(to),
        None => table.push((control, to)),
    }
}

/// 19/12: every control's keys in a seat with `own` (its section) over the
/// seat's defaults ([`seat_tables`], with what they leave to the stand-in
/// table): the controls `own` names get its keys alone, and those keys press
/// nothing else there. Pure.
fn seat_whole(b: &Bindings, seat: VehicleSeat, own: SeatKeys) -> SeatKeys {
    let [_, car, pilot, _] = seat_tables(&Bindings { buttons: b.buttons.clone(), axes: b.axes.clone(), ..Default::default() });
    let driving = seat == VehicleSeat::Driver;
    let mut table = if driving { car } else { pilot };
    // (As [`stand_in_pad_with`]'s `way`: a way left without a key has none
    // here either, nor its letter while the file gives that to something else.)
    let bound = |vk: u8| b.buttons.iter().any(|&(k, _)| same_key(k, vk)) || b.axes.iter().flatten().any(|&k| same_key(k, vk));
    let axis_or = |axis: usize, key: u8| match &b.axes[axis] {
        keys if !keys.is_empty() => keys.clone(),
        _ if b.still[axis] || bound(key) => Vec::new(),
        _ => vec![key],
    };
    let lean_or = |axis: usize, key: u8| if b.axes[axis].is_empty() { vec![key] } else { b.axes[axis].clone() };
    // 22/12: a button has the seat's own keys and, as without a section
    // ([`stand_in_pad_with`]'s `driving_own`, [`pilot_own`]), those it has on
    // foot, less the ones the seat keeps: a section adds nothing it does not
    // say and takes nothing it does not name (Tab was LB in a car until the
    // file had a line for the horn).
    for (c, keys) in &mut table {
        let Some(bit) = button_of(*c) else { continue };
        let own: &[u8] = match (*c, driving) {
            (PadControl::RightShoulder, true) => &[1],
            (PadControl::RightShoulder, false) => &[0x20, 1],
            (PadControl::LeftShoulder, _) => &[2],
            (PadControl::LeftStick, true) => b"E",
            (PadControl::Left, true) => b"Q",
            (PadControl::X, false) => b"A",
            (PadControl::B, false) => b"D",
            _ => &[],
        };
        let kept = |k: u8| if driving { !matches!(k, 0x10 | 0x11 | 0xA0..=0xA3 | b'Q' | b'E') } else { !pilot_own(k) && !matches!(k, 1 | 2) };
        *keys = own.to_vec();
        for &(k, _) in b.buttons.iter().filter(|&&(k, on)| on == bit && kept(k)) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        // (The pause is never lost by what the file leaves out: as on foot.)
        if bit == MENU && keys.is_empty() && !bound(VK_ESCAPE) {
            keys.push(VK_ESCAPE);
        }
    }
    let mut set = |control: PadControl, keys: Vec<u8>| match table.iter_mut().find(|(c, _)| *c == control) {
        Some(entry) => entry.1 = keys,
        None => table.push((control, keys)),
    };
    if driving {
        set(PadControl::LeftStickLeft, axis_or(AXIS_MOVE_LEFT, KEY_MOVE_LEFT));
        set(PadControl::LeftStickRight, axis_or(AXIS_MOVE_RIGHT, KEY_MOVE_RIGHT));
        set(PadControl::RightTrigger, axis_or(AXIS_MOVE_UP, KEY_MOVE_UP));
        set(PadControl::LeftTrigger, axis_or(AXIS_MOVE_DOWN, KEY_MOVE_DOWN));
        set(PadControl::LeftStickUp, lean_or(AXIS_LEAN_FORWARD, 0x10));
        set(PadControl::LeftStickDown, lean_or(AXIS_LEAN_BACK, 0x11));
        set(PadControl::RightStickLeft, axis_or(AXIS_LOOK_LEFT, KEY_LOOK_LEFT));
        set(PadControl::RightStickRight, axis_or(AXIS_LOOK_RIGHT, KEY_LOOK_RIGHT));
        set(PadControl::RightStickUp, axis_or(AXIS_LOOK_UP, KEY_LOOK_UP));
        set(PadControl::RightStickDown, axis_or(AXIS_LOOK_DOWN, KEY_LOOK_DOWN));
    } else {
        set(PadControl::LeftStickUp, vec![NUM8, b'I', 0x10]);
        set(PadControl::LeftStickDown, vec![NUM5, b'K', 0x11]);
    }
    let taken: Vec<u8> = own.iter().flat_map(|(_, keys)| keys.iter().copied()).collect();
    for (_, keys) in &mut table {
        keys.retain(|&k| !taken.iter().any(|&t| same_key(t, k) || same_key(k, t)));
    }
    for (control, keys) in own {
        match table.iter_mut().find(|(c, _)| *c == control) {
            Some(entry) => entry.1 = keys,
            None => table.push((control, keys)),
        }
    }
    table
}

/// 19/12: the pad of a seat with a section of its own: its table alone.
/// `wheel`: the weapon or radio wheel is open (the clicks are left to it). Pure.
fn seat_pad(keys: &[KeyState], table: &[(PadControl, Vec<u8>)], wheel: bool) -> PadState {
    let on = |control: PadControl| -> f32 {
        let held = |vk: &u8| !(wheel && matches!(vk, 1 | 2)) && keys.iter().any(|k| bound_held(*vk, k));
        if table.iter().any(|(c, bound)| *c == control && bound.iter().any(held)) { 1.0 } else { 0.0 }
    };
    PadState {
        buttons: BUTTON_CONTROLS.iter().filter(|(_, c)| on(*c) != 0.0).fold(0, |all, (bit, _)| all | bit),
        left_trigger: on(PadControl::LeftTrigger),
        right_trigger: on(PadControl::RightTrigger),
        left_x: on(PadControl::LeftStickRight) - on(PadControl::LeftStickLeft),
        left_y: on(PadControl::LeftStickUp) - on(PadControl::LeftStickDown),
        right_x: on(PadControl::RightStickRight) - on(PadControl::RightStickLeft),
        right_y: on(PadControl::RightStickUp) - on(PadControl::RightStickDown),
    }
}

/// 19/12, `[pad]`: the host's pad as the title gets it: the controls the
/// section names pressed by what it says, what it took pressing nothing
/// else; the others and the Guide button as they are, and the sticks unless
/// it changes them over. 22/12: in a car or an aircraft by the lines of that
/// seat (`seat`: none in the title's menus, so that A and B there are always
/// [pad]'s own). `None` for a pad that is not there.
pub(super) fn remapped(slot: usize, pad: Option<PadState>, seat: VehicleSeat) -> Option<PadState> {
    static HELD: Mutex<[SeatHeld; super::PADS]> = Mutex::new([SeatHeld::NEW; super::PADS]);
    let mut held = lock(&HELD);
    let held = &mut held[slot];
    let Some(pad) = pad else {
        *held = SeatHeld::NEW;
        return None;
    };
    Some(held.step(pad, bindings(), seat))
}

/// The map of the pad in `seat`.
fn pad_map(b: &Bindings, seat: VehicleSeat) -> &PadMap {
    match seat {
        VehicleSeat::Driver => b.pad_car.as_ref(),
        VehicleSeat::AircraftPilot => b.pad_aircraft.as_ref(),
        VehicleSeat::None | VehicleSeat::Passenger => None,
    }
    .unwrap_or(&b.pad)
}

/// A pad across a change of seat: what was down when it changed goes on
/// pressing what it pressed until it is let go (the button that got the
/// player into the car is not another action there).
#[derive(Clone, Copy)]
struct SeatHeld {
    seat: VehicleSeat,
    /// The seat before, and the inputs still down from it: button bits, and
    /// [`HELD_LT`] and [`HELD_RT`].
    before: VehicleSeat,
    down: u32,
}

const HELD_LT: u32 = 0x4000_0000;
const HELD_RT: u32 = 0x8000_0000;

impl SeatHeld {
    const NEW: SeatHeld = SeatHeld { seat: VehicleSeat::None, before: VehicleSeat::None, down: 0 };

    fn step(&mut self, pad: PadState, b: &Bindings, seat: VehicleSeat) -> PadState {
        if b.pad_car.is_none() && b.pad_aircraft.is_none() {
            // One map everywhere: nothing to keep.
            *self = SeatHeld { seat, before: seat, down: 0 };
            return remap(pad, &b.pad);
        }
        /// Further than a trigger's rest.
        const TOUCHED: f32 = 0.05;
        let now = pad.buttons
            | if pad.left_trigger > TOUCHED { HELD_LT } else { 0 }
            | if pad.right_trigger > TOUCHED { HELD_RT } else { 0 };
        if seat != self.seat {
            *self = SeatHeld { seat, before: self.seat, down: now };
        }
        self.down &= now;
        let map = pad_map(b, seat);
        if self.down == 0 {
            return remap(pad, map);
        }
        let part = |keep: u32| PadState {
            buttons: pad.buttons & keep,
            left_trigger: if keep & HELD_LT != 0 { pad.left_trigger } else { 0.0 },
            right_trigger: if keep & HELD_RT != 0 { pad.right_trigger } else { 0.0 },
            ..pad
        };
        let old = remap(part(self.down), pad_map(b, self.before));
        let new = remap(part(!self.down), map);
        PadState {
            buttons: old.buttons | new.buttons,
            left_trigger: old.left_trigger.max(new.left_trigger),
            right_trigger: old.right_trigger.max(new.right_trigger),
            ..new
        }
    }
}

fn remap(pad: PadState, map: &PadMap) -> PadState {
    let pad = if map.swapped == Some(true) {
        PadState { left_x: pad.right_x, left_y: pad.right_y, right_x: pad.left_x, right_y: pad.left_y, ..pad }
    } else {
        pad
    };
    let map = &map.buttons;
    if map.is_empty() {
        return pad;
    }
    /// A trigger pressed this far presses a button.
    const PRESSED: f32 = 0.5;
    let value = |c: PadControl| -> f32 {
        match c {
            PadControl::LeftTrigger => pad.left_trigger,
            PadControl::RightTrigger => pad.right_trigger,
            _ => if button_of(c).is_some_and(|bit| pad.buttons & bit != 0) { 1.0 } else { 0.0 },
        }
    };
    let now = |c: PadControl| -> f32 {
        match map.iter().find(|(to, _)| *to == c) {
            Some((_, from)) => from
                .iter()
                .map(|&f| match f {
                    Press::Control(c) => value(c),
                    Press::Back(bit) => if pad.buttons & bit != 0 { 1.0 } else { 0.0 },
                })
                .fold(0.0, f32::max),
            None if map.iter().any(|(_, from)| from.contains(&Press::Control(c))) => 0.0,
            None => value(c),
        }
    };
    let known = BUTTON_CONTROLS.iter().fold(0, |all, (bit, _)| all | bit);
    PadState {
        buttons: BUTTON_CONTROLS.iter().filter(|(_, c)| now(*c) >= PRESSED).fold(pad.buttons & !known, |all, (bit, _)| all | bit),
        left_trigger: now(PadControl::LeftTrigger),
        right_trigger: now(PadControl::RightTrigger),
        ..pad
    }
}

/// Where the file of the bindings is: `LARP_MNK_BINDINGS` (there or not yet),
/// else `bindings.ini` in the package's folder (beside `series-x.cmd`), then in
/// `bin\`, if there is one.
fn bindings_file() -> Option<std::path::PathBuf> {
    let named = std::env::var_os("LARP_MNK_BINDINGS").filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let package = || {
        let bin = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let root = bin.parent().map(std::path::Path::to_path_buf);
        root.into_iter().chain(Some(bin)).map(|dir| dir.join("bindings.ini")).find(|f| f.is_file())
    };
    bindings_file_of(named, &|f| f.is_file(), package)
}

/// [`bindings_file`] of the file the variable names and the package's: the
/// named one once it is there; until then the package's, so that the keys a
/// player wrote there by hand before the launcher named a file of its own go
/// on (the package's own copy is the defaults). Pure.
fn bindings_file_of(
    named: Option<std::path::PathBuf>,
    there: &dyn Fn(&std::path::Path) -> bool,
    package: impl FnOnce() -> Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    match named {
        Some(named) if there(&named) => Some(named),
        named => package().or(named),
    }
}

/// The bindings of `text`, read `from` a file (`None`: none there, Darner's
/// defaults), with what was wrong said in the log and on the screen.
fn bindings_of(from: Option<&std::path::Path>, text: Option<&str>) -> &'static Bindings {
    let from = from.filter(|_| text.is_some()).map_or_else(|| "the defaults".to_owned(), |p| p.display().to_string());
    let (mut b, wrong) = parse(text.unwrap_or(DEFAULT_BINDINGS));
    for line in &wrong {
        tracing::warn!(from, line = %line, "mouse and keyboard: a binding is wrong, that line left out");
    }
    if let Some(first) = wrong.first() {
        let more = if wrong.len() > 1 { format!(" (+{})", wrong.len() - 1) } else { String::new() };
        larp_gpu::overlay::notice_at_top(&[larp_core::i18n::text("mnk.bindings.bad_line"), &format!("{first}{more}")], 6_000);
    }
    if b.buttons.is_empty() && b.axes.iter().all(Vec::is_empty) {
        tracing::warn!(from, "mouse and keyboard: no binding in the file, Darner's defaults used");
        b = parse(DEFAULT_BINDINGS).0;
    }
    tracing::info!(
        target: "larp_gpu::host",
        from,
        buttons = b.buttons.len(),
        wrong = wrong.len(),
        foot = b.whole,
        car = b.car.is_some(),
        aircraft = b.aircraft.is_some(),
        pad = b.pad.buttons.len(),
        pad_car = b.pad_car.is_some(),
        pad_aircraft = b.pad_aircraft.is_some(),
        sticks_swapped = b.pad.swapped == Some(true),
        bindings_only = *BINDINGS_ONLY,
        "mouse and keyboard: key bindings"
    );
    // (Kept for the run: read by the poll, and changed by the player's hand
    // alone, a few KB each time.)
    Box::leak(Box::new(b))
}

/// The bindings now, and the file's text they were made of.
struct Read {
    now: &'static Bindings,
    text: Option<String>,
    /// A text seen once that differs: taken when seen again (not one half written).
    unsettled: Option<Option<String>>,
}

static BINDINGS: LazyLock<Mutex<Read>> = LazyLock::new(|| {
    let file = bindings_file();
    let text = file.as_deref().and_then(|f| std::fs::read_to_string(f).ok());
    Mutex::new(Read { now: bindings_of(file.as_deref(), text.as_deref()), text, unsettled: None })
});

/// 22/12: the file the F10 menu writes the player's buttons to: the one the
/// launcher names, there or not yet; without one, the package's.
pub(crate) fn bindings_to_write() -> Option<std::path::PathBuf> {
    let named = std::env::var_os("LARP_MNK_BINDINGS").filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    named.or_else(bindings_file).or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("bindings.ini")))
}

/// The text in force now ([`bindings_file`]'s), empty with no file there.
pub(crate) fn bindings_text() -> std::io::Result<String> {
    match bindings_file().map(std::fs::read_to_string) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        Some(Ok(text)) => Ok(text),
        _ => Ok(String::new()),
    }
}

/// What is held down now, for the drawing of the F10 menu: the pads' buttons
/// by the file's names (as they are, before `[pad]`), and the keys and the
/// mouse's buttons by their codes there.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Down {
    pub pad: Vec<&'static str>,
    pub keys: Vec<u8>,
}

pub(super) fn down_now(pads: &[Option<PadState>], keys: &[KeyState]) -> Down {
    /// Pulled this far a trigger is held.
    const PULLED: f32 = 0.3;
    let mut down = Down::default();
    for pad in pads.iter().flatten() {
        let backs = [("LP1", PADDLE_L1), ("RP1", PADDLE_R1), ("LP2", PADDLE_L2), ("RP2", PADDLE_R2)];
        let buttons = BUTTON_NAMES.iter().copied().chain(backs).filter(|(_, bit)| pad.buttons & bit != 0).map(|(name, _)| name);
        let triggers = [("LT", pad.left_trigger), ("RT", pad.right_trigger)].into_iter().filter(|(_, v)| *v > PULLED).map(|(name, _)| name);
        down.pad.extend(buttons.chain(triggers));
    }
    down.pad.sort_unstable();
    down.pad.dedup();
    let mouse = if focused() { buttons_held() } else { 0 };
    // (A letter without a place in the table is by its virtual key, as a
    // binding to it is held: N, O, U.)
    down.keys.extend(keys.iter().map(|k| match pad_key(k) {
        0 if LETTER_POSITIONS.iter().all(|&(_, letter)| letter != k.virtual_key) => k.virtual_key,
        key => key,
    }).filter(|&k| k != 0));
    down.keys.extend(mouse_keys(mouse, 0).map(|k| k.virtual_key));
    down.keys.sort_unstable();
    down.keys.dedup();
    down
}

/// Whether the key the file calls `name` is held in `down`.
pub(crate) fn key_down(down: &Down, name: &str) -> bool {
    key(name).is_some_and(|code| down.keys.iter().any(|&held| same_key(code, held) || same_key(held, code)))
}

/// What is wrong in a file's text, for the tests of who writes it.
#[cfg(test)]
pub(crate) fn parse_faults(text: &str) -> Vec<String> {
    parse(text).1
}

/// Whether `text` gives on foot the keys there are without a file (the right
/// stick's letters aside: those are the table's, not the file's).
#[cfg(test)]
pub(crate) fn same_as_default(text: &str) -> bool {
    let sorted = |b: Bindings| {
        let mut buttons = b.buttons;
        buttons.sort_unstable();
        (buttons, b.axes[..AXIS_LOOK_LEFT].to_vec())
    };
    sorted(parse(text).0) == sorted(parse(DEFAULT_BINDINGS).0)
}

/// What the key (or mouse button, or notch) the file calls `name` presses with
/// `text` in a seat (on foot, in a car, in an aircraft), by the drawn page's
/// names of the controls, in their order.
#[cfg(test)]
pub(crate) fn pressed_by_key(text: &str, seat: usize, name: &str) -> Vec<&'static str> {
    let b = if text.is_empty() { parse(DEFAULT_BINDINGS).0 } else { parse(text).0 };
    let b = if b.buttons.is_empty() && b.axes.iter().all(Vec::is_empty) { parse(DEFAULT_BINDINGS).0 } else { b };
    let at = [VehicleSeat::None, VehicleSeat::Driver, VehicleSeat::AircraftPilot][seat];
    let vk = key(name).expect("a key's name");
    let scan_code = LETTER_POSITIONS.iter().find(|(_, letter)| *letter == vk).map_or(0, |&(scan, _)| scan);
    let held = [KeyState { virtual_key: vk, scan_code, ..Default::default() }];
    let pad = stand_in_pad_with(&held, at, &b, false, true);
    let (left, right) = mouse_triggers(&b, at);
    let (left, right) = (left && vk == 1, right && vk == 2);
    let foot = seat == 0;
    let mut all: Vec<&'static str> = BUTTON_NAMES.iter().filter(|(_, bit)| pad.buttons & bit != 0).map(|&(name, _)| name).collect();
    let up = if seat == 1 { ("LeanForward", "LeanBack") } else { ("MoveUp", "MoveDown") };
    for (on, name) in [
        (pad.right_trigger > 0.9 || left && foot, "RT"),
        (pad.left_trigger > 0.9 || right && foot, "LT"),
        ((0.1..0.9).contains(&pad.right_trigger), "RTHalf"),
        ((0.1..0.9).contains(&pad.left_trigger), "LTHalf"),
        (left && !foot, "RB"),
        (right && !foot, "LB"),
        (pad.left_y > 0.5, up.0),
        (pad.left_y < -0.5, up.1),
        (pad.left_x < -0.5, "MoveLeft"),
        (pad.left_x > 0.5, "MoveRight"),
        (pad.right_y > 0.5, "LookUp"),
        (pad.right_y < -0.5, "LookDown"),
        (pad.right_x < -0.5, "LookLeft"),
        (pad.right_x > 0.5, "LookRight"),
    ] {
        if on {
            all.push(name);
        }
    }
    all.sort_unstable();
    all.dedup();
    all
}

/// What each button of a pad presses with `text`, in each seat (on foot, in a
/// car, in an aircraft), as the title gets it.
#[cfg(test)]
pub(crate) fn pressed_by(text: &str) -> Vec<(usize, &'static str, Vec<&'static str>)> {
    const ORDER: [&str; 16] =
        ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "LS", "RS", "Menu", "View", "DpadUp", "DpadDown", "DpadLeft", "DpadRight"];
    let b = parse(text).0;
    let bit = |name: &str| BUTTON_NAMES.iter().find(|(n, _)| *n == name).map(|&(_, bit)| bit);
    let mut all = Vec::new();
    for (seat, at) in [VehicleSeat::None, VehicleSeat::Driver, VehicleSeat::AircraftPilot].into_iter().enumerate() {
        for name in ORDER.into_iter().chain(["LP1", "RP1", "LP2", "RP2"]) {
            let mut pad = PadState::default();
            match name {
                "LT" => pad.left_trigger = 1.0,
                "RT" => pad.right_trigger = 1.0,
                "LP1" => pad.buttons = PADDLE_L1,
                "RP1" => pad.buttons = PADDLE_R1,
                "LP2" => pad.buttons = PADDLE_L2,
                "RP2" => pad.buttons = PADDLE_R2,
                _ => pad.buttons = bit(name).unwrap(),
            }
            let out = remap(pad, pad_map(&b, at));
            let pressed = |c: &&str| match *c {
                "LT" => out.left_trigger > 0.5,
                "RT" => out.right_trigger > 0.5,
                c => out.buttons & bit(c).unwrap() != 0,
            };
            all.push((seat, name, ORDER.into_iter().filter(pressed).collect()));
        }
    }
    all
}

fn bindings() -> &'static Bindings {
    lock(&BINDINGS).now
}

/// 19/12: looks at the bindings' file again (once a second, the settings
/// file's thread): changed, it is in force at the next poll, and the prompts
/// name the new keys as they are drawn next.
pub(crate) fn look_at_bindings() {
    let file = bindings_file();
    let text = match file.as_deref().map(std::fs::read_to_string) {
        Some(Ok(text)) => Some(text),
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => return,
        _ => None,
    };
    {
        let mut read = lock(&BINDINGS);
        if read.text == text {
            read.unsettled = None;
            return;
        }
        if read.unsettled.as_ref() != Some(&text) {
            read.unsettled = Some(text);
            return;
        }
    }
    let b = bindings_of(file.as_deref(), text.as_deref());
    *lock(&BINDINGS) = Read { now: b, text, unsettled: None };
    if enabled() {
        larp_game::prompts::use_bound_keys(bound_controls(b));
        larp_game::prompts::use_seat_keys(seat_tables(b));
    }
}

/// The keys bound to each gamepad control, first choice first, for the keyboard
/// prompts (`larp_game::prompts::use_bound_keys`); `None` while mouse and keyboard
/// is off. The right stick is the mouse, so a look way without a key has none.
/// Ported from Darner (`mnk::prompt_keys`).
pub fn prompt_keys() -> Option<Vec<(PadControl, Vec<u8>)>> {
    enabled().then(|| bound_controls(bindings()))
}

/// The pad's buttons and the controls they are.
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

/// [`prompt_keys`] for one set of bindings.
fn bound_controls(b: &Bindings) -> Vec<(PadControl, Vec<u8>)> {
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

/// B13 (F10 input plan, 16/12): the keys of each seat for the key caps, by
/// `larp_game::prompts`' seat numbers (on foot, driving, flying, a
/// passenger), by the same rules as [`stand_in_pad_with`] and
/// [`mouse_pad`]; `None` while mouse and keyboard is off.
pub fn seat_prompt_keys() -> Option<[Vec<(PadControl, Vec<u8>)>; 4]> {
    enabled().then(|| seat_tables(bindings()))
}

/// [`seat_prompt_keys`] for one set of bindings. Pure.
fn seat_tables(b: &Bindings) -> [Vec<(PadControl, Vec<u8>)>; 4] {
    fn set(table: &mut Vec<(PadControl, Vec<u8>)>, control: PadControl, keys: Vec<u8>) {
        match table.iter_mut().find(|(c, _)| *c == control) {
            Some(entry) => entry.1 = keys,
            None => table.push((control, keys)),
        }
    }
    let axis_or = |axis: usize, key: u8| if b.axes[axis].is_empty() { vec![key] } else { b.axes[axis].clone() };
    let foot = bound_controls(b);
    let mut driver = foot.clone();
    set(&mut driver, PadControl::RightTrigger, axis_or(AXIS_MOVE_UP, KEY_MOVE_UP));
    set(&mut driver, PadControl::LeftTrigger, axis_or(AXIS_MOVE_DOWN, KEY_MOVE_DOWN));
    set(&mut driver, PadControl::RightShoulder, vec![1]);
    set(&mut driver, PadControl::LeftShoulder, vec![2]);
    set(&mut driver, PadControl::LeftStick, vec![b'E']);
    let radio: Vec<u8> = std::iter::once(b'Q')
        .chain(foot.iter().filter(|(c, _)| *c == PadControl::Left).flat_map(|(_, k)| k.iter().copied()))
        .collect();
    set(&mut driver, PadControl::Left, radio);
    set(&mut driver, PadControl::LeftStickUp, axis_or(AXIS_LEAN_FORWARD, 0xA0));
    set(&mut driver, PadControl::LeftStickDown, axis_or(AXIS_LEAN_BACK, 0xA2));
    let mut pilot = foot.clone();
    set(&mut pilot, PadControl::RightTrigger, vec![b'W']);
    set(&mut pilot, PadControl::LeftTrigger, vec![b'S']);
    set(&mut pilot, PadControl::X, vec![b'A']);
    set(&mut pilot, PadControl::B, vec![b'D']);
    set(&mut pilot, PadControl::RightShoulder, vec![0x20, 1]);
    set(&mut pilot, PadControl::LeftShoulder, vec![2]);
    set(&mut pilot, PadControl::LeftStickUp, vec![NUM8, b'I']);
    set(&mut pilot, PadControl::LeftStickDown, vec![NUM5, b'K']);
    set(&mut pilot, PadControl::LeftStickLeft, vec![NUM4, b'J']);
    set(&mut pilot, PadControl::LeftStickRight, vec![NUM6, b'L']);
    // (A seat with a section of its own in the file: its table.)
    [foot.clone(), b.car.clone().unwrap_or(driver), b.aircraft.clone().unwrap_or(pilot), foot]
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

/// Whether held key `k` is the key `vk` a binding or the table names (B21):
/// a letter of [`LETTER_POSITIONS`] by its place alone (on AZERTY the key
/// printed A, on the US Q's place, is not the US A), any other key by
/// itself or, for plain Shift, Ctrl and Alt, either side's. A key whose
/// place is not known (scan code 0) goes by its virtual key.
fn bound_held(vk: u8, k: &KeyState) -> bool {
    let by_place = k.scan_code != 0 && LETTER_POSITIONS.iter().any(|&(_, letter)| letter == vk);
    pad_key(k) == vk || (!by_place && same_key(vk, k.virtual_key))
}

/// The pad from `bindings.ini` alone (`LARP_BINDINGS_ONLY=1`). Driving (and
/// flying), MoveUp and MoveDown also press the right and left triggers, and
/// LeanForward and LeanBack lean (B23).
fn bound_only_pad(keys: &[KeyState], b: &Bindings, driving: bool) -> PadState {
    let held = |vk: u8| keys.iter().any(|k| bound_held(vk, k));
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
    let (lt, rt, left_x, up, down) = (
        axis_skip(AXIS_LT, driving),
        axis_skip(AXIS_RT, driving),
        axis(AXIS_MOVE_RIGHT) - axis(AXIS_MOVE_LEFT),
        axis(AXIS_MOVE_UP),
        axis(AXIS_MOVE_DOWN),
    );
    let (left_trigger, right_trigger, left_y) = if driving {
        (lt.max(down), rt.max(up), axis(AXIS_LEAN_FORWARD) - axis(AXIS_LEAN_BACK))
    } else {
        (lt.max(axis(AXIS_LT_HALF) * 0.5), rt.max(axis(AXIS_RT_HALF) * 0.5), up - down)
    };
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x: axis(AXIS_LOOK_RIGHT) - axis(AXIS_LOOK_LEFT),
        right_y: axis(AXIS_LOOK_UP) - axis(AXIS_LOOK_DOWN),
    }
}

/// The keys' pad: the table, and the file's buttons, a key the file binds
/// driving only that. Driving: W and S are the triggers, Shift and Ctrl
/// pitch (the table's stick clicks on them are off). Flying: the pilot's
/// scheme ([`pilot_pad`]).
fn stand_in_pad(keys: &[KeyState], seat: VehicleSeat) -> PadState {
    stand_in_pad_with(keys, seat, bindings(), *BINDINGS_ONLY, mouse_captured())
}

/// The keys used for the triggers on foot while the mouse is not taken
/// (`LARP_NATIVE_MOUSE=0`, F6): Darner's Z, and X (C is the look back now).
const KEY_LT_LOOSE: u8 = b'Z';
const KEY_RT_LOOSE: u8 = b'X';

/// The numpad's 8, 5, 4 and 6: the pilot's pitch and roll beside I, K, J, L.
const NUM8: u8 = 0x68;
const NUM5: u8 = 0x65;
const NUM4: u8 = 0x64;
const NUM6: u8 = 0x66;

/// B12: keys the pilot's scheme owns: the file's buttons on them do not
/// press while flying.
fn pilot_own(vk: u8) -> bool {
    matches!(vk, b'W' | b'S' | b'A' | b'D' | b'I' | b'J' | b'K' | b'L' | 0x20 | 0x10 | 0x11 | 0xA0..=0xA3)
        || matches!(vk, NUM8 | NUM5 | NUM4 | NUM6)
}

/// B12: the pad of a pilot (a plane or a helicopter): W and S the throttle
/// (RT, LT), A and D the rudder (this title's Default scheme: X and B, as
/// larpcity-larp's notes and Kelvaroq's flying table have it), Num8/Num5,
/// I/K or Shift/Ctrl the pitch (the left stick's up and down: up lowers the
/// nose), Num4/Num6 or J/L the roll, Space the weapon (RB). The file's other
/// buttons as on foot; the mouse's buttons are the driver's (`mouse_pad`).
/// Idea from Kelvaroq (GPL-3), reimplemented. Pure.
fn pilot_pad(keys: &[KeyState], b: &Bindings) -> PadState {
    let on = |vk: u8| -> f32 { if keys.iter().any(|k| bound_held(vk, k)) { 1.0 } else { 0.0 } };
    let any = |vks: &[u8]| vks.iter().map(|&vk| on(vk)).fold(0.0, f32::max);
    let rebound = |vk: u8| b.buttons.iter().any(|&(key, _)| same_key(key, vk));
    let buttons = FALLBACK_BUTTONS
        .iter()
        // (22/12: as on foot, a whole scheme of the file's own adds nothing.)
        .filter(|&&(vk, bit)| !b.whole || (vk == VK_ESCAPE && !b.buttons.iter().any(|&(_, on)| on == bit)))
        .filter(|&&(vk, _)| !pilot_own(vk) && !rebound(vk) && on(vk) != 0.0)
        .fold(0, |all, (_, bit)| all | bit);
    let buttons = b.buttons.iter().fold(buttons, |all, &(vk, bit)| {
        if !pilot_own(vk) && !matches!(vk, 1 | 2) && on(vk) != 0.0 { all | bit } else { all }
    });
    let rudder = (if on(b'A') != 0.0 { X } else { 0 }) | (if on(b'D') != 0.0 { B } else { 0 });
    let weapon = if on(0x20) != 0.0 { RIGHT_SHOULDER } else { 0 };
    PadState {
        buttons: buttons | rudder | weapon,
        left_trigger: on(b'S'),
        right_trigger: on(b'W'),
        left_x: any(&[NUM6, b'L']) - any(&[NUM4, b'J']),
        left_y: any(&[NUM8, b'I', 0xA0, 0xA1]) - any(&[NUM5, b'K', 0xA2, 0xA3]),
        right_x: 0.0,
        right_y: 0.0,
    }
}

/// The seat's table from a section of its own in the file.
fn own_table(b: &Bindings, seat: VehicleSeat) -> Option<&SeatKeys> {
    match seat {
        VehicleSeat::Driver => b.car.as_ref(),
        VehicleSeat::AircraftPilot => b.aircraft.as_ref(),
        _ => None,
    }
}

/// [`stand_in_pad`] with its bindings, `LARP_BINDINGS_ONLY` and whether the
/// mouse is taken given. Pure.
fn stand_in_pad_with(keys: &[KeyState], seat: VehicleSeat, b: &Bindings, bindings_only: bool, captured: bool) -> PadState {
    let driving = seat == VehicleSeat::Driver;
    if let Some(table) = own_table(b, seat) {
        return seat_pad(keys, table, captured && mousehook::is_radial_wheel_active());
    }
    if bindings_only {
        return bound_only_pad(keys, b, driving || seat == VehicleSeat::AircraftPilot);
    }
    if seat == VehicleSeat::AircraftPilot {
        return pilot_pad(keys, b);
    }
    let on_key = |vk: u8| -> f32 { if keys.iter().any(|k| pad_key(k) == vk) { 1.0 } else { 0.0 } };
    let bound = |vk: u8| keys.iter().any(|k| bound_held(vk, k));
    // B14: a key the file gives a button or a stick's way no longer presses
    // the table's button (an arrow bound to MoveUp is no D-pad up).
    let rebound = |vk: u8| {
        b.buttons.iter().any(|&(key, _)| same_key(key, vk)) || b.axes.iter().flatten().any(|&key| same_key(key, vk))
    };
    let on = |vk: u8| if rebound(vk) { 0.0 } else { on_key(vk) };
    // B14: a stick's way from the file's keys for it, else the table's letter.
    let way = |axis: usize, fallback: u8| -> f32 {
        if b.still[axis] {
            0.0
        } else if b.axes[axis].is_empty() {
            on(fallback)
        } else if b.axes[axis].iter().any(|&vk| bound(vk)) {
            1.0
        } else {
            0.0
        }
    };
    // Driving: Shift and Ctrl pitch, E is the horn and Q the radio (the PC
    // game's), whatever the file gives them on foot. Space stays the file's
    // A: this title's handbrake (RB is the drive-by's fire, the left button).
    let driving_own = |vk: u8| driving && (matches!(vk, 0x10 | 0x11 | 0xA0..=0xA3) || vk == b'Q' || vk == b'E');
    let buttons = FALLBACK_BUTTONS
        .iter()
        // (A whole scheme of the file's own adds nothing of the table's, but
        // Esc while the file gives the pause no key.)
        .filter(|&&(vk, bit)| !b.whole || (vk == VK_ESCAPE && !b.buttons.iter().any(|&(_, on)| on == bit)))
        .filter(|&&(vk, _)| !driving_own(vk) && !rebound(vk) && on_key(vk) != 0.0)
        .fold(0, |all, (_, bit)| all | bit);
    let buttons = b.buttons.iter().fold(buttons, |all, &(vk, bit)| {
        if !driving_own(vk) && bound(vk) { all | bit } else { all }
    });
    let buttons = if driving {
        // B21: the letters by their place alone.
        let pressed = |letter: u8| keys.iter().any(|k| bound_held(letter, k));
        buttons | if pressed(b'E') { LEFT_STICK } else { 0 } | if pressed(b'Q') { LEFT } else { 0 }
    } else {
        buttons
    };
    // On foot the triggers are the mouse's, and the file's LT and RT keys;
    // with the mouse not taken (`LARP_NATIVE_MOUSE=0`, F6) Z and X too.
    // Driving, MoveUp and MoveDown (W and S); the lean from either Shift and
    // either Ctrl (B23), or the file's LeanForward and LeanBack.
    let (left_trigger, right_trigger, left_y) = if driving {
        let lean = |axis: usize, left: u8, right: u8| -> f32 {
            if b.axes[axis].is_empty() { on_key(left).max(on_key(right)) } else { way(axis, 0) }
        };
        (
            way(AXIS_MOVE_DOWN, KEY_MOVE_DOWN),
            way(AXIS_MOVE_UP, KEY_MOVE_UP),
            lean(AXIS_LEAN_FORWARD, 0xA0, 0xA1) - lean(AXIS_LEAN_BACK, 0xA2, 0xA3),
        )
    } else {
        let axis = |i: usize| -> f32 { if b.axes[i].iter().any(|&vk| bound(vk)) { 1.0 } else { 0.0 } };
        let loose = |vk: u8| if captured || b.whole { 0.0 } else { on(vk) };
        (
            axis(AXIS_LT).max(loose(KEY_LT_LOOSE)).max(axis(AXIS_LT_HALF) * 0.5),
            axis(AXIS_RT).max(loose(KEY_RT_LOOSE)).max(axis(AXIS_RT_HALF) * 0.5),
            way(AXIS_MOVE_UP, KEY_MOVE_UP) - way(AXIS_MOVE_DOWN, KEY_MOVE_DOWN),
        )
    };
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x: way(AXIS_MOVE_RIGHT, KEY_MOVE_RIGHT) - way(AXIS_MOVE_LEFT, KEY_MOVE_LEFT),
        left_y,
        right_x: way(AXIS_LOOK_RIGHT, KEY_LOOK_RIGHT) - way(AXIS_LOOK_LEFT, KEY_LOOK_LEFT),
        right_y: way(AXIS_LOOK_UP, KEY_LOOK_UP) - way(AXIS_LOOK_DOWN, KEY_LOOK_DOWN),
    }
}

/// M-K4: the left stick no further out than [`WALK_SLOW`] while walking
/// slowly. Pure.
fn walk_slowly(x: f32, y: f32, slow: bool) -> (f32, f32) {
    let len = (x * x + y * y).sqrt();
    if !slow || len <= WALK_SLOW {
        return (x, y);
    }
    (x / len * WALK_SLOW, y / len * WALK_SLOW)
}

/// How far out the left stick goes walking slowly (of 1).
const WALK_SLOW: f32 = 0.4;

/// M-K4: whether the player walks slowly now from the left Alt held
/// (`alt`), held or toggled (`toggle`); `state` keeps the toggle and the
/// key's last state. Pure.
fn walk_slow_now(alt: bool, toggle: bool, state: &mut (bool, bool)) -> bool {
    let (on, was) = *state;
    let on = if toggle { on ^ (alt && !was) } else { alt };
    *state = (on, alt);
    on
}

static WALK: Mutex<(bool, bool)> = Mutex::new((false, false));

/// M-K4: the steering's ramp from A and D while driving: a full turn takes
/// [`STEER_RAMP_US`]; back to the middle at once. Pure.
fn steer_ramp(now: f32, target: f32, elapsed_us: u64) -> f32 {
    if target == 0.0 {
        return 0.0;
    }
    let from = if now * target > 0.0 { now.abs() } else { 0.0 };
    let next = (from + elapsed_us as f32 / STEER_RAMP_US as f32).min(target.abs());
    next.copysign(target)
}

const STEER_RAMP_US: u64 = 150_000;
/// The steering now and when it was last moved.
static STEER: Mutex<(f32, u64)> = Mutex::new((0.0, 0));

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
        // B24: `LARP_WHEEL_SCROLL_INVERT` (or the menu's) turns it around at the source.
        WHEEL_DELTA.fetch_add(wheel_turn(turn, live::invert_wheel()), Ordering::Relaxed);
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
    let Some(raw) = read_raw_mouse(lparam) else { return };
    // M-K3: the wheel in the title's menus and map, as presses of the D-pad.
    if let Some(turn) = raw.wheel {
        MENU_WHEEL.fetch_add(wheel_turn(turn, live::invert_wheel()), Ordering::Relaxed);
    }
    if raw_mouse_is_the_players(&raw) {
        super::note_mouse_used(raw.wheel.is_none());
    }
}

/// B24: a turn of the wheel (+ up), turned around if `invert`. Pure.
fn wheel_turn(turn: i16, invert: bool) -> i32 {
    if invert { -i32::from(turn) } else { i32::from(turn) }
}

/// M-K3: the wheel's motion while the mouse is let go, for the title's
/// menus (120 a notch, + up).
static MENU_WHEEL: AtomicI32 = AtomicI32::new(0);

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
    // M-K2: over our own menus the pointer is shown as long as they want it.
    let wanted = !mouse_captured()
        && focused()
        && (OVERLAY_WANTED.load(Ordering::Relaxed)
            || pointer_wanted(POINTER_MOVED.load(Ordering::Relaxed), PAD_USED.load(Ordering::Relaxed), now_us()));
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
    // A left click in the window while the player let the mouse go takes it
    // back; not over the F10 menu or the small window (B25): it is theirs.
    if message == wm::WM_LBUTTONDOWN && !mouse_captured() && !USER_WANTS.load(Ordering::Relaxed) && own_keys_act() {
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
fn mouse_pad(seat: VehicleSeat, b: &Bindings) -> (PadState, u32) {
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
    let (own_left, own_right) = mouse_triggers(b, seat);
    let (lmb, rmb) = (held & 1 << 1 != 0 && own_left, held & 1 << 2 != 0 && own_right);
    // B12: flying, the buttons are the driver's (RB fires, LB), never the throttle.
    if matches!(seat, VehicleSeat::Driver | VehicleSeat::AircraftPilot) {
        if !wheel {
            if rmb {
                pad.buttons |= LEFT_SHOULDER;
            }
            if lmb {
                pad.buttons |= RIGHT_SHOULDER;
            }
        }
    } else {
        let melee = live::lmb_melee();
        let unarmed = if lmb && seat == VehicleSeat::None && melee { mousehook::is_unarmed() } else { None };
        let (rt, hit) = left_button_on_foot(lmb, unarmed, wheel, melee && seat == VehicleSeat::None);
        pad.left_trigger = if rmb { 1.0 } else { 0.0 };
        pad.right_trigger = rt;
        pad.buttons |= hit;
    }
    (pad, held)
}

/// Whether the left and the right button press what the seat gives them by
/// themselves: not in a seat with a section of its own, and on foot, with a
/// whole scheme in the file, only where it says so (`RT = Mouse1`). Pure.
fn mouse_triggers(b: &Bindings, seat: VehicleSeat) -> (bool, bool) {
    if own_table(b, seat).is_some() {
        return (false, false);
    }
    if !b.whole || matches!(seat, VehicleSeat::Driver | VehicleSeat::AircraftPilot) {
        return (true, true);
    }
    (b.axes[AXIS_RT].contains(&1), b.axes[AXIS_LT].contains(&2))
}

/// Why the mouse is not taken now, or `None` to take it: the player let it
/// go (F6), the window is behind, the F10 menu is open, the small window
/// takes the input (B03), a pad is connected and mouse and keyboard are to
/// be ignored then (M-K1), the loading screen, the title's own menus. Pure.
fn capture_blocker(
    user_wants: bool,
    focused: bool,
    menu_open: bool,
    window_takes: bool,
    ignored: bool,
    loading: bool,
    title_menu: Option<&'static str>,
) -> Option<&'static str> {
    if !user_wants {
        Some("released by player")
    } else if !focused {
        Some("game window out of focus")
    } else if menu_open {
        Some("settings")
    } else if window_takes {
        Some("small window of mods")
    } else if ignored {
        Some("pad connected, mouse and keyboard ignored")
    } else if loading {
        Some("loading screen")
    } else {
        title_menu
    }
}

/// M-K3: a press of the mouse in the title's menus and map: the button and
/// how long it is held and rested after, the presses still to come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct MenuPulses {
    queue: [u32; 4],
    queued: usize,
    button: u32,
    until: u64,
    rest_until: u64,
}

const MENU_PRESS_US: u64 = 70_000;
const MENU_REST_US: u64 = 40_000;

/// M-K3: adds `presses` (pad buttons, in order; past four waiting, dropped)
/// and gives the button held at `now` (0: none). Pure.
fn menu_pulse_step(p: &mut MenuPulses, presses: &[u32], now: u64) -> u32 {
    for &press in presses {
        if p.queued < p.queue.len() {
            p.queue[p.queued] = press;
            p.queued += 1;
        }
    }
    if p.button != 0 && now < p.until {
        return p.button;
    }
    if p.button != 0 {
        p.button = 0;
        p.rest_until = now + MENU_REST_US;
    }
    if p.queued == 0 || now < p.rest_until {
        return 0;
    }
    p.button = p.queue[0];
    p.queue.copy_within(1.., 0);
    p.queued -= 1;
    p.until = now + MENU_PRESS_US;
    p.button
}

/// M-K3: the pad's presses from the mouse's buttons going down (`went`, as
/// in [`buttons_held`]) and the wheel's notches (+ up): left A, right B,
/// Mouse4 LB, Mouse5 RB, the wheel the D-pad's up and down. Pure.
fn menu_presses(went: u32, notches: i32) -> Vec<u32> {
    let mut out: Vec<u32> = [(1 << 1, A), (1 << 2, B), (1 << 5, LEFT_SHOULDER), (1 << 6, RIGHT_SHOULDER)]
        .into_iter()
        .filter(|&(bit, _)| went & bit != 0)
        .map(|(_, button)| button)
        .collect();
    let way = if notches > 0 { UP } else { DOWN };
    out.extend(std::iter::repeat(way).take(notches.unsigned_abs().min(3) as usize));
    out
}

static MENU_PULSES: Mutex<MenuPulses> = Mutex::new(MenuPulses { queue: [0; 4], queued: 0, button: 0, until: 0, rest_until: 0 });
/// The mouse's buttons at the last poll in the title's menus.
static MENU_HELD: AtomicU32 = AtomicU32::new(0);

/// M-K3: one poll's press of the mouse in the title's menus and map (only
/// while the title's own menu holds the mouse back, the window in front).
/// Idea from Kelvaroq (GPL-3) `mouse/menus.rs`, reimplemented: memory read
/// only (`mousehook::menu_or_paused_cause`), no hook in the title.
fn menu_mouse(in_title_menu: bool) -> u32 {
    if !in_title_menu {
        MENU_HELD.store(0, Ordering::Relaxed);
        MENU_WHEEL.store(0, Ordering::Relaxed);
        *lock(&MENU_PULSES) = MenuPulses::default();
        return 0;
    }
    let held = buttons_held();
    let went = held & !MENU_HELD.swap(held, Ordering::Relaxed);
    let delta = MENU_WHEEL.load(Ordering::Relaxed);
    let notches = delta / 120;
    MENU_WHEEL.fetch_sub(notches * 120, Ordering::Relaxed);
    menu_pulse_step(&mut lock(&MENU_PULSES), &menu_presses(went, notches), now_us())
}

/// One poll's stand-in pad from the keys and the mouse; also takes the mouse
/// or lets it go for what is on the screen.
pub(super) fn pad(keys: &[KeyState]) -> PadState {
    let ignored = live::ignore_with_pad() && super::host_pad_connected();
    let title_menu = mousehook::menu_or_paused_cause();
    let blocked = capture_blocker(
        USER_WANTS.load(Ordering::Relaxed),
        focused(),
        crate::settings::is_open(),
        crate::mods_janela::takes_input(),
        ignored,
        larp_gpu::splash::holds_input(),
        title_menu,
    );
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
    larp_game::prompts::set_seat(seat_code(seat));
    if ignored {
        AIMING.store(false, Ordering::Relaxed);
        return PadState::default();
    }
    let in_title_menu = blocked.is_some() && blocked == title_menu && USER_WANTS.load(Ordering::Relaxed);
    let pulse = menu_mouse(in_title_menu);
    let b = bindings();
    let (m, held) = mouse_pad(seat, b);
    let wheel_key = wheel_poll(&mut lock(&WHEEL_PRESS), &WHEEL_DELTA, mouse_captured(), now_us());
    let k = if held != 0 || wheel_key != 0 {
        let all: Vec<KeyState> = keys.iter().copied().chain(mouse_keys(held, wheel_key)).collect();
        stand_in_pad(&all, seat)
    } else {
        stand_in_pad(keys, seat)
    };
    AIMING.store(seat == VehicleSeat::None && m.left_trigger.max(k.left_trigger) > 0.0, Ordering::Relaxed);
    let further = |a: f32, b: f32| if b.abs() > a.abs() { b } else { a };
    let (mut left_x, mut left_y) = (k.left_x, k.left_y);
    // M-K4: the left Alt walks slowly on foot, unless the file gives it a use.
    let alt = keys.iter().any(|key| key.virtual_key == 0xA4) && !alt_bound(b, seat);
    let slow = walk_slow_now(alt, live::walk_toggle(), &mut lock(&WALK));
    if seat == VehicleSeat::None {
        (left_x, left_y) = walk_slowly(left_x, left_y, slow);
    }
    // M-K4: A and D through a ramp while driving (the menu's choice).
    {
        let mut steer = lock(&STEER);
        let now = now_us();
        if seat == VehicleSeat::Driver && live::steer_ramp() {
            let elapsed = now.saturating_sub(steer.1).min(STEER_RAMP_US);
            left_x = steer_ramp(steer.0, left_x, elapsed);
        }
        *steer = (left_x, now);
    }
    // FAVELA (20/12): running by itself on foot (the menu's choice), not while walking slowly or in the title's menus.
    let buttons = if seat == VehicleSeat::None && live::auto_sprint() && !slow && !in_title_menu {
        sprint_by_itself(k.buttons | m.buttons, (left_x, left_y), m.left_trigger.max(k.left_trigger))
    } else {
        k.buttons | m.buttons
    };
    PadState {
        buttons: buttons | pulse,
        left_trigger: further(k.left_trigger, m.left_trigger),
        right_trigger: further(k.right_trigger, m.right_trigger),
        left_x,
        left_y,
        right_x: further(k.right_x, m.right_x),
        right_y: further(k.right_y, m.right_y),
    }
}

/// FAVELA (20/12): the run button held while the keyboard moves the player,
/// and let go while its own key is down (it walks then). Not while aiming,
/// nor with the right stick's click: the two together are the title's focus,
/// which stays the player's own press. Pure.
fn sprint_by_itself(buttons: u32, (x, y): (f32, f32), aim: f32) -> u32 {
    if x.hypot(y) < 0.9 || aim > 0.0 || buttons & RIGHT_STICK != 0 {
        return buttons;
    }
    buttons ^ LEFT_STICK
}

/// Whether the file binds the left Alt (or plain Alt) to anything: then it
/// does what the file says, not the slow walk.
fn alt_bound(b: &Bindings, seat: VehicleSeat) -> bool {
    let of_seat = own_table(b, seat).into_iter().flatten().flat_map(|(_, keys)| keys.iter().copied());
    b.buttons.iter().map(|&(vk, _)| vk).chain(b.axes.iter().flatten().copied()).chain(of_seat).any(|vk| same_key(vk, 0xA4))
}

/// The seat as the prompts' tables number it (`larp_game::prompts::set_seat`).
fn seat_code(seat: VehicleSeat) -> u8 {
    match seat {
        VehicleSeat::None => larp_game::prompts::SEAT_ON_FOOT,
        VehicleSeat::Driver => larp_game::prompts::SEAT_DRIVER,
        VehicleSeat::AircraftPilot => larp_game::prompts::SEAT_PILOT,
        VehicleSeat::Passenger => larp_game::prompts::SEAT_PASSENGER,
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
        let b = parse(DEFAULT_BINDINGS).0;
        assert!(b.buttons.contains(&(0x20, A)));
        assert!(b.buttons.contains(&(4, X)));
        assert!(b.buttons.contains(&(WHEEL_UP, LEFT)));
        assert_eq!(b.axes[5], vec![b'W']);
    }

    /// FAVELA (20/12): running by itself on foot.
    #[test]
    fn the_keyboard_runs_by_itself_and_the_run_key_walks() {
        let run = |buttons, stick, aim| sprint_by_itself(buttons, stick, aim);
        assert_eq!(run(0, (0.0, 1.0), 0.0), LEFT_STICK, "W runs");
        assert_eq!(run(LEFT_STICK, (0.0, 1.0), 0.0), 0, "W and Shift walk");
        assert_eq!(run(A, (1.0, 0.0), 0.0), A | LEFT_STICK, "the other buttons stay");
        assert_eq!(run(0, (0.0, 0.0), 0.0), 0, "standing");
        assert_eq!(run(LEFT_STICK, (0.0, 0.0), 0.0), LEFT_STICK, "Shift standing is as it was");
        assert_eq!(run(0, (0.0, 1.0), 1.0), 0, "aiming");
        assert_eq!(run(RIGHT_STICK, (0.0, 1.0), 0.0), RIGHT_STICK, "looking back is no focus");
        assert_eq!(run(LEFT_STICK | RIGHT_STICK, (0.0, 1.0), 0.0), LEFT_STICK | RIGHT_STICK, "CapsLock is the focus still");
    }

    /// FAVELA (20/12): a trigger half way from a key, on foot alone; the whole one wins.
    #[test]
    fn a_key_can_hold_a_trigger_half_way() {
        let b = parse("RTHalf = R\nLTHalf = Mouse5\nRT = Mouse1").0;
        let on = |vks: &[u8]| stand_in_pad_with(&held(vks), VehicleSeat::None, &b, false, true);
        assert_eq!(on(&[b'R']).right_trigger, 0.5);
        assert_eq!(on(&[6]).left_trigger, 0.5);
        assert_eq!(on(&[b'R', 1]).right_trigger, 1.0);
        assert_eq!(on(&[]).right_trigger, 0.0);
        let only = stand_in_pad_with(&held(&[b'R']), VehicleSeat::None, &b, true, true);
        assert_eq!(only.right_trigger, 0.5, "LARP_BINDINGS_ONLY too");
        let car = stand_in_pad_with(&held(&[b'R']), VehicleSeat::Driver, &b, false, true);
        assert_eq!(car.right_trigger, 0.0, "not driving");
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
        parse(DEFAULT_BINDINGS).0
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
        let mine = parse("LT = Z\nRT = 0x45\n").0;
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
        let mine = parse("A = Mouse1\n").0;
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

/// The F10 input plan's tests for this file (P1, 16/12).
#[cfg(test)]
mod p1_tests {
    use super::*;

    fn at(scan_code: u32, virtual_key: u8) -> KeyState {
        KeyState { scan_code, virtual_key, ..Default::default() }
    }

    fn vk(virtual_key: u8) -> KeyState {
        KeyState { virtual_key, ..Default::default() }
    }

    #[test]
    fn janelinha_solta_o_mouse() {
        assert_eq!(capture_blocker(true, true, false, true, false, false, None), Some("small window of mods"));
        assert_eq!(capture_blocker(true, true, true, true, false, false, None), Some("settings"));
        assert_eq!(capture_blocker(true, true, false, false, false, false, None), None);
        assert_eq!(capture_blocker(true, true, false, false, true, false, None), Some("pad connected, mouse and keyboard ignored"));
        assert_eq!(capture_blocker(false, true, false, true, false, false, None), Some("released by player"));
        assert_eq!(capture_blocker(true, true, false, false, false, false, Some("map")), Some("map"));
    }

    #[test]
    fn moveup_na_seta_anda_e_libera_dpad() {
        let mine = parse("MoveUp = Up\nA = Space\n").0;
        let pad = stand_in_pad_with(&[vk(VK_UP)], VehicleSeat::None, &mine, false, true);
        assert_eq!(pad.left_y, 1.0, "the arrow walks");
        assert_eq!(pad.buttons & UP, 0, "and is no longer the D-pad");
        // W is not MoveUp in this file: no walking from it.
        assert_eq!(stand_in_pad_with(&[at(0x11, b'W')], VehicleSeat::None, &mine, false, true).left_y, 0.0);
        // Driving, MoveUp is the throttle.
        let drive = stand_in_pad_with(&[vk(VK_UP)], VehicleSeat::Driver, &mine, false, true);
        assert_eq!((drive.right_trigger, drive.buttons & UP), (1.0, 0));
        // The defaults are as before: the arrow is the D-pad, W walks.
        let b = parse(DEFAULT_BINDINGS).0;
        assert_eq!(stand_in_pad_with(&[vk(VK_UP)], VehicleSeat::None, &b, false, true).buttons, UP);
        assert_eq!(stand_in_pad_with(&[at(0x11, b'W')], VehicleSeat::None, &b, false, true).left_y, 1.0);
    }

    #[test]
    fn esquema_de_piloto() {
        let b = parse(DEFAULT_BINDINGS).0;
        let fly = |keys: &[KeyState]| stand_in_pad_with(keys, VehicleSeat::AircraftPilot, &b, false, true);
        let w = fly(&[at(0x11, b'W')]);
        assert_eq!((w.right_trigger, w.left_y), (1.0, 0.0), "W: the throttle, not the nose");
        assert_eq!(fly(&[at(0x1F, b'S')]).left_trigger, 1.0);
        assert_eq!(fly(&[at(0x1E, b'A')]).buttons, X, "A: the rudder (X)");
        assert_eq!(fly(&[at(0x20, b'D')]).buttons, B, "D: the rudder (B)");
        assert_eq!(fly(&[vk(NUM8)]).left_y, 1.0, "Num8: the nose down");
        assert_eq!(fly(&[at(0x25, b'K')]).left_y, -1.0, "K: the nose up");
        assert_eq!(fly(&[vk(NUM4)]).left_x, -1.0, "Num4: roll left");
        assert_eq!(fly(&[at(0x26, b'L')]).left_x, 1.0);
        assert_eq!(fly(&[vk(0x20)]).buttons, RIGHT_SHOULDER, "Space: the weapon, not A");
        assert_eq!(fly(&[vk(0xA2)]).buttons, 0, "Ctrl pitches, no B");
        assert_eq!(fly(&[at(0x21, b'F')]).buttons, Y, "F: out");
        // The clicks are not the throttle flying.
        let lmb: Vec<KeyState> = mouse_keys(1 << 1, 0).collect();
        assert_eq!(fly(&lmb).right_trigger, 0.0);
    }

    #[test]
    fn azerty_so_por_posicao() {
        let b = parse(DEFAULT_BINDINGS).0;
        // AZERTY: the key on the US Q's place prints A (virtual key 'A').
        let azerty_a = at(0x10, b'A');
        let pad = stand_in_pad_with(&[azerty_a], VehicleSeat::None, &b, false, true);
        assert_eq!(pad.left_x, 0.0, "not walking left");
        assert_eq!(pad.buttons, RIGHT_SHOULDER, "the US Q's place: cover");
        // The key on the US A's place (printed Q) walks left, and is no cover.
        let azerty_q = at(0x1E, b'Q');
        let pad = stand_in_pad_with(&[azerty_q], VehicleSeat::None, &b, false, true);
        assert_eq!((pad.left_x, pad.buttons), (-1.0, 0));
        // Driving: the A place steers, without the radio.
        let pad = stand_in_pad_with(&[azerty_q], VehicleSeat::Driver, &b, false, true);
        assert_eq!((pad.left_x, pad.buttons & LEFT), (-1.0, 0));
        assert_eq!(bound_only_pad(&[azerty_a], &b, false).left_x, 0.0);
    }

    #[test]
    fn bindings_linha_ruim_mantem_o_resto() {
        let (b, wrong) = parse("A = Space\nnonsense\nB = NotAKey\nMoveUp = W\nFoo = E\n");
        assert_eq!(wrong.len(), 3, "{wrong:?}");
        assert!(wrong[0].starts_with("line 2"));
        assert!(b.buttons.contains(&(0x20, A)));
        assert_eq!(b.axes[AXIS_MOVE_UP], vec![b'W']);
        assert!(!b.buttons.iter().any(|&(_, bit)| bit == B));
        assert!(parse(DEFAULT_BINDINGS).1.is_empty(), "the defaults are right");
    }

    #[test]
    fn bindings_aceita_f_numpad_lshift_cedilha() {
        let (b, wrong) = parse("A = F1, F11\nB = Numpad0, Num9\nX = LShift, RCtrl, RAlt\nY = ç, Ç, ABNT_C1\nLB = Minus, Comma, Home\n");
        assert!(wrong.is_empty(), "{wrong:?}");
        let keys: Vec<u8> = b.buttons.iter().map(|&(k, _)| k).collect();
        assert_eq!(keys, vec![0x70, 0x7A, 0x60, 0x69, 0xA0, 0xA3, 0xA5, 0xBA, 0xBA, 0xC1, 0xBD, 0xBC, 0x24]);
    }

    #[test]
    fn bindings_recusa_f6_f9_f10_f12() {
        for name in ["F6", "F9", "F10", "F12", "0x79"] {
            let (b, wrong) = parse(&format!("A = Space, {name}\nB = Ctrl\n"));
            assert_eq!(wrong.len(), 1, "{name}");
            assert!(!b.buttons.iter().any(|&(_, bit)| bit == A), "{name}: the whole line is left out");
            assert!(b.buttons.contains(&(0x11, B)));
        }
    }

    #[test]
    fn inclinacao_com_shift_direito() {
        let b = parse(DEFAULT_BINDINGS).0;
        let lean = |k: u8| stand_in_pad_with(&[vk(k)], VehicleSeat::Driver, &b, false, true).left_y;
        assert_eq!(lean(0xA1), 1.0, "right Shift leans forward");
        assert_eq!(lean(0xA3), -1.0, "right Ctrl leans back");
        assert_eq!(lean(0xA0), 1.0);
        // Bindings only: the file's LeanForward and LeanBack.
        let mine = parse("LeanForward = Shift\nLeanBack = Ctrl\n").0;
        assert_eq!(bound_only_pad(&[vk(0xA1)], &mine, true).left_y, 1.0);
        assert_eq!(bound_only_pad(&[vk(0xA2)], &mine, true).left_y, -1.0);
        assert_eq!(bound_only_pad(&[vk(0xA1)], &mine, false).left_y, 0.0, "on foot: no lean");
    }

    #[test]
    fn roda_invertida() {
        assert_eq!(wheel_turn(120, false), 120);
        assert_eq!(wheel_turn(120, true), -120);
        assert_eq!(wheel_turn(-240, true), 240);
    }

    #[test]
    fn sens_faixas_compativeis() {
        assert!((sens_from_env(1.0) - 0.0015).abs() < 1e-7);
        assert!((sens_from_env(0.0015) - 0.0015).abs() < 1e-7);
        assert!((sens_from_env(2.0) - 0.003).abs() < 1e-7);
        assert!((sens_from_env(0.003) - 0.003).abs() < 1e-7);
        assert!((super::super::mouse::legacy_sens(0.0015) - 1.0).abs() < 1e-4);
        assert!((super::super::mouse::legacy_sens(1.5) - 1.5).abs() < 1e-4);
    }

    #[test]
    fn tecla_sens_pelo_caractere_abnt2() {
        // ABNT2: 0xDB is the acute (a dead key), 0xDD prints [, 0xDC prints ].
        assert_eq!(sensitivity_step_of(0x8000_00B4), None, "the acute is no step");
        assert_eq!(sensitivity_step_of(u32::from('[')), Some(false));
        assert_eq!(sensitivity_step_of(u32::from(']')), Some(true));
        assert_eq!(sensitivity_step_of(u32::from('a')), None);
        assert_eq!(sensitivity_step_of(0), None);
    }

    #[test]
    fn sens_ignorada_com_f10_ou_janelinha() {
        assert!(own_keys_wanted(false, false));
        assert!(!own_keys_wanted(true, false));
        assert!(!own_keys_wanted(false, true));
    }

    #[test]
    fn pulsos_de_menu_clique_roda() {
        assert_eq!(menu_presses(1 << 1, 0), vec![A]);
        assert_eq!(menu_presses(1 << 2 | 1 << 5, 0), vec![B, LEFT_SHOULDER]);
        assert_eq!(menu_presses(1 << 6, -2), vec![RIGHT_SHOULDER, DOWN, DOWN]);
        assert_eq!(menu_presses(0, 9).len(), 3, "a fast spin is capped");
        let mut p = MenuPulses::default();
        assert_eq!(menu_pulse_step(&mut p, &[A, DOWN], 0), A);
        assert_eq!(menu_pulse_step(&mut p, &[], 69_000), A, "held 70 ms");
        assert_eq!(menu_pulse_step(&mut p, &[], 70_000), 0, "then let go");
        assert_eq!(menu_pulse_step(&mut p, &[], 100_000), 0, "a rest of 40 ms");
        assert_eq!(menu_pulse_step(&mut p, &[], 110_000), DOWN);
        assert_eq!(menu_pulse_step(&mut p, &[], 180_000), 0);
        assert_eq!(menu_pulse_step(&mut p, &[], 300_000), 0, "nothing left");
    }

    #[test]
    fn andar_devagar_limita_0_4() {
        assert_eq!(walk_slowly(0.0, 1.0, true), (0.0, WALK_SLOW));
        let (x, y) = walk_slowly(1.0, 1.0, true);
        assert!(((x * x + y * y).sqrt() - 0.4).abs() < 1e-6);
        assert_eq!(walk_slowly(0.0, 1.0, false), (0.0, 1.0));
        assert_eq!(walk_slowly(0.2, 0.1, true), (0.2, 0.1), "already slow");
        // Held, or toggled.
        let mut st = (false, false);
        assert!(walk_slow_now(true, false, &mut st));
        assert!(!walk_slow_now(false, false, &mut st));
        let mut st = (false, false);
        assert!(walk_slow_now(true, true, &mut st));
        assert!(walk_slow_now(true, true, &mut st), "held on: no new press");
        assert!(walk_slow_now(false, true, &mut st), "toggled stays");
        assert!(!walk_slow_now(true, true, &mut st), "a new press turns it off");
    }

    #[test]
    fn volante_em_rampa() {
        assert!((steer_ramp(0.0, 1.0, 75_000) - 0.5).abs() < 1e-6);
        assert_eq!(steer_ramp(0.5, 1.0, 150_000), 1.0);
        assert_eq!(steer_ramp(0.7, 0.0, 10), 0.0, "back to the middle at once");
        assert!((steer_ramp(0.7, -1.0, 30_000) + 0.2).abs() < 1e-6, "the other way starts from the middle");
    }

    #[test]
    fn tabela_do_motorista() {
        let b = parse(DEFAULT_BINDINGS).0;
        let [foot, driver, pilot, passenger] = seat_tables(&b);
        let keys = |t: &[(PadControl, Vec<u8>)], c: PadControl| t.iter().find(|(x, _)| *x == c).map(|(_, k)| k.clone());
        assert_eq!(keys(&driver, PadControl::RightTrigger), Some(vec![b'W']));
        assert_eq!(keys(&driver, PadControl::LeftTrigger), Some(vec![b'S']));
        assert_eq!(keys(&driver, PadControl::RightShoulder), Some(vec![1]), "the drive-by: the left click");
        assert_eq!(keys(&driver, PadControl::Left).map(|k| k[0]), Some(b'Q'), "Q: the radio");
        assert_eq!(keys(&foot, PadControl::RightTrigger), Some(vec![1]));
        assert_eq!(keys(&pilot, PadControl::X), Some(vec![b'A']));
        assert_eq!(foot, passenger);
    }

    #[test]
    fn o_arquivo_do_lancador_vale_quando_existe_e_ate_la_o_do_pacote() {
        let (named, package) = (std::path::PathBuf::from("a/bindings.ini"), std::path::PathBuf::from("b/bindings.ini"));
        let of = |there: bool, pack: Option<&std::path::PathBuf>| bindings_file_of(Some(named.clone()), &|_| there, || pack.cloned());
        assert_eq!(of(true, Some(&package)), Some(named.clone()));
        assert_eq!(of(false, Some(&package)), Some(package.clone()), "keys written by hand there go on");
        assert_eq!(of(false, None), Some(named.clone()), "none yet: watched");
        assert_eq!(bindings_file_of(None, &|_| true, || Some(package.clone())), Some(package));
    }

    #[test]
    fn o_bindings_ini_do_pacote_e_o_padrao() {
        let (package, wrong) = parse(include_str!("../../../../../scripts/package/bindings.ini"));
        assert!(wrong.is_empty(), "{wrong:?}");
        let defaults = parse(DEFAULT_BINDINGS).0;
        assert_eq!(package.buttons, defaults.buttons);
        assert_eq!(package.axes, defaults.axes);
    }

    /// 19/12: `[car]` changes the controls it names in the driver's seat
    /// alone; a key it takes presses nothing else there.
    #[test]
    fn secao_do_carro_troca_so_o_citado() {
        let (b, wrong) = parse("[foot]\nA = Space\nRT = Mouse1\nLT = Mouse2\nRB = Q\nY = F\nMenu = Esc\n[car]\nLS = H\nRT = Mouse1\nA = none\n");
        assert!(wrong.is_empty(), "{wrong:?}");
        let drive = |keys: &[KeyState]| stand_in_pad_with(keys, VehicleSeat::Driver, &b, false, false);
        assert_eq!(drive(&[at(0x23, b'H')]).buttons, LEFT_STICK, "H: the horn");
        assert_eq!(drive(&[at(0x12, b'E')]).buttons, 0, "E is the horn no more");
        assert_eq!(drive(&[vk(0x20)]).buttons, 0, "no handbrake key");
        let click = drive(&[vk(1)]);
        assert_eq!((click.right_trigger, click.buttons), (1.0, 0), "the click: the throttle, not RB");
        assert_eq!(drive(&[at(0x11, b'W')]).right_trigger, 0.0, "W gave it up");
        assert_eq!(drive(&[at(0x1F, b'S')]).left_trigger, 1.0, "the brake as it was");
        assert_eq!(drive(&[at(0x1E, b'A')]).left_x, -1.0);
        assert_eq!(drive(&[vk(0xA1)]).left_y, 1.0, "either Shift leans");
        assert_eq!(drive(&[vk(2)]).buttons, LEFT_SHOULDER);
        assert_eq!(drive(&[at(0x10, b'Q')]).buttons, LEFT, "the radio");
        assert_eq!(drive(&[at(0x21, b'F')]).buttons, Y, "out of the car");
        // On foot none of it.
        let walk = stand_in_pad_with(&[vk(0x20)], VehicleSeat::None, &b, false, true);
        assert_eq!(walk.buttons, A);
        assert_eq!(mouse_triggers(&b, VehicleSeat::Driver), (false, false));
        assert_eq!(mouse_triggers(&b, VehicleSeat::None), (true, true));
        // The driver's prompts name the section's keys.
        let [_, driver, _, _] = seat_tables(&b);
        assert_eq!(driver.iter().find(|(c, _)| *c == PadControl::LeftStick).map(|(_, k)| k.clone()), Some(vec![b'H']));
    }

    /// 19/12: `[aircraft]` alone: on foot the defaults stay.
    #[test]
    fn secao_da_aeronave() {
        let (b, wrong) = parse("[aircraft]\nX = Left\nB = Right\nRB = Ctrl\n");
        assert!(wrong.is_empty(), "{wrong:?}");
        assert!(!b.whole && b.car.is_none());
        let fly = |keys: &[KeyState]| stand_in_pad_with(keys, VehicleSeat::AircraftPilot, &b, false, false);
        assert_eq!(fly(&[vk(VK_LEFT)]).buttons, X, "the rudder on the arrow");
        assert_eq!(fly(&[at(0x1E, b'A')]).buttons, 0);
        let ctrl = fly(&[vk(0xA2)]);
        assert_eq!((ctrl.buttons, ctrl.left_y), (RIGHT_SHOULDER, 0.0), "Ctrl fires, and lifts the nose no more");
        assert_eq!(fly(&[vk(NUM5)]).left_y, -1.0);
        assert_eq!(fly(&[at(0x11, b'W')]).right_trigger, 1.0);
        assert_eq!(stand_in_pad_with(&[vk(0x20)], VehicleSeat::None, &b, false, true).buttons, A);
    }

    /// 19/12: `[foot]` is the whole scheme on foot.
    #[test]
    fn secao_a_pe_e_o_mapa_completo() {
        let (b, wrong) = parse("[foot]\nA = Space\nRT = G\nLT = Mouse2\nMoveDown = none\n");
        assert!(wrong.is_empty() && b.whole, "{wrong:?}");
        let walk = |keys: &[KeyState]| stand_in_pad_with(keys, VehicleSeat::None, &b, false, true);
        assert_eq!(walk(&[vk(0xA0)]).buttons, 0, "Shift: nothing of the table's");
        assert_eq!(walk(&[vk(VK_ESCAPE)]).buttons, MENU, "the pause is never lost");
        assert_eq!(walk(&[at(0x22, b'G')]).right_trigger, 1.0);
        assert_eq!(walk(&[at(0x11, b'W')]).left_y, 1.0, "not named: W");
        assert_eq!(walk(&[at(0x1F, b'S')]).left_y, 0.0, "none: no key");
        assert_eq!(mouse_triggers(&b, VehicleSeat::None), (false, true), "the click fires no more, it still aims");
    }

    /// 19/12, `[pad]`: a pad's buttons changed over.
    #[test]
    fn controle_remapeado() {
        let (b, wrong) = parse("[pad]\nA = Circle\nB = Cross, RS\nRS = none\nLB = L2\n[foot]\nA = Space\n");
        assert!(wrong.is_empty(), "{wrong:?}");
        let pad = |buttons: u32, left_trigger: f32| remap(PadState { buttons, left_trigger, left_x: 0.5, ..Default::default() }, &b.pad);
        assert_eq!(pad(A, 0.0).buttons, B);
        assert_eq!(pad(B, 0.0).buttons, A);
        assert_eq!(pad(RIGHT_STICK, 0.0).buttons, B);
        assert_eq!(pad(X | Y, 0.0).buttons, X | Y, "the others as they are");
        assert_eq!(pad(super::super::chord::GUIDE, 0.0).buttons, super::super::chord::GUIDE);
        let trigger = pad(0, 0.8);
        assert_eq!((trigger.buttons, trigger.left_trigger, trigger.left_x), (LEFT_SHOULDER, 0.0, 0.5), "L2: LB, and no more LT");
        assert_eq!(pad(LEFT_SHOULDER, 0.0).buttons, 0, "LB is pressed by L2 alone");
        let same = PadState { buttons: A, right_trigger: 0.3, ..Default::default() };
        assert_eq!(remap(same, &PadMap::default()), same);
        assert_eq!(parse("[pad]\nMoveUp = A\nA = Space\n").1.len(), 2, "no stick's way, no key");
    }

    /// 22/12: the back buttons press what the file says, and nothing without
    /// a line; the sticks changed over.
    #[test]
    fn palhetas_e_analogicos() {
        let (b, wrong) = parse("[pad]\nA = A, LP1\nRT = RP2\nSticks = swapped\n");
        assert!(wrong.is_empty(), "{wrong:?}");
        let sticks = PadState { left_x: 0.1, left_y: 0.2, right_x: 0.3, right_y: 0.4, ..Default::default() };
        let out = |buttons: u32| super::super::for_title(remap(PadState { buttons, ..sticks }, &b.pad));
        assert_eq!(out(PADDLE_L1).buttons, A);
        assert_eq!(out(A).buttons, A, "the button itself too");
        assert_eq!(out(PADDLE_R1 | PADDLE_L2).buttons, 0, "without a line: nothing, and no bit of theirs is given");
        assert_eq!(out(PADDLE_R2).right_trigger, 1.0);
        let s = out(0);
        assert_eq!((s.left_x, s.left_y, s.right_x, s.right_y), (0.3, 0.4, 0.1, 0.2));
        assert_eq!(super::super::for_title(PadState { buttons: super::super::PADDLES | B, ..Default::default() }).buttons, B);
        assert_eq!(parse("[pad]\nSticks = left\nLP1 = A\nBoat.A = B\n").1.len(), 3, "no such value, no control, no seat");
    }

    /// 22/12: `Car.` and `Aircraft.`: over `[pad]`, in that seat alone; what
    /// is held when the seat changes goes on as it was until let go.
    #[test]
    fn controle_por_situacao() {
        let (b, wrong) = parse("[pad]\nX = Y\nY = X\nCar.A = RB\nCar.RB = A\nCar.Sticks = swapped\nAircraft.LT = RT\nAircraft.RT = LT\n");
        assert!(wrong.is_empty(), "{wrong:?}");
        let press = |buttons: u32| PadState { buttons, left_x: 0.5, ..Default::default() };
        let at = |seat: VehicleSeat, pad: PadState| SeatHeld { seat, ..SeatHeld::NEW }.step(pad, &b, seat);
        assert_eq!(at(VehicleSeat::None, press(A)).buttons, A);
        assert_eq!(at(VehicleSeat::Driver, press(A)).buttons, RIGHT_SHOULDER);
        assert_eq!(at(VehicleSeat::Driver, press(X)).buttons, Y, "not named in the car: as [pad]");
        assert_eq!(at(VehicleSeat::Driver, press(0)).right_x, 0.5);
        assert_eq!(at(VehicleSeat::Passenger, press(A)).buttons, A);
        let climb = at(VehicleSeat::AircraftPilot, PadState { right_trigger: 0.4, ..Default::default() });
        assert_eq!((climb.left_trigger, climb.right_trigger, climb.right_x), (0.4, 0.0, 0.0), "half a pull is half a pull");
        // Into the car with A down: still A, and the button pressed after it by the car's map.
        let mut held = SeatHeld::NEW;
        assert_eq!(held.step(press(A), &b, VehicleSeat::None).buttons, A);
        assert_eq!(held.step(press(A), &b, VehicleSeat::Driver).buttons, A);
        assert_eq!(held.step(press(A | RIGHT_SHOULDER), &b, VehicleSeat::Driver).buttons, A, "RB is A in the car");
        assert_eq!(held.step(press(0), &b, VehicleSeat::Driver).buttons, 0);
        assert_eq!(held.step(press(A), &b, VehicleSeat::Driver).buttons, RIGHT_SHOULDER);
        // A button a seat's line takes presses nothing of [pad]'s there.
        let (b, _) = parse("[pad]\nA = LB\nCar.B = LB\n");
        let pad = SeatHeld { seat: VehicleSeat::Driver, ..SeatHeld::NEW }.step(press(LEFT_SHOULDER), &b, VehicleSeat::Driver);
        assert_eq!(pad.buttons, B);
        // The seats' lines alone leave the keys on foot at their defaults.
        assert!(!parse("[pad]\nCar.A = B\n").0.buttons.is_empty());
    }

    #[test]
    fn ponteiro_em_fracoes() {
        assert_eq!(fraction_in(960, 540, 1920, 1080), Some((0.5, 0.5)));
        assert_eq!(fraction_in(0, 0, 0, 1080), None);
        assert_eq!(fraction_in(-10, 0, 100, 100), Some((-0.1, 0.0)));
    }
}
