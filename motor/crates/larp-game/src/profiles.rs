//! Quality profiles (Motor FAVELA, 09/12/2026): low, medium, high and ultra,
//! below low the minimum ("Minimo · Xbox One", 12/12/2026) and below that
//! "Xbox 360" (12/12/2026), for each console the layer can be (Series X,
//! Series S). A profile is a value for every quality option of the settings file
//! ([`crate::settings::SETTINGS`]); the data is `perfis-qualidade.ini`, beside
//! this file, which the launcher reads as well (the settings file's own
//! grammar). Changing one option by hand leaves no profile matching:
//! "custom".
//!
//! Approved by the user on 09/12/2026: low is everything at its least and no
//! ray tracing; medium is the console's own with ray tracing off and shadows
//! and volumetrics a step lower; high is exactly the console's own; ultra is
//! everything at its most with ray tracing on the card's RT Cores.
//! Asked by the user on 12/12/2026, for weak PCs: the minimum is the Series
//! S's low on both consoles, with the texture detail at its least, object
//! and grass detail distance at 0.25, small objects under 2 not drawn, and no
//! ray tracing. (DLSS or FSR at Performance goes with it, but the upscaler is
//! no quality option: whoever applies it, the launcher, sets it apart.)
//! Decided by the user on 12/12/2026, for really weak PCs (integrated
//! graphics, 4 GB cards, four cores): "Xbox 360" (the name is the user's
//! joke, on purpose), the minimum of the minimum: the minimum with small
//! objects under 4 not drawn (the most the option has; its other options are
//! at their least already). On such PCs the frame follows the draw count,
//! not the resolution: what lowers it more is what the launcher writes with
//! it (the Series S, 1280x720 out and never less, an upscaler at
//! Performance, 30 frames a second, no frame generation) and the layer's own
//! small-card texture heaps (`larp_gpu::texheap`). Definition:
//! `X:/favela/integ/XBOX360-PRESET-1212.md`.
//!
//! A change of console (Series X, Series S) takes the profile along
//! (asked by the user on 10/12/2026, as the launcher does): options that
//! were a profile of the old console become the same profile of the new
//! one (high on the Series X, high on the Series S: the Series S's own);
//! options that were none stay as they are, but ray tracing goes off on
//! the Series S. See [`follow_console`]. Custom options that happen to be a
//! profile of the new console are remembered as custom ([`KEPT_KEY`]), so
//! that going back does not make them that profile of the old one (its rays
//! turned on again).
//!
//! Extreme (decided by the user on 10/12/2026): a fifth profile after
//! ultra, experimental and not recommended: every option at the most the
//! title takes beyond ultra (numbers past ultra up to the largest value
//! proven not to break the picture; the others as ultra), for whoever has
//! the machine for it. Until the measurement (`integ/ULTRA-LISTRAS-1012.md`)
//! gives its numbers, its sections are a placeholder equal to ultra, and it
//! is hidden: no chooser shows it and no file is said to be it, unless
//! [`EXTREME_ENV`] is `1` ([`extreme_shown`]). Hidden, options that are
//! extreme are custom.

use std::sync::OnceLock;

use crate::settings::{HOST_RT_KEY, SETTINGS};

/// The data, as shipped.
pub const DATA: &str = include_str!("perfis-qualidade.ini");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// "Xbox 360": below the minimum, for really weak PCs (12/12/2026).
    Xbox360,
    /// "Minimo · Xbox One": below low, for weak PCs (12/12/2026).
    Minimo,
    Low,
    Medium,
    High,
    Ultra,
    /// Experimental, not recommended; hidden unless [`extreme_shown`].
    Extreme,
}

impl Profile {
    /// Every profile the data has, the hidden one too, from the least to the
    /// most: the order they are shown (the menus' order) and tried by
    /// [`matching`] (ultra before extreme, so that options that are both, as
    /// while extreme is a placeholder, are ultra).
    pub const ALL: [Profile; 7] =
        [Profile::Xbox360, Profile::Minimo, Profile::Low, Profile::Medium, Profile::High, Profile::Ultra, Profile::Extreme];

    /// Its name in the data and in the settings file.
    pub const fn name(self) -> &'static str {
        match self {
            Profile::Xbox360 => "xbox360",
            Profile::Minimo => "minimo",
            Profile::Low => "low",
            Profile::Medium => "medium",
            Profile::High => "high",
            Profile::Ultra => "ultra",
            Profile::Extreme => "extreme",
        }
    }

    /// The profile named `name` (any case), shown or not.
    pub fn of(name: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Whether it is experimental: shown only when [`extreme_shown`].
    pub const fn experimental(self) -> bool {
        matches!(self, Profile::Extreme)
    }
}

/// The variable of the extreme profile ("PC"): since 13/12/2026 (the
/// user's decision) it is shown always, as the launcher shows it; `0` hides
/// it (and the data's placeholder, while it says so).
pub const EXTREME_ENV: &str = "LARP_PROFILE_EXTREMO";

/// Whether the extreme profile is shown in this run: unless [`EXTREME_ENV`]
/// is `0` or the data is still its placeholder (read once).
pub fn extreme_shown() -> bool {
    static SHOWN: OnceLock<bool> = OnceLock::new();
    *SHOWN.get_or_init(|| shown_by(std::env::var(EXTREME_ENV).ok().as_deref(), extreme_placeholder()))
}

/// [`extreme_shown`] for a value of [`EXTREME_ENV`] and whether the data is
/// the placeholder.
const fn shown_by(env: Option<&str>, placeholder: bool) -> bool {
    !placeholder && !matches!(env, Some(v) if v.len() == 1 && v.as_bytes()[0] == b'0')
}

/// The profiles a chooser shows (and a file may be said to be), in order:
/// all of them with `extreme`, else all but extreme.
pub const fn shown_with(extreme: bool) -> &'static [Profile] {
    const WITHOUT_EXTREME: [Profile; 6] = [Profile::Xbox360, Profile::Minimo, Profile::Low, Profile::Medium, Profile::High, Profile::Ultra];
    if extreme { &Profile::ALL } else { &WITHOUT_EXTREME }
}

/// Whether the data's extreme is still the placeholder: a comment line of
/// the data begins `; PLACEHOLDER` (the line above each of its sections
/// until the measurement fills them; a test holds that its lines are then
/// ultra's).
pub fn extreme_placeholder() -> bool {
    DATA.lines().any(|line| line.trim_start().starts_with("; PLACEHOLDER"))
}

/// The profiles shown in this run ([`shown_with`] [`extreme_shown`]).
pub fn shown() -> &'static [Profile] {
    shown_with(extreme_shown())
}

/// A console's name in the data.
const fn console_name(series_s: bool) -> &'static str {
    if series_s { "series-s" } else { "series-x" }
}

/// One section of the data: a profile for a console, and its lines.
struct Section {
    profile: Profile,
    series_s: bool,
    values: Vec<(&'static str, &'static str)>,
}

/// The sections of `text` (the settings file's grammar: `[profile.console]`
/// headers, `key = value` lines, `;` or `#` comments). A header that names
/// no profile or console ends the section before it and begins none.
fn parse(text: &'static str) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        // (A comment may follow a header as it may follow a value.)
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let named = header.split_once('.').and_then(|(profile, console)| {
                let series_s = match console.trim() {
                    "series-s" => true,
                    "series-x" => false,
                    _ => return None,
                };
                Some(Section { profile: Profile::of(profile)?, series_s, values: Vec::new() })
            });
            open = named.is_some();
            sections.extend(named);
            continue;
        }
        if open
            && let Some((key, value)) = line.split_once('=')
            && let Some(section) = sections.last_mut()
        {
            section.values.push((key.trim(), value.trim()));
        }
    }
    sections
}

fn sections() -> &'static [Section] {
    static SECTIONS: OnceLock<Vec<Section>> = OnceLock::new();
    SECTIONS.get_or_init(|| parse(DATA))
}

/// The lines of `profile` for a console: every quality option's key and the
/// text of its value (one of the option's choices, or `default`). Empty if
/// the data has no such section.
pub fn values(profile: Profile, series_s: bool) -> &'static [(&'static str, &'static str)] {
    values_in(sections(), profile, series_s)
}

fn values_in(sections: &[Section], profile: Profile, series_s: bool) -> &[(&'static str, &'static str)] {
    sections.iter().find(|s| s.profile == profile && s.series_s == series_s).map_or(&[], |s| s.values.as_slice())
}

/// The keys of the quality options: the ones a profile sets.
pub fn quality_keys() -> Vec<&'static str> {
    values(Profile::High, false).iter().map(|(key, _)| *key).collect()
}

/// What goes with a profile when it is applied, beyond its quality options
/// (as the launcher writes with it, `AjustesDoJogo.ExtrasDoXbox360` and
/// `UpscalerDoMinimo`; 13/12/2026): Xbox 360's output 1280x720 (the least,
/// never lower: larpcity #5256), the upscaler at ultra performance, no frame
/// generation and a 30 fps cap; the minimum's upscaler at performance. No
/// quality option: changing one afterwards leaves the profile what it is.
/// (Which upscaler runs is not written: the file's, or the card's own.)
pub const fn companions(profile: Profile) -> &'static [(&'static str, &'static str)] {
    match profile {
        Profile::Xbox360 => &[("resolution", "1280x720"), ("upscaler_mode", "ultra performance"), ("frame_generation", "off"), ("frame_rate", "30")],
        Profile::Minimo => &[("upscaler_mode", "performance")],
        _ => &[],
    }
}

/// Whether two texts of an option's value are the same value (any case; a
/// key the file does not have is `default`).
fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// One text for each value of option `key`, so that two spellings of a
/// value compare alike: a choice by its text (any case) or by its number is
/// the choice's text; `default` of one of the layer's own options whose
/// default is one of its choices (the host's rays: off; the texture detail:
/// full) is that choice, since it is what runs; any other `default` is the
/// title's own value and stays `default`. (Other names the settings file
/// may take for a value, as `rt-cores`, are not known here and compare as
/// themselves.)
pub fn canonical(key: &str, text: &str) -> String {
    let text = text.trim();
    let Some(setting) = SETTINGS.iter().find(|s| s.key == key) else {
        return text.to_ascii_lowercase();
    };
    let choice = |wanted: &str| setting.choices.iter().find(|c| same(c.text, wanted)).map(|c| c.text.to_owned());
    if same(text, "default") {
        return setting.target.layer_default().and_then(choice).unwrap_or_else(|| "default".to_owned());
    }
    choice(text)
        .or_else(|| {
            let number: f64 = text.parse().ok()?;
            setting.choices.iter().find(|c| (c.value - number).abs() < 1e-4).map(|c| c.text.to_owned())
        })
        .unwrap_or_else(|| text.to_ascii_lowercase())
}

/// The profile every quality option's value agrees with, for a console:
/// `value_of` gives a key's text in the settings file (`None`: not there,
/// which is `default`). Values are compared as [`canonical`] has them.
/// `None`: no profile, "custom". Only the profiles shown in this run
/// ([`shown`]): options that are extreme while it is hidden are custom.
pub fn matching(series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Option<Profile> {
    matching_among(shown(), series_s, value_of)
}

/// [`matching`] among `profiles` (tried in their order).
pub fn matching_among(profiles: &[Profile], series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Option<Profile> {
    matching_in(sections(), profiles, series_s, value_of)
}

fn matching_in(sections: &[Section], profiles: &[Profile], series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Option<Profile> {
    profiles.iter().copied().find(|profile| {
        let values = values_in(sections, *profile, series_s);
        !values.is_empty()
            && values.iter().all(|(key, want)| canonical(key, value_of(key).as_deref().unwrap_or("default")) == canonical(key, want))
    })
}

/// What a change of console does to the quality options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    /// The console is the same: nothing.
    Same,
    /// The options were this profile for the old console: they become the
    /// same profile for the new one.
    Profile(Profile),
    /// They were no profile (custom) and the new console is the Series S
    /// with the host's rays on: they stay, but the rays go off.
    CustomRaysOff,
    /// They were no profile and nothing is to change (the Series X, or the
    /// rays were off already): they stay as they are.
    Custom,
}

/// The settings file's line that remembers custom options kept through a
/// change of console which are, on the console they went to, one of its
/// profiles: its text is that profile and console ([`kept_text`]), else
/// [`KEPT_NONE`]. Without it, the Series X's high with only the rays turned
/// off (custom) is the Series S's high, and going back to the Series X
/// would make it the Series X's high, rays on again.
pub const KEPT_KEY: &str = "graphics_custom_kept";
/// [`KEPT_KEY`]'s text when nothing is remembered (as a file without it).
pub const KEPT_NONE: &str = "none";

/// [`KEPT_KEY`]'s text for options that are `profile` of a console:
/// `high.series-s`, as the data's sections are named.
pub const fn kept_text(profile: Profile, series_s: bool) -> &'static str {
    match (profile, series_s) {
        (Profile::Xbox360, false) => "xbox360.series-x",
        (Profile::Xbox360, true) => "xbox360.series-s",
        (Profile::Minimo, false) => "minimo.series-x",
        (Profile::Minimo, true) => "minimo.series-s",
        (Profile::Low, false) => "low.series-x",
        (Profile::Low, true) => "low.series-s",
        (Profile::Medium, false) => "medium.series-x",
        (Profile::Medium, true) => "medium.series-s",
        (Profile::High, false) => "high.series-x",
        (Profile::High, true) => "high.series-s",
        (Profile::Ultra, false) => "ultra.series-x",
        (Profile::Ultra, true) => "ultra.series-s",
        (Profile::Extreme, false) => "extreme.series-x",
        (Profile::Extreme, true) => "extreme.series-s",
    }
}

/// What a change of console from `was_series_s` to `now_series_s` does,
/// for options whose texts `value_of` gives (as [`matching`] has them; the
/// console is no quality option, so before and after the change they are
/// the same; and [`KEPT_KEY`]'s). Approved 10/12/2026: a profile of the old
/// console becomes the same profile of the new one; custom stays custom,
/// with the host's rays off on the Series S (never turned on by going to
/// the Series X). Options that are a profile only because custom ones were
/// kept through the last change ([`KEPT_KEY`] says that profile of the old
/// console) are custom still. (Only the profiles shown in this run follow:
/// extreme while hidden is custom.)
pub fn follow_console(was_series_s: bool, now_series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Follow {
    follow_console_among(shown(), was_series_s, now_series_s, value_of)
}

/// [`follow_console`] with `profiles` the ones shown.
pub fn follow_console_among(profiles: &[Profile], was_series_s: bool, now_series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Follow {
    if was_series_s == now_series_s {
        return Follow::Same;
    }
    let kept = value_of(KEPT_KEY);
    let kept_as = |profile: Profile| kept.as_deref().is_some_and(|text| same(text, kept_text(profile, was_series_s)));
    if let Some(profile) = matching_among(profiles, was_series_s, &value_of).filter(|p| !kept_as(*p)) {
        return Follow::Profile(profile);
    }
    let rays = canonical(HOST_RT_KEY, value_of(HOST_RT_KEY).as_deref().unwrap_or("default"));
    if now_series_s && rays != "off" { Follow::CustomRaysOff } else { Follow::Custom }
}

/// The lines [`follow_console`]'s answer sets, for the new console: every
/// quality option's for a profile, the host's rays off for custom on the
/// Series S, none else.
pub fn follow_lines(follow: Follow, now_series_s: bool) -> Vec<(&'static str, &'static str)> {
    match follow {
        Follow::Profile(profile) => values(profile, now_series_s).to_vec(),
        Follow::CustomRaysOff => vec![(HOST_RT_KEY, "off")],
        Follow::Same | Follow::Custom => Vec::new(),
    }
}

/// [`KEPT_KEY`]'s text after a change of console that did `follow`, for
/// options (after its lines are set) whose texts `value_of` gives: custom
/// options that are a profile of the new console are remembered as that;
/// anything else, nothing. `None` for no change of console (the line stays
/// as it is).
pub fn follow_kept(follow: Follow, now_series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    follow_kept_among(shown(), follow, now_series_s, value_of)
}

/// [`follow_kept`] with `profiles` the ones shown.
pub fn follow_kept_among(profiles: &[Profile], follow: Follow, now_series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    match follow {
        Follow::Same => None,
        Follow::Profile(_) => Some(KEPT_NONE),
        Follow::Custom | Follow::CustomRaysOff => Some(matching_among(profiles, now_series_s, value_of).map_or(KEPT_NONE, |p| kept_text(p, now_series_s))),
    }
}

/// Whether [`KEPT_KEY`]'s text in the file (`None`: not there) is `text`.
pub fn kept_is(file_text: Option<&str>, text: &str) -> bool {
    same(file_text.unwrap_or(KEPT_NONE), text)
}

// ---- the graphics preset (FAVELA, 20/12/2026) ----
//
// The owner's order (plan `muse/relatorios/s20-preset-2026-12-20.md`; the launcher's
// `Core/Predefinicao.cs` is the other side and the two agree line by line): FIVE steps, Low,
// Medium, High, Ultra and Maximum, and a switch for the host's rays. ONE source of values:
// the data above; there is no second list. A step is quality only (the data's keys): it never
// touches the console, the output, the upscaler, frame generation, Reflex, HDR, a limit, the
// controls or the voice. What the preset is NOW is what the file agrees with (one state, no
// flag): an option changed by hand is Custom by itself.

/// A step of the graphics preset, from the least to the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Low,
    Medium,
    High,
    Ultra,
    Maximum,
}

impl Step {
    pub const ALL: [Step; 5] = [Step::Low, Step::Medium, Step::High, Step::Ultra, Step::Maximum];

    /// Its name in the locales (`menu.preset.<name>`) and the launcher's.
    pub const fn name(self) -> &'static str {
        match self {
            Step::Low => "low",
            Step::Medium => "medium",
            Step::High => "high",
            Step::Ultra => "ultra",
            Step::Maximum => "maximo",
        }
    }

    /// The data's section it is: Low is the Series S's low, the others the Series X's (Maximum:
    /// the extreme, each option taken to its most, see [`step_set`]).
    pub const fn source(self) -> (Profile, bool) {
        match self {
            Step::Low => (Profile::Low, true),
            Step::Medium => (Profile::Medium, false),
            Step::High => (Profile::High, false),
            Step::Ultra => (Profile::Ultra, false),
            Step::Maximum => (Profile::Extreme, false),
        }
    }
}

/// The options whose `default` of the data IS the ceiling: the title's own value on the Series X is
/// 4, above the table's ultra (3), so taking them to ultra would lower them.
const DEFAULT_AT_CEILING: [&str; 2] = ["volumetrics_quality", "water_quality"];
/// The options where a LOWER number is more quality (the texture levels taken down; no small object
/// culled at 0).
const LESS_IS_MORE: [&str; 2] = ["texture_detail", "small_cull_threshold"];

/// `value` of option `key` at the most the engine takes, or as it is (the host's rays and options
/// with no choices stay).
pub fn ceiling(key: &str, value: &'static str) -> String {
    let Some(setting) = SETTINGS.iter().find(|s| s.key == key).filter(|s| key != HOST_RT_KEY && !s.choices.is_empty()) else {
        return value.to_owned();
    };
    let default = same(value, "default");
    if default && DEFAULT_AT_CEILING.contains(&key) {
        return value.to_owned();
    }
    let best = if LESS_IS_MORE.contains(&key) {
        setting.choices.iter().min_by(|a, b| a.value.total_cmp(&b.value))
    } else {
        setting.choices.iter().max_by(|a, b| a.value.total_cmp(&b.value))
    };
    match best {
        Some(best) if default || canonical(key, value) != best.text => best.text.to_owned(),
        _ => value.to_owned(),
    }
}

/// EXACTLY the lines of a step: every quality option, in the data's order; Maximum is the extreme
/// with each option not yet at its most taken to it; the host's rays are the switch's.
pub fn step_set(step: Step, rt: bool) -> Vec<(&'static str, String)> {
    let (profile, series_s) = step.source();
    values(profile, series_s)
        .iter()
        .map(|&(key, value)| {
            let text = if key == HOST_RT_KEY {
                (if rt { "on" } else { "off" }).to_owned()
            } else if step == Step::Maximum {
                ceiling(key, value)
            } else {
                value.to_owned()
            };
            (key, text)
        })
        .collect()
}

/// What a settings file's preset is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// Every quality option agrees with the step, the host's rays as the switch says.
    Step(Step, bool),
    /// The video-game profiles below Low (Xbox 360, Xbox One): the ladder shows none.
    Below,
    /// None of them.
    Custom,
}

/// The preset a file is: `value_of` gives a key's text in the settings file (`None`: not there,
/// which is `default`); `series_s` is the file's console (for the profiles below Low only). Values
/// compare as [`canonical`] has them; the extreme counts here whatever [`extreme_shown`] says.
pub fn preset_of(series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Preset {
    let canon = |key: &str| canonical(key, value_of(key).as_deref().unwrap_or("default"));
    let rt = canon(HOST_RT_KEY);
    if rt == "on" || rt == "off" {
        for step in Step::ALL {
            let set = step_set(step, rt == "on");
            if !set.is_empty() && set.iter().all(|(key, want)| *key == HOST_RT_KEY || canon(key) == canonical(key, want)) {
                return Preset::Step(step, rt == "on");
            }
        }
    }
    let below = matching_in(sections(), &[Profile::Xbox360, Profile::Minimo], series_s, &value_of).is_some();
    if below { Preset::Below } else { Preset::Custom }
}

/// The level the engine runs an option at in this version when it is not the one asked (`None`: as
/// asked): the local lights' ray shadows run as low (`HELD_WITH_RAYS_TOO`). Said on the option and
/// on the preset that asks for it. (Global illumination in ultra ran as high until 0.6.28.)
pub fn held_level(key: &str, value: &str) -> Option<&'static str> {
    let v = canonical(key, value);
    match key {
        "rt_local_shadows" if matches!(v.as_str(), "medium" | "high" | "ultra") => Some("low"),
        _ => None,
    }
}

/// What the data says wrongly, if anything: a section missing, a key that is
/// no option, a value that is none of its option's, sections that do not
/// have the same keys. (A test asserts there is none.)
pub fn faults() -> Vec<String> {
    let mut faults = Vec::new();
    let keys = quality_keys();
    if keys.is_empty() {
        faults.push("no [high.series-x] section".to_owned());
    }
    for profile in Profile::ALL {
        for series_s in [false, true] {
            let name = format!("[{}.{}]", profile.name(), console_name(series_s));
            let values = values(profile, series_s);
            if values.is_empty() {
                faults.push(format!("{name}: missing"));
                continue;
            }
            if values.iter().map(|(key, _)| *key).ne(keys.iter().copied()) {
                faults.push(format!("{name}: not the keys of [high.series-x], in their order"));
            }
            for (key, value) in values {
                match SETTINGS.iter().find(|s| s.key == *key) {
                    None => faults.push(format!("{name}: {key} is no option")),
                    Some(s) if !same(value, "default") && !s.choices.iter().any(|c| same(c.text, value)) => {
                        faults.push(format!("{name}: {key} = {value} is none of its values"));
                    }
                    Some(_) => {}
                }
            }
        }
    }
    faults
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_names_only_options_and_their_values_in_every_section() {
        assert_eq!(faults(), Vec::<String>::new());
        assert_eq!(sections().len(), 14, "seven profiles for two consoles");
        assert!(quality_keys().len() > 20);
    }

    #[test]
    fn a_file_with_a_profile_s_lines_is_that_profile_and_one_line_off_is_custom() {
        for (series_s, extreme) in [(false, false), (true, false), (false, true), (true, true)] {
            let shown = shown_with(extreme);
            for profile in shown.iter().copied() {
                let lines = values(profile, series_s);
                let of = |key: &str| lines.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned());
                // (Extreme while it is ultra's lines, a placeholder, is ultra.)
                let is = if profile == Profile::Extreme && extreme_is_ultra(series_s) { Profile::Ultra } else { profile };
                assert_eq!(matching_among(shown, series_s, of), Some(is), "{profile:?} {series_s}");
                // One quality option of the title's changed by hand: no
                // profile has that file.
                let (changed, was) = lines[2];
                assert!(SETTINGS.iter().any(|s| s.key == changed && s.target.in_block()), "{changed}");
                let other = SETTINGS.iter().find(|s| s.key == changed).and_then(|s| s.choices.iter().map(|c| c.text).find(|t| !same(t, was)));
                let Some(other) = other else { continue };
                let off = |key: &str| if key == changed { Some(other.to_owned()) } else { of(key) };
                assert_ne!(matching_among(shown, series_s, off), Some(is), "{profile:?} {series_s}: {changed} = {other}");
            }
        }
    }

    #[test]
    fn a_key_the_file_lacks_is_default_and_the_case_does_not_matter() {
        // High on the Series X: every option the title's own but the host's rays.
        let high = values(Profile::High, false);
        let of = |key: &str| high.iter().find(|(k, v)| *k == key && !same(v, "default")).map(|(_, v)| v.to_uppercase());
        assert_eq!(matching(false, of), Some(Profile::High));
        // An empty file is the console's own without the host's rays: high on
        // the Series S, and no profile of the Series X (whose high has them).
        assert_eq!(matching(true, |_| None), Some(Profile::High));
        assert_eq!(matching(false, |_| None), None);
        // A file that spells the same values another way is the same profile.
        let spelled = |key: &str| match key {
            "host_rt" => Some("OFF".to_owned()),
            "texture_detail" => Some("full".to_owned()),
            _ => None,
        };
        assert_eq!(matching(true, spelled), Some(Profile::High));
    }

    #[test]
    fn two_spellings_of_a_value_are_one() {
        assert_eq!(canonical("host_rt", "default"), "off");
        assert_eq!(canonical("host_rt", " On "), "on");
        assert_eq!(canonical("texture_detail", "default"), "full");
        // A title's option: `default` is the title's own, not a choice.
        assert_eq!(canonical("directional_shadow_quality", "Default"), "default");
        assert_eq!(canonical("directional_shadow_quality", "MEDIUM"), "medium");
        // By its number.
        let quality = SETTINGS.iter().find(|s| s.key == "directional_shadow_quality").expect("the option");
        let medium = quality.choices.iter().find(|c| c.text == "medium").expect("its choice");
        assert_eq!(canonical("directional_shadow_quality", &format!("{}", medium.value)), "medium");
        assert_eq!(canonical("no_such_key", " X "), "x");
    }

    #[test]
    fn low_and_extreme_are_the_least_and_the_most_of_what_can_be_counted() {
        // Where an option's choices are numbers in order, low has the first
        // and extreme ("PC", every option at its most: the user's rule of
        // 13/12/2026) the last; ultra ("PS5 Pro") is the console's High with
        // only the improvements worth their cost, so not the most here.
        for key in ["grass_lod", "lod_scale", "water_reflection_res_x", "water_reflection_res_y"] {
            let setting = SETTINGS.iter().find(|s| s.key == key).expect("the option");
            let (least, most) = (setting.choices.first().expect("choices").text, setting.choices.last().expect("choices").text);
            for series_s in [false, true] {
                let get = |profile| values(profile, series_s).iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
                assert_eq!(get(Profile::Low), Some(least), "{key}");
                assert_eq!(get(Profile::Extreme), Some(most), "{key}");
            }
        }
    }

    #[test]
    fn what_the_user_approved_is_what_the_data_says() {
        let get = |profile, series_s, key: &str| values(profile, series_s).iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        for series_s in [false, true] {
            assert_eq!(get(Profile::Low, series_s, "host_rt"), Some("off"));
            assert_eq!(get(Profile::Medium, series_s, "host_rt"), Some("off"));
            assert_eq!(get(Profile::Ultra, series_s, "host_rt"), Some("on"), "RT Cores");
            assert_eq!(get(Profile::Medium, series_s, "directional_shadow_quality"), Some("medium"));
        }
        assert_eq!(get(Profile::High, false, "host_rt"), Some("on"));
        assert_eq!(get(Profile::High, true, "host_rt"), Some("off"));
        // High is the console's own: nothing else is set.
        for series_s in [false, true] {
            assert!(values(Profile::High, series_s).iter().all(|(key, value)| *key == "host_rt" || same(value, "default")));
        }
    }

    /// FAVELA 12/12/2026, asked by the user: the minimum is the Series S's
    /// low with the texture detail at its least, object and grass detail
    /// distance at 0.5, small objects under 2 culled and no ray tracing, on
    /// both consoles; it is no other profile, and the other profiles leave
    /// the small objects' cull to the title.
    #[test]
    fn the_minimum_is_the_series_s_low_with_what_the_user_asked() {
        let asked = [("texture_detail", "2 levels down"), ("host_rt", "off"), ("lod_scale", "0.25"), ("grass_lod", "0.25"), ("small_cull_threshold", "2")];
        let low_s = values(Profile::Low, true);
        for series_s in [false, true] {
            let minimo = values(Profile::Minimo, series_s);
            assert_eq!(minimo.len(), low_s.len());
            for ((key, value), (low_key, low_value)) in minimo.iter().zip(low_s) {
                assert_eq!(key, low_key);
                match asked.iter().find(|(k, _)| k == key) {
                    Some((_, want)) => assert_eq!(value, want, "{key}"),
                    None => assert_eq!(value, low_value, "{key}: the Series S's low"),
                }
            }
            // The texture detail at its least: the option's last choice.
            let texture = SETTINGS.iter().find(|s| s.key == "texture_detail").expect("the option");
            assert_eq!(canonical("texture_detail", "2 levels down"), texture.choices.last().expect("choices").text);
            // A file with its lines is the minimum, not low.
            let of = |key: &str| minimo.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned());
            assert_eq!(matching(series_s, of), Some(Profile::Minimo));
            // (Extreme, "PC", has everything at its most: small objects all drawn, 0.)
            for profile in [Profile::Low, Profile::Medium, Profile::High, Profile::Ultra] {
                let get = values(profile, series_s).iter().find(|(k, _)| *k == "small_cull_threshold").map(|(_, v)| *v);
                assert_eq!(get, Some("default"), "{profile:?}");
            }
        }
        assert_eq!(Profile::ALL[1], Profile::Minimo, "right above Xbox 360");
    }

    /// FAVELA 12/12/2026, the user's decision: "Xbox 360" is the minimum with
    /// small objects under 4 not drawn, the most that option has, on both
    /// consoles; every other option of it is at the least it can be already;
    /// it is the least profile, and a file with its lines is it, not the
    /// minimum.
    #[test]
    fn xbox_360_is_the_minimum_with_the_most_small_object_cull() {
        let cull = SETTINGS.iter().find(|s| s.key == "small_cull_threshold").expect("the option");
        assert_eq!(cull.choices.last().expect("choices").text, "4", "the most of the option");
        for series_s in [false, true] {
            let xbox = values(Profile::Xbox360, series_s);
            let minimo = values(Profile::Minimo, series_s);
            assert_eq!(xbox.len(), minimo.len());
            assert_eq!(xbox.len(), 55, "the 55 keys of the definition");
            for ((key, value), (min_key, min_value)) in xbox.iter().zip(minimo) {
                assert_eq!(key, min_key);
                if *key == "small_cull_threshold" {
                    assert_eq!((*value, *min_value), ("4", "2"));
                } else {
                    assert_eq!(value, min_value, "{key}: the minimum's");
                }
            }
            // A file with its lines is Xbox 360; the minimum's stay the minimum.
            let of = |lines: &'static [(&'static str, &'static str)]| move |key: &str| lines.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned());
            assert_eq!(matching(series_s, of(xbox)), Some(Profile::Xbox360));
            assert_eq!(matching(series_s, of(minimo)), Some(Profile::Minimo));
            // Where the choices are numbers in order, it has the first (the
            // least), as low has.
            for key in ["grass_lod", "lod_scale", "water_reflection_res_x", "water_reflection_res_y"] {
                let setting = SETTINGS.iter().find(|s| s.key == key).expect("the option");
                let got = xbox.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
                assert_eq!(got, Some(setting.choices.first().expect("choices").text), "{key}");
            }
            // No rays.
            assert_eq!(canonical(HOST_RT_KEY, xbox.iter().find(|(k, _)| *k == HOST_RT_KEY).expect("rays").1), "off");
        }
        assert_eq!(Profile::ALL[0], Profile::Xbox360, "the least first");
        assert_eq!(Profile::Xbox360.name(), "xbox360");
    }

    #[test]
    fn companions_are_choices_of_options_outside_the_profile() {
        let keys = quality_keys();
        for profile in Profile::ALL {
            for (key, text) in companions(profile) {
                assert!(!keys.contains(key), "{profile:?}: {key} is a quality option");
                let setting = SETTINGS.iter().find(|s| s.key == *key).unwrap_or_else(|| panic!("{key}: no option"));
                assert!(setting.choices.iter().any(|c| same(c.text, text)), "{profile:?}: {key} = {text} is no choice");
            }
        }
        assert_eq!(companions(Profile::Xbox360), &[("resolution", "1280x720"), ("upscaler_mode", "ultra performance"), ("frame_generation", "off"), ("frame_rate", "30")]);
        // 1280x720 is the least output the option has: never lower.
        let resolution = SETTINGS.iter().find(|s| s.key == "resolution").expect("the option");
        assert_eq!(resolution.choices.last().map(|c| c.text), Some("1280x720"));
        assert_eq!(companions(Profile::Minimo), &[("upscaler_mode", "performance")]);
        assert!([Profile::Low, Profile::Medium, Profile::High, Profile::Ultra, Profile::Extreme].iter().all(|p| companions(*p).is_empty()));
    }

    #[test]
    fn names_are_read_whatever_their_case_and_others_are_none() {
        assert_eq!(Profile::of(" High "), Some(Profile::High));
        assert_eq!(Profile::of("ULTRA"), Some(Profile::Ultra));
        assert_eq!(Profile::of(" Minimo "), Some(Profile::Minimo));
        assert_eq!(Profile::of("XBOX360"), Some(Profile::Xbox360));
        assert_eq!(Profile::of("xbox 360"), None, "one word, as in the data");
        assert_eq!(Profile::of("custom"), None);
        // Every profile's kept line is its section's name.
        for profile in Profile::ALL {
            for series_s in [false, true] {
                assert_eq!(kept_text(profile, series_s), format!("{}.{}", profile.name(), console_name(series_s)));
            }
        }
        assert_eq!(Profile::of(" Extreme "), Some(Profile::Extreme));
        assert_eq!(Profile::Extreme.name(), "extreme");
        assert_eq!(console_name(true), "series-s");
    }

    /// A settings file as key -> text, with lines set over it.
    type Lines = std::collections::BTreeMap<String, String>;

    fn lines_of(values: &[(&str, &str)]) -> Lines {
        values.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn set_over(file: &mut Lines, lines: &[(&str, &str)]) {
        for (k, v) in lines {
            file.insert((*k).to_owned(), (*v).to_owned());
        }
    }

    /// The console of `file` changes from `was_s` to `now_s`: what it does,
    /// and the file after it.
    fn change_console(file: &Lines, was_s: bool, now_s: bool) -> (Follow, Lines) {
        let follow = follow_console(was_s, now_s, |key| file.get(key).cloned());
        let mut after = file.clone();
        set_over(&mut after, &follow_lines(follow, now_s));
        if let Some(kept) = follow_kept(follow, now_s, |key| after.get(key).cloned())
            && !kept_is(after.get(KEPT_KEY).map(String::as_str), kept)
        {
            after.insert(KEPT_KEY.to_owned(), kept.to_owned());
        }
        (follow, after)
    }

    #[test]
    fn a_profile_follows_the_console_high_on_the_x_is_high_on_the_s() {
        let high_x = lines_of(values(Profile::High, false));
        let (follow, on_s) = change_console(&high_x, false, true);
        assert_eq!(follow, Follow::Profile(Profile::High));
        assert_eq!(matching(true, |k| on_s.get(k).cloned()), Some(Profile::High), "the Series S's own");
        assert_eq!(canonical(HOST_RT_KEY, &on_s[HOST_RT_KEY]), "off", "the Series S's high has no rays");
        // Every profile shown, both ways.
        for profile in shown_with(false).iter().copied() {
            for was_s in [false, true] {
                let file = lines_of(values(profile, was_s));
                let (follow, after) = change_console(&file, was_s, !was_s);
                assert_eq!(follow, Follow::Profile(profile), "{profile:?} from {was_s}");
                assert_eq!(matching(!was_s, |k| after.get(k).cloned()), Some(profile), "{profile:?} to {}", !was_s);
            }
        }
    }

    #[test]
    fn back_to_the_x_keeps_the_profile() {
        let high_x = lines_of(values(Profile::High, false));
        let (_, on_s) = change_console(&high_x, false, true);
        let (follow, back) = change_console(&on_s, true, false);
        assert_eq!(follow, Follow::Profile(Profile::High));
        assert_eq!(matching(false, |k| back.get(k).cloned()), Some(Profile::High));
        assert_eq!(canonical(HOST_RT_KEY, &back[HOST_RT_KEY]), "on", "the Series X's high has its rays again");
        // Ultra goes and comes back ultra, rays on both ways.
        let ultra = lines_of(values(Profile::Ultra, false));
        let (_, on_s) = change_console(&ultra, false, true);
        assert_eq!(canonical(HOST_RT_KEY, &on_s[HOST_RT_KEY]), "on");
        let (follow, back) = change_console(&on_s, true, false);
        assert_eq!((follow, back), (Follow::Profile(Profile::Ultra), ultra));
    }

    #[test]
    fn custom_stays_custom_with_the_rays_off_on_the_s() {
        // High on the Series X with one option changed by hand: custom.
        let mut custom = lines_of(values(Profile::High, false));
        let changed = values(Profile::High, false).iter().map(|(k, _)| *k).find(|k| *k == "directional_shadow_quality").expect("a shadow option");
        custom.insert(changed.to_owned(), "low".to_owned());
        assert_eq!(matching(false, |k| custom.get(k).cloned()), None);
        let (follow, on_s) = change_console(&custom, false, true);
        assert_eq!(follow, Follow::CustomRaysOff);
        assert_eq!(canonical(HOST_RT_KEY, &on_s[HOST_RT_KEY]), "off");
        // Nothing else changed: the player's own value stays.
        for (key, value) in &custom {
            if key != HOST_RT_KEY {
                assert_eq!(on_s.get(key), Some(value), "{key}");
            }
        }
        assert_eq!(on_s[changed], "low");
        // Back to the Series X: still custom, and the rays are not turned on.
        let (follow, back) = change_console(&on_s, true, false);
        assert_eq!((follow, &back), (Follow::Custom, &on_s));
        // Custom with the rays off already: nothing to change on the S.
        let mut no_rays = custom.clone();
        no_rays.insert(HOST_RT_KEY.to_owned(), "off".to_owned());
        assert_eq!(change_console(&no_rays, false, true), (Follow::Custom, no_rays.clone()));
        // Emulated rays are rays too: off on the S.
        no_rays.insert(HOST_RT_KEY.to_owned(), "emulated".to_owned());
        assert_eq!(change_console(&no_rays, false, true).0, Follow::CustomRaysOff);
    }

    #[test]
    fn the_same_console_changes_nothing() {
        for was_s in [false, true] {
            let file = lines_of(values(Profile::Low, was_s));
            assert_eq!(change_console(&file, was_s, was_s), (Follow::Same, file.clone()));
        }
        assert!(follow_lines(Follow::Same, true).is_empty() && follow_lines(Follow::Custom, true).is_empty());
        // An empty file on the Series X (the title's own with no rays) is no
        // profile of the X: custom, and on the S it is high (its own),
        // remembered as custom kept...
        let (follow, on_s) = change_console(&Lines::new(), false, true);
        assert_eq!(follow, Follow::Custom);
        assert_eq!(matching(true, |k| on_s.get(k).cloned()), Some(Profile::High));
        assert_eq!(on_s.get(KEPT_KEY).map(String::as_str), Some("high.series-s"));
        // ...so that back on the X it is custom still: no rays turned on.
        let (follow, back) = change_console(&on_s, true, false);
        assert_eq!(follow, Follow::Custom);
        assert_eq!(canonical(HOST_RT_KEY, back.get(HOST_RT_KEY).map_or("default", String::as_str)), "off");
        assert_eq!(back.get(KEPT_KEY).map(String::as_str), Some(KEPT_NONE), "forgotten once used");
    }

    #[test]
    fn high_on_the_x_with_the_rays_off_goes_to_the_s_and_back_with_the_rays_off() {
        // The Series X's high and the Series S's differ in the host's rays
        // only: the X's with the rays off by hand is custom on the X, and
        // the S's high once there.
        let mut custom = lines_of(values(Profile::High, false));
        custom.insert(HOST_RT_KEY.to_owned(), "off".to_owned());
        assert_eq!(matching(false, |k| custom.get(k).cloned()), None);
        let (follow, on_s) = change_console(&custom, false, true);
        assert_eq!(follow, Follow::Custom);
        assert_eq!(matching(true, |k| on_s.get(k).cloned()), Some(Profile::High));
        let (follow, back) = change_console(&on_s, true, false);
        assert_eq!(follow, Follow::Custom, "custom on the X, never the X's high");
        assert_eq!(canonical(HOST_RT_KEY, &back[HOST_RT_KEY]), "off", "the rays stay off");
        for (key, value) in &custom {
            assert_eq!(back.get(key), Some(value), "{key}");
        }
        // And again to the S and back: the same.
        let (_, on_s) = change_console(&back, false, true);
        let (follow, back) = change_console(&on_s, true, false);
        assert_eq!((follow, canonical(HOST_RT_KEY, &back[HOST_RT_KEY]).as_str()), (Follow::Custom, "off"));
        // Every profile of the X that differs from the S's only in what
        // custom kept: none comes back as the X's profile.
        for profile in shown_with(false).iter().copied() {
            let on_s = lines_of(values(profile, true));
            let mut kept = on_s.clone();
            kept.insert(KEPT_KEY.to_owned(), kept_text(profile, true).to_owned());
            assert_eq!(change_console(&kept, true, false).0, Follow::Custom, "{profile:?}");
            // Without the line (the player chose the S's profile), it follows.
            assert_eq!(change_console(&on_s, true, false).0, Follow::Profile(profile), "{profile:?}");
        }
    }

    #[test]
    fn a_line_kept_for_another_profile_or_console_does_not_hold() {
        // Kept as the S's high, but the options are the S's ultra now (the
        // player chose it there): ultra follows.
        let mut file = lines_of(values(Profile::Ultra, true));
        file.insert(KEPT_KEY.to_owned(), "high.series-s".to_owned());
        assert_eq!(change_console(&file, true, false).0, Follow::Profile(Profile::Ultra));
        // A profile that follows forgets the line.
        let (_, after) = change_console(&file, true, false);
        assert_eq!(after.get(KEPT_KEY).map(String::as_str), Some(KEPT_NONE));
        assert!(kept_is(None, KEPT_NONE) && kept_is(Some(" NONE "), KEPT_NONE) && !kept_is(Some("high.series-s"), KEPT_NONE));
    }

    /// Whether extreme's lines are ultra's, for a console (its placeholder).
    fn extreme_is_ultra(series_s: bool) -> bool {
        values(Profile::Extreme, series_s) == values(Profile::Ultra, series_s)
    }

    #[test]
    fn extreme_is_shown_unless_zero_or_placeholder() {
        // 13/12/2026: PC is always there (the user's decision); 0 hides it,
        // as does a placeholder table.
        assert!(shown_by(None, false) && shown_by(Some("1"), false) && shown_by(Some(""), false));
        assert!(!shown_by(Some("0"), false) && !shown_by(None, true) && !shown_by(Some("1"), true));
        assert!(!extreme_placeholder(), "the data has PC's values");
    }

    #[test]
    fn extreme_is_last_and_shown_only_when_asked() {
        assert_eq!(shown_with(false), &[Profile::Xbox360, Profile::Minimo, Profile::Low, Profile::Medium, Profile::High, Profile::Ultra]);
        assert_eq!(shown_with(true), &Profile::ALL);
        assert_eq!(Profile::ALL.last(), Some(&Profile::Extreme));
        assert!(Profile::ALL.iter().all(|p| p.experimental() == (*p == Profile::Extreme)));
        assert_eq!(EXTREME_ENV, "LARP_PROFILE_EXTREMO");
        assert_eq!(kept_text(Profile::Extreme, true), "extreme.series-s");
        assert_eq!(kept_text(Profile::Extreme, false), "extreme.series-x");
    }

    #[test]
    fn extreme_s_data_is_a_placeholder_equal_to_ultra_while_the_file_says_so() {
        // Until the measurement (ULTRA-LISTRAS-1012) gives its numbers, the
        // sections say PLACEHOLDER and are ultra's lines; once they are
        // filled, the word goes and extreme differs from ultra somewhere.
        let placeholder = extreme_placeholder();
        for series_s in [false, true] {
            assert_eq!(extreme_is_ultra(series_s), placeholder, "series_s {series_s}");
        }
        // The rays as ultra has them on each console (the Series S's rules).
        for series_s in [false, true] {
            let rays = |p| values(p, series_s).iter().find(|(k, _)| *k == HOST_RT_KEY).map(|(_, v)| *v);
            assert_eq!(rays(Profile::Extreme), rays(Profile::Ultra), "series_s {series_s}");
        }
    }

    #[test]
    fn extreme_is_every_option_at_its_most() {
        // "PC" (the user's rule, 13/12): every option at the most it has,
        // whatever it costs; `default` only where the console's own is past
        // the choices (volumetrics and water on the Series X).
        for series_s in [false, true] {
            for (key, value) in values(Profile::Extreme, series_s) {
                let setting = SETTINGS.iter().find(|s| s.key == *key).expect("an option");
                if *value == "default" {
                    assert!(matches!(*key, "volumetrics_quality" | "water_quality") && !series_s, "{key}: default on series_s {series_s}");
                    continue;
                }
                let at = setting.choices.iter().position(|c| same(c.text, value)).unwrap_or_else(|| panic!("{key} = {value}"));
                let most = match *key {
                    // The least object cull draws the most; the texture detail's first choice is the full one.
                    "small_cull_threshold" | "texture_detail" => 0,
                    _ => setting.choices.len() - 1,
                };
                assert_eq!(at, most, "{key} = {value} (series_s {series_s})");
            }
        }
    }

    #[test]
    fn extreme_never_has_less_than_ultra_where_choices_are_in_order() {
        // Every option ultra sets to one of its choices: extreme has that
        // choice or one after it (`default` is ultra's own only where ultra
        // has it too).
        for series_s in [false, true] {
            let ultra = values(Profile::Ultra, series_s);
            let extreme = values(Profile::Extreme, series_s);
            for ((key, u), (k2, e)) in ultra.iter().zip(extreme) {
                assert_eq!(key, k2);
                let setting = SETTINGS.iter().find(|s| s.key == *key).expect("an option");
                let place = |v: &str| setting.choices.iter().position(|c| same(c.text, v));
                match (place(*u), place(*e)) {
                    (Some(u_at), Some(e_at)) => assert!(e_at >= u_at, "{key}: extreme {e} below ultra {u} (series_s {series_s})"),
                    (None, _) => {}
                    (Some(_), None) => panic!("{key}: extreme {e}, ultra {u} (series_s {series_s})"),
                }
            }
        }
    }

    /// Data with an extreme that is more than ultra in one option.
    const FILLED: &str = "[ultra.series-x]\nhost_rt = on\nlod_scale = 2\n[extreme.series-x]\nhost_rt = on\nlod_scale = 4\n";

    #[test]
    fn extreme_options_are_custom_while_it_is_hidden_and_extreme_when_shown() {
        fn file(lod: &'static str) -> impl Fn(&str) -> Option<String> {
            move |key: &str| Some(if key == "lod_scale" { lod } else { "on" }.to_owned())
        }
        let data = parse(FILLED);
        assert_eq!(matching_in(&data, shown_with(false), false, file("4")), None, "hidden: custom");
        assert_eq!(matching_in(&data, shown_with(true), false, file("4")), Some(Profile::Extreme));
        assert_eq!(matching_in(&data, shown_with(true), false, file("2")), Some(Profile::Ultra));
        assert_eq!(matching_in(&data, shown_with(false), false, file("2")), Some(Profile::Ultra));
        // Options that are both are ultra, shown or not (ultra is tried first).
        let same_data = parse("[ultra.series-x]\nlod_scale = 4\n[extreme.series-x]\nlod_scale = 4\n");
        let four = |_: &str| Some("4".to_owned());
        assert_eq!(matching_in(&same_data, shown_with(true), false, four), Some(Profile::Ultra));
        assert_eq!(matching_in(&same_data, &[Profile::Extreme], false, four), Some(Profile::Extreme));
    }

    #[test]
    fn hidden_extreme_follows_the_console_as_custom_and_shown_as_itself() {
        // A file with extreme's lines changes console: with extreme shown
        // it follows as a profile (ultra while extreme is ultra's lines, its
        // placeholder); hidden, once extreme is more than ultra, it is custom.
        for was_s in [false, true] {
            let file = lines_of(values(Profile::Extreme, was_s));
            let shown = follow_console_among(shown_with(true), was_s, !was_s, |k| file.get(k).cloned());
            let is = if extreme_is_ultra(was_s) { Profile::Ultra } else { Profile::Extreme };
            assert_eq!(shown, Follow::Profile(is), "was_s {was_s}");
            if !extreme_is_ultra(was_s) {
                let hidden = follow_console_among(shown_with(false), was_s, !was_s, |k| file.get(k).cloned());
                assert!(matches!(hidden, Follow::Custom | Follow::CustomRaysOff), "was_s {was_s}");
            }
        }
        // A kept line that names extreme holds nothing for ultra's options:
        // ultra follows; and custom options that are ultra's and extreme's
        // lines are remembered as ultra (tried first).
        let mut kept = lines_of(values(Profile::Ultra, true));
        kept.insert(KEPT_KEY.to_owned(), kept_text(Profile::Extreme, true).to_owned());
        assert_eq!(follow_console_among(shown_with(false), true, false, |k| kept.get(k).cloned()), Follow::Profile(Profile::Ultra));
        assert_eq!(follow_kept_among(shown_with(true), Follow::Custom, true, |k| kept.get(k).cloned()), Some("ultra.series-s"));
    }

    #[test]
    fn a_header_that_names_nothing_begins_no_section() {
        let sections = parse("[low.series-x]\na = 1\n[what]\nb = 2\n[high.series-s]\nc = 3 ; said\n");
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].values, [("a", "1")]);
        assert_eq!(sections[1].values, [("c", "3")]);
        assert!(sections[1].series_s && sections[1].profile == Profile::High);
    }
}

#[cfg(test)]
mod preset_tests {
    use super::*;

    /// The lines of the data for a step's own section, as the launcher's table reads them.
    fn embedded(step: Step) -> Vec<(&'static str, &'static str)> {
        let (profile, series_s) = step.source();
        values(profile, series_s).to_vec()
    }

    #[test]
    fn a_step_is_exactly_its_profile_s_lines_with_the_rays_as_the_switch_says() {
        for step in [Step::Low, Step::Medium, Step::High, Step::Ultra] {
            for rt in [false, true] {
                let set = step_set(step, rt);
                let data = embedded(step);
                assert_eq!(set.len(), data.len(), "{step:?}: every quality option, none more");
                assert_eq!(set.len(), quality_keys().len());
                for ((key, text), (dkey, dtext)) in set.iter().zip(&data) {
                    assert_eq!(key, dkey, "{step:?}: the data's order");
                    let want = if *key == HOST_RT_KEY { if rt { "on" } else { "off" } } else { *dtext };
                    assert_eq!(text, want, "{step:?} {key}");
                }
            }
        }
        // The steps' sources: Low is the Series S's low; the rest the Series X's.
        assert_eq!(Step::Low.source(), (Profile::Low, true));
        assert_eq!(Step::Maximum.source(), (Profile::Extreme, false));
    }

    #[test]
    fn maximum_is_the_extreme_with_each_option_at_its_most_the_two_defaults_apart() {
        let data = embedded(Step::Maximum);
        let set = step_set(Step::Maximum, true);
        let mut moved = Vec::new();
        for ((key, text), (_, dtext)) in set.iter().zip(&data) {
            if *key == HOST_RT_KEY {
                continue;
            }
            if text != dtext {
                moved.push(format!("{key}: {dtext} -> {text}"));
            }
            let setting = SETTINGS.iter().find(|s| s.key == *key).expect("an option");
            if DEFAULT_AT_CEILING.contains(key) {
                assert_eq!(text, "default", "{key} stays the title's own (4 on the Series X, above ultra)");
                continue;
            }
            let best = if LESS_IS_MORE.contains(key) {
                setting.choices.iter().map(|c| c.value).fold(f64::INFINITY, f64::min)
            } else {
                setting.choices.iter().map(|c| c.value).fold(f64::NEG_INFINITY, f64::max)
            };
            let at = setting.choices.iter().find(|c| same(c.text, text)).unwrap_or_else(|| panic!("{key} = {text} is none of its values"));
            assert!((at.value - best).abs() < 1e-9, "{key} = {text} is not at the most ({best})");
        }
        // The launcher's note (20/12): the extreme is at the ceiling already but for the two defaults.
        println!("maximum moves from the extreme: {moved:?}");
        assert!(moved.is_empty(), "{moved:?}");
        assert_eq!(set.len(), data.len());
    }

    #[test]
    fn a_file_is_the_step_and_the_switch_it_agrees_with_and_one_line_off_is_custom() {
        for series_s in [false, true] {
            for step in Step::ALL {
                for rt in [false, true] {
                    let set = step_set(step, rt);
                    let of = |key: &str| set.iter().find(|(k, _)| *k == key).filter(|(_, v)| !same(v, "default")).map(|(_, v)| v.to_uppercase());
                    assert_eq!(preset_of(series_s, of), Preset::Step(step, rt), "{step:?} rt={rt} series_s={series_s}");
                    // One quality option changed by hand: Custom.
                    let (changed, was) = set.iter().find(|(k, _)| *k == "lighting_quality").expect("lighting_quality");
                    let other = if same(was, "low") { "high" } else { "low" };
                    let off = |key: &str| if key == *changed { Some(other.to_owned()) } else { of(key) };
                    assert_eq!(preset_of(series_s, off), Preset::Custom, "{step:?} rt={rt}: lighting_quality = {other}");
                }
            }
        }
        // The video-game profiles below Low: the ladder shows none.
        for profile in [Profile::Xbox360, Profile::Minimo] {
            let lines = values(profile, true);
            let of = |key: &str| lines.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned());
            assert_eq!(preset_of(true, of), Preset::Below, "{profile:?}");
        }
        // The steps are all different files (the rays aside): none is read as another.
        let mut seen = Vec::new();
        for step in Step::ALL {
            let set = step_set(step, true);
            let mut text = set.iter().filter(|(k, _)| *k != HOST_RT_KEY).map(|(k, v)| format!("{k}={}", canonical(k, v))).collect::<Vec<_>>().join(";");
            text.push('.');
            assert!(!seen.contains(&text), "{step:?} repeats an earlier step");
            seen.push(text);
        }
    }

    #[test]
    fn the_engine_holds_one_option_below_what_the_steps_ask() {
        assert_eq!(held_level("global_illumination_quality", "ultra"), None);
        assert_eq!(held_level("global_illumination_quality", "high"), None);
        assert_eq!(held_level("rt_local_shadows", "ultra"), Some("low"));
        assert_eq!(held_level("rt_local_shadows", "low"), None);
        assert_eq!(held_level("lighting_quality", "ultra"), None);
        // Which steps ask for it, and that both ask for global illumination in ultra, which runs so.
        let asks = |step: Step| step_set(step, true).iter().filter(|(k, v)| held_level(k, v).is_some()).map(|(k, _)| *k).collect::<Vec<_>>();
        for step in [Step::Ultra, Step::Maximum] {
            assert_eq!(asks(step), ["rt_local_shadows"], "{step:?}");
            assert!(step_set(step, true).iter().any(|(k, v)| *k == "global_illumination_quality" && v == "ultra"), "{step:?}");
        }
    }
}
