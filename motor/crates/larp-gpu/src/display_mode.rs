//! FAVELA: how the window the picture is shown in sits on the screen
//! (`LARP_DISPLAY_MODE`): full screen, a borderless window over its monitor,
//! or a window with its frame.
//!
//! * `fullscreen` (the default): a pop-up window (`WS_POPUP`) without frame
//!   over its whole monitor, the taskbar's part too, and marked as a
//!   full-screen window for the taskbar
//!   (`ITaskbarList2::MarkFullscreenWindow`): the shell puts the taskbar
//!   under it while it is the active window. Never `HWND_TOPMOST`: the
//!   window's place in the order is the shell's as for any other, so
//!   Alt+Tab works as ever, and a title that stops answering (a lost device,
//!   a long load) never keeps a window over the whole monitor above the
//!   others. (The window becomes the active one only if this process may
//!   take the foreground: the launcher lets it, and keeps itself in front
//!   until the game shows a window.)
//! * `borderless`: the same place, its style as the title made it but for
//!   the frame, not marked: the taskbar steps back as the shell does by
//!   itself for an active window over its monitor.
//! * `windowed`: a window with its frame, the place and size it had.
//!
//! Not DXGI's own full-screen state: with a flip-model swap chain presenting
//! with tearing allowed it presents nothing (`host`, `DXGI_MWA_NO_ALT_ENTER`),
//! its changes at Alt+Tab would come in the middle of play with Streamline's
//! presenting thread, and its buffers would have to be the monitor's size. A
//! flip-model swap chain in a window over its whole monitor, with nothing
//! over it, is flipped by the card itself (independent flip), with tearing
//! and variable refresh as in exclusive mode.
//!
//! When: the window's place at once when the swap chain is made, while the
//! splash screen still hides the window ([`swap_chain_made`]); its place in
//! the order and in front when the splash screen ends ([`revealed`]), or at
//! once without one. Each time on the window's own thread
//! ([`WM_APP_DISPLAY_MODE`]), by [`apply`], which looks at the window as it is
//! (its style, its place) and changes only what differs. For a few seconds
//! after it is shown, a window that gets its frame or another place back from
//! the title is put back, a few times at most ([`put_back`]). Alt+Enter
//! switches between the mode and a window with its frame.
//!
//! Where the mode comes from: `LARP_DISPLAY_MODE` (the launcher always sends
//! it), else the settings file's `display_mode` at the start, else full
//! screen ([`start_mode`]). The menu over the game (F10) changes it at once;
//! the settings file read again while the game runs only when it says
//! something other than at the start ([`taken`]).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    /// A window without frame over its whole monitor, above every other while
    /// it is active.
    Fullscreen,
    /// A window without frame over its whole monitor, never above others.
    Borderless,
    /// A window with its frame.
    Windowed,
}

impl DisplayMode {
    /// The mode a word names (any case): `fullscreen` (also `exclusive`,
    /// `full`, `full-screen`), `borderless` (also `borderless-fullscreen`,
    /// `borderless_fullscreen`, `borderless-window`), `windowed` (also
    /// `window`).
    pub fn of(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "fullscreen" | "full-screen" | "full_screen" | "full" | "exclusive" => Some(Self::Fullscreen),
            "borderless" | "borderless-fullscreen" | "borderless_fullscreen" | "borderless-window" | "borderless_window" => {
                Some(Self::Borderless)
            }
            "windowed" | "window" => Some(Self::Windowed),
            _ => None,
        }
    }

    /// Its word, as the launcher sends it and the settings file has it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Fullscreen => "fullscreen",
            Self::Borderless => "borderless",
            Self::Windowed => "windowed",
        }
    }

    /// The mode of the settings option's number (`larp_game::settings`,
    /// `display_mode`): 0 full screen, 1 borderless, 2 windowed.
    pub fn of_value(value: f64) -> Option<Self> {
        [Self::Fullscreen, Self::Borderless, Self::Windowed].into_iter().find(|m| (m.value() - value).abs() < 1e-4)
    }

    /// Its number in the settings option.
    pub fn value(self) -> f64 {
        match self {
            Self::Fullscreen => 0.0,
            Self::Borderless => 1.0,
            Self::Windowed => 2.0,
        }
    }

    /// Whether the window covers its monitor without a frame.
    pub fn covers(self) -> bool {
        self != Self::Windowed
    }

    fn code(self) -> u8 {
        match self {
            Self::Fullscreen => 1,
            Self::Borderless => 2,
            Self::Windowed => 3,
        }
    }

    fn of_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Fullscreen),
            2 => Some(Self::Borderless),
            3 => Some(Self::Windowed),
            _ => None,
        }
    }
}

/// Where a display mode asked for comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayFrom {
    /// The settings file read at the start: remembered for [`start_mode`],
    /// where the environment comes first.
    Startup,
    /// The settings file read again while the game runs
    /// (`LARP_SETTINGS_ADOPT`): taken only if it differs from the start's.
    Watch,
    /// The menu over the game (or the settings' API) in this run: taken.
    Menu,
}

/// What the environment asks: the first of `LARP_DISPLAY_MODE`,
/// `DARNER_DISPLAY_MODE` (its old name) and `LARP_BORDERLESS` (the old menu
/// option's variable: on borderless, off windowed) with a value it knows,
/// and where; and the variables given a value it does not know.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct FromEnv {
    pub(crate) mode: Option<(DisplayMode, &'static str)>,
    pub(crate) unknown: Vec<(&'static str, String)>,
}

/// `LARP_BORDERLESS`'s value: on borderless, off windowed.
fn borderless_switch(text: &str) -> Option<DisplayMode> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(DisplayMode::Borderless),
        "0" | "off" | "false" | "no" => Some(DisplayMode::Windowed),
        _ => None,
    }
}

pub(crate) fn from_env(larp: Option<&str>, darner: Option<&str>, borderless: Option<&str>) -> FromEnv {
    let sources: [(&'static str, Option<&str>, fn(&str) -> Option<DisplayMode>); 3] = [
        ("LARP_DISPLAY_MODE", larp, DisplayMode::of),
        ("DARNER_DISPLAY_MODE", darner, DisplayMode::of),
        ("LARP_BORDERLESS", borderless, borderless_switch),
    ];
    let mut out = FromEnv::default();
    for (name, value, read) in sources {
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else { continue };
        match read(value) {
            Some(mode) if out.mode.is_none() => out.mode = Some((mode, name)),
            Some(_) => {}
            None => out.unknown.push((name, value.to_owned())),
        }
    }
    out
}

/// The mode at the start: the environment's (`env`; the launcher always
/// sends `LARP_DISPLAY_MODE`), else the settings file's (`file`), else full
/// screen; where it came from; and the file's, when the environment's won
/// over another one there.
pub(crate) fn start_mode(
    env: Option<(DisplayMode, &'static str)>,
    file: Option<DisplayMode>,
) -> (DisplayMode, &'static str, Option<DisplayMode>) {
    match (env, file) {
        (Some((mode, from)), file) => (mode, from, file.filter(|f| *f != mode)),
        (None, Some(file)) => (file, "settings.ini", None),
        (None, None) => (DisplayMode::Fullscreen, "default", None),
    }
}

/// Whether a mode asked for while the game runs is taken: the menu's
/// always; the settings file's, read again, only when it is not what the
/// file said at the start (a line an old menu or the launcher left there is
/// not taken over the launcher's choice); the start's never here (it is
/// [`start_mode`]'s).
pub(crate) fn taken(from: DisplayFrom, asked: Option<DisplayMode>, file_at_start: Option<DisplayMode>) -> bool {
    match from {
        DisplayFrom::Startup => false,
        DisplayFrom::Watch => asked != file_at_start,
        DisplayFrom::Menu => true,
    }
}

/// Where Alt+Enter takes a window in mode `now`: a window over its monitor
/// gets its frame; a window with its frame goes back over the monitor, in
/// the mode last chosen of the two that cover it (`covering`).
pub(crate) fn alt_enter_to(now: DisplayMode, covering: DisplayMode) -> DisplayMode {
    if now.covers() {
        DisplayMode::Windowed
    } else if covering.covers() {
        covering
    } else {
        DisplayMode::Fullscreen
    }
}

/// A rectangle in the screen's pixels, as Windows has it (`RECT`).
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl std::fmt::Display for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{},{} {}x{}", self.left, self.top, self.right - self.left, self.bottom - self.top)
    }
}

/// `WS_CAPTION` (a title bar: `WS_BORDER | WS_DLGFRAME`).
const WS_CAPTION: isize = 0x00C0_0000;
/// `WS_THICKFRAME`.
const WS_THICKFRAME: isize = 0x0004_0000;
/// `WS_OVERLAPPEDWINDOW`: the caption, the sizing frame, the window menu
/// and its two boxes.
const FRAME: isize = WS_CAPTION | WS_THICKFRAME | 0x0008_0000 | 0x0002_0000 | 0x0001_0000;
/// The extended styles that draw an edge: `WS_EX_DLGMODALFRAME`,
/// `WS_EX_WINDOWEDGE`, `WS_EX_CLIENTEDGE`, `WS_EX_STATICEDGE`.
const EDGES: isize = 0x0001 | 0x0100 | 0x0200 | 0x0002_0000;

/// Whether a window of `style` has a frame: a title bar or a sizing frame.
pub(crate) fn framed(style: isize) -> bool {
    style & (WS_CAPTION | WS_THICKFRAME) != 0
}

/// Whether a window of `style` at `rect` covers `monitor`, without a frame.
pub(crate) fn over_monitor(style: isize, rect: Rect, monitor: Rect) -> bool {
    !framed(style) && rect == monitor
}

/// How long after the window is shown one that gets its frame or another
/// place back is put over its monitor again, and how many times at most.
const WATCH: Duration = Duration::from_secs(10);
const AGAIN_MOST: u8 = 3;

/// The window, as a change of its place or style left it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Seen {
    pub(crate) mode: DisplayMode,
    pub(crate) style: isize,
    pub(crate) rect: Rect,
    pub(crate) monitor: Rect,
    pub(crate) iconic: bool,
    /// Since the window was shown in its mode; `None` before.
    pub(crate) since_shown: Option<Duration>,
    /// Times it was put back since.
    pub(crate) again: u8,
}

/// Whether the window is put back over its monitor: in a mode that covers
/// it, shortly after it was shown, not minimised, not put back
/// [`AGAIN_MOST`] times already, and with a frame or another place now.
/// (Not while the layer itself moves it, nor after Alt+Enter or the menu
/// gave it its frame: then its mode is a window with its frame.)
pub(crate) fn put_back(seen: &Seen) -> bool {
    seen.mode.covers()
        && !seen.iconic
        && seen.since_shown.is_some_and(|d| d <= WATCH)
        && seen.again < AGAIN_MOST
        && !over_monitor(seen.style, seen.rect, seen.monitor)
}

/// `WS_POPUP`.
const WS_POPUP: isize = 0x8000_0000_u32 as isize;

/// The style of a window of `style` put over its monitor: no frame, and a
/// pop-up window if `popup` (full screen); `added` whether the layer gave it
/// `WS_POPUP` before (taken off again when not `popup`; one the title gave
/// it stays). Also whether the layer's `WS_POPUP` is on it after.
pub(crate) fn covering_style(style: isize, popup: bool, added: bool) -> (isize, bool) {
    let bare = style & !FRAME;
    if popup {
        (bare | WS_POPUP, added || style & WS_POPUP == 0)
    } else if added {
        (bare & !WS_POPUP, false)
    } else {
        (bare, false)
    }
}

/// The place of a window given its frame with nothing kept of how it was:
/// `width` x `height` scaled down into nine tenths of `work` (its monitor
/// without the taskbar), its proportions kept, centred there.
pub(crate) fn windowed_rect(work: Rect, width: i32, height: i32) -> Rect {
    let (aw, ah) = (work.right - work.left, work.bottom - work.top);
    if aw <= 0 || ah <= 0 {
        return work;
    }
    let (w, h) = if width <= 0 || height <= 0 {
        (aw * 9 / 10, ah * 9 / 10)
    } else {
        let scale = f64::min(0.9 * f64::from(aw) / f64::from(width), 0.9 * f64::from(ah) / f64::from(height)).min(1.0);
        ((f64::from(width) * scale) as i32, (f64::from(height) * scale) as i32)
    };
    let left = work.left + (aw - w) / 2;
    let top = work.top + (ah - h) / 2;
    Rect { left, top, right: left + w, bottom: top + h }
}

/// The calls into `user32` (by hand: plain handles and structures).
mod win {
    // (The structures' fields are Windows's: some only written, for it.)
    #![allow(dead_code)]

    use super::Rect;

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy)]
    pub(super) struct Point {
        x: i32,
        y: i32,
    }

    /// `WINDOWPLACEMENT`.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub(super) struct Placement {
        length: u32,
        flags: u32,
        show: u32,
        min: Point,
        max: Point,
        normal: Rect,
    }

    impl Default for Placement {
        fn default() -> Self {
            Self {
                length: size_of::<Self>() as u32,
                flags: 0,
                show: 0,
                min: Point::default(),
                max: Point::default(),
                normal: Rect::default(),
            }
        }
    }

    /// `MONITORINFO`.
    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy)]
    pub(super) struct MonitorInfo {
        pub(super) size: u32,
        pub(super) monitor: Rect,
        pub(super) work: Rect,
        pub(super) flags: u32,
    }

    /// `FLASHWINFO`.
    #[repr(C)]
    pub(super) struct FlashInfo {
        pub(super) size: u32,
        pub(super) window: isize,
        pub(super) flags: u32,
        pub(super) count: u32,
        pub(super) timeout: u32,
    }

    pub(super) const GWL_STYLE: i32 = -16;
    pub(super) const GWL_EXSTYLE: i32 = -20;
    pub(super) const SWP_NOSIZE: u32 = 0x0001;
    pub(super) const SWP_NOMOVE: u32 = 0x0002;
    pub(super) const SWP_NOZORDER: u32 = 0x0004;
    pub(super) const SWP_NOACTIVATE: u32 = 0x0010;
    pub(super) const SWP_FRAMECHANGED: u32 = 0x0020;
    pub(super) const SWP_NOOWNERZORDER: u32 = 0x0200;
    pub(super) const MONITOR_DEFAULTTONEAREST: u32 = 2;
    pub(super) const FLASHW_TRAY: u32 = 0x2;
    pub(super) const FLASHW_TIMERNOFG: u32 = 0xC;

    #[link(name = "user32")]
    unsafe extern "system" {
        pub(super) fn GetWindowLongPtrW(window: isize, index: i32) -> isize;
        pub(super) fn SetWindowLongPtrW(window: isize, index: i32, value: isize) -> isize;
        pub(super) fn GetWindowRect(window: isize, rect: *mut Rect) -> i32;
        pub(super) fn SetWindowPos(window: isize, after: isize, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
        pub(super) fn GetWindowPlacement(window: isize, placement: *mut Placement) -> i32;
        pub(super) fn SetWindowPlacement(window: isize, placement: *const Placement) -> i32;
        pub(super) fn MonitorFromWindow(window: isize, flags: u32) -> isize;
        pub(super) fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
        pub(super) fn GetForegroundWindow() -> isize;
        pub(super) fn GetWindowThreadProcessId(window: isize, process: *mut u32) -> u32;
        pub(super) fn SetForegroundWindow(window: isize) -> i32;
        pub(super) fn FlashWindowEx(info: *const FlashInfo) -> i32;
        pub(super) fn PostMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> i32;
        pub(super) fn IsIconic(window: isize) -> i32;
        pub(super) fn IsWindow(window: isize) -> i32;
        pub(super) fn IsProcessDPIAware() -> i32;
        pub(super) fn GetWindowDpiAwarenessContext(window: isize) -> isize;
        pub(super) fn GetAwarenessFromDpiAwarenessContext(context: isize) -> i32;
        pub(super) fn GetDpiForWindow(window: isize) -> u32;
    }

    pub(super) const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub(super) fn OpenProcess(access: u32, inherit: i32, process: u32) -> isize;
        pub(super) fn QueryFullProcessImageNameW(process: isize, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        pub(super) fn CloseHandle(handle: isize) -> i32;
    }
}

/// The taskbar told a window is a full-screen one (or no longer):
/// `ITaskbarList2::MarkFullscreenWindow`, from a thread of its own with COM
/// (the window's thread is the title's), made at the first call.
mod mark {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use std::sync::mpsc::{Sender, channel};

    /// A COM class or interface id (read by COM only; as `splash`'s).
    #[repr(C)]
    #[allow(dead_code)]
    struct Guid(u32, u16, u16, [u8; 8]);

    /// `CLSID_TaskbarList`, {56FDF344-FD6D-11D0-958A-006097C9A090}.
    const CLASS: Guid = Guid(0x56FD_F344, 0xFD6D, 0x11D0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
    /// `IID_ITaskbarList2`, {602D4995-B13A-429B-A66E-1935E44F4317}.
    const INTERFACE: Guid = Guid(0x602D_4995, 0xB13A, 0x429B, [0xA6, 0x6E, 0x19, 0x35, 0xE4, 0x4F, 0x43, 0x17]);
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;

    /// `ITaskbarList2`'s functions, in its order (`IUnknown`'s three, then
    /// `ITaskbarList`'s five).
    #[repr(C)]
    struct Functions {
        _query_interface: usize,
        _add_ref: usize,
        _release: usize,
        hr_init: unsafe extern "system" fn(this: *mut c_void) -> i32,
        _add_tab: usize,
        _delete_tab: usize,
        _activate_tab: usize,
        _set_active_alt: usize,
        mark_fullscreen_window: unsafe extern "system" fn(this: *mut c_void, window: isize, fullscreen: i32) -> i32,
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const c_void, model: u32) -> i32;
        fn CoCreateInstance(class: *const Guid, outer: *mut c_void, context: u32, interface: *const Guid, object: *mut *mut c_void) -> i32;
    }

    static ASK: OnceLock<Option<Sender<(isize, bool)>>> = OnceLock::new();

    /// The taskbar is told `window` is a full-screen window or not (on the
    /// thread of its own, later).
    pub(super) fn ask(window: isize, fullscreen: bool) {
        let sender = ASK.get_or_init(|| {
            let (tell, told) = channel::<(isize, bool)>();
            let spawned = std::thread::Builder::new().name("larp-fullscreen-mark".into()).spawn(move || {
                // SAFETY: COM on this thread (an apartment of its own), then
                // one object of the shell's, kept and used on this thread only.
                let object = unsafe {
                    let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);
                    let mut object: *mut c_void = std::ptr::null_mut();
                    let made = CoCreateInstance(&CLASS, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &INTERFACE, &mut object);
                    if made < 0 || object.is_null() {
                        tracing::warn!(result = format_args!("{made:#010x}"), "display mode: no taskbar list; the taskbar is not told of full screen");
                        std::ptr::null_mut()
                    } else {
                        let functions = &**object.cast::<*const Functions>();
                        let init = (functions.hr_init)(object);
                        if init < 0 {
                            tracing::warn!(result = format_args!("{init:#010x}"), "display mode: the taskbar list did not start; the taskbar is not told of full screen");
                        }
                        object
                    }
                };
                for (window, fullscreen) in told {
                    if object.is_null() {
                        continue;
                    }
                    // SAFETY: this thread's live object; a window that is gone is refused.
                    let result = unsafe {
                        let functions = &**object.cast::<*const Functions>();
                        (functions.mark_fullscreen_window)(object, window, i32::from(fullscreen))
                    };
                    if result < 0 {
                        tracing::debug!(result = format_args!("{result:#010x}"), fullscreen, "display mode: the taskbar refused the window's mark");
                    }
                }
            });
            spawned.ok().map(|_| tell)
        });
        if let Some(sender) = sender {
            let _ = sender.send((window, fullscreen));
        }
    }
}

/// Private message to the window's own thread: the mode applied there
/// ([`apply`]); its `wparam` is the [`When`].
pub(crate) const WM_APP_DISPLAY_MODE: u32 = 0x8000 + 0x4C;
const WM_WINDOWPOSCHANGED: u32 = 0x0047;
const WM_STYLECHANGED: u32 = 0x007D;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSCHAR: u32 = 0x0106;

/// When the mode is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    /// The swap chain was made, the window still hidden by the splash
    /// screen: its place only.
    SwapChain = 1,
    /// The window is shown (the splash screen ended, or there was none).
    Reveal = 2,
    /// The window got its frame or another place back ([`put_back`]).
    Watch = 3,
    /// The menu over the game, or the settings file read again.
    Menu = 4,
    AltEnter = 5,
    /// The monitor's size changed.
    DisplayChange = 6,
}

impl When {
    fn of(wparam: usize) -> Self {
        match wparam {
            1 => Self::SwapChain,
            3 => Self::Watch,
            4 => Self::Menu,
            5 => Self::AltEnter,
            6 => Self::DisplayChange,
            _ => Self::Reveal,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::SwapChain => "swapchain",
            Self::Reveal => "reveal",
            Self::Watch => "watch",
            Self::Menu => "menu",
            Self::AltEnter => "alt+enter",
            Self::DisplayChange => "display change",
        }
    }
}

/// The mode wanted now, the one last applied, the last of the two that
/// cover the monitor that was wanted (Alt+Enter's way back), and the
/// settings file's at the start ([`DisplayMode::code`]; 0 none).
static WANTED: AtomicU8 = AtomicU8::new(0);
static CURRENT: AtomicU8 = AtomicU8::new(0);
static COVERING: AtomicU8 = AtomicU8::new(0);
static FILE_AT_START: AtomicU8 = AtomicU8::new(0);
/// The mode at the start ([`start`]), decided once.
static START: OnceLock<DisplayMode> = OnceLock::new();
/// Whether the layer gave the window `WS_POPUP` (full screen), to be taken
/// off again by another mode.
static POPUP_ADDED: AtomicBool = AtomicBool::new(false);
/// [`apply`] is changing the window: what it sends the window is not watched.
static SWITCHING: AtomicBool = AtomicBool::new(false);
/// A [`When::Watch`] apply was posted and has not run yet.
static WATCH_POSTED: AtomicBool = AtomicBool::new(false);
/// When the window was last shown in its mode, and times put back since.
static SHOWN_AT: Mutex<Option<Instant>> = Mutex::new(None);
static AGAIN: AtomicU8 = AtomicU8::new(0);
/// The window whose taskbar mark was last asked, and the mark.
static MARKED: Mutex<Option<(isize, bool)>> = Mutex::new(None);

/// How a window was before it was put over its monitor: its frame, place
/// and size come back from this.
struct Windowed {
    window: isize,
    style: isize,
    ex_style: isize,
    placement: win::Placement,
}

static SAVED: Mutex<Option<Windowed>> = Mutex::new(None);

fn load(mode: &AtomicU8) -> Option<DisplayMode> {
    DisplayMode::of_code(mode.load(Ordering::Acquire))
}

fn store(at: &AtomicU8, mode: Option<DisplayMode>) {
    at.store(mode.map_or(0, DisplayMode::code), Ordering::Release);
}

/// `to` is the mode wanted (and Alt+Enter's way back, if it covers the monitor).
fn want(to: DisplayMode) {
    store(&WANTED, Some(to));
    if to.covers() {
        store(&COVERING, Some(to));
    }
}

/// The mode at the start ([`start_mode`]), decided at the first call and said in the log.
fn start() -> DisplayMode {
    *START.get_or_init(|| {
        let var = |name: &str| std::env::var(name).ok();
        let env = from_env(
            var("LARP_DISPLAY_MODE").as_deref(),
            var("DARNER_DISPLAY_MODE").as_deref(),
            var("LARP_BORDERLESS").as_deref(),
        );
        for (name, value) in &env.unknown {
            tracing::warn!("display mode: {name}={value} is not fullscreen, borderless or windowed; not used");
        }
        let (mode, from, ignored) = start_mode(env.mode, load(&FILE_AT_START));
        tracing::info!("display mode: asked={} from={from}", mode.word());
        if let Some(file) = ignored {
            tracing::info!(
                "display mode: settings.ini display_mode={} ignored at start (the launcher's {} wins)",
                file.word(),
                mode.word()
            );
        }
        mode
    })
}

/// Whether the game's window starts over its whole monitor (full screen or
/// borderless): the splash screen's, which fills the monitor then.
pub(crate) fn starts_covering() -> bool {
    start().covers()
}

/// The settings option `display_mode` (`None`: its default, the start's
/// mode) from `from` ([`DisplayFrom`]).
pub fn ask_display_mode(mode: Option<DisplayMode>, from: DisplayFrom) {
    if from == DisplayFrom::Startup {
        store(&FILE_AT_START, mode);
        return;
    }
    if !taken(from, mode, load(&FILE_AT_START)) {
        tracing::debug!(asked = mode.map_or("default", DisplayMode::word), "display mode: the settings file says what it said at the start; not taken");
        return;
    }
    let to = mode.unwrap_or_else(start);
    want(to);
    let said = if from == DisplayFrom::Menu { "menu" } else { "settings.ini changed" };
    tracing::info!("display mode: asked={} from={said}", to.word());
    post(crate::host::shown_in(), When::Menu);
}

/// FAVELA (20/12): the mode the window is in, in a word; the one asked for while it could not be
/// put in any ([`apply`]: a window whose place the system does not say), so that the benchmark's
/// result always has one (without it the launcher would not let the result go).
pub fn mode_word() -> &'static str {
    load(&CURRENT).or_else(|| load(&WANTED)).unwrap_or_else(start).word()
}

/// The menu's line for the option: the mode the window is in.
pub fn display_mode_status() -> String {
    let key = match load(&CURRENT) {
        Some(DisplayMode::Fullscreen) => "status.display_fullscreen",
        Some(DisplayMode::Borderless) => "status.display_borderless",
        Some(DisplayMode::Windowed) => "status.display_windowed",
        None => return String::new(),
    };
    larp_core::i18n::text(key).to_owned()
}

/// The swap chain was made for `window` (`host`): its place now, still
/// hidden by the splash screen; or, with none covering, all of it, and in front.
pub(crate) fn swap_chain_made(window: isize) {
    let first = start();
    if load(&WANTED).is_none() {
        want(first);
    }
    // (FAVELA: in the launcher's preparation of the shaders the window is never shown nor put
    // in front, `crate::prep_only`: its place only, as under the splash screen.)
    if crate::splash::covering() || crate::prep_only::on() {
        post(window, When::SwapChain);
    } else {
        in_front(window);
        post(window, When::Reveal);
    }
}

/// The splash screen ended (`splash`, its thread's end): the window shown
/// in, in its mode and in front.
pub(crate) fn revealed() {
    let window = crate::host::shown_in();
    if window == 0 || crate::prep_only::on() {
        return;
    }
    in_front(window);
    post(window, When::Reveal);
}

/// The splash screen ended handing the game's window to the card drawn in
/// it (`splash`), the game not ready yet: the window in its mode; put in
/// front only if one of this process's windows (the screen) is, never its
/// button flashed (that says the game is ready, [`ready_notice`]).
pub(crate) fn handed_to_card() {
    let window = crate::host::shown_in();
    if window == 0 || crate::prep_only::on() {
        return;
    }
    if ours_in_front() {
        in_front(window);
    }
    post(window, When::Reveal);
}

/// The game is ready under the card (`splash`): if its window is not the one
/// in front, or is minimized, its taskbar button flashes until it is, as at
/// the end of the splash screen ([`in_front`]).
pub(crate) fn ready_notice() {
    let window = crate::host::shown_in();
    if window == 0 || crate::prep_only::on() {
        return;
    }
    // SAFETY: a plain query.
    if unsafe { win::GetForegroundWindow() } == window && !iconic(window) {
        return;
    }
    let flash = win::FlashInfo {
        size: size_of::<win::FlashInfo>() as u32,
        window,
        flags: win::FLASHW_TRAY | win::FLASHW_TIMERNOFG,
        count: 0,
        timeout: 0,
    };
    // SAFETY: a structure of its size; a window that is gone is refused.
    unsafe { win::FlashWindowEx(&flash) };
    let other = foreground_process();
    tracing::info!(
        "display mode: the game is ready while not in front (in front: {} pid {other}); button flashes",
        program_of(other)
    );
}

/// The process of the window in front (0: none).
fn foreground_process() -> u32 {
    let mut process = 0u32;
    // SAFETY: plain queries.
    unsafe { win::GetWindowThreadProcessId(win::GetForegroundWindow(), &mut process) };
    process
}

/// Whether the window in front is one of this process's.
fn ours_in_front() -> bool {
    foreground_process() == std::process::id()
}

/// The file name of process `id`'s program, for the log ("?" when it is not
/// known).
fn program_of(id: u32) -> String {
    if id == 0 {
        return "none".to_owned();
    }
    let mut name = [0u16; 520];
    let mut size = name.len() as u32;
    // SAFETY: a handle opened, queried into our buffer (its size given) and closed.
    let read = unsafe {
        let process = win::OpenProcess(win::PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process == 0 {
            return "?".to_owned();
        }
        let read = win::QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut size);
        win::CloseHandle(process);
        read
    };
    if read == 0 {
        return "?".to_owned();
    }
    let path = String::from_utf16_lossy(&name[..(size as usize).min(name.len())]);
    path.rsplit(|c| c == '\\' || c == '/').next().unwrap_or_default().to_owned()
}

/// `window` in front, if this process may (its window is in front); else
/// its taskbar button flashes until it is.
fn in_front(window: isize) {
    if crate::prep_only::on() {
        return;
    }
    if ours_in_front() {
        // SAFETY: a window of this process; this process is in front.
        unsafe {
            if win::GetForegroundWindow() != window {
                win::SetForegroundWindow(window);
            }
        }
        return;
    }
    let flash = win::FlashInfo {
        size: size_of::<win::FlashInfo>() as u32,
        window,
        flags: win::FLASHW_TRAY | win::FLASHW_TIMERNOFG,
        count: 0,
        timeout: 0,
    };
    // SAFETY: a structure of its size; a window that is gone is refused.
    unsafe { win::FlashWindowEx(&flash) };
    let other = foreground_process();
    tracing::info!(
        "display mode: not in front at reveal (in front: {} pid {other}); button flashes",
        program_of(other)
    );
}

/// The mode applied on `window`'s own thread, at its next message.
fn post(window: isize, when: When) {
    if window == 0 {
        return;
    }
    // SAFETY: a plain post; a window that is gone makes it fail, nothing else.
    if unsafe { win::PostMessageW(window, WM_APP_DISPLAY_MODE, when as usize, 0) } == 0 {
        tracing::warn!(when = when.word(), "display mode: the window's thread was not told (PostMessage failed)");
        if when == When::Watch {
            WATCH_POSTED.store(false, Ordering::Release);
        }
    }
}

/// A window's style, place and monitor.
struct Place {
    style: isize,
    ex_style: isize,
    rect: Rect,
    monitor: Rect,
    work: Rect,
}

fn place(window: isize) -> Option<Place> {
    let mut rect = Rect::default();
    let mut info = win::MonitorInfo { size: size_of::<win::MonitorInfo>() as u32, ..Default::default() };
    // SAFETY: plain queries into our structures, their sizes given.
    unsafe {
        if win::GetWindowRect(window, &mut rect) == 0 {
            return None;
        }
        let monitor = win::MonitorFromWindow(window, win::MONITOR_DEFAULTTONEAREST);
        if monitor == 0 || win::GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        Some(Place {
            style: win::GetWindowLongPtrW(window, win::GWL_STYLE),
            ex_style: win::GetWindowLongPtrW(window, win::GWL_EXSTYLE),
            rect,
            monitor: info.monitor,
            work: info.work,
        })
    }
}

fn iconic(window: isize) -> bool {
    // SAFETY: a plain query.
    unsafe { win::IsIconic(window) != 0 }
}

/// Ends [`SWITCHING`] however [`apply`] returns.
struct Switched;

impl Drop for Switched {
    fn drop(&mut self) {
        SWITCHING.store(false, Ordering::Release);
    }
}

/// The taskbar told whether `window` is a full-screen window, once for each change.
fn mark_fullscreen(window: isize, on: bool) {
    let mut marked = MARKED.lock().unwrap_or_else(|e| e.into_inner());
    if *marked != Some((window, on)) {
        *marked = Some((window, on));
        mark::ask(window, on);
    }
}

/// The wanted mode on `window`, on its own thread: what differs of its
/// style, frame and place, then (but at [`When::SwapChain`]) the taskbar's
/// mark (full screen only).
fn apply(window: isize, when: When) {
    if when == When::Watch {
        WATCH_POSTED.store(false, Ordering::Release);
    }
    let Some(mode) = load(&WANTED) else { return };
    if SWITCHING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _done = Switched;
    if iconic(window) {
        tracing::debug!(mode = mode.word(), when = when.word(), "display mode: the window is minimised; applied when it is shown again");
        return;
    }
    let Some(before) = place(window) else {
        tracing::warn!(mode = mode.word(), when = when.word(), "display mode: the window's place or its monitor is not known; it stays as it is");
        return;
    };
    if mode.covers() {
        cover(window, &before, mode == DisplayMode::Fullscreen);
    } else {
        frame(window, &before);
    }
    store(&CURRENT, Some(mode));
    let after = place(window).unwrap_or(before);
    // SAFETY: a plain query.
    let front = unsafe { win::GetForegroundWindow() } == window;
    if when != When::SwapChain {
        mark_fullscreen(window, mode == DisplayMode::Fullscreen);
    }
    if when == When::Reveal {
        *SHOWN_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        AGAIN.store(0, Ordering::Release);
    }
    // SAFETY: a plain query.
    let dpi_aware = unsafe { win::IsProcessDPIAware() } != 0;
    tracing::info!(
        "display mode: applied {} when={} rect={} monitor={} dpi_aware={dpi_aware} foreground={front} popup={}",
        mode.word(),
        when.word(),
        after.rect,
        after.monitor,
        after.style & WS_POPUP != 0
    );
    // FAVELA: `LARP_DPI_AWARE=1`'s proof (`apps/larp` `dpi`, larpcity/larp#2600),
    // once: the awareness the window was made with, its DPI, and its and its
    // monitor's rectangles (physical pixels when per-monitor aware).
    static DPI_SAID: AtomicBool = AtomicBool::new(false);
    if !DPI_SAID.swap(true, Ordering::Relaxed) && larp_core::switch::on("LARP_DPI_AWARE") {
        // SAFETY: plain queries of a window of this process.
        let (awareness, dpi) = unsafe {
            (win::GetAwarenessFromDpiAwarenessContext(win::GetWindowDpiAwarenessContext(window)), win::GetDpiForWindow(window))
        };
        tracing::info!(
            target: "larp_gpu::host",
            "LARP_DPI_AWARE=1: the window is {} (dpi {dpi}, dpi_aware={dpi_aware}): window {} monitor {}",
            dpi_awareness_word(awareness),
            after.rect,
            after.monitor
        );
    }
}

/// `DPI_AWARENESS` in words (`GetAwarenessFromDpiAwarenessContext`).
fn dpi_awareness_word(awareness: i32) -> &'static str {
    match awareness {
        0 => "DPI-unaware (scaled by Windows)",
        1 => "system DPI aware",
        2 => "per-monitor DPI aware",
        _ => "of an unknown DPI awareness",
    }
}

/// `window` over its monitor without a frame, a pop-up window if `popup`
/// ([`covering_style`]), how it was kept first if it had a frame.
fn cover(window: isize, p: &Place, popup: bool) {
    let (style, added) = covering_style(p.style, popup, POPUP_ADDED.load(Ordering::Acquire));
    if over_monitor(p.style, p.rect, p.monitor) && style == p.style {
        return;
    }
    if framed(p.style) {
        let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        if saved.as_ref().is_none_or(|w| w.window != window) {
            let mut placement = win::Placement::default();
            // SAFETY: a structure whose length says its size.
            if unsafe { win::GetWindowPlacement(window, &mut placement) } != 0 {
                *saved = Some(Windowed { window, style: p.style, ex_style: p.ex_style, placement });
            }
        }
    }
    let m = p.monitor;
    // SAFETY: our caller's window, on its own thread (the lock above let go:
    // these send it messages).
    unsafe {
        win::SetWindowLongPtrW(window, win::GWL_STYLE, style);
        win::SetWindowLongPtrW(window, win::GWL_EXSTYLE, p.ex_style & !EDGES);
        win::SetWindowPos(
            window,
            0,
            m.left,
            m.top,
            m.right - m.left,
            m.bottom - m.top,
            win::SWP_NOZORDER | win::SWP_NOOWNERZORDER | win::SWP_NOACTIVATE | win::SWP_FRAMECHANGED,
        );
    }
    POPUP_ADDED.store(added, Ordering::Release);
}

/// `window` with its frame: how it was before it covered its monitor, else
/// a frame put on and a place inside its monitor's work area.
fn frame(window: isize, p: &Place) {
    if framed(p.style) {
        return;
    }
    let saved = SAVED.lock().unwrap_or_else(|e| e.into_inner()).take().filter(|w| w.window == window);
    // (The style kept is from before the layer's `WS_POPUP`; without one, it is taken off here.)
    let added = POPUP_ADDED.swap(false, Ordering::AcqRel);
    // SAFETY: our caller's window, on its own thread; the lock let go.
    unsafe {
        match saved {
            Some(was) => {
                win::SetWindowLongPtrW(window, win::GWL_STYLE, was.style);
                win::SetWindowLongPtrW(window, win::GWL_EXSTYLE, was.ex_style);
                win::SetWindowPlacement(window, &was.placement);
                // The frame put back is drawn.
                win::SetWindowPos(
                    window,
                    0,
                    0,
                    0,
                    0,
                    0,
                    win::SWP_NOMOVE | win::SWP_NOSIZE | win::SWP_NOZORDER | win::SWP_NOOWNERZORDER | win::SWP_NOACTIVATE | win::SWP_FRAMECHANGED,
                );
            }
            None => {
                let r = windowed_rect(p.work, p.rect.right - p.rect.left, p.rect.bottom - p.rect.top);
                let popup = if added { WS_POPUP } else { 0 };
                win::SetWindowLongPtrW(window, win::GWL_STYLE, (p.style & !popup) | FRAME);
                win::SetWindowPos(
                    window,
                    0,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    win::SWP_NOZORDER | win::SWP_NOOWNERZORDER | win::SWP_NOACTIVATE | win::SWP_FRAMECHANGED,
                );
            }
        }
    }
}

/// Whether `window` is the one the picture is shown in, out from under the
/// splash screen.
fn shown(window: isize) -> bool {
    window != 0 && window == crate::host::shown_in() && !crate::splash::covering()
}

/// A change of `window`'s place or style: put back over its monitor if it
/// lost it shortly after it was shown ([`put_back`]).
fn watch(window: isize) {
    if !shown(window) || SWITCHING.load(Ordering::Acquire) || WATCH_POSTED.load(Ordering::Acquire) {
        return;
    }
    let Some(mode) = load(&CURRENT) else { return };
    if !mode.covers() {
        return;
    }
    let Some(p) = place(window) else { return };
    let shown_at = *SHOWN_AT.lock().unwrap_or_else(|e| e.into_inner());
    let since_shown = shown_at.map(|at| at.elapsed());
    let seen = Seen {
        mode,
        style: p.style,
        rect: p.rect,
        monitor: p.monitor,
        iconic: iconic(window),
        since_shown,
        again: AGAIN.load(Ordering::Acquire),
    };
    if put_back(&seen) {
        let n = AGAIN.fetch_add(1, Ordering::AcqRel) + 1;
        tracing::info!(
            "display mode: the window got its frame/place back (style={:#x} rect={}), applied again {n}/{AGAIN_MOST}",
            p.style,
            p.rect
        );
        WATCH_POSTED.store(true, Ordering::Release);
        post(window, When::Watch);
    }
}

/// For the procedure of the window the picture may be shown in (the
/// title's, through `larp-hle`, or the layer's own), before anything else
/// sees `message`: true if it is the layer's and goes no further (its
/// private message, Alt+Enter). Changes of place are only looked at.
pub(crate) fn message(window: isize, message: u32, wparam: usize, lparam: isize) -> bool {
    match message {
        WM_APP_DISPLAY_MODE => {
            if window != 0 && window == crate::host::shown_in() {
                apply(window, When::of(wparam));
            }
            return true;
        }
        WM_WINDOWPOSCHANGED | WM_STYLECHANGED => watch(window),
        WM_DISPLAYCHANGE => {
            crate::outputrate::display_changed();
            if shown(window) && load(&CURRENT).is_some_and(DisplayMode::covers) {
                post(window, When::DisplayChange);
            }
        }
        _ => {}
    }
    alt_enter(window, message, wparam, lparam)
}

/// Alt+Enter in the window the picture is shown in: between its mode and a
/// window with its frame ([`alt_enter_to`]). The swap chain is not touched:
/// its buffers keep the title's size and stretch to the window.
fn alt_enter(window: isize, message: u32, wparam: usize, lparam: isize) -> bool {
    // Alt held: bit 29 of the key's flags.
    const ALT: isize = 1 << 29;
    // The key was already down: a repeat.
    const REPEAT: isize = 1 << 30;
    const VK_RETURN: usize = 0x0D;
    let enter = match message {
        WM_SYSKEYDOWN => wparam == VK_RETURN,
        // The character the key makes, which the default procedure would
        // turn into the window menu's key.
        WM_SYSCHAR => wparam == usize::from(b'\r'),
        _ => false,
    };
    if !enter || lparam & ALT == 0 || window == 0 || window != crate::host::shown_in() {
        return false;
    }
    if message == WM_SYSKEYDOWN && lparam & REPEAT == 0 {
        let now = load(&CURRENT).or_else(|| load(&WANTED)).unwrap_or(DisplayMode::Windowed);
        let to = alt_enter_to(now, load(&COVERING).unwrap_or(DisplayMode::Fullscreen));
        want(to);
        tracing::info!("display mode: asked={} from=alt+enter", to.word());
        apply(window, When::AltEnter);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_and_numbers_of_each_mode() {
        for mode in [DisplayMode::Fullscreen, DisplayMode::Borderless, DisplayMode::Windowed] {
            assert_eq!(DisplayMode::of(mode.word()), Some(mode));
            assert_eq!(DisplayMode::of_value(mode.value()), Some(mode));
            assert_eq!(DisplayMode::of_code(mode.code()), Some(mode));
        }
        assert_eq!(DisplayMode::of_value(3.0), None);
        assert_eq!(DisplayMode::of_code(0), None);
        assert!(DisplayMode::Fullscreen.covers() && DisplayMode::Borderless.covers() && !DisplayMode::Windowed.covers());
    }

    /// The values `LARP_DISPLAY_MODE` took before stay what they meant;
    /// `exclusive` is full screen (no DXGI exclusive mode).
    #[test]
    fn the_old_words_are_still_read() {
        for word in ["fullscreen", "FullScreen", " exclusive ", "full", "full-screen", "full_screen"] {
            assert_eq!(DisplayMode::of(word), Some(DisplayMode::Fullscreen), "{word}");
        }
        for word in ["borderless", "Borderless-Fullscreen", "borderless_fullscreen", "borderless-window"] {
            assert_eq!(DisplayMode::of(word), Some(DisplayMode::Borderless), "{word}");
        }
        for word in ["windowed", "WINDOW"] {
            assert_eq!(DisplayMode::of(word), Some(DisplayMode::Windowed), "{word}");
        }
        for word in ["", "on", "1", "tela cheia", "maximized"] {
            assert_eq!(DisplayMode::of(word), None, "{word}");
        }
    }

    #[test]
    fn larp_display_mode_comes_first_then_its_old_names() {
        assert_eq!(from_env(None, None, None), FromEnv::default());
        let env = from_env(Some("windowed"), Some("borderless"), Some("1"));
        assert_eq!(env.mode, Some((DisplayMode::Windowed, "LARP_DISPLAY_MODE")));
        assert!(env.unknown.is_empty());
        assert_eq!(from_env(None, Some("exclusive"), None).mode, Some((DisplayMode::Fullscreen, "DARNER_DISPLAY_MODE")));
        assert_eq!(from_env(Some("  "), None, Some("on")).mode, Some((DisplayMode::Borderless, "LARP_BORDERLESS")));
        assert_eq!(from_env(None, None, Some("0")).mode, Some((DisplayMode::Windowed, "LARP_BORDERLESS")));
        // A value it does not know is said, and the next variable is read.
        let env = from_env(Some("tela-cheia"), None, Some("off"));
        assert_eq!(env.mode, Some((DisplayMode::Windowed, "LARP_BORDERLESS")));
        assert_eq!(env.unknown, vec![("LARP_DISPLAY_MODE", "tela-cheia".to_owned())]);
        assert_eq!(from_env(None, None, Some("borderless")).unknown, vec![("LARP_BORDERLESS", "borderless".to_owned())]);
    }

    /// Without the launcher's variable the settings file decides, else full
    /// screen; with it, the variable wins and a different file value is said.
    #[test]
    fn the_start_is_the_launchers_then_the_files_then_full_screen() {
        use DisplayMode::*;
        assert_eq!(start_mode(None, None), (Fullscreen, "default", None));
        assert_eq!(start_mode(None, Some(Windowed)), (Windowed, "settings.ini", None));
        assert_eq!(start_mode(Some((Borderless, "LARP_DISPLAY_MODE")), None), (Borderless, "LARP_DISPLAY_MODE", None));
        assert_eq!(
            start_mode(Some((Fullscreen, "LARP_DISPLAY_MODE")), Some(Windowed)),
            (Fullscreen, "LARP_DISPLAY_MODE", Some(Windowed))
        );
        assert_eq!(start_mode(Some((Windowed, "LARP_DISPLAY_MODE")), Some(Windowed)), (Windowed, "LARP_DISPLAY_MODE", None));
    }

    /// An old `borderless = off` left in the file does not undo the
    /// launcher's choice; the menu always changes it.
    #[test]
    fn what_the_settings_file_says_later_is_taken_only_if_it_changed() {
        use DisplayFrom::*;
        use DisplayMode::*;
        assert!(!taken(Startup, Some(Windowed), None));
        assert!(!taken(Watch, Some(Windowed), Some(Windowed)));
        assert!(!taken(Watch, None, None));
        assert!(taken(Watch, Some(Fullscreen), Some(Windowed)));
        assert!(taken(Watch, None, Some(Windowed)));
        assert!(taken(Menu, Some(Windowed), Some(Windowed)));
        assert!(taken(Menu, None, None));
    }

    #[test]
    fn alt_enter_goes_between_the_mode_and_a_window() {
        use DisplayMode::*;
        assert_eq!(alt_enter_to(Fullscreen, Fullscreen), Windowed);
        assert_eq!(alt_enter_to(Borderless, Borderless), Windowed);
        assert_eq!(alt_enter_to(Windowed, Borderless), Borderless);
        assert_eq!(alt_enter_to(Windowed, Fullscreen), Fullscreen);
        assert_eq!(alt_enter_to(Windowed, Windowed), Fullscreen);
    }

    const MONITOR: Rect = Rect { left: 0, top: 0, right: 2560, bottom: 1600 };
    /// `WS_OVERLAPPEDWINDOW | WS_VISIBLE`, and the same without the frame.
    const FRAMED: isize = 0x00CF_0000 | 0x1000_0000;
    const BARE: isize = 0x1000_0000;

    #[test]
    fn a_window_covers_its_monitor_only_without_frame_and_in_its_place() {
        assert!(framed(FRAMED) && !framed(BARE));
        assert!(framed(0x0004_0000) && framed(0x0080_0000));
        assert_eq!(FRAMED & !FRAME, BARE);
        assert!(over_monitor(BARE, MONITOR, MONITOR));
        assert!(!over_monitor(FRAMED, MONITOR, MONITOR));
        // (the title's window fitted into the work area, the taskbar under it)
        assert!(!over_monitor(BARE, Rect { left: 0, top: 0, right: 2560, bottom: 1552 }, MONITOR));
    }

    fn seen(style: isize, rect: Rect) -> Seen {
        Seen {
            mode: DisplayMode::Fullscreen,
            style,
            rect,
            monitor: MONITOR,
            iconic: false,
            since_shown: Some(Duration::from_secs(2)),
            again: 0,
        }
    }

    /// The window shown over its monitor that gets its frame or another
    /// place back from the title is put back: shortly after it was shown,
    /// three times at most, never when minimised, never in a window's mode.
    #[test]
    fn a_frame_or_place_given_back_is_put_back_a_few_times_shortly_after() {
        let work = Rect { left: 0, top: 0, right: 2560, bottom: 1552 };
        assert!(!put_back(&seen(BARE, MONITOR)));
        assert!(put_back(&seen(FRAMED, MONITOR)));
        assert!(put_back(&seen(BARE, work)));
        assert!(put_back(&seen(FRAMED, work)));
        assert!(put_back(&Seen { mode: DisplayMode::Borderless, ..seen(FRAMED, work) }));
        assert!(!put_back(&Seen { mode: DisplayMode::Windowed, ..seen(FRAMED, work) }));
        assert!(!put_back(&Seen { iconic: true, ..seen(BARE, Rect { left: -32000, top: -32000, right: -31840, bottom: -31972 }) }));
        assert!(!put_back(&Seen { since_shown: None, ..seen(FRAMED, work) }));
        assert!(put_back(&Seen { since_shown: Some(WATCH), ..seen(FRAMED, work) }));
        assert!(!put_back(&Seen { since_shown: Some(WATCH + Duration::from_millis(1)), ..seen(FRAMED, work) }));
        assert!(put_back(&Seen { again: AGAIN_MOST - 1, ..seen(FRAMED, work) }));
        assert!(!put_back(&Seen { again: AGAIN_MOST, ..seen(FRAMED, work) }));
    }

    /// Full screen is a pop-up window without frame; borderless only without
    /// frame, the title's own `WS_POPUP` kept and the layer's taken off.
    #[test]
    fn full_screen_is_a_pop_up_and_borderless_keeps_the_titles_style() {
        const VISIBLE: isize = 0x1000_0000;
        let with_frame = FRAME | VISIBLE;
        assert_eq!(WS_POPUP as u32, 0x8000_0000);
        assert_eq!(covering_style(with_frame, true, false), (VISIBLE | WS_POPUP, true));
        assert_eq!(covering_style(with_frame, false, false), (VISIBLE, false));
        // Full screen to borderless: the layer's pop-up goes; and back.
        assert_eq!(covering_style(VISIBLE | WS_POPUP, false, true), (VISIBLE, false));
        assert_eq!(covering_style(VISIBLE, true, false), (VISIBLE | WS_POPUP, true));
        // A title's own pop-up window: never the layer's to take off.
        assert_eq!(covering_style(VISIBLE | WS_POPUP, true, false), (VISIBLE | WS_POPUP, false));
        assert_eq!(covering_style(VISIBLE | WS_POPUP, false, false), (VISIBLE | WS_POPUP, false));
        assert!(!framed(covering_style(with_frame, true, false).0));
    }

    #[test]
    fn a_window_given_its_frame_fits_in_the_work_area() {
        let work = Rect { left: 0, top: 0, right: 2560, bottom: 1552 };
        // The monitor's size, 16:10, into nine tenths of the work area.
        let r = windowed_rect(work, 2560, 1600);
        assert_eq!((r.right - r.left, r.bottom - r.top), (2234, 1396));
        assert_eq!((r.left, r.top), ((2560 - 2234) / 2, (1552 - 1396) / 2));
        // A small one keeps its size, centred.
        let r = windowed_rect(work, 1280, 720);
        assert_eq!(r, Rect { left: 640, top: 416, right: 1920, bottom: 1136 });
        // A work area not at 0 (a second monitor on the left).
        let r = windowed_rect(Rect { left: -1920, top: 0, right: 0, bottom: 1040 }, 0, 0);
        assert_eq!(r, Rect { left: -1824, top: 52, right: -96, bottom: 988 });
        assert_eq!(windowed_rect(Rect::default(), 100, 100), Rect::default());
    }

    #[test]
    fn the_private_message_says_when() {
        for when in [When::SwapChain, When::Reveal, When::Watch, When::Menu, When::AltEnter, When::DisplayChange] {
            assert_eq!(When::of(when as usize), when);
        }
        assert_eq!(WM_APP_DISPLAY_MODE, 0x804C);
    }

    #[test]
    fn the_structures_have_windows_sizes() {
        assert_eq!(size_of::<win::Placement>(), 44);
        assert_eq!(size_of::<win::MonitorInfo>(), 40);
        assert_eq!(size_of::<win::FlashInfo>(), if cfg!(target_pointer_width = "64") { 32 } else { 20 });
        assert_eq!(size_of::<Rect>(), 16);
    }
}
