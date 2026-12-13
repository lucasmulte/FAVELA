//! The vehicle camera's auto-center, build 1.0.2.1 only: the row `vehicle_auto_center` of the F10
//! tab Mecânicas. On (the game's own): the follow camera swings back behind the vehicle by itself.
//! Auto: it waits while the camera is turned (the mouse, or the right stick) and swings back
//! [`AUTO_DELAY_US`] after the last turn. Off: while the player is in a vehicle it stays where it
//! was left.
//!
//! Ported from larpcity/larp `crates/larp-hle/src/vehicle.rs` (GPL-3.0): the auto-center bypass of
//! #134 (r32601366) and the `auto` mode of #153 (greedtv92, 1.5 s), from the Darner line
//! (`crates/darner-hle/src/mousehook.rs`, GPL-3.0, TrustNo1). The follow camera's call to its
//! auto-center update is redirected; when the update is to be held, the heading and pitch it
//! follows are kept before it runs and put back after, its springs at rest.
//!
//! FAVELA changes to the port:
//! - A row of the menu (and `settings.ini`, `LARP_VEHICLE_AUTO_CENTER`), not mouse and keyboard's
//!   `controls.ini`: it works with the pad too, and `auto` counts the right stick as a turn.
//! - On (the default) the hook returns at once: no read of the game's memory.
//! - The seat is `super::player`'s, mouse and keyboard on or off.

use std::cell::RefCell;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use larp_loader::callhook::{self, Regs};

use super::player::{self, Seat};
use super::{INSTALLED, NOT_TRIED, REFUSED};

/// The follow camera's call to its auto-center update (`0x1407c5ee1: call 0x140b69900`).
pub(crate) const AUTO_CENTER_CALL_SITE: usize = 0x007c_5ee1;
pub(crate) const AUTO_CENTER_UPDATE: usize = 0x00b6_9900;
/// In `auto`, the camera is held this long after the last turn, then the title swings it back.
const AUTO_DELAY_US: u64 = 1_500_000;

/// What the row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The game's own auto-center.
    On = 0,
    /// Held for [`AUTO_DELAY_US`] after the camera was turned.
    Auto = 1,
    /// Held while in a vehicle.
    Off = 2,
}

impl Mode {
    /// The mode of the option's value (`larp_game::settings::Mechanic::VehicleAutoCenter`):
    /// `None` (the default) and 0 on, 1 auto, 2 off.
    pub fn of_value(value: Option<f64>) -> Mode {
        match value {
            Some(v) if (v - 1.0).abs() < 1e-4 => Mode::Auto,
            Some(v) if (v - 2.0).abs() < 1e-4 => Mode::Off,
            _ => Mode::On,
        }
    }

    fn of_u8(v: u8) -> Mode {
        match v {
            1 => Mode::Auto,
            2 => Mode::Off,
            _ => Mode::On,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(Mode::On as u8);
static STATE: AtomicU8 = AtomicU8::new(NOT_TRIED);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static LAST_TURN_US: AtomicU64 = AtomicU64::new(0);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

thread_local! {
    /// Auto-center updates under way on this thread, held: `(real_ret, auto_center, heading, pitch)`.
    static CALLS: RefCell<Vec<(u64, u64, f32, f32)>> = const { RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    START.elapsed().as_micros() as u64 + 1
}

fn mode() -> Mode {
    Mode::of_u8(MODE.load(Ordering::Acquire))
}

/// Sets the row's mode (`super::set`).
pub fn set(mode: Mode) {
    MODE.store(mode as u8, Ordering::Release);
}

/// How the row stands, for the menus.
pub fn status() -> String {
    super::status_text(&STATE, mode() != Mode::On)
}

/// The row does nothing in this run (another build): said by the menus.
pub fn refuse(why: &str) {
    STATE.store(REFUSED, Ordering::Release);
    tracing::debug!(why, "vehicle camera auto-center: not installed");
}

/// The camera was turned now (the native mouse camera, `crate::mousehook`; the right stick,
/// `crate::modules::gameinput`): `auto` holds the camera from here.
pub fn note_camera_turned() {
    if MODE.load(Ordering::Relaxed) == Mode::Auto as u8 {
        LAST_TURN_US.store(now_us(), Ordering::Relaxed);
    }
}

/// Whether the auto-center is to be held, in `mode`, the camera last turned at `last_turn_us`
/// (0: never), at `now`.
fn held_at(mode: Mode, last_turn_us: u64, now: u64) -> bool {
    match mode {
        Mode::Off => true,
        Mode::On => false,
        Mode::Auto => last_turn_us != 0 && now.saturating_sub(last_turn_us) < AUTO_DELAY_US,
    }
}

/// Redirects the follow camera's call to its auto-center update (`super::install`, for build
/// 1.0.2.1).
///
/// # Safety
/// `base` is the mapped build 1.0.2.1 image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    let stub = match callhook::after_stub(returned) {
        Ok(stub) => stub,
        Err(e) => {
            STATE.store(REFUSED, Ordering::Release);
            tracing::warn!(error = %e, "vehicle camera auto-center: not hooked (after_stub failed)");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    // SAFETY: the caller's promise; `redirect_call` checks the 5 bytes are that call before it
    // writes anything.
    match unsafe { callhook::redirect_call(base + AUTO_CENTER_CALL_SITE, base + AUTO_CENTER_UPDATE, entered) } {
        Ok(()) => {
            STATE.store(INSTALLED, Ordering::Release);
            tracing::info!(mode = ?mode(), "vehicle camera auto-center: hook installed (F10 > Mecânicas)");
        }
        Err(e) => {
            STATE.store(REFUSED, Ordering::Release);
            tracing::warn!(error = %e, "vehicle camera auto-center: not hooked, the game's own stays");
        }
    }
}

/// Before the auto-center update (`rcx` the auto-center, `dl` a flag): when it is to be held, the
/// heading and pitch it follows now are kept and its return taken, so [`returned`] can put them
/// back.
unsafe extern "C" fn entered(regs: *mut Regs) {
    if MODE.load(Ordering::Relaxed) == Mode::On as u8 {
        return;
    }
    // SAFETY: `callhook`'s saved volatile registers and stack return slot.
    let regs = unsafe { &mut *regs };
    let Ok(Some((h, p))) = std::panic::catch_unwind(|| held_state(regs.rcx, regs.rdx)) else {
        return;
    };
    CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rcx, h, p)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn returned(_rax: u64, slot: *mut u64) {
    let Some((ret, ac, h, p)) = CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the after stub's return-address slot on the stack.
    unsafe { *slot = ret };
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `ac` was checked in `held_state` for this call.
        unsafe { hold(ac, h, p) };
    });
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The heading and pitch the auto-center at `ac` follows, when its update is to be held (flag 0,
/// the player in a vehicle).
fn held_state(ac: u64, flag: u64) -> Option<(f32, f32)> {
    if !held_at(mode(), LAST_TURN_US.load(Ordering::Relaxed), now_us())
        || (flag & 0xff) != 0
        || !ptr_ok(ac)
        || player::seat() == Seat::None
    {
        return None;
    }
    // SAFETY: `ac + 0xd8` and `ac + 0xe0` hold pointers to the current heading and pitch (the
    // auto-center's layout in 1.0.2.1), each checked.
    let (h, p) = unsafe {
        let h_ptr = ((ac + 0xd8) as *const u64).read_unaligned();
        let p_ptr = ((ac + 0xe0) as *const u64).read_unaligned();
        if !ptr_ok(h_ptr) || !ptr_ok(p_ptr) {
            return None;
        }
        ((h_ptr as *const f32).read_unaligned(), (p_ptr as *const f32).read_unaligned())
    };
    (h.is_finite() && p.is_finite()).then_some((h, p))
}

/// A damped spring (0x1c bytes) at rest at `val`.
///
/// # Safety
/// `spring` is one.
unsafe fn reset_spring(spring: *mut u8, val: f32) {
    // SAFETY: the caller's.
    unsafe {
        spring.cast::<f32>().write_unaligned(val);
        spring.add(0x04).cast::<f32>().write_unaligned(0.0);
        spring.add(0x10).cast::<f32>().write_unaligned(val);
        spring.add(0x18).cast::<f32>().write_unaligned(1.0);
    }
}

/// The auto-center's outputs held at `(h, p)`, its springs at rest.
///
/// # Safety
/// `ac` is the live auto-center whose update just returned.
unsafe fn hold(ac: u64, h: f32, p: f32) {
    let out = [h, p, 0.0f32, 0.0f32];
    // SAFETY: the caller's; the output pointer is checked before use.
    unsafe {
        let out_ptr = ((ac + 0xe8) as *const u64).read_unaligned();
        if ptr_ok(out_ptr) {
            (out_ptr as *mut [f32; 4]).write_unaligned(out);
        }
        let a = ac as *mut u8;
        a.add(0xf0).cast::<[f32; 4]>().write_unaligned(out);
        reset_spring(a.add(0x48), 0.0);
        reset_spring(a.add(0x64), 0.0);
        reset_spring(a.add(0x80), h);
        reset_spring(a.add(0x9c), p);
        a.add(0x178).cast::<f32>().write_unaligned(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_values_are_its_modes() {
        assert_eq!(Mode::of_value(None), Mode::On);
        assert_eq!(Mode::of_value(Some(0.0)), Mode::On);
        assert_eq!(Mode::of_value(Some(1.0)), Mode::Auto);
        assert_eq!(Mode::of_value(Some(2.0)), Mode::Off);
        for m in [Mode::On, Mode::Auto, Mode::Off] {
            assert_eq!(Mode::of_u8(m as u8), m);
        }
    }

    #[test]
    fn auto_holds_only_for_a_moment_after_a_turn() {
        assert!(!held_at(Mode::On, 1, 2));
        assert!(held_at(Mode::Off, 0, 10_000_000));
        assert!(!held_at(Mode::Auto, 0, 10_000_000), "never turned: the game's own");
        assert!(held_at(Mode::Auto, 1_000_000, 1_000_000 + AUTO_DELAY_US - 1));
        assert!(!held_at(Mode::Auto, 1_000_000, 1_000_000 + AUTO_DELAY_US));
    }

    #[test]
    fn the_springs_and_outputs_are_held_at_the_heading_and_pitch_kept() {
        let mut out = [9.0f32; 4];
        let mut ac = vec![0u8; 0x200];
        let base = ac.as_mut_ptr();
        // SAFETY: an arena of the auto-center's size; its output pointer at +0xe8.
        unsafe {
            base.add(0xe8).cast::<u64>().write_unaligned(out.as_mut_ptr() as u64);
            base.add(0x178).cast::<f32>().write_unaligned(5.0);
            hold(base as u64, 0.5, -0.25);
            assert_eq!(base.add(0xf0).cast::<[f32; 4]>().read_unaligned(), [0.5, -0.25, 0.0, 0.0]);
            assert_eq!(base.add(0x80).cast::<f32>().read_unaligned(), 0.5);
            assert_eq!(base.add(0x9c + 0x10).cast::<f32>().read_unaligned(), -0.25);
            assert_eq!(base.add(0x178).cast::<f32>().read_unaligned(), 0.0);
        }
        assert_eq!(out, [0.5, -0.25, 0.0, 0.0]);
    }

    #[test]
    fn the_call_redirected_is_the_one_in_the_players_1_0_2_1_image() {
        // Read in the player's own image (game_scarlett_master.exe, 12/12/2026) at title+0x7c5ee1.
        assert!(callhook::is_call_to(&[0xE8, 0x1A, 0x3A, 0x3A, 0x00], AUTO_CENTER_CALL_SITE, AUTO_CENTER_UPDATE));
        assert!(!callhook::is_call_to(&[0xE8, 0x1A, 0x3A, 0x3A, 0x01], AUTO_CENTER_CALL_SITE, AUTO_CENTER_UPDATE));
    }
}
