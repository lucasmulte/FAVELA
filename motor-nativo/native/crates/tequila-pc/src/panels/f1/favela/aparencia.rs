//! How large the menu is and how much of the game its background covers, as the launcher and FAVELA's older engine have it: `menu_scale` and
//! `menu_opacity` in `settings.ini` under `[menu]`. While nobody has chosen, it is what this engine's menu was before (`see` of the menu's own file).
//! (From `settings/menu.rs` of that engine, GPL-3.0-or-later.)
use super::{acoes, fora};
use crate::panels::f1::base::core::i18n;
use crate::panels::f1::{menu, menu_value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

const TAMANHO: &str = "menu_scale";
const COBRE: &str = "menu_opacity";

struct Opcao {
    chave: &'static str,
    palavras: &'static [&'static str],
    padrao: usize,
    /// The least and the most a hand may write.
    de: u8,
    ate: u8,
    /// What was chosen; 0: nothing.
    vale: &'static AtomicU8,
}

static DO_TAMANHO: AtomicU8 = AtomicU8::new(0);
static DO_COBRE: AtomicU8 = AtomicU8::new(0);

static OPCOES: [Opcao; 2] = [
    Opcao { chave: TAMANHO, palavras: &["80", "90", "100", "110", "125", "150"], padrao: 2, de: 80, ate: 150, vale: &DO_TAMANHO },
    // (A fifth of the game shows through by itself: `menu::SEE_DEFAULT`.)
    Opcao { chave: COBRE, palavras: &["40", "60", "80", "100"], padrao: 2, de: 40, ate: 100, vale: &DO_COBRE },
];

pub(super) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    OPCOES.iter().map(|o| crate::settings::chaves::Chave { chave: o.chave, valores: o.palavras.to_vec(), variavel: None, funciona: true }).collect()
}

/// The menu's size in percent; `outro`: what the menu around this one has.
pub(super) fn tamanho(outro: u32) -> u32 {
    match DO_TAMANHO.load(Relaxed) {
        0 => outro.clamp(80, 125),
        n => u32::from(n),
    }
}

/// How much of the game shows through, in percent; `outro`: as the menu's own file has it.
pub(super) fn transparencia(outro: u8) -> u8 {
    match DO_COBRE.load(Relaxed) {
        0 => outro.min(60),
        n => 100 - n.min(100),
    }
}

/// An import of before this row says how much shows through (`see`): where the player chose here, the row says that too.
pub(in crate::panels::f1) fn importa_o_fundo(ajustes: &Path, ve: u8) {
    let parte = DaAparencia { ajustes: ajustes.to_owned() };
    if acoes::lida(ajustes, COBRE).is_some_and(|v| !v.eq_ignore_ascii_case("default")) {
        let _ = acoes::escreve(ajustes, COBRE, &(100 - ve.min(60)).to_string());
        parte.vale(&|chave| chave == COBRE);
    }
}

pub(super) struct DaAparencia {
    /// The settings that are read; the rows are in the `settings.ini` beside them.
    pub(super) ajustes: PathBuf,
}

fn numero(opcao: &Opcao, escrita: &str) -> Option<u8> {
    escrita.trim_end_matches('%').trim().parse::<u8>().ok().filter(|n| (opcao.de..=opcao.ate).contains(n))
}

impl DaAparencia {
    fn escrita(&self, opcao: &Opcao) -> Option<u8> {
        numero(opcao, &acoes::lida(&self.ajustes, opcao.chave)?)
    }

    /// The values of a row and the one it has: one written by hand is among them.
    fn valores(&self, opcao: &Opcao) -> (Vec<u8>, usize) {
        let mut todos: Vec<u8> = opcao.palavras.iter().filter_map(|p| p.parse().ok()).collect();
        let do_menu = || {
            let ve = menu_value(&self.ajustes, "see")?.parse::<u8>().ok().filter(|v| menu::SEES.contains(v))?;
            Some(100 - ve.min(60))
        };
        let agora = self.escrita(opcao).or_else(|| if opcao.chave == COBRE { do_menu() } else { None }).unwrap_or(todos[opcao.padrao]);
        let at = todos.iter().position(|n| *n == agora).unwrap_or_else(|| {
            todos.push(agora);
            todos.len() - 1
        });
        (todos, at)
    }

    /// What the file says of these keys counts from now on.
    pub(super) fn vale(&self, quais: &dyn Fn(&str) -> bool) {
        for opcao in OPCOES.iter().filter(|o| quais(o.chave)) {
            opcao.vale.store(self.escrita(opcao).unwrap_or(0), Relaxed);
        }
    }
}

impl fora::Parte for DaAparencia {
    fn linhas(&self) -> Vec<fora::Linha> {
        let texto = |chave: &str, parte: &str| i18n::lookup(&format!("own.{chave}.{parte}")).unwrap_or(chave).to_owned();
        let linha = |opcao: &Opcao| {
            let (todos, agora) = self.valores(opcao);
            fora::Linha {
                chave: opcao.chave.to_owned(),
                aba: "menu.tab.screen",
                secao: "favela.section.menu",
                rotulo: texto(opcao.chave, "label"),
                sobre: texto(opcao.chave, "about"),
                valores: todos.iter().map(|n| format!("{n}%")).collect(),
                agora,
                padrao: Some(opcao.padrao),
                faz: false,
            }
        };
        OPCOES.iter().map(linha).collect()
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        let opcao = OPCOES.iter().find(|o| o.chave == chave)?;
        let (todos, _) = self.valores(opcao);
        let n = *todos.get(valor?)?;
        opcao.vale.store(n, Relaxed);
        acoes::escreve(&self.ajustes, chave, &n.to_string())
    }
}

#[cfg(test)]
mod testes {
    use super::fora::Parte;
    use super::*;

    #[test]
    fn the_launchers_size_and_opacity_are_the_menus() {
        let _so = crate::settings::alone();
        let pasta = std::env::temp_dir().join(format!("favela-aparencia-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("settings.ini");
        let parte = DaAparencia { ajustes: pasta.join("settings-nativo.ini") };
        let escreve = |texto: &str| {
            std::fs::write(&arquivo, format!("[menu]\n{texto}")).unwrap();
            parte.vale(&|_| true);
        };
        let agora = |chave: &str| parte.linhas().into_iter().find(|l| l.chave == chave).map(|l| (l.valores[l.agora].clone(), Some(l.agora) == l.padrao)).unwrap();
        // Nobody chose: as it was.
        escreve("");
        assert_eq!((tamanho(100), tamanho(200), transparencia(20), transparencia(80)), (100, 125, 20, 60));
        assert_eq!((agora(TAMANHO), agora(COBRE)), (("100%".to_owned(), true), ("80%".to_owned(), true)));
        std::fs::write(pasta.join("menu_style.ini"), "see = 30\n").unwrap();
        assert_eq!(agora(COBRE), ("70%".to_owned(), false));
        // The launcher's, also with a sign, and one between two of them.
        escreve("menu_scale = 150%\nmenu_opacity = 100\n");
        assert_eq!((tamanho(100), transparencia(20)), (150, 0));
        escreve("menu_scale = 105\nmenu_opacity = 7\n");
        assert_eq!((tamanho(100), agora(TAMANHO).0, transparencia(20)), (105, "105%".to_owned(), 20));
        // Chosen here: at once, and in the launcher's file.
        assert_eq!((parte.escolhe(COBRE, Some(1)), parte.escolhe(TAMANHO, Some(0))), (None, None));
        assert_eq!((tamanho(100), transparencia(20)), (80, 40));
        let texto = std::fs::read_to_string(&arquivo).unwrap();
        assert!(texto.contains("menu_scale = 80") && texto.contains("menu_opacity = 60"), "{texto}");
        assert_eq!((parte.escolhe(TAMANHO, Some(99)), parte.escolhe("nada", Some(0))), (None, None));
        // An old export says it the other way round.
        importa_o_fundo(&parte.ajustes, 10);
        assert_eq!(transparencia(20), 10);
        // Only what is asked for is taken.
        std::fs::write(&arquivo, "[menu]\nmenu_scale = 110\nmenu_opacity = 100\n").unwrap();
        parte.vale(&|chave| chave == TAMANHO);
        assert_eq!((tamanho(100), transparencia(20)), (110, 10));
        // (The other tests of this process have the menu as it comes.)
        escreve("");
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
