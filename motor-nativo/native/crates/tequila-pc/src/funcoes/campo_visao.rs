//! How wide the camera sees behind the character, on foot and in a vehicle, build 1.0.2.1 only. (Through the character's eyes it is
//! `engine::view_angle`'s.)
//!
//! From the FAVELA engine's `larp-hle` `mechanics/fov.rs` (GPL-3.0-or-later), which was ported from larpcity/larp `crates/larp-hle/src/fov.rs`
//! (GPL-3.0): PsyX84's #3929, in main by #5804, with each view measured from its own angle by reqlay (#5886) and stygia.
//!
//! The title keeps the frame of the camera it draws (at `+0x50` the angle from top to bottom in degrees), copies it each tick and makes the main
//! viewport from the copy. The one call that does that is redirected and the copy's angle widened: the projection, what is culled, the upscaler's and
//! the frame generation's camera all follow from the viewport. The title's own frame is not written, so nothing adds up. Cutscenes and cinematic
//! cameras are left alone, a zoomed view is widened less and a scope not at all, and no choice ever narrows the title's view. With both rows at the
//! game's own the hook returns at once.
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use larp_loader::callhook::{self, Regs};

/// `call 0x140874e80`: the viewport made from a camera frame (`rcx` the viewport, `rdx` the frame).
const VIEWPORT_CALL: usize = 0x04a2_4896;
const VIEWPORT_FROM_FRAME: usize = 0x0087_4e80;
const FRAME_ANGLE: usize = 0x50;

/// The player's character and vehicle (the game's own words for them; the second is nought on foot).
const PED: usize = 0x0ab5_6e38;
const VEHICLE: usize = 0x0ab7_60c8;
/// The camera's directors: the cinematic ones, the one that draws, the one of play.
const CINEMATIC: [usize; 2] = [0x098c_1470, 0x098c_1478];
const DOMINANT: usize = 0x098c_14e8;
const GAMEPLAY: usize = 0x099f_ece8;
const DIRECTOR_STATE: usize = 0x258;
const DIRECTOR_PAUSED: usize = 0x25e;

/// The title's views at rest, degrees from top to bottom: on foot and in a vehicle.
const BASES: [f32; 2] = [50.0, 46.0];
/// At and below this the title is zoomed in.
const ZOOM: f32 = 20.0;
const WIDEST: f32 = 130.0;
/// The time constant of the change from one view's factor to the other's.
const EASE_SECONDS: f32 = 0.15;

/// The degrees from side to side of a 16:9 picture picked for each view, `f32` bits; 0 the title's.
static CHOSEN: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// The same for both (`third_person_fov`, Tequila's row), where a view has none of its own.
static BOTH: AtomicU32 = AtomicU32::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);

/// A view of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Vista {
    NoChao = 0,
    NoVeiculo = 1,
    /// Through the character's eyes: not ours, but no cut either.
    PelosOlhos = 2,
}

/// The option's value; none: that of both views, or the title's.
pub(crate) fn poe(no_veiculo: bool, degrees: Option<f32>) {
    CHOSEN[usize::from(no_veiculo)].store(bits(degrees), Ordering::Release);
}

/// The value of both views; none: the title's.
pub(crate) fn poe_os_dois(degrees: Option<f32>) {
    BOTH.store(bits(degrees), Ordering::Release);
}

fn bits(degrees: Option<f32>) -> u32 {
    degrees.filter(|d| (60.0..=120.0).contains(d)).map_or(0, f32::to_bits)
}

fn chosen(view: Vista) -> f32 {
    let own = CHOSEN.get(view as usize).map(|c| c.load(Ordering::Acquire));
    own.map_or(0.0, |own| f32::from_bits(if own == 0 { BOTH.load(Ordering::Acquire) } else { own }))
}

/// The factor on the tangent of the half angle that makes the `base` view `horizontal` degrees wide at 16:9; at least 1.
fn factor_of(horizontal: f32, base: f32) -> f32 {
    if horizontal <= 0.0 {
        return 1.0;
    }
    let wanted = (horizontal.to_radians() / 2.0).tan() * 9.0 / 16.0;
    (wanted / (base.to_radians() / 2.0).tan()).max(1.0)
}

/// The title's angle widened by `factor`, in full from `base` up.
fn widened(angle: f32, base: f32, factor: f32) -> f32 {
    if factor <= 1.0 || !(1.0..WIDEST).contains(&angle) {
        return angle;
    }
    let weight = ((angle - ZOOM) / (base - ZOOM)).clamp(0.0, 1.0);
    if weight == 0.0 {
        return angle;
    }
    let factor = 1.0 + (factor - 1.0) * weight;
    (2.0 * ((angle.to_radians() / 2.0).tan() * factor).atan()).to_degrees().min(WIDEST)
}

struct Eased {
    /// The view of play last seen, held while a menu or pause is up.
    view: Option<Vista>,
    factor: f32,
    at: Option<Instant>,
}

impl Eased {
    /// The factor for this tick: eased from one view to another, at once into and out of a camera that is not of play (a cut).
    fn step(&mut self, view: Option<Vista>, wanted: f32, seconds: f32) -> f32 {
        let cut = self.view.is_none() || view.is_none();
        self.view = view;
        self.factor += (wanted - self.factor) * if cut { 1.0 } else { 1.0 - (-seconds / EASE_SECONDS).exp() };
        if (self.factor - wanted).abs() < 0.001 {
            self.factor = wanted;
        }
        self.factor
    }
}

static EASED: Mutex<Eased> = Mutex::new(Eased { view: None, factor: 1.0, at: None });

/// A word of the title's data.
///
/// # Safety
/// `at` lies in the mapped image, or is of an object of the title's.
unsafe fn word(at: usize) -> usize {
    // SAFETY: by contract.
    unsafe { (at as *const usize).read_unaligned() }
}

/// Whether the player's character is in a vehicle, by the game's own word.
///
/// # Safety
/// `base` is where this build's image is mapped.
pub(crate) unsafe fn no_veiculo(base: usize) -> bool {
    // SAFETY: by contract: the word lies in the title's data.
    unsafe { word(base + VEHICLE) != 0 }
}

fn is_pointer(p: usize) -> bool {
    p >= 0x1_0000 && p >> 47 == 0 && p & 3 == 0
}

/// Whether a camera director other than the one of play draws.
///
/// # Safety
/// `base` is the title's image (or a test's words where its directors' would be).
unsafe fn cinematic(base: usize) -> bool {
    // SAFETY: by contract; a director is looked at before it is read through.
    unsafe {
        let (dominant, gameplay) = (word(base + DOMINANT), word(base + GAMEPLAY));
        let draws = |director: usize| {
            is_pointer(director)
                && (director == dominant || ((director + DIRECTOR_PAUSED) as *const u8).read() == 0 && ((director + DIRECTOR_STATE) as *const u32).read_unaligned() < 3)
        };
        CINEMATIC.iter().any(|&at| draws(word(base + at))) || is_pointer(dominant) && is_pointer(gameplay) && dominant != gameplay
    }
}

/// The view the title draws now; none for a cutscene or a cinematic camera, or before there was a tick in play.
fn view_now(held: Option<Vista>) -> Option<Vista> {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: only set once the call in this image was the one that is known: its words lie in the title's data.
    unsafe {
        if base == 0 || word(base + PED) == 0 || tequila_input::paused() {
            return held;
        }
        if cinematic(base) {
            return None;
        }
        Some(if crate::engine::first_person::viewing() {
            Vista::PelosOlhos
        } else if word(base + VEHICLE) != 0 {
            Vista::NoVeiculo
        } else {
            Vista::NoChao
        })
    }
}

fn adjusted(angle: f32) -> f32 {
    let mut eased = EASED.lock().unwrap_or_else(PoisonError::into_inner);
    let view = view_now(eased.view);
    let base = view.and_then(|v| BASES.get(v as usize)).copied().unwrap_or(BASES[0]);
    let wanted = view.map_or(1.0, |v| factor_of(chosen(v), base));
    let now = Instant::now();
    let seconds = eased.at.replace(now).map_or(0.0, |was| now.duration_since(was).as_secs_f32());
    let factor = eased.step(view, wanted, seconds);
    // (Into first person at once: its angle is another's.)
    if view == Some(Vista::PelosOlhos) { angle } else { widened(angle, base, factor) }
}

/// Before the viewport is made: the camera frame's angle widened.
unsafe extern "C" fn making_viewport(regs: *mut Regs) {
    if CHOSEN.iter().chain([&BOTH]).all(|c| c.load(Ordering::Acquire) == 0) {
        return;
    }
    // SAFETY: `callhook`'s saved registers.
    let frame = unsafe { (*regs).rdx } as usize;
    if frame == 0 {
        return;
    }
    let at = (frame + FRAME_ANGLE) as *mut f32;
    // SAFETY: the call's second argument, the title's local copy of the camera's frame.
    let angle = unsafe { at.read_unaligned() };
    if let Ok(made) = std::panic::catch_unwind(|| adjusted(angle))
        && made != angle
    {
        // SAFETY: as above.
        unsafe { at.write_unaligned(made) };
    }
}

/// At the start, before the engine runs. Another call there: the rows do nothing, and the log says so.
///
/// # Safety
/// `base` is where this build's image is mapped, and nothing of it runs yet.
pub(crate) unsafe fn instala(base: usize) {
    // SAFETY: by contract; `callhook` compares the call before it changes it.
    match unsafe { callhook::redirect_call(base + VIEWPORT_CALL, base + VIEWPORT_FROM_FRAME, making_viewport) } {
        Ok(()) => BASE.store(base, Ordering::Release),
        Err(e) => tracing::warn!("the field of view in third person stays the game's own: {e:#}"),
    }
}

/// (For the test against the game's program.)
#[cfg(test)]
pub(super) fn the_program_is_the_known_one(base: usize) {
    // SAFETY: the image was laid out for good, and this call lies in it.
    let code = unsafe { std::slice::from_raw_parts((base + VIEWPORT_CALL) as *const u8, 5) };
    assert!(callhook::is_call_to(code, VIEWPORT_CALL, VIEWPORT_FROM_FRAME), "{code:02x?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn horizontal(vertical: f32) -> f32 {
        (2.0 * ((vertical.to_radians() / 2.0).tan() * 16.0 / 9.0).atan()).to_degrees()
    }

    #[test]
    fn each_view_becomes_as_wide_as_the_row_says() {
        for base in BASES {
            for wanted in [85.0f32, 100.0, 120.0] {
                let made = widened(base, base, factor_of(wanted, base));
                assert!((horizontal(made) - wanted).abs() < 0.01, "{base} {wanted}: {made}");
            }
        }
    }

    #[test]
    fn the_titles_view_is_untouched_by_default_and_never_narrowed() {
        assert_eq!(widened(50.0, 50.0, factor_of(0.0, 50.0)), 50.0);
        assert_eq!(widened(50.0, 50.0, factor_of(60.0, 50.0)), 50.0);
    }

    #[test]
    fn a_zoomed_view_is_widened_less_and_a_scope_not_at_all() {
        let factor = factor_of(120.0, 50.0);
        assert_eq!((widened(ZOOM, 50.0, factor), widened(8.0, 50.0, factor)), (ZOOM, 8.0));
        let aiming = widened(35.0, 50.0, factor);
        assert!(aiming > 35.0 && aiming < widened(50.0, 50.0, factor), "{aiming}");
        assert!(widened(100.0, 50.0, factor) <= WIDEST);
    }

    #[test]
    fn the_factor_eases_between_views_and_cuts_to_a_cutscene() {
        let mut eased = Eased { view: None, factor: 1.0, at: None };
        assert_eq!(eased.step(Some(Vista::NoChao), 1.5, 0.0), 1.5);
        let next = eased.step(Some(Vista::NoVeiculo), 2.0, 0.016);
        assert!(next > 1.5 && next < 2.0, "{next}");
        assert_eq!(eased.step(None, 1.0, 0.016), 1.0);
    }

    #[test]
    fn only_the_director_of_play_is_play() {
        let mut words = vec![0usize; (GAMEPLAY - CINEMATIC[0]) / 8 + 1];
        let base = (words.as_ptr() as usize).wrapping_sub(CINEMATIC[0]);
        let mut director = vec![0u64; 0x300 / 8];
        director[DIRECTOR_STATE / 8] = 3;
        let (play, film) = (vec![0u64; 0x300 / 8], director);
        let at = |rva: usize| (rva - CINEMATIC[0]) / 8;
        // SAFETY: the words above, where the directors' would be from that base; each director is as large as is read.
        let seen = || unsafe { cinematic(base) };
        assert!(!seen());
        words[at(GAMEPLAY)] = play.as_ptr() as usize;
        words[at(DOMINANT)] = play.as_ptr() as usize;
        words[at(CINEMATIC[0])] = film.as_ptr() as usize;
        assert!(!std::hint::black_box(&words).is_empty() && !seen(), "a cinematic director that does not draw");
        words[at(DOMINANT)] = film.as_ptr() as usize;
        assert!(!std::hint::black_box(&words).is_empty() && seen());
        words[at(CINEMATIC[0])] = 0;
        assert!(!std::hint::black_box(&words).is_empty() && seen(), "any other than the one of play");
    }

    #[test]
    fn the_call_is_the_one_that_is_known_and_only_that() {
        assert!(callhook::is_call_to(&[0xE8, 0xE5, 0x05, 0xE5, 0xFB], VIEWPORT_CALL, VIEWPORT_FROM_FRAME));
        assert!(!callhook::is_call_to(&[0xE8, 0xE5, 0x05, 0xE5, 0xFA], VIEWPORT_CALL, VIEWPORT_FROM_FRAME));
    }

    #[test]
    fn a_row_out_of_range_is_the_games_own() {
        poe(true, Some(300.0));
        assert_eq!(chosen(Vista::NoVeiculo), 0.0);
        poe(true, Some(100.0));
        assert_eq!((chosen(Vista::NoVeiculo), chosen(Vista::NoChao), chosen(Vista::PelosOlhos)), (100.0, 0.0, 0.0));
        // The row of both counts where a view has none of its own.
        poe_os_dois(Some(90.0));
        assert_eq!((chosen(Vista::NoVeiculo), chosen(Vista::NoChao), chosen(Vista::PelosOlhos)), (100.0, 90.0, 0.0));
        poe_os_dois(None);
        poe(true, None);
        assert_eq!(chosen(Vista::NoVeiculo), 0.0);
    }
}
