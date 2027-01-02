//! Where the engine's picture lies in the window (docs/PC_RENDER.md, "Present"). The window's buffers are the canvas: as large as the picture, with
//! black beside it if the window has another shape, so that nothing is stretched. If the engine draws a larger picture than the window is for
//! (`supersampling`), the canvas is what the window is for and every pixel gets the mean of the picture's under it.
//! From Darner's `planes.rs`, `supersample.rs` and `mousehook.rs` (GPL-3.0-or-later).
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// The picture fills the window whatever its shape is.
static STRETCHES: AtomicBool = AtomicBool::new(false);
/// A menu that stops the game has black beside it.
static PAUSE_BARS: AtomicBool = AtomicBool::new(true);
/// What the window is for if the engine's picture is larger: width, height; nought: they are the same.
static SMALLER: AtomicU64 = AtomicU64::new(0);
/// Where the program is.
static BASE: AtomicUsize = AtomicUsize::new(0);

/// How far the engine's bars are in: 0 to 1.
const BARS_IN: usize = 0x98C_16CC;
pub(crate) fn set_stretch(on: bool) {
    STRETCHES.store(on, Relaxed);
}

pub(crate) fn set_pause_bars(on: bool) {
    PAUSE_BARS.store(on, Relaxed);
}

/// The window is for pictures of this size, and the engine's are larger.
pub(crate) fn set_smaller(size: Option<(u32, u32)>) {
    SMALLER.store(size.map_or(0, |(w, h)| u64::from(w) << 32 | u64::from(h)), Relaxed);
}

/// What the window is for, when the engine's pictures have the size `picture`.
pub(crate) fn meant_for(picture: [u32; 2]) -> [u32; 2] {
    let packed = SMALLER.load(Relaxed);
    let smaller = [(packed >> 32) as u32, packed as u32];
    let same_shape = u64::from(smaller[0]) * u64::from(picture[1]) == u64::from(picture[0]) * u64::from(smaller[1]);
    if packed != 0 && same_shape && smaller[0] < picture[0] { smaller } else { picture }
}

/// # Safety
/// The program of this build is mapped at `base`, for good.
pub(crate) unsafe fn install(base: usize) {
    BASE.store(base, Relaxed);
}

/// How far the engine's bars are in, if they are drawn.
fn bars_in() -> f32 {
    let base = BASE.load(Relaxed);
    if base == 0 || !crate::engine::cutscene_bars::shown() {
        return 0.0;
    }
    // SAFETY: the program of this build at `base`; a number of its data.
    let far = unsafe { ((base + BARS_IN) as *const f32).read_volatile() };
    if (0.0..=1.0).contains(&far) { far } else { 0.0 }
}

/// How much of the height is black, from above and from below, beside an interface that is narrower than the picture: all of it if a menu stops
/// the game; as much as the engine's bars take, which it draws into the interface only (for a picture of 2:1, a ninth of the height in all).
pub(super) fn beside() -> f32 {
    if PAUSE_BARS.load(Relaxed) && tequila_input::paused() && !tequila_input::photo_mode() { 1.0 } else { bars_in() / 18.0 }
}

/// The window's buffers and where the picture lies in them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Canvas {
    pub(super) size: [u32; 2],
    /// Its upper left corner.
    pub(super) at: [u32; 2],
    pub(super) picture: [u32; 2],
}

impl Canvas {
    /// A borderless 4K swap chain on a 1080p or 1440p display can alternate between
    /// desktop scaling and a smaller image in the top left. Resolve to the
    /// actual client area in our final pass. Only an exact aspect match can
    /// use the same sampling ratio on both axes. The engine and the
    /// upscaler keep their full size. (`TEQUILA_POLKA_PRESENT_FIX=1` or `TEQUILA_FPS_TIER2=1` enables; default OFF.)
    pub(super) fn for_window(meant: [u32; 2], inside: Option<[u32; 2]>, covering: bool) -> Canvas {
        Self::for_window_with(meant, inside, covering, super::pace::polka_present_fix())
    }

    fn for_window_with(meant: [u32; 2], inside: Option<[u32; 2]>, covering: bool, present_fix: bool) -> Canvas {
        let [w, h] = meant.map(u64::from);
        if present_fix
            && let Some([x, y]) = inside.filter(|_| covering)
            && x > 0
            && y > 0
            && u64::from(x) < w
            && u64::from(x) * h == u64::from(y) * w
        {
            return Canvas { size: [x, y], at: [0; 2], picture: [x, y] };
        }
        Self::of(meant, inside)
    }

    /// For a picture that is to be as large as `picture` in a window of the size `inside`, if that is known.
    pub(super) fn of(picture: [u32; 2], inside: Option<[u32; 2]>) -> Canvas {
        Canvas::made(picture, inside.filter(|_| !STRETCHES.load(Relaxed)))
    }

    fn made(picture: [u32; 2], inside: Option<[u32; 2]>) -> Canvas {
        const LARGEST: u64 = 16384;
        let [w, h] = picture.map(u64::from);
        let whole = Canvas { size: picture, at: [0; 2], picture };
        let Some([iw, ih]) = inside.map(|n| n.map(u64::from)).filter(|n| !n.contains(&0) && w * h != 0) else { return whole };
        let (wide, narrow) = (iw * h, ih * w);
        // (A window is seldom right to the pixel: a hundredth is not seen.)
        if wide.abs_diff(narrow) * 100 <= narrow {
            return whole;
        }
        let size = if wide > narrow { [(iw * h).div_ceil(ih).min(LARGEST), h] } else { [w, (ih * w).div_ceil(iw).min(LARGEST)] };
        Canvas { size: size.map(|n| n as u32), at: [(size[0] - w) as u32 / 2, (size[1] - h) as u32 / 2], picture }
    }

    /// Where an interface that takes `fit` of the picture's width (in the middle) lies in the window: left, top, width, height, of 1.
    pub(super) fn interface(&self, fit: f32) -> [f32; 4] {
        let [w, h] = self.size.map(|n| n as f32);
        let [pw, ph] = self.picture.map(|n| n as f32);
        [(self.at[0] as f32 + pw * (1.0 - fit) / 2.0) / w, self.at[1] as f32 / h, pw * fit / w, ph / h]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_borderless_picture_larger_than_the_monitor_is_resolved_before_present() {
        let uhd = [3840, 2160];
        let qhd = [2560, 1440];
        let fhd = [1920, 1080];

        // Differential ON vs OFF: 4K borderless on 1440p monitor.
        let on_qhd = Canvas::for_window_with(uhd, Some(qhd), true, true);
        let off_qhd = Canvas::for_window_with(uhd, Some(qhd), true, false);
        assert_eq!((on_qhd.size, on_qhd.picture, on_qhd.at), (qhd, qhd, [0, 0]));
        assert_eq!(on_qhd.interface(1.0), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(off_qhd, Canvas::of(uhd, Some(qhd)));
        assert_eq!((off_qhd.size, off_qhd.picture, off_qhd.at), (uhd, uhd, [0, 0]));

        // Differential ON vs OFF: 4K borderless on 1080p monitor.
        let on_fhd = Canvas::for_window_with(uhd, Some(fhd), true, true);
        let off_fhd = Canvas::for_window_with(uhd, Some(fhd), true, false);
        assert_eq!((on_fhd.size, on_fhd.picture, on_fhd.at), (fhd, fhd, [0, 0]));
        assert_eq!(on_fhd.interface(1.0), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(off_fhd, Canvas::of(uhd, Some(fhd)));
        assert_eq!((off_fhd.size, off_fhd.picture, off_fhd.at), (uhd, uhd, [0, 0]));

        // 4K borderless on 4K monitor: ON and OFF both keep native 4K.
        let on_uhd = Canvas::for_window_with(uhd, Some(uhd), true, true);
        let off_uhd = Canvas::for_window_with(uhd, Some(uhd), true, false);
        assert_eq!(on_uhd, Canvas { size: uhd, at: [0, 0], picture: uhd });
        assert_eq!(on_uhd, off_uhd);

        // Aspect, bounds, and windowed edge cases: ON and OFF must both match Canvas::of.
        for (picture, inside, covering) in [
            (uhd, Some(qhd), false),
            (uhd, Some(fhd), false),
            (qhd, Some(uhd), true),
            (fhd, Some(uhd), true),
            (qhd, Some(qhd), true),
            (uhd, None, true),
            (uhd, Some([0, 0]), true),
            (uhd, Some([1920, 0]), true),
            (uhd, Some([0, 1080]), true),
            ([0, 0], Some(qhd), true),
            ([3840, 0], Some(qhd), true),
            (uhd, Some([1920, 1200]), true),
            (uhd, Some([2560, 1080]), true),
            (uhd, Some([3440, 1440]), true),
            (uhd, Some([2560, 1439]), true),
        ] {
            let expected = Canvas::of(picture, inside);
            assert_eq!(Canvas::for_window_with(picture, inside, covering, true), expected, "ON {picture:?} in {inside:?} covering={covering}");
            assert_eq!(Canvas::for_window_with(picture, inside, covering, false), expected, "OFF {picture:?} in {inside:?} covering={covering}");
        }

        // Default entry point follows the cached TEQUILA_POLKA_PRESENT_FIX toggle.
        assert_eq!(
            Canvas::for_window(uhd, Some(qhd), true),
            Canvas::for_window_with(uhd, Some(qhd), true, super::super::pace::polka_present_fix())
        );
    }

    #[test]
    fn a_window_of_another_shape_has_black_beside_the_picture() {
        let at = |picture, inside| {
            let c = Canvas::made(picture, Some(inside));
            (c.size, c.at)
        };
        assert_eq!(at([2560, 1440], [3840, 2160]), ([2560, 1440], [0, 0]));
        assert_eq!(at([2560, 1440], [3440, 1440]), ([3440, 1440], [440, 0]));
        assert_eq!(at([3440, 1440], [2560, 1440]), ([3440, 1935], [0, 247]));
        assert_eq!(at([2560, 1440], [2560, 1430]), ([2560, 1440], [0, 0]), "nearly");
        assert_eq!(at([2560, 1440], [0, 0]).0, [2560, 1440], "a window that is put away");
        assert_eq!(Canvas::made([2560, 1440], None).size, [2560, 1440]);
        let [x, y, w, h] = Canvas::made([3440, 1440], Some([3440, 1440])).interface(2560.0 / 3440.0);
        assert!((x - 440.0 / 3440.0).abs() < 1e-5 && (w - 2560.0 / 3440.0).abs() < 1e-5 && (y, h) == (0.0, 1.0));
        assert_eq!(Canvas::made([2560, 1440], Some([5120, 1440])).interface(1.0), [0.25, 0.0, 0.5, 1.0]);
    }
}
