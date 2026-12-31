//! The steps under a value: which rows go up and down a scale, how much each of their choices is, and where the value stands. The steps are the
//! row's own choices, put in order by how much each is (a table may list them from the most to the least): more of them full is always more.
//! (From FAVELA's older engine, `larp-hle` `settings/menu/grau.rs` and `larp-gpu` `menu/look.rs`, GPL-3.0-or-later.)
use crate::panels::f1::Opt;
use crate::panels::f1::base::game::settings::{Choice, Setting, Target, size_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Grau {
    pub(super) passos: usize,
    /// The step the value is on; none: it is on none of them, or is not known.
    pub(super) em: Option<usize>,
    /// It is the game's own value, not one that was chosen.
    pub(super) contorno: bool,
}

/// How much a choice is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Vale {
    Numero,
    /// The higher its number the less it is (levels taken down).
    Menos,
    /// Its number; zero is no step of the scale (automatic, the monitor's).
    ZeroForaDaEscala,
    /// Its number; zero is no limit: the most.
    ZeroEOMais,
    /// Its number under this one; from it on, modes that are no step.
    Abaixo(u32),
    /// The part its text says (`2/3`).
    Parte,
    /// The pixels of a size.
    Pontos,
}

/// The options that are a scale, besides those of the game's four quality levels.
const ESCALAS: &[(&str, Vale)] = &[
    ("fov_third_on_foot", Vale::Numero),
    ("fov_third_vehicle", Vale::Numero),
    ("fov_first_on_foot", Vale::Numero),
    ("fov_first_vehicle", Vale::Numero),
    ("crowd_density", Vale::Numero),
    ("traffic_density", Vale::Numero),
    ("draw_scale", Vale::Numero),
    ("resolution", Vale::Pontos),
    ("frame_rate", Vale::Numero),
    ("upscaler_mode", Vale::Numero),
    ("upscaler_sharpening", Vale::Numero),
    ("neural_rendering_scale", Vale::Numero),
    ("exposure", Vale::Numero),
    ("ambient_light", Vale::Numero),
    ("frame_generation", Vale::Abaixo(100)),
    ("frame_generation_target", Vale::ZeroForaDaEscala),
    ("reflex", Vale::Numero),
    ("frame_warp_reach", Vale::Numero),
    ("anti_lag_max_fps", Vale::ZeroEOMais),
    ("texture_detail", Vale::Menos),
    ("scaling_mode", Vale::Parte),
    ("motion_blur_limit", Vale::Numero),
    ("motion_blur_scale", Vale::Numero),
    ("gamma", Vale::Numero),
    ("sync_interval", Vale::Numero),
    ("desired_fps", Vale::Numero),
    ("graphics_quality_preset", Vale::Numero),
    ("decoration_resolution_shift", Vale::Menos),
    ("directional_screen_space_shadow_quality", Vale::Numero),
    ("grass_lod", Vale::Numero),
    ("lod_scale", Vale::Numero),
    ("tex_lod_scale_global", Vale::Numero),
    ("tex_lod_scale_mat_high", Vale::Numero),
    ("tex_lod_scale_mat_med", Vale::Numero),
    ("tex_lod_scale_mat_low", Vale::Numero),
    ("tex_lod_scale_buildings", Vale::Numero),
    ("tex_lod_scale_objects", Vale::Numero),
    ("tex_lod_scale_hd", Vale::Numero),
    ("tex_lod_scale_orphan_hd", Vale::Numero),
    ("tex_lod_scale_lod", Vale::Numero),
    ("tex_lod_scale_slod1", Vale::Numero),
    ("tex_lod_scale_slod2", Vale::Numero),
    ("tex_lod_scale_slod3", Vale::Numero),
    ("tex_lod_scale_slod4", Vale::Numero),
    ("small_cull_threshold", Vale::Numero),
    ("max_tex_upgrades_per_frame", Vale::Numero),
    ("lens_flares_screen_res_div_exponent", Vale::Menos),
    ("sharpen_intensity", Vale::Numero),
    ("ssro_sample_count", Vale::Numero),
    ("vehicle_lod_bias", Vale::Numero),
    ("vehicle_hd_count", Vale::Numero),
    ("water_reflection_res_x", Vale::Numero),
    ("water_reflection_res_y", Vale::Numero),
    ("world_height_shadow_quality", Vale::Numero),
    ("manual_mip_bias", Vale::Numero),
];

/// The picture's presets, from the least to the most; two are as much as each other, and "custom" is none of them.
const PREDEFINICOES: [&[&str]; 5] = [&["low"], &["medium"], &["high"], &["veryhigh"], &["ultra", "max"]];

fn vale(def: &Setting) -> Option<Vale> {
    let das_qualidades = || def.choices.iter().map(|c| c.text).eq(["low", "medium", "high", "ultra"]).then_some(Vale::Numero);
    // (One added since, whose choices are all numbers.)
    let dos_numeros = || das_palavras(&def.choices.iter().map(|c| c.text.to_owned()).collect::<Vec<_>>(), 0, false).map(|_| Vale::Numero);
    ESCALAS.iter().find(|(chave, _)| *chave == def.key).map(|e| e.1).or_else(das_qualidades).or_else(dos_numeros)
}

/// How much `c` is; none: it is no step of the scale.
fn quanto(vale: Vale, c: &Choice) -> Option<f64> {
    let v = c.value;
    match vale {
        Vale::Numero => Some(v),
        Vale::Menos => Some(-v),
        Vale::ZeroForaDaEscala => (v != 0.0).then_some(v),
        Vale::ZeroEOMais => Some(if v == 0.0 { f64::INFINITY } else { v }),
        Vale::Abaixo(limite) => (v < f64::from(limite)).then_some(v),
        Vale::Parte => {
            let (a, b) = c.text.split_once('/')?;
            Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)
        }
        Vale::Pontos => {
            let (w, h) = size_of(v);
            Some(f64::from(w) * f64::from(h))
        }
    }
}

/// The scale of choices that are `quanto`, with the value at choice `em`.
fn escala(quanto: &[Option<f64>], em: Option<usize>, contorno: bool) -> Grau {
    let meu = em.and_then(|em| quanto.get(em).copied().flatten());
    Grau { passos: quanto.iter().flatten().count(), em: meu.map(|m| quanto.iter().flatten().filter(|a| **a < m).count()), contorno }
}

/// The steps of an option of the settings: with nothing chosen, where the game's own value stands, if that is known and one of the choices.
pub(super) fn da_opcao(opt: &Opt) -> Option<Grau> {
    let vale = vale(opt.def)?;
    let quantos: Vec<Option<f64>> = opt.def.choices.iter().map(|c| quanto(vale, c)).collect();
    Some(escala(&quantos, em(opt), opt.env.is_none() && opt.wanted.is_none()))
}

/// The choice an option stands on.
fn em(opt: &Opt) -> Option<usize> {
    let choices = opt.def.choices;
    let que_vale = |v: f64| choices.iter().position(|c| (c.value - v).abs() < 1e-4);
    match (&opt.env, opt.wanted) {
        (Some((_, v)), _) => que_vale(*v),
        (None, Some(i)) => Some(i),
        (None, None) => do_motor(opt.def.target, choices).or_else(|| opt.title.and_then(que_vale)),
    }
}

/// The engine's own value of an option of its own, as a choice.
fn do_motor(target: Target, choices: &[Choice]) -> Option<usize> {
    let nosso = target.layer_default()?;
    let nosso = nosso.strip_suffix(" EV").unwrap_or(nosso);
    choices.iter().position(|c| c.text.eq_ignore_ascii_case(nosso))
}

/// The steps of the picture's presets.
pub(super) fn das_predefinicoes(valores: &[(&str, &str)], em: usize) -> Grau {
    let quantos: Vec<Option<f64>> = valores.iter().map(|(v, _)| PREDEFINICOES.iter().position(|p| p.contains(v)).map(|n| n as f64)).collect();
    let mut passos: Vec<f64> = quantos.iter().flatten().copied().collect();
    passos.sort_by(f64::total_cmp);
    passos.dedup();
    let meu = quantos.get(em).copied().flatten();
    Grau { passos: passos.len(), em: meu.and_then(|m| passos.iter().position(|p| *p == m)), contorno: false }
}

/// The number a value says, with its measure: `75%`, `0,75×`, `× 1.25`, `+25%`, `600 ms`; none: it says something else.
fn numero(texto: &str) -> Option<(f64, String)> {
    let texto = texto.trim();
    if let Some(vezes) = texto.strip_prefix('\u{d7}') {
        return numero(vezes).filter(|n| n.1.is_empty()).map(|n| (n.0, "\u{d7}".to_owned()));
    }
    let fim = texto.char_indices().find(|(_, c)| !(c.is_ascii_digit() || matches!(c, ',' | '.' | '-' | '+' | '\u{2212}'))).map_or(texto.len(), |(i, _)| i);
    let (n, depois) = texto.split_at(fim);
    let depois = depois.trim();
    let medidas = ["", "%", "\u{d7}", "x", "s", "ms", "FPS", "fps", "nits", "MiB", "MB", "GB", "\u{b0}"];
    let n = n.replace(',', ".").replace('\u{2212}', "-").parse().ok()?;
    medidas.contains(&depois).then(|| (n, depois.to_owned()))
}

/// The steps of a row by the words of its values: they are a scale where all of them are numbers of one measure, three or more (and in order, where they
/// are numbers alone).
/// `em`: the value it has; `contorno`: that one is what the row is by itself, not chosen.
pub(super) fn das_palavras(valores: &[String], em: usize, contorno: bool) -> Option<Grau> {
    if valores.len() < 3 {
        return None;
    }
    let lidos: Vec<(f64, String)> = valores.iter().map(|v| numero(v)).collect::<Option<_>>()?;
    let medida = lidos.iter().map(|l| l.1.as_str()).find(|m| !m.is_empty()).unwrap_or_default();
    let mesma = lidos.iter().all(|(n, m)| m == medida || m.is_empty() && *n == 0.0);
    let quantos: Vec<Option<f64>> = lidos.iter().map(|l| Some(l.0)).collect();
    let em_ordem = lidos.windows(2).all(|p| p[0].0 < p[1].0) || lidos.windows(2).all(|p| p[0].0 > p[1].0);
    (mesma && (em_ordem || !medida.is_empty())).then(|| escala(&quantos, Some(em), contorno))
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::panels::f1::base::game::settings::SETTINGS;

    fn opcao(chave: &str) -> Opt {
        let def = SETTINGS.iter().find(|d| d.key == chave).unwrap_or_else(|| panic!("{chave}"));
        Opt { def, wanted: None, running: None, title: None, env: None, ready: true }
    }

    fn em(chave: &str, texto: &str) -> (usize, Option<usize>) {
        let mut o = opcao(chave);
        o.wanted = o.def.choices.iter().position(|c| c.text == texto);
        assert!(o.wanted.is_some(), "{chave} {texto}");
        let g = da_opcao(&o).unwrap();
        assert!(!g.contorno);
        (g.passos, g.em)
    }

    #[test]
    fn more_is_always_more_steps() {
        assert_eq!(em("directional_shadow_quality", "low"), (4, Some(0)));
        assert_eq!(em("directional_shadow_quality", "ultra"), (4, Some(3)));
        let (passos, inteiro) = em("texture_detail", "full");
        assert_eq!(inteiro, Some(passos - 1));
        assert_eq!(em("scaling_mode", "1/1").1, Some(em("scaling_mode", "1/1").0 - 1));
        assert_eq!(em("crowd_density", "0%").1, Some(0));
        assert!(da_opcao(&opcao("upscaler")).is_none() && da_opcao(&opcao("language")).is_none());
    }

    #[test]
    fn the_games_own_value_is_an_outline() {
        let mut o = opcao("directional_shadow_quality");
        assert_eq!(da_opcao(&o), Some(Grau { passos: 4, em: None, contorno: true }));
        o.title = Some(o.def.choices[2].value);
        assert_eq!(da_opcao(&o), Some(Grau { passos: 4, em: Some(2), contorno: true }));
        o.env = Some(("low".to_owned(), o.def.choices[0].value));
        assert_eq!(da_opcao(&o), Some(Grau { passos: 4, em: Some(0), contorno: false }));
    }

    #[test]
    fn numbers_in_order_are_a_scale_and_other_words_are_none() {
        let de = |v: &[&str], em| das_palavras(&v.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>(), em, false).map(|g| (g.passos, g.em));
        assert_eq!(de(&["0%", "50%", "100%"], 1), Some((3, Some(1))));
        assert_eq!(de(&["2×", "1×", "0,5×"], 0), Some((3, Some(2))));
        assert_eq!(de(&["0", "300 ms", "600 ms", "1000 ms"], 3), Some((4, Some(3))));
        assert_eq!(de(&["100%", "85%", "125%", "150%"], 0), Some((4, Some(1))));
        assert_eq!(de(&["\u{d7} 0.5", "\u{d7} 1.0", "\u{d7} 1.25"], 2), Some((3, Some(2))));
        for nenhuma in [&["ligado", "desligado"][..], &["1", "2"], &["F3", "F4", "F5"], &["12:00", "13:00", "14:00"], &["1", "3", "2"], &["10%", "20 ms", "30%"], &["automático", "1", "2"]] {
            assert_eq!(de(nenhuma, 0), None, "{nenhuma:?}");
        }
    }

    #[test]
    fn the_presets_go_from_the_least_to_the_most() {
        let valores = [("custom", ""), ("ultra", ""), ("low", ""), ("medium", ""), ("high", ""), ("veryhigh", ""), ("max", "")];
        let em: Vec<_> = (0..valores.len()).map(|i| das_predefinicoes(&valores, i).em).collect();
        assert_eq!(em, [None, Some(4), Some(0), Some(1), Some(2), Some(3), Some(4)]);
    }
}
