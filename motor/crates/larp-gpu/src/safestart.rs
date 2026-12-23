//! FAVELA (22/12): a careful start after the card was lost twice in a row, on AMD's and Intel's
//! cards (`LARP_SAFE_START`).
//!
//! A run that ends because the host device was removed says so in a small file beside the game's
//! data. When two runs ended that way with none of ten minutes between them, the next one starts
//! with the ways of working that those drivers have had trouble with turned off ([`CAREFUL`]): the
//! picture is the same, only the work is handed to the card more plainly. Ten minutes ([`WELL`]) of
//! play with the card there end it: the start after that is the usual one, by itself.
//!
//! On NVIDIA's cards nothing is written, and what another card's runs wrote there does nothing:
//! `auto` (unset) is for AMD's and Intel's. `1` is every card's, `0` none's. A variable the player
//! set is never changed.
//!
//! The idea is VIctory Bogdy 2.7.0's (GPL-3.0-only), which starts in a safe way after two crashes;
//! written here from the idea alone, with our own switches.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Runs in a row that lost the card before a careful start.
const IN_A_ROW: u32 = 2;
/// How long a run goes on with the card there for the count to begin again.
const WELL: Duration = Duration::from_secs(600);

/// What a careful start sets, where the player has not: none of it changes the picture.
const CAREFUL: [(&str, &str); 2] = [
    // Every host queue a direct one, no asynchronous compute.
    ("LARP_ASYNC_COMPUTE", "0"),
    // The title's structure updates recorded where it asks for them.
    ("LARP_RT_BUILD_MERGE", "0"),
];

/// The file of the count, and when this run began.
static RUN: OnceLock<(PathBuf, Instant)> = OnceLock::new();
/// The count was begun again, or this run lost the card.
static SETTLED: AtomicBool = AtomicBool::new(false);

fn asked() -> Option<bool> {
    larp_core::switch::asked("LARP_SAFE_START")
}

/// Whether the card of `vendor` is counted, with the switch at `asked`.
fn counts(asked: Option<bool>, vendor: u32) -> bool {
    asked.unwrap_or(matches!(vendor, 0x1002 | 0x8086))
}

/// The runs in a row that lost the card, as the file says; none that can be read is 0.
fn lost_in_a_row(file: &Path) -> u32 {
    std::fs::read_to_string(file).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// What to set for a start after `lost` runs in a row that lost the card: not what `set` says the
/// player has.
fn careful(lost: u32, set: impl Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    if lost < IN_A_ROW {
        return Vec::new();
    }
    CAREFUL.into_iter().filter(|&(var, _)| !set(var)).collect()
}

/// The maker of the card the host device will be made on, before it is made; 0: not known.
fn first_card() -> u32 {
    crate::cardpick::first().map_or(0, |d| crate::cardpick::real_ids(&d).0)
}

/// The start of `larp run`, before its threads and before anything reads a switch: `file` holds
/// the count. Returns the variables set, for the log.
pub fn begin(file: PathBuf) -> Vec<(&'static str, &'static str)> {
    let lost = lost_in_a_row(&file);
    // (the card is asked for only where the file says so: another card, or `1`, may have written it)
    let picked = if lost >= IN_A_ROW && counts(asked(), first_card()) {
        careful(lost, |var| std::env::var_os(var).is_some())
    } else {
        Vec::new()
    };
    for &(var, value) in &picked {
        // SAFETY (edition 2024 wording): called once at the start of `larp run`, before the
        // title's threads and the host's workers exist.
        #[allow(unused_unsafe)]
        unsafe {
            std::env::set_var(var, value);
        }
    }
    let _ = RUN.set((file, Instant::now()));
    picked
}

/// The host device was removed.
pub(crate) fn lost() {
    SETTLED.store(true, Relaxed);
    let Some((file, _)) = RUN.get() else { return };
    if !counts(asked(), crate::vendor_profile::vendor()) {
        return;
    }
    let lost = lost_in_a_row(file).saturating_add(1);
    if std::fs::write(file, lost.to_string()).is_ok() {
        tracing::error!(
            lost,
            "the card was lost in {lost} run(s) in a row; from {IN_A_ROW} on, the next start is a careful one, until a run \
             of {} minutes (LARP_SAFE_START=0 turns this off)",
            WELL.as_secs() / 60
        );
    }
}

fn began_well() -> bool {
    RUN.get().is_some_and(|(_, at)| at.elapsed() >= WELL)
}

/// Once a second or so, with the card there: after [`WELL`] the count begins again.
pub(crate) fn alive() {
    if SETTLED.load(Relaxed) || !began_well() || SETTLED.swap(true, Relaxed) {
        return;
    }
    if let Some((file, _)) = RUN.get()
        && lost_in_a_row(file) != 0
        && std::fs::write(file, "0").is_ok()
    {
        tracing::info!("the card held for {} minutes: the next start is the usual one (LARP_SAFE_START)", WELL.as_secs() / 60);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_on_amd_and_intel_and_not_on_nvidia() {
        assert!(counts(None, 0x1002) && counts(None, 0x8086));
        assert!(!counts(None, 0x10DE), "the owner's card: no file is written");
        assert!(!counts(None, 0));
        assert!(counts(Some(true), 0x10DE) && !counts(Some(false), 0x1002));
    }

    #[test]
    fn careful_from_the_second_and_never_over_the_player() {
        assert!(careful(0, |_| false).is_empty() && careful(1, |_| false).is_empty());
        assert_eq!(careful(2, |_| false), CAREFUL);
        assert_eq!(careful(7, |_| false), CAREFUL);
        assert_eq!(careful(2, |var| var == "LARP_ASYNC_COMPUTE"), [("LARP_RT_BUILD_MERGE", "0")]);
    }

    #[test]
    fn a_file_that_says_nothing_is_no_loss() {
        let file = std::env::temp_dir().join(format!("favela-quedas-{}", std::process::id()));
        assert_eq!(lost_in_a_row(&file), 0);
        for (text, lost) in [("2", 2), (" 3\n", 3), ("", 0), ("x", 0), ("-1", 0)] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(lost_in_a_row(&file), lost, "{text:?}");
        }
        let _ = std::fs::remove_file(&file);
    }
}
