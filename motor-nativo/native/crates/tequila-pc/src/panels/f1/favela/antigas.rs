//! The choices of FAVELA's older engine that this one keeps elsewhere (`menu_style.ini`, `controls.ini`, `bindings.ini`): taken over when the game
//! begins. The older engine and the launcher have them in `settings.ini` under `[menu]`; one that has changed there since it was last taken over
//! counts, one that has not leaves this engine's own as it is.
use super::acoes;
use crate::panels::f1::base::mouse;
#[cfg(test)]
use crate::panels::f1::menu_values;
use crate::panels::f1::{State, extra, menu_path, menu_values_there, save};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

/// What was taken over last, beside the settings.
const TOMADAS: &str = "favela-escolhas-tomadas.ini";

pub(super) const CHAVES: [&str; 8] = ["mnk_sensitivity", "mnk_invert_y", "mnk_invert_wheel", "mnk_lmb_melee", "ds_triggers", "ds_trigger_strength", "ds_rumble", "prompts_style"];

const PADRAO: &str = "default";

/// (Without values: a number.)
pub(super) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    let valores = |chave: &str| match chave {
        "mnk_sensitivity" | "ds_trigger_strength" | "ds_rumble" => Vec::new(),
        "prompts_style" => vec!["auto", "xbox", "playstation", "keyboard"],
        _ => vec!["off", "on"],
    };
    CHAVES.iter().map(|&chave| crate::settings::chaves::Chave { chave, valores: valores(chave), variavel: None, funciona: true }).collect()
}

/// Where it goes and what it is there.
#[derive(Debug, PartialEq)]
enum Vai {
    /// A row of the menu's own file.
    Linha(&'static str, String),
    Sensibilidade(f32),
    InverteY(bool),
    InverteRoda(bool),
    Soco(bool),
    Vibracao(String),
}

fn liga(valor: &str) -> Option<bool> {
    match valor.to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn traduz(chave: &str, valor: &str) -> Option<Vai> {
    // (Put back there: back here too.)
    let valor = if !valor.eq_ignore_ascii_case(PADRAO) {
        valor
    } else {
        match chave {
            "mnk_sensitivity" => "1",
            "ds_trigger_strength" | "ds_rumble" => "100",
            "prompts_style" => "auto",
            "ds_triggers" => return Some(Vai::Linha("ds_triggers", "auto".to_owned())),
            _ => "off",
        }
    };
    let numero = valor.trim_end_matches(['%', 'x']).trim().parse::<f32>().ok().filter(|n| n.is_finite());
    Some(match chave {
        "mnk_sensitivity" => Vai::Sensibilidade(numero.filter(|n| *n > 0.0)?),
        "mnk_invert_y" => Vai::InverteY(liga(valor)?),
        "mnk_invert_wheel" => Vai::InverteRoda(liga(valor)?),
        "mnk_lmb_melee" => Vai::Soco(liga(valor)?),
        "ds_triggers" => Vai::Linha("ds_triggers", if liga(valor)? { "1" } else { "0" }.to_owned()),
        "ds_trigger_strength" => Vai::Linha("ds_trigger_strength", format!("{:.0}", numero?.clamp(0.0, 100.0))),
        "ds_rumble" => Vai::Vibracao(format!("{:.0}", numero?.clamp(0.0, 100.0))),
        "prompts_style" => {
            let icones = match valor.to_ascii_lowercase().as_str() {
                "auto" => "auto",
                "xbox" => "xbox",
                "playstation" => "playstation",
                "keyboard" => "keys",
                _ => return None,
            };
            Vai::Linha("prompts", icones.to_owned())
        }
        _ => return None,
    })
}

/// Whether this engine has a choice of its own there already: at the very first time that one stays.
fn tem_a_sua(vai: &Vai, linhas: &BTreeMap<String, String>) -> bool {
    match vai {
        Vai::Linha(chave, _) => linhas.contains_key(*chave),
        Vai::Sensibilidade(_) => (mouse::look_sensitivity() - 1.0).abs() > 0.001,
        Vai::InverteY(_) => mouse::look_invert_y(),
        Vai::InverteRoda(_) => tequila_input::kept_in_controls_ini("wheel_invert").is_some(),
        Vai::Soco(_) => tequila_input::kept_in_controls_ini("lmb_melee").is_some(),
        Vai::Vibracao(_) => tequila_input::kept_in_controls_ini("vibration_strength").is_some(),
    }
}

fn faz(vai: &Vai, linhas: &mut BTreeMap<String, String>) -> Result<(), String> {
    match vai {
        Vai::Linha(chave, valor) => {
            linhas.insert((*chave).to_owned(), valor.clone());
            Ok(())
        }
        Vai::Sensibilidade(vezes) => mouse::set_sensitivity(*vezes).map(drop),
        Vai::InverteY(sim) => mouse::set_invert_y(*sim).map(drop),
        Vai::InverteRoda(sim) => mouse::set_wheel_invert(*sim).map(drop),
        Vai::Soco(sim) => mouse::set_lmb_melee(if *sim { mouse::LmbMelee::XAndTrigger } else { mouse::LmbMelee::Off }).map(drop),
        Vai::Vibracao(quanto) => mouse::set_vibration_option("vibration_strength", quanto).map(drop),
    }
}

/// This engine had only four strengths of the triggers, and took the older one's percent over as the nearest: while that word still stands and the
/// percent is the one it was made from, the exact one takes its place.
fn forca_exata(ajustes: &Path, tomadas: &BTreeMap<String, String>, linhas: &mut BTreeMap<String, String>) {
    const CHAVE: &str = "ds_trigger_strength";
    let (Some(valor), Some(palavra)) = (acoes::lida(ajustes, CHAVE), linhas.get(CHAVE)) else { return };
    if tomadas.get(CHAVE) != Some(&valor) {
        return;
    }
    let Some(Vai::Linha(_, exata)) = traduz(CHAVE, &valor) else { return };
    let de_antes = match exata.parse::<f32>().unwrap_or(100.0) {
        n if n > 87.0 => "strong",
        n if n > 55.0 => "medium",
        n if n > 0.0 => "weak",
        _ => "off",
    };
    if palavra == de_antes {
        linhas.insert(CHAVE.to_owned(), exata);
    }
}

fn escrito(linhas: &BTreeMap<String, String>) -> String {
    linhas.iter().map(|(chave, valor)| format!("{chave} = {valor}\n")).collect()
}

/// Takes over what is new. Before the menu's file is read for the parts that begin.
pub(super) fn toma(ajustes: &Path) {
    favoritos_de_antes(ajustes);
    toma_com(ajustes, tem_a_sua, faz);
}

/// The same while the game runs: a row of the menu's own file is changed as the player would change it, so that it counts at once where it can. What
/// the menu has of that file is the newer one, so it is never written from here behind its back.
pub(super) fn toma_agora(ajustes: &Path, s: &mut State) {
    let s = RefCell::new(s);
    toma_com(ajustes, |_, _| false, |vai, linhas| match vai {
        Vai::Linha(chave, valor) => na_linha(&mut s.borrow_mut(), chave, valor),
        _ => faz(vai, linhas),
    });
}

fn na_linha(s: &mut State, chave: &str, valor: &str) -> Result<(), String> {
    let linha = extra::start(chave).ok_or("no such row")?;
    let at = extra::STARTS[linha].values.iter().position(|(v, _)| *v == valor).ok_or("not a value of the row")?;
    if extra::fixed(linha) {
        return Err("fixed from outside".to_owned());
    }
    extra::set(s, linha, at);
    Ok(())
}

/// The older engine's mods with another name here; the others that this one has are called the same.
const MODS: [(&str, &str); 23] = [
    ("next_time", "time_of_day"),
    ("hour_pick", "time_of_day"),
    ("next_weather", "weather"),
    ("natural_weather", "weather"),
    ("weather_pick", "weather"),
    ("repair_vehicle", "fix_vehicle"),
    ("vehicle_fix_full", "fix_vehicle"),
    ("vehicle_god", "invincible_vehicle"),
    ("vehicle_boost", "boost"),
    ("flip_vehicle", "flip"),
    ("tyres_proof", "tyres_never_burst"),
    ("bullet_proof", "proofs"),
    ("explosion_proof", "proofs"),
    ("fire_proof", "proofs"),
    ("fall_proof", "no_fall_damage"),
    ("no_ragdoll", "ragdoll"),
    ("invisible", "visibility"),
    ("everyone_ignore", "everyone_ignores"),
    ("no_random_cops", "no_random_police"),
    ("wanted_up", "wanted"),
    ("save_place", "save_position"),
    ("go_place", "load_position"),
    ("rain_level", "weather_rain"),
];

/// The older engine's mods that are settings here: how many people and cars there are in the streets.
const AJUSTES: [(&str, &str); 2] = [("ped_density", "crowd_density"), ("traffic_density", "traffic_density")];

/// The older engine's favourite mods as this menu keeps its own; one that has no row here is left out.
fn favoritos(lista: &str) -> String {
    let mut todos: Vec<String> = Vec::new();
    for antigo in lista.split(',').map(|m| m.trim().to_ascii_lowercase()) {
        let nome = MODS.iter().find(|(a, _)| *a == antigo).map_or(antigo.as_str(), |(_, n)| n);
        let chave = if let Some((_, ajuste)) = AJUSTES.iter().find(|(a, _)| *a == antigo) {
            (*ajuste).to_owned()
        } else if crate::funcoes::mods_gente::e_mod(nome) {
            format!("gente.{nome}")
        } else if crate::trainer::action_index(nome).is_some_and(|i| !crate::trainer::in_group(i)) {
            format!("mod.{nome}")
        } else {
            continue;
        };
        if !todos.contains(&chave) {
            todos.push(chave);
        }
    }
    todos.join(",")
}

/// What was taken over before and the menu's own lines. None: one of the two files is there and cannot be read now, so neither is written, for all
/// it has would be gone; the next start tries again.
fn o_que_ha(ajustes: &Path) -> Option<(String, BTreeMap<String, String>)> {
    let tomadas = match std::fs::read(ajustes.with_file_name(TOMADAS)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        lido => lido.map(|b| String::from_utf8_lossy(&b).into_owned()),
    };
    match tomadas.and_then(|t| Ok((t, menu_values_there(ajustes)?))) {
        Ok(ha) => Some(ha),
        Err(e) => {
            tracing::warn!("menu: the choices of [menu] are not taken over now: {e}");
            None
        }
    }
}

/// The favourites chosen in the older engine come over once, where there are none here. (Its usual ones were nobody's choice.)
fn favoritos_de_antes(ajustes: &Path) {
    const CHAVE: &str = "mods_favorites";
    let Some(valor) = acoes::lida(ajustes, CHAVE).filter(|v| !v.eq_ignore_ascii_case(PADRAO)) else { return };
    let onde = ajustes.with_file_name(TOMADAS);
    let Some((mut tomadas, mut linhas)) = o_que_ha(ajustes) else { return };
    if tomadas.lines().filter_map(|l| l.split_once('=')).any(|(c, _)| c.trim() == CHAVE) {
        return;
    }
    let nossos = favoritos(&valor);
    if !linhas.contains_key(acoes::FAVORITOS) && !nossos.is_empty() {
        linhas.insert(acoes::FAVORITOS.to_owned(), nossos);
        if let Err(e) = save(&menu_path(ajustes), &escrito(&linhas)) {
            tracing::warn!("menu: the favourite mods of [menu] are not taken over: {e}");
            return;
        }
    }
    if !tomadas.is_empty() && !tomadas.ends_with('\n') {
        tomadas.push('\n');
    }
    if let Err(e) = std::fs::write(&onde, format!("{tomadas}{CHAVE} = {valor}\n")) {
        tracing::warn!("menu: {TOMADAS} is not written: {e}");
    }
}

fn toma_com(ajustes: &Path, tem: impl Fn(&Vai, &BTreeMap<String, String>) -> bool, faz: impl Fn(&Vai, &mut BTreeMap<String, String>) -> Result<(), String>) {
    let onde = ajustes.with_file_name(TOMADAS);
    let Some((texto, mut linhas)) = o_que_ha(ajustes) else { return };
    let mut tomadas: BTreeMap<String, String> = texto.lines().filter_map(|l| l.split_once('=')).map(|(c, v)| (c.trim().to_owned(), v.trim().to_owned())).collect();
    let antes = tomadas.clone();
    let linhas_antes = linhas.clone();
    forca_exata(ajustes, &tomadas, &mut linhas);
    for chave in CHAVES {
        let Some(valor) = acoes::lida(ajustes, chave).filter(|v| tomadas.get(chave) != Some(v)) else { continue };
        // (Never anything else there, as far as is known: nothing to put back.)
        if valor.eq_ignore_ascii_case(PADRAO) && !tomadas.contains_key(chave) {
            continue;
        }
        let Some(vai) = traduz(chave, &valor) else { continue };
        if tomadas.contains_key(chave) || !tem(&vai, &linhas) {
            if let Err(e) = faz(&vai, &mut linhas) {
                tracing::warn!("menu: {chave} = {valor} of [menu] is not taken over: {e}");
                continue;
            }
            tracing::info!("menu: {chave} = {valor} of [menu] is taken over");
        }
        tomadas.insert(chave.to_owned(), valor);
    }
    if linhas != linhas_antes && let Err(e) = save(&menu_path(ajustes), &escrito(&linhas)) {
        // (Nothing is remembered: the next start tries again.)
        tracing::warn!("menu: the choices of [menu] are not kept: {e}");
        return;
    }
    if tomadas != antes && let Err(e) = std::fs::write(&onde, escrito(&tomadas)) {
        tracing::warn!("menu: {TOMADAS} is not written: {e}");
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_choice_is_taken_over_once_and_again_when_it_changes() {
        let pasta = std::env::temp_dir().join(format!("favela-antigas-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let ajustes = pasta.join("settings-nativo.ini");
        let escreve = |texto: &str| std::fs::write(pasta.join("settings.ini"), format!("[menu]\n{texto}")).unwrap();
        let linha = |chave: &str| menu_values(&ajustes).remove(chave);
        // Only the menu's own rows: the others are of files this test has not.
        let toma = || {
            toma_com(&ajustes, |v, l| matches!(v, Vai::Linha(c, _) if l.contains_key(*c)), |v, l| {
                if let Vai::Linha(c, valor) = v { l.insert((*c).to_owned(), valor.clone()); Ok(()) } else { Err("not here".into()) }
            });
        };
        std::fs::write(pasta.join("menu_style.ini"), "language = pt-BR\nds_triggers = 0\n").unwrap();
        escreve("prompts_style = keyboard\nds_triggers = on\nds_trigger_strength = 75\nmnk_sensitivity = 1.5\n");
        toma();
        assert_eq!((linha("prompts").as_deref(), linha("ds_trigger_strength").as_deref(), linha("ds_triggers").as_deref()), (Some("keys"), Some("75"), Some("0")));
        assert_eq!(linha("language").as_deref(), Some("pt-BR"));
        // Changed in this menu: it stays, until the launcher's changes.
        std::fs::write(pasta.join("menu_style.ini"), "prompts = xbox\n").unwrap();
        toma();
        assert_eq!(linha("prompts").as_deref(), Some("xbox"));
        escreve("prompts_style = playstation\nds_triggers = off\n");
        toma();
        assert_eq!((linha("prompts").as_deref(), linha("ds_triggers").as_deref()), (Some("playstation"), Some("0")));
        // The strength that an older version of this engine rounded is exact again; one chosen in this menu since then stays.
        escreve("ds_trigger_strength = 75\n");
        for (tinha, fica) in [("medium", "75"), ("weak", "weak"), ("67", "67")] {
            std::fs::write(pasta.join("menu_style.ini"), format!("ds_trigger_strength = {tinha}\n")).unwrap();
            toma();
            assert_eq!(linha("ds_trigger_strength").as_deref(), Some(fica), "{tinha}");
        }
        assert!(!std::fs::read_to_string(pasta.join(TOMADAS)).unwrap().contains("mnk_sensitivity"), "what failed is tried again");
        // Put back there: back here too; what was never taken over is left as it is.
        escreve("ds_trigger_strength = default\nds_triggers = default\n");
        std::fs::remove_file(pasta.join(TOMADAS)).unwrap();
        std::fs::write(pasta.join(TOMADAS), "ds_trigger_strength = 75\n").unwrap();
        std::fs::write(pasta.join("menu_style.ini"), "ds_trigger_strength = 75\nds_triggers = 0\n").unwrap();
        toma();
        assert_eq!((linha("ds_trigger_strength").as_deref(), linha("ds_triggers").as_deref()), (Some("100"), Some("0")));
        std::fs::remove_dir_all(pasta).unwrap();
    }

    #[test]
    fn the_favourite_mods_come_over_once() {
        for (_, nome) in MODS {
            assert!(crate::trainer::action_index(nome).is_some_and(|i| !crate::trainer::in_group(i)), "{nome}");
        }
        assert_eq!(favoritos("heal, vehicle_god,bullet_proof,fire_proof,fast_run,give_weapons,nothing"), "mod.heal,mod.invincible_vehicle,mod.proofs,gente.fast_run");
        let pasta = std::env::temp_dir().join(format!("favela-favoritos-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let ajustes = pasta.join("settings-nativo.ini");
        let tem = || menu_values(&ajustes).remove(acoes::FAVORITOS);
        for (antigos, quer) in [("default", None), ("off", None), ("heal,flip_vehicle", Some("mod.heal,mod.flip"))] {
            let _ = std::fs::remove_file(pasta.join(TOMADAS));
            std::fs::write(pasta.join("settings.ini"), format!("[menu]\nmods_favorites = {antigos}\n")).unwrap();
            favoritos_de_antes(&ajustes);
            assert_eq!(tem().as_deref(), quer, "{antigos}");
        }
        // Taken off in this menu since then: they do not come back.
        std::fs::write(pasta.join("menu_style.ini"), "language = pt-BR\n").unwrap();
        favoritos_de_antes(&ajustes);
        assert_eq!(tem(), None);
        // The streets are settings here, not mods: their rows come over all the same.
        assert_eq!(favoritos("ped_density,heal,traffic_density"), "crowd_density,mod.heal,traffic_density");
        for (_, chave) in AJUSTES {
            assert!(crate::panels::f1::base::settings::SETTINGS.iter().any(|o| o.key == chave), "{chave}");
        }
        std::fs::remove_dir_all(pasta).unwrap();
    }

    /// A file that is there and cannot be read (a folder by its name, for this test) is not one without lines: nothing is written, nothing is
    /// remembered as taken over, and the next start tries again.
    #[test]
    fn a_file_that_cannot_be_read_is_not_written_over() {
        let pasta = std::env::temp_dir().join(format!("favela-antigas-presa-{}", std::process::id()));
        std::fs::create_dir_all(pasta.join("menu_style.ini")).unwrap();
        let ajustes = pasta.join("settings-nativo.ini");
        std::fs::write(pasta.join("settings.ini"), "[menu]\nmods_favorites = heal\nprompts_style = xbox\n").unwrap();
        let toma = || {
            favoritos_de_antes(&ajustes);
            toma_com(&ajustes, |_, _| false, |v, l| {
                if let Vai::Linha(c, valor) = v {
                    l.insert((*c).to_owned(), valor.clone());
                }
                Ok(())
            });
        };
        toma();
        assert!(!pasta.join(TOMADAS).exists());
        std::fs::remove_dir(pasta.join("menu_style.ini")).unwrap();
        std::fs::write(pasta.join("menu_style.ini"), "language = pt-BR\n").unwrap();
        std::fs::create_dir(pasta.join(TOMADAS)).unwrap();
        toma();
        assert_eq!(std::fs::read_to_string(pasta.join("menu_style.ini")).unwrap(), "language = pt-BR\n");
        std::fs::remove_dir(pasta.join(TOMADAS)).unwrap();
        toma();
        let linhas = menu_values(&ajustes);
        assert_eq!([acoes::FAVORITOS, "prompts", "language"].map(|c| linhas.get(c).map(String::as_str)), [Some("mod.heal"), Some("xbox"), Some("pt-BR")]);
        std::fs::remove_dir_all(pasta).unwrap();
    }

    #[test]
    fn each_word_has_its_place_here() {
        assert_eq!(traduz("mnk_sensitivity", "0.8"), Some(Vai::Sensibilidade(0.8)));
        assert_eq!(traduz("mnk_lmb_melee", "off"), Some(Vai::Soco(false)));
        assert_eq!(traduz("ds_rumble", "40%"), Some(Vai::Vibracao("40".into())));
        assert_eq!(traduz("ds_trigger_strength", "25"), Some(Vai::Linha("ds_trigger_strength", "25".into())));
        assert_eq!((traduz("prompts_style", "sega"), traduz("mnk_invert_y", "talvez"), traduz("ds_rumble", "x")), (None, None, None));
        for (linha, valor) in [("prompts", "keys"), ("ds_triggers", "1"), ("ds_trigger_strength", "75")] {
            let onde = crate::panels::f1::extra::start(linha).unwrap();
            assert!(crate::panels::f1::extra::STARTS[onde].values.iter().any(|(v, _)| *v == valor), "{linha}");
        }
    }
}
