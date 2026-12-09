//! Quality profiles (Motor FAVELA, 09/12/2026): low, medium, high and ultra,
//! for each console the layer can be (Series X, Series S). A profile is a
//! value for every quality option of the settings file
//! ([`crate::settings::SETTINGS`]); the data is `perfis-qualidade.ini`, beside
//! this file, which the launcher reads as well (the settings file's own
//! grammar). Changing one option by hand leaves no profile matching:
//! "custom".
//!
//! Approved by the user on 09/12/2026: low is everything at its least and no
//! ray tracing; medium is the console's own with ray tracing off and shadows
//! and volumetrics a step lower; high is exactly the console's own; ultra is
//! everything at its most with ray tracing on the card's RT Cores.

use std::sync::OnceLock;

use crate::settings::SETTINGS;

/// The data, as shipped.
pub const DATA: &str = include_str!("perfis-qualidade.ini");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Low,
    Medium,
    High,
    Ultra,
}

impl Profile {
    pub const ALL: [Profile; 4] = [Profile::Low, Profile::Medium, Profile::High, Profile::Ultra];

    /// Its name in the data and in the settings file.
    pub const fn name(self) -> &'static str {
        match self {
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
        assert_eq!(sections().len(), 8, "four profiles for two consoles");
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
        for key in ["grass_lod", "lod_scale", "ssro_sample_count", "water_reflection_res_x", "water_reflection_res_y"] {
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

    #[test]
    fn names_are_read_whatever_their_case_and_others_are_none() {
        assert_eq!(Profile::of(" High "), Some(Profile::High));
        assert_eq!(Profile::of("ULTRA"), Some(Profile::Ultra));
        assert_eq!(Profile::of("custom"), None);
        assert_eq!(console_name(true), "series-s");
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
