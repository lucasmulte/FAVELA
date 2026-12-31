//! The pad's rows that this menu brought from FAVELA's own engine: the sticks' dead zones, the camera's speed, curve and direction, and the PS or Guide
//! button that opens the menu. Kept where they were, in `settings.ini` under `[menu]`, with the words the launcher writes.
use super::{acoes, fora};
use crate::panels::f1::base::core::i18n;
use std::path::PathBuf;
use tequila_input::favela_feel::{self as analogicos, Curve};
use tequila_input::favela_janela::{self, Como};

struct Opcao {
    chave: &'static str,
    palavras: &'static [&'static str],
    padrao: usize,
    unidade: &'static str,
}

const ZONAS: &[&str] = &["game", "0", "5", "10", "15", "20", "25", "30", "40"];
const DESLIGA_LIGA: &[&str] = &["off", "on"];
const OPCOES: [Opcao; 6] = [
    Opcao { chave: "pad_dead_left", palavras: ZONAS, padrao: 0, unidade: "%" },
    Opcao { chave: "pad_dead_right", palavras: ZONAS, padrao: 0, unidade: "%" },
    Opcao { chave: "pad_look_sens", palavras: &["0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "3.0"], padrao: 2, unidade: "×" },
    Opcao { chave: "pad_look_curve", palavras: &["linear", "smooth", "precise"], padrao: 0, unidade: "" },
    Opcao { chave: "pad_invert_y", palavras: DESLIGA_LIGA, padrao: 0, unidade: "" },
    Opcao { chave: GUIA, palavras: DESLIGA_LIGA, padrao: 0, unidade: "" },
];
const GUIA: &str = "pad_guide_hold";

pub(super) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    OPCOES.iter().map(|o| crate::settings::chaves::Chave { chave: o.chave, valores: o.palavras.to_vec(), variavel: None, funciona: true }).collect()
}

pub(super) struct DoControle {
    /// The settings that are read; the rows are in the `settings.ini` beside them.
    pub(super) ajustes: PathBuf,
}

/// What the player has in the file counts from now on.
fn vale(opcao: &Opcao, palavra: &str) {
    let numero = palavra.parse::<f32>().ok().filter(|n| n.is_finite());
    let zona = numero.map(|n| n.round().clamp(0.0, 50.0) as u8);
    match opcao.chave {
        "pad_dead_left" => analogicos::set_dead_left(zona),
        "pad_dead_right" => analogicos::set_dead_right(zona),
        "pad_look_sens" => analogicos::set_look(numero.unwrap_or(1.0)),
        "pad_look_curve" => analogicos::set_curve(match palavra {
            "smooth" => Curve::Smooth,
            "precise" => Curve::Precise,
            _ => Curve::Linear,
        }),
        "pad_invert_y" => analogicos::set_invert_y(palavra == "on"),
        _ => tequila_input::favela_chord::set_guide_hold(palavra == "on"),
    }
}

/// A word as it is shown.
fn diz(opcao: &Opcao, palavra: &str) -> String {
    if palavra.parse::<f32>().is_ok() {
        return if opcao.unidade == "×" { format!("× {palavra}") } else { format!("{palavra}{}", opcao.unidade) };
    }
    let chave = match palavra {
        "off" | "on" => format!("menu.choice.{palavra}"),
        _ => format!("own.{}.{palavra}", if opcao.chave == "pad_look_curve" { opcao.chave } else { "pad_dead" }),
    };
    i18n::lookup(&chave).unwrap_or(palavra).to_owned()
}

impl DoControle {
    /// The word in the file, none for the default.
    fn escrita(&self, opcao: &Opcao) -> Option<String> {
        acoes::lida(&self.ajustes, opcao.chave).filter(|v| !v.eq_ignore_ascii_case("default"))
    }

    /// The values of a row and the one it has: one written by hand is among them.
    fn valores(&self, opcao: &Opcao) -> (Vec<String>, usize) {
        let mut palavras: Vec<String> = opcao.palavras.iter().map(|p| (*p).to_owned()).collect();
        let Some(escrita) = self.escrita(opcao) else { return (palavras, opcao.padrao) };
        let igual = |p: &String| p.eq_ignore_ascii_case(&escrita) || p.parse::<f32>().is_ok_and(|a| escrita.parse::<f32>() == Ok(a));
        let at = palavras.iter().position(igual).unwrap_or_else(|| {
            if opcao.unidade.is_empty() || escrita.parse::<f32>().is_err() {
                return opcao.padrao;
            }
            palavras.push(escrita.clone());
            palavras.len() - 1
        });
        (palavras, at)
    }

    /// Everything the file says, at the start.
    pub(super) fn comeca(&self) {
        self.vale_de(&|_| true);
    }

    /// What the file says of these keys counts from now on.
    pub(super) fn vale_de(&self, quais: &dyn Fn(&str) -> bool) {
        for opcao in OPCOES.iter().filter(|o| quais(o.chave)) {
            let (palavras, at) = self.valores(opcao);
            vale(opcao, &palavras[at]);
        }
    }
}

impl fora::Parte for DoControle {
    fn linhas(&self) -> Vec<fora::Linha> {
        let linha = |opcao: &Opcao| {
            let (palavras, agora) = self.valores(opcao);
            let texto = |parte: &str| i18n::lookup(&format!("own.{}.{parte}", opcao.chave)).unwrap_or(opcao.chave).to_owned();
            let guia = opcao.chave == GUIA;
            // (The window of mods waits for the same button: the menu has it first.)
            let janelinha = (guia && agora == 1 && favela_janela::como() == Como::Guia).then(|| format!(" {}", i18n::text("mods.window.warn.ps")));
            fora::Linha {
                chave: opcao.chave.to_owned(),
                aba: if guia { "menu.tab.my_pad" } else { "menu.tab.controle" },
                secao: if guia { "favela.section.chord" } else { "favela.section.sticks" },
                rotulo: texto("label"),
                sobre: texto("about") + &janelinha.unwrap_or_default(),
                valores: palavras.iter().map(|p| diz(opcao, p)).collect(),
                agora,
                padrao: Some(opcao.padrao),
                faz: false,
            }
        };
        OPCOES.iter().map(linha).collect()
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        let opcao = OPCOES.iter().find(|o| o.chave == chave)?;
        let (palavras, _) = self.valores(opcao);
        let palavra = palavras.get(valor?)?;
        vale(opcao, palavra);
        acoes::escreve(&self.ajustes, chave, palavra)
    }
}

#[cfg(test)]
mod testes {
    use super::fora::Parte;
    use super::*;

    #[test]
    fn the_pads_rows_are_kept_where_the_launcher_has_them() {
        let _so = crate::settings::alone();
        let pasta = std::env::temp_dir().join(format!("favela-controle-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("settings.ini");
        std::fs::write(&arquivo, "[picture]\nreflex = on\n\n[menu]\nmenu_chord = y+up\npad_dead_left = 12\npad_look_curve = precise\npad_look_sens = 1\n").unwrap();
        let parte = DoControle { ajustes: pasta.join("settings-nativo.ini") };
        let agora = |chave: &str| parte.linhas().into_iter().find(|l| l.chave == chave).map(|l| (l.valores[l.agora].clone(), l.agora == l.padrao.unwrap())).unwrap();
        assert_eq!(agora("pad_dead_left"), ("12%".to_owned(), false));
        assert_eq!(agora("pad_look_sens"), ("× 1.0".to_owned(), true));
        assert!(!agora("pad_look_curve").1 && agora("pad_invert_y").1 && agora(GUIA).1);
        assert_eq!(parte.escolhe("pad_look_curve", Some(0)), None);
        assert_eq!(parte.escolhe("pad_dead_right", Some(3)), None);
        assert_eq!((parte.escolhe("nada", Some(0)), parte.escolhe("pad_dead_right", Some(99))), (None, None));
        assert_eq!(agora("pad_dead_right"), ("10%".to_owned(), false));
        let texto = std::fs::read_to_string(&arquivo).unwrap();
        assert!(texto.contains("menu_chord = y+up") && texto.contains("pad_look_curve = linear") && texto.contains("reflex = on"), "{texto}");
        assert!(texto.split("[menu]").nth(1).unwrap().contains("pad_dead_right = 10"), "{texto}");
        // (The other tests of this process have the sticks as they come.)
        std::fs::write(&arquivo, "").unwrap();
        parte.comeca();
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
