//! FAVELA (20/12/2026, the owner's order): the steps under an option's value
//! (`larp_gpu::menu::Ladder`): which options go up and down a scale, how much
//! each of their choices is, and where the value stands.
//!
//! The steps are the option's own choices, put in order by how much each is
//! (a table may list them from the most to the least, or its default first):
//! more segments full is always more. Every option is said to be a ladder or
//! not ([`LADDERS`], [`NO_LADDER`], `MOD_*`): the tests fail for a new one
//! left out, and the menu draws nothing under it.

use larp_game::settings::{Choice, SETTINGS, Setting, Target};
use larp_gpu::menu::Ladder;

use super::{OwnOpt, Pick, Unit};
use crate::mods::{Choices, MODS};

/// How much a choice of an option is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Worth {
    /// Its number.
    Number,
    /// The higher its number the less it is (levels taken down).
    Less,
    /// Its number; zero is no step of the scale (automatic, the monitor's).
    ZeroIsNone,
    /// Its number; zero is no limit: the most.
    ZeroIsMost,
    /// Its number under this one; from it on, modes that are no step.
    Under(u32),
    /// The part its text says (`2/3`).
    Part,
    /// The pixels of a size.
    Pixels,
}

/// The options of the settings file that are a scale, besides those of the
/// title's four quality levels ([`by_quality`]).
const LADDERS: &[(&str, Worth)] = &[
    ("fps_counter", Worth::Number),
    ("overlay_opacity", Worth::Number),
    ("overlay_size", Worth::Number),
    ("prep_cpu_limit", Worth::Number),
    ("fov_third_on_foot", Worth::Number),
    ("fov_third_vehicle", Worth::Number),
    ("fov_first_on_foot", Worth::Number),
    ("fov_first_vehicle", Worth::Number),
    ("crowd_density", Worth::Number),
    ("traffic_density", Worth::Number),
    ("draw_scale", Worth::Number),
    ("resolution", Worth::Pixels),
    ("frame_rate", Worth::Number),
    ("upscaler_mode", Worth::Number),
    ("upscaler_sharpening", Worth::Number),
    ("exposure", Worth::Number),
    ("ambient_light", Worth::Number),
    ("hdr_max_nits", Worth::ZeroIsNone),
    ("hdr_paper_white", Worth::Number),
    ("frame_generation", Worth::Under(100)),
    ("frame_generation_target", Worth::ZeroIsNone),
    ("reflex", Worth::Number),
    ("anti_lag_max_fps", Worth::ZeroIsMost),
    ("texture_detail", Worth::Less),
    ("scaling_mode", Worth::Part),
    ("motion_blur_limit", Worth::Number),
    ("motion_blur_scale", Worth::Number),
    ("gamma", Worth::Number),
    ("sync_interval", Worth::Number),
    ("desired_fps", Worth::Number),
    ("graphics_quality_preset", Worth::Number),
    ("decoration_resolution_shift", Worth::Less),
    ("directional_screen_space_shadow_quality", Worth::Number),
    ("grass_lod", Worth::Number),
    ("lod_scale", Worth::Number),
    ("tex_lod_scale_global", Worth::Number),
    ("tex_lod_scale_mat_high", Worth::Number),
    ("tex_lod_scale_mat_med", Worth::Number),
    ("tex_lod_scale_mat_low", Worth::Number),
    ("tex_lod_scale_buildings", Worth::Number),
    ("tex_lod_scale_objects", Worth::Number),
    ("tex_lod_scale_hd", Worth::Number),
    ("tex_lod_scale_orphan_hd", Worth::Number),
    ("tex_lod_scale_lod", Worth::Number),
    ("tex_lod_scale_slod1", Worth::Number),
    ("tex_lod_scale_slod2", Worth::Number),
    ("tex_lod_scale_slod3", Worth::Number),
    ("tex_lod_scale_slod4", Worth::Number),
    ("small_cull_threshold", Worth::Number),
    ("max_tex_upgrades_per_frame", Worth::Number),
    ("lens_flares_screen_res_div_exponent", Worth::Less),
    ("sharpen_intensity", Worth::Number),
    ("ssro_sample_count", Worth::Number),
    ("vehicle_lod_bias", Worth::Number),
    ("vehicle_hd_count", Worth::Number),
    ("water_reflection_res_x", Worth::Number),
    ("water_reflection_res_y", Worth::Number),
    ("world_height_shadow_quality", Worth::Number),
    ("manual_mip_bias", Worth::Number),
];

/// The options of the file with more than off and on that are no scale:
/// names, places and modes. (`taa` too: above 0 it is on, and 1 and 2 are
/// two ways of it. `reflex_sleep_limit`: none, one limit, or by itself.)
#[cfg(test)]
const NO_LADDER: &[&str] = &[
    "language",
    "console",
    "host_rt",
    "overlay_position",
    "overlay_graph",
    "vehicle_auto_center",
    "hud_placement",
    "screen_shape",
    "upscaler",
    "display_mode",
    "frame_generator",
    "frame_generation_backend",
    "reflex_sleep_limit",
    "taa",
];

/// The menu's own options that are words and no scale, with more than off
/// and on (those in percents and times are scales: [`own`]).
#[cfg(test)]
const OWN_NO_LADDER: &[&str] = &[
    "mnk_walk",
    "prompts_style",
    "ds_audio_route",
    "ds_audio_content",
    "ds_lightbar",
    "ds_lightbar_color",
    "pad_look_curve",
    "pad_source",
    "mark_key",
    "audio_device",
    "audio_layout",
    "subtitle_reader",
    "subtitle_reader_voices",
    "subtitle_reader_what",
    "subtitle_reader_key",
];

/// The mods that pick a value of a scale, and those that pick one of a list.
const MOD_LADDERS: &[&str] = &[
    "wanted_level",
    "hour_pick",
    "game_speed",
    "vehicle_power",
    "player_size",
    "window_hold",
    "window_scale",
    "window_opacity",
    "wanted_cap",
    "health_recharge",
    "advance_hours",
    "traffic_density",
    "ped_density",
    "rain_level",
    "wind",
    "enemy_damage",
];
#[cfg(test)]
const MOD_NO_LADDER: &[&str] = &[
    "weather_pick",
    "save_place",
    "go_place",
    "engine",
    "vehicle_class",
    "spawn_model",
    "ped_class",
    "become",
    "spawn_ped",
    "swap_class",
    "swap_vehicle",
    "add_vehicle",
    "window_key",
    "window_side",
    "window_pad",
    "window_place",
];

/// Whether an option chooses among the title's four quality levels.
fn by_quality(def: &Setting) -> bool {
    def.choices.iter().map(|c| c.text).eq(["low", "medium", "high", "ultra"])
}

fn worth_of(def: &Setting) -> Option<Worth> {
    LADDERS.iter().find(|(key, _)| *key == def.key).map(|l| l.1).or_else(|| by_quality(def).then_some(Worth::Number))
}

/// How much `c` is; `None`: it is no step of the scale.
fn amount(worth: Worth, c: &Choice) -> Option<f64> {
    let v = c.value;
    match worth {
        Worth::Number => Some(v),
        Worth::Less => Some(-v),
        Worth::ZeroIsNone => (v != 0.0).then_some(v),
        Worth::ZeroIsMost => Some(if v == 0.0 { f64::INFINITY } else { v }),
        Worth::Under(most) => (v < f64::from(most)).then_some(v),
        Worth::Part => {
            let (a, b) = c.text.split_once('/')?;
            Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)
        }
        Worth::Pixels => {
            let (w, h) = larp_game::settings::size_of(v);
            Some(f64::from(w) * f64::from(h))
        }
    }
}

/// The number a text says (`0,75×`, `+25%`, `1 s`); `None`: it says none.
fn number_in(text: &str) -> Option<f64> {
    let n: String = text.chars().filter(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | '-')).collect();
    n.replace(',', ".").parse().ok()
}

/// The ladder of choices that are `amounts`, with the value at choice `at`
/// (`None`: not known, or none of them).
fn ladder(amounts: &[Option<f64>], at: Option<usize>, outlined: bool) -> Ladder {
    let mine = at.and_then(|at| amounts.get(at).copied().flatten());
    let below = |m: f64| amounts.iter().flatten().filter(|a| **a < m).count();
    Ladder { steps: amounts.iter().flatten().count(), at: mine.map(below), outlined }
}

/// The steps of the settings file's option `opt` with `shown` chosen: with
/// none, where the title's own value stands, if it is known and a choice.
pub(super) fn setting(opt: &super::super::Opt, shown: Pick) -> Option<Ladder> {
    let worth = worth_of(opt.def)?;
    let choices = opt.def.choices;
    let amounts: Vec<Option<f64>> = choices.iter().map(|c| amount(worth, c)).collect();
    Some(ladder(&amounts, standing(opt, shown), opt.env.is_none() && shown.is_none()))
}

/// The choice option `opt` stands on with `shown` chosen: the variable's
/// where one fixes it; with none, the layer's own or the title's, if it is
/// known and a choice.
pub(super) fn standing(opt: &super::super::Opt, shown: Pick) -> Option<usize> {
    let choices = opt.def.choices;
    let valued = |v: f64| choices.iter().position(|c| (c.value - v).abs() < 1e-4);
    match (&opt.env, shown) {
        (Some((_, v)), _) => valued(*v),
        (None, Some(i)) => Some(i),
        (None, None) => title_at(opt.def.target, choices).or_else(|| opt.title.and_then(valued)),
    }
}

/// The layer's own value of an option of its own, as a choice.
fn title_at(target: Target, choices: &[Choice]) -> Option<usize> {
    let ours = target.layer_default()?;
    let ours = ours.strip_suffix(" EV").unwrap_or(ours);
    choices.iter().position(|c| c.text.eq_ignore_ascii_case(ours))
}

/// The steps of one of the menu's own options with its word `at` shown (a
/// number of the player's own: the nearest one's).
pub(super) fn own(o: &OwnOpt, at: usize) -> Option<Ladder> {
    matches!(o.unit, Unit::Percent | Unit::Times).then(|| {
        let amounts: Vec<Option<f64>> = o.words.iter().map(|w| w.parse().ok()).collect();
        ladder(&amounts, Some(at), false)
    })
}

/// The steps of mod `i` with its choice `at` shown.
pub(super) fn of_mod(i: usize, at: usize) -> Option<Ladder> {
    let m = MODS.get(i).filter(|m| MOD_LADDERS.contains(&m.key))?;
    let amounts: Vec<Option<f64>> = match m.choices {
        Choices::Plain(texts) => texts.iter().map(|t| number_in(t)).collect(),
        Choices::Numbers(from, to) => (from..=to).map(|n| Some(f64::from(n))).collect(),
        _ => return None,
    };
    Some(ladder(&amounts, Some(at), false))
}

/// The steps of `n` things already in order, at `at` (past the last: none of them).
pub(super) fn plain(n: usize, at: usize) -> Ladder {
    Ladder { steps: n, at: (at < n).then_some(at), outlined: false }
}

#[cfg(test)]
mod tests {
    use super::super::OWN;
    use super::*;
    use crate::mods::Kind;

    fn opt(key: &str) -> super::super::super::Opt {
        let def = SETTINGS.iter().find(|d| d.key == key).unwrap_or_else(|| panic!("{key}"));
        super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None }
    }

    fn at(key: &str, text: &str) -> (usize, Option<usize>) {
        let o = opt(key);
        let i = o.def.choices.iter().position(|c| c.text == text).unwrap_or_else(|| panic!("{key} {text}"));
        let l = setting(&o, Some(i)).unwrap();
        assert!(!l.outlined);
        (l.steps, l.at)
    }

    /// A new option goes into [`LADDERS`] or [`NO_LADDER`] (the quality
    /// levels and off/on say it by themselves), once.
    #[test]
    fn every_option_is_said_to_be_a_ladder_or_not() {
        let off_on = |words: &[&str]| words == ["off", "on"];
        for def in SETTINGS {
            let words: Vec<&str> = def.choices.iter().map(|c| c.text).collect();
            let said = [LADDERS.iter().any(|l| l.0 == def.key), NO_LADDER.contains(&def.key), by_quality(def), off_on(&words)];
            assert_eq!(said.iter().filter(|s| **s).count(), 1, "settings option {}: put it in LADDERS or in NO_LADDER (grau.rs)", def.key);
        }
        for o in &OWN {
            let said = [matches!(o.unit, Unit::Percent | Unit::Times), OWN_NO_LADDER.contains(&o.key), off_on(o.words)];
            assert_eq!(said.iter().filter(|s| **s).count(), 1, "own option {}: OWN_NO_LADDER, or a unit (grau.rs)", o.key);
        }
        for m in MODS.iter().filter(|m| m.kind == Kind::Pick) {
            let said = [MOD_LADDERS.contains(&m.key), MOD_NO_LADDER.contains(&m.key)];
            assert_eq!(said.iter().filter(|s| **s).count(), 1, "mod {}: MOD_LADDERS or MOD_NO_LADDER (grau.rs)", m.key);
        }
        // (And none is said that is not there.)
        for key in LADDERS.iter().map(|l| l.0).chain(NO_LADDER.iter().copied()) {
            assert!(SETTINGS.iter().any(|d| d.key == key), "{key}");
        }
        for key in MOD_LADDERS.iter().chain(MOD_NO_LADDER) {
            assert!(crate::mods::index_of(key).is_some(), "{key}");
        }
    }

    /// No two choices are the same step, and every step is reached.
    #[test]
    fn each_choice_is_a_step_of_its_own() {
        let full = |name: &str, all: Vec<Option<Ladder>>| {
            let all: Vec<Ladder> = all.into_iter().map(|l| l.unwrap_or_else(|| panic!("{name}"))).collect();
            let mut places: Vec<usize> = all.iter().filter_map(|l| l.at).collect();
            places.sort_unstable();
            assert!(places.len() >= 3, "{name}: {places:?}");
            assert!(places.iter().copied().eq(0..all[0].steps), "{name}: {places:?}");
        };
        for def in SETTINGS.iter().filter(|d| worth_of(d).is_some()) {
            let o = opt(def.key);
            full(def.key, (0..def.choices.len()).map(|i| setting(&o, Some(i))).collect());
        }
        for o in OWN.iter().filter(|o| own(o, 0).is_some()) {
            full(o.key, (0..o.words.len()).map(|i| own(o, i)).collect());
        }
        for key in MOD_LADDERS {
            let i = crate::mods::index_of(key).unwrap();
            full(key, (0..crate::mods::choice_count(i, &[])).map(|c| of_mod(i, c)).collect());
        }
    }

    /// More is fuller, however the table lists its choices; what is no step has none.
    #[test]
    fn more_is_fuller() {
        assert_eq!(at("water_quality", "low"), (4, Some(0)));
        assert_eq!(at("water_quality", "ultra"), (4, Some(3)));
        assert_eq!(at("upscaler_mode", "native"), (8, Some(7)));
        assert_eq!(at("upscaler_mode", "ultra performance"), (8, Some(0)));
        assert_eq!(at("texture_detail", "full"), (3, Some(2)));
        assert_eq!(at("resolution", "3840x2160"), (24, Some(21)));
        assert_eq!(at("resolution", "1280x720"), (24, Some(0)));
        assert_eq!(at("scaling_mode", "1/1"), (11, Some(10)));
        assert_eq!(at("anti_lag_max_fps", "off"), (11, Some(10)));
        assert_eq!(at("frame_generation", "6x"), (6, Some(5)));
        assert_eq!(at("frame_generation", "dynamic"), (6, None));
        assert_eq!(at("hdr_max_nits", "auto"), (7, None));
        assert!(setting(&opt("upscaler"), Some(0)).is_none() && setting(&opt("taa"), Some(0)).is_none() && setting(&opt("hdr"), Some(0)).is_none());
        let of = |key: &str, c: usize| of_mod(crate::mods::index_of(key).unwrap(), c).map(|l| (l.steps, l.at));
        assert_eq!(of("window_scale", 0), Some((4, Some(1))));
        assert_eq!(of("game_speed", 0), Some((4, Some(3))));
        assert_eq!(of("wanted_cap", 0), Some((7, None)));
        assert_eq!(of("hour_pick", 23), Some((24, Some(23))));
        assert_eq!(of("weather_pick", 0), None);
    }

    /// "Default": the step the game uses, in outline, where it is known; else none.
    #[test]
    fn the_default_shows_the_games_own_step_or_none() {
        let mut o = opt("water_quality");
        assert_eq!(setting(&o, None), Some(Ladder { steps: 4, at: None, outlined: true }));
        o.title = Some(2.0);
        assert_eq!(setting(&o, None), Some(Ladder { steps: 4, at: Some(2), outlined: true }));
        o.title = Some(2.5);
        assert_eq!(setting(&o, None).unwrap().at, None);
        // (The layer's own defaults are known at once; the field of view's is the game's.)
        for (key, want) in [("upscaler_mode", Some(1)), ("exposure", Some(6)), ("crowd_density", Some(8)), ("fov_third_on_foot", None)] {
            assert_eq!(setting(&opt(key), None).unwrap(), Ladder { at: want, outlined: true, ..setting(&opt(key), Some(0)).unwrap() }, "{key}");
        }
        // (Fixed by a variable: its value, full.)
        o.env = Some(("1".to_owned(), 1.0));
        assert_eq!(setting(&o, None), Some(Ladder { steps: 4, at: Some(1), outlined: false }));
    }
}
