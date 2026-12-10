//! The game's own icon on its windows.
//!
//! A window whose class has no icon shows Windows' blank one in its frame, on
//! the taskbar and in Alt+Tab. The title's top-level windows (`larp_hle`
//! `lifecycle` `CreateWindowExW`) and ours (`host` `make_window`) are given
//! the game's logo instead, with `WM_SETICON`, as soon as they are made.
//!
//! The logo is read from the game's folder (the one mounted as `G:`), at run
//! time only and never copied anywhere: the pictures `MicrosoftGame.config`
//! names in its `ShellVisuals` (`Square150x150Logo`, `StoreLogo`,
//! `Square44x44Logo`), else the `xbs_logo_*.png` files beside it. The large
//! icon is made from the large picture, the small one from the small picture,
//! each scaled to the sizes Windows asks for. They are made once and kept for
//! the whole run. When no picture can be read the windows keep the icon they
//! had, and the log says why, once.
//!
//! A window given before the folder is known waits for it: [`use_folder`]
//! gives it the icons then (posted, from whatever thread names the folder).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The game's folder, from [`use_folder`].
static FOLDER: OnceLock<PathBuf> = OnceLock::new();
/// The icons, made at the first [`put_on`]; `None`: none could be made.
static ICONS: OnceLock<Option<Icons>> = OnceLock::new();
/// The windows given to [`put_on`] before the folder was known.
static WAITING: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// The manifest's name; the folder's may differ in case.
const CONFIG: &str = "MicrosoftGame.config";
/// The pictures a package has beside its manifest, the large first.
const LARGE_FILES: [&str; 3] = ["xbs_logo_150.png", "xbs_logo_store.png", "xbs_logo_44.png"];
const SMALL_FILE: &str = "xbs_logo_44.png";

/// The two icons, as handles (`HICON`), kept for the whole run.
struct Icons {
    big: isize,
    small: isize,
}

/// Reads the icons from `dir`, the game's folder, when a window first needs
/// them. The first folder given is the one used. The windows that asked
/// before it was known get them now.
pub fn use_folder(dir: &Path) {
    let _ = FOLDER.set(dir.to_owned());
    // (After the folder is set: a window that comes now is not parked.)
    let waiting = std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner()));
    if waiting.is_empty() {
        return;
    }
    if let Some(icons) = ICONS.get_or_init(make).as_ref() {
        for window in waiting {
            // Posted: the window may be another thread's, busy or gone.
            win::post(window, icons.big, icons.small);
        }
    }
}

/// Gives `window` (a top-level window's handle) the game's icons, large and
/// small; nothing if they could not be made. Before the game's folder is
/// known the window waits for [`use_folder`] (no icon is made without it).
pub fn put_on(window: isize) {
    {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        // Under the lock: `use_folder` sets the folder, then empties the list.
        if !now_or_wait(&mut waiting, FOLDER.get().is_some(), window) {
            return;
        }
    }
    if let Some(icons) = ICONS.get_or_init(make).as_ref() {
        win::set(window, icons.big, icons.small);
    }
}

/// The icons' handles (large, small), to give a window class; none before
/// the game's folder is known or when they could not be made.
pub fn handles() -> Option<(isize, isize)> {
    FOLDER.get()?;
    ICONS.get_or_init(make).as_ref().map(|icons| (icons.big, icons.small))
}

/// Whether `window` gets the icons now (`known`: the folder is); if not, it
/// is kept in `waiting`, once. A null window is neither.
fn now_or_wait(waiting: &mut Vec<isize>, known: bool, window: isize) -> bool {
    if window == 0 {
        return false;
    }
    if known {
        return true;
    }
    if !waiting.contains(&window) {
        waiting.push(window);
    }
    false
}

/// The icons, or none and one line in the log why.
fn make() -> Option<Icons> {
    match try_make() {
        Ok((icons, big, small)) => {
            tracing::info!(big = %big, small = %small, "icon: the windows have the game's own icon");
            Some(icons)
        }
        Err(why) => {
            tracing::info!(why = %why, "icon: the windows keep the icon they had");
            None
        }
    }
}

/// The icons and the files they were made from.
fn try_make() -> Result<(Icons, String, String), String> {
    let dir = FOLDER.get().ok_or("the game's folder is not known")?;
    let logos = find(dir, CONFIG).and_then(|path| std::fs::read(path).ok()).map(|bytes| shell_visuals(&text(&bytes))).unwrap_or_default();
    let (large, small) = choices(&logos);
    let tried = |names: &[String]| format!("no picture in {} could be read (tried {})", dir.display(), names.join(", "));
    let (big_name, big_picture) = pick(dir, &large).ok_or_else(|| tried(&large))?;
    let (small_name, small_picture) = pick(dir, &small).ok_or_else(|| tried(&small))?;
    let (big_side, small_side) = win::sides();
    let icon = |picture: &Picture, side: u32| {
        let pixels = bgra(&scale(picture.0, &picture.1, side));
        win::icon(side, &pixels, &mask(&pixels, side))
    };
    let big = icon(&big_picture, big_side).ok_or("Windows did not make the large icon")?;
    let Some(small) = icon(&small_picture, small_side) else {
        win::destroy(big);
        return Err("Windows did not make the small icon".into());
    };
    Ok((Icons { big, small }, big_name, small_name))
}

/// A picture's size and its pixels, RGBA with the alpha multiplied in
/// (`crate::menu::picture`).
type Picture = ((u32, u32), Vec<u8>);

/// The manifest's text: UTF-8 (with or without its mark) or UTF-16.
fn text(bytes: &[u8]) -> String {
    let wide = |le: bool| {
        let units = bytes[2..].chunks_exact(2).map(|p| if le { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) });
        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(true),
        [0xFE, 0xFF, ..] => wide(false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// The pictures the manifest's `ShellVisuals` names.
#[derive(Debug, Default, PartialEq)]
struct Logos {
    /// `Square44x44Logo`.
    small: Option<String>,
    /// `Square150x150Logo`.
    large: Option<String>,
    /// `StoreLogo`.
    store: Option<String>,
}

/// The pictures named by the first `ShellVisuals` element of `text` (a
/// `MicrosoftGame.config`) outside comments; names of elements and
/// attributes are matched without regard to case.
fn shell_visuals(text: &str) -> Logos {
    let text = without_comments(text);
    let lower = text.to_ascii_lowercase();
    let mut logos = Logos::default();
    let mut from = 0;
    let start = loop {
        let Some(at) = lower[from..].find("<shellvisuals") else {
            return logos;
        };
        let at = from + at;
        let after = at + "<shellvisuals".len();
        // `<ShellVisualsSomething` is another element.
        if lower[after..].starts_with(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>') {
            break after;
        }
        from = after;
    };
    for (name, value) in attributes(&text[start..]) {
        let slot = match name.to_ascii_lowercase().as_str() {
            "square44x44logo" => &mut logos.small,
            "square150x150logo" => &mut logos.large,
            "storelogo" => &mut logos.store,
            _ => continue,
        };
        let value = value.trim();
        if slot.is_none() && !value.is_empty() {
            *slot = Some(value.to_owned());
        }
    }
    logos
}

/// `text` with its `<!-- -->` comments taken out (an unclosed one runs to
/// the end).
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("<!--") {
        out.push_str(&rest[..open]);
        rest = rest[open + 4..].find("-->").map_or("", |close| &rest[open + 4 + close + 3..]);
    }
    out.push_str(rest);
    out
}

/// The attributes at the start of `tag` (the text after an element's name),
/// up to the tag's end, their values with the predefined entities decoded.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() || rest.starts_with('>') || rest.starts_with("/>") {
            return out;
        }
        let name_end = rest.find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '>' || c == '/').unwrap_or(rest.len());
        if name_end == 0 {
            // A stray character: past it.
            rest = &rest[1..];
            continue;
        }
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        let Some(after_equals) = rest.strip_prefix('=') else {
            // An attribute without a value.
            continue;
        };
        rest = after_equals.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            return out;
        };
        let Some(close) = rest[1..].find(quote) else {
            return out;
        };
        out.push((name.to_owned(), entities(&rest[1..1 + close])));
        rest = &rest[1 + close + 1..];
    }
}

/// `value` with XML's predefined entities decoded.
fn entities(value: &str) -> String {
    value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The files to try for the large icon and for the small one, in order: the
/// manifest's, then the package's usual ones; each name once.
fn choices(logos: &Logos) -> (Vec<String>, Vec<String>) {
    let mut large = Vec::new();
    for name in [&logos.large, &logos.store, &logos.small].into_iter().flatten() {
        add(&mut large, name);
    }
    for name in LARGE_FILES {
        add(&mut large, name);
    }
    let mut small = Vec::new();
    if let Some(name) = &logos.small {
        add(&mut small, name);
    }
    add(&mut small, SMALL_FILE);
    for name in &large {
        add(&mut small, name);
    }
    (large, small)
}

fn add(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        list.push(name.to_owned());
    }
}

/// The first of `names` (relative to `dir`) that is a PNG we can read, with
/// its picture.
fn pick(dir: &Path, names: &[String]) -> Option<(String, Picture)> {
    names.iter().find_map(|name| {
        let path = find(dir, name)?;
        crate::menu::picture(&path).map(|picture| (name.clone(), picture))
    })
}

/// The file `relative` names under `dir`, each part matched without regard
/// to case; none if it is missing or would lead out of `dir`.
fn find(dir: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = dir.to_owned();
    for part in relative.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." || part.contains(':') {
            return None;
        }
        let exact = path.join(part);
        path = if exact.exists() {
            exact
        } else {
            std::fs::read_dir(&path).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(part)))?
        };
    }
    path.is_file().then_some(path)
}

/// The picture `rgba` (of `size`, alpha multiplied in) in a square of
/// `side`: scaled to fit, its shape kept, centred, the rest transparent.
fn scale(size: (u32, u32), rgba: &[u8], side: u32) -> Vec<u8> {
    let (width, height) = (size.0.max(1), size.1.max(1));
    let longer = width.max(height);
    let fit = |n: u32| ((u64::from(n) * u64::from(side) + u64::from(longer) / 2) / u64::from(longer)).clamp(1, u64::from(side)) as u32;
    let (fit_w, fit_h) = (fit(width), fit(height));
    // Across, then down; in floats, the alpha already multiplied in.
    let across = weights(width, fit_w);
    let down = weights(height, fit_h);
    let mut rows = vec![0f32; fit_w as usize * height as usize * 4];
    for y in 0..height as usize {
        for (x, (first, w)) in across.iter().enumerate() {
            let out = &mut rows[(y * fit_w as usize + x) * 4..][..4];
            for (k, weight) in w.iter().enumerate() {
                let at = (y * width as usize + first + k) * 4;
                for c in 0..4 {
                    out[c] += weight * f32::from(rgba[at + c]);
                }
            }
        }
    }
    let mut square = vec![0u8; side as usize * side as usize * 4];
    let left = ((side - fit_w) / 2) as usize;
    let top = ((side - fit_h) / 2) as usize;
    for (y, (first, w)) in down.iter().enumerate() {
        for x in 0..fit_w as usize {
            let mut sum = [0f32; 4];
            for (k, weight) in w.iter().enumerate() {
                let at = ((first + k) * fit_w as usize + x) * 4;
                for c in 0..4 {
                    sum[c] += weight * rows[at + c];
                }
            }
            let out = &mut square[((top + y) * side as usize + left + x) * 4..][..4];
            for c in 0..4 {
                out[c] = sum[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    square
}

/// For each of `to` places, the first of `from` places it is made from and
/// their weights (a tent as wide as one place of the larger of the two;
/// summing to one).
fn weights(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
    let ratio = from as f32 / to as f32;
    let reach = ratio.max(1.0);
    (0..to)
        .map(|i| {
            let centre = (i as f32 + 0.5) * ratio;
            let first = (centre - reach).floor().max(0.0) as usize;
            let last = ((centre + reach).ceil() as usize).min(from as usize);
            let mut w: Vec<f32> = (first..last).map(|j| (1.0 - ((j as f32 + 0.5 - centre) / reach).abs()).max(0.0)).collect();
            let total: f32 = w.iter().sum();
            if total > 0.0 {
                w.iter_mut().for_each(|v| *v /= total);
            } else {
                // Cannot happen for a place inside the picture; the nearest then.
                let nearest = (centre as usize).min(from as usize - 1);
                return (nearest, vec![1.0]);
            }
            (first, w)
        })
        .collect()
}

/// RGBA with the alpha multiplied in, as an icon's colour pixels want them:
/// blue, green, red, alpha, the alpha not multiplied in.
fn bgra(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|p| {
            let a = u32::from(p[3]);
            if a == 0 {
                return [0; 4];
            }
            let straight = |c: u8| ((u32::from(c) * 255 + a / 2) / a).min(255) as u8;
            [straight(p[2]), straight(p[1]), straight(p[0]), p[3]]
        })
        .collect()
}

/// An icon's mask for `bgra` (a square of `side`): one bit a pixel, first
/// the highest, set where the pixel is wholly transparent; rows of whole
/// 16-bit words, as `CreateBitmap` reads them.
fn mask(bgra: &[u8], side: u32) -> Vec<u8> {
    let side = side as usize;
    let stride = side.div_ceil(16) * 2;
    let mut bits = vec![0u8; stride * side];
    for y in 0..side {
        for x in 0..side {
            if bgra[(y * side + x) * 4 + 3] == 0 {
                bits[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    bits
}

/// An icon side Windows gave, `n`, if it is one an icon can have (16 to
/// 256), or `otherwise`.
fn fit(n: i32, otherwise: u32) -> u32 {
    u32::try_from(n).ok().filter(|n| (16..=256).contains(n)).unwrap_or(otherwise)
}

/// What Windows is asked.
mod win {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPINFO, BITMAPV5HEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL, ICONINFO, PostMessageW, SM_CXICON, SM_CXSMICON, SendMessageW,
        WM_SETICON,
    };

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
        fn GetDpiForSystem() -> u32;
        fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
    }

    /// Per monitor, version 2.
    const PER_MONITOR: isize = -4;

    /// The sides of the large and the small icon at the system's real scale.
    /// Asked as a thread that knows the DPI, whatever the process declared
    /// of itself: one that declared nothing is told 32 and 16 at any scale,
    /// and the shell would then stretch a 32 pixel icon over a taskbar
    /// button drawn at 150 or 200 percent.
    pub(super) fn sides() -> (u32, u32) {
        // SAFETY: plain queries; the thread's context is put back as it was.
        let (big, small) = unsafe {
            let was = SetThreadDpiAwarenessContext(PER_MONITOR);
            let read = if was != 0 {
                let dpi = GetDpiForSystem();
                (GetSystemMetricsForDpi(SM_CXICON.0, dpi), GetSystemMetricsForDpi(SM_CXSMICON.0, dpi))
            } else {
                (0, 0)
            };
            if was != 0 {
                SetThreadDpiAwarenessContext(was);
            }
            // A system without the per-thread contexts: its own answer.
            if read.0 > 0 && read.1 > 0 { read } else { (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CXSMICON)) }
        };
        (super::fit(big, 32), super::fit(small, 16))
    }

    /// An icon of `side` from `bgra` (straight alpha) and `mask`
    /// (`super::mask`); its handle.
    pub(super) fn icon(side: u32, bgra: &[u8], mask: &[u8]) -> Option<isize> {
        let header = BITMAPV5HEADER {
            bV5Size: size_of::<BITMAPV5HEADER>() as u32,
            bV5Width: side as i32,
            // Top row first.
            bV5Height: -(side as i32),
            bV5Planes: 1,
            bV5BitCount: 32,
            bV5Compression: BI_BITFIELDS,
            bV5RedMask: 0x00FF_0000,
            bV5GreenMask: 0x0000_FF00,
            bV5BlueMask: 0x0000_00FF,
            bV5AlphaMask: 0xFF00_0000,
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: a header of a 32-bit picture; Windows gives the memory of
        // its pixels, `side` × `side` × 4 bytes, which `bgra` fills.
        unsafe {
            let color = CreateDIBSection(None, (&raw const header).cast::<BITMAPINFO>(), DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            if bits.is_null() || bgra.len() != side as usize * side as usize * 4 {
                let _ = DeleteObject(color.into());
                return None;
            }
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast::<u8>(), bgra.len());
            let mask = CreateBitmap(side as i32, side as i32, 1, 1, Some(mask.as_ptr().cast()));
            if mask.is_invalid() {
                let _ = DeleteObject(color.into());
                return None;
            }
            let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
            // The icon has copies of both pictures.
            let icon = CreateIconIndirect(&info);
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
            icon.ok().map(|h| h.0 as isize)
        }
    }

    pub(super) fn destroy(icon: isize) {
        // SAFETY: an icon made by `icon`, used by no window.
        let _ = unsafe { DestroyIcon(HICON(icon as *mut c_void)) };
    }

    /// `window`'s large and small icon.
    pub(super) fn set(window: isize, big: isize, small: isize) {
        let hwnd = HWND(window as *mut c_void);
        // SAFETY: a window's handle and icons kept for the whole run.
        unsafe {
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(big)));
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(small)));
        }
    }

    /// The same as [`set`], posted: for a window of another thread, which
    /// may be busy, or gone (then nothing happens).
    pub(super) fn post(window: isize, big: isize, small: isize) {
        let hwnd = HWND(window as *mut c_void);
        // SAFETY: plain values (a handle and icons kept for the whole run); a
        // window that is gone is refused.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(big));
            let _ = PostMessageW(Some(hwnd), WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(small));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG_TEXT: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Game configVersion="1">
  <!-- <ShellVisuals Square44x44Logo="commented.png"/> -->
  <ShellVisualsExtra Square44x44Logo="other.png"/>
  <shellvisuals DefaultDisplayName="A &amp; B"
      StoreLogo='Store Logo.png'
      Square150x150Logo="Assets\Big&amp;.png"
      square44x44logo = "small.png"
      SplashScreenImage="splash.png" />
</Game>"#;

    #[test]
    fn reads_the_logos_of_shell_visuals() {
        assert_eq!(
            shell_visuals(CONFIG_TEXT),
            Logos { small: Some("small.png".into()), large: Some("Assets\\Big&.png".into()), store: Some("Store Logo.png".into()) }
        );
    }

    #[test]
    fn no_shell_visuals_no_logos() {
        assert_eq!(shell_visuals("<Game><ShellVisualsX StoreLogo=\"a.png\"/></Game>"), Logos::default());
        assert_eq!(shell_visuals(""), Logos::default());
        assert_eq!(shell_visuals("<ShellVisuals StoreLogo=\"\" Square44x44Logo=\"s.png\""), Logos { small: Some("s.png".into()), ..Logos::default() });
    }

    #[test]
    fn reads_utf16_and_marked_utf8() {
        let mut wide = vec![0xFF, 0xFE];
        wide.extend("<a/>".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(text(&wide), "<a/>");
        assert_eq!(text(b"\xEF\xBB\xBF<a/>"), "<a/>");
    }

    #[test]
    fn the_manifest_first_then_the_package_files() {
        let logos = Logos { small: Some("S.png".into()), large: Some("L.png".into()), store: Some("xbs_logo_150.PNG".into()) };
        let (large, small) = choices(&logos);
        assert_eq!(large, ["L.png", "xbs_logo_150.PNG", "S.png", "xbs_logo_store.png", "xbs_logo_44.png"]);
        assert_eq!(small, ["S.png", "xbs_logo_44.png", "L.png", "xbs_logo_150.PNG", "xbs_logo_store.png"]);
        let (large, small) = choices(&Logos::default());
        assert_eq!(large, ["xbs_logo_150.png", "xbs_logo_store.png", "xbs_logo_44.png"]);
        assert_eq!(small, ["xbs_logo_44.png", "xbs_logo_150.png", "xbs_logo_store.png"]);
    }

    fn write_png(path: &Path, side: u32, rgba: [u8; 4]) {
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), side, side);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = (0..side * side).flat_map(|_| rgba).collect();
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }

    #[test]
    fn picks_the_first_readable_picture_any_case() {
        let dir = std::env::temp_dir().join(format!("larp-icon-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Assets")).unwrap();
        // Named in the manifest but no PNG: passed over.
        std::fs::write(dir.join("broken.png"), b"not a png").unwrap();
        write_png(&dir.join("XBS_Logo_44.png"), 4, [10, 20, 30, 255]);
        write_png(&dir.join("Assets").join("Logo.png"), 6, [1, 2, 3, 255]);
        std::fs::write(dir.join("MicrosoftGame.Config"), "<Game><ShellVisuals Square150x150Logo=\"broken.png\" StoreLogo=\"assets/logo.png\"/></Game>").unwrap();

        let config = find(&dir, CONFIG).expect("the manifest, its name in another case");
        let logos = shell_visuals(&text(&std::fs::read(config).unwrap()));
        let (large, small) = choices(&logos);
        let (name, ((w, h), _)) = pick(&dir, &large).unwrap();
        assert_eq!((name.as_str(), w, h), ("assets/logo.png", 6, 6));
        let (name, ((w, h), rgba)) = pick(&dir, &small).unwrap();
        assert_eq!((name.as_str(), w, h), ("xbs_logo_44.png", 4, 4));
        assert_eq!(&rgba[..4], &[10, 20, 30, 255]);
        // Nothing outside the folder.
        assert!(find(&dir, "../anything.png").is_none());
        assert!(pick(&dir, &["missing.png".to_owned()]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_size_is_the_same_picture() {
        let rgba: Vec<u8> = (0..4 * 4 * 4).map(|i| (i * 7 % 256) as u8).collect();
        assert_eq!(scale((4, 4), &rgba, 4), rgba);
    }

    #[test]
    fn halving_averages() {
        // 2×2 to 1×1: the mean of the four.
        let rgba = [0, 0, 0, 0, 100, 100, 100, 100, 200, 200, 200, 200, 100, 100, 100, 100];
        assert_eq!(scale((2, 2), &rgba, 1), [100, 100, 100, 100]);
    }

    #[test]
    fn one_colour_stays_one_colour() {
        let rgba: Vec<u8> = (0..150 * 150).flat_map(|_| [40, 80, 120, 255]).collect();
        for side in [16, 24, 32, 48, 64] {
            let out = scale((150, 150), &rgba, side);
            assert_eq!(out.len(), side as usize * side as usize * 4);
            assert!(out.chunks_exact(4).all(|p| p == [40, 80, 120, 255]), "side {side}");
        }
        // Up, too.
        let out = scale((150, 150), &rgba, 256);
        assert!(out.chunks_exact(4).all(|p| p == [40, 80, 120, 255]));
    }

    #[test]
    fn a_wide_picture_is_centred() {
        // 4×2 into 4×4: a transparent row above and below.
        let rgba: Vec<u8> = (0..8).flat_map(|_| [9, 9, 9, 255]).collect();
        let out = scale((4, 2), &rgba, 4);
        let row = |y: usize| &out[y * 16..y * 16 + 16];
        assert!(row(0).iter().all(|b| *b == 0));
        assert!(row(1).chunks_exact(4).all(|p| p == [9, 9, 9, 255]));
        assert!(row(2).chunks_exact(4).all(|p| p == [9, 9, 9, 255]));
        assert!(row(3).iter().all(|b| *b == 0));
    }

    #[test]
    fn rgba_to_straight_bgra() {
        let premultiplied = [255, 128, 0, 255, 64, 32, 0, 128, 7, 7, 7, 0];
        assert_eq!(bgra(&premultiplied), [0, 128, 255, 255, 0, 64, 128, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn windows_makes_the_icons() {
        let rgba: Vec<u8> = (0..44 * 44).flat_map(|i| if i % 3 == 0 { [0, 0, 0, 0] } else { [200, 100, 50, 255] }).collect();
        let (big, small) = win::sides();
        for side in [big, small, 16, 256] {
            let pixels = bgra(&scale((44, 44), &rgba, side));
            let icon = win::icon(side, &pixels, &mask(&pixels, side)).unwrap_or_else(|| panic!("no icon of {side}"));
            win::destroy(icon);
        }
    }

    #[test]
    fn sides_are_ones_an_icon_can_have() {
        let (big, small) = win::sides();
        assert!((16..=256).contains(&big), "large {big}");
        assert!((16..=256).contains(&small), "small {small}");
        assert!(small <= big, "small {small} over large {big}");
        // Asking leaves the thread as it was: a second answer is the same.
        assert_eq!(win::sides(), (big, small));
        assert_eq!(fit(48, 32), 48);
        assert_eq!(fit(0, 32), 32);
        assert_eq!(fit(-1, 16), 16);
        assert_eq!(fit(512, 32), 32);
        assert_eq!(fit(256, 32), 256);
    }

    #[test]
    fn a_window_before_the_folder_waits_once_and_after_it_goes_at_once() {
        let mut waiting = Vec::new();
        // Before the folder: kept, each window once; a null one never.
        assert!(!now_or_wait(&mut waiting, false, 0x10));
        assert!(!now_or_wait(&mut waiting, false, 0x20));
        assert!(!now_or_wait(&mut waiting, false, 0x10));
        assert!(!now_or_wait(&mut waiting, false, 0));
        assert_eq!(waiting, [0x10, 0x20]);
        // After it: at once, and the list is left as it was (`use_folder` empties it).
        assert!(now_or_wait(&mut waiting, true, 0x30));
        assert!(!now_or_wait(&mut waiting, true, 0));
        assert_eq!(waiting, [0x10, 0x20]);
    }

    #[test]
    fn mask_marks_the_transparent() {
        // 17 wide: two words a row.
        let side = 17;
        let mut pixels = vec![255u8; side * side * 4];
        pixels[3] = 0; // (0, 0)
        pixels[(side + 16) * 4 + 3] = 0; // (16, 1)
        let bits = mask(&pixels, side as u32);
        assert_eq!(bits.len(), 4 * side);
        assert_eq!(&bits[..4], &[0x80, 0, 0, 0]);
        assert_eq!(&bits[4..8], &[0, 0, 0x80, 0]);
        assert!(bits[8..].iter().all(|b| *b == 0));
    }
}
