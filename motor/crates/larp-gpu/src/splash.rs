//! FAVELA's splash screen: a small window with the user's picture while the
//! pipelines of earlier runs are made, and the game's window only after it.
//!
//! The title runs behind it as before, its input held until every listed
//! pipeline is made (`crate::pipeline::make`, `progress`). Here only what is
//! seen changes: the title's windows are hidden ([`hide`]) with the window
//! manager's cloak, which leaves them visible to the title, the swap chain and
//! frame generation, and they are shown ([`reveal`]) when the title gets its
//! input and has presented a frame. The screen then grows over the game's
//! window, which is shown under it, and fades.
//!
//! Whatever goes wrong, the game is shown: if the screen's thread ends, if no
//! list is queued ([`NO_COUNT`]), if no frame comes ([`NO_FRAME`]), after
//! [`MOST`] in all, and at once for the user with Esc.
//!
//! A first run of a cache has two parts. The first is the list of earlier
//! runs (none: the title's menu batch, some 60,000 pipelines); the second comes
//! after the start is pressed, when the title's render phases create some
//! 23,000 more and wait for them ([`second_batch`]). The screen then comes
//! back over the game's windows, with the count of that part, and goes when
//! [`second_batch_done`] says so. A warm cache has one part only.
//!
//! `LARP_SPLASH=0` leaves it out. `LARP_SPLASH_IMAGE` names the picture, a PNG
//! read when the screen opens; none is part of this repository or program.
//!
//! Adapted from the screen of our engine before this one (its `preload.rs`, of
//! 02/12/2026), GPL-3.0-or-later as this repository.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

/// How long the screen takes to show, to grow over the game's window, what it
/// stays over it for the game's picture to come, and to fade.
const SHOW: Duration = Duration::from_millis(240);
const GROW: Duration = Duration::from_millis(420);
const STAY: Duration = Duration::from_millis(80);
const FADE: Duration = Duration::from_millis(260);

/// With no count of pipelines for this long, the game is shown as it is.
const NO_COUNT: Duration = Duration::from_secs(180);
/// The longest wait for a frame once the title has its input.
const NO_FRAME: Duration = Duration::from_secs(8);
/// The longest the game is hidden in all.
const MOST: Duration = Duration::from_secs(1800);

/// The screen's window; 0 while there is none.
static SCREEN: AtomicIsize = AtomicIsize::new(0);
/// The title's windows hidden now; `None` when none is to be hidden (before
/// the screen opens and once the game is shown).
static HIDDEN: Mutex<Option<Vec<isize>>> = Mutex::new(None);
/// Whether [`HIDDEN`] is a list: for those who ask often.
static COVERING: AtomicBool = AtomicBool::new(false);
/// Pipelines made, of how many, and the seconds left (`u64::MAX`: not known).
static MADE: AtomicU64 = AtomicU64::new(0);
static TOTAL: AtomicU64 = AtomicU64::new(0);
static LEFT_S: AtomicU64 = AtomicU64::new(u64::MAX);
/// When the title got its input in this part; `None` while a part loads.
static READY: Mutex<Option<Instant>> = Mutex::new(None);
/// The window of the first frame presented after it.
static GAME: AtomicIsize = AtomicIsize::new(0);
/// The part being loaded: 1, or 2 for the batch after the start is pressed.
static PART: AtomicU8 = AtomicU8::new(1);
/// Whether this is the first opening of the cache (no list of earlier runs):
/// the load has two parts and the screen says so.
static COLD: AtomicBool = AtomicBool::new(false);
/// Every window of the title seen by [`hide`] or [`presented`], to cover again.
static KNOWN: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// The window of the last frame presented (to tell a new one).
static LAST_SEEN: AtomicIsize = AtomicIsize::new(0);
/// The samples of the count for the time left, cleared at each part.
static SAMPLES: Mutex<VecDeque<(Instant, u64)>> = Mutex::new(VecDeque::new());
/// The menu's hint starts once, when the title first has its input.
static HINT_ONCE: Once = Once::new();

/// When the title got its input in this part.
fn ready_at() -> Option<Instant> {
    *READY.lock().unwrap_or_else(|e| e.into_inner())
}

fn on() -> bool {
    std::env::var_os("LARP_SPLASH").is_none_or(|v| v != "0")
}

/// Opens the screen, on a thread of its own. From its return the title's
/// windows are hidden, if there is a screen to see instead.
pub fn open() {
    if !on() || SCREEN.load(Ordering::Relaxed) != 0 || ready_at().is_some() || PART.load(Ordering::Relaxed) != 1 {
        return;
    }
    let made = open_screen(None);
    tracing::info!(shown = made, "splash: the screen while the shaders load (LARP_SPLASH=0: none)");
}

/// The screen's window on a thread of its own, over `over` (left, top,
/// right, bottom) or as the small window in the middle; whether it is there.
fn open_screen(over: Option<[i32; 4]>) -> bool {
    let (tell, told) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("larp-splash".into()).spawn(move || {
        // The game is shown however this thread ends.
        struct Shown;
        impl Drop for Shown {
            fn drop(&mut self) {
                SCREEN.store(0, Ordering::Release);
                reveal();
            }
        }
        let _shown = Shown;
        let made = screen::make(over);
        if made {
            *HIDDEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
            COVERING.store(true, Ordering::Release);
        }
        let _ = tell.send(made);
        if made {
            screen::pump();
        }
    });
    spawned.is_ok() && told.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
}

/// Whether the title's windows are hidden behind the screen.
pub fn covering() -> bool {
    COVERING.load(Ordering::Acquire)
}

/// Whether the screen is still seen, the game shown or not.
pub(crate) fn seen() -> bool {
    SCREEN.load(Ordering::Acquire) != 0
}

/// Whether `window` is the screen's (never the title's).
pub(crate) fn is_screen(window: isize) -> bool {
    window != 0 && SCREEN.load(Ordering::Acquire) == window
}

/// Hides the title's new top-level window `window` while the screen covers.
pub fn hide(window: isize) {
    remember(window);
    let mut hidden = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(list) = hidden.as_mut()
        && window != 0
        && cloak(window, true)
    {
        list.push(window);
    }
}

/// Keeps `window` in the list of the title's windows, to cover again.
fn remember(window: isize) {
    if window == 0 {
        return;
    }
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if !known.contains(&window) {
        known.push(window);
    }
}

/// Shows the title's windows, and hides none from now on.
pub(crate) fn reveal() {
    let hidden = HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).take();
    COVERING.store(false, Ordering::Release);
    for window in hidden.into_iter().flatten() {
        cloak(window, false);
    }
}

/// The window manager's cloak on one of this process's windows: not drawn,
/// and otherwise as visible as before.
fn cloak(window: isize, on: bool) -> bool {
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(window: isize, attribute: u32, value: *const i32, size: u32) -> i32;
    }
    const DWMWA_CLOAK: u32 = 13;
    let value = i32::from(on);
    // SAFETY: a window handle (one that is gone is refused) and a BOOL of its size.
    let result = unsafe { DwmSetWindowAttribute(window, DWMWA_CLOAK, &value, 4) };
    if result < 0 {
        tracing::warn!(on, result = format_args!("{result:#010x}"), "splash: the game's window was not hidden or shown");
    }
    result >= 0
}

/// `made` of `of` listed pipelines are made (called a few times a second while
/// the title is held). True if the screen shows it.
pub(crate) fn count(made: u64, of: u64) -> bool {
    if !covering() {
        return false;
    }
    MADE.store(made, Ordering::Relaxed);
    TOTAL.store(of, Ordering::Relaxed);
    let now = Instant::now();
    let mut samples = SAMPLES.lock().unwrap_or_else(|e| e.into_inner());
    samples.push_back((now, made));
    while samples.front().is_some_and(|s| now.duration_since(s.0) > Duration::from_secs(15)) {
        samples.pop_front();
    }
    let left = samples.front().and_then(|s| eta(now.duration_since(s.0), made.saturating_sub(s.1), of.saturating_sub(made)));
    LEFT_S.store(left.unwrap_or(u64::MAX), Ordering::Relaxed);
    true
}

/// The title has its input: the game is shown at its next frame.
pub(crate) fn ready() {
    let first = {
        let mut ready = READY.lock().unwrap_or_else(|e| e.into_inner());
        let first = ready.is_none();
        if first {
            *ready = Some(Instant::now());
        }
        first
    };
    if first {
        HINT_ONCE.call_once(|| {
            crate::menu::hint::start();
            // FAVELA: the seconds of play the achievements count, from here on.
            crate::achievements::start();
        });
    }
}

/// The title presented a frame in `window`.
pub(crate) fn presented(window: usize) {
    if window == 0 {
        return;
    }
    if LAST_SEEN.swap(window as isize, Ordering::Relaxed) != window as isize {
        remember(window as isize);
    }
    if covering() && ready_at().is_some() && GAME.load(Ordering::Relaxed) == 0 {
        GAME.store(window as isize, Ordering::Release);
    }
}

/// How many pipelines the list of earlier runs named: none is the first
/// opening of the cache, whose load has two parts.
pub(crate) fn listed(count: u64) {
    COLD.store(count == 0, Ordering::Relaxed);
}

/// The title's render phases queue `queued` more pipelines and wait for them
/// (the second batch of a first opening, after the start is pressed): the
/// screen comes back over the game's windows with that part's count.
/// Whether it did.
pub(crate) fn second_batch(queued: u64) -> bool {
    if !on() {
        return false;
    }
    if seen() || covering() {
        tracing::info!(queued, "splash: the second part comes while the screen is still up: it goes on as it is");
        return false;
    }
    let windows: Vec<isize> = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|&w| screen::exists(w)).collect();
    let Some(&last) = windows.last() else {
        tracing::info!(queued, "splash: no window of the game is known: no screen for the second part, the bar at the top has the count");
        return false;
    };
    PART.store(2, Ordering::Release);
    *READY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    GAME.store(0, Ordering::Release);
    MADE.store(0, Ordering::Relaxed);
    TOTAL.store(queued, Ordering::Relaxed);
    LEFT_S.store(u64::MAX, Ordering::Relaxed);
    SAMPLES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let over = screen::window_rect(last);
    let made = open_screen(over);
    if made {
        for window in windows {
            hide(window);
        }
    } else {
        PART.store(1, Ordering::Release);
        *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
    tracing::info!(queued, shown = made, covering_rect = ?over, "splash: the second part (pipelines the title's render phases create) is on the screen again");
    made
}

/// The second batch is made: the game is shown again at its next frame.
pub(crate) fn second_batch_done() {
    if PART.load(Ordering::Acquire) == 2 {
        ready();
    }
}

/// The seconds `left` pipelines take at the rate of `made` in `dt`: `None`
/// until there are two seconds to go by and something was made in them.
fn eta(dt: Duration, made: u64, left: u64) -> Option<u64> {
    (dt >= Duration::from_secs(2) && made != 0).then(|| (left as f64 * dt.as_secs_f64() / made as f64).ceil() as u64)
}

/// The time left as the screen says it.
fn says_left(seconds: Option<u64>) -> String {
    use larp_core::i18n::{format, text};
    match seconds {
        None => text("splash.left_unknown").into(),
        Some(0..=4) => text("splash.left_little").into(),
        Some(s @ 5..=59) => format("splash.left_seconds", &[&(s.div_ceil(5) * 5)]),
        Some(s) => format("splash.left_minutes", &[&(s / 60), &format!("{:02}", s % 60 / 10 * 10)]),
    }
}

/// `n` with a dot every three digits, as the user reads numbers.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// The text (an i18n key) for what is being done: `ready` when the title has
/// its input and the game is about to show; `part` 1 or 2 and whether this
/// is a first opening (`cold`: two parts) tell the rest.
fn status_key(ready: bool, part: u8, cold: bool, total: u64) -> &'static str {
    match (ready, total) {
        (false, 0) => "splash.starting",
        (true, _) => "splash.opening",
        (false, _) => match (cold, part) {
            (true, 1) => "splash.part1",
            (true, _) => "splash.part2",
            (false, _) => "splash.loading",
        },
    }
}

/// `seconds` as the screen says what went by: minutes and seconds.
fn says_elapsed(seconds: u64) -> String {
    larp_core::i18n::format("splash.elapsed", &[&format!("{}:{:02}", seconds / 60, seconds % 60)])
}

/// What the screen says: what is being done, and the count (empty when there
/// is none).
fn status() -> (&'static str, String) {
    let (made, total) = (MADE.load(Ordering::Relaxed), TOTAL.load(Ordering::Relaxed));
    let key = status_key(ready_at().is_some(), PART.load(Ordering::Relaxed), COLD.load(Ordering::Relaxed), total);
    let count = if total == 0 { String::new() } else { format!("{} / {}", thousands(made), thousands(total)) };
    (larp_core::i18n::text(key), count)
}

/// The screen's side at `dpi` dots per inch: 480 at 96 (720 at 144, 960 at
/// 192), never past nine tenths of the work area's shorter side.
fn side_for(dpi: u32, area_w: i32, area_h: i32) -> i32 {
    let side = (480 * dpi.clamp(96, 480) / 96) as i32;
    side.min((area_w.min(area_h) as f32 * 0.9) as i32).max(1)
}

/// A square of `side` centred in the work area from (`left`, `top`) to
/// (`right`, `bottom`). Left, top and side.
fn placed(left: i32, top: i32, right: i32, bottom: i32, side: i32) -> (i32, i32, i32) {
    let (area_w, area_h) = ((right - left).max(1), (bottom - top).max(1));
    (left + (area_w - side) / 2, top + (area_h - side) / 2, side)
}

/// Eased: slow at both ends.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// The screen's rectangle (left, top, right, bottom) at `t` (0 to 1) of
/// growing from `from` into `to`.
fn grown(from: [i32; 4], to: [i32; 4], t: f32) -> [i32; 4] {
    let e = ease(t);
    std::array::from_fn(|i| from[i] + ((to[i] - from[i]) as f32 * e).round() as i32)
}

/// Where a picture `pw` by `ph` goes to fill (`cover`) or fit inside a
/// window `w` by `h`, centred, its shape kept: left, top, width, height.
fn fitted(pw: f32, ph: f32, w: f32, h: f32, cover: bool) -> (f32, f32, f32, f32) {
    let (pw, ph) = (pw.max(1.0), ph.max(1.0));
    let (sx, sy) = (w / pw, h / ph);
    let s = if cover { sx.max(sy) } else { sx.min(sy) };
    let (dw, dh) = (pw * s, ph * s);
    ((w - dw) * 0.5, (h - dh) * 0.5, dw, dh)
}

/// The screen's window, on its own thread (GDI: nothing of the host's).
mod screen {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    use super::{SCREEN, SHOW};

    const CLASS: PCWSTR = w!("FAVELA-splash");
    const TIMER: usize = 1;
    const ESCAPE: i32 = 0x1b;
    /// The screen is laid out in a square of this side, then scaled.
    const BASE: f32 = 480.0;

    /// The launcher's colours.
    mod tint {
        /// The launcher's new graphite (`#0E0F11` at the foot, `#17181B` at the top) and amber (`#E8A04A`).
        pub(super) const GROUND: [u8; 3] = [0x0e, 0x0f, 0x11];
        pub(super) const GRAPHITE_TOP: [u8; 3] = [0x17, 0x18, 0x1b];
        pub(super) const AMBER_GLOW: [u8; 3] = [0xe8, 0xa0, 0x4a];
        pub(super) const TEXT: [u8; 3] = [0xff, 0xf2, 0xe9];
        pub(super) const TEXT_2: [u8; 3] = [0xc7, 0xb4, 0xb2];
        pub(super) const DIM: [u8; 3] = [0x9a, 0x88, 0x90];
        pub(super) const COUNT: [u8; 3] = [0xff, 0xce, 0x92];
        pub(super) const EDGE: [u8; 3] = [0x66, 0x50, 0x5d];
        pub(super) const TRACK: [u8; 3] = [0x48, 0x37, 0x46];
        pub(super) const AMBER: [u8; 3] = [0xf3, 0xa5, 0x6c];
        pub(super) const ROSE: [u8; 3] = [0xd6, 0x73, 0x7c];
    }

    /// A picture: its size and its pixels, red green blue alpha with the
    /// alpha multiplied in.
    pub(super) struct Picture {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    }

    /// The picture `LARP_SPLASH_IMAGE` names, or none: then the screen has the
    /// neutral backdrop ([`background`]). Where the picture came from, and why
    /// there is none, is always in the log.
    fn picture_of_the_screen() -> Option<Picture> {
        let (picture, source) = pick_picture(std::env::var_os("LARP_SPLASH_IMAGE"));
        match (&picture, &source) {
            (Some(p), Source::Variable(path)) => {
                tracing::info!(source = "variable", path = %path.display(), width = p.width, height = p.height, "splash: the picture is the one LARP_SPLASH_IMAGE names");
            }
            (_, Source::Fallback(why)) => {
                tracing::info!(source = "fallback", why = %why, "splash: no picture, the neutral backdrop (graphite and amber) instead");
            }
            _ => {}
        }
        picture
    }

    /// Where the screen's picture is from.
    #[derive(Debug, PartialEq)]
    pub(super) enum Source {
        Variable(PathBuf),
        Fallback(String),
    }

    /// The picture `variable` (the value of `LARP_SPLASH_IMAGE`) names and
    /// where it came from; or none and why.
    pub(super) fn pick_picture(variable: Option<std::ffi::OsString>) -> (Option<Picture>, Source) {
        let Some(value) = variable else {
            return (None, Source::Fallback("LARP_SPLASH_IMAGE is not set (the launcher did not pass a picture)".into()));
        };
        if value.is_empty() {
            return (None, Source::Fallback("LARP_SPLASH_IMAGE is empty".into()));
        }
        let path = PathBuf::from(value);
        match crate::menu::picture(&path) {
            Some(((width, height), rgba)) => (Some(Picture { width, height, rgba }), Source::Variable(path)),
            None => {
                let why = format!("{}: the file is missing, is no PNG, or is too large", path.display());
                (None, Source::Fallback(why))
            }
        }
    }

    /// Whether `window` is still a window.
    pub(super) fn exists(window: isize) -> bool {
        // SAFETY: a plain query of a handle (one that is gone is refused).
        unsafe { IsWindow(Some(HWND(window as *mut _))) }.as_bool()
    }

    /// The rectangle of `window` if it has one that is seen; else the
    /// monitor it is on.
    pub(super) fn window_rect(window: isize) -> Option<[i32; 4]> {
        let hwnd = HWND(window as *mut _);
        rect(hwnd).filter(|r| r[2] - r[0] >= 320 && r[3] - r[1] >= 240).or_else(|| monitor(hwnd))
    }

    /// The menu's type, made private to this process, and its face's name;
    /// else the system's.
    fn face() -> (Option<Vec<u16>>, &'static str) {
        let Some(path) = crate::menu::draw::art_folder().map(|d| d.join("Manrope-Variable.ttf")).filter(|p| p.is_file()) else {
            return (None, "Segoe UI");
        };
        let wide: Vec<u16> = path.as_os_str().encode_wide_nul();
        // SAFETY: a path ending in a zero.
        let added = unsafe { AddFontResourceExW(PCWSTR(wide.as_ptr()), FR_PRIVATE, None) };
        if added > 0 { (Some(wide), "Manrope") } else { (None, "Segoe UI") }
    }

    trait Wide {
        fn encode_wide_nul(&self) -> Vec<u16>;
    }

    impl Wide for std::ffi::OsStr {
        fn encode_wide_nul(&self) -> Vec<u16> {
            use std::os::windows::ffi::OsStrExt;
            self.encode_wide().chain(Some(0)).collect()
        }
    }

    impl Wide for str {
        fn encode_wide_nul(&self) -> Vec<u16> {
            self.encode_utf16().chain(Some(0)).collect()
        }
    }

    /// The fonts of one size of the screen.
    struct Fonts {
        title: HFONT,
        count: HFONT,
        small: HFONT,
    }

    fn font(height: f32, weight: i32, face: &str) -> HFONT {
        let face = face.encode_wide_nul();
        // SAFETY: a description of plain values and a name ending in a zero.
        unsafe {
            CreateFontW(
                -(height.round() as i32).max(8),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                PCWSTR(face.as_ptr()),
            )
        }
    }

    /// What the screen is drawn into: a memory device of its size over our
    /// pixels (top-down, blue green red and a byte unused), and its
    /// background (the picture and the shade under the text), made once.
    struct Frame {
        dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u32,
        width: i32,
        height: i32,
        fonts: Fonts,
        back: Vec<u32>,
    }

    impl Frame {
        fn new(width: i32, height: i32, face: &str, picture: Option<&Picture>) -> Option<Frame> {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            // SAFETY: a description of plain values; the bitmap's pixels are
            // ours while it lives.
            unsafe {
                let dc = CreateCompatibleDC(None);
                if dc.is_invalid() {
                    return None;
                }
                let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                    let _ = DeleteDC(dc);
                    return None;
                };
                let old = SelectObject(dc, bitmap.into());
                SetBkMode(dc, TRANSPARENT);
                let unit = width.min(height) as f32 / BASE;
                let fonts = Fonts {
                    title: font(15.0 * unit, 700, face),
                    count: font(13.0 * unit, 600, face),
                    small: font(11.0 * unit, 500, face),
                };
                Some(Frame {
                    dc,
                    bitmap,
                    old,
                    bits: bits.cast(),
                    width,
                    height,
                    fonts,
                    back: background(width, height, picture),
                })
            }
        }

        fn pixels(&mut self) -> &mut [u32] {
            // SAFETY: the bitmap's pixels, its size, alive with it.
            unsafe { std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize) }
        }
    }

    impl Drop for Frame {
        fn drop(&mut self) {
            // SAFETY: ours, made in `new`.
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bitmap.into());
                let _ = DeleteDC(self.dc);
                for f in [self.fonts.title, self.fonts.count, self.fonts.small] {
                    let _ = DeleteObject(f.into());
                }
            }
        }
    }

    /// The end of the screen: growing over the game (`to`), or fading where
    /// it is when another program is in front.
    struct Leaving {
        from: [i32; 4],
        to: Option<[i32; 4]>,
        game: isize,
        began: Instant,
        /// The whole rectangle is covered since then.
        over: Option<Instant>,
    }

    struct Screen {
        picture: Option<Picture>,
        font_file: Option<Vec<u16>>,
        face: &'static str,
        frame: Option<Frame>,
        opened: Instant,
        alpha: u8,
        painted: Instant,
        leaving: Option<Leaving>,
        /// The screen is over the game's own window (the second part): it
        /// fades where it is, it does not grow.
        over_game: bool,
    }

    thread_local! {
        static STATE: RefCell<Option<Screen>> = const { RefCell::new(None) };
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
        fn GetDpiForSystem() -> u32;
    }

    fn rect(hwnd: HWND) -> Option<[i32; 4]> {
        let mut r = RECT::default();
        // SAFETY: a plain query into our structure.
        unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
        Some([r.left, r.top, r.right, r.bottom])
    }

    /// The monitor's rectangle the screen is on.
    fn monitor(hwnd: HWND) -> Option<[i32; 4]> {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: plain queries into our structure.
        unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then_some(())?;
        let r = info.rcMonitor;
        Some([r.left, r.top, r.right, r.bottom])
    }

    /// Whether the window in front is one of this process.
    fn in_front() -> bool {
        let mut process = 0;
        // SAFETY: plain queries.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
            process == windows::Win32::System::Threading::GetCurrentProcessId()
        }
    }

    /// Makes the screen's window on this thread.
    pub(super) fn make(over: Option<[i32; 4]>) -> bool {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        // SAFETY: this thread's own settings, our class, once, and a window of it.
        unsafe {
            // Each monitor's own pixels (per monitor, version 2), whatever the process says.
            SetThreadDpiAwarenessContext(-4);
            // Every processor is busy with shaders meanwhile.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
            let Ok(instance) = GetModuleHandleW(None) else { return false };
            let instance: HINSTANCE = instance.into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_APPSTARTING).unwrap_or_default(),
                // (the program's own icon, if it has one)
                hIcon: LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&class);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut work).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            if work.right <= work.left || work.bottom <= work.top {
                work = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            }
            let side = super::side_for(GetDpiForSystem(), work.right - work.left, work.bottom - work.top);
            let (x, y, side) = super::placed(work.left, work.top, work.right, work.bottom, side);
            // Over the game's window (its second part), or the small one in the middle.
            let (x, y, wide, high) = match over {
                Some([l, t, r, b]) if r > l && b > t => (l, t, r - l, b - t),
                _ => (x, y, side, side),
            };
            let (font_file, face) = face();
            let now = Instant::now();
            STATE.with(|s| {
                *s.borrow_mut() = Some(Screen {
                    picture: picture_of_the_screen(),
                    font_file,
                    face,
                    frame: None,
                    opened: now,
                    alpha: 0,
                    painted: now,
                    leaving: None,
                    over_game: over.is_some(),
                })
            });
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, CLASS, w!("FAVELA"), WS_POPUP, x, y, wide, high, None, None, Some(instance), None);
            let Ok(hwnd) = hwnd else {
                forget();
                return false;
            };
            SCREEN.store(hwnd.0 as isize, Ordering::Release);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_SHOW);
            if over.is_some() {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            let _ = SetForegroundWindow(hwnd);
            let _ = SetTimer(Some(hwnd), TIMER, 16, None);
            true
        }
    }

    /// Lets the screen's state and its type go.
    fn forget() {
        let state = STATE.with(|s| s.borrow_mut().take());
        if let Some(Screen { font_file: Some(file), .. }) = &state {
            // SAFETY: the path given to `AddFontResourceExW`.
            let _ = unsafe { RemoveFontResourceExW(PCWSTR(file.as_ptr()), FR_PRIVATE.0, None) };
        }
        drop(state);
    }

    pub(super) fn pump() {
        let mut message = MSG::default();
        // SAFETY: the standard message loop of this thread's window.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    /// What a tick asks of the window, done once the state is let go (each
    /// can send messages back to the window).
    #[derive(Default)]
    struct Asked {
        alpha: Option<u8>,
        place: Option<[i32; 4]>,
        above: bool,
        paint: bool,
        reveal: bool,
        /// The game's window to put in front (0: none), and the screen's end.
        close: Option<isize>,
    }

    /// Why the game is shown now, if it is to be: its window (0: not known).
    fn leaves(s: &Screen) -> Option<isize> {
        let game = super::GAME.load(Ordering::Acquire);
        let any = || super::HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|h| h.last().copied()).unwrap_or(0);
        let why = match super::ready_at() {
            Some(_) if game != 0 => return Some(game),
            Some(ready) if ready.elapsed() >= super::NO_FRAME => "no frame came once it had its input",
            // SAFETY: a plain query of a key. (In the second part Esc only takes the screen away: the game goes on waiting.)
            None if unsafe { GetAsyncKeyState(ESCAPE) } < 0 && in_front() => "Esc",
            None if super::TOTAL.load(Ordering::Relaxed) == 0 && s.opened.elapsed() >= super::NO_COUNT => "no shaders were listed",
            _ if s.opened.elapsed() >= super::MOST => "it took too long",
            _ => return None,
        };
        tracing::info!("splash: the game is shown before its first ready frame ({why})");
        Some(any())
    }

    /// The screen drawn into memory, no window: its pixels (blue green red)
    /// for a test. `opened` is when its part began.
    #[cfg(test)]
    pub(super) fn render(width: i32, height: i32, picture: Option<&Picture>, opened: Instant) -> Option<Vec<u32>> {
        let (font_file, face) = face();
        let mut frame = Frame::new(width, height, face, picture)?;
        draw(&mut frame, opened);
        let pixels = frame.pixels().to_vec();
        drop(frame);
        if let Some(file) = font_file {
            // SAFETY: the path given to `AddFontResourceExW`.
            let _ = unsafe { RemoveFontResourceExW(PCWSTR(file.as_ptr()), FR_PRIVATE.0, None) };
        }
        Some(pixels)
    }

    fn tick(hwnd: HWND) {
        let now = Instant::now();
        let asked = STATE.with(|s| {
            let mut s = s.borrow_mut();
            let s = s.as_mut()?;
            let mut asked = Asked::default();
            let mut alpha = (255.0 * super::ease(now.duration_since(s.opened).as_secs_f32() / SHOW.as_secs_f32())) as u8;
            if s.leaving.is_none()
                && let Some(game) = leaves(s)
            {
                let from = rect(hwnd)?;
                let to = (game != 0 && in_front() && !s.over_game)
                    .then(|| rect(HWND(game as *mut _)).filter(|r| r[2] > r[0] && r[3] > r[1]).or_else(|| monitor(hwnd)))
                    .flatten();
                tracing::info!(after_s = s.opened.elapsed().as_secs(), grows = to.is_some(), "splash: the game's window opens");
                asked.above = to.is_some();
                let over = to.is_none().then_some(now);
                asked.reveal = over.is_some();
                s.leaving = Some(Leaving { from, to, game, began: now, over });
            }
            if let Some(l) = &mut s.leaving {
                if let (Some(to), None) = (l.to, l.over) {
                    let t = now.duration_since(l.began).as_secs_f32() / super::GROW.as_secs_f32();
                    asked.place = Some(super::grown(l.from, to, t));
                    asked.paint = true;
                    if t >= 1.0 {
                        l.over = Some(now);
                        asked.reveal = true;
                    }
                } else if let Some(over) = l.over {
                    let t = now.duration_since(over).saturating_sub(super::STAY).as_secs_f32() / super::FADE.as_secs_f32();
                    if t >= 1.0 {
                        asked.close = Some(l.game);
                        return Some(asked);
                    }
                    alpha = alpha.min((255.0 * (1.0 - super::ease(t))).round() as u8);
                }
            } else if now.duration_since(s.painted).as_millis() >= 30 {
                s.painted = now;
                asked.paint = true;
            }
            if alpha != s.alpha {
                s.alpha = alpha;
                asked.alpha = Some(alpha);
            }
            Some(asked)
        });
        let Some(asked) = asked else { return };
        // SAFETY: calls on our own window and the title's, the state let go.
        unsafe {
            if let Some(game) = asked.close {
                super::reveal();
                if game != 0 && in_front() {
                    let _ = SetForegroundWindow(HWND(game as *mut _));
                }
                let _ = DestroyWindow(hwnd);
                return;
            }
            if asked.above {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            if let Some([l, t, r, b]) = asked.place {
                let _ = SetWindowPos(hwnd, None, l, t, r - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            if let Some(alpha) = asked.alpha {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            }
            if asked.paint {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            if asked.reveal {
                let _ = UpdateWindow(hwnd);
                super::reveal();
            }
        }
    }

    /// `f`, and the end of the screen if it panics (nothing may unwind into
    /// the system; the thread's end shows the game).
    fn guarded(f: impl FnOnce()) -> LRESULT {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(1) };
        }
        LRESULT(0)
    }

    extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: the handling of our own window's messages.
        unsafe {
            match message {
                WM_TIMER if wparam.0 == TIMER => guarded(|| tick(hwnd)),
                WM_PAINT => guarded(|| paint(hwnd)),
                WM_ERASEBKGND => LRESULT(1),
                // Dragged by any point.
                WM_NCHITTEST => LRESULT(HTCAPTION as isize),
                WM_SETCURSOR => {
                    let _ = SetCursor(LoadCursorW(None, IDC_APPSTARTING).ok());
                    LRESULT(1)
                }
                WM_CLOSE => {
                    super::reveal();
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    let _ = KillTimer(Some(hwnd), TIMER);
                    SCREEN.store(0, Ordering::Release);
                    forget();
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, message, wparam, lparam),
            }
        }
    }

    fn paint(hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: the paint of our own window; the frame is ours.
        unsafe {
            let dc = BeginPaint(hwnd, &mut ps);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let (width, height) = (client.right - client.left, client.bottom - client.top);
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                let Some(s) = s.as_mut() else { return };
                if width <= 0 || height <= 0 {
                    return;
                }
                // Growing: the last picture of the screen, scaled to fit,
                // on the kit's dark colour.
                if let Some(leaving) = s.leaving.as_ref().filter(|l| l.to.is_some())
                    && let Some(frame) = s.frame.as_ref()
                {
                    // The picture fills the window (its shape kept, the excess cut), never a square in the middle with plain sides.
                    let brush = CreateSolidBrush(colour(tint::GROUND));
                    FillRect(dc, &client, brush);
                    let _ = DeleteObject(brush.into());
                    let (x, y, w, h) = super::fitted(frame.width as f32, frame.height as f32, width as f32, height as f32, true);
                    // The smooth way takes too long at each step: at the last alone.
                    SetStretchBltMode(dc, if leaving.over.is_some() { HALFTONE } else { COLORONCOLOR });
                    let _ = SetBrushOrgEx(dc, 0, 0, None);
                    let _ = StretchBlt(dc, x as i32, y as i32, w as i32, h as i32, Some(frame.dc), 0, 0, frame.width, frame.height, SRCCOPY);
                    return;
                }
                if s.frame.as_ref().is_none_or(|f| f.width != width || f.height != height) {
                    s.frame = None;
                    s.frame = Frame::new(width, height, s.face, s.picture.as_ref());
                }
                let Some(frame) = s.frame.as_mut() else { return };
                draw(frame, s.opened);
                let _ = BitBlt(dc, 0, 0, width, height, Some(frame.dc), 0, 0, SRCCOPY);
            });
            let _ = EndPaint(hwnd, &ps);
        }
    }

    fn colour([r, g, b]: [u8; 3]) -> COLORREF {
        COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
    }

    fn channels(p: u32) -> [f32; 3] {
        [((p >> 16) & 0xff) as f32, ((p >> 8) & 0xff) as f32, (p & 0xff) as f32]
    }

    fn mix(a: [f32; 3], b: [u8; 3], t: f32) -> [f32; 3] {
        std::array::from_fn(|i| a[i] + (f32::from(b[i]) - a[i]) * t)
    }

    fn pack(c: [f32; 3]) -> u32 {
        let [r, g, b] = c.map(|v| v.round().clamp(0.0, 255.0) as u32);
        (r << 16) | (g << 8) | b
    }

    /// The screen's background once for its size: the picture filling it,
    /// its shape kept (cut at the sides if it is not square), and the shade
    /// at its foot under the text; without it, the neutral backdrop: graphite
    /// going darker to the foot with a soft amber glow high up (nothing of the
    /// game's, and never a flat blue).
    pub(super) fn background(width: i32, height: i32, picture: Option<&Picture>) -> Vec<u32> {
        let mut px = neutral(width, height);
        if let Some(p) = picture.filter(|p| p.width != 0 && p.height != 0) {
            let (x0, y0, w, h) = super::fitted(p.width as f32, p.height as f32, width as f32, height as f32, true);
            draw_picture(&mut px, width, height, p, x0, y0, w, h);
        }
        let unit = width.min(height) as f32 / BASE;
        let (from, to) = (318.0 * unit, height as f32);
        for y in (from as i32).max(0)..height {
            let t = ((y as f32 - from) / (to - from)).clamp(0.0, 1.0);
            let shade = 0.88 * t * t * (3.0 - 2.0 * t);
            for q in &mut px[(y * width) as usize..((y + 1) * width) as usize] {
                *q = pack(mix(channels(*q), tint::GROUND, shade));
            }
        }
        px
    }

    /// The neutral backdrop: the launcher's graphite (`#17181B` at the top to
    /// `#0E0F11` at the foot) with an amber glow (`#E8A04A`, at most 14%) high
    /// up in the middle.
    fn neutral(width: i32, height: i32) -> Vec<u32> {
        let (w, h) = (width.max(1) as usize, height.max(1) as usize);
        let mut px = Vec::with_capacity(w * h);
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.30);
        let reach = (w.max(h) as f32) * 0.55;
        for y in 0..h {
            let v = y as f32 / (h - 1).max(1) as f32;
            let base = mix(tint::GRAPHITE_TOP.map(f32::from), tint::GROUND, v);
            for x in 0..w {
                let d = (((x as f32 - cx).powi(2) + ((y as f32 - cy) * 1.25).powi(2)).sqrt() / reach).clamp(0.0, 1.0);
                let glow = 0.14 * (1.0 - d) * (1.0 - d);
                px.push(pack(mix(base, tint::AMBER_GLOW, glow)));
            }
        }
        px
    }

    /// `p` into the rectangle at (`x0`, `y0`) of `w` by `h` (which may pass
    /// the frame's edges), over what is there: each pixel the mean of
    /// enough samples to cover what it stands for when it is made smaller.
    #[allow(clippy::too_many_arguments)]
    fn draw_picture(px: &mut [u32], width: i32, height: i32, p: &Picture, x0: f32, y0: f32, w: f32, h: f32) {
        let (pw, ph) = (p.width as usize, p.height as usize);
        let at = |x: usize, y: usize| -> [f32; 4] {
            let i = (y.min(ph - 1) * pw + x.min(pw - 1)) * 4;
            std::array::from_fn(|c| f32::from(p.rgba[i + c]))
        };
        let sample = |u: f32, v: f32| -> [f32; 4] {
            let (u, v) = (u.max(0.0), v.max(0.0));
            let (ux, vy) = (u.floor() as usize, v.floor() as usize);
            let (fu, fv) = (u.fract(), v.fract());
            let (a, b, c, d) = (at(ux, vy), at(ux + 1, vy), at(ux, vy + 1), at(ux + 1, vy + 1));
            std::array::from_fn(|k| (a[k] * (1.0 - fu) + b[k] * fu) * (1.0 - fv) + (c[k] * (1.0 - fu) + d[k] * fu) * fv)
        };
        let (sx, sy) = (pw as f32 / w, ph as f32 / h);
        let n = (sx.max(sy).ceil() as usize).clamp(1, 4);
        let (ya, yb) = ((y0.floor() as i32).max(0), ((y0 + h).ceil() as i32).min(height));
        let (xa, xb) = ((x0.floor() as i32).max(0), ((x0 + w).ceil() as i32).min(width));
        for y in ya..yb {
            for x in xa..xb {
                let mut s = [0.0f32; 4];
                for j in 0..n {
                    for i in 0..n {
                        let fx = x as f32 + (i as f32 + 0.5) / n as f32 - x0;
                        let fy = y as f32 + (j as f32 + 0.5) / n as f32 - y0;
                        let one = sample(fx * sx - 0.5, fy * sy - 0.5);
                        for (sum, v) in s.iter_mut().zip(one) {
                            *sum += v;
                        }
                    }
                }
                let count = (n * n) as f32;
                let i = (y * width + x) as usize;
                let under = channels(px[i]);
                let keep = 1.0 - s[3] / count / 255.0;
                px[i] = pack(std::array::from_fn(|k| s[k] / count + under[k] * keep));
            }
        }
    }

    /// A bar with round ends from `a` to `b` (its ends' centres) at `cy`, of
    /// radius `r`, over what is there by `opacity`: in `left`'s colour at
    /// `from` going to `right`'s at `to`.
    #[allow(clippy::too_many_arguments)]
    fn capsule(px: &mut [u32], width: i32, height: i32, a: f32, b: f32, cy: f32, r: f32, (left, right, from, to): ([u8; 3], [u8; 3], f32, f32), opacity: f32) {
        if b < a {
            return;
        }
        let (ya, yb) = (((cy - r - 1.0).floor() as i32).max(0), ((cy + r + 1.0).ceil() as i32).min(height));
        let (xa, xb) = (((a - r - 1.0).floor() as i32).max(0), ((b + r + 1.0).ceil() as i32).min(width));
        for y in ya..yb {
            let dy = y as f32 + 0.5 - cy;
            for x in xa..xb {
                let fx = x as f32 + 0.5;
                let dx = if fx < a { a - fx } else if fx > b { fx - b } else { 0.0 };
                let cover = (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * opacity;
                if cover > 0.0 {
                    let t = ((fx - from) / (to - from).max(1.0)).clamp(0.0, 1.0);
                    let c = mix(left.map(f32::from), right, t);
                    let c = c.map(|v| v.round().clamp(0.0, 255.0) as u8);
                    let i = (y * width + x) as usize;
                    px[i] = pack(mix(channels(px[i]), c, cover));
                }
            }
        }
    }

    /// A frame line at the window's edge.
    fn edge(px: &mut [u32], width: i32, height: i32) {
        let mut put = |x: i32, y: i32| {
            let i = (y * width + x) as usize;
            px[i] = pack(mix(channels(px[i]), tint::EDGE, 0.5));
        };
        for x in 0..width {
            put(x, 0);
            put(x, height - 1);
        }
        for y in 1..height - 1 {
            put(0, y);
            put(width - 1, y);
        }
    }

    fn text(dc: HDC, font: HFONT, c: [u8; 3], s: &str, mut r: RECT, format: DRAW_TEXT_FORMAT) {
        let mut wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() {
            return;
        }
        // SAFETY: our memory device and font, a text of its length.
        unsafe {
            let old = SelectObject(dc, font.into());
            SetTextColor(dc, colour(c));
            DrawTextW(dc, &mut wide, &mut r, format | DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER);
            SelectObject(dc, old);
        }
    }

    /// The screen, laid out in a square of [`BASE`] scaled to the window's
    /// shorter side: the text over the shade at its foot, the bar, the time
    /// left and Esc.
    fn draw(frame: &mut Frame, opened: Instant) {
        let (w, h) = (frame.width, frame.height);
        let unit = w.min(h) as f32 / BASE;
        let (ox, oy) = ((w as f32 - BASE * unit) * 0.5, (h as f32 - BASE * unit) * 0.5);
        let at = |x: f32, y: f32| (ox + x * unit, oy + y * unit);
        // SAFETY: GDI's work on the bitmap is done before ours.
        let _ = unsafe { GdiFlush() };
        let back = std::mem::take(&mut frame.back);
        let px = frame.pixels();
        px.copy_from_slice(&back);
        frame.back = back;
        let px = frame.pixels();
        // The bar: the share made, or (before there is a count) a piece
        // that moves.
        let (made, total) = (super::MADE.load(Ordering::Relaxed), super::TOTAL.load(Ordering::Relaxed));
        let ready = super::ready_at().is_some();
        let ((x0, cy), (x1, _)) = (at(32.0, 436.0), at(448.0, 436.0));
        let r = (3.0 * unit).max(1.5);
        let (a, b) = (x0 + r, x1 - r);
        let paint = (tint::AMBER, tint::ROSE, a, b);
        capsule(px, w, h, a, b, cy, r, (tint::TRACK, tint::TRACK, a, b), 1.0);
        if ready || total != 0 {
            let share = if total == 0 { 1.0 } else { made as f32 / total.max(1) as f32 };
            capsule(px, w, h, a, a + (b - a) * share.clamp(0.0, 1.0), cy, r, paint, 1.0);
        } else {
            let t = (opened.elapsed().as_secs_f32() * 0.7).fract() * 1.3 - 0.3;
            let (s0, s1) = (t.clamp(0.0, 1.0), (t + 0.3).clamp(0.0, 1.0));
            capsule(px, w, h, a + (b - a) * s0, a + (b - a) * s1, cy, r, paint, 0.9);
        }
        edge(px, w, h);
        let dc = frame.dc;
        let line = |y: f32, half: f32| {
            let ((l, t), (rr, bb)) = (at(32.0, y - half), at(448.0, y + half));
            RECT { left: l as i32, top: t as i32, right: rr as i32, bottom: bb as i32 }
        };
        let (said, count) = super::status();
        text(dc, frame.fonts.title, tint::TEXT, said, line(414.0, 12.0), DT_LEFT | DT_END_ELLIPSIS);
        text(dc, frame.fonts.count, tint::COUNT, &count, line(414.0, 12.0), DT_RIGHT);
        if !ready {
            if total != 0 {
                let left = super::LEFT_S.load(Ordering::Relaxed);
                let times = format!("{} · {}", super::says_left((left != u64::MAX).then_some(left)), super::says_elapsed(opened.elapsed().as_secs()));
                text(dc, frame.fonts.small, tint::TEXT_2, &times, line(457.0, 10.0), DT_LEFT);
            }
            let skip = if super::PART.load(Ordering::Relaxed) == 2 { "splash.skip_part2" } else { "splash.skip" };
            text(dc, frame.fonts.small, tint::DIM, larp_core::i18n::text(skip), line(457.0, 10.0), DT_RIGHT);
        }
        // SAFETY: GDI's text is in the bitmap before it is copied.
        let _ = unsafe { GdiFlush() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_is_the_rates() {
        let s = Duration::from_secs;
        assert_eq!(eta(s(1), 500, 100), None);
        assert_eq!(eta(s(10), 0, 100), None);
        assert_eq!(eta(s(10), 1000, 2500), Some(25));
        assert_eq!(thousands(88_576), "88.576");
        assert_eq!(thousands(7), "7");
    }

    #[test]
    fn the_screen_is_in_the_middle_and_grows_to_the_games() {
        assert_eq!(side_for(96, 1920, 1040), 480);
        assert_eq!(side_for(192, 3840, 2080), 960);
        assert_eq!(side_for(192, 1000, 500), 450);
        assert_eq!(placed(0, 0, 1920, 1040, 480), (720, 280, 480));
        let (from, to) = ([720, 280, 1200, 760], [0, 0, 3840, 2160]);
        assert_eq!(grown(from, to, 0.0), from);
        assert_eq!(grown(from, to, 1.0), to);
        assert_eq!(grown(from, to, 7.0), to);
    }

    #[test]
    fn a_square_picture_fills_a_wide_screen_cut_not_boxed() {
        // 480 by 480 into 1920 by 1080: as wide as the screen, taller than it, centred.
        let (x, y, w, h) = fitted(480.0, 480.0, 1920.0, 1080.0, true);
        assert_eq!((x, w), (0.0, 1920.0));
        assert!(h >= 1080.0 && y <= 0.0 && (y + h - 1080.0 - (-y)).abs() < 0.5);
        // Fitted (the old way) is a box with plain sides.
        let (x, _, w, _) = fitted(480.0, 480.0, 1920.0, 1080.0, false);
        assert!(x > 0.0 && w < 1920.0);
    }

    #[test]
    fn each_part_says_what_it_is_doing() {
        assert_eq!(status_key(false, 1, true, 0), "splash.starting");
        assert_eq!(status_key(false, 1, true, 60_621), "splash.part1");
        assert_eq!(status_key(false, 2, true, 22_900), "splash.part2");
        // A warm cache has one part, and says only that it loads.
        assert_eq!(status_key(false, 1, false, 88_593), "splash.loading");
        assert_eq!(status_key(false, 2, false, 5_000), "splash.loading");
        assert_eq!(status_key(true, 1, true, 60_621), "splash.opening");
        assert_eq!(status_key(true, 2, true, 22_900), "splash.opening");
    }

    #[test]
    fn the_texts_name_the_parts_and_the_pipelines() {
        let pt = include_str!("../../../locales/pt-BR.json");
        let en = include_str!("../../../locales/en.json");
        for text in [
            "\"splash.part1\": \"Parte 1 de 2: preparando shaders\"",
            "\"splash.part2\": \"Parte 2 de 2: montando pipelines\"",
            "\"splash.loading\": \"Carregando pipelines\"",
            "\"splash.elapsed\": \"decorrido {0}\"",
            "\"overlay.compiling_hint\"",
        ] {
            assert!(pt.contains(text), "pt-BR: {text}");
        }
        for text in [
            "\"splash.part1\": \"Part 1 of 2: preparing shaders\"",
            "\"splash.part2\": \"Part 2 of 2: building pipelines\"",
            "\"splash.loading\": \"Loading pipelines\"",
            "\"splash.elapsed\": \"{0} elapsed\"",
            "\"overlay.compiling_hint\": \"You can continue once the pipelines are compiled.\"",
        ] {
            assert!(en.contains(text), "en: {text}");
        }
    }

    #[test]
    fn the_time_that_went_by_is_in_minutes_and_seconds() {
        assert!(says_elapsed(75).contains("1:15"));
        assert!(says_elapsed(0).contains("0:00"));
        assert!(says_elapsed(313).contains("5:13"));
    }

    #[test]
    fn without_a_picture_the_backdrop_is_neutral_not_a_flat_blue() {
        let (w, h) = (480, 480);
        let px = screen::background(w, h, None);
        assert_eq!(px.len(), (w * h) as usize);
        let rgb = |p: u32| ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
        assert!(px.iter().any(|&p| p != px[0]), "a gradient, not one colour");
        // No pixel leans to blue (the old flat `#15151F` did): graphite is grey, the glow amber.
        for &p in &px {
            let (r, g, b) = rgb(p);
            assert!(b <= r + 6 && b <= g + 6, "{r} {g} {b}");
        }
        let (r, g, b) = rgb(px[(w + 3) as usize]);
        assert!((0x10..=0x30).contains(&r) && (0x10..=0x30).contains(&g) && (0x10..=0x30).contains(&b), "top {r} {g} {b}");
        let (r, _, b) = rgb(px[((h - 1) * w + 3) as usize]);
        assert!(r <= 0x14 && b <= 0x14, "foot {r} {b}");
        // The amber glow high up is warmer than the corner.
        let (gr, _, gb) = rgb(px[((h as f32 * 0.30) as i32 * w + w / 2) as usize]);
        assert!(gr > gb + 8, "glow {gr} {gb}");
    }

    #[test]
    fn the_picture_always_says_where_it_came_from() {
        use screen::{Source, pick_picture};
        let (none, why) = pick_picture(None);
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("not set")), "{why:?}");
        let (none, why) = pick_picture(Some("".into()));
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("empty")), "{why:?}");
        let missing = std::env::temp_dir().join("larp-splash-no-such-picture.png");
        let (none, why) = pick_picture(Some(missing.clone().into_os_string()));
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("missing")), "{why:?}");
        // A real PNG is the variable's.
        let dir = std::env::temp_dir().join(format!("larp-splash-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.png");
        let mut data = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut data, 4, 2);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&[200u8; 4 * 2 * 3]).unwrap();
        }
        std::fs::write(&path, &data).unwrap();
        let (picture, from) = pick_picture(Some(path.clone().into_os_string()));
        assert!(picture.is_some());
        assert_eq!(from, Source::Variable(path.clone()));
        // A file that is no PNG is the fallback, with the path in the reason.
        std::fs::write(&path, b"not a png").unwrap();
        let (none, why) = pick_picture(Some(path.clone().into_os_string()));
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("p.png")), "{why:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each part's screen drawn into memory (no window, no title) and saved as
    /// PNG for the eye: `LARP_SPLASH_PNG_DIR`, else `X:\favela\integ\telinha-0912`.
    /// The picture is `LARP_SPLASH_IMAGE`, else the user's, if it is there.
    #[test]
    #[ignore = "draws with GDI into memory for a few seconds; writes PNGs; no title"]
    fn the_screen_of_each_part_is_drawn_off_screen() {
        larp_core::i18n::set_language(Some("pt-BR"));
        let dir = std::env::var_os("LARP_SPLASH_PNG_DIR").map_or_else(|| std::path::PathBuf::from(r"X:\favela\integ\telinha-0912"), Into::into);
        std::fs::create_dir_all(&dir).unwrap();
        let image = std::env::var_os("LARP_SPLASH_IMAGE").or_else(|| Some(r"X:\favela\favela-dados\splash\carregar-shaders.png".into()));
        let (picture, source) = screen::pick_picture(image);
        eprintln!("picture: {source:?}");
        let ago = |s: u64| Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
        let set = |ready: bool, part: u8, cold: bool, made: u64, total: u64, left: Option<u64>| {
            *READY.lock().unwrap() = ready.then(Instant::now);
            PART.store(part, Ordering::Relaxed);
            COLD.store(cold, Ordering::Relaxed);
            MADE.store(made, Ordering::Relaxed);
            TOTAL.store(total, Ordering::Relaxed);
            LEFT_S.store(left.unwrap_or(u64::MAX), Ordering::Relaxed);
        };
        let save = |name: &str, w: i32, h: i32, picture: Option<&screen::Picture>, since: u64| {
            let px = screen::render(w, h, picture, ago(since)).expect("the screen is drawn");
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let file = std::fs::File::create(dir.join(name)).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&rgb).unwrap();
        };
        let p = picture.as_ref();
        // The first opening: the list of earlier runs is empty, two parts.
        set(false, 1, true, 0, 0, None);
        save("0-comecando.png", 720, 720, p, 2);
        set(false, 1, true, 21_108, 60_621, Some(212));
        save("1-parte1-primeira-abertura.png", 720, 720, p, 95);
        set(false, 1, true, 59_900, 60_621, Some(4));
        save("2-parte1-quase-pronta.png", 720, 720, p, 405);
        // The second part, over the game's whole window (here 1920 by 1080).
        set(false, 2, true, 9_800, 22_900, Some(131));
        save("3-parte2-tela-cheia.png", 1920, 1080, p, 150);
        set(false, 2, true, 9_800, 22_900, Some(131));
        save("3b-parte2-janelinha.png", 720, 720, p, 150);
        // A warm cache: one part.
        set(false, 1, false, 40_000, 88_593, Some(6));
        save("4-cache-quente.png", 720, 720, p, 5);
        set(true, 1, false, 88_593, 88_593, None);
        save("5-abrindo-o-jogo.png", 720, 720, p, 12);
        // No picture: the neutral backdrop.
        set(false, 1, true, 21_108, 60_621, Some(212));
        save("6-sem-imagem-parte1.png", 720, 720, None, 95);
        set(false, 2, true, 9_800, 22_900, Some(131));
        save("7-sem-imagem-parte2-tela-cheia.png", 1920, 1080, None, 150);
        set(false, 1, false, 0, 0, None);
    }

    /// The whole of it without the title: the screen, a window of ours hidden
    /// behind it, a count, and the window shown at the end.
    #[test]
    #[ignore = "opens windows on the desktop for about six seconds; no title"]
    fn the_screen_hides_a_window_and_shows_it_at_the_end() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;
        #[link(name = "dwmapi")]
        unsafe extern "system" {
            fn DwmGetWindowAttribute(window: isize, attribute: u32, value: *mut u32, size: u32) -> i32;
        }
        let cloaked = |w: HWND| {
            let mut v = 0u32;
            // SAFETY: a DWORD of its size (DWMWA_CLOAKED).
            unsafe { DwmGetWindowAttribute(w.0 as isize, 14, &mut v, 4) };
            v
        };
        open();
        assert!(covering() && seen());
        // SAFETY: a plain window of a system class on this thread.
        let game = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("game"), WS_POPUP, 0, 0, 2560, 1440, None, None, None, None).unwrap() };
        hide(game.0 as isize);
        // SAFETY: our window.
        let _ = unsafe { ShowWindow(game, SW_SHOW) };
        let wait = |ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            let mut m = MSG::default();
            while Instant::now() < until {
                // SAFETY: this thread's messages.
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        for i in 0..=12u64 {
            assert!(count(i * 7000, 84_000));
            wait(300);
        }
        // SAFETY: plain queries of our window.
        assert!(unsafe { IsWindowVisible(game) }.as_bool());
        assert_eq!(cloaked(game), 1);
        ready();
        presented(game.0 as usize);
        wait(2500);
        assert!(!covering() && !seen());
        assert_eq!(cloaked(game), 0);
        let _ = unsafe { DestroyWindow(game) };
    }
}
