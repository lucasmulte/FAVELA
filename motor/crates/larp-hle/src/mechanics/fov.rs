//! The gameplay camera's field of view, build 1.0.2.1 only: the four `fov_*` rows of the F10 tab
//! Mecânicas (third and first person, on foot and in a vehicle).
//!
//! Ported from larpcity/larp `crates/larp-hle/src/fov.rs` (GPL-3.0): PsyX84's PR #3929 (commit
//! 5d4fcd99, authored as DrinkYourKoolAid), in main by #5804 (e04f8f0a), with the fix of issue
//! #5886 from reqlay's branch `fix/fov-view-baselines` ("measure each view's FOV from its own
//! native baseline", fca69972, and "follow the first-person vehicle entry and exit blend",
//! 18a4949d, by reqlay; "blend the first-person vehicle view only while getting in or out",
//! cd484698, by stygia).
//!
//! The title keeps the frame of the camera it renders (matrix, then at `+0x50` the vertical field
//! of view in degrees, near and far), copies it each tick and makes the main viewport from the
//! copy. The one call that does that is redirected and the copy's field of view widened: the
//! projection, culling, the upscaler's and frame generation's camera all follow from the
//! viewport, and the title's own frame is not written, so nothing compounds. Cutscenes and
//! cinematic cameras are left alone.
//!
//! A value chosen is the horizontal field of view at 16:9 that the title's normal view in that
//! camera ([`base_of`]) becomes; other views are widened by the same factor on the tangent of the
//! half angle, less the more the title has zoomed in (none from [`ZOOM_VERTICAL`] down, a weapon's
//! scope). A choice never narrows the title's view.
//!
//! FAVELA changes to the port:
//! - With every row at the game's own the hook returns at once: no read of the game's memory, no
//!   lock, nothing written.
//! - The seat and the cutscene check are `super::player`'s (the seat without `LARP_MNK=1`), and
//!   first person is `crate::firstperson`'s view in play.
//! - The bytes of the call are compared before anything is written (`callhook::redirect_call`),
//!   with the build's hash before (`super::install`); refused, the rows say so.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use larp_game::settings::FovView;
use larp_loader::callhook::{self, Regs};

use super::player::{self, Seat};
use super::{INSTALLED, NOT_TRIED, REFUSED};

/// `0x144a24896: call 0x140874e80`, the viewport made from a camera frame (`rcx` the viewport,
/// `rdx` the frame).
pub(crate) const VIEWPORT_CALL_SITE: usize = 0x04a2_4896;
pub(crate) const VIEWPORT_FROM_FRAME: usize = 0x0087_4e80;
/// The vertical field of view in a camera frame, degrees (`f32`).
const FRAME_FOV: usize = 0x50;

/// The title's normal gameplay field of view, vertical degrees: third person on foot (49.6 read
/// in play).
const TITLE_VERTICAL: f32 = 50.0;
/// The title's other views at rest, vertical degrees, measured in play (#5886).
const TP_VEHICLE_VERTICAL: f32 = 46.0;
const FP_FOOT_VERTICAL: f32 = 54.0;
const FP_VEHICLE_VERTICAL: f32 = 43.0;
/// At and below this the title is zoomed in: not widened.
const ZOOM_VERTICAL: f32 = 20.0;
/// No view is made wider than this, vertical degrees.
const WIDEST_VERTICAL: f32 = 130.0;
/// The time constant of the change from one view's factor to another's.
const EASE_SECONDS: f32 = 0.15;

/// The horizontal degrees chosen for each view, `f32` bits; 0 the title's.
static CHOSEN: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// Any view has a width chosen.
static ANY: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(NOT_TRIED);

fn slot(view: FovView) -> usize {
    match view {
        FovView::ThirdOnFoot => 0,
        FovView::ThirdVehicle => 1,
        FovView::FirstOnFoot => 2,
        FovView::FirstVehicle => 3,
    }
}

/// The option's value for `view` (`super::set`); `None` the title's.
pub fn set(view: FovView, horizontal: Option<f32>) {
    CHOSEN[slot(view)].store(horizontal.filter(|h| *h > 0.0).map_or(0, f32::to_bits), Ordering::Release);
    ANY.store(CHOSEN.iter().any(|c| c.load(Ordering::Acquire) != 0), Ordering::Release);
}

/// How the row of `view` stands, for the menus.
pub fn status(view: FovView) -> String {
    super::status_text(&STATE, chosen(view) > 0.0)
}

/// The rows do nothing in this run (another build): said by the menus.
pub fn refuse(why: &str) {
    STATE.store(REFUSED, Ordering::Release);
    tracing::debug!(why, "field of view: not installed");
}

/// Returns the title's normal vertical field of view in `view`.
fn base_of(view: FovView) -> f32 {
    match view {
        FovView::FirstOnFoot => FP_FOOT_VERTICAL,
        FovView::FirstVehicle => FP_VEHICLE_VERTICAL,
        FovView::ThirdVehicle => TP_VEHICLE_VERTICAL,
        FovView::ThirdOnFoot => TITLE_VERTICAL,
    }
}

fn chosen(view: FovView) -> f32 {
    f32::from_bits(CHOSEN[slot(view)].load(Ordering::Acquire))
}

/// Returns the factor wanted in `view` for the title's vertical `fov`; `changing_seat` while the
/// player gets into or out of a vehicle.
fn wanted_factor(view: FovView, fov: f32, changing_seat: bool) -> f32 {
    let own = factor_of(chosen(view), base_of(view));
    if view != FovView::FirstVehicle || !changing_seat {
        return own;
    }
    let foot = factor_of(chosen(FovView::FirstOnFoot), FP_FOOT_VERTICAL);
    seat_change_factor(fov, own, foot)
}

/// Returns the factor that carries the vehicle's choice to the on-foot one as the title moves
/// from its first-person vehicle view to its on-foot view, or back; the width made moves evenly
/// between the two choices.
fn seat_change_factor(fov: f32, vehicle: f32, foot: f32) -> f32 {
    let tan = |v: f32| (v.to_radians() / 2.0).tan();
    let (from, to) = (tan(FP_VEHICLE_VERTICAL), tan(FP_FOOT_VERTICAL));
    let part = (tan(fov) - from) / (to - from);
    if part <= 0.0 {
        return vehicle;
    }
    if part >= 1.0 {
        return foot;
    }
    (vehicle * from + (foot * to - vehicle * from) * part) / tan(fov)
}

/// The factor on the tangent of the half angle that makes the `base` vertical view `horizontal`
/// degrees wide at 16:9; at least 1.
fn factor_of(horizontal: f32, base: f32) -> f32 {
    if horizontal <= 0.0 {
        return 1.0;
    }
    let wanted = (horizontal.to_radians() / 2.0).tan() * 9.0 / 16.0;
    (wanted / (base.to_radians() / 2.0).tan()).max(1.0)
}

/// The title's vertical `fov` widened by `factor`, fully from `base` up.
fn widened(fov: f32, base: f32, factor: f32) -> f32 {
    if factor <= 1.0 || !(1.0..WIDEST_VERTICAL).contains(&fov) {
        return fov;
    }
    let weight = ((fov - ZOOM_VERTICAL) / (base - ZOOM_VERTICAL)).clamp(0.0, 1.0);
    if weight == 0.0 {
        return fov;
    }
    let factor = 1.0 + (factor - 1.0) * weight;
    let wide = 2.0 * ((fov.to_radians() / 2.0).tan() * factor).atan();
    wide.to_degrees().min(WIDEST_VERTICAL)
}

fn view_of(first_person: bool, seat: Seat) -> FovView {
    match (first_person, seat != Seat::None) {
        (false, false) => FovView::ThirdOnFoot,
        (false, true) => FovView::ThirdVehicle,
        (true, false) => FovView::FirstOnFoot,
        (true, true) => FovView::FirstVehicle,
    }
}

struct Eased {
    /// The view in play last seen, held while a menu or pause is up.
    view: Option<FovView>,
    factor: f32,
    at: Option<Instant>,
}

impl Eased {
    /// The factor for this tick: eased from one view to another, at once into and out of a camera
    /// that is not ours (a cut) and while `follow` (the title's own blend moves it).
    fn step(&mut self, view: Option<FovView>, wanted: f32, seconds: f32, follow: bool) -> f32 {
        let cut = self.view.is_none() || view.is_none();
        self.view = view;
        let part = if cut || follow { 1.0 } else { 1.0 - (-seconds / EASE_SECONDS).exp() };
        self.factor += (wanted - self.factor) * part;
        if (self.factor - wanted).abs() < 0.001 {
            self.factor = wanted;
        }
        self.factor
    }
}

static EASED: Mutex<Eased> = Mutex::new(Eased { view: None, factor: 1.0, at: None });

/// The view the title renders now; `None` for a cutscene or cinematic camera, or before the first
/// tick in play.
fn current_view(held: Option<FovView>) -> Option<FovView> {
    if !player::playing() {
        return held;
    }
    if player::cinematic_camera() {
        return None;
    }
    Some(view_of(crate::firstperson::in_play(), player::seat()))
}

fn adjusted(fov: f32) -> f32 {
    let mut eased = EASED.lock().unwrap_or_else(PoisonError::into_inner);
    let view = current_view(eased.view);
    let base = view.map_or(TITLE_VERTICAL, base_of);
    let changing_seat = view == Some(FovView::FirstVehicle) && player::changing_seat();
    let wanted = view.map_or(1.0, |v| wanted_factor(v, fov, changing_seat));
    let now = Instant::now();
    let seconds = eased.at.replace(now).map_or(0.0, |was| now.duration_since(was).as_secs_f32());
    let factor = eased.step(view, wanted, seconds, changing_seat);
    widened(fov, base, factor)
}

/// Before the viewport is made: the camera frame's field of view widened.
unsafe extern "C" fn making_viewport(regs: *mut Regs) {
    if !ANY.load(Ordering::Acquire) {
        return;
    }
    // SAFETY: `callhook`'s saved registers.
    let frame = unsafe { (*regs).rdx } as usize;
    if frame == 0 {
        return;
    }
    let at = (frame + FRAME_FOV) as *mut f32;
    // SAFETY: the call's second argument, the title's local copy of the camera frame.
    let fov = unsafe { at.read_unaligned() };
    if let Ok(made) = std::panic::catch_unwind(|| adjusted(fov))
        && made != fov
    {
        // SAFETY: as above.
        unsafe { at.write_unaligned(made) };
    }
}

/// Redirects the call that makes the main viewport (`super::install`, for build 1.0.2.1).
///
/// # Safety
/// `base` is the mapped build 1.0.2.1 image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    // SAFETY: the caller's promise; the bytes are checked to be that call first.
    match unsafe { callhook::redirect_call(base + VIEWPORT_CALL_SITE, base + VIEWPORT_FROM_FRAME, making_viewport) } {
        Ok(()) => {
            STATE.store(INSTALLED, Ordering::Release);
            tracing::info!(
                chosen = ?CHOSEN.iter().map(|c| f32::from_bits(c.load(Ordering::Acquire))).collect::<Vec<_>>(),
                "field of view: hook installed (F10 > Mecânicas, the four FOV rows; 0 the game's own)"
            );
        }
        Err(e) => {
            STATE.store(REFUSED, Ordering::Release);
            tracing::warn!(error = %e, "field of view: not hooked, the FOV options do nothing");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn horizontal_at_16_by_9(vertical: f32) -> f32 {
        (2.0 * ((vertical.to_radians() / 2.0).tan() * 16.0 / 9.0).atan()).to_degrees()
    }

    #[test]
    fn the_titles_normal_view_becomes_the_width_chosen() {
        for view in [FovView::ThirdOnFoot, FovView::ThirdVehicle, FovView::FirstOnFoot, FovView::FirstVehicle] {
            let base = base_of(view);
            for chosen in [100.0, 110.0, 120.0] {
                let made = widened(base, base, factor_of(chosen, base));
                assert!((horizontal_at_16_by_9(made) - chosen).abs() < 0.01, "{view:?} {chosen}: {made}");
            }
        }
    }

    // The one test that sets the chosen widths, which are process-wide.
    #[test]
    fn the_first_person_vehicle_view_blends_only_while_changing_seat() {
        set(FovView::FirstVehicle, Some(120.0));
        set(FovView::FirstOnFoot, Some(105.0));
        assert!(ANY.load(Ordering::Acquire));
        let made = |raw: f32, changing: bool| {
            let vertical = widened(raw, FP_VEHICLE_VERTICAL, wanted_factor(FovView::FirstVehicle, raw, changing));
            horizontal_at_16_by_9(vertical)
        };

        let seated = factor_of(120.0, FP_VEHICLE_VERTICAL);
        assert!((made(FP_VEHICLE_VERTICAL, false) - 120.0).abs() < 0.01);
        let mut prev = made(FP_VEHICLE_VERTICAL, false);
        for raw in [45.0, 48.0, 51.0] {
            assert_eq!(wanted_factor(FovView::FirstVehicle, raw, false), seated, "{raw}");
            let width = made(raw, false);
            assert!(width > prev, "{raw}: {width}");
            prev = width;
        }

        assert!((made(FP_VEHICLE_VERTICAL, true) - 120.0).abs() < 0.01);
        assert!((made(FP_FOOT_VERTICAL, true) - 105.0).abs() < 0.01);
        let mut prev = made(FP_VEHICLE_VERTICAL, true);
        for step in 1..=22 {
            let width = made(FP_VEHICLE_VERTICAL + step as f32 * 0.5, true);
            assert!(width <= prev + 1e-3 && width >= 105.0 - 0.01, "{step}: {width}");
            prev = width;
        }

        set(FovView::FirstOnFoot, Some(120.0));
        for step in 0..=22 {
            let width = made(FP_VEHICLE_VERTICAL + step as f32 * 0.5, true);
            assert!((width - 120.0).abs() < 0.01, "{step}: {width}");
        }
        set(FovView::FirstVehicle, None);
        set(FovView::FirstOnFoot, None);
        // Every row back at the game's own: the hook returns at once.
        assert!(!ANY.load(Ordering::Acquire));
    }

    #[test]
    fn the_titles_blend_is_kept_when_neither_first_person_row_is_set() {
        for step in 0..=22 {
            let raw = FP_VEHICLE_VERTICAL + step as f32 * 0.5;
            assert!((seat_change_factor(raw, 1.0, 1.0) - 1.0).abs() < 1e-5, "{raw}");
        }
    }

    #[test]
    fn the_titles_view_is_untouched_by_default_and_never_narrowed() {
        assert_eq!(widened(TITLE_VERTICAL, TITLE_VERTICAL, factor_of(0.0, TITLE_VERTICAL)), TITLE_VERTICAL);
        assert_eq!(widened(TITLE_VERTICAL, TITLE_VERTICAL, factor_of(60.0, TITLE_VERTICAL)), TITLE_VERTICAL);
    }

    #[test]
    fn a_zoomed_view_is_widened_less_and_a_scope_not_at_all() {
        let factor = factor_of(120.0, TITLE_VERTICAL);
        assert_eq!(widened(ZOOM_VERTICAL, TITLE_VERTICAL, factor), ZOOM_VERTICAL);
        assert_eq!(widened(8.0, TITLE_VERTICAL, factor), 8.0);
        let aiming = widened(35.0, TITLE_VERTICAL, factor);
        assert!(aiming > 35.0 && aiming < widened(TITLE_VERTICAL, TITLE_VERTICAL, factor), "{aiming}");
        assert!(widened(100.0, TITLE_VERTICAL, factor) <= WIDEST_VERTICAL);
    }

    #[test]
    fn the_factor_eases_between_views_and_cuts_to_a_cutscene() {
        let mut eased = Eased { view: None, factor: 1.0, at: None };
        assert_eq!(eased.step(Some(FovView::ThirdOnFoot), 1.5, 0.0, false), 1.5);
        let next = eased.step(Some(FovView::ThirdVehicle), 2.0, 0.016, false);
        assert!(next > 1.5 && next < 2.0, "{next}");
        assert_eq!(eased.step(None, 1.0, 0.016, false), 1.0);
        eased.step(Some(FovView::FirstOnFoot), 1.5, 0.016, false);
        assert_eq!(eased.step(Some(FovView::FirstVehicle), 2.0, 0.016, true), 2.0);
    }

    #[test]
    fn each_view_has_its_own_slot() {
        assert_eq!(view_of(false, Seat::None), FovView::ThirdOnFoot);
        assert_eq!(view_of(false, Seat::Passenger), FovView::ThirdVehicle);
        assert_eq!(view_of(true, Seat::None), FovView::FirstOnFoot);
        assert_eq!(view_of(true, Seat::AircraftPilot), FovView::FirstVehicle);
        let slots = [FovView::ThirdOnFoot, FovView::ThirdVehicle, FovView::FirstOnFoot, FovView::FirstVehicle].map(slot);
        assert_eq!(slots, [0, 1, 2, 3]);
    }

    #[test]
    fn the_call_redirected_is_the_one_in_the_players_1_0_2_1_image() {
        // Read in the player's own image (game_scarlett_master.exe, 12/12/2026) at title+0x4a24896.
        let code = [0xE8, 0xE5, 0x05, 0xE5, 0xFB];
        assert!(callhook::is_call_to(&code, VIEWPORT_CALL_SITE, VIEWPORT_FROM_FRAME));
        // One byte off: refused.
        assert!(!callhook::is_call_to(&[0xE8, 0xE5, 0x05, 0xE5, 0xFA], VIEWPORT_CALL_SITE, VIEWPORT_FROM_FRAME));
    }
}
