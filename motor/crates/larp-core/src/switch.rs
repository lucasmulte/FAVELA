// Portado de larpcity/larp 1e2ebf4 (GPL-3.0-or-later), autor original: Pavan Rikhi.
//! On/off switches read from the environment.
//!
//! The words: `1`, `on`, `true` and `yes` turn a switch on; `0`, `off`,
//! `false`, `no` and an empty value turn it off. Case is ignored, and so is
//! surrounding whitespace, which cmd keeps: `set LARP_X=0 && ...` stores
//! `"0 "`. Any other value turns the switch on, with a warning. A switch
//! whose unset value is its reader's default ([`asked`]) keeps that default
//! for an empty or any other value (the latter with a warning).

use std::ffi::OsStr;

/// Read the switch `name` from the environment: off when unset or an off
/// word, on for an on word, and on with a warning for any other value. Each
/// call reads the variable again and warns again, so a caller that needs a
/// fixed answer caches it.
pub fn on(name: &str) -> bool {
    value_on(name, std::env::var_os(name).as_deref())
}

/// Read a switch from a value already read, as [`on`] does; `name` is only
/// for the warning.
fn value_on(name: &str, value: Option<&OsStr>) -> bool {
    match said(value) {
        Said::Unset | Said::Off => false,
        Said::On => true,
        Said::Unknown(value) => {
            // FAVELA: larp-core has no `tracing` dependency here (a new edge
            // would change Cargo.lock); the log goes to stderr either way.
            eprintln!(" WARN larp_core::switch: {name}: {value:?} is not a switch word, read as on; use 1 or 0");
            true
        }
    }
}

/// Read a switch whose unset value has a default of the caller's (a
/// three-state switch): `Some(true)` for an on word, `Some(false)` for an
/// off word, `None` when unset or empty (a value blanked to clear it), and
/// `None` with a warning for any other value.
// Portado de larpcity/larp c092ebec (GPL-3.0-or-later), autor original: lysergia25.
pub fn asked(name: &str) -> Option<bool> {
    asked_in(name, std::env::var_os(name).as_deref())
}

/// Whether what the layer chooses by itself for this PC (its processor, its
/// card's maker and memory) is chosen: yes unless `LARP_PC_RULES` is an off
/// word (FAVELA, 22/12). Those choices are made for parts not at hand here,
/// so the player has one switch that undoes them all; a choice's own switch
/// still says more. What guards against a lost card does not go by it. Read
/// once.
pub fn pc_rules() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| asked("LARP_PC_RULES") != Some(false))
}

/// [`asked`] for a switch whose default is one of those choices: off, not
/// unset, where [`pc_rules`] is off.
pub fn asked_by_pc(name: &str) -> Option<bool> {
    under(asked(name), pc_rules())
}

fn under(asked: Option<bool>, rules: bool) -> Option<bool> {
    if rules { asked } else { asked.or(Some(false)) }
}

/// [`asked`] of a value already read; `name` is only for the warning.
pub fn asked_in(name: &str, value: Option<&OsStr>) -> Option<bool> {
    if value.is_some_and(|v| v.to_string_lossy().trim().is_empty()) {
        return None;
    }
    match said(value) {
        Said::Unset => None,
        Said::Off => Some(false),
        Said::On => Some(true),
        Said::Unknown(value) => {
            // FAVELA: stderr, as `value_on` (no `tracing` edge in larp-core).
            eprintln!(" WARN larp_core::switch: {name}: {value:?} is not a switch word, its default is kept; use 1 or 0");
            None
        }
    }
}

/// What a switch's raw value says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said<'a> {
    Unset,
    Off,
    On,
    Unknown(&'a OsStr),
}

/// Classify a switch's raw value (see the module docs).
fn said(value: Option<&OsStr>) -> Said<'_> {
    let Some(value) = value else {
        return Said::Unset;
    };
    match value.to_string_lossy().trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Said::On,
        "" | "0" | "off" | "false" | "no" => Said::Off,
        _ => Said::Unknown(value),
    }
}

#[cfg(test)]
mod tests {
    use super::{Said, asked_in, said, under, value_on};
    use std::ffi::OsStr;

    fn said_str(value: &str) -> Said<'_> {
        said(Some(OsStr::new(value)))
    }

    /// With the PC's rules off a switch left unset is off; one that was set
    /// says what it said.
    #[test]
    fn the_pcs_rules_off_leave_only_what_was_asked() {
        for asked in [None, Some(false), Some(true)] {
            assert_eq!(under(asked, true), asked);
            assert_eq!(under(asked, false), Some(asked == Some(true)));
        }
    }

    /// A three-state switch: the words, unset for the caller's default, and
    /// an unknown value left to that default too.
    #[test]
    fn asked_reads_three_states() {
        let asked = |v: Option<&str>| asked_in("LARP_TEST", v.map(OsStr::new));
        assert_eq!(asked(None), None);
        assert_eq!(asked(Some(" ON ")), Some(true));
        assert_eq!(asked(Some("yes")), Some(true));
        assert_eq!(asked(Some("0 ")), Some(false));
        assert_eq!(asked(Some("")), None);
        assert_eq!(asked(Some("  ")), None);
        assert_eq!(asked(Some("maybe")), None);
        for on in ["1", "on", "true", "yes"] {
            assert_eq!(asked(Some(on)), Some(true), "{on:?}");
        }
        for off in ["0", "off", "false", "no"] {
            assert_eq!(asked(Some(off)), Some(false), "{off:?}");
        }
    }

    #[test]
    fn unset_is_unset() {
        assert_eq!(said(None), Said::Unset);
    }

    #[test]
    fn off_words() {
        for value in [
            "0", "", "off", "OFF", "false", "No", " 0", "0 ", "0\r", " off ",
        ] {
            assert_eq!(
                said_str(value),
                Said::Off,
                "{value:?} should be an off word"
            );
        }
    }

    #[test]
    fn on_words() {
        for value in ["1", "on", "yes", "TRUE", " 1 "] {
            assert_eq!(said_str(value), Said::On, "{value:?} should be an on word");
        }
    }

    #[test]
    fn other_values_are_unknown() {
        for value in ["2", "00", "offline", "disabled", "\"0\""] {
            assert_eq!(
                said_str(value),
                Said::Unknown(OsStr::new(value)),
                "{value:?} should not be a switch word"
            );
        }
    }

    #[test]
    fn on_reads_unset_and_off_words_as_off_and_anything_else_as_on() {
        let on = |value: Option<&str>| value_on("LARP_TEST", value.map(OsStr::new));
        assert!(!on(None), "unset");
        assert!(!on(Some("0")), "\"0\", the documented off");
        assert!(!on(Some("")), "empty");
        assert!(on(Some("1")), "\"1\"");
        assert!(on(Some("garbage")), "an unknown word reads as on");
    }
}
