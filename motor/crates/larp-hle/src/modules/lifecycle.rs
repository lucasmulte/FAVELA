//! The title's life cycle. A console title is never told it is closing:
//! quitting it or launching a new game first suspends it (its suspend
//! routines run, and it has a second to save) and then ends the process.
//! Here the end also waits for a save operation under way (`saves_settle`:
//! some 0.3 s more at every end; at the worst the second above, 2 s of the
//! pipelines' cache, 3 s for routines that do not return and about 10 s of
//! a save that does not end).
//! Closing the title's window does the same here, and so does Windows when it
//! shuts down (`session_end`: the answer held for a few seconds); a new launch then starts
//! `larp` again, which waits for this process to be gone.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::too_many_arguments)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{self as wm, HMENU};
use windows_sys::core::{PCSTR, PCWSTR, w};

use crate::{HleModule, hle_export};

type Routine = extern "system" fn(quiesced: u8, context: *mut c_void);

// Port of VIctory's constrained-before-quiesced delivery. A desktop host
// does not deliver the constrained notification on a title window close.
type Registration = (usize, Routine, usize);
struct Subscribers {
    entries: Vec<Registration>,
    running: Vec<(usize, ThreadId)>,
}
struct Notifications {
    subscribers: Mutex<Subscribers>,
    done: Condvar,
}
impl Notifications {
    const fn new() -> Self {
        Self { subscribers: Mutex::new(Subscribers { entries: Vec::new(), running: Vec::new() }), done: Condvar::new() }
    }

    fn register(&self, routine: Option<Routine>, context: *mut c_void, out: *mut usize) -> u32 {
        let Some(routine) = routine else { return ERROR_INVALID_PARAMETER };
        if out.is_null() { return ERROR_INVALID_PARAMETER; }
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the title provides room for its token; publish it before the callback can run.
        unsafe { out.write(id) };
        state.entries.push((id, routine, context as usize));
        0
    }

    fn unregister(&self, id: usize) {
        let me = std::thread::current().id();
        let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        state.entries.retain(|entry| entry.0 != id);
        while state.running.iter().any(|t| t.0 == id && t.1 != me) {
            state = self.done.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn notify(&self) {
        let ids: Vec<_> = self.subscribers.lock().unwrap_or_else(|e| e.into_inner()).entries.iter().map(|e| e.0).collect();
        let me = std::thread::current().id();
        for id in ids {
            let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
            let Some((_, routine, context)) = state.entries.iter().find(|e| e.0 == id).copied() else { continue };
            state.running.push((id, me));
            drop(state);
            routine(1, context as *mut c_void);
            let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(i) = state.running.iter().rposition(|v| *v == (id, me)) { state.running.swap_remove(i); }
            drop(state);
            self.done.notify_all();
        }
    }
}

static CONSTRAINED: Notifications = Notifications::new();
static ROUTINES: Notifications = Notifications::new();

fn constrain_then_suspend(constrained: &Notifications, suspend: &Notifications) {
    constrained.notify();
    suspend.notify();
}

#[cfg(test)]
mod suspend_tests {
    use super::*;

    #[test]
    fn constrain_precedes_quiesce_and_can_cancel_a_later_callback() {
        struct State { suspend: Notifications, cancel: usize, calls: Mutex<Vec<u8>> }
        extern "system" fn prepare(flag: u8, ctx: *mut c_void) {
            // SAFETY: these callbacks run on this test's thread while the state lives.
            let s = unsafe { &*ctx.cast::<State>() };
            s.calls.lock().unwrap().push(flag);
            s.suspend.unregister(s.cancel);
        }
        extern "system" fn save(flag: u8, ctx: *mut c_void) {
            // SAFETY: same caller-owned test context as `prepare`.
            unsafe { &*ctx.cast::<State>() }.calls.lock().unwrap().push(1 + flag);
        }
        let mut s = State { suspend: Notifications::new(), cancel: 0, calls: Default::default() };
        let ctx = std::ptr::from_mut(&mut s).cast();
        let constrained = Notifications::new();
        let mut id = 0;
        assert_eq!(constrained.register(Some(prepare), ctx, &mut id), 0);
        assert_eq!(s.suspend.register(Some(save), ctx, &mut s.cancel), 0);
        assert_eq!(s.suspend.register(Some(save), ctx, &mut id), 0);
        constrain_then_suspend(&constrained, &s.suspend);
        assert_eq!(*s.calls.lock().unwrap(), [1, 2]);
    }
}

/// How long the console lets suspend routines run before it ends the title.
const SUSPEND_DEADLINE: Duration = Duration::from_secs(1);

/// The longest the end of the title waits for a save being written, counted
/// in looks [`SAVE_STEP`] apart (a little more by the clock, as much as the
/// system's timer rounds a step up).
const SAVE_WAIT: Duration = Duration::from_secs(10);
/// The saves are at rest once no save operation was seen for this long.
const SAVE_QUIET: Duration = Duration::from_millis(300);
const SAVE_STEP: Duration = Duration::from_millis(10);

/// How long the end waits for suspend routines that have not returned at
/// the console's deadline, before it looks at the saves alone.
const ROUTINES_WAIT: Duration = Duration::from_secs(3);

/// The suspend routines returned ([`end_title`]).
static SUSPENDED: AtomicBool = AtomicBool::new(false);

/// Waits until `idle` has said yes for `quiet` on end, looking every `step`
/// (`sleep` waits one), for at most `max`: whether it did. A look that says
/// no begins the quiet again. Time is counted by the steps waited.
fn settle(mut idle: impl FnMut() -> bool, max: Duration, quiet: Duration, step: Duration, mut sleep: impl FnMut(Duration)) -> bool {
    let (mut waited, mut still) = (Duration::ZERO, Duration::ZERO);
    loop {
        if idle() {
            if still >= quiet {
                return true;
            }
            still += step;
        } else {
            still = Duration::ZERO;
        }
        if waited >= max {
            return false;
        }
        sleep(step);
        waited += step;
    }
}

/// Before the process ends: a save operation under way is waited for (at
/// most [`SAVE_WAIT`]). If the suspend routines did not return in time, they
/// are waited for first (at most [`ROUTINES_WAIT`]): one of them may be on
/// its way to a save, which nothing shows until it is being written.
///
/// What this sees is an operation of `xgamesave` under way (a save being
/// written, and a read or a listing as well); not an update the title is
/// still filling before it submits it, and not what it writes by other
/// ways. A save that begins after the last look is cut by the end: saves
/// are made whole or not at all (`xgamesave`), so the one before it stays.
fn saves_settle() {
    let began = std::time::Instant::now();
    let suspended = || SUSPENDED.load(Ordering::Acquire);
    if !settle(suspended, ROUTINES_WAIT, Duration::ZERO, SAVE_STEP, std::thread::sleep) {
        tracing::warn!("title: the suspend routines had not returned {:.2} s on: the saves alone are waited for", began.elapsed().as_secs_f64());
    }
    let settled = settle(super::xgamesave::idle, SAVE_WAIT, SAVE_QUIET, SAVE_STEP, std::thread::sleep);
    let waited = began.elapsed().as_secs_f64();
    if settled {
        tracing::info!("title: no save operation under way ({waited:.2} s)");
    } else {
        tracing::warn!("title: a save operation was still under way after {waited:.2} s: ending all the same (the save before it stays whole)");
    }
}

#[cfg(test)]
mod settle_tests {
    use super::settle;
    use std::cell::Cell;
    use std::time::Duration;

    const STEP: Duration = Duration::from_millis(10);
    const QUIET: Duration = Duration::from_millis(300);
    const MAX: Duration = Duration::from_secs(10);

    /// `settle` over looks that say `idle(n)` at the n-th: its answer and
    /// the time it waited.
    fn run(idle: impl Fn(u32) -> bool) -> (bool, Duration) {
        let (looks, slept) = (Cell::new(0u32), Cell::new(Duration::ZERO));
        let settled = settle(
            || {
                looks.set(looks.get() + 1);
                idle(looks.get() - 1)
            },
            MAX,
            QUIET,
            STEP,
            |step| slept.set(slept.get() + step),
        );
        (settled, slept.get())
    }

    #[test]
    fn with_no_save_running_it_waits_the_quiet_and_no_more() {
        assert_eq!(run(|_| true), (true, QUIET));
    }

    #[test]
    fn a_save_being_written_is_waited_for_and_then_the_quiet() {
        // Busy for the first 2 s (200 looks), then at rest.
        assert_eq!(run(|n| n >= 200), (true, Duration::from_secs(2) + QUIET));
    }

    #[test]
    fn a_save_that_begins_in_the_quiet_begins_the_quiet_again() {
        // At rest, a save from 100 ms to 500 ms, at rest again.
        let (settled, waited) = run(|n| !(10..50).contains(&n));
        assert!(settled);
        assert_eq!(waited, Duration::from_millis(500) + QUIET);
    }

    #[test]
    fn with_no_quiet_asked_the_first_yes_is_enough() {
        // (As the wait for the suspend routines is: no quiet.)
        let waits = |idle: fn(u32) -> bool| {
            let (looks, slept) = (Cell::new(0u32), Cell::new(Duration::ZERO));
            let look = || {
                looks.set(looks.get() + 1);
                idle(looks.get() - 1)
            };
            (settle(look, Duration::from_secs(3), Duration::ZERO, STEP, |step| slept.set(slept.get() + step)), slept.get())
        };
        assert_eq!(waits(|_| true), (true, Duration::ZERO));
        assert_eq!(waits(|n| n >= 50), (true, Duration::from_millis(500)));
        assert_eq!(waits(|_| false), (false, Duration::from_secs(3)));
    }

    #[test]
    fn a_save_that_never_ends_is_given_up_at_the_limit() {
        assert_eq!(run(|_| false), (false, MAX));
    }

    #[test]
    fn a_save_that_ends_too_near_the_limit_is_given_up_too() {
        // Busy until 100 ms before the limit: the quiet does not fit.
        let (settled, waited) = run(|n| n >= 990);
        assert!(!settled);
        assert_eq!(waited, MAX);
    }
}

const ERROR_INVALID_PARAMETER: u32 = 87;

pub extern "system" fn RegisterAppStateChangeNotification(
    routine: Option<Routine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    ROUTINES.register(routine, context, registration)
}

pub extern "system" fn UnregisterAppStateChangeNotification(registration: usize) {
    ROUTINES.unregister(registration);
}

pub extern "system" fn RegisterAppConstrainedChangeNotification(
    routine: Option<Routine>, context: *mut c_void, registration: *mut usize,
) -> u32 {
    CONSTRAINED.register(routine, context, registration)
}

pub extern "system" fn UnregisterAppConstrainedChangeNotification(registration: usize) {
    CONSTRAINED.unregister(registration);
}

/// The window procedure a title window had before ours.
const TITLE_PROC: PCWSTR = w!("larp.wndproc");

pub extern "system" fn CreateWindowExW(
    ex_style: u32,
    class: PCWSTR,
    name: PCWSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (x, y, width, height) = fit(parent, x, y, width, height);
    let (style, show) = held_back(parent, style);
    let ex_style = quiet_ex_style(parent, ex_style);
    // SAFETY: the title's own arguments, forwarded (the size fitted).
    let hwnd = unsafe {
        wm::CreateWindowExW(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    hook(hwnd);
    game_icon(hwnd, parent);
    quiet_window(hwnd, parent);
    behind_splash(hwnd, parent, show);
    hwnd
}

/// See [`CreateWindowExW`].
pub extern "system" fn CreateWindowExA(
    ex_style: u32,
    class: PCSTR,
    name: PCSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (x, y, width, height) = fit(parent, x, y, width, height);
    let (style, show) = held_back(parent, style);
    let ex_style = quiet_ex_style(parent, ex_style);
    // SAFETY: the title's own arguments, forwarded (the size fitted).
    let hwnd = unsafe {
        wm::CreateWindowExA(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    hook(hwnd);
    game_icon(hwnd, parent);
    quiet_window(hwnd, parent);
    behind_splash(hwnd, parent, show);
    hwnd
}

/// FAVELA: the style for a top-level window made while the splash screen
/// covers the game (`larp_gpu::splash`), and whether [`behind_splash`] is to
/// show it: one made visible would be seen before it is hidden.
fn held_back(parent: HWND, style: u32) -> (u32, bool) {
    let hidden = larp_gpu::splash::covering() || larp_gpu::prep_only::on();
    let show = parent.is_null() && style & wm::WS_VISIBLE != 0 && hidden;
    (if show { style & !wm::WS_VISIBLE } else { style }, show)
}

/// FAVELA: the extended style of a top-level window of the title's in the launcher's
/// preparation of the shaders (`larp_gpu::prep_only`): a tool window (no taskbar button, not
/// in Alt+Tab) that is never activated. Unchanged otherwise.
fn quiet_ex_style(parent: HWND, ex_style: u32) -> u32 {
    if parent.is_null() && larp_gpu::prep_only::on() { prep_only_ex_style(ex_style) } else { ex_style }
}

/// [`quiet_ex_style`]'s change, pure.
fn prep_only_ex_style(ex_style: u32) -> u32 {
    (ex_style | wm::WS_EX_TOOLWINDOW | wm::WS_EX_NOACTIVATE) & !wm::WS_EX_APPWINDOW
}

/// FAVELA: in the launcher's preparation of the shaders, the title's new top-level window is
/// cloaked by the window manager before it is shown: never drawn, as visible as before to the
/// title, the swap chain and the start screen's press.
fn quiet_window(hwnd: HWND, parent: HWND) {
    if hwnd.is_null() || !parent.is_null() || !larp_gpu::prep_only::on() {
        return;
    }
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
    let on: i32 = 1;
    // SAFETY: a window this thread just created, and a BOOL of its size.
    let result = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_CLOAK as _, (&raw const on).cast(), 4) };
    if result < 0 {
        tracing::warn!(target: "larp_gpu::host", result = format_args!("{result:#010x}"), "prep-only: the title's window was not cloaked");
    } else {
        tracing::info!(target: "larp_gpu::host", "prep-only: the title's window is cloaked and never activated");
    }
}

/// Hides the title's new window behind the splash screen, if there is one.
fn behind_splash(hwnd: HWND, parent: HWND, show: bool) {
    if hwnd.is_null() || !parent.is_null() {
        return;
    }
    larp_gpu::splash::hide(hwnd as isize);
    if show {
        // (Never activated in the launcher's preparation of the shaders.)
        let how = if larp_gpu::prep_only::on() { wm::SW_SHOWNOACTIVATE } else { wm::SW_SHOW };
        // SAFETY: the window this thread just created.
        unsafe { wm::ShowWindow(hwnd, how) };
    }
}

/// A console title sizes its window to its render target (
/// the title: 3840x2160 on a Series X), which can exceed the host's screen.
/// A top-level window larger than the work area is shrunk to fit, keeping
/// its proportions, and centred; what it shows is scaled to it (the swap
/// chain stretches).
fn fit(parent: HWND, x: i32, y: i32, width: i32, height: i32) -> (i32, i32, i32, i32) {
    let mut area = RECT::default();
    // SAFETY: `area` receives the primary monitor's work area.
    let known =
        unsafe { wm::SystemParametersInfoW(wm::SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
    // FAVELA (23/12): in a process that knows the screen's scale
    // (`LARP_DPI_AWARE=1`) sizes are the monitor's pixels, which Windows does
    // not enlarge any more: the window is made as large as it was seen.
    let dpi = if parent.is_null() && larp_core::switch::on("LARP_DPI_AWARE") { system_dpi() } else { 96 };
    let fitted = fit_into(&area, at_dpi(width, dpi), at_dpi(height, dpi));
    if !parent.is_null() || known == 0 || fitted == (width, height) {
        return (x, y, width, height);
    }
    tracing::debug!(width, height, to = ?fitted, "title window: fitted to the screen");
    let (w, h) = fitted;
    let left = area.left + (area.right - area.left - w) / 2;
    let top = area.top + (area.bottom - area.top - h) / 2;
    (left, top, w, h)
}

/// The primary monitor's dots per inch as this process is told them (96 for
/// one that knows no scale).
fn system_dpi() -> u32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDpiForSystem() -> u32;
    }
    // SAFETY: a plain query.
    unsafe { GetDpiForSystem() }
}

/// A side of a window for a screen of `dpi` (100%: 96); as it is where it
/// is no length (`CW_USEDEFAULT`).
fn at_dpi(side: i32, dpi: u32) -> i32 {
    if side <= 0 { side } else { i32::try_from(i64::from(side) * i64::from(dpi.max(96)) / 96).unwrap_or(side) }
}

/// `width` x `height` scaled down to fit `area`, or unchanged if it fits
/// (or is `CW_USEDEFAULT`).
fn fit_into(area: &RECT, width: i32, height: i32) -> (i32, i32) {
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 || aw <= 0 || ah <= 0 || (width <= aw && height <= ah) {
        return (width, height);
    }
    let scale = f64::min(
        f64::from(aw) / f64::from(width),
        f64::from(ah) / f64::from(height),
    );
    (
        (f64::from(width) * scale) as i32,
        (f64::from(height) * scale) as i32,
    )
}

/// FAVELA: the game's own icon (`larp_gpu::icon`) on a top-level window of
/// the title's, in place of the blank one of a class without any.
fn game_icon(hwnd: HWND, parent: HWND) {
    if !hwnd.is_null() && parent.is_null() {
        crate::icon::put_on(hwnd as isize);
    }
}

/// Puts our procedure in front of the title's.
fn hook(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: a window this thread just created. The title's procedure is
    // stored before ours can run.
    unsafe {
        let title = wm::GetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC);
        wm::SetPropW(hwnd, TITLE_PROC, title as *mut c_void);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, window_proc as *const () as isize);
    }
    super::theme::apply(hwnd);
    super::gameinput::mnk::register_raw_mouse(hwnd);
}

/// Mouse and keyboard's share of the window's messages
/// (`super::gameinput::mnk`): `Some` answers the message, the title does not see it.
fn mouse_and_keyboard(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    use super::gameinput::mnk;
    if !mnk::enabled() {
        return None;
    }
    match message {
        wm::WM_INPUT if mnk::mouse_captured() => {
            mnk::on_raw_input(lparam);
            return Some(0);
        }
        // Let go (menus, the map): only whether the player took the mouse;
        // the title sees the message as before.
        wm::WM_INPUT => mnk::on_raw_input_released(lparam),
        wm::WM_SETCURSOR if mnk::native_mouse_enabled() && (lparam & 0xffff) == wm::HTCLIENT as isize => {
            // SAFETY: plain cursor calls on the window's thread.
            unsafe {
                wm::SetCursor(if mnk::mouse_captured() || !mnk::pointer_shown() {
                    std::ptr::null_mut()
                } else {
                    wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)
                });
            }
            return Some(1);
        }
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONUP | wm::WM_RBUTTONDOWN | wm::WM_RBUTTONUP | wm::WM_MBUTTONDOWN
        | wm::WM_MBUTTONUP => {
            if mnk::on_button(message) {
                return Some(0);
            }
        }
        wm::WM_MOUSEMOVE => mnk::on_pointer_moved(),
        wm::WM_KILLFOCUS | wm::WM_NCDESTROY => mnk::on_focus_lost(),
        wm::WM_ACTIVATE if wparam & 0xffff == 0 => mnk::on_focus_lost(),
        wm::WM_SIZE if wparam == wm::SIZE_MINIMIZED as usize => mnk::on_focus_lost(),
        wm::WM_MOVE | wm::WM_SIZE | wm::WM_ACTIVATE | wm::WM_DISPLAYCHANGE | wm::WM_DPICHANGED => {
            mnk::refresh_cursor_clip(hwnd);
        }
        // B16: F6 and the sensitivity keys are not the player's while the F10
        // menu or the small window has the input; the sensitivity keys by the
        // character they print (on ABNT2 the acute is no step).
        wm::WM_KEYDOWN if (lparam & (1 << 30)) == 0 && mnk::own_keys_act() => match wparam as u32 {
            mnk::VK_TOGGLE => {
                mnk::toggle_capture();
                return Some(0);
            }
            vk if mnk::native_mouse_enabled() => match mnk::sensitivity_step(vk) {
                Some(false) => {
                    mnk::adjust_mouse_sensitivity(1.0 / 1.15);
                }
                Some(true) => {
                    mnk::adjust_mouse_sensitivity(1.15);
                }
                None => {}
            },
            _ => {}
        },
        _ => {}
    }
    None
}

/// Whether `hwnd` is a window the player sees as the title's: a top window,
/// shown, that no other window owns.
fn players_window(hwnd: HWND) -> bool {
    // SAFETY: plain queries of a window handle.
    unsafe {
        wm::GetAncestor(hwnd, wm::GA_ROOT) == hwnd && wm::IsWindowVisible(hwnd) != 0 && wm::GetWindow(hwnd, wm::GW_OWNER).is_null()
    }
}

extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // FAVELA: in the launcher's preparation of the shaders the window is never activated: not
    // by a click (a cloaked window gets none anyway), nor by a show or a move of the title's.
    if larp_gpu::prep_only::on() {
        if message == wm::WM_MOUSEACTIVATE {
            return wm::MA_NOACTIVATE as LRESULT;
        }
        if message == wm::WM_WINDOWPOSCHANGING && lparam != 0 {
            // SAFETY: the system's WINDOWPOS for this message, ours to change before it is used.
            unsafe { (*(lparam as *mut wm::WINDOWPOS)).flags |= wm::SWP_NOACTIVATE };
        }
    }
    // FAVELA (20/12): in the player's benchmark the keys and the mouse go no further, and
    // Alt+F4 cancels it.
    if let Some(answer) = crate::bench::product::window_message(hwnd, message, wparam, lparam) {
        return answer;
    }
    // A user close (close button, Alt+F4, window or taskbar menu); a
    // console title never sees one, nor a WM_CLOSE from it.
    if message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_CLOSE as usize {
        end_title("window closed", Box::new(|| {}));
        return 0;
    }
    // A close asked of the window from outside (the task manager's "end
    // task", another program): the same safe end, not the title's own
    // answer to a message a console never sends it.
    // (Of the window the player sees alone: a top window, shown and owned
    // by none. A window inside it, or a hidden one the title keeps for its
    // own messages, is the title's.)
    if message == wm::WM_CLOSE && players_window(hwnd) {
        end_title("window asked to close", Box::new(|| {}));
        return 0;
    }
    // Windows is shutting down, restarting or signing out: the same safe end.
    match session_end(message, wparam) {
        Some(SessionEnd::Asked) if save_on_shutdown() => return 1,
        Some(SessionEnd::Now) if save_on_shutdown() => {
            end_title("Windows is ending the session", Box::new(|| {}));
            hold_session_end();
            return 0;
        }
        _ => {}
    }
    // Alt or F10 puts a window into menu mode: the system runs a modal menu
    // loop on the thread that owns the window, which is the title's. The
    // title then stops (no frames, no input) until a key ends the loop, and
    // nothing shows it, since the window has no menu bar;
    // the title aborts itself about half a minute later. A console has no window
    // menu. The mouse still opens it from the title bar.
    if message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_KEYMENU as usize {
        return 0;
    }
    // Alt+Enter is the layer's (a console title has no such key): the
    // window the picture is shown in becomes a borderless one over its
    // monitor, or goes back.
    if message == wm::WM_SETTINGCHANGE {
        super::theme::apply_for_setting(hwnd, lparam);
    }
    if larp_gpu::alt_enter(hwnd, message, wparam, lparam) {
        return 0;
    }
    // C3 (B01): what is typed, for our own menus' search; C4 (M-K2): the
    // pointer over them. Both with or without `LARP_MNK`, and the title still
    // gets the message.
    typed_message(message, wparam, lparam);
    super::gameinput::mnk::overlay_message(hwnd, message, wparam);
    // Darner's mouse and keyboard (`LARP_MNK=1`) take the window's mouse and key messages
    // in place of the built-in mouse and keyboard, which then sees none of them.
    if let Some(answer) = mouse_and_keyboard(hwnd, message, wparam, lparam) {
        return answer;
    }
    if !super::gameinput::mnk::enabled() && super::gameinput::mouse::handle_window_message(hwnd, message, wparam, lparam) {
        return 0;
    }
    // SAFETY: the procedure `hook` stored, called the way the system would.
    unsafe {
        let title = wm::GetPropW(hwnd, TITLE_PROC);
        if message == wm::WM_NCDESTROY {
            wm::RemovePropW(hwnd, TITLE_PROC);
        }
        let title = std::mem::transmute::<*mut c_void, wm::WNDPROC>(title);
        wm::CallWindowProcW(title, hwnd, message, wparam, lparam)
    }
}

/// Contract C3 (F10 input plan, 16/12; B01): the characters typed into our
/// own menus (`WM_CHAR`), in order, while the small window takes the input.
static TYPED: Mutex<Vec<char>> = Mutex::new(Vec::new());
/// The same from the keys going down (`ToUnicodeEx`), for a title whose
/// message loop never calls `TranslateMessage` (no `WM_CHAR` then): used
/// until the first `WM_CHAR` is seen, then dropped for good.
static TYPED_BY_KEY: Mutex<Vec<char>> = Mutex::new(Vec::new());
static WM_CHAR_SEEN: AtomicBool = AtomicBool::new(false);
/// At most this many characters wait (a key held repeats).
const MOST_TYPED: usize = 64;

/// Adds `c` to `queue` unless it is a control character (Backspace, Enter
/// and Escape are read as keys) or the queue is full. Pure.
fn typed_push(queue: &mut Vec<char>, c: char) {
    if !c.is_control() && queue.len() < MOST_TYPED {
        queue.push(c);
    }
}

/// [`typed_push`] for the hub's tests.
#[cfg(test)]
pub(crate) fn typed_push_for_test(queue: &mut Vec<char>, c: char) {
    typed_push(queue, c);
}

/// Whether what is typed is one of our menus' (C3): the small window's
/// search, or an open list of values of the F10 menu (M-F4). Pure.
pub(crate) fn typing_wanted(window_takes: bool, list_open: bool) -> bool {
    window_takes || list_open
}

/// The window's typing (the title's thread), while one of our menus takes
/// it; nothing is taken from the title.
fn typed_message(message: u32, wparam: WPARAM, lparam: LPARAM) {
    if !typing_wanted(crate::mods_janela::takes_input(), crate::settings::text_capture()) {
        return;
    }
    let lock = |m: &'static Mutex<Vec<char>>| m.lock().unwrap_or_else(|e| e.into_inner());
    match message {
        wm::WM_CHAR => {
            if !WM_CHAR_SEEN.swap(true, Ordering::Relaxed) {
                lock(&TYPED_BY_KEY).clear();
            }
            if let Some(c) = char::from_u32(wparam as u32) {
                typed_push(&mut lock(&TYPED), c);
            }
        }
        wm::WM_KEYDOWN if !WM_CHAR_SEEN.load(Ordering::Relaxed) => {
            if let Some(c) = char_of_key(wparam as u32, ((lparam >> 16) & 0x1FF) as u32) {
                typed_push(&mut lock(&TYPED_BY_KEY), c);
            }
        }
        _ => {}
    }
}

/// The character key `vk` (scan code `scan`) gives on the window thread's
/// layout, by `ToUnicodeEx` with flag 0x4: the keyboard's state is left as
/// it is, so a dead key (ABNT2's accents) the title's own translation
/// waits on is not spent. An accent is then lost (`á` is `a`), which the
/// search does not mind (it looks without accents).
fn char_of_key(vk: u32, scan: u32) -> Option<char> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardState, ToUnicodeEx};
    let mut state = [0u8; 256];
    let mut out = [0u16; 8];
    // SAFETY: buffers of the sizes given, on the window's own thread.
    let n = unsafe {
        if GetKeyboardState(state.as_mut_ptr()) == 0 {
            return None;
        }
        ToUnicodeEx(vk, scan, state.as_ptr(), out.as_mut_ptr(), out.len() as i32, 0x4, GetKeyboardLayout(0))
    };
    (n >= 1).then(|| char::decode_utf16(out[..n as usize].iter().copied()).next()?.ok()).flatten()
}

/// Contract C3: the characters typed since the last call, taken; none kept
/// while the small window does not take the input.
pub fn typed_take() -> Vec<char> {
    let lock = |m: &'static Mutex<Vec<char>>| m.lock().unwrap_or_else(|e| e.into_inner());
    let by_key = std::mem::take(&mut *lock(&TYPED_BY_KEY));
    let typed = std::mem::take(&mut *lock(&TYPED));
    if WM_CHAR_SEEN.load(Ordering::Relaxed) { typed } else { by_key }
}

/// What Windows says of the session's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SessionEnd {
    /// Whether it may end. Nothing is done yet: another program may still say no.
    Asked,
    /// It ends. Windows ends the process once its windows have answered.
    Now,
}

fn session_end(message: u32, wparam: WPARAM) -> Option<SessionEnd> {
    match message {
        wm::WM_QUERYENDSESSION => Some(SessionEnd::Asked),
        // (0: it does not end after all.)
        wm::WM_ENDSESSION if wparam != 0 => Some(SessionEnd::Now),
        _ => None,
    }
}

/// `LARP_SAVE_ON_SHUTDOWN` (on; `0`: the title gets these messages, and
/// Windows cuts it off as it did). Read once.
fn save_on_shutdown() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_SAVE_ON_SHUTDOWN") != Some(false))
}

/// The longest the answer to the session's end is held, over all of the
/// title's windows together: Windows takes a window for hung after 5 s.
const SESSION_HOLD: Duration = Duration::from_millis(4500);

/// What is left of [`SESSION_HOLD`], `held` after its beginning.
fn hold_left(held: Duration) -> Option<Duration> {
    SESSION_HOLD.checked_sub(held).filter(|left| !left.is_zero())
}

/// Holds the answer to `WM_ENDSESSION` while [`end_title`]'s threads save
/// and end the process, which ends this wait too. The window's messages go
/// on being delivered: the title hands its suspend to this thread and waits
/// for it (`end_title`). A title that hands it over by other ways than
/// messages gets no answer in here, and has only the end's own waits.
fn hold_session_end() {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let began = *BEGAN.get_or_init(std::time::Instant::now);
    while let Some(left) = hold_left(began.elapsed()) {
        // SAFETY: waits for this thread's own messages, no handles; `message` is ours.
        unsafe {
            wm::MsgWaitForMultipleObjectsEx(0, std::ptr::null(), (left.as_millis() as u32).max(1), wm::QS_ALLINPUT, wm::MWMO_INPUTAVAILABLE);
            let mut message: wm::MSG = std::mem::zeroed();
            // (One at a time: the clock is looked at between them. The process ends: a WM_QUIT
            // says nothing new.)
            if wm::PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, wm::PM_REMOVE) != 0 && message.message != wm::WM_QUIT {
                wm::DispatchMessageW(&message);
            }
        }
    }
    tracing::warn!("title: Windows is ending the session and the title had not ended {:.1} s on: Windows is let go on", began.elapsed().as_secs_f64());
}

#[cfg(test)]
mod session_end_tests {
    use super::*;

    #[test]
    fn only_a_session_that_does_end_ends_the_title() {
        assert_eq!(session_end(wm::WM_QUERYENDSESSION, 0), Some(SessionEnd::Asked));
        assert_eq!(session_end(wm::WM_ENDSESSION, 1), Some(SessionEnd::Now));
        assert_eq!(session_end(wm::WM_ENDSESSION, 0), None);
        assert_eq!((session_end(wm::WM_CLOSE, 1), session_end(wm::WM_DESTROY, 1)), (None, None));
    }

    #[test]
    fn the_answer_is_held_less_than_windows_waits() {
        assert!(SESSION_HOLD < Duration::from_secs(5));
        assert_eq!(hold_left(Duration::ZERO), Some(SESSION_HOLD));
        assert_eq!(hold_left(Duration::from_secs(4)), Some(Duration::from_millis(500)));
        assert_eq!((hold_left(SESSION_HOLD), hold_left(Duration::from_secs(60))), (None, None));
        // Long enough for the usual end: the suspend's second and the saves' quiet.
        assert!(SESSION_HOLD > SUSPEND_DEADLINE + SAVE_QUIET + Duration::from_secs(1));
    }
}

static ENDING: AtomicBool = AtomicBool::new(false);

/// Whether final shutdown has started, including the title's suspend
/// callbacks (larpcity/larp 948acdd, #4447).
pub fn title_ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

/// Suspends the title as the console does when it ends it, waits for a save
/// being written ([`saves_settle`]), runs `then` (once), then ends the
/// process with code 0. Returns at once; later calls do nothing. Every end
/// the player asks for comes here: the window's close button and Alt+F4,
/// and the title's own exit item in the pause menu (`crate::exit_item`).
pub(crate) fn end_title(why: &'static str, then: Box<dyn FnOnce() + Send>) {
    // FAVELA (20/12): in the player's benchmark an end asked for is a cancel: the runner writes
    // what it has and ends the title itself.
    if crate::bench::product::close_asked(why) {
        return;
    }
    if ENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    // FAVELA: nothing waits for the pipelines' preparation any more
    // (`larp_gpu::prep`, which does not see this flag).
    larp_gpu::pipeline::ending_begins();
    tracing::info!("title: constraining then suspending ({why})");
    // Whoever comes first (the routines or the deadline) runs `then`; the
    // other waits for it, so the process never ends halfway through.
    let then = std::sync::Arc::new(Mutex::new(Some(then)));
    let finish = move |how: &str| {
        let mut then = then.lock().unwrap_or_else(|e| e.into_inner());
        // (With the lock held: whoever comes second waits here, and the
        // process does not end while a save is waited for.)
        // Compiled host pipelines kept for the next run: before the wait for
        // the saves, so that nothing long lies between its last look and
        // the end.
        larp_gpu::pipeline::save_pipeline_cache();
        // FAVELA (13/12): a change made in the F10 menu whose writing failed
        // (the file held a moment by another program) is written now.
        crate::settings::write_unwritten();
        saves_settle();
        // FAVELA: a restore point of the saves, if any is new (`xgamesave`, `saveinfo`).
        super::xgamesave::finish();
        tracing::info!("title: ending ({how})");
        if let Some(then) = then.take() {
            then();
        }
        end();
    };
    let late = finish.clone();
    // Not on the calling thread: titles hand the suspend to their window
    // thread and wait for it inside the routine.
    std::thread::spawn(move || {
        larp_tracy::thread_name("larp: title suspend routines");
        super::placement::title_thread();
        constrain_then_suspend(&CONSTRAINED, &ROUTINES);
        SUSPENDED.store(true, Ordering::Release);
        finish("suspended");
    });
    std::thread::spawn(move || {
        std::thread::sleep(SUSPEND_DEADLINE);
        late("did not finish suspending in time");
    });
}

/// Set in the environment of a relaunched `larp`: an inherited handle
/// of the process it replaces.
const RELAUNCHED_FROM: &str = "LARP_RELAUNCHED_FROM";

/// Starts `larp` again with `args` (after the title has suspended); the
/// new process waits until this one has ended.
pub(crate) fn relaunch(args: Vec<std::ffi::OsString>) {
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
    let mut me: HANDLE = std::ptr::null_mut();
    // SAFETY: an inheritable duplicate of our own process handle.
    let duplicated = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentProcess(),
            GetCurrentProcess(),
            &mut me,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    } != 0;
    let spawned = std::env::current_exe().and_then(|exe| {
        let mut command = std::process::Command::new(exe);
        command.args(&args);
        if duplicated {
            command.env(RELAUNCHED_FROM, (me as usize).to_string());
        }
        command.spawn()
    });
    match spawned {
        Ok(child) => tracing::info!(pid = child.id(), ?args, "relaunch: started"),
        Err(e) => tracing::warn!(%e, "relaunch: failed, the title just ends"),
    }
}

/// In a relaunched `larp`: waits (30 s at most) for the process it
/// replaces to be gone, so the two never share the title's files.
pub fn wait_for_previous() {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let Some(handle) = std::env::var(RELAUNCHED_FROM)
        .ok()
        .and_then(|h| h.parse::<usize>().ok())
    else {
        return;
    };
    // SAFETY: removing our own variable before any other thread reads it.
    unsafe { std::env::remove_var(RELAUNCHED_FROM) };
    let handle = handle as HANDLE;
    // SAFETY: the inherited process handle the previous process gave us.
    unsafe {
        WaitForSingleObject(handle, 30_000);
        CloseHandle(handle);
    }
}

/// The code [`end`] ends the process with (0 unless [`set_exit_code`]).
static EXIT_CODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// FAVELA (14/12): the process ends with `code` instead of 0 (the
/// benchmark's route says how it ended, `crate::bench`).
pub(crate) fn set_exit_code(code: u32) {
    EXIT_CODE.store(code, Ordering::SeqCst);
}

fn end() {
    // SAFETY: ends this process, as the console ends a suspended title.
    unsafe { TerminateProcess(GetCurrentProcess(), EXIT_CODE.load(Ordering::SeqCst)) };
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "lifecycle",
        dlls: &[
            "api-ms-win-core-psm-appnotify-*",
            "ext-ms-win-rtcore-ntuser-window-*",
        ],
        exports: vec![
            hle_export!(RegisterAppStateChangeNotification),
            hle_export!(UnregisterAppStateChangeNotification),
            hle_export!(RegisterAppConstrainedChangeNotification),
            hle_export!(UnregisterAppConstrainedChangeNotification),
            hle_export!(CreateWindowExW),
            hle_export!(CreateWindowExA),
        ],
    }
}

#[cfg(test)]
mod fit_tests {
    use super::{RECT, at_dpi, fit_into, wm};

    /// The title's window by its console, the work area and the screen's
    /// scale: what a process that knows the scale makes is as large on the
    /// screen as what Windows made of the other's, and what the screen holds
    /// at 100% is as before.
    #[test]
    fn a_window_is_as_large_whether_the_scale_is_known_or_not() {
        for (width, height) in [(3840, 2160), (2560, 1440), (1920, 1080), (1280, 720)] {
            for dpi in [96, 120, 144, 192] {
                // The same screen, 3840x2160 with a task bar, as each process is told it.
                let seen = RECT { left: 0, top: 0, right: 3840 * 96 / dpi, bottom: 2060 * 96 / dpi };
                let known = RECT { left: 0, top: 0, right: 3840, bottom: 2060 };
                let (w, h) = fit_into(&seen, width, height);
                let (kw, kh) = fit_into(&known, at_dpi(width, dpi as u32), at_dpi(height, dpi as u32));
                assert!((w * dpi / 96).abs_diff(kw) <= 3, "{width}x{height} at {dpi}: {w} and {kw}");
                assert!((h * dpi / 96).abs_diff(kh) <= 3, "{width}x{height} at {dpi}: {h} and {kh}");
            }
        }
    }

    #[test]
    fn a_size_left_to_windows_stays_so() {
        assert_eq!(at_dpi(wm::CW_USEDEFAULT, 144), wm::CW_USEDEFAULT);
        assert_eq!(at_dpi(0, 144), 0);
        assert_eq!(at_dpi(2560, 144), 3840);
        assert_eq!(at_dpi(2560, 96), 2560);
        // (none told)
        assert_eq!(at_dpi(2560, 0), 2560);
    }
}

#[cfg(test)]
mod prep_only_tests {
    use super::*;

    /// FAVELA: the title's window in the launcher's preparation of the shaders: a tool window
    /// (no taskbar button, not in Alt+Tab), never activated, whatever the title asked for.
    #[test]
    fn the_preparations_window_has_no_button_and_is_never_activated() {
        let ex = prep_only_ex_style(wm::WS_EX_APPWINDOW | wm::WS_EX_WINDOWEDGE);
        assert_eq!(ex & wm::WS_EX_APPWINDOW, 0);
        assert_ne!(ex & wm::WS_EX_TOOLWINDOW, 0);
        assert_ne!(ex & wm::WS_EX_NOACTIVATE, 0);
        assert_ne!(ex & wm::WS_EX_WINDOWEDGE, 0, "the rest as the title asked");
        // Outside the mode (these tests never set it) nothing changes.
        assert_eq!(quiet_ex_style(std::ptr::null_mut(), wm::WS_EX_APPWINDOW), wm::WS_EX_APPWINDOW);
    }
}
