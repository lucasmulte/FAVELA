//! The rows of the small window of mods (`panels::janelinha`): what opens it, on which side it is, how large, how much of the game it covers. Kept in
//! `settings.ini` under `[menu]`, by the names and words of FAVELA's own engine (`larp-hle` `mods.rs`, GPL-3.0-or-later), so a player's stay.
use super::{acoes, fora};
use crate::panels::f1::base::core::i18n;
use crate::panels::janelinha::{self, Ajuste};
use std::path::PathBuf;
use tequila_input::favela_janela::{self as no_controle, Como};

struct Opcao {
    chave: &'static str,
    /// The words of the file, the first the default but where `padrao` says another.
    palavras: &'static [&'static str],
    padrao: usize,
}

const TECLA: &str = "mods_window_key";
const CONTROLE: &str = "mods_window_pad";
const TEMPO: &str = "mods_window_hold";
const ABRIR: &str = "mods_window_now";
const SECAO: &str = "mods.group.window";

/// The keys it can open with, as the file has them, and Windows' numbers for them. (F9 is the counter's, F10 the menu's.)
const TECLAS: &[&str] = &[
    "off", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F11", "F12", "Insert", "Home", "End", "PageUp", "PageDown", "Num0", "Num1", "Num2", "Num3",
    "Num4", "Num5", "Num6", "Num7", "Num8", "Num9", "NumDivide", "NumMultiply", "NumMinus", "NumPlus",
];
const VKS: [u8; 30] = [
    0, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x7a, 0x7b, 0x2d, 0x24, 0x23, 0x21, 0x22, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6f, 0x6a, 0x6d, 0x6b,
];
const COMOS: [Como; 6] = [Como::Nada, Como::Rb, Como::Lb, Como::View, Como::Menu, Como::Guia];

const OPCOES: [Opcao; 7] = [
    Opcao { chave: TECLA, palavras: TECLAS, padrao: 0 },
    Opcao { chave: CONTROLE, palavras: &["off", "rb+down", "lb+down", "hold-view", "hold-menu", "hold-ps"], padrao: 0 },
    Opcao { chave: TEMPO, palavras: &["500", "1000", "1500"], padrao: 1 },
    Opcao { chave: "mods_window_side", palavras: &["right", "left"], padrao: 0 },
    Opcao { chave: "mods_window_scale", palavras: &["100", "85", "125", "150"], padrao: 0 },
    Opcao { chave: "mods_window_opacity", palavras: &["100", "85", "70"], padrao: 0 },
    Opcao { chave: "mods_window_place", palavras: &["side", "top", "middle"], padrao: 0 },
];

/// For the launcher's list.
pub(super) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    let uma = |chave, valores| crate::settings::chaves::Chave { chave, valores, variavel: None, funciona: true };
    // (The places kept by the mods are beside them: `x,y,z` five times, `-` for none, joined with `;`.)
    let lugares = uma(crate::trainer::PLACES_KEY, vec!["default", "-;-;-;-;-"]);
    OPCOES.iter().map(|o| uma(o.chave, o.palavras.to_vec())).chain(std::iter::once(lugares)).collect()
}

pub(super) struct DaJanela {
    /// The settings that are read; the rows are in the `settings.ini` beside them.
    pub(super) ajustes: PathBuf,
}

/// A key's name on the row, with a mark where it does something else too.
fn nome_da_tecla(at: usize) -> String {
    let nome = match TECLAS[at] {
        "off" => return "—".to_owned(),
        "PageUp" => "Page Up",
        "PageDown" => "Page Down",
        "NumDivide" => "Num /",
        "NumMultiply" => "Num *",
        "NumMinus" => "Num -",
        "NumPlus" => "Num +",
        outra => match outra.strip_prefix("Num") {
            Some(n) => return format!("Num {n}"),
            None => outra,
        },
    };
    if aviso(at).is_some() { format!("{nome} ⚠") } else { nome.to_owned() }
}

/// What else that key does.
fn aviso(at: usize) -> Option<&'static str> {
    Some(match TECLAS[at] {
        "F6" => "mods.window.warn.f6",
        "F7" => "mods.window.warn.f7",
        "F8" => "mods.window.warn.f8",
        "F12" => "mods.window.warn.f12",
        _ if e_de_outro(VKS[at]) => "mods.window.warn.taken",
        _ => return None,
    })
}

/// Whether the player has that key for something else of this menu's: marking a moment, the panel of F9, a picture, the reader. The window has it first.
fn e_de_outro(vk: u8) -> bool {
    let tecla = usize::from(vk);
    vk != 0 && (crate::funcoes::marca::e_a_tecla(tecla) || crate::panels::is_overlay_key(tecla) || crate::screenshot::is_key(tecla) || crate::voz::leitor::tem_a_tecla(vk) || crate::scene::photo::is_key(tecla, true))
}

/// Whether the pad's word at `at` is a button that opens this menu already, so that the window never sees it: PS or Guide, held alone.
fn e_do_menu(at: usize) -> bool {
    COMOS[at] == Como::Guia && tequila_input::favela_chord::has_guide()
}

fn diz(opcao: &Opcao, at: usize) -> String {
    let palavra = opcao.palavras[at];
    let texto = |chave: String| i18n::lookup(&chave).unwrap_or(palavra).to_owned();
    match opcao.chave {
        TECLA => nome_da_tecla(at),
        CONTROLE if at == 0 => "—".to_owned(),
        CONTROLE => texto(format!("mods.pad.{}", palavra.replace(['+', '-'], "_"))) + if e_do_menu(at) { " ⚠" } else { "" },
        TEMPO => i18n::format("favela.hold.ms", &[&["0.5", "1", "1.5"][at]]),
        "mods_window_side" => texto(format!("mods.side.{palavra}")),
        "mods_window_place" => texto(format!("mods.place.{palavra}")),
        _ => format!("{palavra}%"),
    }
}

impl DaJanela {
    /// Which of its words a row has.
    fn agora(&self, opcao: &Opcao) -> usize {
        let escrita = acoes::lida(&self.ajustes, opcao.chave);
        escrita.and_then(|e| opcao.palavras.iter().position(|p| p.eq_ignore_ascii_case(&e))).unwrap_or(opcao.padrao)
    }

    fn de(&self, chave: &str) -> usize {
        OPCOES.iter().find(|o| o.chave == chave).map_or(0, |o| self.agora(o))
    }

    fn vale(&self, opcao: &Opcao, at: usize) {
        let numero = opcao.palavras[at].parse().unwrap_or(100);
        janelinha::configura(match opcao.chave {
            TECLA => Ajuste::Tecla(VKS[at]),
            CONTROLE | TEMPO => {
                let (como, tempo) = if opcao.chave == CONTROLE { (at, self.de(TEMPO)) } else { (self.de(CONTROLE), at) };
                return no_controle::set(COMOS[como], [500, 1000, 1500][tempo]);
            }
            "mods_window_side" => Ajuste::Esquerda(at == 1),
            "mods_window_scale" => Ajuste::Tamanho(numero),
            "mods_window_opacity" => Ajuste::Cobre(numero),
            _ => Ajuste::Posicao(at as u8),
        });
    }

    /// Everything the file says, at the start.
    pub(super) fn comeca(&self) {
        self.vale_de(&|_| true);
        janelinha::recentes_do_arquivo(&acoes::lida(&self.ajustes, "mods_recent").unwrap_or_default());
    }
}

impl DaJanela {
    /// What the file says of these keys counts from now on. (The last mods used are the window's own while the game runs.)
    pub(super) fn vale_de(&self, quais: &dyn Fn(&str) -> bool) {
        for opcao in OPCOES.iter().filter(|o| quais(o.chave)) {
            self.vale(opcao, self.agora(opcao));
        }
    }
}

impl fora::Parte for DaJanela {
    fn linhas(&self) -> Vec<fora::Linha> {
        let texto = |chave: &str, parte: &str| i18n::lookup(&format!("{}.{parte}", chave.replacen("mods_window", "mods.window", 1))).unwrap_or(chave).to_owned();
        let abrir = fora::Linha {
            chave: ABRIR.to_owned(),
            aba: "menu.tab.mods",
            secao: SECAO,
            rotulo: texto(ABRIR, "label"),
            sobre: texto(ABRIR, "about"),
            valores: vec![i18n::text("menu.hint.do").to_owned()],
            faz: true,
            ..Default::default()
        };
        let linha = |opcao: &Opcao| {
            let agora = self.agora(opcao);
            let mais = match opcao.chave {
                TECLA => aviso(agora),
                CONTROLE if e_do_menu(agora) => Some("mods.window.warn.ps"),
                _ => None,
            };
            let mais = mais.map(|a| format!(" {}", i18n::text(a)));
            fora::Linha {
                chave: opcao.chave.to_owned(),
                aba: "menu.tab.mods",
                secao: SECAO,
                rotulo: texto(opcao.chave, "label"),
                sobre: texto(opcao.chave, "about") + &mais.unwrap_or_default(),
                valores: (0..opcao.palavras.len()).map(|at| diz(opcao, at)).collect(),
                agora,
                padrao: Some(opcao.padrao),
                faz: false,
            }
        };
        std::iter::once(abrir).chain(OPCOES.iter().map(linha)).collect()
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        if chave == ABRIR {
            janelinha::abre_depois_do_menu();
            return None;
        }
        let opcao = OPCOES.iter().find(|o| o.chave == chave)?;
        let at = valor.filter(|at| *at < opcao.palavras.len())?;
        self.vale(opcao, at);
        acoes::escreve(&self.ajustes, chave, opcao.palavras[at])
    }
}

#[cfg(test)]
mod testes {
    use super::fora::Parte;
    use super::*;

    #[test]
    fn the_windows_rows_are_kept_by_the_names_the_other_engine_has() {
        let _um = janelinha::UM_POR_VEZ.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(TECLAS.len(), VKS.len());
        let pasta = std::env::temp_dir().join(format!("favela-janela-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("settings.ini");
        std::fs::write(&arquivo, "[menu]\nmods_window_key = pageup\nmods_window_pad = HOLD-VIEW\nmods_window_side = default\nmods_window_scale = 125\n").unwrap();
        let parte = DaJanela { ajustes: pasta.join("settings-nativo.ini") };
        let agora = |chave: &str| parte.linhas().into_iter().find(|l| l.chave == chave).map(|l| l.agora).unwrap();
        assert_eq!([agora(TECLA), agora(CONTROLE), agora(TEMPO), agora("mods_window_side"), agora("mods_window_scale")], [14, 3, 1, 0, 2]);
        parte.comeca();
        assert_eq!(no_controle::como(), Como::View);
        for (chave, at) in [(TECLA, 5), (CONTROLE, 0), (TEMPO, 2), ("mods_window_side", 1), ("mods_window_opacity", 2), ("mods_window_place", 1)] {
            assert_eq!(parte.escolhe(chave, Some(at)), None);
            assert_eq!(agora(chave), at, "{chave}");
        }
        assert_eq!((parte.escolhe(TECLA, Some(99)), parte.escolhe("nada", Some(0)), no_controle::como()), (None, None, Como::Nada));
        let texto = std::fs::read_to_string(&arquivo).unwrap();
        assert!(["mods_window_key = F5", "mods_window_pad = off", "mods_window_hold = 1500", "mods_window_side = left"].iter().all(|l| texto.contains(l)), "{texto}");
        // (The other tests of this process have it as it comes.)
        std::fs::write(&arquivo, "").unwrap();
        parte.comeca();
        std::fs::remove_dir_all(pasta).unwrap();
    }

    #[test]
    fn the_ps_button_is_marked_where_it_opens_the_menu_already() {
        use tequila_input::favela_chord as menu;
        let _so = crate::settings::alone();
        let (ps, view) = (5, 3);
        let marcada = |at: usize| diz(&OPCOES[1], at).ends_with('⚠');
        menu::set(menu::DEFAULT, menu::DEFAULT_HOLD_MS);
        menu::set_guide_hold(false);
        assert_eq!((COMOS[ps], OPCOES[1].palavras[ps], marcada(ps)), (Como::Guia, "hold-ps", false));
        // By the menu's own row, and by the button being the whole combination.
        menu::set_guide_hold(true);
        assert!(marcada(ps) && !marcada(view) && !marcada(0));
        menu::set_guide_hold(false);
        menu::set(menu::GUIDE, menu::DEFAULT_HOLD_MS);
        assert!(marcada(ps) && !marcada(view));
        menu::set(menu::DEFAULT, menu::DEFAULT_HOLD_MS);
        assert!(!marcada(ps));
    }

    #[test]
    fn a_key_that_does_something_else_is_marked() {
        assert_eq!([nome_da_tecla(0), nome_da_tecla(5), nome_da_tecla(6), nome_da_tecla(16), nome_da_tecla(29)], ["—", "F5", "F6 ⚠", "Num 0", "Num +"]);
        assert!(!TECLAS.iter().any(|t| ["F9", "F10"].contains(t)));
        // One the player has for something else is marked too, and no key at all never is.
        assert!(!e_de_outro(0));
        assert_eq!(chaves().iter().map(|c| c.chave).collect::<Vec<_>>(), OPCOES.iter().map(|o| o.chave).chain(["mods_places"]).collect::<Vec<_>>());
    }
}
