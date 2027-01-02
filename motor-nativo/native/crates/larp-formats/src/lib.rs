//! Platform-level data formats, shared by every Xbox Series title.
//!
//! Each module is pure (bytes in, bytes out, no I/O): [`texture`] (the
//! GPU's tiled texture layouts and copies to and from linear rows). Planned:
//! BCPack textures, audio codecs (XMA2, Opus), and the zlib streams used by
//! hardware decompression.

pub mod abc;
pub mod bcpack;
pub mod gfx;
pub mod texture;
pub mod xma;

/// Returns whether a parsed environment toggle value explicitly requests OFF
/// (`0`, `off`, `false`, or `no`, case-insensitive, trimmed).
pub fn is_fps_off(value: Option<&str>) -> bool {
    !larp_core::fps::eval(None, None, value, larp_core::fps::Tier::Tier0, true)
}

/// Returns whether the master `TEQUILA_FPS_ALL` kill switch is explicitly OFF
/// (cached per process).
pub fn fps_all_disabled() -> bool {
    larp_core::fps::all_disabled()
}

/// Evaluates a default-ON Tier-0 FPS environment toggle (`env_name`) under the
/// current process environment, delegating to [`larp_core::fps::enabled`].
pub fn fps_toggle_enabled(env_name: &str) -> bool {
    larp_core::fps::enabled(env_name, larp_core::fps::Tier::Tier0, true)
}

#[cfg(test)]
mod fps_tests {
    use super::is_fps_off;

    #[test]
    fn is_fps_off_recognizes_off_words_only() {
        for off in ["0", " 0 ", "0\r\n", "off", "OFF", "Off", "false", "FALSE", "False", "no", "NO", " No "] {
            assert!(is_fps_off(Some(off)), "expected off for {off:?}");
        }
        for not_off in [None, Some(""), Some("   "), Some("1"), Some("on"), Some("true"), Some("yes"), Some("2")] {
            assert!(!is_fps_off(not_off), "expected not-off for {not_off:?}");
        }
    }
}
