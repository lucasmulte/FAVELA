//! Host pads through SDL3's gamepad API: XInput's pads, and those XInput
//! does not see, the DualShock 4 and the DualSense over USB and Bluetooth.
//! `SDL3.dll` is loaded at run time from the folder `LARP_SDL_PATH` names,
//! else from beside the executable; without it, or when SDL's gamepads do
//! not start, the pads come from XInput (`super::host`). The keyboard is
//! read as with XInput (`host::keys`).
//!
//! One thread owns SDL. It starts it, then every [`TICK`] updates the pads,
//! opens those that came and closes those that went, writes each slot's
//! state into a snapshot, and applies the motor speeds the title asked for.
//! [`Sdl::pad`] reads the snapshot and never calls SDL. Pads take the lowest
//! free slot in the order SDL lists them (the order they connected); a slot
//! is free again when its pad goes. A pad beyond the slots gets one when
//! one is free.
//!
//! SDL has no packet number: the thread counts the changes of each pad's
//! state it sees, and that count stands in for XInput's in the counters and
//! the edge lines ([`super::Packets`]): it rises by more than one between
//! two polls when the pad changed more than once between them.
//!
//! FAVELA: each pad says whether it is a PlayStation pad (Sony's vendor id,
//! SDL's gamepad type, or its name: `device::sdl_playstation`), so that a
//! DualSense or DualShock 4 read here, over USB or Bluetooth, picks the
//! PlayStation button pictures and any other pad the Xbox ones
//! (`super::last_used`).
//!
//! FAVELA: a DualSense SDL owns is not opened by `super::playstation`'s HID
//! readers, so its adaptive-trigger effects and light bar go through SDL
//! too: the thread reads what that module keeps (the title's effects, the
//! trigger levels, the light bar's colour) every tick and, when it changed,
//! sends the trigger effects with `SDL_SendGamepadEffect` (SDL's
//! `DS5EffectsState_t`) and the colour with `SDL_SetGamepadLED` (so SDL's
//! own later reports keep it, not the player's blue); the rumble stays
//! `SDL_RumbleGamepad`. USB and Bluetooth alike. A pad's leftover trigger
//! resistance is cleared when it opens, and released when the game ends.
//!
//! FAVELA: a DualSense SDL owns over Bluetooth gets the Bluetooth audio
//! stream (`haptics::bt`: the HD haptics and the speaker, `LARP_DS_BT_*`),
//! which `super::playstation` starts only for a pad one of its readers has:
//! with SDL there is none, so before this the stream never ran. Its HID path
//! (SDL's, `SDL_GetGamepadPath`, checked against the Bluetooth DualSense
//! paths present) goes to the stream, which writes its audio reports on a
//! handle of its own; the route it wants (the speaker, then the jack back)
//! goes through SDL as an effect. Over USB the pad's sound card serves the
//! speaker (`haptics`' WASAPI player), whoever reads the pad.
//!
//! FAVELA (F10 input plan, P2): the touchpad's click is View (the map), as
//! the HID readers have it; the guide/PS button is `chord::GUIDE`, never the
//! title's. A DualShock 4 gets its light bar through SDL too (no triggers).
//! A pad SDL did not open is tried again after 1, 2, 4 and 8 s. Beside
//! `SDL3.dll`, a `gamecontrollerdb.txt` of the player's adds SDL mappings,
//! and a joystick SDL has no mapping for is said once in the log. Steam's
//! virtual pad is noticed ([`steam_virtual`]), and a Nintendo-labelled pad's
//! A/B and X/Y follow their labels when the player asks ([`set_label_swap`]).
//!
//! SDL's video subsystem is not started, so SDL makes no window to show;
//! its joystick code makes message-only windows, which no enumeration of
//! windows lists.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, SyncSender};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use super::chord::GUIDE;
use super::haptics::{bt_start, bt_wanted};
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADDLE_L1, PADDLE_L2, PADDLE_R1,
    PADDLE_R2, PADS, Packets, PadState, RIGHT,
    RIGHT_SHOULDER, RIGHT_STICK, Rumbler, Source, UP, VIEW, X, Y, device, host, lock, mnk, note_used,
    now, pad_in_use, playstation,
};
use playstation::{OutputRetry, SpeakerRoute, Triggers};

/// The thread's period. XInput is read at each poll (`super::POLL`, 8 ms);
/// a snapshot is at most this much older than SDL's state when a poll
/// reads it.
const TICK: Duration = Duration::from_millis(1);
/// How long the hub's start waits for SDL to start before it gives up on it.
const START_WAIT: Duration = Duration::from_secs(10);
/// SDL runs a rumble for a duration; the title, as XInput, sets a speed
/// that holds until the next. A speed is sent for this long and sent again
/// after [`RUMBLE_RESEND`] (SDL then only moves its end), so it holds until
/// the title changes it, and ends by itself should this thread stop.
const RUMBLE_HOLD_MS: u32 = 2000;
const RUMBLE_RESEND: Duration = Duration::from_secs(1);
/// A trigger at least this far down (of 32767) counts as down in the edge
/// lines: half way, as XInput's 128 of 255.
const TRIGGER_DOWN: i16 = 16384;

const SDL_INIT_GAMEPAD: u32 = 0x2000;
/// `SDL_GAMEPAD_TYPE_PS5`: the DualSense and the DualSense Edge.
const SDL_GAMEPAD_TYPE_PS5: c_int = 6;
/// `SDL_JoystickConnectionState`: by cable, and wireless (Bluetooth).
const SDL_JOYSTICK_CONNECTION_WIRED: c_int = 1;
const SDL_JOYSTICK_CONNECTION_WIRELESS: c_int = 2;
/// A DualSense's longest output report on Bluetooth, when Windows does not
/// say (the Bluetooth stream pads a refused write to it).
const DS5_BT_OUTPUT_LEN: usize = 547;

/// SDL's `DS5EffectsState_t` (`SDL_hidapi_ps5.c`, 3.4): the DualSense's
/// output report after its report id (USB) or its three Bluetooth header
/// bytes. `SDL_SendGamepadEffect` sends it as given, with the header and,
/// over Bluetooth, the CRC.
const DS5_EFFECTS_LEN: usize = 47;
/// `ucEnableBits1`, and its bits for the right and the left trigger's effect.
const DS5_ENABLE_BITS1: usize = 0;
const DS5_RIGHT_TRIGGER_ENABLE: u8 = 0x04;
const DS5_LEFT_TRIGGER_ENABLE: u8 = 0x08;
/// `rgucRightTriggerEffect[11]` and `rgucLeftTriggerEffect[11]`.
const DS5_RIGHT_TRIGGER: usize = 10;
const DS5_LEFT_TRIGGER: usize = 21;

/// `SDL_GamepadButton` by position (south: Xbox A, PlayStation cross), and
/// our bit for it. Not given to the title: misc, and the back buttons, which
/// press what `bindings.ini` says (`mnk::remapped`); the guide is
/// `chord::GUIDE` (the menu's alone, taken out before the title). FAVELA
/// (B20): the touchpad's click is View, as the HID readers have it.
const BUTTONS: [(c_int, u32); 20] = [
    (0, A), // south
    (1, B), // east
    (2, X), // west
    (3, Y), // north
    (4, VIEW),
    (6, MENU), // start
    (7, LEFT_STICK),
    (8, RIGHT_STICK),
    (9, LEFT_SHOULDER),
    (10, RIGHT_SHOULDER),
    (11, UP),
    (12, DOWN),
    (13, LEFT),
    (14, RIGHT),
    (5, GUIDE),
    (20, VIEW), // touchpad click
    (16, PADDLE_R1),
    (17, PADDLE_L1),
    (18, PADDLE_R2),
    (19, PADDLE_L2),
];
/// `SDL_GamepadButton`'s south, east, west and north, and the labels
/// (`SDL_GamepadButtonLabel`) a Nintendo-style pad has on south and west.
const SDL_GAMEPAD_BUTTON_SOUTH: c_int = 0;
const SDL_GAMEPAD_BUTTON_WEST: c_int = 2;
const SDL_GAMEPAD_BUTTON_LABEL_B: c_int = 2;
const SDL_GAMEPAD_BUTTON_LABEL_Y: c_int = 4;
/// Steam's virtual pad (Steam Input), by its USB ids.
const VALVE_VENDOR: u16 = 0x28DE;
const STEAM_VIRTUAL_PRODUCT: u16 = 0x11FF;
/// The waits before a pad SDL did not open is tried again (B29), then it
/// is left out while SDL lists it.
const OPEN_RETRY_S: [u64; 4] = [1, 2, 4, 8];
/// How often the joysticks are looked over for one without a mapping.
const UNMAPPED_EVERY: Duration = Duration::from_secs(2);
/// The mappings file a player may put beside `SDL3.dll` (M-C5; not shipped).
const MAPPINGS_FILE: &str = "gamecontrollerdb.txt";
/// `SDL_GamepadAxis`: left x and y, right x and y, left and right trigger.
const AXES: usize = 6;

/// SDL's hints for a process that is not SDL's app, set before it starts
/// (`SDL_hints.h`).
const HINTS: [(&CStr, &CStr); 3] = [
    // SDL would set the system timer to 1 ms for the process: the title's
    // timing would then differ with SDL3.dll there or not.
    (c"SDL_TIMER_RESOLUTION", c"0"),
    // SDL would turn SIGINT and SIGTERM into a quit event nobody here reads
    // (documented for POSIX; set wherever).
    (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
    // The pads are read whatever window has focus, as XInput reads them;
    // focus is the layer's to judge (the keyboard's).
    (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"),
];

type Gamepad = *mut c_void;
type Export = unsafe extern "system" fn() -> isize;

/// The SDL functions used, with their signatures from SDL 3.4's headers.
macro_rules! api {
    ($($field:ident: $name:literal => $ty:ty,)*) => {
        struct Api {
            $($field: $ty,)*
        }

        impl Api {
            fn bind(find: impl Fn(&CStr) -> Result<Export, String>) -> Result<Api, String> {
                Ok(Api {
                    $($field: {
                        let f = find($name)?;
                        // SAFETY: SDL's export of that name, of that signature.
                        unsafe { std::mem::transmute::<Export, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

api! {
    get_version: c"SDL_GetVersion" => unsafe extern "C" fn() -> c_int,
    set_main_ready: c"SDL_SetMainReady" => unsafe extern "C" fn(),
    set_hint: c"SDL_SetHint" => unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    init: c"SDL_Init" => unsafe extern "C" fn(u32) -> bool,
    quit: c"SDL_Quit" => unsafe extern "C" fn(),
    get_error: c"SDL_GetError" => unsafe extern "C" fn() -> *const c_char,
    free: c"SDL_free" => unsafe extern "C" fn(*mut c_void),
    set_joystick_events_enabled: c"SDL_SetJoystickEventsEnabled" => unsafe extern "C" fn(bool),
    set_gamepad_events_enabled: c"SDL_SetGamepadEventsEnabled" => unsafe extern "C" fn(bool),
    update_gamepads: c"SDL_UpdateGamepads" => unsafe extern "C" fn(),
    get_gamepads: c"SDL_GetGamepads" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    open_gamepad: c"SDL_OpenGamepad" => unsafe extern "C" fn(u32) -> Gamepad,
    close_gamepad: c"SDL_CloseGamepad" => unsafe extern "C" fn(Gamepad),
    gamepad_connected: c"SDL_GamepadConnected" => unsafe extern "C" fn(Gamepad) -> bool,
    get_gamepad_name: c"SDL_GetGamepadName" => unsafe extern "C" fn(Gamepad) -> *const c_char,
    get_gamepad_vendor: c"SDL_GetGamepadVendor" => unsafe extern "C" fn(Gamepad) -> u16,
    get_gamepad_type: c"SDL_GetGamepadType" => unsafe extern "C" fn(Gamepad) -> c_int,
    get_gamepad_button: c"SDL_GetGamepadButton" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    get_gamepad_axis: c"SDL_GetGamepadAxis" => unsafe extern "C" fn(Gamepad, c_int) -> i16,
    rumble_gamepad: c"SDL_RumbleGamepad" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
    set_gamepad_led: c"SDL_SetGamepadLED" => unsafe extern "C" fn(Gamepad, u8, u8, u8) -> bool,
    send_gamepad_effect: c"SDL_SendGamepadEffect" => unsafe extern "C" fn(Gamepad, *const c_void, c_int) -> bool,
}

/// SDL functions used when the DLL has them (SDL 3.2 and later; nothing
/// fails without them): a pad's HID path and how it is connected.
#[derive(Clone, Copy, Default)]
struct Optional {
    get_gamepad_path: Option<unsafe extern "C" fn(Gamepad) -> *const c_char>,
    get_gamepad_connection_state: Option<unsafe extern "C" fn(Gamepad) -> c_int>,
    /// C13 (F10 art, B5): the pad's power and its USB product id.
    get_gamepad_power_info: Option<unsafe extern "C" fn(Gamepad, *mut c_int) -> c_int>,
    get_gamepad_product: Option<unsafe extern "C" fn(Gamepad) -> u16>,
    /// FAVELA (M-C7): what is written on a button.
    get_gamepad_button_label: Option<unsafe extern "C" fn(Gamepad, c_int) -> c_int>,
    /// FAVELA (M-C5): the player's mappings file, and the joysticks SDL
    /// has no mapping for.
    add_gamepad_mappings_from_file: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    get_joysticks: Option<unsafe extern "C" fn(*mut c_int) -> *mut u32>,
    is_gamepad: Option<unsafe extern "C" fn(u32) -> bool>,
    get_joystick_name_for_id: Option<unsafe extern "C" fn(u32) -> *const c_char>,
    get_joystick_vendor_for_id: Option<unsafe extern "C" fn(u32) -> u16>,
    get_joystick_product_for_id: Option<unsafe extern "C" fn(u32) -> u16>,
    get_joystick_guid_for_id: Option<unsafe extern "C" fn(u32) -> SdlGuid>,
}

/// `SDL_GUID`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SdlGuid {
    data: [u8; 16],
}

impl Optional {
    /// The pad's device path, if SDL tells it.
    fn path(&self, gamepad: Gamepad) -> Option<String> {
        let f = self.get_gamepad_path?;
        // SAFETY: an open gamepad; SDL's string or null.
        Some(unsafe { text(f(gamepad)) }).filter(|p| !p.is_empty())
    }

    /// `SDL_JoystickConnectionState`, 0 (unknown) when SDL cannot say.
    fn connection(&self, gamepad: Gamepad) -> c_int {
        // SAFETY: an open gamepad.
        self.get_gamepad_connection_state.map_or(0, |f| unsafe { f(gamepad) })
    }

    /// The pad's power ([`power_of`]); not known when SDL cannot say.
    fn power(&self, gamepad: Gamepad) -> Power {
        let Some(f) = self.get_gamepad_power_info else { return Power::Unknown };
        let mut pct: c_int = -1;
        // SAFETY: an open gamepad and room for the percent.
        let state = unsafe { f(gamepad, &mut pct) };
        power_of(state, pct)
    }

    /// The pad's USB product id, 0 when SDL cannot say.
    fn product(&self, gamepad: Gamepad) -> u16 {
        // SAFETY: an open gamepad.
        self.get_gamepad_product.map_or(0, |f| unsafe { f(gamepad) })
    }

    /// FAVELA (M-C7): whether the pad has Nintendo's labels (B on the south
    /// button, Y on the west); not when SDL cannot say.
    fn nintendo_labels(&self, gamepad: Gamepad) -> bool {
        let Some(f) = self.get_gamepad_button_label else { return false };
        // SAFETY: an open gamepad and SDL's button numbers.
        let (south, west) = unsafe { (f(gamepad, SDL_GAMEPAD_BUTTON_SOUTH), f(gamepad, SDL_GAMEPAD_BUTTON_WEST)) };
        nintendo_layout(south, west)
    }

    /// FAVELA (M-C5): the joysticks SDL lists that are no gamepad to it
    /// (no mapping): id, name, vendor, product and GUID; none when SDL
    /// cannot say.
    fn unmapped(&self, api: &Api) -> Vec<(u32, String, u16, u16, String)> {
        let (Some(list), Some(is_gamepad)) = (self.get_joysticks, self.is_gamepad) else {
            return Vec::new();
        };
        let mut count = 0;
        // SAFETY: room for the count.
        let ids = unsafe { list(&mut count) };
        if ids.is_null() {
            return Vec::new();
        }
        // SAFETY: SDL's array of `count` ids, freed with SDL_free.
        let all = unsafe { std::slice::from_raw_parts(ids, count.max(0) as usize) }.to_vec();
        // SAFETY: as above.
        unsafe { (api.free)(ids.cast()) };
        all.into_iter()
            // SAFETY: ids SDL listed, asked on SDL's thread.
            .filter(|&id| !unsafe { is_gamepad(id) })
            .map(|id| {
                // SAFETY (each): an id SDL listed, asked on SDL's thread; its
                // name is SDL's string or null.
                let name = self.get_joystick_name_for_id.map(|f| unsafe { text(f(id)) }).unwrap_or_default();
                let vendor = self.get_joystick_vendor_for_id.map_or(0, |f| unsafe { f(id) });
                let product = self.get_joystick_product_for_id.map_or(0, |f| unsafe { f(id) });
                let guid = self
                    .get_joystick_guid_for_id
                    .map(|f| unsafe { f(id) }.data.iter().map(|b| format!("{b:02x}")).collect())
                    .unwrap_or_default();
                (id, name, vendor, product, guid)
            })
            .collect()
    }
}

/// FAVELA (M-C7): a pad whose south button says B and west says Y has
/// Nintendo's layout (A on the east, X on the north).
pub(crate) fn nintendo_layout(south_label: c_int, west_label: c_int) -> bool {
    south_label == SDL_GAMEPAD_BUTTON_LABEL_B && west_label == SDL_GAMEPAD_BUTTON_LABEL_Y
}

/// FAVELA (M-C7): `buttons` (by position) with A/B and X/Y swapped, so that
/// the button labelled A acts as A, when `swap` (a Nintendo-labelled pad
/// and the player's choice).
pub(crate) fn by_label(buttons: u32, swap: bool) -> u32 {
    if !swap {
        return buttons;
    }
    let moved = |from: u32, to: u32| if buttons & from != 0 { to } else { 0 };
    (buttons & !(A | B | X | Y)) | moved(A, B) | moved(B, A) | moved(X, Y) | moved(Y, X)
}

/// FAVELA (M-C4): what goes through SDL to a pad of SDL's type `kind`: its
/// light bar, and its trigger effects (with the speaker's route). The
/// DualSense both, the DualShock 4 the light alone, any other neither.
pub(crate) fn effects_of(kind: c_int) -> (bool, bool) {
    match kind {
        SDL_GAMEPAD_TYPE_PS5 => (true, true),
        SDL_GAMEPAD_TYPE_PS4 => (true, false),
        _ => (false, false),
    }
}

/// FAVELA (M-C6): Steam's virtual pad (Steam Input between the pad and the game).
pub(crate) fn is_steam_virtual(vendor: u16, product: u16) -> bool {
    vendor == VALVE_VENDOR && product == STEAM_VIRTUAL_PRODUCT
}

/// FAVELA (B29): a pad SDL did not open: tried again after each of
/// [`OPEN_RETRY_S`], then left out while SDL lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OpenRetry {
    pub(crate) failures: u32,
    pub(crate) next_at: Option<Instant>,
}

impl OpenRetry {
    /// It failed (again) at `now`: true while it is tried again (then at
    /// [`OpenRetry::next_at`]), false once given up.
    pub(crate) fn failed(&mut self, now: Instant) -> bool {
        let wait = OPEN_RETRY_S.get(self.failures as usize).copied();
        self.failures += 1;
        self.next_at = wait.map(|s| now + Duration::from_secs(s));
        wait.is_some()
    }

    /// Whether it is to be tried at `now`.
    pub(crate) fn due(&self, now: Instant) -> bool {
        self.next_at.is_some_and(|at| now >= at)
    }

    /// Whether this failure is one the log says: the first and the last.
    pub(crate) fn said(&self) -> bool {
        self.failures == 1 || self.next_at.is_none()
    }
}

impl Api {
    /// `SDL3.dll` from `LARP_SDL_PATH`'s folder or the executable's, and its
    /// path.
    fn load() -> Result<(Api, Optional, PathBuf), String> {
        let folder = match std::env::var_os("LARP_SDL_PATH").filter(|p| !p.is_empty()) {
            Some(folder) => PathBuf::from(folder),
            None => std::env::current_exe()
                .map_err(|e| format!("no SDL3.dll: the executable's folder is not known ({e})"))?
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default(),
        };
        let path = folder.join("SDL3.dll");
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!(
                "SDL3.dll not loaded from {} ({}; LARP_SDL_PATH names its folder)",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let api = Api::bind(|name| {
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .ok_or_else(|| format!("{} has no {}", path.display(), name.to_string_lossy()))
        })?;
        // SAFETY: a loaded module and terminated names; each export, when
        // there, has that signature in SDL 3.2's headers.
        let optional = unsafe {
            Optional {
                get_gamepad_path: GetProcAddress(module, c"SDL_GetGamepadPath".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad) -> *const c_char>(f)),
                get_gamepad_connection_state: GetProcAddress(
                    module,
                    c"SDL_GetGamepadConnectionState".as_ptr().cast(),
                )
                .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad) -> c_int>(f)),
                get_gamepad_power_info: GetProcAddress(module, c"SDL_GetGamepadPowerInfo".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad, *mut c_int) -> c_int>(f)),
                get_gamepad_product: GetProcAddress(module, c"SDL_GetGamepadProduct".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad) -> u16>(f)),
                get_gamepad_button_label: GetProcAddress(module, c"SDL_GetGamepadButtonLabel".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad, c_int) -> c_int>(f)),
                add_gamepad_mappings_from_file: GetProcAddress(module, c"SDL_AddGamepadMappingsFromFile".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(*const c_char) -> c_int>(f)),
                get_joysticks: GetProcAddress(module, c"SDL_GetJoysticks".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(*mut c_int) -> *mut u32>(f)),
                is_gamepad: GetProcAddress(module, c"SDL_IsGamepad".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(u32) -> bool>(f)),
                get_joystick_name_for_id: GetProcAddress(module, c"SDL_GetJoystickNameForID".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(u32) -> *const c_char>(f)),
                get_joystick_vendor_for_id: GetProcAddress(module, c"SDL_GetJoystickVendorForID".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(u32) -> u16>(f)),
                get_joystick_product_for_id: GetProcAddress(module, c"SDL_GetJoystickProductForID".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(u32) -> u16>(f)),
                get_joystick_guid_for_id: GetProcAddress(module, c"SDL_GetJoystickGUIDForID".as_ptr().cast())
                    .map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(u32) -> SdlGuid>(f)),
            }
        };
        Ok((api, optional, path))
    }

    /// SDL's message for the last error on this thread.
    fn error(&self) -> String {
        // SAFETY: SDL's own string, valid until its next call on this thread.
        unsafe { text((self.get_error)()) }
    }

    /// The pads SDL lists now, in the order they connected; `None` when SDL
    /// fails to say.
    fn gamepads(&self) -> Option<Vec<u32>> {
        let mut count = 0;
        // SAFETY: room for the count.
        let list = unsafe { (self.get_gamepads)(&mut count) };
        if list.is_null() {
            return None;
        }
        // SAFETY: SDL's array of `count` ids, freed with SDL_free.
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        // SAFETY: as above.
        unsafe { (self.free)(list.cast()) };
        Some(ids)
    }
}

/// A C string of SDL's, or "" for none.
///
/// # Safety
/// `s` is null or a terminated string.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        // SAFETY: the caller's.
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

/// A slot's pad as the poll reads it.
#[derive(Clone, Copy)]
struct Snapshot {
    /// SDL's id of the pad, so that another pad in the slot is seen anew.
    id: u32,
    /// A DualSense, DualShock 4 or other PlayStation pad.
    playstation: bool,
    state: PadState,
    /// What is down, in [`Packets`]' layout.
    down: u32,
    /// The changes of the slot's state the thread has seen.
    changes: u32,
}

/// Between the thread and the source.
struct Shared {
    pads: Mutex<[Option<Snapshot>; PADS]>,
    /// The motor speeds the title asked for last per slot (low, high) that
    /// the thread has not sent yet.
    rumble: Mutex<[Option<(u16, u16)>; PADS]>,
}

/// The source: SDL's pads, the keyboard as with XInput.
pub(super) struct Sdl {
    shared: Arc<Shared>,
    packets: Packets,
    /// Each slot's pad (SDL's id) at the last poll, for the device in use.
    watch: [Option<(u32, device::PadWatch)>; PADS],
    /// Whether the player used each at that poll (B26: a drifting stick is no use).
    used: [bool; PADS],
    /// When a PlayStation pad was last used (`pad_in_use`).
    playstation_used: Option<u64>,
}

impl Sdl {
    /// Which device the player uses, by what each pad shows at this poll:
    /// a PlayStation pad, or another; a virtual Xbox copy of a PlayStation
    /// pad (Steam Input, DS4Windows) that moves with it is not another.
    fn notice(&mut self, pads: &[Option<Snapshot>; PADS]) {
        let (mut playstation, mut other, mut playstation_stirred) = (false, false, false);
        self.used = [false; PADS];
        for ((watch, used), pad) in self.watch.iter_mut().zip(&mut self.used).zip(pads) {
            let Some(pad) = pad else {
                *watch = None;
                continue;
            };
            if !matches!(watch, Some((id, _)) if *id == pad.id) {
                *watch = Some((pad.id, device::PadWatch::default()));
            }
            let Some((_, seen)) = watch else {
                continue;
            };
            let read = seen.read(&pad.state);
            if read.stirred {
                device::pad_stirred(now());
                mnk::pad_used();
                playstation_stirred |= pad.playstation;
            }
            *used = read.used;
            if read.used {
                *(if pad.playstation { &mut playstation } else { &mut other }) = true;
            }
        }
        let now_ms = now() / 1000;
        // While the PlayStation pad is in hand, a virtual copy of it moving
        // too is not another pad.
        if playstation_stirred {
            self.playstation_used = Some(now_ms);
        }
        if let Some(used) = pad_in_use(playstation, other, now_ms, &mut self.playstation_used) {
            note_used(used);
        }
    }
}

impl Source for Sdl {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        // Every slot at once, at the first slot's read of each poll.
        if slot == 0 {
            let pads = *lock(&self.shared.pads);
            self.notice(&pads);
        }
        let Some(pad) = lock(&self.shared.pads)[slot] else {
            self.packets.gone(slot);
            return None;
        };
        self.packets.read(slot, pad.changes, pad.down, self.used[slot]);
        Some(pad.state)
    }

    fn keys(&mut self) -> Vec<KeyState> {
        host::keys()
    }

    /// Leaves the speeds for the thread, which owns SDL.
    fn rumbler(&self) -> Rumbler {
        let shared = self.shared.clone();
        // FAVELA (M-C2): at the F10 menu's strength.
        Box::new(move |slot, low, high| lock(&shared.rumble)[slot] = Some(playstation::live::scale_rumble((low, high))))
    }
}

/// FAVELA: the PlayStation pads open in SDL now (`device::sdl_playstation`).
static PLAYSTATION_LISTED: AtomicU32 = AtomicU32::new(0);

/// Whether SDL has a PlayStation pad open, over USB or Bluetooth
/// (`super::playstation_pad_present`).
pub(super) fn playstation_listed() -> bool {
    PLAYSTATION_LISTED.load(Ordering::Relaxed) != 0
}

/// Contract C9 (F10 input plan, 16/12; M-C3): a pad SDL has open, for the
/// F10 menu's list of pads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadInfo {
    /// Its slot (0 to `PADS - 1`).
    pub slot: usize,
    pub name: String,
    /// What it is ("DualSense", "Xbox", "Switch Pro", ...).
    pub kind: String,
    /// Over Bluetooth (else USB, or not known).
    pub wireless: bool,
    /// Its battery, in percent; `None`: wired or not known.
    pub battery: Option<u8>,
    /// Contract C13 (F10 art, 17/12): how it is powered, for its battery's
    /// picture. By default from `battery` ([`PadInfo::new`]); P2/B tell
    /// wired and charging apart where SDL says so.
    pub power: Power,
    /// Contract C13: its family, for its picture and the hints' buttons.
    /// By default from `kind`.
    pub family: PadFamily,
}

/// Contract C13: how a pad is powered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Power {
    #[default]
    Unknown,
    /// On a cable, with no battery to tell.
    Wired,
    /// Charging, at this percent if known.
    Charging(Option<u8>),
    /// On its battery, at this percent.
    Battery(u8),
}

/// Contract C13: a pad's family (its picture, its buttons' names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadFamily {
    Xbox,
    DualSense,
    DualSenseEdge,
    DualShock4,
    SwitchPro,
    #[default]
    Generic,
}

impl PadFamily {
    /// The family of a pad SDL calls `kind` ("DualSense", "Xbox", ...).
    pub fn of_kind(kind: &str) -> PadFamily {
        let k = kind.to_ascii_lowercase();
        if k.contains("edge") {
            PadFamily::DualSenseEdge
        } else if k.contains("dualsense") || k.contains("ps5") {
            PadFamily::DualSense
        } else if k.contains("dualshock") || k.contains("ps4") {
            PadFamily::DualShock4
        } else if k.contains("switch") {
            PadFamily::SwitchPro
        } else if k.contains("xbox") {
            PadFamily::Xbox
        } else {
            PadFamily::Generic
        }
    }
}

impl PadInfo {
    /// A pad as SDL tells it, its power and family taken from `battery` and
    /// `kind` as before C13: `Some(p)` is `Battery(p)`, anything else
    /// `Unknown`.
    pub fn new(slot: usize, name: String, kind: String, wireless: bool, battery: Option<u8>) -> PadInfo {
        let power = battery.map_or(Power::Unknown, Power::Battery);
        let family = PadFamily::of_kind(&kind);
        PadInfo { slot, name, kind, wireless, battery, power, family }
    }
}

/// `SDL_PowerState` (SDL 3.4's `SDL_power.h`).
const SDL_POWERSTATE_ERROR: c_int = -1;
const SDL_POWERSTATE_UNKNOWN: c_int = 0;
const SDL_POWERSTATE_ON_BATTERY: c_int = 1;
const SDL_POWERSTATE_NO_BATTERY: c_int = 2;
const SDL_POWERSTATE_CHARGING: c_int = 3;
const SDL_POWERSTATE_CHARGED: c_int = 4;

/// `SDL_GamepadType` (SDL 3.4's `SDL_gamepad.h`) the families tell apart.
const SDL_GAMEPAD_TYPE_XBOX360: c_int = 2;
const SDL_GAMEPAD_TYPE_XBOXONE: c_int = 3;
const SDL_GAMEPAD_TYPE_PS4: c_int = 5;
const SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_PRO: c_int = 7;
/// Sony's vendor and the DualSense Edge's product (USB ids).
const SONY_VENDOR: u16 = 0x054C;
const DUALSENSE_EDGE_PRODUCT: u16 = 0x0DF2;

/// How often the thread asks SDL for the pads' power again (it is cheap,
/// but the battery moves slowly).
const POWER_EVERY: Duration = Duration::from_secs(2);

/// C13 (F10 art, B5): a pad's power as SDL's `SDL_GetGamepadPowerInfo`
/// says it (`state`, and `pct`, -1 when not known).
pub(crate) fn power_of(state: c_int, pct: c_int) -> Power {
    let pct = u8::try_from(pct).ok().map(|p| p.min(100));
    match state {
        SDL_POWERSTATE_ON_BATTERY => pct.map_or(Power::Unknown, Power::Battery),
        SDL_POWERSTATE_CHARGING => Power::Charging(pct),
        SDL_POWERSTATE_NO_BATTERY | SDL_POWERSTATE_CHARGED => Power::Wired,
        SDL_POWERSTATE_ERROR | SDL_POWERSTATE_UNKNOWN => Power::Unknown,
        _ => Power::Unknown,
    }
}

/// C13 (B5): a pad's family by SDL's type and its USB ids (the DualSense
/// Edge is a DualSense to SDL's type).
pub(crate) fn family_of(kind: c_int, vendor: u16, product: u16) -> PadFamily {
    match kind {
        SDL_GAMEPAD_TYPE_PS5 if vendor == SONY_VENDOR && product == DUALSENSE_EDGE_PRODUCT => PadFamily::DualSenseEdge,
        SDL_GAMEPAD_TYPE_PS5 => PadFamily::DualSense,
        SDL_GAMEPAD_TYPE_PS4 => PadFamily::DualShock4,
        SDL_GAMEPAD_TYPE_XBOX360 | SDL_GAMEPAD_TYPE_XBOXONE => PadFamily::Xbox,
        SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_PRO => PadFamily::SwitchPro,
        _ => PadFamily::Generic,
    }
}

impl PadFamily {
    /// Its name as [`PadInfo::kind`] has it ([`PadFamily::of_kind`] reads it back).
    pub fn kind(self) -> &'static str {
        match self {
            PadFamily::Xbox => "Xbox",
            PadFamily::DualSense => "DualSense",
            PadFamily::DualSenseEdge => "DualSense Edge",
            PadFamily::DualShock4 => "DualShock 4",
            PadFamily::SwitchPro => "Switch Pro",
            PadFamily::Generic => "Generic",
        }
    }
}

/// C13 (B5): the battery's notice, once a limit: [`BatteryWatch::step`].
const LOW_AT: u8 = 25;
const EMPTY_AT: u8 = 5;
/// A notice is given again once the battery rose this far above its limit
/// (or the pad charges).
const REARM_ABOVE: u8 = 10;

/// C13 (B5): when a pad's battery is told low (at [`LOW_AT`] %) or empty
/// (at [`EMPTY_AT`] %): once each, until it rose [`REARM_ABOVE`] points
/// above the limit or the pad charges or is wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct BatteryWatch {
    low_told: bool,
    empty_told: bool,
}

impl BatteryWatch {
    /// The pad's power now: the notice to give, if any.
    pub(crate) fn step(&mut self, power: Power) -> Option<larp_gpu::menu::BatteryNotice> {
        use larp_gpu::menu::BatteryNotice;
        let Power::Battery(p) = power else {
            if matches!(power, Power::Charging(_) | Power::Wired) {
                *self = BatteryWatch::default();
            }
            return None;
        };
        if p >= LOW_AT + REARM_ABOVE {
            self.low_told = false;
        }
        if p >= EMPTY_AT + REARM_ABOVE {
            self.empty_told = false;
        }
        if p <= EMPTY_AT && !self.empty_told {
            // (Empty says low too: no second card for the same fall.)
            self.empty_told = true;
            self.low_told = true;
            return Some(BatteryNotice::Empty);
        }
        if p <= LOW_AT && !self.low_told {
            self.low_told = true;
            return Some(BatteryNotice::Low(p));
        }
        None
    }
}

/// The pads SDL has open, as the F10 menu lists them (kept by SDL's thread).
static PADS_INFO: Mutex<[Option<PadInfo>; PADS]> = Mutex::new([const { None }; PADS]);

/// Contract C9: the pads SDL has open, by slot, with their family and
/// power (C13, B5); none without SDL.
pub fn pads_info() -> Vec<PadInfo> {
    lock(&PADS_INFO).iter().flatten().cloned().collect()
}

/// FAVELA (M-C6): Steam's virtual pads SDL has open.
static STEAM_VIRTUAL: AtomicU32 = AtomicU32::new(0);

/// Contract C9 (M-C6): Steam's virtual pad (0x28DE:0x11FF) is open: Steam
/// Input stands between the pad and the game (said once in the log).
pub fn steam_virtual() -> bool {
    STEAM_VIRTUAL.load(Ordering::Relaxed) != 0
}

/// Contract C9 (M-C7): A/B and X/Y follow what a Nintendo-labelled pad
/// (Switch Pro, 8BitDo in Switch mode) has written on them, rather than
/// where they are (off by default, as before).
static LABEL_SWAP: AtomicBool = AtomicBool::new(false);

/// Contract C9: whether A/B and X/Y follow the pad's labels.
pub fn set_label_swap(on: bool) {
    LABEL_SWAP.store(on, Ordering::Relaxed);
}

/// FAVELA: the game is ending ([`stop_effects`]): the thread releases the
/// DualSense triggers and stops the motors, and sends nothing else.
static ENDING: AtomicBool = AtomicBool::new(false);

/// The game is ending: with its next tick (within a few milliseconds) the
/// thread releases the adaptive triggers of the DualSense pads SDL has open
/// and stops every pad's motors. Whether SDL has a PlayStation pad open
/// (then the caller waits a moment for it).
pub(super) fn stop_effects() -> bool {
    ENDING.store(true, Ordering::Release);
    playstation_listed()
}

/// The `DS5EffectsState_t` that sets the trigger effects in `triggers` (a
/// trigger with no effect, mode 0, is left out: its enable bit stays off
/// and the pad keeps what it has); `None` when neither has one. Nothing
/// else is enabled: the motors and the light bar stay as SDL set them.
fn ds5_trigger_effects(triggers: Triggers) -> Option<[u8; DS5_EFFECTS_LEN]> {
    let mut effects = [0u8; DS5_EFFECTS_LEN];
    if triggers.right[0] != 0 {
        effects[DS5_ENABLE_BITS1] |= DS5_RIGHT_TRIGGER_ENABLE;
        effects[DS5_RIGHT_TRIGGER..DS5_RIGHT_TRIGGER + 11].copy_from_slice(&triggers.right);
    }
    if triggers.left[0] != 0 {
        effects[DS5_ENABLE_BITS1] |= DS5_LEFT_TRIGGER_ENABLE;
        effects[DS5_LEFT_TRIGGER..DS5_LEFT_TRIGGER + 11].copy_from_slice(&triggers.left);
    }
    (effects[DS5_ENABLE_BITS1] != 0).then_some(effects)
}

/// The effects that take a pad from the trigger effects it was sent
/// (`None`: none yet) to `wanted`; `None` when nothing is to be sent. A
/// trigger whose effect ends is released (`effect_off`, as the HID readers
/// do); the first report releases each trigger the title has no effect on,
/// so no resistance an earlier session left stays.
fn trigger_report(sent: Option<Triggers>, wanted: Triggers) -> Option<[u8; DS5_EFFECTS_LEN]> {
    let outgoing = match sent {
        Some(sent) if sent == wanted => return None,
        Some(sent) => playstation::resolve_trigger_transition(sent, wanted),
        None => {
            let or_off = |effect: playstation::Trigger| {
                if effect[0] != 0 { effect } else { playstation::effect_off() }
            };
            Triggers {
                left: or_off(wanted.left),
                right: or_off(wanted.right),
            }
        }
    };
    ds5_trigger_effects(outgoing)
}

/// The speeds to hand `SDL_RumbleGamepad` for `speeds`. SDL drops a call
/// with the speeds it has (it only moves their end) and sends nothing to
/// the pad; when the rumble must reach the pad again (`due`: after a trigger
/// effect, whose report has no rumble bits) and SDL has these speeds
/// (`last`), a speed differing only below what the pad takes goes instead:
/// the PS5 driver keeps `>> 8`, so the motors run as asked and SDL sends
/// them in a whole report. Never 0, 0 (a stop) when `speeds` is not.
fn rumble_out(due: bool, last: Option<(u16, u16)>, speeds: (u16, u16)) -> (u16, u16) {
    if !due || speeds == (0, 0) || last != Some(speeds) {
        return speeds;
    }
    let (low, high) = speeds;
    if low > 1 {
        (low ^ 1, high)
    } else if high > 1 {
        (low, high ^ 1)
    } else {
        // Both below 2 (the motors still): 2 or 3, still below 256.
        (low ^ 2, high)
    }
}

/// The light bar colour to send: `wanted` when it is one the pad was not
/// sent last; `None` leaves the light as it is.
fn light_due(sent: Option<[u8; 3]>, wanted: Option<[u8; 3]>) -> Option<[u8; 3]> {
    wanted.filter(|colour| sent != Some(*colour))
}

/// FAVELA: the `DS5EffectsState_t` that gives a DualSense the audio route
/// `wanted` (the speaker's volume, path and preamp, or the jack back, as
/// the pad readers set it: `playstation::apply_route`), when it is not the
/// one it was given last; `None` leaves the route as it is. Nothing else is
/// enabled: motors, triggers and light stay as they are.
fn route_report(sent: Option<SpeakerRoute>, wanted: Option<SpeakerRoute>) -> Option<[u8; DS5_EFFECTS_LEN]> {
    let wanted = wanted.filter(|route| sent != Some(*route))?;
    let mut effects = [0u8; DS5_EFFECTS_LEN];
    playstation::apply_route(&mut effects, 0, wanted);
    Some(effects)
}

/// What a DualSense SDL owns was sent through SDL.
#[derive(Default)]
struct Effects {
    /// The trigger effects it has; `None` until the first report.
    triggers: Option<Triggers>,
    /// The light bar colour it was given last.
    light: Option<[u8; 3]>,
    /// The audio route it was given last (only a pad with a Bluetooth
    /// stream, [`Pad::bt_audio`], is given one).
    route: Option<SpeakerRoute>,
    /// A refused send is tried again after 80 ms, then twice as long each
    /// time up to 2 s.
    retry: OutputRetry,
    retry_at: Option<Instant>,
    /// SDL refused an effect for it (said once).
    refused: bool,
}

/// Starts SDL on a thread of its own and, once its gamepads run and the pads
/// there are open, the source over them; why not, when it does not start.
pub(super) fn start() -> Result<Box<dyn Source>, String> {
    let shared = Arc::new(Shared {
        pads: Mutex::new([None; PADS]),
        rumble: Mutex::new([None; PADS]),
    });
    // Unbuffered: a thread that starts after the wait gave up finds no one
    // to tell, and stops SDL.
    let (ready, started) = std::sync::mpsc::sync_channel(0);
    let theirs = shared.clone();
    std::thread::spawn(move || {
        larp_tracy::thread_name("gameinput: sdl");
        run(ready, &theirs);
    });
    match started.recv_timeout(START_WAIT) {
        Ok(Ok(what)) => {
            tracing::info!("host pads: from {what}");
            Ok(Box::new(Sdl {
                shared,
                packets: Packets::default(),
                watch: [None; PADS],
                used: [false; PADS],
                playstation_used: None,
            }))
        }
        Ok(Err(why)) => Err(why),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "SDL's gamepads did not start within {} s",
            START_WAIT.as_secs()
        )),
        Err(RecvTimeoutError::Disconnected) => Err("SDL's thread ended before SDL started".into()),
    }
}

/// SDL loaded, its hints set and its gamepads started.
fn sdl() -> Result<(Api, Optional, String), String> {
    let (api, optional, path) = Api::load()?;
    // SAFETY: SDL's functions, called on the one thread that calls SDL, with
    // terminated strings.
    unsafe {
        // SDL_Init refuses a process whose entry point is not SDL's without it.
        (api.set_main_ready)();
        for (name, value) in HINTS {
            (api.set_hint)(name.as_ptr(), value.as_ptr());
        }
        if !(api.init)(SDL_INIT_GAMEPAD) {
            let why = api.error();
            (api.quit)();
            return Err(format!("SDL's gamepads did not start: {why}"));
        }
        // Nothing reads SDL's events here: the state is read from the pads.
        (api.set_joystick_events_enabled)(false);
        (api.set_gamepad_events_enabled)(false);
    }
    // FAVELA (M-C5): the player's own mappings, beside SDL3.dll, if any.
    let file = path.with_file_name(MAPPINGS_FILE);
    if file.is_file() {
        match (optional.add_gamepad_mappings_from_file, std::ffi::CString::new(file.to_string_lossy().as_bytes())) {
            (Some(add), Ok(name)) => {
                // SAFETY: SDL's call on its thread, with a terminated path.
                let added = unsafe { add(name.as_ptr()) };
                if added < 0 {
                    tracing::warn!(file = %file.display(), "host pads: {MAPPINGS_FILE} not read: {}", api.error());
                } else {
                    tracing::info!(file = %file.display(), added, "host pads: SDL mappings from {MAPPINGS_FILE}");
                }
            }
            _ => tracing::warn!(file = %file.display(), "host pads: {MAPPINGS_FILE} is there but this SDL3.dll cannot read it"),
        }
    }
    // SAFETY: as above.
    let version = unsafe { (api.get_version)() };
    let what = format!(
        "SDL {}.{}.{} ({})",
        version / 1_000_000,
        version / 1000 % 1000,
        version % 1000,
        path.display()
    );
    Ok((api, optional, what))
}

/// A pad SDL opened, in a slot.
struct Pad {
    id: u32,
    gamepad: Gamepad,
    name: String,
    /// A PlayStation pad (`device::sdl_playstation`).
    playstation: bool,
    /// A DualSense (`SDL_GAMEPAD_TYPE_PS5`): its trigger effects and light
    /// bar go through SDL ([`Effects`]).
    dualsense: bool,
    /// FAVELA (M-C4): a DualShock 4: its light bar goes through SDL.
    ds4: bool,
    /// FAVELA (M-C7): Nintendo's labels on its face buttons.
    nintendo: bool,
    /// FAVELA (M-C6): Steam's virtual pad.
    steam_virtual: bool,
    raw: Raw,
    /// The speeds being held, as SDL was last given them, and when.
    rumble: Option<((u16, u16), Instant)>,
    /// The held speeds go out again at the next tick, to the pad itself
    /// ([`rumble_out`]: after a trigger effect, whose report has no rumble
    /// bits).
    rumble_due: bool,
    effects: Effects,
    /// FAVELA: a DualSense on Bluetooth with the Bluetooth audio stream
    /// running for it: its connection id in `super::playstation`'s list
    /// ([`playstation::adopt`]) and its HID path.
    bt_audio: Option<(u64, Vec<u16>)>,
    /// C13 (F10 art, B5): the pad as the F10 menu lists it ([`PADS_INFO`]),
    /// and its battery's notices.
    info: PadInfo,
    battery: BatteryWatch,
}

/// A pad's state as SDL gives it: our button bits, the axes.
#[derive(Clone, Copy, Default, PartialEq)]
struct Raw {
    buttons: u32,
    axes: [i16; AXES],
}

impl Raw {
    /// `swap`: A/B and X/Y by their labels ([`by_label`]).
    fn read(api: &Api, gamepad: Gamepad, swap: bool) -> Raw {
        // SAFETY: an open gamepad and SDL's button and axis numbers.
        unsafe {
            Raw {
                buttons: by_label(
                    BUTTONS
                        .iter()
                        .filter(|&&(button, _)| (api.get_gamepad_button)(gamepad, button))
                        .fold(0, |all, (_, bit)| all | bit),
                    swap,
                ),
                axes: std::array::from_fn(|axis| (api.get_gamepad_axis)(gamepad, axis as c_int)),
            }
        }
    }

    /// Raw values, no dead zone, as XInput's (`host::convert`): sticks -1
    /// to 1 with up positive (SDL's y is positive down), triggers 0 to 1.
    fn state(&self) -> PadState {
        let [
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
        ] = self.axes.map(f32::from);
        // (FAVELA, 20/12: SDL gives a PlayStation pad's middle, 128 of 255, as 128 of 32767; it is 0.)
        let stick = |v: f32| if v.abs() <= 128.0 { 0.0 } else { (v / 32767.0).clamp(-1.0, 1.0) };
        let trigger = |v: f32| (v / 32767.0).clamp(0.0, 1.0);
        PadState {
            buttons: self.buttons,
            left_trigger: trigger(left_trigger),
            right_trigger: trigger(right_trigger),
            left_x: stick(left_x),
            left_y: stick(-left_y),
            right_x: stick(right_x),
            right_y: stick(-right_y),
        }
    }

    /// What is down, in [`Packets`]' layout: XInput's button bits, the
    /// triggers past half way above them.
    fn down(&self) -> u32 {
        u32::from(host::xinput_buttons(self.buttons))
            | u32::from(self.axes[4] >= TRIGGER_DOWN) << 16
            | u32::from(self.axes[5] >= TRIGGER_DOWN) << 17
    }
}

/// What the thread keeps across ticks.
struct Thread<'a> {
    api: Api,
    optional: Optional,
    shared: &'a Shared,
    pads: [Option<Pad>; PADS],
    /// Per slot, the changes of its state seen, a pad coming counting as
    /// one: it only rises, whichever pad is in the slot.
    changes: [u32; PADS],
    /// Pads SDL did not open (B29): tried again a few times, then left out
    /// while it lists them.
    refused: Vec<(u32, OpenRetry)>,
    /// FAVELA (M-C5): joysticks without a mapping already said, and when
    /// they were last looked for.
    unmapped_said: Vec<u32>,
    unmapped_at: Instant,
    /// SDL refused a rumble (said once).
    rumble_refused: bool,
    /// C13 (B5): when the pads' power was last asked for.
    power_at: Instant,
}

/// The thread that owns SDL: starts it, tells `ready` how it went, then
/// ticks for as long as the process runs.
fn run(ready: SyncSender<Result<String, String>>, shared: &Shared) {
    let (api, optional, what) = match sdl() {
        Ok(started) => started,
        Err(why) => {
            let _ = ready.send(Err(why));
            return;
        }
    };
    let mut thread = Thread {
        api,
        optional,
        shared,
        pads: [const { None }; PADS],
        changes: [0; PADS],
        refused: Vec::new(),
        unmapped_said: Vec::new(),
        unmapped_at: Instant::now(),
        rumble_refused: false,
        power_at: Instant::now(),
    };
    // The first poll sees the pads there are.
    thread.tick();
    if ready.send(Ok(what)).is_err() {
        thread.stop();
        return;
    }
    loop {
        std::thread::sleep(TICK);
        thread.tick();
    }
}

impl Thread<'_> {
    fn tick(&mut self) {
        pump();
        // SAFETY: SDL's call, on its thread.
        unsafe { (self.api.update_gamepads)() };
        self.plug();
        self.read();
        self.effects();
        self.rumble();
        self.power();
        self.unmapped();
    }

    /// FAVELA (M-C5): every [`UNMAPPED_EVERY`], a joystick SDL lists that is
    /// no gamepad to it (no mapping: not read) said once in the log, with
    /// what a `gamecontrollerdb.txt` line needs.
    fn unmapped(&mut self) {
        if self.unmapped_at.elapsed() < UNMAPPED_EVERY {
            return;
        }
        self.unmapped_at = Instant::now();
        let now = self.optional.unmapped(&self.api);
        self.unmapped_said.retain(|id| now.iter().any(|(n, ..)| n == id));
        for (id, name, vendor, product, guid) in now {
            if self.unmapped_said.contains(&id) {
                continue;
            }
            self.unmapped_said.push(id);
            tracing::warn!(
                id,
                vid_pid = %format!("{vendor:04x}:{product:04x}"),
                guid = %guid,
                "host pads: a controller SDL has no mapping for is not read ({MAPPINGS_FILE} beside SDL3.dll can add one): {name}"
            );
        }
    }

    /// C13 (F10 art, B5): every [`POWER_EVERY`], the pads' power asked for
    /// again, kept for the F10 menu ([`pads_info`]), and a battery running
    /// low told once ([`BatteryWatch`], `larp_gpu::menu::battery_notice`).
    fn power(&mut self) {
        if self.power_at.elapsed() < POWER_EVERY {
            return;
        }
        self.power_at = Instant::now();
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else { continue };
            let power = self.optional.power(pad.gamepad);
            if let Some(notice) = pad.battery.step(power) {
                tracing::info!(slot, ?notice, "host pads: battery low: {}", pad.name);
                larp_gpu::menu::battery_notice(slot, notice);
            }
            if pad.info.power != power {
                pad.info.power = power;
                pad.info.battery = match power {
                    Power::Battery(p) | Power::Charging(Some(p)) => Some(p),
                    _ => None,
                };
                lock(&PADS_INFO)[slot] = Some(pad.info.clone());
            }
        }
    }

    /// The DualSense pads' trigger effects and light bar, as
    /// `super::playstation` keeps them, sent when they changed (once the
    /// game is ending: the triggers released, the light left).
    ///
    /// FAVELA: once the game is ending the light goes back to the player's
    /// colour or the default blue (B19, `playstation::exit_light`); a
    /// DualShock 4 gets the light alone (M-C4).
    fn effects(&mut self) {
        if !self.pads.iter().flatten().any(|pad| pad.dualsense || pad.ds4) {
            return;
        }
        let ending = ENDING.load(Ordering::Acquire);
        let (triggers, light) = if ending {
            (Triggers::default(), Some(playstation::exit_light()))
        } else {
            (playstation::triggers(), playstation::lightbar_now())
        };
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad.as_mut().filter(|pad| pad.dualsense || pad.ds4) else {
                continue;
            };
            let effects = &mut pad.effects;
            // Once the game is ending the release goes at once: the process
            // waits only a moment for it, not for a retry after a refusal.
            if !ending && effects.retry_at.is_some_and(|at| Instant::now() < at) {
                continue;
            }
            let mut refused = false;
            if pad.dualsense && effects.triggers != Some(triggers) {
                match trigger_report(effects.triggers, triggers) {
                    Some(report) => {
                        // SAFETY: an open gamepad and a whole DS5EffectsState_t.
                        let sent = unsafe {
                            (self.api.send_gamepad_effect)(
                                pad.gamepad,
                                report.as_ptr().cast(),
                                report.len() as c_int,
                            )
                        };
                        if sent {
                            effects.triggers = Some(triggers);
                            pad.rumble_due = pad.rumble.is_some();
                        } else {
                            refused = true;
                        }
                    }
                    None => effects.triggers = Some(triggers),
                }
            }
            if let Some([red, green, blue]) = light_due(effects.light, light) {
                // SAFETY: an open gamepad.
                if unsafe { (self.api.set_gamepad_led)(pad.gamepad, red, green, blue) } {
                    effects.light = light;
                } else {
                    refused = true;
                }
            }
            // The audio route the Bluetooth stream wants (the speaker while
            // it plays, the jack back at the end).
            if let Some((id, _)) = &pad.bt_audio {
                let wanted = playstation::route_wanted(*id);
                if let Some(report) = route_report(effects.route, wanted) {
                    // SAFETY: an open gamepad and a whole DS5EffectsState_t.
                    let sent = unsafe {
                        (self.api.send_gamepad_effect)(pad.gamepad, report.as_ptr().cast(), report.len() as c_int)
                    };
                    if sent {
                        tracing::info!(slot, route = ?wanted, "DualSense Bluetooth audio: audio route sent through SDL");
                        effects.route = wanted;
                        pad.rumble_due = pad.rumble.is_some();
                    } else {
                        refused = true;
                    }
                }
            }
            if !refused {
                effects.retry_at = None;
                effects.retry.sent();
                continue;
            }
            if !effects.refused {
                effects.refused = true;
                tracing::warn!(
                    slot,
                    "DualSense: SDL refused a trigger effect or the light bar, trying again: {}",
                    self.api.error()
                );
            }
            effects.retry_at = Some(Instant::now() + effects.retry.failed());
        }
    }

    /// Closes the pads that went, opens those that came; counts the
    /// PlayStation pads open ([`PLAYSTATION_LISTED`]).
    fn plug(&mut self) {
        let Some(listed) = self.api.gamepads() else {
            return;
        };
        for slot in 0..PADS {
            let Some(pad) = &self.pads[slot] else {
                continue;
            };
            // SAFETY: an open gamepad.
            if listed.contains(&pad.id) && unsafe { (self.api.gamepad_connected)(pad.gamepad) } {
                continue;
            }
            tracing::info!(slot, "host pads: disconnected: {}", pad.name);
            if pad.playstation {
                PLAYSTATION_LISTED.fetch_sub(1, Ordering::Relaxed);
            }
            if pad.steam_virtual {
                STEAM_VIRTUAL.fetch_sub(1, Ordering::Relaxed);
            }
            if let Some((id, _)) = &pad.bt_audio {
                playstation::forsake(*id);
            }
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
            self.pads[slot] = None;
            lock(&self.shared.pads)[slot] = None;
            lock(&PADS_INFO)[slot] = None;
        }
        self.refused.retain(|(id, _)| listed.contains(id));
        let now = Instant::now();
        for id in listed {
            let refused = self.refused.iter().position(|(r, _)| *r == id);
            if refused.is_some_and(|at| !self.refused[at].1.due(now)) || self.pads.iter().flatten().any(|p| p.id == id) {
                continue;
            }
            let Some(slot) = self.pads.iter().position(Option::is_none) else {
                return;
            };
            // SAFETY: an id SDL listed.
            let gamepad = unsafe { (self.api.open_gamepad)(id) };
            if gamepad.is_null() {
                let at = refused.unwrap_or_else(|| {
                    self.refused.push((id, OpenRetry { failures: 0, next_at: None }));
                    self.refused.len() - 1
                });
                let retry = &mut self.refused[at].1;
                let again = retry.failed(now);
                if retry.said() {
                    tracing::warn!(
                        id,
                        failures = retry.failures,
                        "host pads: SDL did not open a pad{}: {}",
                        if again { ", trying again" } else { ", it is left out" },
                        self.api.error()
                    );
                }
                continue;
            }
            if let Some(at) = refused {
                tracing::info!(id, failures = self.refused[at].1.failures, "host pads: SDL opened a pad it had refused");
                self.refused.remove(at);
            }
            // SAFETY: an open gamepad; its name or null.
            let name = unsafe { text((self.api.get_gamepad_name)(gamepad)) };
            // SAFETY: an open gamepad.
            let (vendor, kind) =
                unsafe { ((self.api.get_gamepad_vendor)(gamepad), (self.api.get_gamepad_type)(gamepad)) };
            let playstation = device::sdl_playstation(vendor, kind, &name);
            tracing::info!(slot, vendor = %format!("{vendor:04x}"), kind, playstation, "host pads: connected: {name}");
            if playstation {
                PLAYSTATION_LISTED.fetch_add(1, Ordering::Relaxed);
            }
            let (light, trigger_effects) = effects_of(kind);
            let dualsense = trigger_effects;
            let ds4 = light && !trigger_effects;
            let product = self.optional.product(gamepad);
            let steam_virtual = is_steam_virtual(vendor, product);
            if steam_virtual {
                STEAM_VIRTUAL.fetch_add(1, Ordering::Relaxed);
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::warn!(slot, "host pads: Steam Input's virtual pad (28de:11ff) stands between the pad and the game: PlayStation pictures, light, triggers and speaker need Steam Input off for this game")
                });
            }
            let nintendo = self.optional.nintendo_labels(gamepad);
            if nintendo {
                tracing::info!(slot, "host pads: Nintendo's labels on the face buttons (A/B and X/Y follow them when the menu asks)");
            }
            if ds4 {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| tracing::info!("DualShock 4: light bar through SDL"));
            }
            let mut bt_audio = None;
            if dualsense {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| tracing::info!("DualSense: trigger effects and light through SDL"));
                bt_audio = self.dualsense_audio(slot, gamepad);
            }
            let raw = Raw::read(&self.api, gamepad, nintendo && LABEL_SWAP.load(Ordering::Relaxed));
            // C13 (F10 art, B5): its family, how it is joined and its power, for the F10 menu.
            let family = family_of(kind, vendor, product);
            let power = self.optional.power(gamepad);
            let mut info = PadInfo::new(
                slot,
                name.clone(),
                family.kind().to_owned(),
                self.optional.connection(gamepad) == SDL_JOYSTICK_CONNECTION_WIRELESS,
                match power {
                    Power::Battery(p) | Power::Charging(Some(p)) => Some(p),
                    _ => None,
                },
            );
            info.power = power;
            info.family = family;
            lock(&PADS_INFO)[slot] = Some(info.clone());
            let mut battery = BatteryWatch::default();
            if let Some(notice) = battery.step(power) {
                larp_gpu::menu::battery_notice(slot, notice);
            }
            self.pads[slot] = Some(Pad {
                id,
                gamepad,
                name,
                playstation,
                dualsense,
                ds4,
                nintendo,
                steam_virtual,
                raw,
                rumble: None,
                rumble_due: false,
                effects: Effects::default(),
                bt_audio,
                info,
                battery,
            });
            self.changes[slot] = self.changes[slot].wrapping_add(1);
            lock(&self.shared.pads)[slot] = Some(Snapshot {
                id,
                playstation,
                state: raw.state(),
                down: raw.down(),
                changes: self.changes[slot],
            });
        }
    }

    /// FAVELA: says how the DualSense just opened in `slot` is connected
    /// and, on Bluetooth with a `LARP_DS_BT_*` switch on, starts the
    /// Bluetooth audio stream for it: its connection id and HID path.
    fn dualsense_audio(&self, slot: usize, gamepad: Gamepad) -> Option<(u64, Vec<u16>)> {
        let sdl_path = self.optional.path(gamepad);
        let connection = self.optional.connection(gamepad);
        let bluetooth = match connection {
            SDL_JOYSTICK_CONNECTION_WIRELESS => true,
            SDL_JOYSTICK_CONNECTION_WIRED => false,
            // SDL does not say: its path does.
            _ => sdl_path.as_deref().is_some_and(playstation::bluetooth_dualsense),
        };
        let transport = match (connection, bluetooth) {
            (SDL_JOYSTICK_CONNECTION_WIRED, _) => "USB",
            (SDL_JOYSTICK_CONNECTION_WIRELESS, _) => "Bluetooth",
            (_, true) => "Bluetooth (by its path)",
            (_, false) => "not known (USB, unless it is Bluetooth)",
        };
        tracing::info!(slot, connection, path = sdl_path.as_deref().unwrap_or("-"), "DualSense: connected over {transport}");
        if !bluetooth || !bt_wanted() {
            return None;
        }
        // The Bluetooth DualSense paths present that no stream has yet.
        let taken: Vec<&[u16]> =
            self.pads.iter().flatten().filter_map(|p| p.bt_audio.as_ref().map(|(_, path)| path.as_slice())).collect();
        let candidates: Vec<Vec<u16>> = playstation::hid_paths()
            .into_iter()
            .filter(|p| playstation::bluetooth_dualsense(&String::from_utf16_lossy(p)) && !taken.contains(&p.as_slice()))
            .collect();
        let names: Vec<String> = candidates.iter().map(|p| String::from_utf16_lossy(p)).collect();
        let Some(at) = playstation::pick_bluetooth_path(sdl_path.as_deref(), &names) else {
            tracing::warn!(
                slot,
                candidates = names.len(),
                "DualSense Bluetooth audio: the pad's HID path is not known; no HD haptics or speaker for it"
            );
            return None;
        };
        let path = candidates[at].clone();
        let output = playstation::output_len(&path).unwrap_or(DS5_BT_OUTPUT_LEN);
        let id = playstation::adopt(path.clone());
        tracing::info!(slot, id, output, "DualSense Bluetooth audio: the stream starts for the pad SDL reads (LARP_DS_BT_HAPTICS, LARP_DS_BT_SPEAKER)");
        bt_start(path.clone(), id, output);
        Some((id, path))
    }

    /// The open pads' states into the snapshot.
    fn read(&mut self) {
        let mut changed = [None; PADS];
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let raw = Raw::read(&self.api, pad.gamepad, pad.nintendo && LABEL_SWAP.load(Ordering::Relaxed));
            if raw != pad.raw {
                pad.raw = raw;
                self.changes[slot] = self.changes[slot].wrapping_add(1);
                changed[slot] = Some(Snapshot {
                    id: pad.id,
                    playstation: pad.playstation,
                    state: raw.state(),
                    down: raw.down(),
                    changes: self.changes[slot],
                });
            }
        }
        if changed.iter().any(Option::is_some) {
            let mut snapshot = lock(&self.shared.pads);
            for (slot, pad) in changed.into_iter().enumerate() {
                if pad.is_some() {
                    snapshot[slot] = pad;
                }
            }
        }
    }

    /// Sends the speeds the title asked for, and again those held (a request
    /// for an empty slot is dropped, as XInput's fails); 0, 0 stops.
    /// Once the game is ending, only a stop goes out, to a pad that runs.
    fn rumble(&mut self) {
        let asked = std::mem::take(&mut *lock(&self.shared.rumble));
        let ending = ENDING.load(Ordering::Acquire);
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let due = std::mem::take(&mut pad.rumble_due);
            let last = pad.rumble.map(|(speeds, _)| speeds);
            let held = pad
                .rumble
                .filter(|(_, sent)| due || sent.elapsed() >= RUMBLE_RESEND)
                .map(|(speeds, _)| speeds);
            let wanted = if ending {
                pad.rumble.map(|_| (0, 0))
            } else {
                asked[slot].or(held)
            };
            let Some(wanted) = wanted else {
                continue;
            };
            let speeds @ (low, high) = rumble_out(due && !ending, last, wanted);
            let stop = speeds == (0, 0);
            // SAFETY: an open gamepad.
            let sent = unsafe {
                (self.api.rumble_gamepad)(
                    pad.gamepad,
                    low,
                    high,
                    if stop { 0 } else { RUMBLE_HOLD_MS },
                )
            };
            if !sent && !self.rumble_refused {
                self.rumble_refused = true;
                tracing::warn!(
                    slot,
                    "host pads: SDL refused a rumble, the pad stays still: {}",
                    self.api.error()
                );
            }
            pad.rumble = (!stop).then(|| (speeds, Instant::now()));
        }
    }

    /// Closes the pads (a DualSense with its triggers released) and stops SDL.
    fn stop(&mut self) {
        // (C13, final review 17/12: the F10 menu's Controle tab lists none of them any more.)
        *lock(&PADS_INFO) = Default::default();
        for pad in self.pads.iter_mut().filter_map(Option::take) {
            if pad.playstation {
                PLAYSTATION_LISTED.fetch_sub(1, Ordering::Relaxed);
            }
            if pad.steam_virtual {
                STEAM_VIRTUAL.fetch_sub(1, Ordering::Relaxed);
            }
            if let Some((id, _)) = &pad.bt_audio {
                playstation::forsake(*id);
            }
            if pad.dualsense
                && let Some(report) = trigger_report(None, Triggers::default())
            {
                // SAFETY: an open gamepad and a whole DS5EffectsState_t.
                unsafe {
                    (self.api.send_gamepad_effect)(pad.gamepad, report.as_ptr().cast(), report.len() as c_int)
                };
            }
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
        }
        // SAFETY: SDL's call, on the thread that started it.
        unsafe { (self.api.quit)() };
    }
}

/// The messages of this thread's windows: any window SDL made on it gets
/// them here, as an app's event loop would give them.
fn pump() {
    // SAFETY: room for a message; a message taken is handed on as is.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(mode: u8, fill: u8) -> playstation::Trigger {
        let mut e = [fill; 11];
        e[0] = mode;
        e
    }

    #[test]
    fn the_effects_state_has_sdl_s_ds5_layout() {
        // DS5EffectsState_t: ucEnableBits1 at 0, the right trigger's effect
        // at 10, the left's at 21, the light's blue last at 46.
        assert_eq!(DS5_EFFECTS_LEN, 47);
        assert_eq!(DS5_ENABLE_BITS1, 0);
        assert_eq!(DS5_RIGHT_TRIGGER, 10);
        assert_eq!(DS5_LEFT_TRIGGER, 21);
        assert_eq!(DS5_LEFT_TRIGGER + 11, 32);
    }

    #[test]
    fn trigger_effects_go_where_sdl_reads_them_with_their_enable_bits() {
        let right = effect(0x21, 0xAB);
        let left = effect(0x26, 0xCD);
        let packed = ds5_trigger_effects(Triggers { left, right }).unwrap();
        assert_eq!(packed[0], DS5_RIGHT_TRIGGER_ENABLE | DS5_LEFT_TRIGGER_ENABLE);
        assert_eq!(packed[0], 0x0C);
        assert_eq!(&packed[10..21], &right);
        assert_eq!(&packed[21..32], &left);
        // Nothing else: no rumble bits, no light, no audio.
        assert_eq!(packed[1], 0);
        assert!(packed[2..10].iter().all(|&b| b == 0));
        assert!(packed[32..].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_trigger_without_an_effect_is_left_out() {
        let right = effect(0x21, 1);
        let packed = ds5_trigger_effects(Triggers { left: [0; 11], right }).unwrap();
        assert_eq!(packed[0], 0x04);
        assert_eq!(&packed[10..21], &right);
        assert!(packed[21..32].iter().all(|&b| b == 0));

        let left = effect(0x21, 2);
        let packed = ds5_trigger_effects(Triggers { left, right: [0; 11] }).unwrap();
        assert_eq!(packed[0], 0x08);
        assert!(packed[10..21].iter().all(|&b| b == 0));
        assert_eq!(&packed[21..32], &left);

        assert_eq!(ds5_trigger_effects(Triggers::default()), None);
    }

    #[test]
    fn the_first_report_releases_the_triggers_the_title_has_no_effect_on() {
        let off = playstation::effect_off();
        let packed = trigger_report(None, Triggers::default()).unwrap();
        assert_eq!(packed[0], 0x0C);
        assert_eq!(&packed[10..21], &off);
        assert_eq!(&packed[21..32], &off);

        let right = effect(0x21, 3);
        let packed = trigger_report(None, Triggers { left: [0; 11], right }).unwrap();
        assert_eq!(packed[0], 0x0C);
        assert_eq!(&packed[10..21], &right);
        assert_eq!(&packed[21..32], &off);
    }

    #[test]
    fn only_a_change_is_sent_and_an_ended_effect_is_released() {
        let brake = playstation::title_presets::resistance(playstation::title_presets::VEH_BRAKE_HEAVY);
        let held = Triggers { left: brake, right: [0; 11] };
        assert_eq!(trigger_report(Some(held), held), None);
        assert_eq!(trigger_report(Some(Triggers::default()), Triggers::default()), None);

        // A new effect on the left trigger.
        let packed = trigger_report(Some(Triggers::default()), held).unwrap();
        assert_eq!(packed[0], 0x08);
        assert_eq!(&packed[21..32], &brake);

        // The title releases it: the pad gets effect_off on that trigger.
        let packed = trigger_report(Some(held), Triggers::default()).unwrap();
        assert_eq!(packed[0], 0x08);
        assert_eq!(&packed[21..32], &playstation::effect_off());
        assert!(packed[10..21].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_rumble_due_after_a_trigger_effect_differs_from_what_sdl_has() {
        let cases = [(0x8000, 0x4000), (0xFFFF, 0), (0, 0xFFFF), (0x0100, 0), (2, 0), (1, 0), (0, 1), (1, 1)];
        for speeds in cases {
            let out = rumble_out(true, Some(speeds), speeds);
            // SDL sends it: not the speeds it has, and not a stop.
            assert_ne!(out, speeds, "{speeds:?}");
            assert_ne!(out, (0, 0), "{speeds:?}");
            // The pad runs the same: the PS5 driver keeps the high byte.
            assert_eq!((out.0 >> 8, out.1 >> 8), (speeds.0 >> 8, speeds.1 >> 8), "{speeds:?}");
            // The next one due differs again from that.
            let again = rumble_out(true, Some(out), out);
            assert_ne!(again, out, "{speeds:?}");
            assert_ne!(again, (0, 0), "{speeds:?}");
            assert_eq!((again.0 >> 8, again.1 >> 8), (speeds.0 >> 8, speeds.1 >> 8), "{speeds:?}");
        }
    }

    #[test]
    fn a_rumble_not_due_or_new_goes_as_asked() {
        let speeds = (0x8000, 0x4000);
        // The 1 s resend only moves SDL's end.
        assert_eq!(rumble_out(false, Some(speeds), speeds), speeds);
        // New speeds reach the pad by themselves.
        assert_eq!(rumble_out(true, Some((0x1000, 0)), speeds), speeds);
        assert_eq!(rumble_out(true, None, speeds), speeds);
        // A stop stays a stop.
        assert_eq!(rumble_out(true, Some((0, 0)), (0, 0)), (0, 0));
    }

    #[test]
    fn the_light_is_sent_when_its_colour_changes() {
        let pink = playstation::title_presets::LIGHTBAR_MAGENTA;
        let red = playstation::title_presets::LIGHTBAR_RED;
        assert_eq!(light_due(None, Some(pink)), Some(pink));
        assert_eq!(light_due(Some(pink), Some(pink)), None);
        assert_eq!(light_due(Some(pink), Some(red)), Some(red));
        // No colour wanted: the light is left as it is.
        assert_eq!(light_due(Some(pink), None), None);
        assert_eq!(light_due(None, None), None);
    }

    #[test]
    fn the_speaker_route_goes_through_sdl_once_in_the_readers_bytes() {
        let speaker = SpeakerRoute::Speaker { volume: 0x64, noise_cancel: false };
        let report = route_report(None, Some(speaker)).expect("a route to send");
        // Speaker volume and audio control enabled, audio control 2 too.
        assert_eq!(report[DS5_ENABLE_BITS1], 0x20 | 0x80);
        assert_eq!(report[1], 0x80);
        assert_eq!(report[5], 0x64, "ucSpeakerVolume");
        assert_eq!(report[7], 0x30, "ucAudioEnableBits: output to the speaker");
        assert_eq!(report[37], 3, "the speaker's preamp");
        // Nothing else: no motors, triggers or light touched.
        assert!(report[DS5_RIGHT_TRIGGER..DS5_LEFT_TRIGGER + 11].iter().all(|&b| b == 0));
        assert!(report[38..].iter().all(|&b| b == 0));
        // Sent once.
        assert_eq!(route_report(Some(speaker), Some(speaker)), None);
        // None wanted: left as it is.
        assert_eq!(route_report(Some(speaker), None), None);
        // The jack back at the end: audio control 0 alone.
        let back = route_report(Some(speaker), Some(SpeakerRoute::Headphones)).expect("the jack back");
        assert_eq!(back[DS5_ENABLE_BITS1], 0x80);
        assert_eq!(back[7], 0);
        assert_eq!(back[5], 0);
    }

    /// C13 (F10 art, B5): each of SDL's power states, as the F10 menu's
    /// battery picture takes it.
    #[test]
    fn bateria_por_estado_sdl() {
        assert_eq!(power_of(SDL_POWERSTATE_ON_BATTERY, 72), Power::Battery(72));
        assert_eq!(power_of(SDL_POWERSTATE_ON_BATTERY, -1), Power::Unknown, "a battery of no known charge");
        assert_eq!(power_of(SDL_POWERSTATE_ON_BATTERY, 140), Power::Battery(100));
        assert_eq!(power_of(SDL_POWERSTATE_CHARGING, 40), Power::Charging(Some(40)));
        assert_eq!(power_of(SDL_POWERSTATE_CHARGING, -1), Power::Charging(None));
        assert_eq!(power_of(SDL_POWERSTATE_NO_BATTERY, -1), Power::Wired);
        assert_eq!(power_of(SDL_POWERSTATE_CHARGED, 100), Power::Wired);
        assert_eq!(power_of(SDL_POWERSTATE_ERROR, 50), Power::Unknown);
        assert_eq!(power_of(SDL_POWERSTATE_UNKNOWN, 50), Power::Unknown);
        // The families, by SDL's type and the USB ids.
        assert_eq!(family_of(SDL_GAMEPAD_TYPE_PS5, SONY_VENDOR, DUALSENSE_EDGE_PRODUCT), PadFamily::DualSenseEdge);
        assert_eq!(family_of(SDL_GAMEPAD_TYPE_PS5, SONY_VENDOR, 0x0CE6), PadFamily::DualSense);
        assert_eq!(family_of(SDL_GAMEPAD_TYPE_PS4, SONY_VENDOR, 0x09CC), PadFamily::DualShock4);
        assert_eq!(family_of(SDL_GAMEPAD_TYPE_XBOXONE, 0x045E, 0x0B13), PadFamily::Xbox);
        assert_eq!(family_of(SDL_GAMEPAD_TYPE_XBOX360, 0x045E, 0x028E), PadFamily::Xbox);
        assert_eq!(family_of(SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_PRO, 0x057E, 0x2009), PadFamily::SwitchPro);
        assert_eq!(family_of(1, 0x1234, 0x5678), PadFamily::Generic);
        // Each family's name reads back as itself.
        for f in [PadFamily::Xbox, PadFamily::DualSense, PadFamily::DualSenseEdge, PadFamily::DualShock4, PadFamily::SwitchPro, PadFamily::Generic] {
            assert_eq!(PadFamily::of_kind(f.kind()), f, "{f:?}");
        }
    }

    /// C13 (B5): the battery's notice once a limit, again only after it
    /// rose 10 points above it or the pad charged.
    #[test]
    fn aviso_bateria_uma_vez_por_limite() {
        use larp_gpu::menu::BatteryNotice;
        let mut w = BatteryWatch::default();
        let told: Vec<Option<BatteryNotice>> = [80, 30, 25, 24, 20, 26, 25, 34, 25].into_iter().map(|p| w.step(Power::Battery(p))).collect();
        assert_eq!(told, [None, None, Some(BatteryNotice::Low(25)), None, None, None, None, None, None], "low once: 34 is not 10 above 25");
        assert_eq!(w.step(Power::Battery(35)), None);
        assert_eq!(w.step(Power::Battery(22)), Some(BatteryNotice::Low(22)), "again after 35");
        assert_eq!(w.step(Power::Battery(5)), Some(BatteryNotice::Empty));
        assert_eq!(w.step(Power::Battery(4)), None);
        assert_eq!(w.step(Power::Battery(12)), None, "neither: 12 is under 15 and 35");
        assert_eq!(w.step(Power::Unknown), None);
        assert_eq!(w.step(Power::Battery(3)), None, "not known for a while is no charge");
        assert_eq!(w.step(Power::Charging(Some(4))), None);
        assert_eq!(w.step(Power::Battery(4)), Some(BatteryNotice::Empty), "charging rearms both");
        // Empty at once (a pad joined at 3 %) says it once, not low after it.
        let mut w = BatteryWatch::default();
        assert_eq!(w.step(Power::Battery(3)), Some(BatteryNotice::Empty));
        assert_eq!(w.step(Power::Battery(20)), None);
        assert_eq!(w.step(Power::Wired), None);
        assert_eq!(w.step(Power::Battery(20)), Some(BatteryNotice::Low(20)));
    }

    /// B20: the touchpad's click is View (the map), as the HID readers
    /// have it; the guide is the menu's Guide bit.
    #[test]
    fn touchpad_vira_view() {
        assert!(BUTTONS.contains(&(20, VIEW)), "SDL_GAMEPAD_BUTTON_TOUCHPAD");
        assert!(BUTTONS.contains(&(5, GUIDE)), "SDL_GAMEPAD_BUTTON_GUIDE");
        assert!(BUTTONS.contains(&(4, VIEW)), "back stays View");
        // The back buttons have bits of their own, above the title's; misc has none.
        assert!(BUTTONS.iter().all(|&(b, _)| (0..=20).contains(&b) && b != 15));
        assert!(BUTTONS.iter().all(|&(b, bit)| (16..=19).contains(&b) == (bit & super::super::PADDLES != 0)));
        // Each SDL button once.
        let mut seen: Vec<c_int> = BUTTONS.iter().map(|&(b, _)| b).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), BUTTONS.len());
    }

    /// M-C4: the DualShock 4 gets the light bar through SDL, not the
    /// triggers; the DualSense both; others neither.
    #[test]
    fn ds4_recebe_luz() {
        assert_eq!(effects_of(SDL_GAMEPAD_TYPE_PS4), (true, false));
        assert_eq!(effects_of(SDL_GAMEPAD_TYPE_PS5), (true, true));
        assert_eq!(effects_of(SDL_GAMEPAD_TYPE_XBOXONE), (false, false));
        assert_eq!(effects_of(SDL_GAMEPAD_TYPE_NINTENDO_SWITCH_PRO), (false, false));
        // The light it gets at the end: the default blue unless the player chose one.
        assert_eq!(light_due(Some(playstation::title_presets::LIGHTBAR_RED), Some([0, 0, 0x40])), Some([0, 0, 0x40]));
    }

    /// B29: a pad SDL refused is tried again after 1, 2, 4 and 8 s, then
    /// left out; the log says the first and the last failure.
    #[test]
    fn recusado_tenta_de_novo_com_espera() {
        let t0 = Instant::now();
        let mut r = OpenRetry { failures: 0, next_at: None };
        assert!(!r.due(t0));
        let mut at = t0;
        let mut said = Vec::new();
        for wait in OPEN_RETRY_S {
            assert!(r.failed(at));
            said.push(r.said());
            let next = r.next_at.expect("tried again");
            assert_eq!(next - at, Duration::from_secs(wait));
            assert!(!r.due(next - Duration::from_millis(1)));
            assert!(r.due(next));
            at = next;
        }
        // The fifth failure gives it up.
        assert!(!r.failed(at));
        said.push(r.said());
        assert_eq!(r.failures, 5);
        assert!(!r.due(at + Duration::from_secs(3600)));
        assert_eq!(said, [true, false, false, false, true], "the first and the last");
    }

    /// M-C7: a Nintendo-labelled pad's A/B and X/Y follow the labels when
    /// asked; anything else as by position.
    #[test]
    fn rotulo_nintendo_troca_ab() {
        assert!(nintendo_layout(SDL_GAMEPAD_BUTTON_LABEL_B, SDL_GAMEPAD_BUTTON_LABEL_Y));
        assert!(!nintendo_layout(1, 3), "Xbox: A south, X west");
        assert!(!nintendo_layout(5, 7), "PlayStation: cross, square");
        assert_eq!(by_label(A, true), B);
        assert_eq!(by_label(B, true), A);
        assert_eq!(by_label(X | UP, true), Y | UP);
        assert_eq!(by_label(Y | MENU, true), X | MENU);
        assert_eq!(by_label(A | B | X | Y, true), A | B | X | Y);
        assert_eq!(by_label(A | X, false), A | X);
        set_label_swap(true);
        assert!(LABEL_SWAP.load(Ordering::Relaxed));
        set_label_swap(false);
    }

    /// M-C6: Steam's virtual pad is told by its USB ids.
    #[test]
    fn steam_virtual_detectado() {
        assert!(is_steam_virtual(0x28DE, 0x11FF));
        assert!(!is_steam_virtual(0x28DE, 0x1102), "the Steam Controller itself");
        assert!(!is_steam_virtual(0x045E, 0x028E));
        assert!(!steam_virtual(), "none open without SDL");
    }
}
