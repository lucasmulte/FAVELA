//! The HUD in the middle of a wide screen, build 1.0.2.1 only: the row `hud_placement` of the F10
//! tab Tela e FPS (`LARP_HUD_PLACEMENT`), `edges` (the game's own) by default.
//!
//! On an output wider than 16:9 (21:9, 32:9) the game lays its HUD at the edges of the screen, far
//! from the middle. With `center` the safe zone the game gives its interface is made narrower, so
//! the HUD stays inside the 16:9 in the middle; the player's own Safe Zone slider goes on working
//! inside it. The picture is not touched. On 16:9 and narrower outputs nothing is written.
//!
//! The two places of the game's code (`UISafeZoneBox::SetSafeZone`, title+0x22C2B50, and its floor
//! of 0.70) were found by outcome for VI-Ultrawide's `safezone_min_x`
//! (<https://github.com/outcome/VI-Ultrawide>, MIT, (c) 2026 PicaroDL), which lowers the slider's
//! floor so the player narrows it by hand. FAVELA: done for them here, and the slider kept.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use super::{INSTALLED, NOT_TRIED, REFUSED};

/// `UISafeZoneBox::SetSafeZone(this, x, y)`: the parts of the screen the interface takes.
pub(crate) const SET_SAFE_ZONE: usize = 0x022C_2B50;
/// Its first instructions (`push rsi; push rdi; push rbx; sub rsp, 0x20`).
const ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
/// What follows: x below 0.70 leaves the function with nothing done (`vucomiss xmm1, [0.70]; jb`).
const FLOOR_X: usize = 0x022C_2B57;
const FLOOR_X_BYTES: [u8; 14] = [0xC5, 0xF8, 0x2E, 0x0D, 0xA1, 0x76, 0xE9, 0x03, 0x0F, 0x82, 0xA0, 0x00, 0x00, 0x00];
/// The game's own floor, for both sides: asked of what the game gives, before it is narrowed.
const FLOOR: f32 = 0.70;

static WANTED: AtomicBool = AtomicBool::new(false);
static PLACED: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(NOT_TRIED);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// The part of the width the 16:9 in the middle takes (an `f32`'s bits).
static PART: AtomicU32 = AtomicU32::new(0x3F80_0000);

/// Sets the row (`super::set`); it reaches the game at the next start.
pub fn set(centre: bool) {
    WANTED.store(centre, Ordering::Release);
}

/// How the row stands, for the menus.
pub fn status() -> String {
    super::status_text(&STATE, PLACED.load(Ordering::Acquire))
}

/// The row does nothing in this run (another build): said by the menus.
pub fn refuse(why: &str) {
    STATE.store(REFUSED, Ordering::Release);
    tracing::debug!(why, "HUD placement: not hooked");
}

/// The part of the width of a `w` x `h` screen its 16:9 in the middle takes; `None` where the
/// screen is not wider than 16:9 (nothing to centre).
fn part_of((w, h): (u32, u32)) -> Option<f32> {
    if w == 0 || h == 0 {
        return None;
    }
    let part = (f64::from(h) * 16.0) / (f64::from(w) * 9.0);
    (part < 0.99).then_some(part as f32)
}

/// What the interface is given for the `x` the game asks; `None` where the game itself would do
/// nothing (a side below its floor, or no number).
fn narrowed(x: f32, y: f32, part: f32) -> Option<f32> {
    (x >= FLOOR && y >= FLOOR).then_some(x * part)
}

type SetSafeZone = extern "system" fn(usize, f32, f32) -> usize;

extern "system" fn set_safe_zone(this: usize, x: f32, y: f32) -> usize {
    let Some(x) = narrowed(x, y, f32::from_bits(PART.load(Ordering::Relaxed))) else { return 0 };
    // SAFETY: the function as it was, stored before the hook could be reached, with its own
    // arguments (the first an object of the title's, passed on as it came).
    let original: SetSafeZone = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original(this, x, y)
}

/// Compares the function's bytes and, with the row on `center` and an `output` wider than 16:9,
/// hooks it (`super::install`).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize, output: Option<(u32, u32)>) {
    // SAFETY: reads of the caller's mapped code, inside its `.text` (the build's places).
    let read = |rva: usize, n: usize| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) };
    if read(SET_SAFE_ZONE, ENTRY.len()) != ENTRY || read(FLOOR_X, FLOOR_X_BYTES.len()) != FLOOR_X_BYTES {
        refuse("the safe zone's code differs from build 1.0.2.1's");
        tracing::warn!("HUD placement: title+{SET_SAFE_ZONE:#x} is not build 1.0.2.1's: the option does nothing");
        return;
    }
    STATE.store(INSTALLED, Ordering::Release);
    if !WANTED.load(Ordering::Acquire) {
        return;
    }
    let Some(part) = output.and_then(part_of) else {
        tracing::info!(target: "larp_gpu::host", ?output, "HUD placement: center asked, the output is not wider than 16:9: the game's own");
        return;
    };
    PART.store(part.to_bits(), Ordering::Release);
    let open = [&FLOOR_X_BYTES[..8], &[0x90; 6][..]].concat();
    // SAFETY: the bytes compared above, no title code runs yet: the entry's four instructions are
    // whole, hold no relative operand and no branch enters them; the floor's `jb` becomes no-ops
    // of its length (the hook asks the same before it calls).
    let placed = unsafe {
        larp_loader::detour(base + SET_SAFE_ZONE, &ENTRY, &[], set_safe_zone as *const () as usize, &ORIGINAL)
            .and_then(|()| larp_loader::patch(base + FLOOR_X, &FLOOR_X_BYTES, &open))
    };
    match placed {
        Ok(()) => {
            PLACED.store(true, Ordering::Release);
            tracing::info!(target: "larp_gpu::host", ?output, part, "HUD placement: center, the interface kept in the 16:9 in the middle of the screen");
        }
        Err(e) => {
            // (The hook in and the floor kept: x under 0.70 would do nothing; as the game's own.)
            PART.store(1.0f32.to_bits(), Ordering::Release);
            STATE.store(REFUSED, Ordering::Release);
            tracing::warn!("HUD placement: not hooked: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_screen_wider_than_16_9_is_narrowed_and_to_its_16_9() {
        for size in [(3840, 2160), (2560, 1440), (1920, 1080), (1664, 936), (1600, 900), (1280, 720), (1920, 1200), (2160, 1440), (1440, 1080), (0, 1080), (1920, 0)] {
            assert_eq!(part_of(size), None, "{size:?}");
        }
        let near = |size, part: f32| assert!((part_of(size).unwrap() - part).abs() < 1e-3, "{size:?}");
        near((5120, 1440), 0.5);
        near((3840, 1080), 0.5);
        near((3440, 1440), 0.7442);
        near((5120, 2160), 0.75);
        // The width it leaves is the 16:9 one, whatever the wide size.
        for (w, h) in [(5120u32, 1440u32), (3840, 1080), (3440, 1440), (2560, 1080), (3840, 1600), (5120, 2160)] {
            assert!((w as f32 * part_of((w, h)).unwrap() - h as f32 * 16.0 / 9.0).abs() < 1.0, "{w}x{h}");
        }
    }

    #[test]
    fn the_players_slider_goes_on_working_and_the_games_floor_is_kept() {
        assert_eq!(narrowed(1.0, 1.0, 0.5), Some(0.5));
        assert_eq!(narrowed(0.93, 0.93, 0.5), Some(0.465));
        assert_eq!(narrowed(0.5, 1.0, 0.5), None);
        assert_eq!(narrowed(1.0, 0.5, 0.5), None);
        assert_eq!(narrowed(f32::NAN, 1.0, 0.5), None);
    }

    #[test]
    fn the_places_are_the_bytes_of_the_players_1_0_2_1_image() {
        // Read in the player's own image (game_scarlett_master.exe, 22/12/2026).
        assert_eq!(FLOOR_X, SET_SAFE_ZONE + ENTRY.len());
        let disp = i32::from_le_bytes(FLOOR_X_BYTES[4..8].try_into().unwrap());
        assert_eq!((FLOOR_X + 8).wrapping_add_signed(disp as isize), 0x0615_A200, "the game's 0.70");
        assert_eq!(FLOOR_X_BYTES[8..10], [0x0F, 0x82], "jb");
    }
}
