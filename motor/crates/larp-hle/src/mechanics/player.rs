//! What the gameplay mechanics read of the player, build 1.0.2.1 only, mouse and keyboard on or
//! off: in play, the seat, getting into or out of a vehicle (`crate::mousehook`'s reads, opened to
//! the mechanics by `mousehook::know_image`), and whether a camera other than the gameplay one
//! renders (a cutscene, the cinematic camera).
//!
//! The camera directors' check is ported from larpcity/larp `crates/larp-hle/src/vehicle.rs`
//! (`is_cinematic_camera_active`, from #153 by greedtv92, GPL-3.0); the dominant and gameplay
//! directors are the ones of `larp_game::hooks::FirstPerson` for this build.

use std::sync::atomic::{AtomicBool, Ordering};

pub use crate::mousehook::VehicleSeat as Seat;

/// `camInterface`'s directors in build 1.0.2.1 (`.data`): the cinematic one
/// (`camCinematicDirector`), a second cinematic one, the dominant rendered one
/// (`camInterface::ms_DominantRenderedDirector`) and the gameplay one (`camGameplayDirector`).
const CAM_CINEMATIC_DIRECTOR: usize = 0x098c_1470;
const CAM_CINEMATIC_ALT_DIRECTOR: usize = 0x098c_1478;
const CAM_DOMINANT_DIRECTOR: usize = 0x098c_14e8;
const CAM_GAMEPLAY_DIRECTOR: usize = 0x099f_ece8;
/// `camBaseDirector::m_RenderState` (0 rendering, 1 blending in, 2 blending out, 3 not rendering)
/// and `m_Paused`.
const CAM_DIR_RENDER_STATE_OFF: u64 = 0x258;
const CAM_DIR_PAUSED_OFF: u64 = 0x25e;

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The game is in play: no front end, pause, map or modal screen, and a local player.
pub fn playing() -> bool {
    crate::mousehook::camera_in_play()
}

/// Where the local player sits: none on foot, out of play, or before the image is known.
pub fn seat() -> Seat {
    crate::mousehook::camera_seat()
}

/// Whether the local player is getting into or out of a vehicle.
pub fn changing_seat() -> bool {
    crate::mousehook::player_changing_seat()
}

/// # Safety
/// `dir` may be any value; it is read through only when it looks like a pointer.
unsafe fn director_rendering(dir: u64, dominant: u64) -> bool {
    if !ptr_ok(dir) {
        return false;
    }
    if dir == dominant {
        return true;
    }
    // SAFETY: a pointer-checked `camBaseDirector*` from `.data`.
    unsafe {
        let render_state = ((dir + CAM_DIR_RENDER_STATE_OFF) as *const u32).read_unaligned();
        let paused = ((dir + CAM_DIR_PAUSED_OFF) as *const u8).read();
        paused == 0 && render_state < 3
    }
}

/// Whether a camera director other than the gameplay one renders in the image at `base`, and
/// which, for the log.
///
/// # Safety
/// `base` is the build 1.0.2.1 image (or a test arena covering the four directors' words).
unsafe fn cinematic_in(base: usize) -> (bool, &'static str) {
    // SAFETY: the caller's image; each director is checked before it is read through.
    unsafe {
        let dominant = ((base + CAM_DOMINANT_DIRECTOR) as *const u64).read_unaligned();
        let gameplay = ((base + CAM_GAMEPLAY_DIRECTOR) as *const u64).read_unaligned();
        let cin_a = ((base + CAM_CINEMATIC_DIRECTOR) as *const u64).read_unaligned();
        let cin_b = ((base + CAM_CINEMATIC_ALT_DIRECTOR) as *const u64).read_unaligned();
        if director_rendering(cin_a, dominant) {
            (true, "cinematic")
        } else if director_rendering(cin_b, dominant) {
            (true, "cinematic (second)")
        } else if ptr_ok(dominant) && ptr_ok(gameplay) && dominant != gameplay {
            (true, "not the gameplay one")
        } else {
            (false, "gameplay")
        }
    }
}

/// Whether a cutscene's or the cinematic camera (any director but the gameplay one) renders;
/// `false` out of play or before the image is known.
pub fn cinematic_camera() -> bool {
    static LAST: AtomicBool = AtomicBool::new(false);
    let base = crate::mousehook::camera_image();
    let (active, director) = if base == 0 || !playing() {
        (false, "out of play")
    } else {
        // SAFETY: the image is set only once its build's bytes were seen; the words lie in `.data`.
        unsafe { cinematic_in(base) }
    };
    if LAST.swap(active, Ordering::Relaxed) != active {
        tracing::debug!(cinematic = active, director, "mechanics: the camera rendered changed");
    }
    active
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An arena for the four directors' words: a stand-in `base` puts the lowest of them at its
    /// first word.
    struct Arena {
        words: Vec<u64>,
    }

    impl Arena {
        fn new() -> Arena {
            Arena { words: vec![0; (CAM_GAMEPLAY_DIRECTOR - CAM_CINEMATIC_DIRECTOR) / 8 + 1] }
        }
        fn base(&self) -> usize {
            (self.words.as_ptr() as usize).wrapping_sub(CAM_CINEMATIC_DIRECTOR)
        }
        fn put(&mut self, rva: usize, v: u64) {
            self.words[(rva - CAM_CINEMATIC_DIRECTOR) / 8] = v;
        }
    }

    #[test]
    fn only_the_gameplay_director_dominant_is_play() {
        let mut arena = Arena::new();
        let mut gameplay = vec![0u64; 0x300 / 8];
        let mut cinematic = vec![0u64; 0x300 / 8];
        let (g, c) = (gameplay.as_mut_ptr() as u64, cinematic.as_mut_ptr() as u64);
        // Nothing there: no director renders.
        // SAFETY: the arena covers the words.
        assert_eq!(unsafe { cinematic_in(arena.base()) }.0, false);
        arena.put(CAM_GAMEPLAY_DIRECTOR, g);
        arena.put(CAM_DOMINANT_DIRECTOR, g);
        // The cinematic director not rendering (state 3).
        cinematic[CAM_DIR_RENDER_STATE_OFF as usize / 8] = 3;
        arena.put(CAM_CINEMATIC_DIRECTOR, c);
        // SAFETY: as above, and both directors are arrays of 0x300 bytes.
        assert_eq!(unsafe { cinematic_in(arena.base()) }, (false, "gameplay"));
        // It blends in: a cut.
        cinematic[CAM_DIR_RENDER_STATE_OFF as usize / 8] = 1;
        // SAFETY: as above.
        assert_eq!(unsafe { cinematic_in(arena.base()) }, (true, "cinematic"));
        // Another director dominant.
        cinematic[CAM_DIR_RENDER_STATE_OFF as usize / 8] = 3;
        arena.put(CAM_DOMINANT_DIRECTOR, c + 0x100);
        // SAFETY: as above.
        assert_eq!(unsafe { cinematic_in(arena.base()) }, (true, "not the gameplay one"));
        drop(gameplay);
    }
}
