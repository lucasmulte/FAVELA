//! What this menu's own rows, keys and buttons do; everything else goes on as `look` has it.
use super::super::*;
use super::{Nosso, abas, busca, fora, grava, letras, textos, troca};
use crate::panels::f1::base::core::i18n;
use crate::panels::f1::{extra, trainer as mods};
use std::path::{Path, PathBuf};
use tequila_input::favela_chord as combinacao;

/// The group before and the group after (a pad's triggers), beside `menu`'s own actions.
pub(in crate::panels) const GRUPO_ANTES: u32 = 1 << 24;
pub(in crate::panels) const GRUPO_DEPOIS: u32 = 1 << 25;

const COMBINACAO: &str = "menu_chord";
const TEMPO: &str = "menu_chord_hold";
/// The section of the settings' file both are in, where the launcher has them too.
const SECAO: &str = "menu";
pub(super) const FAVORITOS: &str = "favela_favoritos";

/// Both, for whoever reads them again.
pub(super) const DA_COMBINACAO: [&str; 2] = [COMBINACAO, TEMPO];

// ---------------------------------------------------------------- the pad's buttons that open the menu

/// The file the launcher writes them in: `settings.ini` beside the settings that are read.
fn arquivo(settings: &Path) -> PathBuf {
    settings.with_file_name("settings.ini")
}

pub(super) fn lida(settings: &Path, chave: &str) -> Option<String> {
    no_texto(&do_lancador(settings), chave)
}

/// That file's text, for whoever asks for many keys; empty where there is none.
pub(super) fn do_lancador(settings: &Path) -> String {
    larp_core::text::read(&arquivo(settings)).unwrap_or_default()
}

/// What a text of that file says of a key: its last line.
pub(super) fn no_texto(texto: &str, chave: &str) -> Option<String> {
    let texto = texto.strip_prefix('\u{feff}').unwrap_or(texto);
    let linha = |l: &str| {
        let (k, v) = l.split_once('=')?;
        let v = v.split([';', '#']).next().unwrap_or_default().trim();
        (k.trim().eq_ignore_ascii_case(chave) && !v.is_empty()).then(|| v.to_owned())
    };
    texto.lines().filter(|l| !l.trim_start().starts_with([';', '#'])).filter_map(linha).last()
}

/// The buttons that open the menu, as the launcher or this menu left them, from now on.
pub(super) fn le_combinacao(settings: &Path) {
    let botoes = lida(settings, COMBINACAO).and_then(|v| combinacao::parse(&v)).unwrap_or(combinacao::DEFAULT);
    let tempo = lida(settings, TEMPO).and_then(|v| v.parse().ok()).unwrap_or(combinacao::DEFAULT_HOLD_MS);
    combinacao::set(botoes, tempo);
}

/// The choices, and the one there is (one chosen elsewhere is among them).
fn combinacoes() -> (Vec<u32>, usize) {
    let agora = combinacao::chord();
    let mut todas = combinacao::PRESETS.to_vec();
    if agora != 0 && !todas.contains(&agora) {
        todas.push(agora);
    }
    todas.push(0);
    let at = todas.iter().position(|c| *c == agora).unwrap_or(0);
    (todas, at)
}

/// The two keys for the launcher's list, with the values this menu offers. (The file may have another combination of up to three buttons, and another
/// time in milliseconds.)
pub(super) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    let chave = |chave, valores: &[&'static str]| crate::settings::chaves::Chave { chave, valores: valores.to_vec(), variavel: None, funciona: true };
    vec![chave(COMBINACAO, &["default", "menu+view", "y+up", "view+lb+rb", "ls+rs", "guide", "off"]), chave(TEMPO, &["0", "300", "600", "1000"])]
}

fn tempos() -> (Vec<u32>, usize) {
    let agora = combinacao::hold_ms();
    let mut todos = combinacao::HOLDS.to_vec();
    if !todos.contains(&agora) {
        todos.push(agora);
        todos.sort_unstable();
    }
    let at = todos.iter().position(|t| *t == agora).unwrap_or(0);
    (todos, at)
}

pub(super) fn nome_da_combinacao(botoes: u32) -> String {
    if botoes == 0 { t("favela.chord.off").to_owned() } else { combinacao::label(botoes, crate::panels::f1::base::modules::gameinput::playstation_pad_present()) }
}

fn nome_do_tempo(ms: u32) -> String {
    if ms == 0 {
        return t("favela.hold.now").to_owned();
    }
    let segundos = format!("{:.2}", f64::from(ms) / 1000.0);
    i18n::format("favela.hold.ms", &[&segundos.trim_end_matches('0').trim_end_matches('.')])
}

fn guarda(s: &mut State, chave: &str, valor: &str) {
    if let Some(dito) = escreve(&s.path, chave, valor) {
        s.menu.note = Some(dito);
    }
}

/// Keeps a line in the section the launcher has it in; what to say where it cannot be kept.
/// (That file is the launcher's: where there is none, this section alone is begun, not this engine's own list of settings.)
pub(super) fn escreve(settings: &Path, chave: &str, valor: &str) -> Option<String> {
    use std::io::{ErrorKind, Write};
    let arquivo = arquivo(settings);
    let novo = std::fs::OpenOptions::new().write(true).create_new(true).open(&arquivo).and_then(|mut f| f.write_all(format!("[{SECAO}]\n").as_bytes()));
    let ha = match novo {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    };
    let kept = ha.and_then(|()| crate::settings::keep_line_of(&arquivo, chave, valor, SECAO));
    kept.err().map(|e| i18n::format("look.padbind.not_saved", &[&e]))
}

/// These buttons open the menu from now on; what to say where that cannot be kept.
pub(super) fn poe_combinacao(s: &State, botoes: u32) -> Option<String> {
    combinacao::set(botoes, combinacao::hold_ms());
    escreve(&s.path, COMBINACAO, &combinacao::text(botoes))
}

/// How many values one of this menu's rows has and the one it has.
pub(in crate::panels::f1) fn valores(nosso: Nosso) -> Option<(usize, usize)> {
    let de = |(todos, at): (Vec<u32>, usize)| Some((todos.len(), at));
    match nosso {
        Nosso::Combinacao => de(combinacoes()),
        Nosso::Tempo => de(tempos()),
        Nosso::Ajuste(chave) => ajuste(chave).filter(|o| o.fixed.is_none()).map(|o| (o.def.choices.len() + 1, o.pick.map_or(0, |p| p + 1))),
        Nosso::Fora(n) => fora::linha(n).filter(|l| !l.faz && l.valores.len() > 1).map(|l| (l.valores.len(), l.agora)),
        Nosso::Troca(linha) => troca::valores(linha),
        Nosso::Aba(_) | Nosso::Grupo(_) | Nosso::Busca | Nosso::Padrao | Nosso::Gravar => None,
    }
}

/// One of this menu's rows gets its value `to`.
pub(in crate::panels::f1) fn poe(s: &mut State, nosso: Nosso, to: usize) {
    match nosso {
        Nosso::Combinacao => {
            if let Some(&botoes) = combinacoes().0.get(to) {
                if let Some(dito) = poe_combinacao(s, botoes) {
                    s.menu.note = Some(dito);
                }
            }
        }
        Nosso::Tempo => {
            if let Some(&ms) = tempos().0.get(to) {
                combinacao::set(combinacao::chord(), ms);
                guarda(s, TEMPO, &ms.to_string());
            }
        }
        Nosso::Ajuste(chave) => s.menu.note = crate::settings::choose(chave, to.checked_sub(1)).err(),
        Nosso::Fora(n) => s.menu.note = fora::escolhe(n, Some(to)),
        Nosso::Troca(linha) => troca::poe(s, linha, to),
        Nosso::Aba(_) | Nosso::Grupo(_) | Nosso::Busca | Nosso::Padrao | Nosso::Gravar => {}
    }
}

/// A setting of the engine's own: its choices, and the first of them what it is by itself.
fn ajuste(chave: &str) -> Option<crate::settings::Shown> {
    crate::settings::shown().into_iter().find(|o| o.def.key == chave)
}

fn valores_do_ajuste(o: &crate::settings::Shown) -> Vec<String> {
    let diz = |palavra: &str| match i18n::lookup(&format!("favela.value.{palavra}")) {
        Some(texto) => texto.to_owned(),
        None => palavra.to_owned(),
    };
    let padrao = if o.usual.is_empty() { t("menu.value.default").to_owned() } else { i18n::format("favela.value.default_is", &[&diz(&o.usual)]) };
    match &o.fixed {
        Some((valor, _)) => vec![diz(valor)],
        None => std::iter::once(padrao).chain(o.def.choices.iter().map(|c| diz(c.text))).collect(),
    }
}

// ---------------------------------------------------------------- the rows

pub(in crate::panels::f1) fn rotulo(nosso: Nosso) -> String {
    let chave = match nosso {
        Nosso::Aba(aba) | Nosso::Grupo(aba) => aba,
        Nosso::Busca => "home.search.label",
        Nosso::Padrao => "menu.reset.label",
        Nosso::Combinacao => "favela.chord.label",
        Nosso::Tempo => "favela.hold.label",
        Nosso::Gravar => "favela.record.label",
        Nosso::Ajuste(chave) => return t(&format!("setting.{chave}.label")).to_owned(),
        Nosso::Fora(n) => return fora::linha(n).map_or_else(String::new, |l| l.rotulo),
        Nosso::Troca(linha) => return troca::rotulo(linha),
    };
    t(chave).to_owned()
}

pub(in crate::panels::f1) fn linha(nosso: Nosso) -> Line {
    if let Nosso::Troca(linha) = nosso {
        let (values, value, dim) = troca::linha(linha);
        return Line::Row { label: rotulo(nosso), value, values, control: Control::Choice, dim, pending: false };
    }
    let (values, at) = match nosso {
        Nosso::Aba(_) | Nosso::Grupo(_) | Nosso::Busca => (vec![t("menu.hint.go").to_owned()], 0),
        Nosso::Padrao | Nosso::Gravar => (vec![t("menu.hint.do").to_owned()], 0),
        Nosso::Combinacao => {
            let (todas, at) = combinacoes();
            (todas.into_iter().map(nome_da_combinacao).collect(), at)
        }
        Nosso::Tempo => {
            let (todos, at) = tempos();
            (todos.into_iter().map(nome_do_tempo).collect(), at)
        }
        Nosso::Ajuste(chave) => match ajuste(chave) {
            Some(o) => (valores_do_ajuste(&o), if o.fixed.is_some() { 0 } else { o.pick.map_or(0, |p| p + 1) }),
            None => (vec![String::new()], 0),
        },
        Nosso::Fora(n) => {
            let l = fora::linha(n).unwrap_or_default();
            let at = l.agora.min(l.valores.len().saturating_sub(1));
            (if l.valores.is_empty() { vec![String::new()] } else { l.valores }, at)
        }
        Nosso::Troca(_) => (vec![String::new()], 0),
    };
    let control = if matches!(nosso, Nosso::Grupo(_)) { Control::Group } else { Control::Choice };
    Line::Row { label: rotulo(nosso), value: values[at].clone(), values, control, dim: false, pending: false }
}

/// What the row is: its name, what it does, its values.
pub(in crate::panels::f1) fn ajuda(nosso: Nosso) -> (String, String, Vec<(String, bool)>, Vec<String>) {
    let sobre = match nosso {
        Nosso::Troca(linha) => {
            let (sobre, opcoes) = troca::ajuda(linha);
            return (rotulo(nosso), sobre, opcoes, Vec::new());
        }
        Nosso::Aba(aba) => i18n::format("favela.go.about", &[&t(aba)]),
        Nosso::Grupo(_) => t("favela.group.about").to_owned(),
        Nosso::Busca => t("search.example").to_owned(),
        Nosso::Padrao => t("menu.reset.about").to_owned(),
        Nosso::Combinacao => t("favela.chord.about").to_owned(),
        Nosso::Tempo => t("favela.hold.about").to_owned(),
        Nosso::Gravar => t("favela.record.about").to_owned(),
        Nosso::Ajuste(chave) => t(&format!("setting.{chave}.about")).to_owned(),
        Nosso::Fora(n) => fora::linha(n).map_or_else(String::new, |l| l.sobre),
    };
    let opcoes = match linha(nosso) {
        Line::Row { values, .. } if values.len() > 1 => {
            let agora = match nosso {
                Nosso::Fora(n) => fora::linha(n).map_or(0, |l| l.agora),
                _ => valores(nosso).map_or(0, |(_, at)| at),
            };
            values.into_iter().enumerate().map(|(i, v)| (v, i == agora)).collect()
        }
        _ => Vec::new(),
    };
    (rotulo(nosso), sobre, opcoes, Vec::new())
}

/// Whether the row has a default to go back to with its tab.
pub(super) fn tem_padrao(s: &State, item: Item) -> bool {
    match item {
        Item::Opt(o) => s.opts[o].env.is_none(),
        Item::Start(i) => !extra::fixed(i) && !super::super::super::picture::is_preset(i) && extra::STARTS[i].key != "graphics_preset",
        Item::Neural(_) | Item::Text | Item::See | Item::Favela(Nosso::Combinacao | Nosso::Tempo) => true,
        Item::Favela(Nosso::Ajuste(chave)) => ajuste(chave).is_some_and(|o| o.fixed.is_none()),
        Item::Favela(Nosso::Fora(n)) => fora::linha(n).is_some_and(|l| l.padrao.is_some()),
        Item::Favela(Nosso::Troca(linha)) => troca::tem_padrao(linha),
        _ => false,
    }
}

/// The rows of settings that are always there, besides those of other parts.
const NOSSOS: [Nosso; 6] =
    [Nosso::Combinacao, Nosso::Tempo, Nosso::Ajuste("overlay_mode"), Nosso::Ajuste("panel_corner"), Nosso::Ajuste("panel_scale"), Nosso::Ajuste("panel_opacity")];

/// Which of its values a row of this menu's own has by itself.
fn padrao_de(nosso: Nosso) -> Option<usize> {
    match nosso {
        Nosso::Combinacao => combinacoes().0.iter().position(|c| *c == combinacao::DEFAULT),
        Nosso::Tempo => tempos().0.iter().position(|t| *t == combinacao::DEFAULT_HOLD_MS),
        Nosso::Ajuste(_) => Some(0),
        Nosso::Fora(n) => fora::linha(n).and_then(|l| l.padrao),
        Nosso::Aba(_) | Nosso::Grupo(_) | Nosso::Busca | Nosso::Padrao | Nosso::Gravar | Nosso::Troca(_) => None,
    }
}

/// "Everything back to the defaults", for the rows only this menu has: the pad's buttons that open it, the panel of F9, and the settings other parts
/// of the program have here (the sticks, the light bar, the small window, the reader). The mods are no settings and stay as they are.
pub(in crate::panels::f1) fn tudo_ao_padrao(s: &mut State) {
    let de_fora: Vec<Nosso> = fora::linhas().iter().filter(|(.., l)| l.padrao.is_some()).map(|l| Nosso::Fora(l.0)).collect();
    for nosso in NOSSOS.into_iter().chain(de_fora) {
        if let (Some((_, agora)), Some(padrao)) = (valores(nosso), padrao_de(nosso))
            && agora != padrao
        {
            poe(s, nosso, padrao);
        }
    }
}

/// Whether a row of this menu's own is a setting, which has a place among those changed a while ago.
pub(in crate::panels::f1) fn recente(item: Item) -> bool {
    match item {
        Item::Favela(Nosso::Combinacao | Nosso::Tempo | Nosso::Ajuste(_)) => true,
        Item::Favela(Nosso::Fora(n)) => fora::com(n, |l| l.padrao.is_some()).unwrap_or(false),
        _ => false,
    }
}

// ---------------------------------------------------------------- the favourites

/// What a row of [`NOSSOS`] is kept by.
fn nome_do_nosso(nosso: Nosso) -> Option<&'static str> {
    match nosso {
        Nosso::Combinacao => Some(COMBINACAO),
        Nosso::Tempo => Some(TEMPO),
        Nosso::Ajuste(chave) => Some(chave),
        _ => None,
    }
}

fn chave(s: &State, item: Item) -> Option<String> {
    match item {
        Item::Opt(o) => Some(s.opts[o].def.key.to_owned()),
        Item::Start(i) => Some(format!("+{}", extra::STARTS[i].key)),
        Item::Neural(k) => Some(format!("nr.{k}")),
        Item::Trainer(i) => Some(format!("mod.{}", crate::panels::f1::base::trainer::ACTIONS[i].key)),
        Item::Favela(Nosso::Fora(n)) => {
            let (k, ajuste) = fora::com(n, |l| (l.chave.clone(), l.padrao.is_some()))?;
            // (One of these in a name would cut the line in the file, and the others kept after it.)
            if crate::funcoes::mods_gente::e_mod(&k) { Some(format!("gente.{k}")) } else { (ajuste && !k.contains([',', ';', '#'])).then(|| format!("fora.{k}")) }
        }
        Item::Favela(nosso) => nome_do_nosso(nosso).map(|k| format!("nosso.{k}")),
        _ => None,
    }
}

/// The mods among the favourites until the player keeps others: the ones most asked for.
const MODS_DE_INICIO: [&str; 8] =
    ["mod.invincible", "mod.infinite_health", "mod.heal", "mod.never_wanted", "mod.clear_wanted", "mod.fix_vehicle", "mod.infinite_ammo", "mod.waypoint"];
/// The player took the last of the mods away: none is one then, not those.
const SEM_MODS: &str = "mod.nenhum";

/// The names kept, as they are written. (One that is not there now, before the game is, is not lost.)
fn guardados(s: &State) -> Vec<String> {
    let mut lista: Vec<String> = menu::value(s, FAVORITOS).map_or_else(Vec::new, |l| l.split(',').map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()).collect());
    if !lista.iter().any(|c| c.starts_with("mod.") || c.starts_with("gente.")) {
        lista.extend(MODS_DE_INICIO.map(str::to_owned));
    }
    lista
}

/// Whether the row is a mod of the game (its favourites are in the tab of the mods).
pub(super) fn e_mod(item: Item) -> bool {
    match item {
        Item::Trainer(_) => true,
        Item::Favela(Nosso::Fora(n)) => fora::com(n, |l| crate::funcoes::mods_gente::e_mod(&l.chave)) == Some(true),
        _ => false,
    }
}

/// The rows the player keeps on the home tab, in the order they were kept.
pub(super) fn favoritos(s: &State) -> Vec<Item> {
    let de = |chave: &str| {
        if let Some(k) = chave.strip_prefix("mod.") {
            return crate::panels::f1::base::trainer::ACTIONS.iter().position(|a| a.key == k).map(Item::Trainer);
        }
        if let Some(k) = chave.strip_prefix("gente.") {
            return fora::o_mod(k).map(|n| Item::Favela(Nosso::Fora(n)));
        }
        if let Some(k) = chave.strip_prefix("fora.") {
            return fora::a_opcao(k).map(|n| Item::Favela(Nosso::Fora(n)));
        }
        if let Some(k) = chave.strip_prefix("nosso.") {
            return NOSSOS.into_iter().find(|n| nome_do_nosso(*n) == Some(k)).map(Item::Favela);
        }
        if let Some(k) = chave.strip_prefix("nr.") {
            return neural::rows().find(|r| *r == k).map(Item::Neural);
        }
        match chave.strip_prefix('+') {
            Some(k) => extra::start(k).map(Item::Start),
            None => s.opts.iter().position(|o| o.def.key == chave).map(Item::Opt),
        }
    };
    guardados(s).iter().filter_map(|c| de(c)).collect()
}

pub(super) fn fixa(s: &mut State, item: Item) {
    let Some(esta) = chave(s, item) else { return };
    let mut lista = guardados(s);
    let tinha = lista.contains(&esta);
    if tinha {
        lista.retain(|c| *c != esta);
    } else {
        lista.push(esta);
    }
    lista.retain(|c| c != SEM_MODS);
    if !lista.iter().any(|c| c.starts_with("mod.") || c.starts_with("gente.")) {
        lista.push(SEM_MODS.to_owned());
    }
    // (As they come: nothing is written.)
    let texto = if lista == MODS_DE_INICIO { String::new() } else { lista.join(",") };
    menu::set_value(s, FAVORITOS, (!texto.is_empty()).then_some(&texto));
    s.menu.note = Some(i18n::format(if tinha { "favela.unpinned" } else { "favela.pinned" }, &[&label_of(s, item)]));
}

/// The mods among them, for the small window of mods. (On the panels' thread, not while the menu's state is held.)
pub(in crate::panels) fn mods_favoritos() -> Vec<UmMod> {
    let de = |item| match item {
        Item::Trainer(i) => Some(UmMod::Lista(i)),
        // (Settings of other parts are kept among them too, and are no mods.)
        Item::Favela(Nosso::Fora(n)) => fora::com(n, |l| crate::funcoes::mods_gente::e_mod(&l.chave)).filter(|e| *e).map(|_| UmMod::Fora(n)),
        _ => None,
    };
    crate::panels::f1::state().as_ref().map_or_else(Vec::new, |s| favoritos(s).into_iter().filter_map(de).collect())
}

/// A mod by its place in the trainer's list, or by its number in [`fora`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::panels) enum UmMod {
    Lista(usize),
    Fora(usize),
}

/// A mod is kept among them, or no longer: which of the two; none: there is no menu to keep it.
pub(in crate::panels) fn fixa_mod(qual: UmMod) -> Option<bool> {
    let item = match qual {
        UmMod::Lista(i) => Item::Trainer(i),
        UmMod::Fora(n) => Item::Favela(Nosso::Fora(n)),
    };
    let mut held = crate::panels::f1::state();
    let s = held.as_mut()?;
    fixa(s, item);
    s.menu.note = None;
    Some(favoritos(s).contains(&item))
}

/// Where the settings are.
pub(in crate::panels) fn caminho() -> Option<PathBuf> {
    crate::panels::f1::state().as_ref().map(|s| s.path.clone())
}

/// A line of the small window's own, where its rows are kept.
pub(in crate::panels) fn guarda_da_janela(chave: &str, valor: &str) {
    if let Some(dito) = caminho().and_then(|path| escreve(&path, chave, valor)) {
        tracing::warn!("the small window of mods: {chave}: {dito}");
    }
}

// ---------------------------------------------------------------- moving about

/// Goes to a tab by its name.
fn vai(s: &mut State, aba: &str) {
    s.menu.look.search = None;
    let tabs = tabs(s);
    if let Some(at) = tabs.iter().position(|t| t.name == aba) {
        s.menu.look.tab = at;
        s.menu.look.row.resize(tabs.len().max(s.menu.look.row.len()), 0);
        s.menu.look.top = None;
        s.menu.look.choosing = None;
        s.menu.note = None;
    }
}

/// Goes to the `n`th group, or `passos` groups on from the one shown.
fn vai_ao_grupo(s: &mut State, n: Option<usize>, passos: isize) {
    let tabs = tabs(s);
    // (The groups there are now: the first tab of each.)
    let ha: Vec<(usize, &str)> =
        abas::GRUPOS.iter().enumerate().filter_map(|(g, (_, abas))| Some((g, *abas.iter().find(|a| tabs.iter().any(|t| t.name == **a))?))).collect();
    let agora = tabs.get(s.menu.look.tab).and_then(|t| abas::grupo_de(t.name)).and_then(|g| ha.iter().position(|(n, _)| *n == g)).unwrap_or(0);
    let at = n.unwrap_or_else(|| (agora as isize + passos).rem_euclid(ha.len() as isize) as usize);
    if let Some((_, aba)) = ha.get(at) {
        vai(s, aba);
    }
}

fn escolhida(s: &State) -> Option<Item> {
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    list.get(s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().saturating_sub(1))).copied()
}

/// Something over the list has the keys: a question, a value list, one of the tools' lists.
fn ocupada(s: &State) -> bool {
    let p = &s.menu.look;
    p.ask_reset || p.ask_tempt || p.choosing.is_some() || p.open.is_some() || p.bar.is_some() || super::super::super::tools::list_open()
}

/// The shortcut a row can have (its place in `crate::trainer::HOTKEYS`): the trainer's options, and the mods of people and vehicles.
pub(in crate::panels::f1) fn atalho_de(item: Item) -> Option<usize> {
    match item {
        Item::Trainer(i) => Some(i),
        Item::Favela(Nosso::Fora(n)) => {
            // (Only a mod's: a row of another part may have the name of one of the trainer's options.)
            fora::com(n, |l| crate::funcoes::mods_gente::e_mod(&l.chave).then(|| crate::panels::f1::base::trainer::hotkey_index(&l.chave)).flatten()).flatten()
        }
        _ => None,
    }
}

/// Restarts the game on a second press.
fn reinicia(s: &mut State) {
    let de_novo = t("look.save_restart.again");
    let armado = s.menu.note.as_deref() == Some(de_novo);
    run_action(s, Item::Restart("look.save_restart"), armado);
}

/// The tab's rows, back to their defaults.
fn volta_a_aba(s: &mut State) {
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    let ficou = s.menu.look.row.get(tab).copied().unwrap_or(0);
    let (mut mudou, mut falha) = (0, None);
    for (n, item) in list.iter().enumerate() {
        if !tem_padrao(s, *item) || not_ready(s, *item).is_some() {
            continue;
        }
        let antes = values_of(s, item);
        s.menu.look.row[tab] = n;
        s.menu.note = None;
        act_on(s, RESET);
        let foi = values_of(s, item) != antes;
        mudou += usize::from(foi);
        // (What could not be written is said, not counted as already so.)
        if !foi && matches!(item, Item::Favela(Nosso::Troca(troca::Linha::Pronto))) {
            falha = s.menu.note.take();
        }
    }
    s.menu.look.row[tab] = ficou.min(list.len().saturating_sub(1));
    if falha.is_some() {
        return s.menu.note = falha;
    }
    s.menu.note = Some(if mudou == 0 { t("favela.reset.nothing").to_owned() } else { i18n::format("favela.reset.done", &[&mudou]) });
}

/// The tab last painted and its rows: what the player sees when a press comes.
static VISTA: std::sync::Mutex<Option<(&'static str, Vec<Item>)>> = std::sync::Mutex::new(None);

pub(super) fn pintou(aba: &'static str, linhas: Vec<Item>) {
    *VISTA.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((aba, linhas));
}

/// Another part's rows may have come or gone since the tab was painted. The cursor stays on the row the player sees it on; false: that row is
/// gone, or the rows are no longer where they are seen (`clique`), and the press is for nothing.
pub(in crate::panels::f1) fn confere(s: &mut State, clique: bool) -> bool {
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let vista = VISTA.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some((aba, viu)) = &*vista else { return true };
    let agora = rows(&tabs[tab]);
    let de_fora = |l: &[Item]| l.iter().any(|i| matches!(i, Item::Favela(Nosso::Fora(_))));
    if *aba != tabs[tab].name || *viu == agora || !(de_fora(viu) || de_fora(&agora)) {
        return true;
    }
    if clique {
        return false;
    }
    s.menu.look.row.resize(tabs.len().max(s.menu.look.row.len()), 0);
    let at = &mut s.menu.look.row[tab];
    match viu.get(*at).map(|item| agora.iter().position(|i| i == item)) {
        Some(Some(n)) => *at = n,
        Some(None) => {
            *at = (*at).min(agora.len().saturating_sub(1));
            return false;
        }
        None => {}
    }
    true
}

/// What an action does here before `look` has it. True: it is done.
pub(in crate::panels::f1) fn antes(s: &mut State, act: u32) -> bool {
    if s.menu.look.ask_reset {
        if act & CONFIRM != 0 {
            s.menu.look.ask_reset = false;
            volta_a_aba(s);
            return true;
        }
        return false;
    }
    // (Back out of the list drops what was asked in it.)
    if s.menu.look.choosing.is_none() || act & BACK != 0 {
        troca::larga(s);
    }
    if ocupada(s) {
        return false;
    }
    if !confere(s, false) {
        return true;
    }
    if letras::age(s, act) {
        return true;
    }
    s.menu.look.shortcut = None;
    if act & (GRUPO_ANTES | GRUPO_DEPOIS) != 0 {
        vai_ao_grupo(s, None, if act & GRUPO_ANTES != 0 { -1 } else { 1 });
        return true;
    }
    let item = escolhida(s);
    if act & RESET_ALL != 0 {
        match item {
            Some(item) if s.menu.look.pad && atalho_de(item).is_some() => match (not_ready(s, item), atalho_de(item)) {
                (Some(por_que), _) => s.menu.note = Some(por_que.to_owned()),
                (None, Some(i)) => start_capture(s, i),
                (None, None) => {}
            },
            _ if s.menu.look.pad => reinicia(s),
            Some(item) => fixa(s, item),
            None => {}
        }
        return true;
    }
    if act & CONFIRM != 0 && item == Some(Item::SaveQuit) && s.menu.note.as_deref() != Some(t("favela.exit.again")) {
        s.menu.note = Some(t("favela.exit.again").to_owned());
        return true;
    }
    // The list goes round: up from its head is its foot, and the other way.
    if act & (UP | DOWN) != 0 {
        let tabs = tabs(s);
        let tab = s.menu.look.tab.min(tabs.len() - 1);
        let total = rows(&tabs[tab]).len();
        s.menu.look.row.resize(tabs.len().max(s.menu.look.row.len()), 0);
        let at = s.menu.look.row[tab].min(total.saturating_sub(1));
        let to = match () {
            () if act & UP != 0 && at == 0 => total.saturating_sub(1),
            () if act & DOWN != 0 && at + 1 >= total => 0,
            () => return false,
        };
        s.menu.look.row[tab] = to;
        s.menu.note = None;
        if let Some((.., livre)) = s.menu.look.top.as_mut() {
            *livre = false;
        }
        return true;
    }
    false
}

/// An action on one of this menu's rows.
pub(in crate::panels::f1) fn age(s: &mut State, nosso: Nosso, act: u32) {
    if let Nosso::Troca(linha) = nosso {
        return troca::age(s, linha, act);
    }
    // (Something done with one of a list: left and right go through the list, Enter does it.)
    if act & (LEFT | RIGHT) != 0
        && let Nosso::Fora(n) = nosso
        && let Some(l) = fora::linha(n).filter(|l| l.faz && l.valores.len() > 1)
    {
        let n_de = l.valores.len();
        s.menu.note = fora::escolhe(n, Some(if act & LEFT != 0 { (l.agora + n_de - 1) % n_de } else { (l.agora + 1) % n_de }));
        return;
    }
    if let Some((n, now)) = valores(nosso) {
        let to = if act & RESET != 0 { padrao_de(nosso).unwrap_or(0) } else if act & LEFT != 0 { (now + n - 1) % n } else { (now + 1) % n };
        return poe(s, nosso, to);
    }
    if let Nosso::Grupo(grupo) = nosso {
        if act & (CONFIRM | LEFT | RIGHT) != 0 {
            super::abas::abre_ou_fecha(s, grupo);
        }
        return;
    }
    if act & CONFIRM == 0 {
        return;
    }
    match nosso {
        Nosso::Aba(aba) => vai(s, aba),
        Nosso::Busca => _ = abre_busca(s),
        Nosso::Padrao => s.menu.look.ask_reset = true,
        Nosso::Gravar => grava::comeca(s),
        Nosso::Fora(n) => {
            s.menu.note = fora::escolhe(n, None);
            // (What was done may have changed options of the other rows.)
            crate::panels::f1::renew(s);
        }
        Nosso::Combinacao | Nosso::Tempo | Nosso::Ajuste(_) | Nosso::Grupo(_) | Nosso::Troca(_) => {}
    }
}

/// Opens the search, for a pad with letters to pick from.
fn abre_busca(s: &mut State) -> bool {
    let abriu = search_input(s, &[busca::TECLA]);
    if abriu {
        letras::mostra(s.menu.look.pad);
    }
    abriu
}

/// The keys only this menu has (`keys`: held, `fresh`: down since the last time). True: they were taken.
/// `botoes`: a pad's that went down.
pub(in crate::panels::f1) fn teclas(s: &mut State, keys: &[u8], fresh: &[u8], botoes: u32) -> bool {
    use tequila_input::pad;
    // (With the search open the letters are its own; a pad closes it with B, and with the stick has its letters again.)
    if searching(s) && botoes & pad::B != 0 {
        return search_input(s, &[0x1B]);
    }
    if searching(s) && letras::botao(s, botoes) {
        return true;
    }
    if searching(s) || ocupada(s) {
        return false;
    }
    if botoes & pad::LEFT_STICK != 0 {
        return abre_busca(s);
    }
    let ctrl = keys.iter().any(|k| matches!(k, 0x11 | 0xA2 | 0xA3));
    for &vk in fresh {
        match vk {
            b'F' if ctrl => _ = abre_busca(s),
            b'1'..=b'9' => vai_ao_grupo(s, Some(usize::from(vk - b'1')), 0),
            b'H' => match escolhida(s).filter(|item| not_ready(s, *item).is_none()).and_then(atalho_de) {
                Some(i) => start_capture(s, i),
                None => return false,
            },
            b'Y' => reinicia(s),
            // (Backspace: the home tab.)
            0x08 => vai(s, abas::INICIO),
            // (Delete: the row's default.)
            0x2E => act_on(s, RESET),
            // (Home and End.)
            0x24 | 0x23 if !ctrl => {
                let tabs = tabs(s);
                let tab = s.menu.look.tab.min(tabs.len() - 1);
                s.menu.look.row.resize(tabs.len().max(s.menu.look.row.len()), 0);
                s.menu.look.row[tab] = if vk == 0x24 { 0 } else { rows(&tabs[tab]).len().saturating_sub(1) };
                s.menu.look.top = None;
            }
            _ => continue,
        }
        return true;
    }
    false
}

/// Whether the row is something done, not set.
fn se_faz(item: Item) -> bool {
    if let Item::Favela(Nosso::Fora(n)) = item {
        return fora::linha(n).is_some_and(|l| l.faz);
    }
    if let Item::Favela(Nosso::Troca(linha)) = item {
        return troca::se_faz(linha);
    }
    matches!(item, Item::Favela(Nosso::Aba(_) | Nosso::Grupo(_) | Nosso::Busca | Nosso::Padrao | Nosso::Gravar) | Item::ResetControls | Item::PadFind | Item::PadMap | Item::Bind(_)) || action_key(item).is_some()
}

/// A click, before `look` has it. True: it is done.
pub(in crate::panels::f1) fn clique(s: &mut State, hit: dmenu::Hit) -> bool {
    if matches!(hit, dmenu::Hit::Row { .. } | dmenu::Hit::Entry(_)) && !ocupada(s) && !confere(s, true) {
        return true;
    }
    // The value list over the rows: the value clicked, or away from it.
    if s.menu.look.choosing.is_some() {
        match hit {
            dmenu::Hit::Entry(n) => {
                s.menu.look.choosing = Some(n);
                act_on(s, CONFIRM);
            }
            _ => {
                s.menu.look.choosing = None;
                troca::larga(s);
            }
        }
        return true;
    }
    if let dmenu::Hit::Tab(_) = hit {
        s.menu.look.top = None;
        return false;
    }
    let dmenu::Hit::Row { row, back, tag } = hit else { return false };
    if ocupada(s) {
        return false;
    }
    if let Some(botao) = troca::no_desenho(Some(hit)) {
        troca::escolhe(s, botao);
        return true;
    }
    let at = row_item(s, row);
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let Some(&item) = rows(&tabs[tab]).get(at) else { return false };
    // (On its shortcut: that one is chosen, and `look` does it.)
    if !se_faz(item) || tag && atalho_de(item).is_some() {
        return false;
    }
    s.menu.look.row.resize(tabs.len().max(s.menu.look.row.len()), 0);
    // A "press again" stands only on the row that said it.
    if s.menu.look.row[tab] != at {
        s.menu.note = None;
    }
    s.menu.look.row[tab] = at;
    // (On the arrow of a row that has a list too: through the list.)
    act_on(s, if back { LEFT } else { CONFIRM });
    true
}

/// The mouse over the value list: the value under it is the one the cursor is on.
pub(in crate::panels::f1) fn sobre(s: &mut State, hit: Option<dmenu::Hit>) -> bool {
    match (s.menu.look.choosing, hit) {
        (Some(agora), Some(dmenu::Hit::Entry(n))) if agora != n => {
            s.menu.look.choosing = Some(n);
            true
        }
        _ => false,
    }
}

/// What the foot says of the row picked, for the keys or the buttons in hand.
pub(super) fn dicas(s: &State) -> Vec<(&'static str, String)> {
    let texto = |chave: &str| t(chave).to_owned();
    if s.menu.look.ask_reset {
        return vec![("a", texto("look.reset.yes")), ("b", texto("look.reset.no"))];
    }
    if s.menu.look.choosing.is_some() {
        return vec![("dpad", texto("menu.hint.move")), ("a", texto("menu.hint.choose")), ("b", texto("menu.hint.back"))];
    }
    if letras::escolhida(s).is_some() {
        return vec![
            ("dpad", texto("menu.hint.move")),
            ("a", texto("favela.hint.write")),
            ("x", texto("favela.hint.erase")),
            ("y", texto("favela.hint.results")),
            ("b", texto("menu.hint.back")),
        ];
    }
    if searching(s) {
        let mut dicas = vec![("dpad", texto("menu.hint.move")), ("a", texto("menu.hint.do")), ("b", texto("menu.hint.back"))];
        if s.menu.look.pad {
            dicas.insert(2, ("busca", texto("favela.hint.write")));
        }
        return dicas;
    }
    let mut dicas = vec![("dpad", texto("menu.hint.move"))];
    match escolhida(s) {
        Some(item) if se_faz(item) => dicas.push(("a", texto(if matches!(item, Item::Favela(Nosso::Aba(_) | Nosso::Grupo(_))) { "menu.hint.go" } else { "menu.hint.do" }))),
        Some(Item::Trainer(i)) if !mods::is_toggle(i) => dicas.push(("a", texto("menu.hint.do"))),
        Some(Item::TrainerVehicle(_)) => dicas.push(("a", texto("menu.hint.do"))),
        // (Its list opens, whatever is pressed.)
        Some(Item::Favela(Nosso::Troca(troca::Linha::Pronto | troca::Linha::Faz))) => dicas.push(("a", texto("menu.hint.go"))),
        Some(_) => dicas.push(("a", texto("menu.hint.change_now"))),
        None => {}
    }
    if let Some(item) = escolhida(s) {
        if tem_padrao(s, item) {
            dicas.push(("x", texto("menu.hint.reset")));
        }
        if atalho_de(item).is_some() {
            dicas.push(("atalho", texto("look.foot.set_hotkey")));
        } else {
            dicas.push(("y", texto("menu.hint.restart")));
        }
    }
    dicas.push(("aba", texto("menu.hint.tab")));
    dicas.push(("busca", texto("menu.hint.search")));
    dicas.push(("b", texto("menu.hint.close")));
    dicas
}

/// The engine's own English in a note, in the language shown.
pub(super) fn dito(texto: &str) -> String {
    textos::frase(texto)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn the_launchers_list_has_every_combination_and_time_of_this_menu() {
        let [botoes, tempo] = <[_; 2]>::try_from(chaves()).ok().unwrap();
        assert_eq!((botoes.chave, tempo.chave), ("menu_chord", "menu_chord_hold"));
        let nossas: Vec<String> = combinacao::PRESETS.iter().copied().chain([0]).map(combinacao::text).collect();
        assert_eq!(botoes.valores[0], "default");
        assert_eq!(botoes.valores[1..], nossas);
        assert!(botoes.valores.iter().all(|v| combinacao::parse(v).is_some()));
        assert_eq!(tempo.valores, combinacao::HOLDS.map(|t| t.to_string()));
        // Every part's rows are in it; the reader's are a list of their own, for they are in the settings this engine reads.
        let todas: Vec<_> = super::super::chaves().iter().map(|c| c.chave).collect();
        let destas = ["menu_chord", "pad_guide_hold", "pad_source", "pad_label_swap", "pad_drop_screen", "menu_scale", "menu_opacity", "mods_places", "mark_key", "ds_trigger_strength"];
        assert!(destas.iter().all(|c| todas.contains(c)), "{todas:?}");
        let do_leitor: Vec<_> = super::super::chaves_do_leitor().iter().map(|c| c.chave).collect();
        assert!(["subtitle_reader", "subtitle_reader_key"].iter().all(|c| do_leitor.contains(c) && !todas.contains(c)), "{do_leitor:?}");
        assert!(todas.iter().enumerate().all(|(i, c)| !todas[..i].contains(c)), "each key once: {todas:?}");
    }
}
