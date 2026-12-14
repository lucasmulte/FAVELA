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

use std::ffi::OsStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3,
};
use windows::core::Interface;

static HDR_ACTIVE: AtomicBool = AtomicBool::new(false);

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

/// Host output HDR should follow. Adapter 0 is the integrated GPU on a
/// Ryzen desktop, so the first output is often the 400-nit panel and the
/// dedicated card's display is never read.
fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let pq = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
        let mut best: Option<DXGI_OUTPUT_DESC1> = None;
        let mut adapter_index = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(adapter_index) {
            let mut output_index = 0u32;
            while let Ok(output) = adapter.EnumOutputs(output_index) {
                if let Ok(desc) = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) {
                    let hdr = desc.ColorSpace == pq;
                    let replace = match &best {
                        None => true,
                        Some(cur) => {
                            let cur_hdr = cur.ColorSpace == pq;
                            (hdr && !cur_hdr)
                                || (hdr == cur_hdr && desc.MaxLuminance > cur.MaxLuminance)
                        }
                    };
                    if replace {
                        best = Some(desc);
                    }
                }
                output_index += 1;
            }
            adapter_index += 1;
        }
        best
    }
}

/// Host display HDR luminance `[min, max, max_full_frame]` in nits when
/// `LARP_HDR=1` and the Windows display is in HDR mode.
pub fn display_info() -> Option<[f32; 3]> {
    static INFO: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *INFO.get_or_init(|| {
        if !hdr_enabled() {
            return None;
        }
        let Some(d) = output_desc() else {
            tracing::warn!("HDR: could not query DXGI output; falling back to SDR");
            return None;
        };
        tracing::info!(
            device = %output_name(&d),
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

/// Configures the swap chain color space for HDR10 when `LARP_HDR=1` is active
/// and the back buffer is 10-bit (`DXGI_FORMAT_R10G10B10A2_UNORM`).
pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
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
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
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
}
