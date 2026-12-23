//! `gameinput.dll`: input devices from the host. Gamepads (host slots 0-3)
//! come from SDL3 when its DLL is there and starts (`sdl`: XInput's pads
//! and the DualShock 4 and DualSense too), else from XInput (`host`);
//! while none is connected, the keyboard drives one
//! stand-in gamepad (`FALLBACK_BUTTONS`). The keyboard is a device of its own
//! too. A poll thread turns host state into readings (a new one per change)
//! and runs device callbacks on connect and disconnect. `LARP_INPUT_SCRIPT`
//! plays a script of presses on host slot 0 (`script`).
#![allow(non_snake_case)]
// Title code calls these through the objects, passing pointers the real API
// would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::xasync::{E_INVALIDARG, E_NOTIMPL};
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleExport, HleModule};

pub mod autostart;
pub mod chord;
pub mod hold;
mod device;
mod drop_pause;
pub mod pad_feel;
pub mod haptics;
pub mod mnk;
pub mod mouse;
pub mod playstation;
mod script;
pub mod sdl;
mod stats;
mod taps;

/// What the player used last: the button pictures follow it
/// (`larp_game::prompts::hook`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Used {
    Nothing,
    PlayStation,
    /// Any other pad: one XInput lists, or one SDL lists that is no
    /// PlayStation pad (`device::sdl_playstation`).
    Pad,
    /// The keyboard or a mouse button, where they press the title's pad.
    Keys,
}

impl Used {
    const ALL: [Self; 4] = [Self::Nothing, Self::PlayStation, Self::Pad, Self::Keys];
}

static USED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(Used::Nothing as u8);

pub fn last_used() -> Used {
    Used::ALL[usize::from(USED.load(Ordering::Relaxed)).min(Used::ALL.len() - 1)]
}

fn note_used(device: Used) {
    if USED.swap(device as u8, Ordering::Relaxed) != device as u8 {
        tracing::info!(?device, "input: the player uses another device now");
    }
}

/// FAVELA (12/12): a host pad (not the keyboard's stand-in) was connected
/// at the last poll, and the host's pads have been listed at least once.
static HOST_PAD_CONNECTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HOST_PADS_LISTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a host pad (XInput, SDL or native HID) was connected at the last
/// poll.
pub fn host_pad_connected() -> bool {
    HOST_PAD_CONNECTED.load(Ordering::Relaxed)
}

/// The device whose pictures the prompts show before anything is used:
/// the PlayStation pad when one is connected (`playstation`: found by the
/// caller with [`playstation_pad_present`], too slow to ask every frame),
/// another pad's (Xbox) when only that is, the keyboard's when no pad is.
/// `None` while the host's pads have not been listed yet
/// (`LARP_PROMPTS_START` then). A PlayStation pad SDL has open counts at
/// once (one more atomic read): the caller's HID look runs every 2 s, and
/// a DualSense SDL lists in between must not be shown as an Xbox pad for
/// the HUD's load. Three atomic reads.
///
/// The title loads the HUD's icon movie once, while its loading screen
/// is up, and the HUD's hints keep the pictures served then for the rest
/// of the run (12/12: hints in key caps for six hours of DualSense play);
/// so this guess, not the launcher's fixed start style, must be right.
pub fn device_at_start(playstation: bool) -> Option<Used> {
    device::at_start(
        playstation || sdl::playstation_listed(),
        host_pad_connected(),
        HOST_PADS_LISTED.load(Ordering::Relaxed),
    )
}

/// FAVELA (12/12): the mouse did something that may be the player's hand
/// on it (`mnk`): it picks the key caps unless the loading screen covers
/// the game, or it is motion alone while a host pad is connected
/// ([`device::mouse_picks_keys`]).
pub(crate) fn note_mouse_used(motion_only: bool) {
    if device::mouse_picks_keys(motion_only, larp_gpu::splash::holds_input(), host_pad_connected()) {
        note_used(Used::Keys);
    }
}

/// Which of a PlayStation pad and an XInput one the player uses, by what
/// each shows pressed at `now` (milliseconds) and when the PlayStation pad
/// last did: a remapper's XInput copy of it presses the same a little later
/// and is not another device.
fn pad_in_use(playstation: bool, xinput: bool, now: u64, playstation_last: &mut Option<u64>) -> Option<Used> {
    const COPY_LATE_MS: u64 = 500;
    if playstation {
        *playstation_last = Some(now);
        return Some(Used::PlayStation);
    }
    let copy = playstation_last.is_some_and(|last| now.saturating_sub(last) < COPY_LATE_MS);
    (xinput && !copy).then_some(Used::Pad)
}

/// Whether a PlayStation pad (DualSense, DualSense Edge, or DualShock 4) is connected over HID.
/// FAVELA: or one SDL lists (`sdl`: the DualSense over Bluetooth, too).
pub fn playstation_pad_present() -> bool {
    sdl::playstation_listed() || playstation::present()
}

/// Stops rumble and releases DualSense adaptive trigger resistance on all open
/// PlayStation pads before process exit (#875). FAVELA: those SDL owns too
/// (`sdl::stop_effects`). Whether there is one (worth a short wait).
pub fn stop_playstation_rumble() -> bool {
    #[cfg(windows)]
    {
        let sdl = sdl::stop_effects();
        playstation::stop_rumble() | sdl
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Installs the DualSense adaptive-trigger hook when `LARP_DS_TRIGGERS=1` is set.
pub fn install_dualsense_triggers() {
    playstation::install_hook();
}

/// The documented errors.
pub const DEVICE_DISCONNECTED: HRESULT = 0x838A_0001_u32 as i32;
pub const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;
pub const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;
pub const REFERENCE_TOO_OLD: HRESULT = 0x838A_0004_u32 as i32;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

/// Input kinds (bits) our devices have.
const KEYBOARD_KIND: u32 = 0x10;
const GAMEPAD_KIND: u32 = 0x4_0000;
/// Device status of a connected device: connected, input enabled.
const STATUS_CONNECTED: u32 = 0x3;
const ASYNC_ENUMERATION: u32 = 1;

/// Gamepad buttons; the title maps each bit to one of its pad buttons.
const MENU: u32 = 0x1;
const VIEW: u32 = 0x2;
const A: u32 = 0x4;
const B: u32 = 0x8;
const X: u32 = 0x10;
const Y: u32 = 0x20;
const UP: u32 = 0x40;
const DOWN: u32 = 0x80;
const LEFT: u32 = 0x100;
const RIGHT: u32 = 0x200;
const LEFT_SHOULDER: u32 = 0x400;
const RIGHT_SHOULDER: u32 = 0x800;
const LEFT_STICK: u32 = 0x1000;
const RIGHT_STICK: u32 = 0x2000;
/// FAVELA (22/12): the buttons at the back of a pad (the DualSense Edge's and
/// the Elite's), above the title's own bits: right and left, the first and the
/// second (the Edge's second are its two function buttons). They press what
/// `bindings.ini`'s `[pad]` says and nothing by themselves; [`for_title`]
/// takes them out.
const PADDLE_R1: u32 = 0x10_0000;
const PADDLE_L1: u32 = 0x20_0000;
const PADDLE_R2: u32 = 0x40_0000;
const PADDLE_L2: u32 = 0x80_0000;
const PADDLES: u32 = PADDLE_R1 | PADDLE_L1 | PADDLE_R2 | PADDLE_L2;

/// Devices: host pad slots, the keyboard's stand-in pad, the keyboard.
const PADS: usize = 4;
const FALLBACK: usize = PADS;
const KEYBOARD: usize = PADS + 1;
const DEVICES: usize = PADS + 2;

/// Readings kept per device for next/previous lookups.
const HISTORY: usize = 32;
const POLL: Duration = Duration::from_millis(8);

/// The keyboard's stand-in gamepad (virtual key, button); README lists it.
/// Sticks: W/A/S/D left, I/J/K/L right; triggers Z and C.
const FALLBACK_BUTTONS: [(u8, u32); 14] = [
    (0x1B, MENU), // Esc
    (0x09, VIEW), // Tab
    (0x0D, A),    // Enter
    (0x08, B),    // Backspace
    (b'X', X),
    (b'Y', Y),
    (0x26, UP), // arrows
    (0x28, DOWN),
    (0x25, LEFT),
    (0x27, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'E', RIGHT_SHOULDER),
    (b'F', LEFT_STICK),
    (b'H', RIGHT_STICK),
];

/// A gamepad reading: triggers 0 to 1, sticks -1 to 1 (up positive).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

impl PadState {
    /// Whether anything on the pad is pressed or held off its rest.
    fn pressed(&self) -> bool {
        self.buttons != 0
            || [self.left_trigger, self.right_trigger, self.left_x, self.left_y, self.right_x, self.right_y]
                .iter()
                .any(|v| v.abs() > 0.25)
    }
}

/// A pad of the host's (not the script, not the keyboard) has pressed
/// something since the start.
static HOST_PAD_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Per host slot: the times the host's state for it changed (its packet
/// number), since the last report.
static HOST_PACKETS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];
/// Per host slot: by how much its packet number rose, since the last
/// report (above [`HOST_PACKETS`]: the host's state changed more than once
/// between two polls).
static HOST_PACKET_STEPS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];

/// B26 (F10 input plan, 16/12): a host pad was used, by the player's hand
/// (`device::PadWatch`: a button newly down, a stick pushed out past its
/// learnt rest), not a stick that drifts past a quarter.
fn note_host_pad_used(slot: usize) {
    if !HOST_PAD_USED.swap(true, Ordering::Relaxed) {
        tracing::debug!(slot, "input: a host pad is in use, the keyboard no longer presses the pads");
    }
}

/// What a read of a host slot with a pad feeds besides its state, for
/// either host source: the counts of its packet number ([`HOST_PACKETS`],
/// [`HOST_PACKET_STEPS`]), a debug line per press and release, and
/// [`HOST_PAD_USED`].
#[derive(Default)]
struct Packets {
    /// The packet number last seen per slot.
    packet: [Option<u32>; PADS],
    /// Per slot, what was down when last read: XInput's button bits, and
    /// above them the two triggers past half way.
    down: [u32; PADS],
}

impl Packets {
    /// A read of `slot`: its packet number (a count of the host state's
    /// changes), what is down (in [`Packets::down`]'s layout), its state.
    fn read(&mut self, slot: usize, packet: u32, down: u32, used: bool) {
        let steps = self.packet[slot].map_or(0, |before| packet.wrapping_sub(before));
        if self.packet[slot] != Some(packet) {
            self.packet[slot] = Some(packet);
            HOST_PACKETS[slot].fetch_add(1, Ordering::Relaxed);
            HOST_PACKET_STEPS[slot].fetch_add(u64::from(steps), Ordering::Relaxed);
        }
        // A line per press and release, with the log's own time: beside
        // the kernel's time for the same event (`evtest` on the pad) it
        // gives the delay below this read.
        if down != self.down[slot] {
            tracing::debug!(
                "input edge: host slot {slot} buttons {:#06x} -> {:#06x}, triggers down (left, right) {:?} -> {:?}, \
                 packet number up {steps}",
                self.down[slot] & 0xffff,
                down & 0xffff,
                (self.down[slot] >> 16 & 1, self.down[slot] >> 17 & 1),
                (down >> 16 & 1, down >> 17 & 1),
            );
            self.down[slot] = down;
        }
        if used {
            note_host_pad_used(slot);
        }
    }

    /// `slot` was found empty: the next pad there starts a count of its own.
    fn gone(&mut self, slot: usize) {
        self.packet[slot] = None;
    }
}

/// One key held down: scan code (0xE0xx when extended), character, key.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyState {
    scan_code: u32,
    code_point: u32,
    virtual_key: u8,
    dead_key: bool,
}

const _: () = assert!(size_of::<KeyState>() == 12 && size_of::<PadState>() == 28);

/// The host's input.
trait Source: Send {
    /// The pad in host slot `slot`, `None` when the slot is empty.
    fn pad(&mut self, slot: usize) -> Option<PadState>;
    /// Keys held down; none while the title's window lacks focus.
    fn keys(&mut self) -> Vec<KeyState>;
    /// What sets a pad's motor speeds on the host (slot; low frequency,
    /// left; high frequency, right). Apart from the source: the host's call
    /// can block, and must not hold up the readings.
    fn rumbler(&self) -> Rumbler;
}

type Rumbler = Box<dyn FnMut(usize, u16, u16) + Send>;

fn fallback(keys: &[KeyState]) -> PadState {
    if mouse::mnk_enabled() {
        return mouse::mnk_pad(keys);
    }
    let on = |vk: u8| {
        if keys.iter().any(|k| k.virtual_key == vk) {
            1.0
        } else {
            0.0
        }
    };
    PadState {
        buttons: FALLBACK_BUTTONS
            .iter()
            .filter(|(vk, _)| on(*vk) != 0.0)
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: on(b'Z'),
        right_trigger: on(b'C'),
        left_x: on(b'D') - on(b'A'),
        left_y: on(b'W') - on(b'S'),
        right_x: on(b'L') - on(b'J'),
        right_y: on(b'I') - on(b'K'),
    }
}

/// A pad with the keyboard's stand-in state on top: its buttons added, and
/// a trigger or stick the keys drive taking the keys' value while held.
fn with_keys(pad: PadState, keys: &PadState) -> PadState {
    let or = |pad: f32, key: f32| if key != 0.0 { key } else { pad };
    PadState {
        buttons: pad.buttons | keys.buttons,
        left_trigger: or(pad.left_trigger, keys.left_trigger),
        right_trigger: or(pad.right_trigger, keys.right_trigger),
        left_x: or(pad.left_x, keys.left_x),
        left_y: or(pad.left_y, keys.left_y),
        right_x: or(pad.right_x, keys.right_x),
        right_y: or(pad.right_y, keys.right_y),
    }
}

/// The performance panel's key, F9 (`larp_gpu::overlay::perf`): each
/// press goes on to the next view (none, simple, detailed, full), which the
/// settings keep for the next start (`crate::settings::next_fps_view`). The
/// title is not given the key.
fn perf_key(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    const F9: u8 = 0x78;
    static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let held = keys.iter().any(|k| k.virtual_key == F9);
    if HELD.swap(held, Ordering::Relaxed) != held && held {
        crate::settings::next_fps_view();
    }
    keys.retain(|k| k.virtual_key != F9);
    keys
}

/// FAVELA (20/12): the key that marks a moment in the log (F11 unless the
/// menu says another), once a press. The title still gets the key: none of
/// its own is on it unless `bindings.ini` put one there.
fn mark_key(keys: &[KeyState]) {
    static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let held = crate::settings::mark_key_down(keys.iter().map(|k| k.virtual_key));
    if HELD.swap(held, Ordering::Relaxed) != held && held {
        crate::settings::mark_moment();
    }
}

/// Diagnostics: F7 captures the next frame with its targets
/// (`larp_gpu::capture::key`); F8, while the pass recorder is on
/// (`larp_gpu::passrec`), starts or stops its continuous recording. The
/// title is not given a key taken here.
#[cfg(feature = "diagnostics")]
fn record_keys(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    const KEYS: [u8; 2] = [0x76, 0x77];
    static HELD: [std::sync::atomic::AtomicBool; 2] = [const { std::sync::atomic::AtomicBool::new(false) }; 2];
    let taken = [true, larp_gpu::passrec::on()];
    for (i, key) in KEYS.into_iter().enumerate() {
        if !taken[i] {
            continue;
        }
        let held = keys.iter().any(|k| k.virtual_key == key);
        if HELD[i].swap(held, Ordering::Relaxed) != held && held {
            if i == 0 {
                larp_gpu::capture::key();
            } else {
                larp_gpu::passrec::key();
            }
        }
    }
    keys.retain(|k| !KEYS.iter().zip(taken).any(|(&key, taken)| taken && k.virtual_key == key));
    keys
}

/// The settings menu's share of a poll (`crate::settings`): the actions
/// held on the host's pads and keyboard. While the menu takes the input
/// the title gets pads at rest and no keys. The pads' chord that opens the
/// menu ([`chord`]) is served first: its buttons are held back while it is
/// made, from the title and from the menu's own buttons.
fn menu_input(mut pads: [Option<PadState>; PADS], keys: Vec<KeyState>) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    use crate::settings as menu;
    // Virtual keys: F10, the arrows, Enter, Escape, Tab, Page Up, Page Down, Delete, F12, Insert.
    const KEYS: [(u8, u32); 13] = [
        (0x2D, menu::PIN),
        (0x2E, menu::DEFAULT),
        (0x7B, menu::RESTART),
        (0x79, menu::TOGGLE),
        (0x26, menu::UP),
        (0x28, menu::DOWN),
        (0x25, menu::LEFT),
        (0x27, menu::RIGHT),
        (0x0D, menu::CONFIRM),
        (0x1B, menu::BACK),
        (0x09, menu::NEXT_PAGE),
        (0x21, menu::PREV_PAGE),
        (0x22, menu::NEXT_PAGE),
    ];
    const BUTTONS: [(u32, u32); 12] = [
        (LEFT_STICK, menu::SEARCH),
        (RIGHT_STICK, menu::PIN),
        (X, menu::DEFAULT),
        (Y, menu::RESTART),
        (UP, menu::UP),
        (DOWN, menu::DOWN),
        (LEFT, menu::LEFT),
        (RIGHT, menu::RIGHT),
        (A, menu::CONFIRM),
        (B, menu::BACK),
        (LEFT_SHOULDER, menu::PREV_PAGE),
        (RIGHT_SHOULDER, menu::NEXT_PAGE),
    ];
    // 22/12: what is held, for the drawing of the player's pad.
    if menu::my_pad_shown() {
        menu::my_pad_down(mnk::down_now(&pads, &keys));
    }
    let searching = menu::searching();
    let mut held = KEYS
        .iter()
        .filter(|&&(vk, _)| vk != 0x09 && keys.iter().any(|k| k.virtual_key == vk))
        .fold(0, |all, (_, action)| all | action)
        | keys_over_list(menu_keys(keys.iter().map(|k| k.virtual_key), searching), menu::text_capture());
    // The chord of the player's choosing (the menu's "Controle" tab; View +
    // Menu until another is chosen): made, it toggles the menu as F10 does.
    // Whether the menu is open is asked first: no lock of its is held here.
    if chord::filter(&mut pads, menu::is_open()) {
        held |= menu::TOGGLE;
    }
    let raw = chord::raw(&pads);
    for pad in pads.iter().flatten() {
        held |= BUTTONS.iter().filter(|(bit, _)| pad.buttons & bit != 0).fold(0, |all, (_, action)| all | action);
        // The left stick as a d-pad; the triggers, the groups of tabs (20/12).
        for (on, action) in [(pad.left_y > 0.5, menu::UP), (pad.left_y < -0.5, menu::DOWN), (pad.left_x < -0.5, menu::LEFT), (pad.left_x > 0.5, menu::RIGHT), (pad.left_trigger > 0.5, menu::PREV_GROUP), (pad.right_trigger > 0.5, menu::NEXT_GROUP)] {
            if on {
                held |= action;
            }
        }
    }
    let anything = !keys.is_empty() || pads.iter().flatten().any(PadState::pressed);
    if menu::input(held, anything, raw) {
        (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
    } else {
        (pads, keys)
    }
}

/// M-K7 (F10 input plan, 16/12; contract C6): the menu's actions of the keys
/// beyond its first ones: Tab the next tab and Shift+Tab the one before
/// (the left or right Shift: `keys()` leaves plain Shift out), Home and End
/// the first and last line, Backspace back, 1 to 9 a jump to that tab, F a
/// second key for the favourite; Ctrl+F the search (20/12), where Backspace
/// erases (`searching`). Pure.
fn menu_keys(down: impl Iterator<Item = u8>, searching: bool) -> u32 {
    use crate::settings as menu;
    let down: Vec<u8> = down.collect();
    let shift = down.iter().any(|&vk| matches!(vk, 0xA0 | 0xA1));
    let ctrl = down.iter().any(|&vk| matches!(vk, 0x11 | 0xA2 | 0xA3));
    down.iter().fold(0, |all, &vk| {
        all | match vk {
            0x09 if shift => menu::PREV_PAGE,
            0x09 => menu::NEXT_PAGE,
            0x24 => menu::FIRST,
            0x23 => menu::LAST,
            0x08 if searching => menu::ERASE,
            0x08 => menu::BACK,
            b'F' if ctrl => menu::SEARCH,
            b'F' => menu::PIN_ALT,
            b'1'..=b'9' if usize::from(vk - b'1') < menu::TAB_JUMPS => menu::TAB_JUMP_BASE << (vk - b'1'),
            _ => 0,
        }
    })
}

/// M-F4: over an open list of values the letter F and the numbers are typed
/// to jump in it, not the favourite's key nor a tab's (which closed the
/// list). Pure.
fn keys_over_list(acts: u32, list_open: bool) -> u32 {
    use crate::settings as menu;
    let typed = (0..menu::TAB_JUMPS).fold(menu::PIN_ALT, |all, n| all | menu::TAB_JUMP_BASE << n);
    if list_open { acts & !typed } else { acts }
}

/// B08: keys that go down while Alt or Windows is held stay away from the
/// game and our menus until let go; keys held before go on. With Windows
/// every key; with Alt the system's own (Enter, Tab, Escape, Space, the F
/// keys, Print Screen), so the left Alt can still walk slowly with W
/// (M-K4). Alt itself goes on: it presses the pad only if `bindings.ini`
/// names it.
#[derive(Default)]
struct AltSwallow {
    held: Vec<u8>,
    swallowed: Vec<u8>,
}

fn alt_filter_with(st: &mut AltSwallow, keys: Vec<KeyState>) -> Vec<KeyState> {
    let alt = keys.iter().any(|k| matches!(k.virtual_key, 0xA4 | 0xA5));
    let win = keys.iter().any(|k| matches!(k.virtual_key, 0x5B | 0x5C));
    let held: Vec<u8> = keys.iter().map(|k| k.virtual_key).collect();
    st.swallowed.retain(|vk| held.contains(vk));
    for &vk in &held {
        let modifier = matches!(vk, 0xA0..=0xA5 | 0x5B | 0x5C);
        let systems = matches!(vk, 0x0D | 0x09 | 0x1B | 0x20 | 0x2C | 0x70..=0x7B);
        if !modifier && !st.held.contains(&vk) && (win || (alt && systems)) && !st.swallowed.contains(&vk) {
            st.swallowed.push(vk);
        }
    }
    st.held = held;
    keys.into_iter().filter(|k| !st.swallowed.contains(&k.virtual_key)).collect()
}

fn alt_filter(keys: Vec<KeyState>) -> Vec<KeyState> {
    static STATE: Mutex<AltSwallow> = Mutex::new(AltSwallow { held: Vec::new(), swallowed: Vec::new() });
    alt_filter_with(&mut lock(&STATE), keys)
}

/// C3 (B01): the virtual keys our typed characters ride on (unassigned by
/// Windows), one after another so that each poll's are new to the window.
const TYPED_VK_FIRST: u8 = 0x88;
const TYPED_VKS: u8 = 8;

fn typed_vk(vk: u8) -> bool {
    (TYPED_VK_FIRST..TYPED_VK_FIRST + TYPED_VKS).contains(&vk)
}

/// C3: `chars` (typed into the small window, `lifecycle::typed_take`) as
/// keys with their code points, after `keys`; `next` the next of
/// [`TYPED_VKS`] to use. Pure.
fn with_typed(mut keys: Vec<KeyState>, chars: &[char], next: &mut u8) -> Vec<KeyState> {
    for &c in chars {
        keys.push(KeyState { virtual_key: TYPED_VK_FIRST + *next % TYPED_VKS, code_point: u32::from(c), ..Default::default() });
        *next = next.wrapping_add(1);
    }
    keys
}

/// C3: the characters typed while the small window takes the input, as
/// keys with a code point for its search (the host's keys carry none).
fn typed_keys((pads, keys): ([Option<PadState>; PADS], Vec<KeyState>)) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    static NEXT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    // (An open list of the F10 menu takes its own letters, `settings::input`.)
    if crate::settings::text_capture() {
        return (pads, keys);
    }
    let chars = super::lifecycle::typed_take();
    if chars.is_empty() || !crate::mods_janela::takes_input() {
        return (pads, keys);
    }
    let mut next = NEXT.load(Ordering::Relaxed);
    let keys = with_typed(keys, &chars, &mut next);
    NEXT.store(next, Ordering::Relaxed);
    (pads, keys)
}

/// B04: the stick's way for the small window, with a margin: the axis
/// further out, from 0.6 out, kept until back inside 0.35 (a stick at 0.5
/// no longer goes on and off). `held`, the way held before (one of the
/// window's `PAD_UP`... bits, or 0). Pure.
fn stick_way(held: u32, x: f32, y: f32) -> u32 {
    use crate::mods_janela as window;
    let along = |way: u32| match way {
        window::PAD_UP => y,
        window::PAD_DOWN => -y,
        window::PAD_LEFT => -x,
        window::PAD_RIGHT => x,
        _ => 0.0,
    };
    if held != 0 && along(held) > 0.35 {
        return held;
    }
    if x.abs().max(y.abs()) < 0.6 {
        return 0;
    }
    if y.abs() >= x.abs() {
        if y > 0.0 { window::PAD_UP } else { window::PAD_DOWN }
    } else if x > 0.0 {
        window::PAD_RIGHT
    } else {
        window::PAD_LEFT
    }
}

/// B02: what the small window held when it gave the input back (C2) is
/// kept from the title until let go: those keys, those pad buttons (its
/// `PAD_*` bits through `buttons`, the stick's ways too). Pure.
fn without_swallowed(
    pads: &mut [Option<PadState>; PADS],
    keys: Vec<KeyState>,
    swallowed_keys: &[u8],
    swallowed: u32,
    buttons: &[(u32, u32)],
) -> Vec<KeyState> {
    use crate::mods_janela as window;
    if swallowed != 0 {
        let bits = buttons.iter().filter(|(_, b)| swallowed & b != 0).fold(0, |all, (bit, _)| all | bit);
        for pad in pads.iter_mut().flatten() {
            pad.buttons &= !bits;
            if swallowed & (window::PAD_UP | window::PAD_DOWN) != 0 {
                pad.left_y = 0.0;
            }
            if swallowed & (window::PAD_LEFT | window::PAD_RIGHT) != 0 {
                pad.left_x = 0.0;
            }
        }
    }
    keys.into_iter().filter(|k| !swallowed_keys.contains(&k.virtual_key)).collect()
}

/// The small window of mods' share of a poll (`crate::mods_janela`), after
/// the menu's: while it takes the input the title gets pads at rest and no
/// keys; else it only takes its own key (or the pad's buttons that open it).
fn window_input((mut pads, keys): ([Option<PadState>; PADS], Vec<KeyState>)) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    use crate::mods_janela as window;
    // View/Select or Menu/Start held alone (the window's choice): held back
    // from the title while it may become the shortcut, a tap given on.
    let (alone, hold_ms) = window::pad_hold();
    let button = match alone {
        window::HOLD_VIEW => VIEW,
        window::HOLD_MENU => MENU,
        _ => 0,
    };
    let made = hold::filter(&mut pads, button, hold_ms);
    const BUTTONS: [(u32, u32); 9] = [
        (A, window::PAD_A),
        (B, window::PAD_B),
        (X, window::PAD_X),
        (UP, window::PAD_UP),
        (DOWN, window::PAD_DOWN),
        (LEFT, window::PAD_LEFT),
        (RIGHT, window::PAD_RIGHT),
        (RIGHT_SHOULDER, window::PAD_RB),
        (LEFT_SHOULDER, window::PAD_LB),
    ];
    let mut held = 0;
    static WAYS: Mutex<[u32; PADS]> = Mutex::new([0; PADS]);
    let mut ways = lock(&WAYS);
    for (slot, pad) in pads.iter().enumerate() {
        let Some(pad) = pad else {
            ways[slot] = 0;
            continue;
        };
        held |= BUTTONS.iter().filter(|(bit, _)| pad.buttons & bit != 0).fold(0, |all, (_, b)| all | b);
        // B04: the stick with a margin.
        ways[slot] = stick_way(ways[slot], pad.left_x, pad.left_y);
        held |= ways[slot];
    }
    drop(ways);
    if made {
        held |= window::PAD_HOLD;
    }
    let typed: Vec<(u8, u32)> = keys.iter().map(|k| (k.virtual_key, k.code_point)).collect();
    if window::input(&typed, held) {
        (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
    } else {
        // (A typed character's key is the window's alone.)
        let keys = keys.into_iter().filter(|k| !typed_vk(k.virtual_key)).collect();
        let keys = without_swallowed(&mut pads, keys, &window::swallowed_keys(), window::swallowed_buttons(), &BUTTONS);
        (pads, keys)
    }
}

/// C12: what the title gets of a pad: the PS/Guide button's bit (above the
/// title's own, `chord::GUIDE`) never reaches it, nor do the back buttons'
/// ([`PADDLES`]). Pure.
fn for_title(pad: PadState) -> PadState {
    PadState { buttons: pad.buttons & !(chord::GUIDE | PADDLES), ..pad }
}

/// While the layer makes the title's pipelines the title gets pads at
/// rest and no keys (`larp_gpu::pipeline::holding_input`): it stands at
/// its menu, and its world starts with a press made after the last
/// pipeline. The layer's own menu and keys are served before this.
fn held_at_menu((pads, keys): ([Option<PadState>; PADS], Vec<KeyState>)) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    if larp_gpu::pipeline::holding_input() {
        (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
    } else {
        (pads, keys)
    }
}

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
// SAFETY: function addresses only.
unsafe impl<const N: usize> Sync for Table<N> {}

/// The input object; one per hub.
#[repr(C)]
pub struct Object {
    vtable: &'static Table<22>,
    hub: *const Hub,
}

#[repr(C)]
pub struct Device {
    vtable: &'static Table<21>,
    hub: *const Hub,
    index: usize,
    info: DeviceInfo,
}

/// What a device says about itself. The title reads `id` (+0x20); the rest
/// follows the public layout and is zero where we have nothing to say.
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)] // read by title code
struct DeviceInfo {
    size: u32,
    vendor: u16,
    product: u16,
    revision: u16,
    interface: u8,
    collection: u8,
    usage: [u16; 2],
    versions: [u16; 8],
    id: [u8; 32],
    root_id: [u8; 32],
    family: i32,
    capabilities: u32,
    supported_input: u32,
    rumble_motors: u32,
    /// Counts and optional detail pointers.
    rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

fn kind(index: usize) -> u32 {
    if index == KEYBOARD {
        KEYBOARD_KIND
    } else {
        GAMEPAD_KIND
    }
}

impl Device {
    fn new(index: usize) -> Device {
        let mut id = [0; 32];
        id[..4].copy_from_slice(b"larp");
        id[31] = index as u8 + 1;
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: kind(index),
            // Low and high frequency.
            rumble_motors: if index < PADS {
                if playstation::enabled() { 0xF } else { 0x3 }
            } else {
                0
            },
            ..Default::default()
        };
        Device {
            vtable: &DEVICE,
            hub: std::ptr::null(),
            index,
            info,
        }
    }

    fn hub(&self) -> &'static Hub {
        // SAFETY: set by `Hub::new`; hubs are never freed.
        unsafe { &*self.hub }
    }
}

#[derive(PartialEq)]
enum Value {
    Pad(PadState),
    Keys(Vec<KeyState>),
}

#[repr(C)]
pub struct Reading {
    vtable: &'static Table<25>,
    refs: AtomicU32,
    device: *const Device,
    sequence: u64,
    timestamp: u64,
    value: Value,
}

impl Reading {
    fn kind(&self) -> u32 {
        match self.value {
            Value::Pad(_) => GAMEPAD_KIND,
            Value::Keys(_) => KEYBOARD_KIND,
        }
    }
}

/// A counted reference to a reading.
struct Ref(NonNull<Reading>);

impl Ref {
    fn new(reading: Reading) -> Ref {
        Ref(NonNull::from(Box::leak(Box::new(reading))))
    }

    /// Another reference, for the title.
    fn share(&self) -> *const Reading {
        reading_add_ref(self.0.as_ptr());
        self.0.as_ptr()
    }
}

impl Deref for Ref {
    type Target = Reading;
    fn deref(&self) -> &Reading {
        // SAFETY: we hold a reference, so it is alive.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        reading_release(self.0.as_ptr());
    }
}

type DeviceCallback = extern "system" fn(u64, *mut c_void, *const Device, u64, u32, u32);

#[derive(Clone, Copy)]
struct Registration {
    token: u64,
    /// One device's address, or 0 for any.
    device: usize,
    kind: u32,
    status: u32,
    context: usize,
    callback: DeviceCallback,
}

impl Registration {
    fn matches(&self, devices: &[Device; DEVICES], index: usize) -> bool {
        kind(index) & self.kind != 0
            && (self.device == 0 || self.device == &devices[index] as *const Device as usize)
    }

    fn event(&self, device: usize, timestamp: u64, current: u32, previous: u32) -> Event {
        Event {
            registration: *self,
            device,
            timestamp,
            current,
            previous,
        }
    }
}

struct Event {
    registration: Registration,
    device: usize,
    timestamp: u64,
    current: u32,
    previous: u32,
}

#[derive(Default)]
struct Slot {
    connected: bool,
    sequence: u64,
    history: VecDeque<Ref>,
}

struct State {
    /// The keyboard's presses kept for the title's reads of each pad and of
    /// the stand-in (`taps`, from larpcity/larp a5be5808).
    taps: [taps::Taps; FALLBACK + 1],
    slots: [Slot; DEVICES],
    callbacks: Vec<Registration>,
    /// Asynchronous enumerations, delivered by the next poll.
    pending: Vec<Event>,
    /// Device callbacks running now: token and thread.
    running: Vec<(u64, ThreadId)>,
    /// FAVELA: the keys down and the keyboard's stand-in pad at the last
    /// poll, so that only a key or a mouse button going down picks the key
    /// caps ([`device`]).
    keys_seen: device::KeyWatch,
    typed_seen: device::PadWatch,
    /// B26: the host pads as the start screen's press reads them: a drifting
    /// stick is no player.
    player_seen: [device::PadWatch; PADS],
    /// The keyboard's stand-in held back while the pad in use is gone
    /// (`drop_pause`, larpcity/larp #6582).
    drop_pause: drop_pause::DropPause,
}

pub struct Hub {
    object: Object,
    devices: [Device; DEVICES],
    /// Apart from the state: XInput can be slow, and the title reads
    /// readings every frame.
    source: Mutex<Box<dyn Source>>,
    /// Sets motor speeds on the host; taken by the rumble thread alone.
    rumbler: Mutex<Rumbler>,
    /// The motor levels the title asked for last on each pad and the rumble
    /// thread has not set yet: [`RUMBLE_SET`], the low motor's level << 16,
    /// the high's.
    rumble: [AtomicU64; PADS],
    state: Mutex<State>,
    /// A device callback returned.
    returned: Condvar,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: the back pointers are set before the hub is shared and never
// change; what changes sits behind the mutex or is atomic.
unsafe impl Send for Hub {}
// SAFETY: as above.
unsafe impl Sync for Hub {}

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Microseconds, the clock of every timestamp we hand out.
fn now() -> u64 {
    START.elapsed().as_micros() as u64
}

impl Hub {
    fn new(source: Box<dyn Source>) -> &'static Hub {
        let hub = Box::into_raw(Box::new(Hub {
            object: Object {
                vtable: &INPUT,
                hub: std::ptr::null(),
            },
            devices: std::array::from_fn(Device::new),
            rumbler: Mutex::new(source.rumbler()),
            rumble: [const { AtomicU64::new(0) }; PADS],
            source: Mutex::new(source),
            state: Mutex::new(State {
                taps: Default::default(),
                slots: Default::default(),
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
                keys_seen: device::KeyWatch::default(),
                typed_seen: device::PadWatch::default(),
                player_seen: Default::default(),
                drop_pause: drop_pause::DropPause::default(),
            }),
            returned: Condvar::new(),
        }));
        // SAFETY: just allocated and never freed; nothing else sees it yet.
        unsafe {
            (*hub).object.hub = hub;
            for device in &mut (*hub).devices {
                device.hub = hub;
            }
            &*hub
        }
    }

    /// A hub over the host's input, polled from now on.
    fn start(source: Box<dyn Source>) -> &'static Hub {
        let hub = Hub::new(source);
        larp_gpu::on_every_report(stats::report);
        larp_gpu::queue::on_present(stats::presented);
        hub.poll();
        std::thread::spawn(move || {
            larp_tracy::thread_name("gameinput: poll");
            super::placement::title_thread();
            loop {
                std::thread::sleep(POLL);
                hub.poll();
            }
        });
        std::thread::spawn(move || {
            larp_tracy::thread_name("gameinput: rumble");
            loop {
                std::thread::sleep(POLL);
                hub.rumble();
            }
        });
        hub
    }

    /// Sets on the host the motor levels the title asked for since the last
    /// time, the newest per pad.
    fn rumble(&self) {
        for (slot, wanted) in self.rumble.iter().enumerate() {
            let wanted = wanted.swap(0, Ordering::Relaxed);
            // (FAVELA 20/12: the player's benchmark shakes no pad.)
            if wanted & RUMBLE_SET != 0 && !crate::bench::product::locked() {
                (lock(&self.rumbler))(slot, (wanted >> 16) as u16, wanted as u16);
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Reads the host once; device callbacks run on the calling thread.
    fn poll(&self) {
        stats::poll_begins();
        let (pads, keys) = {
            let asked = Instant::now();
            let mut source = lock(&self.source);
            let wait = asked.elapsed();
            let mut pads: [_; PADS] = std::array::from_fn(|slot| source.pad(slot));
            // `LARP_TRAINER=1`: publish host pad buttons to Z-ROX's shared page and hold menu buttons while open.
            let all_buttons = pads.iter().flatten().fold(0u32, |b, p| b | p.buttons);
            let held_by_trainer = menu_share::exchange(all_buttons);
            if held_by_trainer != 0 {
                for pad in pads.iter_mut().flatten() {
                    pad.buttons &= !held_by_trainer;
                }
            }
            let typed = Instant::now();
            let keys = source.keys();
            stats::poll_host(wait, typed.elapsed());
            (pads, keys)
        };
        // B08: what goes down with Alt or Windows held is the system's, never
        // the game's nor our menus' (Alt+Enter, Alt+Tab).
        let keys = alt_filter(keys);
        // FAVELA (20/12): in the player's benchmark nobody is heard, before F9, F10 and the mods'
        // window ask: one pad, at rest, whatever is plugged in or taken out, and no key.
        let (pads, keys) = if crate::bench::product::locked() { nobody() } else { (pads, keys) };
        #[cfg(feature = "diagnostics")]
        let keys = record_keys(keys);
        // C4 (M-K2): the pointer for our menus, once a poll, before they ask.
        mnk::overlay_poll(crate::settings::is_open() || crate::mods_janela::takes_input());
        mark_key(&keys);
        crate::voz::leitor::tecla(keys.iter().map(|k| k.virtual_key));
        let (pads, keys) = held_at_menu(window_input(typed_keys(menu_input(pads, perf_key(keys)))));
        // Whether F10 or the pipeline hold owns input, asked before our lock:
        // the menu's state has a lock of its own (`drop_pause`).
        let blocked = crate::settings::is_open() || larp_gpu::pipeline::holding_input();
        let events = self.state().poll(&self.devices, pads, keys, blocked);
        stats::polled();
        self.deliver(events);
    }

    /// Runs callbacks, never under our lock: they call back into us. One
    /// unregistered since the event was taken does not run, and
    /// `UnregisterCallback` waits for one that runs.
    fn deliver(&self, events: Vec<Event>) {
        let me = std::thread::current().id();
        for e in events {
            let r = e.registration;
            {
                let mut state = self.state();
                if !state.callbacks.iter().any(|c| c.token == r.token) {
                    continue;
                }
                state.running.push((r.token, me));
            }
            (r.callback)(
                r.token,
                r.context as *mut c_void,
                &self.devices[e.device],
                e.timestamp,
                e.current,
                e.previous,
            );
            let mut state = self.state();
            if let Some(i) = state.running.iter().position(|&x| x == (r.token, me)) {
                state.running.swap_remove(i);
            }
            self.returned.notify_all();
        }
    }

    fn index(&self, device: *const Device) -> Option<usize> {
        self.devices.iter().position(|d| std::ptr::eq(d, device))
    }
}

impl State {
    fn poll(
        &mut self,
        devices: &[Device; DEVICES],
        pads: [Option<PadState>; PADS],
        keys: Vec<KeyState>,
        blocked: bool,
    ) -> Vec<Event> {
        let now = now();
        let mut events = std::mem::take(&mut self.pending);
        // FAVELA: in the launcher's preparation of the shaders (`larp_gpu::prep_only`) the title
        // hears nobody: the pads there are, at rest, and no key; only the start screen's press.
        let (pads, keys) = neutral_in_prep_only(larp_gpu::prep_only::on(), pads, keys);
        let any_pad = pads.iter().any(Option::is_some);
        HOST_PAD_CONNECTED.store(any_pad, Ordering::Relaxed);
        HOST_PADS_LISTED.store(true, Ordering::Relaxed);
        // Until a host pad has pressed something: with a pad in the user's
        // hands the keyboard is a keyboard.
        // With mouse and keyboard on (`mnk`) the keys and the mouse always
        // press the pad, a host pad or not.
        let keys_press_the_pad = mnk::enabled() || !HOST_PAD_USED.load(Ordering::Relaxed);
        let typed = if crate::bench::product::locked() {
            PadState::default()
        } else if mnk::enabled() {
            mnk::pad(&keys)
        } else if HOST_PAD_USED.load(Ordering::Relaxed) {
            PadState::default()
        } else {
            fallback(&keys)
        };
        // FAVELA: a key or a mouse button going down picks the key caps
        // (`device`); one held on does not, so that a stuck key cannot keep
        // them against the pad. Keys count where they press the pad.
        // Nor do the system's shortcuts (Alt+Tab, Win+G), though Tab presses
        // the stand-in pad: read on, so that a key held past them is no press.
        let key_down = self.keys_seen.pressed(keys.iter().map(|key| key.virtual_key));
        let typed_used = self.typed_seen.read(&typed).used;
        let shortcut = device::system_shortcut(keys.iter().map(|key| key.virtual_key));
        if !shortcut && ((key_down && keys_press_the_pad) || typed_used) {
            note_used(Used::Keys);
        }
        // `LARP_AUTO_START`: A at the start screen, for the player
        // (`autostart`); the player's own presses (pads, any key) are looked
        // at before it.
        // Keys that are no player at the start screen are left out: Windows,
        // Print Screen, and the media and volume keys (0xA6..=0xB7).
        let player_keys = keys.iter().any(|k| !matches!(k.virtual_key, 0x5B | 0x5C | 0x2C | 0xA6..=0xB7));
        let mut pads_used = false;
        for (watch, pad) in self.player_seen.iter_mut().zip(&pads) {
            match pad {
                Some(pad) => pads_used |= watch.read(pad).used,
                None => watch.forget(),
            }
        }
        let player = typed.pressed() || player_keys || pads_used;
        let focused = host::focused();
        let auto = autostart::buttons(player, focused || host::shown());
        // Every press of the keys reaches the title's reads of each pad,
        // through a hitch too (`taps`, larpcity/larp 7b047157, a5be5808):
        // while the keys press the pad and the window is in front; let go,
        // what was kept is dropped.
        let tapping = keys_press_the_pad && focused;
        // While the pad in use is gone, no stand-in: the title shows its own
        // "controller disconnected" screen (`drop_pause`, larpcity/larp #6582).
        let held_back = drop_pause::enabled()
            && self.drop_pause.poll(drop_pause::Seen {
                any_pad,
                last: last_used(),
                blocked,
            });
        let fallback = (!any_pad && !held_back).then(PadState::default);
        // (19/12: the pad's own buttons as `bindings.ini`'s `[pad]` has them; 22/12: in the seat
        // the player is in, and before the camera's look below, for the sticks changed over.)
        let seat = crate::mousehook::camera_seat();
        let mut slot = 0;
        let pads = pads.map(|pad| {
            slot += 1;
            mnk::remapped(slot - 1, pad, seat)
        });
        // FAVELA: the right stick turned the camera (the vehicle camera's auto-center, `auto`:
        // `crate::mechanics::autocenter`).
        let turned = |p: &PadState| p.right_x.abs() > 0.2 || p.right_y.abs() > 0.2;
        if turned(&typed) || pads.iter().flatten().any(turned) {
            crate::mechanics::autocenter::note_camera_turned();
        }
        for (slot, pad) in pads.into_iter().chain([fallback]).enumerate() {
            // The keyboard also presses every connected pad: hosts list
            // pads that press nothing (a keyboard's analog-joystick
            // interface, a virtual copy of a pad), and with one listed the
            // stand-in is gone, so a title waiting on "its" pad (at its
            // start screen) never heard the keyboard.
            let keys = self.taps[slot].poll(typed, tapping && pad.is_some(), now);
            // FAVELA (13/12): the previews' capture nudges the right stick a moment before each
            // option it photographs, to keep the title's idle camera away (`crate::preview_capture`).
            let nudge = crate::preview_capture::nudge();
            let keys = PadState { buttons: keys.buttons | auto, right_x: if nudge != 0.0 { nudge } else { keys.right_x }, ..keys };
            let pad = pad.map(|p| for_title(with_keys(pad_feel::shaped(p), &keys)));
            self.update(devices, slot, pad.map(Value::Pad), now, &mut events);
        }
        self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);
        events
    }

    /// Records a device's state: a reading when it changed, callbacks when
    /// the device came or went.
    fn update(
        &mut self,
        devices: &[Device; DEVICES],
        index: usize,
        value: Option<Value>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        let slot = &mut self.slots[index];
        let was = slot.connected;
        slot.connected = value.is_some();
        if let Some(value) = value
            && (!was || slot.history.back().is_none_or(|r| r.value != value))
        {
            slot.sequence += 1;
            if let Value::Pad(pad) = &value {
                stats::changed(index, slot.sequence, now, pad);
            }
            if slot.history.len() == HISTORY {
                slot.history.pop_front();
            }
            slot.history.push_back(Ref::new(Reading {
                vtable: &READING,
                refs: AtomicU32::new(1),
                device: &devices[index],
                sequence: slot.sequence,
                timestamp: now,
                value,
            }));
        }
        if was != slot.connected {
            tracing::debug!(device = index, connected = !was, "input device: connection changed");
            let (current, previous) = if was {
                (0, STATUS_CONNECTED)
            } else {
                (STATUS_CONNECTED, 0)
            };
            events.extend(
                self.callbacks
                    .iter()
                    .filter(|r| r.matches(devices, index) && r.status & STATUS_CONNECTED != 0)
                    .map(|r| r.event(index, now, current, previous)),
            );
        }
    }
}

/// FAVELA (20/12): what the title and our menus hear in the player's benchmark: one pad at rest
/// (the same for a PC with three pads and for one with none) and no key.
fn nobody() -> ([Option<PadState>; PADS], Vec<KeyState>) {
    (std::array::from_fn(|slot| (slot == 0).then(PadState::default)), Vec::new())
}

/// FAVELA: what the title hears in the launcher's preparation of the shaders (`prep_only`):
/// the pads connected, at rest, and no key; else what there is.
fn neutral_in_prep_only(
    prep_only: bool,
    pads: [Option<PadState>; PADS],
    keys: Vec<KeyState>,
) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    if prep_only { (pads.map(|p| p.map(|_| PadState::default())), Vec::new()) } else { (pads, keys) }
}

/// The host's input: pads from SDL when it starts, else from XInput; the
/// keyboard either way.
/// (FAVELA, 20/12: or from Windows alone, as the player chose: `pad_source = native`.)
fn host() -> Box<dyn Source> {
    if pad_feel::native_source() {
        tracing::info!(target: "larp_gpu::host", "host pads: from Windows (XInput and the PlayStation pads' own reports), as pad_source says");
        return Box::new(host::Host::default());
    }
    match sdl::start() {
        Ok(sdl) => sdl,
        Err(why) => {
            tracing::warn!("host pads: from XInput, which sees no DualShock 4 or DualSense: {why}");
            Box::new(host::Host::default())
        }
    }
}

static HUB: LazyLock<&'static Hub> = LazyLock::new(|| Hub::start(script::wrap(host())));

type This = *const Object;
type Out = *mut *const c_void;

/// The DLL's only export (ordinal 1): the input object, static and shared.
pub extern "system" fn GameInputCreate(out: *mut This) -> HRESULT {
    tracing::debug!("GameInputCreate: called");
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes room for a pointer.
    unsafe { out.write(&HUB.object) };
    S_OK
}

fn hub(this: This) -> &'static Hub {
    // SAFETY: `this` is a hub's object; hubs are never freed.
    unsafe { &*(*this).hub }
}

/// Clears a COM out pointer and returns `hr`.
fn fail(out: Out, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a pointer.
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

/// Gives the title a reference to `reading`, or fails as with none.
fn hand(out: Out, reading: Option<&Ref>) -> HRESULT {
    match reading {
        _ if out.is_null() => E_INVALIDARG,
        Some(reading) => {
            // SAFETY: checked non-null; the title passes room for a pointer.
            unsafe { out.write(reading.share().cast()) };
            S_OK
        }
        None => fail(out, READING_NOT_FOUND),
    }
}

extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: Out) -> HRESULT {
    tracing::warn!("input: QueryInterface not implemented");
    fail(out, E_NOINTERFACE)
}
/// The input object and devices live as long as the process.
extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

extern "system" fn timestamp(_: This) -> u64 {
    stats::timestamp();
    now()
}

extern "system" fn current_reading(
    this: This,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Current, hub.index(device));
    let mut state = hub.state();
    let newest = |i: usize| {
        state.slots[i]
            .history
            .back()
            .filter(|r| r.kind() & kind != 0)
    };
    let found = if device.is_null() {
        // B28: to see in the log whether the title asks with no device while
        // two pads are connected (the newest of any is given then).
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let pads = (0..PADS).filter(|&i| state.slots[i].connected).count();
        if pads > 1 && !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!(pads, kind = format_args!("{kind:#x}"), "input: the title asks for a reading of no device with more than one pad");
        }
        (0..DEVICES)
            .filter(|&i| state.slots[i].connected)
            .filter_map(newest)
            .max_by_key(|r| r.timestamp)
    } else {
        match hub.index(device) {
            None => return fail(out, E_INVALIDARG),
            Some(i) if !state.slots[i].connected => return fail(out, DEVICE_DISCONNECTED),
            Some(i) => newest(i),
        }
    };
    tracing::trace!(
        kind = format_args!("{kind:#x}"),
        device = ?hub.index(device),
        sequence = found.map(|r| r.sequence),
        "input: current reading"
    );
    counted(&state, hub.index(device), found, true);
    // The title read a pad: the presses it now sees are read (`taps`).
    let seen = found.and_then(|r| match r.value {
        Value::Pad(p) => Some((hub.index(r.device)?, p)),
        _ => None,
    });
    let result = hand(out, found);
    if result == S_OK
        && let Some((slot, pad)) = seen
        && let Some(taps) = state.taps.get_mut(slot)
    {
        taps.read(pad);
    }
    result
}

/// Counts what a reading call on `device` answers (`stats`).
fn counted(state: &State, device: Option<usize>, found: Option<&Ref>, current: bool) {
    match found {
        Some(r) if matches!(r.value, Value::Pad(_)) => {
            // SAFETY: our readings name one of the hub's devices.
            let index = unsafe { (*r.device).index };
            let newest = state.slots[index].sequence;
            stats::pad_reading(index, r.sequence, r.timestamp, newest, current);
        }
        Some(_) => {}
        None => stats::failed(device, false),
    }
}

/// The reading after (`forward`) or before `reference` on its device.
fn relative(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
    forward: bool,
) -> HRESULT {
    if reference.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hub = hub(this);
    // SAFETY: a reading we handed out and the title still holds.
    let reference = unsafe { &*reference };
    let call = if forward {
        stats::Call::Next
    } else {
        stats::Call::Previous
    };
    stats::call(call, hub.index(reference.device));
    // shortcut: with no device given only the reference's device is walked,
    // not every device's readings in time order; the title walks
    // only keyboard readings (one device) and the current pad's previous one.
    let Some(index) = hub.index(reference.device) else {
        return fail(out, E_INVALIDARG);
    };
    if !device.is_null() && !std::ptr::eq(device, reference.device) {
        return fail(out, E_INVALIDARG);
    }
    let state = hub.state();
    let history = &state.slots[index].history;
    if history
        .front()
        .is_none_or(|oldest| reference.sequence < oldest.sequence)
    {
        stats::failed(Some(index), true);
        return fail(out, REFERENCE_TOO_OLD);
    }
    let wanted = |r: &&Ref| r.kind() & kind != 0;
    let found = if forward {
        history
            .iter()
            .filter(|r| r.sequence > reference.sequence)
            .find(wanted)
    } else {
        history
            .iter()
            .rev()
            .filter(|r| r.sequence < reference.sequence)
            .find(wanted)
    };
    counted(&state, Some(index), found, false);
    hand(out, found)
}
extern "system" fn next_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, true)
}
extern "system" fn previous_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, false)
}
/// The device's reading at `time`, among those still kept.
extern "system" fn temporal_reading(
    this: This,
    time: u64,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Temporal, hub.index(device));
    let Some(index) = hub.index(device) else {
        return fail(out, E_INVALIDARG);
    };
    let state = hub.state();
    let history = &state.slots[index].history;
    let found = history.iter().rev().find(|r| r.timestamp <= time);
    counted(&state, Some(index), found, false);
    hand(out, found)
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

fn token(out: *mut u64) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)) };
    }
    S_OK
}

// shortcut: reading callbacks never run; the title registers none
// (it polls).
extern "system" fn register_reading(
    _: This,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    tracing::warn!("input: reading callbacks are never called");
    token(out)
}

/// Device callbacks run on our poll thread when a device comes or goes.
/// Enumeration reports the devices already there: blocking on the caller's
/// thread before we return (the title registers holding a lock its callback
/// takes again), asynchronous on the next poll.
extern "system" fn register_device(
    this: This,
    device: *const Device,
    kind: u32,
    status: u32,
    enumeration: u32,
    context: *mut c_void,
    callback: Option<DeviceCallback>,
    out: *mut u64,
) -> HRESULT {
    let Some(callback) = callback else {
        return E_INVALIDARG;
    };
    let hub = hub(this);
    let registration = Registration {
        token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
        device: device as usize,
        kind,
        status,
        context: context as usize,
        callback,
    };
    let mut found = Vec::new();
    {
        let mut state = hub.state();
        if enumeration != 0 && status & STATUS_CONNECTED != 0 {
            let now = now();
            found = (0..DEVICES)
                .filter(|&i| state.slots[i].connected && registration.matches(&hub.devices, i))
                .map(|i| registration.event(i, now, STATUS_CONNECTED, 0))
                .collect();
        }
        tracing::debug!(
            kind = format_args!("{kind:#x}"),
            enumeration,
            devices = found.len(),
            "input: device callback registered"
        );
        state.callbacks.push(registration);
        if enumeration == ASYNC_ENUMERATION {
            state.pending.append(&mut found);
        }
    }
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(registration.token) };
    }
    hub.deliver(found);
    S_OK
}
/// Guide button and keyboard layout callbacks: neither ever changes here.
extern "system" fn register_other(
    _: This,
    _device: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    token(out)
}

fn forget(this: This, token: u64) {
    let mut state = hub(this).state();
    state.callbacks.retain(|r| r.token != token);
    state.pending.retain(|e| e.registration.token != token);
}
extern "system" fn stop_callback(this: This, token: u64) {
    forget(this, token);
}
/// Stops the callback, then waits up to `timeout` µs for a call of it that
/// is running; false on time-out, or from inside that callback (it cannot
/// wait for itself), as documented. Either way it is never called again.
extern "system" fn unregister_callback(this: This, token: u64, timeout: u64) -> bool {
    forget(this, token);
    let hub = hub(this);
    let me = std::thread::current().id();
    let deadline = Instant::now().checked_add(Duration::from_micros(timeout));
    let mut state = hub.state();
    loop {
        let running = state.running.iter().filter(|r| r.0 == token);
        if running.clone().any(|r| r.1 == me) {
            return false;
        }
        if running.count() == 0 {
            return true;
        }
        state = match deadline {
            None => hub.returned.wait(state).unwrap_or_else(PoisonError::into_inner),
            Some(deadline) => {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let waited = hub.returned.wait_timeout(state, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
        };
    }
}

/// Dispatcher and aggregate device: no title of ours asks for them.
extern "system" fn create_dispatcher(_: This, out: Out) -> HRESULT {
    tracing::warn!("input: dispatcher not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn create_aggregate(_: This, _kind: u32, out: Out) -> HRESULT {
    tracing::warn!("input: aggregate device not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn find_by_id(this: This, id: *const [u8; 32], out: Out) -> HRESULT {
    if id.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    // SAFETY: checked non-null; the title passes a device id.
    let id = unsafe { &*id };
    match hub(this).devices.iter().find(|d| d.info.id == *id) {
        Some(device) => {
            // SAFETY: checked non-null.
            unsafe { out.write((device as *const Device).cast()) };
            S_OK
        }
        None => fail(out, DEVICE_NOT_FOUND),
    }
}
/// Lookup by object, platform handle or platform string: our devices have
/// none of these.
extern "system" fn find_device(_: This, _value: *const c_void, out: Out) -> HRESULT {
    fail(out, DEVICE_NOT_FOUND)
}
extern "system" fn enable_oem_device(
    _: This,
    _vendor: u16,
    _product: u16,
    _interface: u8,
    _collection: u8,
) -> HRESULT {
    S_OK
}
extern "system" fn set_focus_policy(_: This, _policy: u32) {}

static INPUT: Table<22> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    timestamp as *const (),           // 0x18
    current_reading as *const (),     // 0x20
    next_reading as *const (),        // 0x28
    previous_reading as *const (),    // 0x30
    temporal_reading as *const (),    // 0x38
    register_reading as *const (),    // 0x40
    register_device as *const (),     // 0x48
    register_other as *const (),      // 0x50 guide button
    register_other as *const (),      // 0x58 keyboard layout
    stop_callback as *const (),       // 0x60
    unregister_callback as *const (), // 0x68
    create_dispatcher as *const (),   // 0x70
    create_aggregate as *const (),    // 0x78
    find_by_id as *const (),          // 0x80
    find_device as *const (),         // 0x88 by object
    find_device as *const (),         // 0x90 by platform handle
    find_device as *const (),         // 0x98 by platform string
    enable_oem_device as *const (),   // 0xa0
    set_focus_policy as *const (),    // 0xa8
]);

extern "system" fn device_info(this: *const Device) -> *const DeviceInfo {
    // SAFETY: one of our devices.
    unsafe { &(*this).info }
}
extern "system" fn device_status(this: *const Device) -> u32 {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.hub().state().slots[device.index].connected {
        STATUS_CONNECTED
    } else {
        0
    }
}
// shortcut: trigger motors are dropped. XInput has none; SDL drives them
// (`SDL_RumbleGamepadTriggers`) on pads that have them, and is not asked to.
// The title sends trigger levels in slot 0x50.
extern "system" fn set_rumble(this: *const Device, params: *const [f32; 4]) {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.index >= PADS {
        return;
    }
    let [low, high, left_trigger, right_trigger] = if params.is_null() {
        [0.0; 4]
    } else {
        // SAFETY: checked non-null; four motor levels.
        unsafe { *params }
    };
    if playstation::enabled() {
        playstation::set_levels(left_trigger, right_trigger);
    }
    let speed = |level: f32| (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
    // The call returns at once, as the API's does: the levels are left for
    // the rumble thread, which sets the newest on the host. The title calls
    // this from its input update; the host's call can block, and under the
    // source's lock it held up the readings as well.
    let asked = Instant::now();
    let wanted = RUMBLE_SET | u64::from(speed(low)) << 16 | u64::from(speed(high));
    device.hub().rumble[device.index].store(wanted, Ordering::Relaxed);
    stats::rumble(asked.elapsed());
}

const RUMBLE_SET: u64 = 1 << 32;

/// GameInput's battery state (v0): charge rate, its most, what is left,
/// the full capacity, the status.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BatteryState {
    charge_rate: f32,
    max_charge_rate: f32,
    remaining: f32,
    full: f32,
    status: i32,
}

/// `GameInputBatteryUnknown`.
const BATTERY_UNKNOWN: i32 = -1;

/// B27: what the battery says while nothing is known of it (the host's
/// real level comes with the pads' list, contract C9). Pure.
fn battery_unknown() -> BatteryState {
    BatteryState { status: BATTERY_UNKNOWN, ..Default::default() }
}

/// B27 (F10 input plan, 16/12): `GetBatteryState` (+0x28) fills the
/// title's structure, which was left as it was before.
extern "system" fn battery_state(_this: *const Device, out: *mut BatteryState) {
    if !out.is_null() {
        // SAFETY: the title's structure for this call, of GameInput's v0 size.
        unsafe { out.write_unaligned(battery_unknown()) };
    }
}
extern "system" fn unsupported<const SLOT: usize>(_: *const c_void) -> HRESULT {
    tracing::warn!(
        slot = format_args!("{SLOT:#x}"),
        "input device: method not implemented"
    );
    E_NOTIMPL
}

static DEVICE: Table<21> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    device_info as *const (),         // 0x18
    device_status as *const (),       // 0x20
    battery_state as *const (),       // 0x28 battery
    unsupported::<0x30> as *const (), // force feedback
    unsupported::<0x38> as *const (), //
    unsupported::<0x40> as *const (), //
    unsupported::<0x48> as *const (), // haptics
    set_rumble as *const (),          // 0x50
    unsupported::<0x58> as *const (), // input synchronization
    unsupported::<0x60> as *const (), //
    unsupported::<0x68> as *const (), // power off
    unsupported::<0x70> as *const (), // raw device access
    unsupported::<0x78> as *const (), //
    unsupported::<0x80> as *const (), //
    unsupported::<0x88> as *const (), //
    unsupported::<0x90> as *const (), //
    unsupported::<0x98> as *const (), //
    unsupported::<0xa0> as *const (), //
]);

fn reading<'a>(this: *const Reading) -> &'a Reading {
    // SAFETY: a reading we handed out and the title still holds.
    unsafe { &*this }
}
extern "system" fn reading_add_ref(this: *const Reading) -> u32 {
    reading(this).refs.fetch_add(1, Ordering::Relaxed) + 1
}
extern "system" fn reading_release(this: *const Reading) -> u32 {
    let left = reading(this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference is gone; `Ref::new` boxed it.
        drop(unsafe { Box::from_raw(this.cast_mut()) });
    }
    left
}
extern "system" fn input_kind(this: *const Reading) -> u32 {
    reading(this).kind()
}
extern "system" fn sequence_number(this: *const Reading, kind: u32) -> u64 {
    let reading = reading(this);
    if reading.kind() & kind != 0 {
        reading.sequence
    } else {
        0
    }
}
extern "system" fn reading_timestamp(this: *const Reading) -> u64 {
    reading(this).timestamp
}
extern "system" fn reading_device(this: *const Reading, out: *mut *const Device) {
    if !out.is_null() {
        // SAFETY: checked non-null; devices need no reference.
        unsafe { out.write(reading(this).device) };
    }
}
extern "system" fn key_count(this: *const Reading) -> u32 {
    match &reading(this).value {
        Value::Keys(keys) => keys.len() as u32,
        Value::Pad(_) => 0,
    }
}
extern "system" fn key_state(this: *const Reading, count: u32, out: *mut KeyState) -> u32 {
    let Value::Keys(keys) = &reading(this).value else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let n = keys.len().min(count as usize);
    // SAFETY: the title passes room for `count` keys.
    unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), out, n) };
    n as u32
}
extern "system" fn gamepad_state(this: *const Reading, out: *mut PadState) -> bool {
    match &reading(this).value {
        Value::Pad(state) if !out.is_null() => {
            // SAFETY: checked non-null.
            unsafe { out.write(*state) };
            true
        }
        _ => false,
    }
}
/// Kinds our devices do not have: no count, no state.
extern "system" fn nothing(_: *const c_void) -> usize {
    0
}

static READING: Table<25> = Table([
    no_interface as *const (),      // 0x00
    reading_add_ref as *const (),   // 0x08
    reading_release as *const (),   // 0x10
    input_kind as *const (),        // 0x18
    sequence_number as *const (),   // 0x20
    reading_timestamp as *const (), // 0x28
    reading_device as *const (),    // 0x30
    nothing as *const (),           // 0x38 raw report
    nothing as *const (),           // 0x40 controller axes, buttons, switches
    nothing as *const (),           // 0x48
    nothing as *const (),           // 0x50
    nothing as *const (),           // 0x58
    nothing as *const (),           // 0x60
    nothing as *const (),           // 0x68
    key_count as *const (),         // 0x70
    key_state as *const (),         // 0x78
    nothing as *const (),           // 0x80 mouse
    nothing as *const (),           // 0x88 touch
    nothing as *const (),           // 0x90
    nothing as *const (),           // 0x98 motion
    nothing as *const (),           // 0xa0 arcade stick
    nothing as *const (),           // 0xa8 flight stick
    gamepad_state as *const (),     // 0xb0
    nothing as *const (),           // 0xb8 racing wheel
    nothing as *const (),           // 0xc0 UI navigation
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "gameinput",
        dlls: &["gameinput.dll"],
        // Titles import it by ordinal only.
        exports: vec![HleExport {
            name: "#1",
            address: GameInputCreate as *const () as usize,
        }],
    }
}

/// Host input: XInput pads, the keyboard while our process has focus.
mod host {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
    };
    use windows_sys::Win32::UI::Input::XboxController::{
        XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
        XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
        XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState,
        XInputSetState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    use super::*;

    /// Asking XInput about an empty slot is slow (up to 67 ms),
    /// so a thread of its own does it, this often
    /// ([`empty_slots`]); the poll thread asks only about slots with a pad.
    const EMPTY_SLOT_RECHECK: Duration = Duration::from_secs(1);
    /// Per host slot: a pad was there when it was last asked about.
    static CONNECTED: [std::sync::atomic::AtomicBool; PADS] = [const { std::sync::atomic::AtomicBool::new(false) }; PADS];
    /// A trigger pressed past this counts as down in the edge lines.
    const TRIGGER_DOWN: u8 = 128;

    /// Asks XInput about every slot that had no pad when last asked.
    fn empty_slots() {
        for (slot, connected) in CONNECTED.iter().enumerate() {
            if connected.load(Ordering::Relaxed) {
                continue;
            }
            let mut state = XINPUT_STATE::default();
            let asked = Instant::now();
            // SAFETY: room for the state.
            let found = unsafe { XInputGetState(slot as u32, &mut state) } == 0;
            stats::get_state(asked.elapsed(), false);
            connected.store(found, Ordering::Relaxed);
        }
    }

    const BUTTONS: [(u16, u32); 14] = [
        (XINPUT_GAMEPAD_START, MENU),
        (XINPUT_GAMEPAD_BACK, VIEW),
        (XINPUT_GAMEPAD_A, A),
        (XINPUT_GAMEPAD_B, B),
        (XINPUT_GAMEPAD_X, X),
        (XINPUT_GAMEPAD_Y, Y),
        (XINPUT_GAMEPAD_DPAD_UP, UP),
        (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
        (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
        (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
        (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
    ];

    /// Raw values, no dead zone: titles apply their own.
    pub(super) fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        PadState {
            buttons: BUTTONS
                .iter()
                .filter(|(host, _)| pad.wButtons & host != 0)
                .fold(0, |all, (_, bit)| all | bit),
            left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
            right_trigger: f32::from(pad.bRightTrigger) / 255.0,
            left_x: stick(pad.sThumbLX),
            left_y: stick(pad.sThumbLY),
            right_x: stick(pad.sThumbRX),
            right_y: stick(pad.sThumbRY),
        }
    }

    /// Our button bits as XInput's.
    pub(super) fn xinput_buttons(buttons: u32) -> u16 {
        BUTTONS.iter().filter(|(_, bit)| buttons & bit != 0).fold(0, |all, (host, _)| all | host)
    }

    /// Native PlayStation HID pad IDs currently assigned to each slot.
    static PS_SLOT_IDS: [AtomicU64; PADS] = [const { AtomicU64::new(u64::MAX) }; PADS];

    #[derive(Default)]
    pub(super) struct Host {
        packets: Packets,
        ps_cache: Vec<(u64, PadState)>,
        /// When a PlayStation pad last showed something pressed ([`pad_in_use`]).
        ps_pressed: Option<u64>,
        /// FAVELA: each XInput slot's pad and each PlayStation HID pad (by
        /// id) at the last read, for the device in use ([`device`]).
        watch: [device::PadWatch; PADS],
        ps_watch: Vec<(u64, device::PadWatch)>,
    }

    /// FAVELA: reads a pad for the device in use ([`device`]), and stamps
    /// its movement for the mouse's check.
    fn read_pad(watch: &mut device::PadWatch, pad: &PadState) -> device::Read {
        let read = watch.read(pad);
        if read.stirred {
            device::pad_stirred(now());
            mnk::pad_used();
        }
        read
    }

    /// Milliseconds since the first call.
    fn now_ms() -> u64 {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        u64::try_from(START.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Two pads as one: what either holds, and the stick or trigger further out.
    fn merged(a: PadState, b: PadState) -> PadState {
        let further = |x: f32, y: f32| if y.abs() > x.abs() { y } else { x };
        PadState {
            buttons: a.buttons | b.buttons,
            left_trigger: further(a.left_trigger, b.left_trigger),
            right_trigger: further(a.right_trigger, b.right_trigger),
            left_x: further(a.left_x, b.left_x),
            left_y: further(a.left_y, b.left_y),
            right_x: further(a.right_x, b.right_x),
            right_y: further(a.right_y, b.right_y),
        }
    }

    impl Source for Host {
        fn pad(&mut self, slot: usize) -> Option<PadState> {
            // The slots are asked about once here, so that the first poll
            // sees the pads there are, then by a thread of their own.
            static EMPTY: std::sync::Once = std::sync::Once::new();
            EMPTY.call_once(|| {
                empty_slots();
                std::thread::spawn(|| {
                    larp_tracy::thread_name("gameinput: empty slots");
                    loop {
                        std::thread::sleep(EMPTY_SLOT_RECHECK);
                        empty_slots();
                    }
                });
            });
            if slot == 0 {
                self.ps_cache = if super::playstation::mode() == super::playstation::Mode::Off {
                    Vec::new()
                } else {
                    super::playstation::pads()
                };
                // FAVELA: a PlayStation pad counts on a change of the player's
                // hand, not while a stick drifts ([`device`]).
                let ps_cache = &self.ps_cache;
                self.ps_watch.retain(|(id, _)| ps_cache.iter().any(|(pad, _)| pad == id));
                let (mut pressed, mut stirred) = (false, false);
                for &(id, pad) in ps_cache {
                    let at = match self.ps_watch.iter().position(|(seen, _)| *seen == id) {
                        Some(at) => at,
                        None => {
                            self.ps_watch.push((id, device::PadWatch::default()));
                            self.ps_watch.len() - 1
                        }
                    };
                    let read = read_pad(&mut self.ps_watch[at].1, &pad);
                    pressed |= read.used;
                    stirred |= read.stirred;
                }
                // While the PlayStation pad is in hand, a remapper's XInput
                // copy of it moving too is not another pad.
                if stirred {
                    self.ps_pressed = Some(now_ms());
                }
                if pressed {
                    super::note_host_pad_used(0);
                }
                if let Some(device) = pad_in_use(pressed, false, now_ms(), &mut self.ps_pressed) {
                    note_used(device);
                    mnk::pad_used();
                }
            }
            if CONNECTED[slot].load(Ordering::Relaxed) {
                let mut state = XINPUT_STATE::default();
                let asked = Instant::now();
                // SAFETY: room for the state.
                let failed = unsafe { XInputGetState(slot as u32, &mut state) } != 0;
                stats::get_state(asked.elapsed(), !failed);
                if !failed {
                    // FAVELA: the first PlayStation pad is the first pad, also beside an
                    // XInput one (the player's other pad, or a remapper's copy of this
                    // one): the title plays with one, so the two are one, and it is the
                    // PlayStation pad that rumbles. Its id is stored in one go: the rumble
                    // thread reads it at any time.
                    let playstation = self.ps_cache.first().copied().filter(|_| slot == 0);
                    PS_SLOT_IDS[slot].store(playstation.map_or(u64::MAX, |(id, _)| id), Ordering::Relaxed);
                    let down = u32::from(state.Gamepad.wButtons)
                        | (u32::from(state.Gamepad.bLeftTrigger >= TRIGGER_DOWN) << 16)
                        | (u32::from(state.Gamepad.bRightTrigger >= TRIGGER_DOWN) << 17);
                    let pad = convert(&state.Gamepad);
                    let used = read_pad(&mut self.watch[slot], &pad).used;
                    self.packets.read(slot, state.dwPacketNumber, down, used);
                    if used
                        && let Some(device) = pad_in_use(false, true, now_ms(), &mut self.ps_pressed)
                    {
                        note_used(device);
                        mnk::pad_used();
                    }
                    return Some(match playstation {
                        Some((_, ps_pad)) => merged(ps_pad, pad),
                        None => pad,
                    });
                }
                CONNECTED[slot].store(false, Ordering::Relaxed);
                self.packets.gone(slot);
                self.watch[slot].forget();
            }
            // Fall back to native PlayStation HID pads (DualSense / DualShock 4) in empty slots.
            // The first is in slot 0 whether that is empty or not.
            let empty_before = (0..slot)
                .filter(|&i| i == 0 || !CONNECTED[i].load(Ordering::Relaxed))
                .count();
            if let Some(&(ps_id, ps_pad)) = self.ps_cache.get(empty_before) {
                PS_SLOT_IDS[slot].store(ps_id, Ordering::Relaxed);
                return Some(ps_pad);
            }
            PS_SLOT_IDS[slot].store(u64::MAX, Ordering::Relaxed);
            None
        }

        fn keys(&mut self) -> Vec<KeyState> {
            keys()
        }

        fn rumbler(&self) -> Rumbler {
            Box::new(|slot, low, high| {
                let ps_id = PS_SLOT_IDS[slot].load(Ordering::Relaxed);
                if ps_id != u64::MAX {
                    super::playstation::rumble(ps_id, low, high);
                    return;
                }
                let speeds = XINPUT_VIBRATION {
                    wLeftMotorSpeed: low,
                    wRightMotorSpeed: high,
                };
                let asked = Instant::now();
                // SAFETY: a valid vibration; an empty slot just fails.
                unsafe { XInputSetState(slot as u32, &speeds) };
                stats::set_state(asked.elapsed());
            })
        }
    }

    /// Keys held down while our process has focus, none without it, and none
    /// while the loading screen covers the game (`larp_gpu::splash`): the
    /// title's input is held then, and the 244 keys asked about every poll
    /// (some 30,000 calls into the system a second) could only take the
    /// system's time from the mouse while the screen was in front (the
    /// mouse slow with it in front, 10/12/2026). The screen reads its Esc
    /// itself; F9 and the other keys of ours wait for the game to be shown.
    pub(super) fn keys() -> Vec<KeyState> {
        // (FAVELA 16/12: and while the preparation's card is up over it, `holds_input`.)
        if larp_gpu::splash::holds_input() {
            return Vec::new();
        }
        let mut down: Vec<u8> = Vec::new();
        if focused() {
            // Left/right modifier keys only, as devices report them; no
            // mouse buttons (below 0x08).
            let held: Vec<u8> = (0x08..=0xFE_u8)
                .filter(|vk| !(0x10..=0x12).contains(vk) && !down.contains(vk))
                // SAFETY: plain queries.
                .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
                .collect();
            down.extend(held);
        }
        down.into_iter()
            .map(|vk| KeyState {
                // SAFETY: plain query.
                scan_code: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) },
                virtual_key: vk,
                // shortcut: no characters (code point 0);
                // the title reads scan codes and virtual keys only.
                ..Default::default()
            })
            .collect()
    }

    /// A window of ours is up on the screen: visible and not minimized (in
    /// front or behind another program's). For the start screen's press
    /// (`autostart`): the press goes to the title's own pads, never to
    /// another program, so it need not wait for the window to be in front
    /// (09/12: a player who looked at another window while the game loaded
    /// was left at the start screen for good).
    pub(super) fn shown() -> bool {
        unsafe extern "system" fn each(hwnd: *mut core::ffi::c_void, found: isize) -> i32 {
            let mut process = 0;
            // SAFETY: plain queries of a window the enumeration gives.
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut process);
                if process == GetCurrentProcessId() && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                    *(found as *mut bool) = true;
                    return 0;
                }
            }
            1
        }
        let mut found = false;
        // SAFETY: the callback only writes `found`, which outlives the call.
        unsafe { EnumWindows(Some(each), (&raw mut found) as isize) };
        found
    }

    /// The foreground window is one of ours (the title's or our fallback).
    pub(super) fn focused() -> bool {
        let mut process = 0;
        // SAFETY: plain queries; a null window gives process 0.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    }

}

/// `LARP_TRAINER=1` (off by default): a page shared with a mod menu running inside the title
/// (the Z-ROX trainer). We publish the host pads' buttons there, and while the menu says it is
/// open, the buttons that drive it (D-pad, A, B, LB, RB) are held back from the title, so they
/// move the menu and not the game. The menu writes a heartbeat; one that stops (the menu gone)
/// ends the hold within a second. Without the switch no page is mapped and nothing changes.
///
/// Ported from Darner / Zettrox's `cgbj-controller-hold.patch` (Z-ROX), GPL-3.0.
mod menu_share {
    use super::{A, B, DOWN, LEFT, LEFT_SHOULDER, RIGHT, RIGHT_SHOULDER, UP};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};

    /// "ZROX" in the address, 64 KiB aligned; the menu looks for the page here.
    pub const ADDRESS: usize = 0x5A52_4F58_0000;
    const MAGIC: u32 = 0x5A52_4F58;
    const MENU_BUTTONS: u32 = UP | DOWN | LEFT | RIGHT | A | B | LEFT_SHOULDER | RIGHT_SHOULDER;

    #[repr(C)]
    struct Page {
        magic: AtomicU32,
        version: AtomicU32,
        buttons: AtomicU32,
        menu_open: AtomicU32,
        heartbeat: AtomicU32,
    }

    static PAGE: LazyLock<Option<&'static Page>> =
        LazyLock::new(|| if super::super::trainer() { map() } else { None });
    static BEAT: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));

    #[cfg(windows)]
    fn map() -> Option<&'static Page> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: a fresh committed page at a fixed address, or null if it is taken.
        let at = unsafe { VirtualAlloc(ADDRESS as *const _, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        if at as usize != ADDRESS {
            tracing::info!("trainer menu page not mapped (address taken)");
            return None;
        }
        // SAFETY: committed, zeroed, ours for the process' life; only atomics live there.
        let page = unsafe { &*(at as *const Page) };
        page.version.store(1, Ordering::Relaxed);
        page.magic.store(MAGIC, Ordering::Release);
        tracing::info!("trainer menu page mapped (LARP_TRAINER=1)");
        Some(page)
    }

    #[cfg(not(windows))]
    fn map() -> Option<&'static Page> {
        None
    }

    /// Publishes the host pads' `buttons`; returns the buttons to hold back from the title.
    pub fn exchange(buttons: u32) -> u32 {
        let Some(page) = *PAGE else { return 0 };
        page.buttons.store(buttons, Ordering::Release);
        if page.menu_open.load(Ordering::Acquire) != 1 {
            return 0;
        }
        let beat = page.heartbeat.load(Ordering::Acquire);
        let mut last = BEAT.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if last.0 != beat || last.1.is_none() {
            *last = (beat, Some(now));
        }
        if last.1.is_some_and(|t| now.duration_since(t) > Duration::from_secs(1)) {
            return 0;
        }
        MENU_BUTTONS
    }
}

#[cfg(test)]
mod used_tests {
    use super::{Used, pad_in_use};

    #[test]
    fn a_remappers_copy_of_a_playstation_pad_is_no_other_device() {
        let mut last = None;
        assert_eq!(pad_in_use(false, false, 0, &mut last), None);
        assert_eq!(pad_in_use(false, true, 10, &mut last), Some(Used::Pad));
        assert_eq!(pad_in_use(true, true, 1000, &mut last), Some(Used::PlayStation));
        // The copy lets go a little after the pad itself.
        assert_eq!(pad_in_use(false, true, 1100, &mut last), None);
        // Another pad, picked up later.
        assert_eq!(pad_in_use(false, true, 1600, &mut last), Some(Used::Pad));
    }
}

#[cfg(test)]
mod prep_only_tests {
    use super::*;

    /// FAVELA: in the launcher's preparation of the shaders the title hears nobody: the pads
    /// stay connected, at rest, and no key reaches it; outside it everything does.
    #[test]
    fn the_benchmark_hears_one_pad_at_rest_and_no_key() {
        let (pads, keys) = nobody();
        assert_eq!(pads[0], Some(PadState::default()));
        assert!(pads[1..].iter().all(Option::is_none) && keys.is_empty());
        assert!(!crate::bench::product::locked(), "never outside LARP_BENCH_PRODUTO=1");
    }

    #[test]
    fn the_title_hears_nobody_in_the_preparation() {
        let pressed = PadState { buttons: A | MENU, left_x: 0.5, right_trigger: 1.0, ..PadState::default() };
        let key = KeyState { virtual_key: 0x41, ..KeyState::default() };
        let pads: [Option<PadState>; PADS] = std::array::from_fn(|i| (i == 0).then_some(pressed));
        let (quiet, keys) = neutral_in_prep_only(true, pads, vec![key]);
        assert_eq!(quiet[0], Some(PadState::default()), "connected, at rest");
        assert!(quiet[1..].iter().all(Option::is_none));
        assert!(keys.is_empty());
        let (as_is, keys) = neutral_in_prep_only(false, pads, vec![key]);
        assert_eq!(as_is, pads);
        assert_eq!(keys, vec![key]);
    }
}

/// The F10 input plan's tests for the hub (P1, 16/12).
#[cfg(test)]
mod p1_tests {
    use super::*;

    fn vk(virtual_key: u8) -> KeyState {
        KeyState { virtual_key, ..Default::default() }
    }

    fn vks(keys: &[KeyState]) -> Vec<u8> {
        keys.iter().map(|k| k.virtual_key).collect()
    }

    #[test]
    fn fila_wm_char_preenche_code_point() {
        // What `WM_CHAR` gives goes through the queue (control characters
        // are keys of their own), then onto keys the window reads.
        let mut queue = Vec::new();
        for c in ['p', 'o', '\u{8}', 'l', 'í', '\r'] {
            super::super::lifecycle::typed_push_for_test(&mut queue, c);
        }
        assert_eq!(queue, vec!['p', 'o', 'l', 'í']);
        let mut next = 6;
        let keys = with_typed(vec![vk(b'P')], &queue, &mut next);
        assert_eq!(keys.len(), 5);
        assert_eq!(keys[0].code_point, 0, "the host's own key carries none");
        let typed: Vec<char> = keys[1..].iter().filter_map(|k| char::from_u32(k.code_point)).collect();
        assert_eq!(typed, queue);
        assert!(keys[1..].iter().all(|k| typed_vk(k.virtual_key)));
        let firsts: Vec<u8> = keys[1..].iter().map(|k| k.virtual_key).collect();
        assert_eq!(firsts, vec![0x8E, 0x8F, 0x88, 0x89], "each one a key of its own, round");
        assert_eq!(next, 10);
    }

    #[test]
    fn alt_segurado_engole_enter_ate_soltar() {
        let mut st = AltSwallow::default();
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0xA4)])), vec![0xA4]);
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0xA4), vk(0x0D)])), vec![0xA4], "Alt+Enter: no A");
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0x0D)])), Vec::<u8>::new(), "Alt let go, Enter still held: kept away");
        assert_eq!(vks(&alt_filter_with(&mut st, vec![])), Vec::<u8>::new());
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0x0D)])), vec![0x0D], "pressed again: the game's");
        // Alt+Tab, Win+G.
        let mut st = AltSwallow::default();
        alt_filter_with(&mut st, vec![vk(0xA4)]);
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0xA4), vk(0x09)])), vec![0xA4]);
        let mut st = AltSwallow::default();
        alt_filter_with(&mut st, vec![vk(0x5B)]);
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0x5B), vk(b'G')])), vec![0x5B]);
        // Alt and W: the slow walk (M-K4), not the system's.
        let mut st = AltSwallow::default();
        alt_filter_with(&mut st, vec![vk(0xA4)]);
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0xA4), vk(b'W')])), vec![0xA4, b'W']);
    }

    #[test]
    fn tecla_segurada_antes_do_alt_passa() {
        let mut st = AltSwallow::default();
        alt_filter_with(&mut st, vec![vk(0x20)]);
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0x20), vk(0xA4)])), vec![0x20, 0xA4], "Space held before Alt goes on");
        assert_eq!(vks(&alt_filter_with(&mut st, vec![vk(0x20), vk(0xA4), vk(0x0D)])), vec![0x20, 0xA4]);
    }

    #[test]
    fn shift_tab_volta_aba() {
        use crate::settings as menu;
        assert_eq!(menu_keys([0x09].into_iter(), false), menu::NEXT_PAGE);
        assert_eq!(menu_keys([0xA0, 0x09].into_iter(), false), menu::PREV_PAGE);
        assert_eq!(menu_keys([0x09, 0xA1].into_iter(), false), menu::PREV_PAGE);
    }

    #[test]
    fn teclas_novas_do_menu() {
        use crate::settings as menu;
        assert_eq!(menu_keys([0x24].into_iter(), false), menu::FIRST);
        assert_eq!(menu_keys([0x23].into_iter(), false), menu::LAST);
        assert_eq!(menu_keys([0x08].into_iter(), false), menu::BACK);
        assert_eq!(menu_keys([b'F'].into_iter(), false), menu::PIN_ALT);
        // 20/12: Ctrl+F opens the search, where Backspace erases.
        assert_eq!(menu_keys([0xA2, b'F'].into_iter(), false), menu::SEARCH);
        assert_eq!(menu_keys([0x08].into_iter(), true), menu::ERASE);
        assert_eq!(menu_keys([b'1'].into_iter(), false), menu::TAB_JUMP_BASE);
        assert_eq!(menu_keys([b'9'].into_iter(), false), menu::TAB_JUMP_BASE << 8);
        assert_eq!(menu_keys([b'0', b'A'].into_iter(), false), 0);
    }

    /// M-F4: the letters reach an open list of the F10 menu, and F and the
    /// numbers typed in it are letters, not actions that close it.
    #[test]
    fn letras_chegam_na_lista_do_f10() {
        use super::super::lifecycle::typing_wanted;
        use crate::settings as menu;
        assert!(typing_wanted(false, true) && typing_wanted(true, false) && !typing_wanted(false, false));
        let typed = menu_keys([b'F', b'3', b'9', 0x24, 0x08].into_iter(), false);
        assert_eq!(keys_over_list(typed, true), menu::FIRST | menu::BACK);
        assert_eq!(keys_over_list(typed, false), typed);
    }

    #[test]
    fn pad_em_uso_ignora_drift() {
        let mut watch = device::PadWatch::default();
        let drift = PadState { left_x: 0.3, ..Default::default() };
        assert!(drift.pressed(), "the old check took it as pressed");
        assert!(!watch.read(&drift).used, "learns the rest");
        assert!(!watch.read(&drift).used);
        assert!(!watch.read(&PadState { left_x: 0.33, ..Default::default() }).used, "drift wanders");
        assert!(watch.read(&PadState { buttons: A, left_x: 0.3, ..Default::default() }).used, "a button is the player");
    }

    #[test]
    fn bateria_preenchida_desconhecida() {
        assert_eq!(size_of::<BatteryState>(), 20);
        let mut out = BatteryState { charge_rate: 9.0, max_charge_rate: 9.0, remaining: 9.0, full: 9.0, status: 7 };
        battery_state(std::ptr::null(), &mut out);
        assert_eq!(out, BatteryState { status: BATTERY_UNKNOWN, ..Default::default() });
        battery_state(std::ptr::null(), std::ptr::null_mut());
    }

    #[test]
    fn guide_nunca_vai_ao_titulo() {
        let pad = PadState { buttons: A | chord::GUIDE, left_x: 0.5, ..Default::default() };
        let out = for_title(pad);
        assert_eq!(out.buttons, A);
        assert_eq!(out.left_x, 0.5);
    }

    #[test]
    fn histerese_do_analogico_na_janelinha() {
        use crate::mods_janela as window;
        assert_eq!(stick_way(0, 0.0, 0.55), 0, "not yet");
        assert_eq!(stick_way(0, 0.0, 0.65), window::PAD_UP);
        assert_eq!(stick_way(window::PAD_UP, 0.0, 0.45), window::PAD_UP, "kept above 0.35");
        assert_eq!(stick_way(window::PAD_UP, 0.0, 0.3), 0);
        assert_eq!(stick_way(0, 0.7, 0.62), window::PAD_RIGHT, "the axis further out");
        assert_eq!(stick_way(0, -0.8, 0.1), window::PAD_LEFT);
    }

    #[test]
    fn o_que_a_janelinha_segurava_fica_longe_do_jogo() {
        use crate::mods_janela as window;
        let table = [(A, window::PAD_A), (B, window::PAD_B), (UP, window::PAD_UP)];
        let mut pads = [Some(PadState { buttons: A | B, left_y: 0.9, ..Default::default() }), None, None, None];
        let keys = without_swallowed(&mut pads, vec![vk(0x1B), vk(b'W')], &[0x1B], window::PAD_B | window::PAD_UP, &table);
        assert_eq!(vks(&keys), vec![b'W'], "Esc held from the window: not a pause");
        let pad = pads[0].unwrap();
        assert_eq!((pad.buttons, pad.left_y), (A, 0.0));
    }
}
