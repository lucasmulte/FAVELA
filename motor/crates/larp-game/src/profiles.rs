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
}

impl Profile {
    /// From the least to the most (the menus' order).
    pub const ALL: [Profile; 6] = [Profile::Xbox360, Profile::Minimo, Profile::Low, Profile::Medium, Profile::High, Profile::Ultra];

    /// Its name in the data and in the settings file.
    pub const fn name(self) -> &'static str {
        match self {
            Profile::Xbox360 => "xbox360",
            Profile::Minimo => "minimo",
            Profile::Low => "low",
            Profile::Medium => "medium",
            Profile::High => "high",
            Profile::Ultra => "ultra",
        }
    }

    pub fn of(name: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name.trim()))
    }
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
    sections().iter().find(|s| s.profile == profile && s.series_s == series_s).map_or(&[], |s| s.values.as_slice())
}

/// The keys of the quality options: the ones a profile sets.
pub fn quality_keys() -> Vec<&'static str> {
    values(Profile::High, false).iter().map(|(key, _)| *key).collect()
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
/// `None`: no profile, "custom".
pub fn matching(series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Option<Profile> {
    Profile::ALL.into_iter().find(|profile| {
        let values = values(*profile, series_s);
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
/// console) are custom still.
pub fn follow_console(was_series_s: bool, now_series_s: bool, value_of: impl Fn(&str) -> Option<String>) -> Follow {
    if was_series_s == now_series_s {
        return Follow::Same;
    }
    let kept = value_of(KEPT_KEY);
    let kept_as = |profile: Profile| kept.as_deref().is_some_and(|text| same(text, kept_text(profile, was_series_s)));
    if let Some(profile) = matching(was_series_s, &value_of).filter(|p| !kept_as(*p)) {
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
    match follow {
        Follow::Same => None,
        Follow::Profile(_) => Some(KEPT_NONE),
        Follow::Custom | Follow::CustomRaysOff => Some(matching(now_series_s, value_of).map_or(KEPT_NONE, |p| kept_text(p, now_series_s))),
    }
}

/// Whether [`KEPT_KEY`]'s text in the file (`None`: not there) is `text`.
pub fn kept_is(file_text: Option<&str>, text: &str) -> bool {
    same(file_text.unwrap_or(KEPT_NONE), text)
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
        assert_eq!(sections().len(), 12, "six profiles for two consoles");
        assert!(quality_keys().len() > 20);
    }

    #[test]
    fn a_file_with_a_profile_s_lines_is_that_profile_and_one_line_off_is_custom() {
        for series_s in [false, true] {
            for profile in Profile::ALL {
                let lines = values(profile, series_s);
                let of = |key: &str| lines.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned());
                assert_eq!(matching(series_s, of), Some(profile), "{profile:?} {series_s}");
                // One quality option of the title's changed by hand: no
                // profile has that file.
                let (changed, was) = lines[2];
                assert!(SETTINGS.iter().any(|s| s.key == changed && s.target.in_block()), "{changed}");
                let other = SETTINGS.iter().find(|s| s.key == changed).and_then(|s| s.choices.iter().map(|c| c.text).find(|t| !same(t, was)));
                let Some(other) = other else { continue };
                let off = |key: &str| if key == changed { Some(other.to_owned()) } else { of(key) };
                assert_ne!(matching(series_s, off), Some(profile), "{profile:?} {series_s}: {changed} = {other}");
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
    fn low_and_ultra_are_the_least_and_the_most_of_what_can_be_counted() {
        // Where an option's choices are numbers in order, low has the first
        // and ultra the last.
        // (ssro_sample_count is not: its most, 8, draws vertical stripes on reflecting
        // surfaces, 10/12/2026; ultra keeps the console's own.)
        for key in ["grass_lod", "lod_scale", "water_reflection_res_x", "water_reflection_res_y"] {
            let setting = SETTINGS.iter().find(|s| s.key == key).expect("the option");
            let (least, most) = (setting.choices.first().expect("choices").text, setting.choices.last().expect("choices").text);
            for series_s in [false, true] {
                let get = |profile| values(profile, series_s).iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
                assert_eq!(get(Profile::Low), Some(least), "{key}");
                assert_eq!(get(Profile::Ultra), Some(most), "{key}");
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
        // Every profile, both ways.
        for profile in Profile::ALL {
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
        for profile in Profile::ALL {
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

    #[test]
    fn a_header_that_names_nothing_begins_no_section() {
        let sections = parse("[low.series-x]\na = 1\n[what]\nb = 2\n[high.series-s]\nc = 3 ; said\n");
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].values, [("a", "1")]);
        assert_eq!(sections[1].values, [("c", "3")]);
        assert!(sections[1].series_s && sections[1].profile == Profile::High);
    }
}
