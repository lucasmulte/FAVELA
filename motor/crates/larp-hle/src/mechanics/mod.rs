//! FAVELA: the gameplay mechanics of the F10 tab Mecânicas (`larp_game::settings::Mechanic`),
//! beside the first-person view (`crate::firstperson`), which is there too.
//!
//! Each one is one of the layer's own options, off (the game's own) by default, with its line in
//! `settings.ini`, its environment variable (which wins over the file) and its texts in pt-BR and
//! English. Each is for game build 1.0.2.1 only: every place of the game's code it uses is compared
//! first, and on any difference nothing of it is installed and its row says so.
//!
//! - [`fov`]: the field of view of the four gameplay views (third and first person, on foot and in
//!   a vehicle). Ported from larpcity/larp `crates/larp-hle/src/fov.rs` (PsyX84, #3929, in main by
//!   #5804), with the per-view baselines of larpcity/larp issue #5886 (reqlay's branch
//!   `fix/fov-view-baselines`: fca69972 and 18a4949d by reqlay, cd484698 by stygia). GPL-3.0.
//! - [`autocenter`]: the vehicle camera's auto-center: on (the game's), auto, off. Ported from
//!   larpcity/larp `crates/larp-hle/src/vehicle.rs` (#134 and #153; its seat read and the bypass
//!   from Darner, GPL-3.0, TrustNo1). GPL-3.0.
//! - [`letterbox`]: no cinema bars. From skuza-oss/vodka #340 (weedude12, GPL-3.0); the place in the
//!   game's code was found by DriveLab (MIT).
//! - [`hud_centro`]: the HUD in the middle of a wide screen (its row is beside the resolution's,
//!   in Tela e FPS). The places in the game's code were found by outcome for VI-Ultrawide (MIT).
//!
//! What the mechanics read of the player (in play, the seat, getting in or out, a cutscene's
//! camera) is [`player`]'s, mouse and keyboard on or off.
//!
//! A new mechanic: its variant in `larp_game::settings::Mechanic` and its row in `SETTINGS` (the
//! tab takes it from there), then its [`set`], [`status`] and [`install`] here.

pub mod autocenter;
pub mod fov;
pub mod aimvignette;
pub mod hud_centro;
pub mod letterbox;
pub mod player;

use std::sync::atomic::{AtomicU8, Ordering};

use larp_game::settings::Mechanic;

/// The first 16 hex digits of build 1.0.2.1's BLAKE3 hash.
pub(crate) const BUILD_1_0_2_1: &str = "b99f876b74d4a77f";

/// Where a mechanic's hook stands (each module keeps its own).
pub(crate) const NOT_TRIED: u8 = 0;
pub(crate) const INSTALLED: u8 = 1;
pub(crate) const REFUSED: u8 = 2;

/// Whether `blake3_hex` is build 1.0.2.1's.
pub(crate) fn is_1_0_2_1(blake3_hex: &str) -> bool {
    blake3_hex.to_ascii_lowercase().starts_with(BUILD_1_0_2_1)
}

/// The text's key of a mechanic's state for the menus: refused (another build, or a byte off), or
/// `on` where the hook is in and the option asks for something.
pub(crate) fn status_key(state: u8, asked: bool) -> Option<&'static str> {
    match state {
        REFUSED => Some("status.mechanic_unsupported"),
        INSTALLED if asked => Some("status.mechanic_on"),
        _ => None,
    }
}

/// The text of [`status_key`], empty with nothing to say.
pub(crate) fn status_text(state: &AtomicU8, asked: bool) -> String {
    status_key(state.load(Ordering::Acquire), asked)
        .map(|key| larp_core::i18n::text(key).to_owned())
        .unwrap_or_default()
}

/// Sets a mechanic's option (`crate::settings`: the file at the start, the menus after); `None`
/// its default, the game's own.
pub fn set(mechanic: Mechanic, value: Option<f64>) {
    match mechanic {
        Mechanic::Fov(view) => fov::set(view, value.map(|v| v as f32)),
        Mechanic::VehicleAutoCenter => autocenter::set(autocenter::Mode::of_value(value)),
        Mechanic::NoLetterbox => letterbox::set(value == Some(1.0)),
        Mechanic::HudPlacement => hud_centro::set(value == Some(1.0)),
    }
}

/// How a mechanic's option stands, for the menus (empty with nothing to say).
pub fn status(mechanic: Mechanic) -> String {
    match mechanic {
        Mechanic::Fov(view) => fov::status(view),
        Mechanic::VehicleAutoCenter => autocenter::status(),
        Mechanic::NoLetterbox => letterbox::status(),
        Mechanic::HudPlacement => hud_centro::status(),
    }
}

/// Installs the mechanics in the image at `base` whose build is `blake3_hex`: after the settings
/// were read (the cinema bars' patch is made only with its option on at the start), before the
/// title runs. On another build nothing is written and the rows say so.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !is_1_0_2_1(blake3_hex) {
        fov::refuse("not build 1.0.2.1");
        autocenter::refuse("not build 1.0.2.1");
        letterbox::refuse("not build 1.0.2.1");
        hud_centro::refuse("not build 1.0.2.1");
        aimvignette::refuse("not build 1.0.2.1");
        tracing::warn!("mechanics: the game is not build 1.0.2.1: the FOV, auto-center and cinema bars options do nothing");
        return;
    }
    // SAFETY: the caller's image; the look function's bytes are compared first.
    if !unsafe { crate::mousehook::know_image(base) } {
        tracing::warn!("mechanics: the player's reads differ from build 1.0.2.1: the seat is not known (FOV in a vehicle, auto-center)");
    }
    // SAFETY: the caller's promise, for each; each compares its bytes before it writes.
    unsafe {
        fov::install(base);
        autocenter::install(base);
        letterbox::install(base);
        hud_centro::install(base, crate::settings::requested_resolution());
        aimvignette::install(base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_build_1_0_2_1_is_taken_and_the_rows_say_how_they_stand() {
        assert!(is_1_0_2_1("B99F876B74D4A77F03AF5F878223B27BD647B5C35A79D5DECD9F716504239E93"));
        assert!(!is_1_0_2_1("b99f876b74d4a770"));
        assert!(!is_1_0_2_1(""));
        assert_eq!(status_key(NOT_TRIED, true), None);
        assert_eq!(status_key(INSTALLED, false), None, "the game's own: nothing to say");
        assert_eq!(status_key(INSTALLED, true), Some("status.mechanic_on"));
        assert_eq!(status_key(REFUSED, false), Some("status.mechanic_unsupported"));
        for key in ["status.mechanic_on", "status.mechanic_unsupported"] {
            assert!(larp_core::i18n::lookup(key).is_some(), "{key}");
        }
    }
}
