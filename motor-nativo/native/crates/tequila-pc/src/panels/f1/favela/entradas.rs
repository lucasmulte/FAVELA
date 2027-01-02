//! What the player set of the DualSense, of keyboard and mouse and of the key that marks a moment in FAVELA's own engine, as rows of this menu: the
//! same words at the same place (`settings.ini`, under `[menu]`), so that the launcher and the older engine read them too. (From `settings/menu.rs`
//! of that engine, GPL-3.0-or-later.)
use super::{acoes, fora};
use crate::funcoes::marca;
use crate::panels::f1::base::core::i18n;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use tequila_input::favela_luz::{self as luz, Mode};
use tequila_input::favela_som::{self as som, Route, Wireless};
use tequila_input::favela_teclado as teclado;

#[derive(Clone, Copy, PartialEq)]
enum Tipo {
    /// Only the words there are.
    Palavra,
    Porcento,
    Vezes,
    /// RRGGBB.
    Cor,
}

struct Opcao {
    chave: &'static str,
    palavras: &'static [&'static str],
    padrao: usize,
    tipo: Tipo,
    aba: &'static str,
    secao: &'static str,
}

const DESLIGA_LIGA: &[&str] = &["off", "on"];
const CORES: &[&str] = &["0040FF", "00C8FF", "00C828", "FFD000", "FF6000", "FF0000", "FF30D9", "9600FF", "FFFFFF"];
const PORCENTO: &[&str] = &["0", "10", "20", "30", "40", "50", "60", "70", "80", "90", "100"];
const CONTROLE: &str = "menu.tab.controle";
const TECLADO: &str = "menu.tab.keyboard_mouse";
const SOM: &str = "favela.section.sound";
const PS: &str = "look.section.pad";
const ENTRADA: &str = "look.section.input";

/// How far a trigger is pulled when the game sees it pulled whole.
const CURSO: &[&str] = &["100", "95", "90", "85", "80", "75", "70", "65", "60", "55", "50"];

const OPCOES: [Opcao; 19] = [
    Opcao { chave: "ds_lightbar", palavras: &["game", "fixed", "off"], padrao: 0, tipo: Tipo::Palavra, aba: CONTROLE, secao: PS },
    Opcao { chave: "ds_lightbar_color", palavras: CORES, padrao: 0, tipo: Tipo::Cor, aba: CONTROLE, secao: PS },
    Opcao { chave: "ds_lightbar_brightness", palavras: PORCENTO, padrao: 10, tipo: Tipo::Porcento, aba: CONTROLE, secao: PS },
    Opcao { chave: "ds_police", palavras: DESLIGA_LIGA, padrao: 1, tipo: Tipo::Palavra, aba: CONTROLE, secao: PS },
    Opcao { chave: "ds_audio_route", palavras: &["pad", "pc", "both", "off"], padrao: 1, tipo: Tipo::Palavra, aba: CONTROLE, secao: SOM },
    Opcao { chave: "ds_audio_content", palavras: &["calls", "calls_radio"], padrao: 1, tipo: Tipo::Palavra, aba: CONTROLE, secao: SOM },
    Opcao { chave: "ds_speaker_volume", palavras: PORCENTO, padrao: 10, tipo: Tipo::Porcento, aba: CONTROLE, secao: SOM },
    Opcao { chave: "ds_bt_haptics", palavras: &["hd", "rumble", "off"], padrao: 0, tipo: Tipo::Palavra, aba: CONTROLE, secao: "look.section.vibration" },
    // (Of Tequila 2.0.0, where the first three are on by themselves. Here the player asks for them: they change how the pad feels.)
    Opcao { chave: "ds_trigger_style", palavras: &["ps5", "enhanced"], padrao: 0, tipo: Tipo::Palavra, aba: CONTROLE, secao: PS },
    Opcao { chave: "ds_road_feel", palavras: &["off", "normal", "strong"], padrao: 0, tipo: Tipo::Palavra, aba: CONTROLE, secao: "look.section.vibration" },
    Opcao { chave: "ds_knocks", palavras: DESLIGA_LIGA, padrao: 0, tipo: Tipo::Palavra, aba: CONTROLE, secao: "look.section.vibration" },
    Opcao { chave: "pad_trigger_full_left", palavras: CURSO, padrao: 0, tipo: Tipo::Porcento, aba: CONTROLE, secao: ENTRADA },
    Opcao { chave: "pad_trigger_full_right", palavras: CURSO, padrao: 0, tipo: Tipo::Porcento, aba: CONTROLE, secao: ENTRADA },
    Opcao { chave: "mnk_aim_mult", palavras: &["0.5", "0.6", "0.7", "0.8", "0.9", "1.0", "1.1", "1.25", "1.5"], padrao: 5, tipo: Tipo::Vezes, aba: TECLADO, secao: "look.section.mouse" },
    Opcao { chave: "mnk_auto_sprint", palavras: DESLIGA_LIGA, padrao: 0, tipo: Tipo::Palavra, aba: TECLADO, secao: ENTRADA },
    Opcao { chave: "mnk_walk", palavras: &["hold", "toggle"], padrao: 0, tipo: Tipo::Palavra, aba: TECLADO, secao: ENTRADA },
    Opcao { chave: "mnk_ignore_with_pad", palavras: DESLIGA_LIGA, padrao: 0, tipo: Tipo::Palavra, aba: TECLADO, secao: ENTRADA },
    Opcao { chave: "mnk_steer_ramp", palavras: DESLIGA_LIGA, padrao: 0, tipo: Tipo::Palavra, aba: TECLADO, secao: "look.section.vehicle" },
    Opcao { chave: "mark_key", palavras: marca::TECLAS, padrao: 0, tipo: Tipo::Palavra, aba: "menu.tab.shortcuts", secao: "favela.section.keys" },
];

pub(super) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    let variavel = |chave: &str| match chave {
        "ds_police" => Some("LARP_DS_POLICE"),
        "ds_bt_haptics" => Some("LARP_DS_BT_HAPTICS"),
        "ds_lightbar" => Some("LARP_DS_LIGHTBAR"),
        _ => da_abertura(chave),
    };
    OPCOES.iter().map(|o| crate::settings::chaves::Chave { chave: o.chave, valores: o.palavras.to_vec(), variavel: variavel(o.chave), funciona: true }).collect()
}

/// The variable a part of the program reads once for this row, when it begins: the row counts from the next start on.
fn da_abertura(chave: &str) -> Option<&'static str> {
    match chave {
        "ds_trigger_style" => Some("LARP_DS_TRIGGER_STYLE"),
        "ds_road_feel" => Some("LARP_DS_ROAD_FEEL"),
        "ds_knocks" => Some("LARP_DS_KNOCKS"),
        "pad_trigger_full_left" | "pad_trigger_full_right" => Some(CURSOS),
        _ => None,
    }
}

/// Both triggers' in one: `100,70`.
const CURSOS: &str = "LARP_TRIGGER_FULL_AT";

/// What a text of [`CURSOS`] says of each.
fn cursos(dito: &str) -> [String; 2] {
    let (esquerdo, direito) = dito.split_once(',').unwrap_or((dito, dito));
    [esquerdo, direito].map(|p| p.trim().to_owned())
}

/// What one of these variables was before this menu gave it anything: somebody set it outside.
fn de_fora(variavel: &'static str) -> Option<String> {
    static VISTAS: Mutex<Vec<(&str, Option<String>)>> = Mutex::new(Vec::new());
    let mut vistas = VISTAS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, vista)) = vistas.iter().find(|(v, _)| *v == variavel) {
        return vista.clone();
    }
    let vista = std::env::var(variavel).ok().filter(|v| !v.trim().is_empty());
    vistas.push((variavel, vista.clone()));
    vista
}

/// Gives a variable that is read when its part begins what the row says.
fn da_na_abertura(chave: &str, variavel: &'static str, palavra: &str) {
    let valor = match chave {
        "pad_trigger_full_left" | "pad_trigger_full_right" => {
            let mut ambos = cursos(&std::env::var(CURSOS).unwrap_or_default()).map(|p| if p.is_empty() { "100".to_owned() } else { p });
            ambos[usize::from(chave.ends_with("right"))] = palavra.to_owned();
            ambos.join(",")
        }
        _ => palavra.to_owned(),
    };
    // SAFETY: Windows has a lock of its own for these.
    unsafe { std::env::set_var(variavel, valor) };
}

const MARCAR: &str = "mark_now";
const STEAM: &str = "steam_input";

pub(super) struct Entradas {
    /// The settings that are read; the rows are in the `settings.ini` beside them.
    pub(super) ajustes: PathBuf,
}

fn cor(palavra: &str) -> Option<[u8; 3]> {
    let hex = palavra.trim_start_matches('#');
    let n = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// What was written, if the option can be that.
fn serve(opcao: &Opcao, escrita: &str) -> Option<String> {
    if let Some(palavra) = opcao.palavras.iter().find(|p| p.eq_ignore_ascii_case(escrita)) {
        return Some((*palavra).to_owned());
    }
    let numero = escrita.trim_end_matches(['%', 'x']).parse::<f32>().ok().filter(|n| n.is_finite());
    match opcao.tipo {
        Tipo::Palavra if opcao.palavras == DESLIGA_LIGA => match escrita.to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Some("on".to_owned()),
            "0" | "false" | "no" => Some("off".to_owned()),
            _ => None,
        },
        Tipo::Palavra => None,
        Tipo::Porcento => numero.filter(|n| (0.0..=100.0).contains(n)).map(|n| format!("{n:.0}")),
        Tipo::Vezes => {
            let igual = opcao.palavras.iter().find(|p| p.parse::<f32>().ok() == numero).map(|p| (*p).to_owned());
            igual.or(numero.filter(|n| (0.1..=5.0).contains(n)).map(|n| n.to_string()))
        }
        Tipo::Cor => cor(escrita).map(|[r, g, b]| format!("{r:02X}{g:02X}{b:02X}")),
    }
}

/// This is how it is from now on.
fn vale(chave: &str, palavra: &str) {
    let liga = palavra == "on";
    let porcento = || palavra.parse::<f32>().map_or(100, |n| n.clamp(0.0, 100.0) as u8);
    match chave {
        "ds_lightbar" => luz::set_mode(Some(match palavra {
            "fixed" => Mode::Fixed,
            "off" => Mode::Off,
            _ => Mode::Game,
        })),
        "ds_lightbar_color" => cor(palavra).into_iter().for_each(luz::set_colour),
        "ds_lightbar_brightness" => luz::set_brightness(porcento()),
        "ds_police" => luz::set_police(liga),
        "ds_audio_route" => som::set_route(match palavra {
            "pad" => Route::Pad,
            "both" => Route::Both,
            "off" => Route::Off,
            _ => Route::Pc,
        }),
        "ds_audio_content" => som::set_only_calls(palavra == "calls"),
        "ds_speaker_volume" => som::set_volume(porcento()),
        "ds_bt_haptics" => som::set_wireless(som::wireless_in(Some(palavra))),
        "mnk_aim_mult" => teclado::set_aim_times(palavra.parse().unwrap_or(1.0)),
        "mnk_auto_sprint" => teclado::set_auto_run(liga),
        "mnk_walk" => teclado::set_walk_toggles(palavra == "toggle"),
        "mnk_ignore_with_pad" => teclado::set_pad_alone(liga),
        "mnk_steer_ramp" => teclado::set_steer_ramp(liga),
        "mark_key" => marca::usa_tecla(palavra),
        _ => {
            if let Some(variavel) = da_abertura(chave) {
                da_na_abertura(chave, variavel, palavra);
            }
        }
    }
}

fn texto(chave: &str) -> String {
    i18n::lookup(chave).unwrap_or(chave).to_owned()
}

/// A word as it is shown.
fn diz(opcao: &Opcao, palavra: &str) -> String {
    match opcao.tipo {
        Tipo::Porcento => format!("{palavra}%"),
        Tipo::Vezes => format!("× {palavra}"),
        Tipo::Cor => i18n::lookup(&format!("own.ds_lightbar_color.{}", palavra.to_ascii_lowercase())).map_or_else(|| format!("#{palavra}"), str::to_owned),
        Tipo::Palavra if opcao.chave == "mark_key" && palavra != "off" => palavra.to_ascii_uppercase(),
        Tipo::Palavra if matches!(palavra, "off" | "on") => texto(&format!("menu.choice.{palavra}")),
        Tipo::Palavra => texto(&format!("own.{}.{palavra}", opcao.chave)),
    }
}

impl Entradas {
    fn escrita(&self, opcao: &Opcao) -> Option<String> {
        serve(opcao, &acoes::lida(&self.ajustes, opcao.chave)?)
    }

    /// What an option is where the player's `[menu]` says nothing of it: what a variable says, else the usual.
    fn usual(opcao: &Opcao) -> &'static str {
        let variavel = |nome: &str| std::env::var(nome).ok().filter(|v| !v.trim().is_empty());
        let palavra = match opcao.chave {
            "ds_police" => variavel("LARP_DS_POLICE").and_then(|v| serve(opcao, v.trim())),
            "ds_bt_haptics" => variavel("LARP_DS_BT_HAPTICS").map(|v| {
                let como = match som::wireless_in(Some(&v)) {
                    Wireless::Fine => "hd",
                    Wireless::Motors => "rumble",
                    Wireless::Off => "off",
                };
                como.to_owned()
            }),
            // (The colours this engine's own row had.)
            "ds_lightbar" => variavel("LARP_DS_LIGHTBAR").map(|v| match v.trim().to_ascii_lowercase().as_str() {
                "off" | "0" => "off".to_owned(),
                "dynamic" | "auto" => "game".to_owned(),
                _ => "fixed".to_owned(),
            }),
            "pad_trigger_full_left" | "pad_trigger_full_right" => de_fora(CURSOS).and_then(|v| serve(opcao, &cursos(&v)[usize::from(opcao.chave.ends_with("right"))])),
            _ => da_abertura(opcao.chave).and_then(de_fora).and_then(|v| serve(opcao, v.trim())),
        };
        palavra.and_then(|p| opcao.palavras.iter().find(|q| **q == p)).unwrap_or(&opcao.palavras[opcao.padrao])
    }

    /// The values of a row and the one it has: one written by hand is among them.
    fn valores(&self, opcao: &Opcao) -> (Vec<String>, usize) {
        let mut palavras: Vec<String> = opcao.palavras.iter().map(|p| (*p).to_owned()).collect();
        let agora = self.escrita(opcao).unwrap_or_else(|| Self::usual(opcao).to_owned());
        let at = palavras.iter().position(|p| *p == agora).unwrap_or_else(|| {
            palavras.push(agora);
            palavras.len() - 1
        });
        (palavras, at)
    }

    /// What the file says of these keys counts from now on, also that it says nothing of them any more.
    pub(super) fn vale_de(&self, quais: &dyn Fn(&str) -> bool) {
        for opcao in OPCOES.iter().filter(|o| quais(o.chave)) {
            // (A light nobody chose here is as `LARP_DS_LIGHTBAR` has it, whose colours are more.)
            match opcao.chave {
                "ds_lightbar" if self.escrita(opcao).is_none() => luz::set_mode(None),
                "ds_lightbar_color" if self.escrita(opcao).is_none() => luz::forget_colour(),
                // (What somebody set outside stays as it is.)
                chave if da_abertura(chave).and_then(de_fora).is_some() && self.escrita(opcao).is_none() => {}
                _ => {
                    let (palavras, at) = self.valores(opcao);
                    vale(opcao.chave, &palavras[at]);
                }
            }
        }
    }

    /// Everything the file says, at the start.
    pub(super) fn comeca(&self) {
        self.vale_de(&|_| true);
    }
}

impl fora::Parte for Entradas {
    fn linhas(&self) -> Vec<fora::Linha> {
        let linha = |opcao: &Opcao| {
            let (palavras, agora) = self.valores(opcao);
            fora::Linha {
                chave: opcao.chave.to_owned(),
                aba: opcao.aba,
                secao: opcao.secao,
                rotulo: texto(&format!("own.{}.label", opcao.chave)),
                sobre: texto(&format!("own.{}.about", opcao.chave)),
                valores: palavras.iter().map(|p| diz(opcao, p)).collect(),
                agora,
                padrao: Some(opcao.padrao),
                faz: false,
            }
        };
        let mut linhas: Vec<_> = OPCOES.iter().map(linha).collect();
        linhas.push(fora::Linha {
            chave: MARCAR.to_owned(),
            aba: "menu.tab.shortcuts",
            secao: "favela.section.keys",
            rotulo: texto("home.mark.label"),
            sobre: texto("home.mark.about"),
            valores: vec![marca::nome_da_tecla().unwrap_or_else(|| texto("home.mark.no_key"))],
            faz: true,
            ..fora::Linha::default()
        });
        if teclado::steam_input() {
            linhas.insert(0, fora::Linha {
                chave: STEAM.to_owned(),
                aba: CONTROLE,
                secao: ENTRADA,
                rotulo: texto("controle.steam_input.label"),
                sobre: texto("controle.steam_input.about"),
                valores: vec![texto("controle.steam_input.value")],
                ..fora::Linha::default()
            });
        }
        linhas
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        if chave == MARCAR {
            return Some(i18n::format("mark.note", &[&marca::marca("F10")]));
        }
        let opcao = OPCOES.iter().find(|o| o.chave == chave)?;
        let (palavras, _) = self.valores(opcao);
        let palavra = palavras.get(valor?)?;
        vale(chave, palavra);
        acoes::escreve(&self.ajustes, chave, palavra)
    }
}

#[cfg(test)]
mod testes {
    use super::fora::Parte;
    use super::*;

    #[test]
    fn what_a_part_reads_as_it_begins_gets_its_variable() {
        let _so = crate::settings::alone();
        let antes: Vec<_> = ["LARP_DS_TRIGGER_STYLE", CURSOS].map(|v| (v, std::env::var(v).ok())).into();
        // SAFETY: `alone` keeps the other tests of the settings away, and Windows has a lock of its own for these.
        let poe = |v: &str, valor: Option<&str>| unsafe { valor.map_or_else(|| std::env::remove_var(v), |valor| std::env::set_var(v, valor)) };
        antes.iter().for_each(|(v, _)| poe(v, None));
        let pasta = std::env::temp_dir().join(format!("favela-abertura-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let parte = Entradas { ajustes: pasta.join("settings-nativo.ini") };
        let so = |chave: &str| matches!(chave, "ds_trigger_style" | "pad_trigger_full_left" | "pad_trigger_full_right");
        let agora = |v: &str| std::env::var(v).unwrap();
        // Nothing chosen: the triggers are the PS5's, and every pull is as long as it is.
        parte.vale_de(&so);
        assert_eq!((agora("LARP_DS_TRIGGER_STYLE"), agora(CURSOS)), ("ps5".to_owned(), "100,100".to_owned()));
        std::fs::write(pasta.join("settings.ini"), "[menu]\nds_trigger_style = enhanced\npad_trigger_full_right = 70\n").unwrap();
        parte.vale_de(&so);
        assert_eq!((agora("LARP_DS_TRIGGER_STYLE"), agora(CURSOS)), ("enhanced".to_owned(), "100,70".to_owned()));
        for (v, valor) in &antes {
            poe(v, valor.as_deref());
        }
        std::fs::remove_dir_all(pasta).unwrap();
    }

    #[test]
    fn the_older_engines_choices_are_these_rows() {
        let _so = crate::settings::alone();
        let pasta = std::env::temp_dir().join(format!("favela-entradas-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("settings.ini");
        std::fs::write(&arquivo, "[menu]\nds_lightbar = fixed\nds_lightbar_color = 12ab34\nds_lightbar_brightness = 35\nds_police = 0\nds_audio_route = tv\nmnk_aim_mult = 0.75\nmnk_walk = toggle\nmark_key = f3\n").unwrap();
        let parte = Entradas { ajustes: pasta.join("settings-nativo.ini") };
        let agora = |chave: &str| parte.linhas().into_iter().find(|l| l.chave == chave).map(|l| (l.valores[l.agora].clone(), Some(l.agora) == l.padrao)).unwrap();
        assert_eq!(agora("ds_lightbar_color"), ("#12AB34".to_owned(), false));
        assert_eq!(agora("ds_lightbar_brightness"), ("35%".to_owned(), false));
        assert_eq!(agora("mnk_aim_mult"), ("× 0.75".to_owned(), false));
        assert_eq!(agora("mark_key"), ("F3".to_owned(), false));
        assert!(!agora("ds_police").1 && !agora("mnk_walk").1);
        assert!(agora("ds_audio_route").1 && agora("ds_speaker_volume").1, "a word it cannot be is the usual one");
        assert_eq!(parte.escolhe("ds_audio_content", Some(0)), None);
        assert!(!agora("ds_audio_content").1);
        assert!(std::fs::read_to_string(&arquivo).unwrap().contains("ds_audio_content = calls"));
        assert_eq!(parte.escolhe("ds_audio_content", Some(9)), None);
        // Every row has its own words, in whatever language is shown.
        super::super::LIGADO.set(true);
        i18n::set_extra(super::super::textos::extra);
        let chave = |t: &str| ["own.", "home.", "mark.", "menu."].iter().any(|de| t.starts_with(de));
        for l in parte.linhas() {
            assert!(!chave(&l.rotulo) && !chave(&l.sobre) && !l.valores.iter().any(|v| chave(v)), "{}: {} {:?}", l.chave, l.rotulo, l.valores);
        }
        super::super::LIGADO.set(false);
        // (The colours of the file have no `#` before them: there it begins a remark.)
        assert_eq!((cor("0040ff"), cor("40ff"), serve(&OPCOES[1], "nothex")), (Some([0, 0x40, 0xFF]), None, None));
        som::set_only_calls(false);
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
