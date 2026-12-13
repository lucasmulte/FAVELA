//! The crowd's and the traffic's density (FAVELA 12/12/2026, for the
//! "Xbox 360" preset's weak PCs): the title's density getters
//! (`larp_game::hooks::Population`) return a float that a detour of
//! `apps/larp` multiplies on its way back, so fewer people and cars are
//! spawned and less of the processor goes to them in busy places.
//!
//! Port of `crates/larp-hle/src/population.rs` from larpcity/larp PR #2563
//! (ZerefDragnee1l, "add live crowd, traffic, and draw distance sliders",
//! GPL-3.0; shipped by skuza-oss/vodka 225e47f8). FAVELA changes to the port:
//! - At 100% (the default, the title's own) nothing is placed in the title's
//!   code: a group (the crowd's three getters, the traffic's two) is detoured
//!   at the start only when its option is something else then
//!   ([`wanted_at_start`]); a change from 100% while it runs waits for the
//!   next start ([`status`] says so). Detoured, a change acts at once.
//! - The detours are plain functions of `apps/larp` reading [`crowd_factor`],
//!   [`crowd_cap_factor`] and [`traffic_factor`], not naked stubs: every
//!   getter takes no argument and its callers follow the platform's calling
//!   convention (read in the player's 1.0.2.1 image, 12/12/2026), and a plain
//!   function keeps its unwind data.
//! - The draw distance scale of the PR is not ported: `lod_scale`,
//!   `grass_lod` and `small_cull_threshold` are options already.
//!
//! As upstream: a group with any detour missing stays at 1 (the title's
//! own), and the people's desired part of their pool is never raised above 1.
//! What each getter weighs in the title's spawning was not measured here.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

/// The most a density may be (the options' 150%).
pub const MOST: f32 = 1.5;

/// A group's state in this run.
const NOT_PLACED: u8 = 0;
const PLACED: u8 = 1;
const REFUSED: u8 = 2;

/// The two groups of getters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// The people: their desired part of the pool, ambient and scenario density.
    Crowd,
    /// The cars: on the road and parked.
    Traffic,
}

struct State {
    /// The density asked for, an `f32`'s bits (1: the title's own).
    asked: AtomicU32,
    /// [`NOT_PLACED`], [`PLACED`] or [`REFUSED`].
    placed: AtomicU8,
}

impl State {
    const fn new() -> State {
        State { asked: AtomicU32::new(0x3F80_0000), placed: AtomicU8::new(NOT_PLACED) }
    }

    fn asked(&self) -> f32 {
        f32::from_bits(self.asked.load(Ordering::Relaxed))
    }

    fn factor(&self) -> f32 {
        if self.placed.load(Ordering::Relaxed) == PLACED { self.asked() } else { 1.0 }
    }
}

static CROWD: State = State::new();
static TRAFFIC: State = State::new();

fn state(group: Group) -> &'static State {
    match group {
        Group::Crowd => &CROWD,
        Group::Traffic => &TRAFFIC,
    }
}

/// A density as it is kept: 0 to [`MOST`]; `None` (the option's default) and
/// what is no finite number are 1, the title's own.
pub fn clamp(value: Option<f64>) -> f32 {
    match value {
        Some(v) if v.is_finite() => (v as f32).clamp(0.0, MOST),
        _ => 1.0,
    }
}

/// The settings: the density asked for `group` (`None`: the default, 100%).
pub fn set(group: Group, value: Option<f64>) {
    state(group).asked.store(clamp(value).to_bits(), Ordering::Relaxed);
}

/// The density asked for `group` (1 the title's own).
pub fn asked(group: Group) -> f32 {
    state(group).asked()
}

/// Whether `group`'s getters are to be detoured at the start: its density
/// is not the title's own (after the settings were read).
pub fn wanted_at_start(group: Group) -> bool {
    asked(group) != 1.0
}

/// `apps/larp`: how placing `group`'s detours went (`true`: every one of
/// them; `false`: one or more refused, or none for this build). Said in the
/// log.
pub fn mark(group: Group, placed: bool) {
    state(group).placed.store(if placed { PLACED } else { REFUSED }, Ordering::Relaxed);
    let asked = asked(group);
    if placed {
        tracing::info!(target: "larp_gpu::host", ?group, asked, "population: density getters detoured, {:.0}% of the game's", asked * 100.0);
    } else {
        tracing::warn!(target: "larp_gpu::host", ?group, "population: not available for this game build: the game's own density");
    }
}

/// What the people's density getters are multiplied by (the detours): the
/// density asked, while the crowd's group is placed; else 1.
#[inline]
pub fn crowd_factor() -> f32 {
    CROWD.factor()
}

/// What the people's desired part of their pool is multiplied by: as
/// [`crowd_factor`], but never above 1 (the pool is not made larger).
#[inline]
pub fn crowd_cap_factor() -> f32 {
    CROWD.factor().min(1.0)
}

/// What the vehicles' density getters are multiplied by.
#[inline]
pub fn traffic_factor() -> f32 {
    TRAFFIC.factor()
}

/// The text's key of `group`'s state for the menus, if there is one to say.
fn status_key(placed: u8, asked: f32) -> Option<&'static str> {
    match placed {
        REFUSED => Some("status.population_unsupported"),
        NOT_PLACED if asked != 1.0 => Some("status.population_next_start"),
        _ => None,
    }
}

/// `group`'s state for the menus: empty with nothing to say.
pub fn status(group: Group) -> String {
    let s = state(group);
    status_key(s.placed.load(Ordering::Relaxed), s.asked()).map_or_else(String::new, |key| larp_core::i18n::text(key).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_density_is_kept_from_0_to_150_percent_and_the_default_is_the_game_s() {
        assert_eq!(clamp(None), 1.0);
        assert_eq!(clamp(Some(-0.5)), 0.0);
        assert_eq!(clamp(Some(0.4)), 0.4);
        assert_eq!(clamp(Some(2.5)), MOST);
        assert_eq!(clamp(Some(f64::NAN)), 1.0);
        assert_eq!(clamp(Some(f64::INFINITY)), 1.0);
        // Every choice of the options is kept as it is.
        for c in larp_game::settings::DENSITY {
            assert_eq!(clamp(Some(c.value)), c.value as f32, "{}", c.text);
        }
    }

    #[test]
    fn a_group_not_placed_or_refused_multiplies_by_one_and_says_why() {
        let s = State::new();
        assert_eq!((s.factor(), status_key(NOT_PLACED, 1.0)), (1.0, None), "the default: nothing to say");
        s.asked.store(0.5f32.to_bits(), Ordering::Relaxed);
        assert_eq!(s.factor(), 1.0, "asked while it runs, not placed: the game's own");
        assert_eq!(status_key(NOT_PLACED, 0.5), Some("status.population_next_start"));
        s.placed.store(REFUSED, Ordering::Relaxed);
        assert_eq!(s.factor(), 1.0);
        assert_eq!(status_key(REFUSED, 0.5), Some("status.population_unsupported"));
        assert_eq!(status_key(REFUSED, 1.0), Some("status.population_unsupported"));
        s.placed.store(PLACED, Ordering::Relaxed);
        assert_eq!(s.factor(), 0.5, "placed: at once");
        assert_eq!(status_key(PLACED, 0.5), None);
        s.asked.store(1.0f32.to_bits(), Ordering::Relaxed);
        assert_eq!(s.factor(), 1.0, "back to 100% while placed: the game's own");
    }

    #[test]
    fn the_people_s_pool_is_never_asked_larger() {
        // (The statics: this test alone touches the crowd's.)
        set(Group::Crowd, Some(1.5));
        assert!(wanted_at_start(Group::Crowd));
        CROWD.placed.store(PLACED, Ordering::Relaxed);
        assert_eq!((crowd_factor(), crowd_cap_factor()), (1.5, 1.0));
        set(Group::Crowd, Some(0.25));
        assert_eq!((crowd_factor(), crowd_cap_factor()), (0.25, 0.25));
        set(Group::Crowd, None);
        assert!(!wanted_at_start(Group::Crowd));
        assert_eq!((crowd_factor(), crowd_cap_factor()), (1.0, 1.0));
        CROWD.placed.store(NOT_PLACED, Ordering::Relaxed);
    }
}
