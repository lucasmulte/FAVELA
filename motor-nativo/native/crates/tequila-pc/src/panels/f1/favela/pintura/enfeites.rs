//! What stands on a row beside its words: a picture, whose the option is, the steps under its value, the seals of a mod, where the row is from.
//! (Which row has what is as FAVELA's older engine had it: `larp-hle` `settings/menu.rs`, `settings/menu/inicio.rs` and `mods_janela.rs`,
//! GPL-3.0-or-later.)
use super::super::super::*;
use super::super::{Nosso, abas, acoes, fora};
use super::grau::{self, Grau};
use crate::panels::f1::base::core::i18n;
use crate::panels::f1::{Opt, extra, picture, trainer as mods};

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Enfeite {
    /// The picture before its name; empty: none.
    pub(super) icone: &'static str,
    /// Another name and another value than the row has in its own tab.
    pub(super) rotulo: Option<String>,
    pub(super) valor: Option<String>,
    /// Where the row is, whole and only the tab.
    pub(super) lugar: Option<(String, String)>,
    /// One of [`super::super::arte::MARCAS`]; empty: none.
    pub(super) marca: &'static str,
    pub(super) grau: Option<Grau>,
    pub(super) selos: Vec<&'static str>,
    /// The name of a group that opens and closes: painted as a heading.
    pub(super) grupo: bool,
}

/// The row that opens and closes the small window, and the one that marks a moment, by what their parts know them by.
pub(in super::super) const JANELINHA: &str = "mods_window_key";
pub(in super::super) const MARCAR: &str = "mark_now";

/// The picture of a heading of the mods.
fn do_titulo(titulo: &str) -> &'static str {
    match titulo {
        "favela.section.favorites" => "grupo-favoritos",
        "trainer.section.player" => "grupo-jogador",
        "trainer.section.weapons" => "grupo-armas",
        "trainer.section.vehicle" => "grupo-veiculo",
        "trainer.section.spawn" => "grupo-gerar",
        "trainer.section.police" => "grupo-policia",
        "trainer.section.world" => "grupo-mundo",
        "trainer.section.teleport" => "grupo-lugares",
        "trainer.section.camera" => "grupo-camera",
        "trainer.section.character" | "favela.section.people" => "grupo-personagem",
        "trainer.section.story" => "grupo-diversao",
        "trainer.section.money" => "ic-extremo",
        "trainer.section.bound" => "ic-teclas",
        "favela.section.cars" => "grupo-carros",
        "mods.group.window" => "grupo-janela",
        _ => "",
    }
}

/// The marks beside a tab's name: whose the options in it are.
pub(super) fn da_aba(aba: &str) -> &'static [&'static str] {
    match aba {
        "menu.tab.nvidia" => &["marca-nvidia"],
        "menu.tab.controle" => &["marca-ps", "marca-xbox"],
        "menu.tab.speed" => &["marca-xbox"],
        "menu.tab.screen" => &["marca-pc"],
        _ => &[],
    }
}

/// Whose an option is.
fn marca(s: &State, item: Item) -> &'static str {
    let palavra = |o: &Opt| -> Option<&'static str> {
        match (&o.env, o.wanted) {
            (Some((texto, _)), _) => o.def.choices.iter().map(|c| c.text).find(|t| t == texto),
            (None, pick) => pick.map(|i| o.def.choices[i].text),
        }
    };
    let de = |chave: &str| s.opts.iter().find(|o| o.def.key == chave).and_then(palavra);
    let pelo_upscaler = |p: Option<&str>| match p {
        Some("dlss") => "marca-nvidia",
        Some("fsr") => "marca-amd",
        Some("xess") => "marca-intel",
        _ => "",
    };
    match item {
        Item::Opt(o) => match s.opts[o].def.key {
            "upscaler" => pelo_upscaler(de("upscaler")),
            "upscaler_mode" | "upscaler_sharpening" => pelo_upscaler(de("upscaler")),
            "frame_generator" => pelo_upscaler(de("frame_generator").or_else(|| de("upscaler"))),
            "frame_generation" | "frame_generation_target" => match de("frame_generation") {
                Some("off") => "",
                _ if de("frame_generation_backend") == Some("xess") => "marca-intel",
                Some(p) if p.contains("nvidia") => "marca-nvidia",
                _ => pelo_upscaler(de("frame_generator").or_else(|| de("upscaler"))),
            },
            "frame_generation_backend" if de("frame_generation_backend") == Some("xess") => "marca-intel",
            "xell" => "marca-intel",
            "frame_generation_backend" | "neural_rendering_scale" | "reflex" | "reflex_sleep_limit" | "frame_warp" | "frame_warp_reach" | "ray_reconstruction" => "marca-nvidia",
            "anti_lag" | "anti_lag_max_fps" | "exp_sharpener_cas" | "upscaler_sharpener" => "marca-amd",
            "resolution" | "hud_placement" | "sync_interval" => "marca-pc",
            _ => "",
        },
        Item::Start(i) => match extra::STARTS[i].key {
            "dlss_preset" | "ray_reconstruction" | "rr_preset" => "marca-nvidia",
            "fsr4_int8" | "sharpener" => "marca-amd",
            "display_mode" | "aspect_ratio" => "marca-pc",
            _ => "",
        },
        Item::Neural(_) => "marca-nvidia",
        Item::Console => "marca-xbox",
        _ => "",
    }
}

/// The steps under the row's value.
fn grau_de(s: &State, item: Item) -> Option<Grau> {
    match item {
        Item::Opt(o) => grau::da_opcao(&s.opts[o]),
        Item::Start(i) if picture::is_preset(i) || extra::STARTS[i].key == "graphics_preset" => Some(grau::das_predefinicoes(extra::values(i), extra::shown(s, i))),
        Item::Favela(Nosso::Ajuste(_)) | Item::Start(_) | Item::Neural(_) | Item::See => {
            let (_, em) = values_of(s, &item)?;
            let nomes: Vec<String> = match item {
                Item::Start(i) => extra::values(i).iter().map(|v| picture::value_name(extra::STARTS[i].key, v.0, v.1)).collect(),
                Item::Neural(k) => neural::row(k).values,
                Item::See => menu::SEES.iter().map(|v| format!("{v}%")).collect(),
                // (Its first is what it is by itself, in words.)
                Item::Favela(nosso) => match acoes::linha(nosso) {
                    Line::Row { values, .. } => return grau::das_palavras(&values[1.min(values.len())..], em.checked_sub(1).unwrap_or(usize::MAX), em == 0),
                    Line::Heading(_) => return None,
                },
                _ => return None,
            };
            grau::das_palavras(&nomes, em, false)
        }
        // (Not a list of things to do something with, like places and models.)
        Item::Favela(Nosso::Fora(n)) => fora::com(n, |l| (!l.faz || crate::funcoes::mods_gente::e_mod(&l.chave)).then(|| grau::das_palavras(&l.valores, l.agora, false)).flatten()).flatten(),
        Item::Favela(Nosso::Tempo) => {
            let Line::Row { values, .. } = acoes::linha(Nosso::Tempo) else { return None };
            let (n, em) = acoes::valores(Nosso::Tempo)?;
            // (Its first is "at once".)
            (n >= 3 && values.len() == n).then_some(Grau { passos: n, em: Some(em), contorno: false })
        }
        _ => None,
    }
}

/// How a mod stands: on, or waiting for the game to be there.
fn selos(s: &State, item: Item) -> Vec<&'static str> {
    let ligado = match item {
        Item::Trainer(i) => mods::is_toggle(i) && crate::panels::f1::base::trainer::is_on(i),
        Item::Favela(Nosso::Fora(n)) => match fora::com(n, |l| crate::funcoes::mods_gente::e_mod(&l.chave).then_some((l.valores.len(), l.agora))).flatten() {
            Some((valores, agora)) => valores == 2 && agora == 1,
            None => return Vec::new(),
        },
        Item::TrainerVehicle(_) => false,
        _ => return Vec::new(),
    };
    match (not_ready(s, item).is_some() || !crate::panels::f1::base::trainer::ready(), ligado) {
        (true, _) => vec!["selo-esperando"],
        (false, true) => vec!["selo-ligado"],
        _ => Vec::new(),
    }
}

/// "Group > Tab" of a row that is shown away from its tab, and the tab alone.
fn lugar(tabs: &[Tab], item: Item) -> Option<(String, String)> {
    let casa = tabs.iter().find(|t| t.name != abas::INICIO && t.name != SEARCH && t.sections.iter().any(|s| s.items.contains(&item)))?;
    let aba = t(casa.name).to_owned();
    let grupo = abas::grupo_de(casa.name).map(|g| t(abas::GRUPOS[g].0)).filter(|g| *g != aba);
    Some((grupo.map_or_else(|| aba.clone(), |g| format!("{g} \u{203a} {aba}")), aba))
}

/// A row among the ways in and out of the home tab: its picture and its words there.
fn da_casa(item: Item) -> Enfeite {
    let com = |icone, chave: &str| Enfeite { icone, rotulo: i18n::lookup(chave).map(str::to_owned), ..Enfeite::default() };
    match item {
        Item::Favela(Nosso::Aba("menu.tab.my_pad")) => com("ctl-generico", "home.pad.label"),
        Item::Favela(Nosso::Aba(abas::MODS)) => com("grupo-favoritos", "home.mods.label"),
        Item::Favela(Nosso::Busca) => com("ic-busca", "home.search.label"),
        Item::SaveQuit => com("ic-sair-jogo", "home.exit.label"),
        Item::Restart(_) => Enfeite { icone: "ic-reiniciar", ..Enfeite::default() },
        Item::Favela(Nosso::Fora(n)) => fora::com(n, |l| match l.chave.as_str() {
            JANELINHA => Enfeite { valor: l.valores.get(l.agora).is_some_and(|v| v == "\u{2014}").then(|| t("home.mark.no_key").to_owned()), ..com("grupo-janela", "home.window.label") },
            MARCAR => Enfeite { icone: "ic-aviso", ..Enfeite::default() },
            _ => Enfeite::default(),
        })
        .unwrap_or_default(),
        _ => Enfeite::default(),
    }
}

/// What is said of a row of the home tab there, where it is not what its own tab says.
pub(super) fn sobre_da_casa(item: Item) -> Option<(&'static str, &'static str)> {
    let (nome, sobre) = match item {
        Item::Favela(Nosso::Aba("menu.tab.my_pad")) => ("home.pad.label", "home.pad.about"),
        Item::Favela(Nosso::Aba(abas::MODS)) => ("home.mods.label", "home.mods.about"),
        Item::Favela(Nosso::Busca) => ("home.search.label", "home.search.about"),
        Item::SaveQuit => ("home.exit.label", "home.exit.about"),
        Item::Favela(Nosso::Fora(n)) if fora::com(n, |l| l.chave == JANELINHA) == Some(true) => ("home.window.label", "home.window.about"),
        _ => return None,
    };
    Some((i18n::lookup(nome)?, i18n::lookup(sobre)?))
}

/// One for each line of the tab `aba` as `view` lists them: its headings and the rows under each.
pub(super) fn das_linhas(s: &State, tabs: &[Tab], aba: usize) -> Vec<Enfeite> {
    let (casa, procura) = (tabs[aba].name == abas::INICIO, tabs[aba].name == SEARCH);
    let mut todos = Vec::new();
    for secao in &tabs[aba].sections {
        // (The home tab's own rows are the ones under no name.)
        let entradas = casa && secao.title == abas::INICIO;
        let titulo = (casa && secao.title == "favela.section.changed").then(|| format!("{} ({})", t(secao.title), secao.items.len()));
        todos.push(Enfeite { icone: do_titulo(secao.title), rotulo: titulo, ..Enfeite::default() });
        for &item in &secao.items {
            if let Item::Favela(Nosso::Grupo(grupo)) = item {
                todos.push(Enfeite { icone: do_titulo(grupo), grupo: true, ..Enfeite::default() });
                continue;
            }
            let mut e = if casa { da_casa(item) } else { Enfeite::default() };
            e.marca = marca(s, item);
            e.grau = grau_de(s, item).filter(|g| g.passos > 1);
            e.selos = selos(s, item);
            if procura || casa && !entradas {
                e.lugar = lugar(tabs, item);
            }
            todos.push(e);
        }
    }
    todos
}
