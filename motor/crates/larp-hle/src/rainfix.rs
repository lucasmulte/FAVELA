// Portado de skuza-oss/vodka e71f45a (0.9.0), `crates/larp-hle/src/settings.rs` (GPL-3.0-or-later).
//! The choice of the missing-rain fix (`LARP_RAIN_FIX`; the fix itself is
//! `apps/larp/src/rain.rs`): the menu writes only the choice here, the title's
//! weather thread reads it and alone writes the title's memory.
//!
//! Never in an online session ([`online`]), whatever was asked for: every
//! player there sees the server's weather.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

static CHOSEN: AtomicU8 = AtomicU8::new(0);
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static NETWORK_MOD: AtomicBool = AtomicBool::new(false);

/// The native mods that put the title in a session with other players: sixm's
/// two files and the co-op bridge.
const NETWORK_MODS: [&str; 3] = ["sixm_host.dll", "sixm.dll", "larp_coop.dll"];

fn is_network_mod(file: &str) -> bool {
    NETWORK_MODS.iter().any(|m| file.eq_ignore_ascii_case(m))
}

/// A native mod was loaded from `file` (its name): one of the network's, and
/// from now on this is an online session, however the title was started.
pub fn mod_loaded(file: &str) {
    if is_network_mod(file) && !NETWORK_MOD.swap(true, Ordering::Relaxed) {
        tracing::info!(target: "larp_gpu::host", "rain fix: {file} is loaded, an online session: off");
    }
}

/// Whether this is an online session: the launcher says so before the title
/// starts (`FAVELA_ONLINE`, [`crate::online::ativo`], as for the menu's Online
/// tab), or a network mod was loaded.
pub fn online() -> bool {
    static LAUNCHER: OnceLock<bool> = OnceLock::new();
    NETWORK_MOD.load(Ordering::Relaxed) || *LAUNCHER.get_or_init(crate::online::ativo)
}

/// Whether the fix acts: the menu's choice, else what it started with, and
/// never online.
pub fn acts(chosen: Option<bool>, started: bool, online: bool) -> bool {
    !online && chosen.unwrap_or(started)
}

/// What `LARP_RAIN_FIX` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Nothing of the fix is in the title.
    Off,
    /// In the title, off until the menu's choice turns it on.
    Live,
    /// In the title and on.
    On,
}

/// `LARP_RAIN_FIX`'s value read: unset, empty or an off word is off, `live`
/// is [`Asked::Live`], an on word is on. Anything else is off, not guessed:
/// the fix writes to the title's memory.
pub fn asked(value: Option<&str>) -> Asked {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => Asked::On,
        Some("live") => Asked::Live,
        _ => Asked::Off,
    }
}

/// The menu's choice; `None`: the one `LARP_RAIN_FIX` starts with.
pub fn chosen() -> Option<bool> {
    match CHOSEN.load(Ordering::Relaxed) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// The menu's choice, taken at the title's next weather update where the
/// hook is there ([`available`]). Made before the title starts, `Some(true)`
/// also puts the hook in.
pub fn choose(on: Option<bool>) {
    CHOSEN.store(on.map_or(0, |on| 1 + u8::from(on)), Ordering::Relaxed);
}

/// Whether the hook is in the title and this is no online session: a choice
/// then takes effect live, and else only from the next start, offline.
pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed) && !online()
}

/// Said once at start, after the hook went in.
pub fn set_available() {
    AVAILABLE.store(true, Ordering::Relaxed);
}

/// (For the tests: as before the hook.)
#[cfg(test)]
pub(crate) fn unset_available() {
    AVAILABLE.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked_for() {
        for off in [None, Some(""), Some(" 0 "), Some("off"), Some("False"), Some("no"), Some("2")] {
            assert_eq!(asked(off), Asked::Off, "{off:?}");
        }
        for on in ["1", " 1 ", "ON", "true", "yes"] {
            assert_eq!(asked(Some(on)), Asked::On, "{on}");
        }
        assert_eq!(asked(Some("Live ")), Asked::Live);
    }

    #[test]
    fn an_online_session_wins_over_every_choice() {
        for chosen in [None, Some(false), Some(true)] {
            for started in [false, true] {
                assert!(!acts(chosen, started, true), "{chosen:?} {started}");
                assert_eq!(acts(chosen, started, false), chosen.unwrap_or(started));
            }
        }
    }

    #[test]
    fn only_the_networks_mods_make_a_session() {
        for file in ["sixm_host.dll", "SIXM.DLL", "Larp_Coop.dll"] {
            assert!(is_network_mod(file), "{file}");
        }
        for file in ["ViceHook.dll", "sixm.txt", "my_sixm.dll", ""] {
            assert!(!is_network_mod(file), "{file}");
        }
    }

    #[test]
    fn a_choice_is_kept_and_let_go() {
        let _held = crate::settings::test_globals();
        choose(None);
        assert_eq!(chosen(), None);
        choose(Some(true));
        assert_eq!(chosen(), Some(true));
        choose(Some(false));
        assert_eq!(chosen(), Some(false));
        choose(None);
        assert_eq!(chosen(), None);
    }
}
