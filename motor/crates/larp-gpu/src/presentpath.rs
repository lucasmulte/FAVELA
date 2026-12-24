//! FAVELA (23/12): the way of the presented frames to the screen
//! (`LARP_PRESENT_PATH=1`, off by default: nothing is asked or said).
//!
//! A buffer of the swap chain goes to the screen in one of two ways. Either
//! the screen reads it itself (a flip of its own, or a plane beside the
//! desktop's), or the desktop's compositor draws it into its picture first:
//! card time the game does not get (0.3 to 0.45 ms a frame at 4K on the
//! project's card, 22/12), and about a refresh more until the frame is seen.
//! Windows takes the first where the window covers the screen in the
//! monitor's own pixels with buffers of that size, is in front and has
//! nothing over it.
//!
//! Which one it was is asked once a second at the present, with what it hangs
//! on, and said every five. Nothing here changes the way.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dxgi::{
    DXGI_FRAME_PRESENTATION_MODE, DXGI_FRAME_PRESENTATION_MODE_COMPOSED, DXGI_FRAME_PRESENTATION_MODE_COMPOSITION_FAILURE,
    DXGI_FRAME_PRESENTATION_MODE_OVERLAY, DXGI_FRAME_STATISTICS_MEDIA, IDXGIOutput6, IDXGISwapChain3, IDXGISwapChainMedia,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::Interface;

/// The time between two looks.
const LOOK: Duration = Duration::from_secs(1);
/// Looks a line.
const LINE: u32 = 5;

/// Whether `LARP_PRESENT_PATH` asks for it. Read once.
fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| larp_core::switch::on("LARP_PRESENT_PATH"))
}

/// What the looks since the last line saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Looks {
    composed: u32,
    plane: u32,
    /// Windows names no way.
    unnamed: u32,
    failed: u32,
    /// Windows did not answer (as at a change of the way).
    untold: u32,
    /// The window was in front.
    front: u32,
    /// The presents the screen had not come to yet, over the answered looks.
    behind: u64,
}

impl Looks {
    /// One look: the way with the presents behind, `None` where Windows did
    /// not say, and whether the window was in front.
    fn add(&mut self, way: Option<(DXGI_FRAME_PRESENTATION_MODE, u32)>, front: bool) {
        self.front += u32::from(front);
        let Some((way, behind)) = way else {
            self.untold += 1;
            return;
        };
        self.behind += u64::from(behind);
        *match way {
            DXGI_FRAME_PRESENTATION_MODE_COMPOSED => &mut self.composed,
            DXGI_FRAME_PRESENTATION_MODE_OVERLAY => &mut self.plane,
            DXGI_FRAME_PRESENTATION_MODE_COMPOSITION_FAILURE => &mut self.failed,
            _ => &mut self.unnamed,
        } += 1;
    }

    fn told(&self) -> u32 {
        self.composed + self.plane + self.unnamed + self.failed
    }

    fn all(&self) -> u32 {
        self.told() + self.untold
    }

    fn text(&self) -> String {
        format!(
            "{} looks: composed by the desktop {}, on a plane of its own {}, no way named {}, failed {}, not told {}; in front {}; {:.1} presents not on the screen yet",
            self.all(),
            self.composed,
            self.plane,
            self.unnamed,
            self.failed,
            self.untold,
            self.front,
            self.behind as f64 / f64::from(self.told().max(1))
        )
    }
}

/// `IDXGIOutput6::CheckHardwareCompositionSupport`'s flags in words.
fn planes(support: Option<u32>) -> String {
    let Some(support) = support else { return "not known".to_owned() };
    let word = |flag: u32| if support & flag != 0 { "yes" } else { "no" };
    format!("over the whole screen {}, in a window {}, with a stretched cursor {}", word(1), word(2), word(4))
}

struct State {
    looked: Option<Instant>,
    looks: Looks,
}

static STATE: Mutex<State> =
    Mutex::new(State { looked: None, looks: Looks { composed: 0, plane: 0, unnamed: 0, failed: 0, untold: 0, front: 0, behind: 0 } });

/// The way of the frame shown last, and the presents behind it.
fn way(swap_chain: &IDXGISwapChain3) -> Option<(DXGI_FRAME_PRESENTATION_MODE, u32)> {
    let mut shown = DXGI_FRAME_STATISTICS_MEDIA::default();
    // SAFETY: plain queries of the presenter's live swap chain; `shown`
    // receives the statistics.
    unsafe {
        swap_chain.cast::<IDXGISwapChainMedia>().ok()?.GetFrameStatisticsMedia(&mut shown).ok()?;
        Some((shown.CompositionMode, swap_chain.GetLastPresentCount().ok()?.wrapping_sub(shown.PresentCount)))
    }
}

/// The planes beside the desktop's the screen the window is on can show.
fn support(swap_chain: &IDXGISwapChain3) -> Option<u32> {
    // SAFETY: plain queries of the presenter's live swap chain and its output.
    unsafe { swap_chain.GetContainingOutput().ok()?.cast::<IDXGIOutput6>().ok()?.CheckHardwareCompositionSupport().ok() }
}

/// A frame was presented to `swap_chain`, `buffers` large, for `window`.
pub(crate) fn presented(swap_chain: &IDXGISwapChain3, window: HWND, buffers: [u32; 2]) {
    if !asked() {
        return;
    }
    let now = Instant::now();
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let first = match state.looked {
        Some(at) if now.saturating_duration_since(at) < LOOK => return,
        looked => looked.is_none(),
    };
    state.looked = Some(now);
    if first {
        tracing::info!(
            target: "larp_gpu::host",
            "LARP_PRESENT_PATH=1: the way of the presented frames to the screen, asked once a second; planes beside the desktop's on this screen: {}",
            planes(support(swap_chain))
        );
    }
    // SAFETY: a plain query.
    let front = unsafe { GetForegroundWindow() } == window;
    state.looks.add(way(swap_chain), front);
    if state.looks.all() < LINE {
        return;
    }
    let looks = std::mem::take(&mut state.looks);
    drop(state);
    let [width, height] = buffers;
    let [seen_width, seen_height] = crate::host::shown_client_size().unwrap_or_default();
    let (dpi, high) = crate::host::shown_dpi().unwrap_or_default();
    tracing::info!(
        target: "larp_gpu::host",
        "LARP_PRESENT_PATH, {}; buffers {width}x{height}, the window {seen_width}x{seen_height} as this process is told it and {high} of the monitor's pixels high (its dpi {dpi})",
        looks.text()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_counts_for_the_way_windows_names() {
        let mut looks = Looks::default();
        looks.add(Some((DXGI_FRAME_PRESENTATION_MODE_COMPOSED, 2)), true);
        looks.add(Some((DXGI_FRAME_PRESENTATION_MODE_OVERLAY, 1)), true);
        looks.add(Some((DXGI_FRAME_PRESENTATION_MODE_OVERLAY, 0)), false);
        looks.add(None, true);
        assert_eq!(looks, Looks { composed: 1, plane: 2, unnamed: 0, failed: 0, untold: 1, front: 3, behind: 3 });
        assert_eq!((looks.told(), looks.all()), (3, 4));
        // The other two, and a word of a later Windows.
        for (way, unnamed, failed) in [(2, 1, 0), (3, 1, 1), (9, 2, 1)] {
            looks.add(Some((DXGI_FRAME_PRESENTATION_MODE(way), 0)), false);
            assert_eq!((looks.unnamed, looks.failed), (unnamed, failed), "{way}");
        }
        assert_eq!(looks.all(), 7);
    }

    #[test]
    fn the_line_has_every_count_and_no_answer_is_none() {
        let mut looks = Looks::default();
        assert_eq!(
            looks.text(),
            "0 looks: composed by the desktop 0, on a plane of its own 0, no way named 0, failed 0, not told 0; in front 0; 0.0 presents not on the screen yet"
        );
        looks.add(Some((DXGI_FRAME_PRESENTATION_MODE_COMPOSED, 2)), true);
        looks.add(Some((DXGI_FRAME_PRESENTATION_MODE_COMPOSED, 1)), true);
        looks.add(None, false);
        assert_eq!(
            looks.text(),
            "3 looks: composed by the desktop 2, on a plane of its own 0, no way named 0, failed 0, not told 1; in front 2; 1.5 presents not on the screen yet"
        );
    }

    #[test]
    fn the_screens_planes_are_said_by_their_flags() {
        assert_eq!(planes(None), "not known");
        assert_eq!(planes(Some(0)), "over the whole screen no, in a window no, with a stretched cursor no");
        assert_eq!(planes(Some(3)), "over the whole screen yes, in a window yes, with a stretched cursor no");
        assert_eq!(planes(Some(5)), "over the whole screen yes, in a window no, with a stretched cursor yes");
    }
}
