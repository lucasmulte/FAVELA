//! HDR10 presentation (`LARP_HDR=1`): queries the host display's HDR luminance
//! via `IDXGIOutput6::GetDesc1` for `XDisplayTryEnableHdrMode` and configures
//! the swap chain color space (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
//!
//! Ported from Darner (`host/hdr.rs`, GPL-3.0-or-later).
//!
//! FAVELA (13/12): the settings file has the same three (`hdr`,
//! `hdr_max_nits`, `hdr_paper_white`, the F10 and the launcher's Jogar tab);
//! `larp_hle::settings` gives them here at load ([`ask_output`],
//! [`ask_max_nits`], [`ask_paper_white`]), before the swap chain is made, and
//! each is read once. A variable that is set wins over the file.
//!
//! FAVELA (16/12, `LARP_HDR_METADATA`, on unless `0`/`off`/`false`/`no`):
//! the output HDR follows is the one the game's window is on (the swap
//! chain's `GetContainingOutput`, else `MonitorFromWindow` of its window or
//! of a visible window of this process), today's brightest-output rule only
//! where none is found; and the swap chain is told the HDR10 mastering
//! metadata (`IDXGISwapChain4::SetHDRMetaData`: BT.2020 primaries, D65, the
//! peak and minimum the title was told, the full-frame peak as the frame
//! average) once its colour space is HDR10. Port of Kelvaroq 0.3.1-test.46
//! (`presentation/hdr.rs`: `own_screen`, `show_on`, `hdr10`), the Kelvaroq
//! contributors, GPL-3.0-or-later.

use std::ffi::OsStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_HDR_METADATA_HDR10, DXGI_HDR_METADATA_TYPE_HDR10, DXGI_HDR_METADATA_TYPE_NONE,
    DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3, IDXGISwapChain4,
};
use windows::core::Interface;

static HDR_ACTIVE: AtomicBool = AtomicBool::new(false);

/// The monitor (`HMONITOR` as a number) the swap chain's window is on, as
/// its `GetContainingOutput` says; 0 before a swap chain was asked.
static CHAIN_MONITOR: AtomicIsize = AtomicIsize::new(0);
/// The monitor whose luminances [`display_info`] gave (the title was told
/// them); 0 before or without one.
static TOLD_MONITOR: AtomicIsize = AtomicIsize::new(0);
/// Whether HDR10 metadata was given to the swap chain (to be taken back if
/// the swap chain goes back to SDR).
static METADATA_SENT: AtomicBool = AtomicBool::new(false);

/// Whether a switch that is on by default stays on: anything but `0`,
/// `off`, `false` or `no` (an absent variable included).
pub(crate) fn on_when_asked(text: Option<&str>) -> bool {
    // (off by default until the image proof; on for `1`, `on`, `true`, `yes`: owner's rule, 16/12)
    text.is_some_and(|t| matches!(t.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// FAVELA (16/12): `LARP_HDR_METADATA` (off by default until its image proof): the window's own
/// output for HDR and the HDR10 metadata given to the swap chain. Read once.
pub(crate) fn metadata_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let text = std::env::var("LARP_HDR_METADATA").ok();
        let on = on_when_asked(text.as_deref());
        tracing::info!(
            target: "larp_gpu::host",
            on,
            asked = text.as_deref().unwrap_or("(not set)"),
            "LARP_HDR_METADATA: HDR follows the window's output and the swap chain is told HDR10 metadata"
        );
        on
    })
}

/// The settings file's `hdr`: 0 not said (default: off), 1 off, 2 on.
static FILE_OUTPUT: AtomicU8 = AtomicU8::new(0);
/// The settings file's `hdr_max_nits`: 0 auto (the display's own peak).
static FILE_MAX_NITS: AtomicU32 = AtomicU32::new(0);
/// The settings file's `hdr_paper_white`: 0 not said (150).
static FILE_PAPER_WHITE: AtomicU32 = AtomicU32::new(0);

/// The lowest and highest peak luminance taken, in nits.
pub const MAX_NITS_RANGE: (f32, f32) = (200.0, 10_000.0);
/// The lowest and highest paper white taken, and the default, in nits.
pub const PAPER_WHITE_RANGE: (f32, f32) = (80.0, 500.0);
pub const PAPER_WHITE_DEFAULT: f32 = 150.0;

/// FAVELA (13/12): the settings file's `hdr` (`None`: not said, off). Taken
/// at the first swap chain; later, at the next start.
pub fn ask_output(on: Option<bool>) {
    FILE_OUTPUT.store(on.map_or(0, |on| if on { 2 } else { 1 }), Ordering::Relaxed);
}

/// FAVELA (13/12): the settings file's `hdr_max_nits` (`None` or 0: the
/// display's own peak, as its EDID reports it).
pub fn ask_max_nits(nits: Option<u32>) {
    FILE_MAX_NITS.store(nits.unwrap_or(0), Ordering::Relaxed);
}

/// FAVELA (13/12): the settings file's `hdr_paper_white` (`None`: 150 nits).
pub fn ask_paper_white(nits: Option<u32>) {
    FILE_PAPER_WHITE.store(nits.unwrap_or(0), Ordering::Relaxed);
}

/// Whether a variable's word switches HDR on: `1`, `on` or `true`.
fn word_on(v: &OsStr) -> bool {
    v.to_str().is_some_and(|t| matches!(t.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
}

/// Whether HDR10 is wanted: `LARP_HDR` where it is set (`1`/`on` on, anything
/// else off), else `DARNER_HDR`, else the settings file's `hdr` (`file`:
/// 0 not said, 1 off, 2 on).
fn output_of(larp: Option<&OsStr>, darner: Option<&OsStr>, file: u8) -> bool {
    match (larp, darner) {
        (Some(v), _) | (None, Some(v)) => word_on(v),
        (None, None) => file == 2,
    }
}

/// A luminance of a variable's text, if it is a number.
fn nits_of(text: Option<String>) -> Option<f32> {
    text.and_then(|s| s.trim().parse::<f32>().ok()).filter(|v| v.is_finite())
}

/// The peak luminance asked for, if any: the variable's number where it is
/// one, else the file's (0 none), within [`MAX_NITS_RANGE`].
fn max_nits_of(var: Option<f32>, file: u32) -> Option<f32> {
    var.or((file > 0).then_some(file as f32)).map(|n| n.clamp(MAX_NITS_RANGE.0, MAX_NITS_RANGE.1))
}

/// The paper white: the variable's number where it is one, else the file's
/// (0 none), else [`PAPER_WHITE_DEFAULT`], within [`PAPER_WHITE_RANGE`].
fn paper_white_of(var: Option<f32>, file: u32) -> f32 {
    var.or((file > 0).then_some(file as f32))
        .unwrap_or(PAPER_WHITE_DEFAULT)
        .clamp(PAPER_WHITE_RANGE.0, PAPER_WHITE_RANGE.1)
}

/// FAVELA (22/12): what `LARP_HDR` (or `DARNER_HDR`) says, where one is set: it wins over the
/// settings file ([`output_of`]), and the launcher sets it. For the settings menu. Read once.
pub fn variable() -> Option<bool> {
    static SAID: OnceLock<Option<bool>> = OnceLock::new();
    *SAID.get_or_init(|| std::env::var_os("LARP_HDR").or_else(|| std::env::var_os("DARNER_HDR")).map(|v| word_on(&v)))
}

/// Whether HDR10 output was opted in: `LARP_HDR=1`, or `hdr = on` in the
/// settings file with the variable absent. Read once.
pub fn hdr_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let larp = std::env::var_os("LARP_HDR");
        let darner = std::env::var_os("DARNER_HDR");
        let file = FILE_OUTPUT.load(Ordering::Relaxed);
        let on = output_of(larp.as_deref(), darner.as_deref(), file);
        tracing::info!(
            target: "larp_gpu::host",
            on,
            from = if larp.is_some() { "LARP_HDR" } else if darner.is_some() { "DARNER_HDR" } else { "settings file (hdr)" },
            "HDR10 output wanted"
        );
        on
    })
}

/// Whether the swap chain is currently presenting in HDR10 (PQ / BT.2020).
pub fn hdr_active() -> bool {
    HDR_ACTIVE.load(Ordering::Relaxed)
}

/// SDR UI paper white brightness in nits on an HDR10 output (`LARP_HDR_PAPER_WHITE`,
/// else the settings file's `hdr_paper_white`; 80..=500, default 150).
pub fn paper_white() -> f32 {
    static NITS: OnceLock<f32> = OnceLock::new();
    *NITS.get_or_init(|| {
        let var = nits_of(
            std::env::var("LARP_HDR_PAPER_WHITE")
                .or_else(|_| std::env::var("DARNER_HDR_PAPER_WHITE"))
                .ok(),
        );
        paper_white_of(var, FILE_PAPER_WHITE.load(Ordering::Relaxed))
    })
}

fn output_name(desc: &DXGI_OUTPUT_DESC1) -> String {
    let end = desc
        .DeviceName
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(desc.DeviceName.len());
    String::from_utf16_lossy(&desc.DeviceName[..end])
}

/// The output to follow among `outputs` (each its monitor as a number,
/// whether Windows shows it in HDR, its peak in nits, in enumeration
/// order), and whether it is the window's: the one on `window`'s monitor
/// where there is one, else today's rule, the first HDR output with the
/// highest peak (any output where none is in HDR).
fn pick_output(outputs: &[(isize, bool, f32)], window: Option<isize>) -> Option<(usize, bool)> {
    if let Some(i) = window.and_then(|w| outputs.iter().position(|o| o.0 == w)) {
        return Some((i, true));
    }
    let mut best: Option<usize> = None;
    for (i, &(_, hdr, max)) in outputs.iter().enumerate() {
        let replace = match best {
            None => true,
            Some(b) => {
                let (_, cur_hdr, cur_max) = outputs[b];
                (hdr && !cur_hdr) || (hdr == cur_hdr && max > cur_max)
            }
        };
        if replace {
            best = Some(i);
        }
    }
    best.map(|i| (i, false))
}

/// A visible window of this process (the splash screen included), as a
/// number; 0 where there is none. As `crate::host`'s `title_window`.
fn own_window() -> isize {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
    extern "system" fn visit(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        let mut process = 0;
        // SAFETY: a window handle from the enumeration; `found` is ours.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process == windows::Win32::System::Threading::GetCurrentProcessId() && IsWindowVisible(hwnd).as_bool() {
                *(found.0 as *mut isize) = hwnd.0 as isize;
                return false.into();
            }
        }
        true.into()
    }
    let mut found: isize = 0;
    // SAFETY: the callback only writes `found`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut found as isize)) };
    found
}

/// FAVELA (16/12): the monitor the game's window is on, as a number, and
/// how it was found: the swap chain's containing output, else the swap
/// chain's window, else a visible window of this process. Port of
/// Kelvaroq 0.3.1-test.46 `own_screen` (GPL-3.0-or-later).
fn window_monitor() -> Option<(isize, &'static str)> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    let chain = CHAIN_MONITOR.load(Ordering::Relaxed);
    if chain != 0 {
        return Some((chain, "the swap chain's containing output"));
    }
    let (window, how) = match crate::host::shown_in() {
        0 => (own_window(), "the monitor of a visible window of this process"),
        shown => (shown, "the monitor of the swap chain's window"),
    };
    if window == 0 {
        return None;
    }
    // SAFETY: a plain query; a window that went is answered with the nearest monitor.
    let monitor = unsafe { MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTONEAREST) }.0 as isize;
    (monitor != 0).then_some((monitor, how))
}

/// Host output HDR should follow, and how it was chosen. FAVELA (16/12,
/// [`metadata_on`]): the window's own output ([`window_monitor`]) where it
/// is found. Otherwise (today's rule) the brightest HDR output of every
/// adapter: adapter 0 is the integrated GPU on a Ryzen desktop, so the
/// first output is often the 400-nit panel and the dedicated card's
/// display is never read.
fn output_desc() -> Option<(DXGI_OUTPUT_DESC1, &'static str)> {
    let pq = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
    let mut all: Vec<DXGI_OUTPUT_DESC1> = Vec::new();
    // SAFETY: plain factory, adapter and output queries.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut adapter_index = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(adapter_index) {
            let mut output_index = 0u32;
            while let Ok(output) = adapter.EnumOutputs(output_index) {
                if let Ok(desc) = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) {
                    all.push(desc);
                }
                output_index += 1;
            }
            adapter_index += 1;
        }
    }
    let window = if metadata_on() { window_monitor() } else { None };
    let outputs: Vec<(isize, bool, f32)> =
        all.iter().map(|d| (d.Monitor.0 as isize, d.ColorSpace == pq, d.MaxLuminance)).collect();
    let (i, own) = pick_output(&outputs, window.map(|w| w.0))?;
    let how = match (own, window) {
        (true, Some((_, how))) => how,
        (_, Some(_)) => "brightest HDR output (the window's monitor is not among the outputs)",
        (_, None) if metadata_on() => "brightest HDR output (no window found yet)",
        _ => "brightest HDR output (LARP_HDR_METADATA=0)",
    };
    Some((all[i], how))
}

/// Host display HDR luminance `[min, max, max_full_frame]` in nits when
/// `LARP_HDR=1` and the Windows display is in HDR mode.
pub fn display_info() -> Option<[f32; 3]> {
    static INFO: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *INFO.get_or_init(|| {
        if !hdr_enabled() {
            return None;
        }
        let Some((d, chosen_by)) = output_desc() else {
            tracing::warn!("HDR: could not query DXGI output; falling back to SDR");
            return None;
        };
        TOLD_MONITOR.store(d.Monitor.0 as isize, Ordering::Relaxed);
        tracing::info!(
            device = %output_name(&d),
            chosen_by,
            color_space = d.ColorSpace.0,
            min_nits = d.MinLuminance,
            max_nits = d.MaxLuminance,
            max_full_nits = d.MaxFullFrameLuminance,
            "HDR display output queried via DXGI"
        );
        if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            tracing::warn!(
                color_space = d.ColorSpace.0,
                "HDR: Windows display is not in HDR mode; falling back to SDR"
            );
            return None;
        }
        // (the variable, else the settings file's `hdr_max_nits`; auto: the EDID's)
        let override_max = max_nits_of(
            nits_of(
                std::env::var("LARP_HDR_MAX_NITS")
                    .or_else(|_| std::env::var("DARNER_HDR_MAX_NITS"))
                    .ok(),
            ),
            FILE_MAX_NITS.load(Ordering::Relaxed),
        );
        let min = if d.MinLuminance > 0.0 && d.MinLuminance.is_finite() {
            d.MinLuminance
        } else {
            0.001
        };
        let mut max = if d.MaxLuminance > 100.0 && d.MaxLuminance.is_finite() {
            d.MaxLuminance
        } else {
            1000.0
        };
        let mut max_full = if d.MaxFullFrameLuminance > 100.0 && d.MaxFullFrameLuminance.is_finite() {
            d.MaxFullFrameLuminance
        } else {
            max
        };
        if let Some(m) = override_max {
            max = m;
            max_full = max_full.min(m);
        }
        Some([min, max, max_full])
    })
}

/// The BT.2020 primaries (red, green, blue) and the D65 white point, CIE 1931 xy.
pub const BT2020_D65: [[f32; 2]; 4] = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046], [0.3127, 0.3290]];

/// FAVELA (16/12): the HDR10 metadata for luminances `[min, max,
/// max_full_frame]` in nits (as [`display_info`] gives them): the BT.2020
/// primaries and D65 in units of 0.00002 (x50 000); the mastering peak and
/// the content's light level the peak, in nits; the mastering minimum in
/// 0.0001 nit (x10 000); the frame average the full-frame peak, in nits.
/// Each made sane first: a peak outside 100..=10 000 is 1000, a minimum
/// outside 0..=1 is 0.01, a full-frame peak under 80 is the peak and never
/// above it. Port of Kelvaroq 0.3.1-test.46 `hdr10` and `Luminance::sane`
/// (GPL-3.0-or-later).
pub(crate) fn hdr10_metadata([min, max, full_frame]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    let xy = |[x, y]: [f32; 2]| [(x * 50_000.0).round() as u16, (y * 50_000.0).round() as u16];
    let max = if max.is_finite() && (100.0..=10_000.0).contains(&max) { max } else { 1000.0 };
    let min = if min.is_finite() && (0.0..=1.0).contains(&min) { min } else { 0.01 };
    let full_frame = if full_frame.is_finite() && full_frame >= 80.0 { full_frame.min(max) } else { max };
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: xy(BT2020_D65[0]),
        GreenPrimary: xy(BT2020_D65[1]),
        BluePrimary: xy(BT2020_D65[2]),
        WhitePoint: xy(BT2020_D65[3]),
        MaxMasteringLuminance: max.round() as u32,
        MinMasteringLuminance: (min * 10_000.0).round() as u32,
        MaxContentLightLevel: max.round().min(65_535.0) as u16,
        MaxFrameAverageLightLevel: full_frame.round().min(65_535.0) as u16,
    }
}

/// FAVELA (16/12): takes the output the swap chain's window is on
/// (`GetContainingOutput`) for [`window_monitor`], and says once where it
/// is not the output whose luminances the title was told (those are kept:
/// the title shapes its picture for them).
fn note_containing_output(swap_chain: &IDXGISwapChain3) {
    // SAFETY: plain queries of the live swap chain and its output.
    let desc = unsafe { swap_chain.GetContainingOutput().and_then(|o| o.cast::<IDXGIOutput6>()).and_then(|o| o.GetDesc1()) };
    let d = match desc {
        Ok(d) => d,
        Err(e) => {
            tracing::debug!(error = %e, "HDR: the swap chain's containing output is not known; the window's monitor is asked instead");
            return;
        }
    };
    let monitor = d.Monitor.0 as isize;
    if CHAIN_MONITOR.swap(monitor, Ordering::Relaxed) != monitor {
        tracing::info!(
            device = %output_name(&d),
            hdr = d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
            min_nits = d.MinLuminance,
            max_nits = d.MaxLuminance,
            max_full_nits = d.MaxFullFrameLuminance,
            "HDR: the swap chain's window is on this output (GetContainingOutput)"
        );
    }
    let told = TOLD_MONITOR.load(Ordering::Relaxed);
    if told != 0 && told != monitor {
        static ONCE: AtomicBool = AtomicBool::new(false);
        if !ONCE.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                device = %output_name(&d),
                "HDR: the window is on another output than the one whose luminances the title was told; those are kept \
                 (said once)"
            );
        }
    }
}

/// FAVELA (16/12): tells the swap chain, in HDR10, the metadata of
/// [`display_info`]'s luminances ([`hdr10_metadata`]).
fn send_metadata(swap_chain: &IDXGISwapChain3) {
    let Some(info) = display_info() else { return };
    let metadata = hdr10_metadata(info);
    // SAFETY: the structure is plain data, read for its own size during the call.
    let bytes = unsafe {
        std::slice::from_raw_parts(
            std::ptr::from_ref(&metadata).cast::<u8>(),
            std::mem::size_of::<DXGI_HDR_METADATA_HDR10>(),
        )
    };
    // SAFETY: a plain call on the live swap chain.
    let told = unsafe {
        swap_chain
            .cast::<IDXGISwapChain4>()
            .and_then(|c| c.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes)))
    };
    METADATA_SENT.store(told.is_ok(), Ordering::Relaxed);
    tracing::info!(
        red = ?metadata.RedPrimary,
        green = ?metadata.GreenPrimary,
        blue = ?metadata.BluePrimary,
        white = ?metadata.WhitePoint,
        max_mastering_nits = metadata.MaxMasteringLuminance,
        min_mastering_ten_thousandths = metadata.MinMasteringLuminance,
        max_cll = metadata.MaxContentLightLevel,
        max_fall = metadata.MaxFrameAverageLightLevel,
        result = ?told.as_ref().map_err(|e| e.message()),
        "HDR: SetHDRMetaData(HDR10) sent (LARP_HDR_METADATA)"
    );
}

/// Configures the swap chain color space for HDR10 when `LARP_HDR=1` is active
/// and the back buffer is 10-bit (`DXGI_FORMAT_R10G10B10A2_UNORM`).
pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
    // (Only where HDR was asked for: an SDR run makes no new call.)
    if hdr_enabled() && metadata_on() {
        note_containing_output(swap_chain);
    }
    let want_hdr = display_info().is_some() && format == DXGI_FORMAT_R10G10B10A2_UNORM;
    let cs = if want_hdr {
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    } else {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
    };
    let ok = unsafe { swap_chain.SetColorSpace1(cs) }.is_ok();
    HDR_ACTIVE.store(want_hdr && ok, Ordering::Relaxed);
    if want_hdr {
        if ok {
            tracing::info!("swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active");
            if metadata_on() {
                send_metadata(swap_chain);
            }
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
    if !(want_hdr && ok) && METADATA_SENT.swap(false, Ordering::Relaxed) {
        // SAFETY: a plain call on the live swap chain.
        let cleared = unsafe {
            swap_chain.cast::<IDXGISwapChain4>().and_then(|c| c.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_NONE, None))
        };
        tracing::info!(result = ?cleared.as_ref().map_err(|e| e.message()), "HDR: HDR10 metadata taken back (SDR again)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_wins_over_the_settings_file() {
        let on = Some(OsStr::new("1"));
        let off = Some(OsStr::new("0"));
        // The file alone: on only when it says on.
        assert!(!output_of(None, None, 0));
        assert!(!output_of(None, None, 1));
        assert!(output_of(None, None, 2));
        // A variable that is set decides, whatever the file says.
        assert!(!output_of(off, None, 2));
        assert!(output_of(on, None, 1));
        assert!(output_of(Some(OsStr::new("on")), None, 0));
        assert!(!output_of(None, off, 2));
        assert!(output_of(None, on, 0));
    }

    #[test]
    fn the_luminances_come_from_the_variable_else_the_file_within_their_ranges() {
        assert_eq!(max_nits_of(None, 0), None, "auto: the display's own peak");
        assert_eq!(max_nits_of(None, 1000), Some(1000.0));
        assert_eq!(max_nits_of(Some(600.0), 4000), Some(600.0));
        assert_eq!(max_nits_of(Some(50.0), 0), Some(200.0));
        assert_eq!(max_nits_of(None, 20_000), Some(10_000.0));
        assert_eq!(paper_white_of(None, 0), 150.0);
        assert_eq!(paper_white_of(None, 250), 250.0);
        assert_eq!(paper_white_of(Some(100.0), 250), 100.0);
        assert_eq!(paper_white_of(Some(1000.0), 0), 500.0);
        assert_eq!(nits_of(Some(" 400 ".into())), Some(400.0));
        assert_eq!(nits_of(Some("auto".into())), None);
    }

    #[test]
    fn switches_are_off_unless_asked() {
        for on in [Some("1"), Some("on"), Some(" yes "), Some("TRUE")] {
            assert!(on_when_asked(on), "{on:?}");
        }
        for off in [None, Some(""), Some("0"), Some("off"), Some("2"), Some("no")] {
            assert!(!on_when_asked(off), "{off:?}");
        }
    }

    #[test]
    fn the_windows_output_wins_else_todays_brightest_hdr_output() {
        // (monitor, in HDR, peak): an SDR panel, a 400-nit HDR laptop panel, a 1000-nit HDR monitor.
        let outputs = [(11, false, 300.0), (22, true, 400.0), (33, true, 1000.0)];
        assert_eq!(pick_output(&outputs, None), Some((2, false)), "today's rule: the brightest HDR output");
        assert_eq!(pick_output(&outputs, Some(22)), Some((1, true)), "the window's, though dimmer");
        assert_eq!(pick_output(&outputs, Some(11)), Some((0, true)), "the window's, though SDR (HDR then falls back to SDR)");
        assert_eq!(pick_output(&outputs, Some(99)), Some((2, false)), "an unknown monitor: today's rule");
        assert_eq!(pick_output(&[(1, false, 250.0), (2, false, 350.0)], None), Some((1, false)));
        assert_eq!(pick_output(&[], Some(1)), None);
    }

    #[test]
    fn the_hdr10_metadata_is_in_dxgi_units() {
        let m = hdr10_metadata([0.005, 1000.0, 600.0]);
        // Primaries and white point in 0.00002 (x50 000).
        assert_eq!(m.RedPrimary, [35_400, 14_600]);
        assert_eq!(m.GreenPrimary, [8_500, 39_850]);
        assert_eq!(m.BluePrimary, [6_550, 2_300]);
        assert_eq!(m.WhitePoint, [15_635, 16_450]);
        // Peaks in nits, the minimum in 0.0001 nit.
        assert_eq!(m.MaxMasteringLuminance, 1000);
        assert_eq!(m.MinMasteringLuminance, 50);
        assert_eq!(m.MaxContentLightLevel, 1000);
        assert_eq!(m.MaxFrameAverageLightLevel, 600);
        // Insane values are made sane; the full-frame peak never above the peak.
        let s = hdr10_metadata([5.0, 50_000.0, 20_000.0]);
        assert_eq!((s.MaxMasteringLuminance, s.MinMasteringLuminance, s.MaxFrameAverageLightLevel), (1000, 100, 1000));
        let o = hdr10_metadata([0.001, 800.0, 1200.0]);
        assert_eq!((o.MaxMasteringLuminance, o.MinMasteringLuminance, o.MaxFrameAverageLightLevel), (800, 10, 800));
        assert_eq!(hdr10_metadata([0.0, 600.0, 50.0]).MaxFrameAverageLightLevel, 600);
    }
}
