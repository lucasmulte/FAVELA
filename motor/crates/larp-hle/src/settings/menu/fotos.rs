//! 23/12 (the owner's order): the comparison pictures in F10: beside the
//! list, the picture of the chosen option at the level it is on now, changed
//! as ‹ › go through its values and as an open list goes through its items.
//!
//! What each option shows is the launcher's table (`UI/FotosDaAjuda.cs`), and
//! so are the files (`larp_gpu::menu::fotos`). A set with a level's picture
//! missing is not shown: the column has the option's words alone.
//!
//! `LARP_F10_FOTOS=0`: no column, the menu as it was before.

use larp_core::i18n::text;
use larp_game::settings::{Setting, size_of};
use larp_gpu::menu::fotos::{Photo, Side, origin, whole};

use super::{HOME_TAB, ListOf, MY_PAD_TAB, ONLINE_TABS, Pick, State, TABS, grau, option_at, pick, preset_place, preset_row_at};
use crate::settings::Opt;

const SWITCH: &str = "LARP_F10_FOTOS";

pub(super) fn on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| larp_core::switch::asked(SWITCH) != Some(false));
    *ON
}

const OFF_ON: &[&str] = &["desligado", "ligado"];
const LOW_HIGH: &[&str] = &["baixo", "medio", "alto"];
const ENDS: &[&str] = &["baixo", "alto"];

/// Which of a set's levels an option's value is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum By {
    /// Zero is the first, any other the last.
    Zero,
    /// How far it is up its own scale ([`grau`]).
    Scale,
    /// The higher its number the less is seen.
    Down,
    /// The level whose number (these, in the levels' order) is the nearest at or over it.
    UpTo(&'static [f64]),
    /// The level whose number is the nearest at or under it, the numbers going down.
    DownTo(&'static [f64]),
    /// No level of its own is known: the picture is an example.
    Example,
}

/// The pictures of an option.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Set {
    name: &'static str,
    levels: &'static [&'static str],
    by: By,
    /// The level shown while the option's own is not known.
    first: usize,
    /// The levels' words, where the files' own are not the option's.
    words: Option<&'static [&'static str]>,
}

/// What option `key` shows.
fn set_of(key: &str) -> Option<Set> {
    let set = |name, levels: &'static [&'static str], by, first| Some(Set { name, levels, by, first, words: None });
    let switch = |name| set(name, OFF_ON, By::Zero, 1);
    let scale = |name| set(name, LOW_HIGH, By::Scale, 2);
    let ends = |name| Some(Set { name, levels: ENDS, by: By::Zero, first: 1, words: Some(OFF_ON) });
    const DETAIL: Option<&[&str]> = Some(&["menos_detalhe", "medio", "mais_detalhe"]);
    match key {
        "host_rt" => switch("raytracing"),
        "ray_reconstruction" => switch("reconstrucao"),
        "upscaler_mode" => {
            set("modo", &["nativo", "qualidade", "equilibrado", "desempenho", "ultra"], By::DownTo(&[1.0, 0.6, 0.55, 0.45, 0.0]), 1)
        }
        "upscaler" => switch("ampliacao"),
        // (The title's own render size: more or fewer dots of the same picture.)
        "scaling_mode" => Some(Set { words: Some(LOW_HIGH), ..set("resolucao", &["1080p", "1440p", "4k"], By::Scale, 2)? }),
        "resolution" => set("resolucao", &["1080p", "1440p", "4k"], By::UpTo(&[1200.0, 1600.0, f64::MAX]), 2),
        "dlss5" => switch("dlss5"),
        "hdr" => set("hdr", &["sdr", "hdr"], By::Zero, 1),
        "hdr_max_nits" => set("hdr", &["sdr", "hdr"], By::Example, 1),
        "texture_detail" | "texture_streaming_quality" | "ped_max_texture_quality" | "ped_prop_max_texture_quality"
        | "vehicle_max_texture_quality" | "weapon_max_texture_quality" => scale("texturas"),
        "directional_shadow_quality" | "rt_directional_shadows" | "shadow_soft_shadows" => scale("sombras-sol"),
        "local_shadow_quality" => scale("sombras-luzes"),
        "lod_scale" | "draw_scale" | "imposter_quality" => scale("distancia"),
        // (The size under which nothing is drawn: 0 draws all.)
        "small_cull_threshold" => Some(Set { words: DETAIL, by: By::Down, ..scale("distancia")? }),
        "grass_lod" => scale("grama"),
        "crowd_density" => scale("multidao"),
        "traffic_density" => scale("transito"),
        "rain_fix" => switch("chuva"),
        "reflection_quality" => scale("reflexos"),
        "water_quality" | "water_simulation_quality" | "water_surface_wave_sim_quality" | "water_tessellation_quality"
        | "water_lighting_quality" | "water_reflection_res_x" | "water_reflection_res_y" => scale("agua"),
        "water_reflection_ssr" => ends("agua"),
        "global_illumination_quality" => scale("luz-global"),
        "volumetrics_quality" | "volumetrics_lighting_quality" => scale("nevoa"),
        "volumetrics_raymarch_resolution_unclamped" => ends("nevoa"),
        "tree_quality" => scale("arvores"),
        "mirror_quality" => scale("espelhos"),
        "pom_quality" => scale("relevo"),
        "particle_quality" => scale("particulas"),
        "hair_simulation_quality" => scale("cabelo"),
        "subsurface_scatter_quality" => scale("pele"),
        "upscaler_sharpening" => scale("nitidez"),
        "motion_blur" | "motion_blur_limit" | "motion_blur_scale" => switch("desfoque"),
        "depth_of_field" => switch("foco"),
        "vignette" | "aim_vignette" | "dark_edges" => switch("cantos"),
        "frame_generation" => set("quadros", &["desligado", "2x", "4x"], By::UpTo(&[0.0, 2.0, f64::MAX]), 1),
        "frame_generator" => set("quadros", &["desligado", "2x", "4x"], By::Example, 1),
        "reflex" | "anti_lag" | "xell" => switch("resposta"),
        "taa" => switch("suavizacao"),
        "heat_haze" => switch("calor"),
        "first_person" => switch("primeira-pessoa"),
        "no_letterbox" => switch("barras-cinema"),
        "exposure" => set("brilho", &["escuro", "normal", "claro"], By::UpTo(&[-0.01, 0.0, f64::MAX]), 1),
        "gamma" => set("brilho", &["escuro", "normal", "claro"], By::Scale, 1),
        "ambient_light" => switch("luz-ambiente"),
        "damage_models_enabled" => switch("danos"),
        "decal_quality" => scale("marcas"),
        "deepsurface_quality" => scale("areia"),
        "fur_display_quality" => scale("pelos"),
        "alpha_transmission" => scale("luz-folhas"),
        // (Two pictures: the third came wrong and is left out.)
        "directional_screen_space_shadow_quality" => Some(Set { words: Some(ENDS), ..set("sombras-contato", &["medio", "alto"], By::Scale, 1)? }),
        "shadow_grass_shadows" => scale("sombras-grama"),
        "shadow_alpha_tinted_shadows" => switch("sombras-coloridas"),
        "shadow_long_shadows" => switch("sombras-longas"),
        "shadow_particle_shadows" => switch("sombras-fumaca"),
        "lens_flares_screen_res_div_exponent" => Some(Set { words: DETAIL, ..scale("reflexo-lente")? }),
        "vehicle_hd_count" => scale("veiculos"),
        // (Which side of the number keeps the detail is not known yet.)
        "vehicle_lod_bias" => Some(Set { words: DETAIL, by: By::Example, ..scale("veiculos")? }),
        "frame_rate" => set("limite-quadros", &["30", "60", "120"], By::UpTo(&[45.0, 90.0, f64::MAX]), 1),
        "display_mode" => set("modo-de-tela", &["cheia", "sem-borda", "janela"], By::UpTo(&[0.0, 1.0, 2.0]), 0),
        "prep_cpu_limit" => set("processador", &["50", "80", "90", "100"], By::UpTo(&[50.0, 80.0, 90.0, 100.0]), 3),
        _ if key.starts_with("tex_lod_scale_") => scale("texturas-longe"),
        _ if key.starts_with("fov_") => set("campo-de-visao", LOW_HIGH, By::Scale, 1),
        _ => None,
    }
}

/// The number an option's choice is told by: a size's height, the rest as they are.
fn number(def: &Setting, choice: usize) -> Option<f64> {
    let v = def.choices.get(choice)?.value;
    Some(if def.key == "resolution" { f64::from(size_of(v).1) } else { v })
}

/// The level of `set` option `opt` is on with `shown` chosen (none: where
/// the game's or our own value stands); `None`: not known.
fn level(set: &Set, opt: &Opt, shown: Pick) -> Option<usize> {
    let last = set.levels.len() - 1;
    let choice = grau::standing(opt, shown)?;
    let value = number(opt.def, choice)?;
    // (The game's four quality words are the three pictures' and one over them.)
    let quality = ["low", "medium", "high", "ultra"].iter().position(|q| *q == opt.def.choices[choice].text);
    match set.by {
        By::Zero => Some(if value == 0.0 { 0 } else { last }),
        By::Scale | By::Down => {
            let up = match (quality, grau::setting(opt, shown).and_then(|l| Some((l.at?, l.steps)))) {
                (Some(q), _) if last == 2 => q.min(last),
                (_, Some((at, steps))) if steps > 1 => (at * last + (steps - 1) / 2) / (steps - 1),
                _ if value == 0.0 => 0,
                _ => last,
            };
            Some(if set.by == By::Down { last - up } else { up })
        }
        By::UpTo(most) => most.iter().position(|&m| value <= m),
        By::DownTo(least) => least.iter().position(|&m| value >= m),
        By::Example => None,
    }
}

/// A level's word on the screen, by its file's name.
fn word_key(level: &str) -> String {
    format!("foto.level.{}", level.replace('-', "_"))
}

/// `set` at `at`, or its first level as an example; `None`: a picture of it is not there.
fn photo(set: &Set, at: Option<usize>, example_of: Option<&str>) -> Option<Photo> {
    if !whole(set.name, set.levels.iter().copied()) {
        return None;
    }
    let words = set.words.unwrap_or(set.levels);
    let levels = set.levels.iter().zip(words).map(|(file, word)| ((*file).to_owned(), text(&word_key(word)).to_owned())).collect();
    let from = match origin(set.name) {
        Some("criada") => "foto.from.made",
        Some("jogo") => "foto.from.game",
        _ => "foto.from.other",
    };
    let note = match example_of {
        Some(key) => format!("{} {}", text(key), text(from)),
        None if at.is_none() => format!("{} {}", text("foto.example"), text(from)),
        None => text(from).to_owned(),
    };
    Some(Photo { set: set.name.to_owned(), levels, at: at.unwrap_or(set.first), known: at.is_some(), note })
}

/// The preset's line: the shadows at the step's level (from High on, the best picture).
fn preset_photo(s: &State) -> Option<Photo> {
    let (at, n) = preset_place(s);
    photo(&set_of("directional_shadow_quality")?, (at < n).then(|| at.min(2)), Some("foto.preset"))
}

/// The option the picture is of, and the value it is at now: the open
/// list's item, the one being chosen, or the one set.
fn chosen(s: &State) -> Option<(usize, Pick)> {
    if let Some(list) = &s.menu.list {
        return match list.of {
            ListOf::Setting(o) => Some((o, pick(list.chosen))),
            _ => None,
        };
    }
    let o = option_at(s)?;
    Some((o, s.menu.edit.map_or(s.opts[o].wanted, pick)))
}

/// The column beside the list.
pub(super) fn side(s: &State) -> Option<Side> {
    let tab = s.menu.tab;
    if !on() || tab == MY_PAD_TAB {
        return None;
    }
    let icon = TABS.get(tab).or_else(|| ONLINE_TABS.get(tab.checked_sub(TABS.len())?)).map_or(TABS[HOME_TAB].1, |t| t.1);
    let photo = if preset_row_at(s) == Some(0) {
        preset_photo(s)
    } else {
        chosen(s).and_then(|(o, shown)| {
            let opt = &s.opts[o];
            let set = set_of(opt.def.key)?;
            photo(&set, level(&set, opt, shown), None)
        })
    };
    Some(Side { icon, photo })
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_game::settings::SETTINGS;

    fn opt(key: &str) -> Opt {
        let def = SETTINGS.iter().find(|d| d.key == key).unwrap_or_else(|| panic!("{key}"));
        Opt { def, wanted: None, running: None, queued: None, title: None, env: None }
    }

    /// The level option `key` has at its choice `text`, by its file's name.
    fn at(key: &str, text: &str) -> &'static str {
        let o = opt(key);
        let i = o.def.choices.iter().position(|c| c.text == text).unwrap_or_else(|| panic!("{key} {text}"));
        let set = set_of(key).unwrap();
        set.levels[level(&set, &o, Some(i)).unwrap_or_else(|| panic!("{key} {text}"))]
    }

    #[test]
    fn each_value_shows_its_own_picture() {
        for (key, text, level) in [
            ("host_rt", "off", "desligado"),
            ("host_rt", "on", "ligado"),
            ("directional_shadow_quality", "low", "baixo"),
            ("directional_shadow_quality", "medium", "medio"),
            ("directional_shadow_quality", "high", "alto"),
            ("directional_shadow_quality", "ultra", "alto"),
            ("upscaler_mode", "native", "nativo"),
            ("upscaler_mode", "quality", "qualidade"),
            ("upscaler_mode", "balanced", "equilibrado"),
            ("upscaler_mode", "performance", "desempenho"),
            ("upscaler_mode", "ultra performance", "ultra"),
            ("texture_detail", "full", "alto"),
            ("texture_detail", "1 level down", "medio"),
            ("texture_detail", "2 levels down", "baixo"),
            ("crowd_density", "0%", "baixo"),
            ("crowd_density", "50%", "medio"),
            ("crowd_density", "150%", "alto"),
            ("resolution", "3840x2160", "4k"),
            ("resolution", "2560x1440", "1440p"),
            ("resolution", "1920x1200", "1080p"),
            ("frame_rate", "30", "30"),
            ("frame_rate", "60", "60"),
            ("frame_rate", "120", "120"),
            ("exposure", "-0.5", "escuro"),
            ("exposure", "0.0", "normal"),
            ("exposure", "+0.25", "claro"),
            ("frame_generation", "off", "desligado"),
            ("frame_generation", "2x", "2x"),
            ("frame_generation", "4x", "4x"),
            ("frame_generation", "dynamic", "4x"),
            ("display_mode", "fullscreen", "cheia"),
            ("display_mode", "windowed", "janela"),
            ("prep_cpu_limit", "80%", "80"),
            ("water_reflection_ssr", "on", "alto"),
            ("reflex", "boost", "ligado"),
        ] {
            assert_eq!(at(key, text), level, "{key} = {text}");
        }
        // The more its number, the less is seen: its least shows the most.
        let o = opt("small_cull_threshold");
        let set = set_of("small_cull_threshold").unwrap();
        let levels: Vec<usize> = (0..o.def.choices.len()).filter_map(|i| level(&set, &o, Some(i))).collect();
        let by = |i: usize| o.def.choices[i].value;
        assert!((1..levels.len()).all(|i| (by(i) > by(i - 1)) == (levels[i] <= levels[i - 1]) || levels[i] == levels[i - 1]), "{levels:?}");
        // The game's own value, not known: an example, and said to be one.
        let o = opt("directional_shadow_quality");
        assert_eq!(level(&set_of(o.def.key).unwrap(), &o, None), None);
    }

    /// Every option of the table is one there is, its level at each of its
    /// choices is one of its set's, and every word it says is in both languages.
    #[test]
    fn the_table_is_whole() {
        let (pt, en) = (include_str!("../../../../../locales/pt-BR.json"), include_str!("../../../../../locales/en.json"));
        let mut n = 0;
        for def in SETTINGS {
            let Some(set) = set_of(def.key) else { continue };
            n += 1;
            assert!(set.first < set.levels.len(), "{}", def.key);
            assert!(set.words.is_none_or(|w| w.len() == set.levels.len()), "{}", def.key);
            for word in set.words.unwrap_or(set.levels) {
                let key = format!("\"{}\":", word_key(word));
                assert!(pt.contains(&key) && en.contains(&key), "{key}");
            }
            let o = opt(def.key);
            for i in 0..def.choices.len() {
                let l = level(&set, &o, Some(i));
                assert!(l.map_or(set.by == By::Example, |l| l < set.levels.len()), "{} {}", def.key, def.choices[i].text);
            }
        }
        assert!(n >= 80, "{n} options have pictures");
        for key in ["foto.from.made", "foto.from.game", "foto.from.other", "foto.example", "foto.preset"] {
            let key = format!("\"{key}\":");
            assert!(pt.contains(&key) && en.contains(&key), "{key}");
        }
    }
}
