//! Master bisect switches (`TEQUILA_FPS_ALL`, `TEQUILA_FPS_TIER2`) and
//! per-lever evaluation for Tequila-FPS optimizations.
//!
//! Precedence (highest to lowest):
//! 1. `TEQUILA_FPS_ALL` explicitly OFF (`0`/`off`/`false`/`no`, case-insensitive,
//!    trimmed) forces every gated FPS lever OFF unconditionally. Soundness fixes
//!    and benchmark harness variables (`LARP_BENCH_*`, `LARP_FRAME_TIMES_CSV`)
//!    are never gated here.
//! 2. Individual variable explicitly set (non-empty trimmed): off-words return
//!    `false`, on-words (`1`/`on`/`true`/`yes`) return `true`, and unrecognized
//!    non-empty values fall back to `default_on`. Overrides `TEQUILA_FPS_TIER2`,
//!    never `TEQUILA_FPS_ALL=0`.
//! 3. For [`Tier::Tier2`], `TEQUILA_FPS_TIER2` explicitly ON returns `true` and
//!    explicitly OFF returns `false`; unset falls back to `default_on`.
//! 4. Fallback to `default_on`. `TEQUILA_FPS_ALL=1` never force-enables opt-in
//!    guards or Tier 2 levers.

use std::sync::OnceLock;

/// Hard bisect kill-switch environment variable.
pub const ENV_ALL: &str = "TEQUILA_FPS_ALL";

/// Opt-in master switch environment variable for Tier 2 (trade-off) levers.
pub const ENV_TIER2: &str = "TEQUILA_FPS_TIER2";

/// Optimization tier for a Tequila-FPS toggle.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Tier {
    /// Strict zero-risk / byte-exact optimizations (default ON, except explicit opt-in guards).
    Tier0,
    /// Tuned heuristics with negligible risk (default ON).
    Tier1,
    /// Trade-off or environment-sensitive levers (default OFF; opt-in via individual var or `TEQUILA_FPS_TIER2=1`).
    Tier2,
}

fn parse_switch(raw: Option<&str>) -> Option<bool> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("0")
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("false")
        || trimmed.eq_ignore_ascii_case("no")
    {
        Some(false)
    } else if trimmed.eq_ignore_ascii_case("1")
        || trimmed.eq_ignore_ascii_case("on")
        || trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("yes")
    {
        Some(true)
    } else {
        None
    }
}

fn eval_with(
    all: Option<bool>,
    tier2: Option<bool>,
    var: Option<&str>,
    tier: Tier,
    default_on: bool,
) -> bool {
    // 1) TEQUILA_FPS_ALL explicit OFF disables unconditionally.
    if all == Some(false) {
        return false;
    }
    // 2) Individual var explicitly set (non-empty trimmed) overrides TEQUILA_FPS_TIER2.
    if let Some(raw) = var
        && !raw.trim().is_empty()
    {
        return parse_switch(Some(raw)).unwrap_or(default_on);
    }
    // 3) Tier 2 follows TEQUILA_FPS_TIER2 when explicitly set.
    if tier == Tier::Tier2
        && let Some(t2) = tier2
    {
        return t2;
    }
    // 4) Fallback to default_on.
    default_on
}

/// Pure precedence evaluator for unit testing and deterministic checks.
pub fn eval(
    all: Option<&str>,
    tier2: Option<&str>,
    var: Option<&str>,
    tier: Tier,
    default_on: bool,
) -> bool {
    eval_with(parse_switch(all), parse_switch(tier2), var, tier, default_on)
}

/// Cached parsed state of `TEQUILA_FPS_ALL` (`Some(false)` = explicit OFF,
/// `Some(true)` = explicit ON, `None` = unset/empty/unrecognized).
pub fn all_env() -> Option<bool> {
    static ALL: OnceLock<Option<bool>> = OnceLock::new();
    *ALL.get_or_init(|| parse_switch(std::env::var(ENV_ALL).ok().as_deref()))
}

/// Whether `TEQUILA_FPS_ALL` is explicitly set to an off-word (`0`/`off`/`false`/`no`).
pub fn all_disabled() -> bool {
    all_env() == Some(false)
}

/// Cached parsed state of `TEQUILA_FPS_TIER2` (`Some(true)` = explicit ON,
/// `Some(false)` = explicit OFF, `None` = unset/empty/unrecognized).
pub fn tier2_env() -> Option<bool> {
    static TIER2: OnceLock<Option<bool>> = OnceLock::new();
    *TIER2.get_or_init(|| parse_switch(std::env::var(ENV_TIER2).ok().as_deref()))
}

/// Evaluates whether a Tequila-FPS toggle `var` in `tier` with default `default_on`
/// is enabled under the current process environment.
pub fn enabled(var: &str, tier: Tier, default_on: bool) -> bool {
    eval_with(
        all_env(),
        tier2_env(),
        std::env::var(var).ok().as_deref(),
        tier,
        default_on,
    )
}

#[cfg(test)]
mod tests {
    use super::{Tier, eval};

    const OFF_WORDS: &[&str] = &[
        "0", " 0 ", "0\r\n", "off", "OFF", "Off", " off ", "false", "FALSE", "False", "no", "NO",
        " No ",
    ];
    const ON_WORDS: &[&str] = &[
        "1", " 1 ", "1\r\n", "on", "ON", "On", " on ", "true", "TRUE", "True", "yes", "YES",
        " Yes ",
    ];
    const TIERS: &[Tier] = &[Tier::Tier0, Tier::Tier1, Tier::Tier2];

    #[test]
    fn all_off_unconditionally_disables_every_combination() {
        for &off in OFF_WORDS {
            for &tier in TIERS {
                for default_on in [false, true] {
                    for tier2 in [None, Some("0"), Some("1"), Some("on"), Some("off"), Some("")] {
                        for var in [
                            None,
                            Some(""),
                            Some("1"),
                            Some("on"),
                            Some("true"),
                            Some("yes"),
                            Some("0"),
                            Some("garbage"),
                        ] {
                            assert!(
                                !eval(Some(off), tier2, var, tier, default_on),
                                "TEQUILA_FPS_ALL={off:?} must disable tier={tier:?} default_on={default_on} tier2={tier2:?} var={var:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn all_on_or_unset_never_force_enables_opt_in_or_tier2() {
        for all in [None, Some(""), Some("   "), Some("1"), Some("on"), Some("true"), Some("yes"), Some("garbage")] {
            // Opt-in Tier0 guard (like LARP_DXCACHE_GUARD): stays false unless individual var is ON.
            assert!(!eval(all, None, None, Tier::Tier0, false), "all={all:?}");
            assert!(!eval(all, Some("1"), None, Tier::Tier0, false), "all={all:?} tier2=1");
            assert!(eval(all, None, Some("1"), Tier::Tier0, false), "all={all:?} var=1");

            // Default-ON Tier0 / Tier1: stays true unless individual var is OFF.
            assert!(eval(all, None, None, Tier::Tier0, true), "all={all:?}");
            assert!(eval(all, Some("0"), None, Tier::Tier0, true), "all={all:?} tier2=0");
            assert!(eval(all, None, None, Tier::Tier1, true), "all={all:?}");
            assert!(eval(all, Some("0"), None, Tier::Tier1, true), "all={all:?} tier2=0");

            // Default-OFF Tier2: stays false unless TEQUILA_FPS_TIER2=1 or individual var=1.
            assert!(!eval(all, None, None, Tier::Tier2, false), "all={all:?}");
            assert!(eval(all, Some("1"), None, Tier::Tier2, false), "all={all:?} tier2=1");
        }
    }

    #[test]
    fn individual_var_words_and_whitespace_across_all_tiers() {
        for &tier in TIERS {
            for default_on in [false, true] {
                for &on in ON_WORDS {
                    assert!(
                        eval(None, Some("0"), Some(on), tier, default_on),
                        "var={on:?} must enable tier={tier:?} default_on={default_on} even with tier2=0"
                    );
                }
                for &off in OFF_WORDS {
                    assert!(
                        !eval(None, Some("1"), Some(off), tier, default_on),
                        "var={off:?} must disable tier={tier:?} default_on={default_on} even with tier2=1"
                    );
                }
            }
        }
    }

    #[test]
    fn individual_var_unrecognized_falls_back_to_default_on() {
        for garbage in ["2", "auto", "enabled", "disabled", "maybe", "\"1\"", "\"0\""] {
            for &tier in TIERS {
                assert!(
                    eval(None, Some("0"), Some(garbage), tier, true),
                    "unrecognized var={garbage:?} should fall back to default_on=true for {tier:?}"
                );
                assert!(
                    !eval(None, Some("1"), Some(garbage), tier, false),
                    "unrecognized var={garbage:?} should fall back to default_on=false for {tier:?}"
                );
            }
        }
    }

    #[test]
    fn empty_or_whitespace_individual_var_treated_as_unset() {
        for empty in [None, Some(""), Some(" "), Some("\t\r\n")] {
            assert!(eval(None, None, empty, Tier::Tier0, true));
            assert!(!eval(None, None, empty, Tier::Tier0, false));
            assert!(eval(None, None, empty, Tier::Tier1, true));
            assert!(!eval(None, None, empty, Tier::Tier2, false));
            assert!(eval(None, Some("1"), empty, Tier::Tier2, false));
            assert!(!eval(None, Some("0"), empty, Tier::Tier2, true));
        }
    }

    #[test]
    fn tier2_master_switch_affects_only_tier2_when_var_unset() {
        for &on in ON_WORDS {
            assert!(eval(None, Some(on), None, Tier::Tier2, false));
            assert!(eval(None, Some(on), None, Tier::Tier2, true));
            // Must NOT enable opt-in Tier0/Tier1.
            assert!(!eval(None, Some(on), None, Tier::Tier0, false));
            assert!(!eval(None, Some(on), None, Tier::Tier1, false));
        }
        for &off in OFF_WORDS {
            assert!(!eval(None, Some(off), None, Tier::Tier2, false));
            assert!(!eval(None, Some(off), None, Tier::Tier2, true));
            // Must NOT disable default-ON Tier0/Tier1.
            assert!(eval(None, Some(off), None, Tier::Tier0, true));
            assert!(eval(None, Some(off), None, Tier::Tier1, true));
        }
        // Unrecognized or empty TEQUILA_FPS_TIER2 falls back to default_on.
        for other in [None, Some(""), Some("   "), Some("2"), Some("auto")] {
            assert!(!eval(None, other, None, Tier::Tier2, false));
            assert!(eval(None, other, None, Tier::Tier2, true));
        }
    }

    #[test]
    fn individual_var_overrides_tier2_both_ways_but_not_all_off() {
        // Tier2 ON + var OFF -> OFF
        assert!(!eval(None, Some("1"), Some("0"), Tier::Tier2, false));
        assert!(!eval(Some("1"), Some("1"), Some("off"), Tier::Tier2, false));
        // Tier2 OFF + var ON -> ON
        assert!(eval(None, Some("0"), Some("1"), Tier::Tier2, false));
        assert!(eval(Some("1"), Some("off"), Some("yes"), Tier::Tier2, false));
        // ALL OFF + Tier2 ON + var ON -> OFF
        assert!(!eval(Some("0"), Some("1"), Some("1"), Tier::Tier2, false));
        assert!(!eval(Some("off"), Some("yes"), Some("true"), Tier::Tier2, true));
    }
}
