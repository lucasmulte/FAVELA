//! The comparison picture of the row picked, beside the menu: one scene from one camera, a picture for each level, changed as the row's value is, also
//! while a list of values is open. (FAVELA's older engine, `larp-hle` `settings/menu/fotos.rs` and `larp-gpu` `menu/fotos.rs`, GPL-3.0-or-later.)
//!
//! The pictures are the very files the launcher has, `name-level.jpg` (or `.png`), in `ajudas` of the menu's folder of art; `LARP_AJUDAS_ART` names
//! another. A set with a level's picture missing is not shown, and without the folder the menu is as it was. None is read or made to size by who
//! paints the menu: a thread does it, which is gone once nothing is asked for. `LARP_F10_FOTOS=0`: no pictures.
use super::super::*;
use super::{arte, desenho};
use crate::panels::f1::base::core::i18n;
use crate::panels::f1::base::game::settings::size_of;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

const SWITCH: &str = "LARP_F10_FOTOS";

const OFF_ON: &[&str] = &["desligado", "ligado"];
const LOW_HIGH: &[&str] = &["baixo", "medio", "alto"];
const ENDS: &[&str] = &["baixo", "alto"];

/// Which of a set's levels an option's value is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum By {
    /// Zero is the first, any other the last.
    Zero,
    /// Zero is the last, any other the first.
    NotZero,
    /// The level at the place its value's name has among these.
    Named(&'static [&'static str]),
    /// How far it is up its own scale ([`quanto`]).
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
        "host_rt" | "ray_tracing" => switch("raytracing"),
        "ray_reconstruction" => switch("reconstrucao"),
        "upscaler_mode" => {
            set("modo", &["nativo", "qualidade", "equilibrado", "desempenho", "ultra"], By::DownTo(&[1.0, 0.6, 0.55, 0.45, 0.0]), 1)
        }
        "upscaler" => switch("ampliacao"),
        // (The title's own render size: more or fewer dots of the same picture.)
        "scaling_mode" => Some(Set { words: Some(LOW_HIGH), ..set("resolucao", &["1080p", "1440p", "4k"], By::Scale, 2)? }),
        "resolution" => set("resolucao", &["1080p", "1440p", "4k"], By::UpTo(&[1200.0, 1600.0, f64::MAX]), 2),
        "dlss5" | "neural_rendering" => switch("dlss5"),
        "hdr" => set("hdr", &["sdr", "hdr"], By::Zero, 1),
        "hdr_max_nits" | "hdr_paper_white" | "hdr_peak_brightness" => set("hdr", &["sdr", "hdr"], By::Example, 1),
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
        // (Its number is how many are made to each: 2x makes one.)
        "frame_generation" => set("quadros", &["desligado", "2x", "4x"], By::UpTo(&[0.0, 1.0, f64::MAX]), 1),
        "frame_generator" => set("quadros", &["desligado", "2x", "4x"], By::Example, 1),
        "reflex" => switch("resposta"),
        "taa" => switch("suavizacao"),
        "heat_haze" => switch("calor"),
        "first_person" => switch("primeira-pessoa"),
        // (The pictures are of an option that takes the bars away; the row here says whether they are there.)
        "cutscene_bars" => Some(Set { by: By::NotZero, words: Some(&["ligado", "desligado"]), ..switch("barras-cinema")? }),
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
        "display_mode" => set("modo-de-tela", &["cheia", "sem-borda", "janela"], By::Named(&["fullscreen", "borderless", "windowed"]), 1),
        _ if key.starts_with("tex_lod_scale_") => scale("texturas-longe"),
        _ if key.starts_with("fov_") || key == "first_person_fov" => set("campo-de-visao", LOW_HIGH, By::Scale, 1),
        _ => None,
    }
}

/// A choice of a row: its word in the files and its number, if it has one.
type Escolha = (&'static str, Option<f64>);

/// How much a choice is, for the scales: more is always more seen.
fn quanto(chave: &str, (texto, numero): Escolha) -> Option<f64> {
    let n = numero?;
    Some(match chave {
        "texture_detail" | "lens_flares_screen_res_div_exponent" => -n,
        "scaling_mode" => {
            let (a, b) = texto.split_once('/')?;
            a.parse::<f64>().ok()? / b.parse::<f64>().ok()?
        }
        _ => n,
    })
}

/// The level of `set` that `esta` is, among all its row's choices; `None`: not known.
fn level(set: &Set, chave: &str, todas: &[Escolha], esta: usize) -> Option<usize> {
    let last = set.levels.len() - 1;
    let (texto, numero) = *todas.get(esta)?;
    let zero = numero.map_or(matches!(texto, "off" | "0"), |n| n == 0.0);
    let numero = if chave == "resolution" { numero.map(|n| f64::from(size_of(n).1)) } else { numero };
    match set.by {
        By::Zero => Some(if zero { 0 } else { last }),
        By::NotZero => Some(if zero { last } else { 0 }),
        By::Named(nomes) => nomes.iter().position(|n| *n == texto),
        By::Scale | By::Down => {
            // (The game's four quality words are the three pictures' and one over them.)
            let quality = ["low", "medium", "high", "ultra"].iter().position(|q| *q == texto);
            let up = match quality {
                Some(q) if last == 2 => q.min(last),
                _ => {
                    let meu = quanto(chave, todas[esta])?;
                    let mut passos: Vec<f64> = todas.iter().filter_map(|e| quanto(chave, *e)).collect();
                    passos.sort_by(f64::total_cmp);
                    passos.dedup();
                    let at = passos.iter().position(|p| *p == meu)?;
                    if passos.len() > 1 { (at * last + (passos.len() - 1) / 2) / (passos.len() - 1) } else { last }
                }
            };
            Some(if set.by == By::Down { last - up } else { up })
        }
        By::UpTo(most) => most.iter().position(|&m| numero.is_some_and(|n| n <= m)),
        By::DownTo(least) => least.iter().position(|&m| numero.is_some_and(|n| n >= m)),
        By::Example => None,
    }
}

/// The picture of the row picked, as it is painted.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Foto {
    /// The files of the levels, and their words.
    pub(super) arquivos: Vec<String>,
    pub(super) palavras: Vec<String>,
    pub(super) at: usize,
    /// The row is on that level; else it is an example.
    pub(super) sabida: bool,
    pub(super) nota: String,
    /// A line of its own over that one; empty: none.
    pub(super) titulo: String,
    /// Its height over its width.
    pub(super) razao: f32,
}

/// A level's word on the screen, by its file's name.
fn word_key(level: &str) -> String {
    format!("foto.level.{}", level.replace('-', "_"))
}

/// Whether the level is the choice's very own, for the sets whose levels are numbers: 80 frames are neither of the pictures' 60 and 120, and the
/// nearest one is an example then.
fn e_o_mesmo(set: &Set, at: usize, numero: Option<f64>) -> bool {
    match set.name {
        "limite-quadros" => numero == set.levels[at].parse().ok(),
        // (Two and four frames for one of the game's; the picture of none is of none.)
        "quadros" => numero == [0.0, 1.0, 3.0].get(at).copied(),
        _ => true,
    }
}

fn foto(set: &Set, at: Option<usize>, sabida: bool) -> Foto {
    let words = set.words.unwrap_or(set.levels);
    let de = i18n::text(match origem(set.name) {
        Some("criada") => "foto.from.made",
        Some("jogo") => "foto.from.game",
        _ => "foto.from.other",
    });
    Foto {
        arquivos: set.levels.iter().map(|level| format!("{}-{level}", set.name)).collect(),
        palavras: words.iter().map(|w| i18n::text(&word_key(w)).to_owned()).collect(),
        at: at.unwrap_or(set.first),
        sabida,
        nota: if sabida { de.to_owned() } else { format!("{} {de}", i18n::text("foto.example")) },
        titulo: String::new(),
        razao: 9.0 / 16.0,
    }
}

/// The key of a row, its choices, and the one shown (`indo`: the place in the open list).
fn da_linha(s: &State, item: Item, indo: Option<usize>) -> Option<(&'static str, Vec<Escolha>, Option<usize>)> {
    match item {
        Item::Opt(o) => {
            let opt = &s.opts[o];
            let todas: Vec<Escolha> = opt.def.choices.iter().map(|c| (c.text, Some(c.value))).collect();
            // (The first of the list is the row's default.)
            let pedida = match (indo, &opt.env) {
                (Some(k), _) => k.checked_sub(1),
                (None, Some((_, v))) => opt.def.choices.iter().position(|c| c.value == *v),
                (None, None) => opt.wanted,
            };
            let usual = || opt.title.and_then(|v| opt.def.choices.iter().position(|c| c.value == v));
            Some((opt.def.key, todas, pedida.or_else(usual)))
        }
        Item::Start(i) => {
            let start = &super::super::super::extra::STARTS[i];
            let agora = indo.unwrap_or_else(|| super::super::super::extra::current(s, i));
            Some((start.key, start.values.iter().map(|(v, _)| (*v, v.parse().ok())).collect(), Some(agora)))
        }
        Item::Neural("enabled") => {
            let agora = indo.unwrap_or_else(|| super::super::super::neural::row("enabled").at);
            Some(("dlss5", vec![("off", Some(0.0)), ("on", Some(1.0)), ("force", Some(2.0))], Some(agora)))
        }
        _ => None,
    }
}

/// What the menu shows beside the row picked; none: nothing.
pub(super) fn agora(s: &State) -> Option<Foto> {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var(SWITCH).map_or(true, |v| v.trim() != "0"));
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let lista = rows(&tabs[tab]);
    let item = *lista.get(s.menu.look.row.get(tab).copied().unwrap_or(0).min(lista.len().saturating_sub(1)))?;
    if let Some(desenho) = desenho::da_linha(item) {
        return Some(desenho);
    }
    if !*ON || HA.is_empty() {
        return None;
    }
    // The whole preset: the sun's shadows at its step, from High on the best of them. (Changed by hand it is none: an example.)
    if let Item::Start(i) = item
        && super::super::super::picture::is_preset(i)
    {
        let set = set_of("directional_shadow_quality")?;
        let passo = s.menu.look.choosing.unwrap_or_else(|| super::super::super::extra::current(s, i));
        let mut foto = foto(&set, passo.checked_sub(1).map(|n| n.saturating_sub(1).min(2)), true);
        (foto.sabida, foto.nota) = (passo > 0, format!("{} {}", i18n::text("foto.preset"), foto.nota));
        return Some(foto);
    }
    let (chave, todas, esta) = da_linha(s, item, s.menu.look.choosing)?;
    let set = set_of(chave)?;
    if !set.levels.iter().all(|level| HA.contains(&format!("{}-{level}", set.name))) {
        return None;
    }
    let nivel = esta.and_then(|i| Some((level(&set, chave, &todas, i)?, todas[i].1)));
    Some(foto(&set, nivel.map(|n| n.0), nivel.is_some_and(|(at, numero)| e_o_mesmo(&set, at, numero))))
}

// ------------------------------------------------------------------ the files

fn pasta() -> Option<PathBuf> {
    let dita = std::env::var_os("LARP_AJUDAS_ART").filter(|v| !v.is_empty()).map(PathBuf::from);
    dita.or_else(|| Some(arte::pasta()?.join("ajudas")))
}

/// The pictures there are, by their files' names without the ending: the folder is looked at once.
static HA: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let nomes = |pasta: PathBuf| -> HashSet<String> {
        let arquivos = std::fs::read_dir(pasta).into_iter().flatten().flatten();
        let nome = |f: std::fs::DirEntry| {
            let nome = f.file_name().into_string().ok()?;
            Some(nome.strip_suffix(".jpg").or_else(|| nome.strip_suffix(".png"))?.to_owned())
        };
        arquivos.filter_map(nome).collect()
    };
    pasta().map(nomes).unwrap_or_default()
});

/// Looks at the folder, so that the first opening waits for no disk.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn prepara() {
    LazyLock::force(&HA);
}

/// Where the set is from, by the list beside the pictures (`origem.tsv`: `criada`, made to explain, or `jogo`, of the game).
fn origem(set: &str) -> Option<&'static str> {
    static LISTA: LazyLock<String> = LazyLock::new(|| pasta().and_then(|p| std::fs::read_to_string(p.join("origem.tsv")).ok()).unwrap_or_default());
    LISTA.trim_start_matches('\u{feff}').lines().find_map(|l| {
        let (nome, de) = l.split_once('\t')?;
        (nome == set).then(|| de.trim())
    })
}

/// Pixels as the menu's are: red, green, blue, and all of it covered.
pub(super) type Pixels = Arc<Vec<[u8; 4]>>;
pub(super) type Tamanho = (u32, u32);

/// `bgra` of `de` made `para`: the mean of the pixels each one covers, whole ones; a larger one repeats them.
fn no_tamanho(bgra: &[u8], de: Tamanho, para: Tamanho) -> Vec<[u8; 4]> {
    let faixa = |at: u32, de: u32, para: u32| {
        let a = u64::from(at) * u64::from(de) / u64::from(para);
        let b = (u64::from(at + 1) * u64::from(de)).div_ceil(u64::from(para));
        a as usize..(b.max(a + 1) as usize).min(de as usize)
    };
    let mut saida = Vec::with_capacity(para.0 as usize * para.1 as usize);
    for y in 0..para.1 {
        for x in 0..para.0 {
            let (linhas, colunas) = (faixa(y, de.1, para.1), faixa(x, de.0, para.0));
            let quantos = (linhas.len() * colunas.len()) as u32;
            let mut soma = [0u32; 3];
            for v in linhas {
                for u in colunas.clone() {
                    let p = (v * de.0 as usize + u) * 4;
                    for (s, c) in soma.iter_mut().zip([p + 2, p + 1, p]) {
                        *s += u32::from(bgra[c]);
                    }
                }
            }
            let [r, g, b] = soma.map(|s| ((s + quantos / 2) / quantos) as u8);
            saida.push([r, g, b, 0xff]);
        }
    }
    saida
}

fn le(pasta: &Path, nome: &str, para: Tamanho) -> Option<Pixels> {
    let arquivo = ["jpg", "png"].iter().map(|fim| pasta.join(format!("{nome}.{fim}"))).find(|a| a.is_file())?;
    let lida = crate::achievements::picture_file(&arquivo).filter(|(w, h, texels)| *w > 0 && *h > 0 && texels.len() >= *w as usize * *h as usize * 4);
    if lida.is_none() {
        tracing::warn!("menu: the comparison picture {nome} cannot be read");
    }
    let (w, h, texels) = lida?;
    Some(Arc::new(no_tamanho(&texels, (w, h), para)))
}

type Feita = ((String, Tamanho), Option<Pixels>);

#[derive(Default)]
struct Mesa {
    /// What is wanted, the first now and the others in case they are next.
    pedidas: Vec<(String, Tamanho)>,
    feitas: Vec<Feita>,
    /// The one on the screen: the menu is painted again for it alone.
    na_tela: Option<(String, Tamanho)>,
    trabalha: bool,
}

/// How many are kept.
const GUARDA: usize = 8;
static MESA: Mutex<Mesa> = Mutex::new(Mesa { pedidas: Vec::new(), feitas: Vec::new(), na_tela: None, trabalha: false });

fn mesa() -> std::sync::MutexGuard<'static, Mesa> {
    MESA.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The picture of the level shown at `para` pixels, if it was read already; else it is on its way, and the menu is painted again when it is there.
pub(super) fn pronta(foto: &Foto, para: Tamanho) -> Option<Pixels> {
    let quer = (foto.arquivos.get(foto.at)?.clone(), para);
    let mut m = mesa();
    let tem = m.feitas.iter().find(|f| f.0 == quer).map(|f| f.1.clone());
    let faltam = std::iter::once(&quer.0).chain(&foto.arquivos).map(|n| (n.clone(), para)).filter(|q| !m.feitas.iter().any(|f| f.0 == *q));
    let mut pedidas: Vec<(String, Tamanho)> = faltam.collect();
    pedidas.dedup();
    (m.pedidas, m.na_tela) = (pedidas, Some(quer));
    if !m.pedidas.is_empty() && !m.trabalha {
        m.trabalha = std::thread::Builder::new().name("favela-fotos".into()).spawn(trabalha).is_ok();
    }
    tem.flatten()
}

fn trabalha() {
    let pasta = pasta().unwrap_or_default();
    loop {
        let quer = {
            let mut m = mesa();
            if m.pedidas.is_empty() {
                m.trabalha = false;
                return;
            }
            let quer = m.pedidas.remove(0);
            if m.feitas.iter().any(|f| f.0 == quer) {
                continue;
            }
            quer
        };
        // (A file that breaks what reads it is one that cannot be read.)
        let feita = std::panic::catch_unwind(|| if quer.0.starts_with(desenho::DAQUI) { desenho::faz(&quer.0, quer.1, super::pintura::CARTAO) } else { le(&pasta, &quer.0, quer.1) }).unwrap_or_default();
        let mut m = mesa();
        if m.feitas.len() >= GUARDA {
            m.feitas.remove(0);
        }
        let na_tela = m.na_tela.as_ref() == Some(&quer);
        m.feitas.push((quer, feita));
        drop(m);
        if na_tela {
            crate::panels::f1::overlay::de_novo();
            crate::panels::changed();
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::panels::f1::base::game::settings::SETTINGS;

    fn escolhas(chave: &str) -> Vec<Escolha> {
        let def = SETTINGS.iter().find(|d| d.key == chave).unwrap_or_else(|| panic!("{chave}"));
        def.choices.iter().map(|c| (c.text, Some(c.value))).collect()
    }

    fn em(chave: &str, texto: &str) -> &'static str {
        let todas = escolhas(chave);
        let i = todas.iter().position(|c| c.0 == texto).unwrap_or_else(|| panic!("{chave} {texto}"));
        let set = set_of(chave).unwrap();
        set.levels[level(&set, chave, &todas, i).unwrap_or_else(|| panic!("{chave} {texto}"))]
    }

    #[test]
    fn each_value_shows_its_own_picture() {
        for (chave, texto, nivel) in [
            ("directional_shadow_quality", "low", "baixo"),
            ("directional_shadow_quality", "medium", "medio"),
            ("directional_shadow_quality", "ultra", "alto"),
            ("upscaler_mode", "native", "nativo"),
            ("upscaler_mode", "quality", "qualidade"),
            ("upscaler_mode", "balanced", "equilibrado"),
            ("upscaler_mode", "performance", "desempenho"),
            ("upscaler_mode", "ultra performance", "ultra"),
            ("texture_detail", "full", "alto"),
            ("texture_detail", "2 levels down", "baixo"),
            ("scaling_mode", "1/1", "4k"),
            ("scaling_mode", "1/2", "1080p"),
            ("crowd_density", "0%", "baixo"),
            ("crowd_density", "150%", "alto"),
            ("resolution", "3840x2160", "4k"),
            ("resolution", "2560x1440", "1440p"),
            ("frame_rate", "30", "30"),
            ("frame_rate", "60", "60"),
            ("exposure", "-0.5", "escuro"),
            ("exposure", "0.0", "normal"),
            ("frame_generation", "off", "desligado"),
            ("frame_generation", "2x", "2x"),
            ("frame_generation", "6x", "4x"),
            ("frame_generation", "dynamic", "4x"),
            ("water_reflection_ssr", "on", "alto"),
            ("small_cull_threshold", "0", "alto"),
            ("small_cull_threshold", "4", "baixo"),
            ("reflex", "boost", "ligado"),
        ] {
            assert_eq!(em(chave, texto), nivel, "{chave} = {texto}");
        }
        // The menu's own rows, whose values are words.
        let barras = set_of("cutscene_bars").unwrap();
        assert_eq!([0, 1].map(|i| barras.levels[level(&barras, "cutscene_bars", &[("1", Some(1.0)), ("0", Some(0.0))], i).unwrap()]), ["desligado", "ligado"]);
        let raios = set_of("ray_tracing").unwrap();
        assert_eq!([0, 1].map(|i| level(&raios, "ray_tracing", &[("hardware", None), ("off", None)], i)), [Some(1), Some(0)]);
        let tela = set_of("display_mode").unwrap();
        assert_eq!(level(&tela, "display_mode", &[("windowed", None), ("borderless", None)], 0), Some(2));
    }

    /// A number between two pictures is neither of them.
    #[test]
    fn only_the_very_number_is_its_picture() {
        for (chave, texto, quer) in [("frame_rate", "60", true), ("frame_rate", "30", true), ("frame_rate", "120", true), ("frame_rate", "144", false), ("frame_generation", "off", true), ("frame_generation", "2x", true), ("frame_generation", "4x", true), ("frame_generation", "3x", false), ("frame_generation", "dynamic", false), ("crowd_density", "150%", true)] {
            let (todas, set) = (escolhas(chave), set_of(chave).unwrap());
            let i = todas.iter().position(|c| c.0 == texto).unwrap_or_else(|| panic!("{chave} {texto}"));
            assert_eq!(e_o_mesmo(&set, level(&set, chave, &todas, i).unwrap(), todas[i].1), quer, "{chave} = {texto}");
        }
    }

    /// Every level a row can have is one of its set's, and every word is there in both languages.
    #[test]
    fn the_table_is_whole() {
        let (pt, en) = (include_str!("textos/telas-pt-BR.txt"), include_str!("textos/telas-en.txt"));
        let tem = |chave: &str| {
            let linha = format!("\n{chave} = ");
            assert!(pt.contains(&linha) && en.contains(&linha), "{chave}");
        };
        let mut n = 0;
        let minhas = ["ray_tracing", "dlss5", "hdr", "hdr_max_nits", "cutscene_bars", "display_mode"];
        for chave in SETTINGS.iter().map(|d| d.key).chain(minhas) {
            let Some(set) = set_of(chave) else { continue };
            n += 1;
            assert!(set.first < set.levels.len() && set.words.is_none_or(|w| w.len() == set.levels.len()), "{chave}");
            set.words.unwrap_or(set.levels).iter().for_each(|w| tem(&word_key(w)));
            if minhas.contains(&chave) {
                continue;
            }
            let todas = escolhas(chave);
            for i in 0..todas.len() {
                let nivel = level(&set, chave, &todas, i);
                assert!(nivel.map_or(matches!(set.by, By::Example), |l| l < set.levels.len()), "{chave} {}", todas[i].0);
            }
        }
        assert!(n >= 60, "{n} rows have pictures");
        ["foto.from.made", "foto.from.game", "foto.from.other", "foto.example"].into_iter().for_each(tem);
    }

    #[test]
    fn a_picture_is_made_to_size_by_its_mean() {
        // Two by two (BGRA): black, white / white, black.
        let de = [[0u8; 4], [255; 4], [255; 4], [0; 4]].concat();
        assert_eq!(no_tamanho(&de, (2, 2), (1, 1)), [[128, 128, 128, 255]]);
        let azul = [255u8, 0, 0, 255];
        assert_eq!(no_tamanho(&azul, (1, 1), (3, 2)), [[0, 0, 255, 255]; 6]);
        assert_eq!(no_tamanho(&de, (2, 2), (4, 4))[3], [255, 255, 255, 255]);
    }
}
