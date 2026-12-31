//! Three rows of how the pads are read, from FAVELA's own engine (`larp-hle` `settings/menu.rs`, `gameinput/sdl.rs`, `gameinput/drop_pause.rs`,
//! GPL-3.0-or-later): by SDL or by Windows alone, whether a pad with Nintendo's letters goes by what is written on its buttons, and whether the game
//! notices that the pad in use went. Kept where they were, in `settings.ini` under
//! `[menu]`, with the words the launcher writes.
use super::{acoes, fora};
use crate::panels::f1::base::core::i18n;
use std::path::PathBuf;
use tequila_input::pads;

struct Opcao {
    chave: &'static str,
    /// The words of the file, the first the default: what changes nothing.
    palavras: [&'static str; 2],
}

const FONTE: &str = "pad_source";
const LETRAS: &str = "pad_label_swap";
const QUEDA: &str = "pad_drop_screen";
const OPCOES: [Opcao; 3] = [
    Opcao { chave: FONTE, palavras: ["auto", "native"] },
    Opcao { chave: LETRAS, palavras: ["off", "on"] },
    Opcao { chave: QUEDA, palavras: ["off", "on"] },
];

/// For the launcher's list.
pub(super) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    OPCOES.iter().map(|o| crate::settings::chaves::Chave { chave: o.chave, valores: o.palavras.to_vec(), variavel: None, funciona: true }).collect()
}

pub(super) struct DaLeitura {
    /// The settings that are read; the rows are in the `settings.ini` beside them.
    pub(super) ajustes: PathBuf,
}

/// What the player has in the file counts: the source for the pads that are not looked for yet, the others at once.
fn vale(chave: &str, at: usize) {
    match chave {
        FONTE => pads::set_native_source(at == 1),
        LETRAS => pads::set_label_swap(at == 1),
        // (A session with others goes on without who paused: there the game never stops for a pad.)
        _ => tequila_input::set_pad_drop_screen(at == 1 && !crate::online::ativo()),
    }
}

impl DaLeitura {
    /// Which of its words a row has.
    fn agora(&self, opcao: &Opcao) -> usize {
        let escrita = acoes::lida(&self.ajustes, opcao.chave);
        escrita.map_or(0, |e| usize::from(e.eq_ignore_ascii_case(opcao.palavras[1])))
    }

    /// Everything the file says, at the start: before the pads are looked for.
    pub(super) fn comeca(&self) {
        self.vale_de(&|_| true);
    }

    /// What the file says of these keys counts from now on. (The source: for the pads that are not looked for yet.)
    pub(super) fn vale_de(&self, quais: &dyn Fn(&str) -> bool) {
        for opcao in OPCOES.iter().filter(|o| quais(o.chave)) {
            vale(opcao.chave, self.agora(opcao));
        }
    }

    /// (Only SDL knows what is written on a pad's buttons: without it the letters have no row. Nor has the pause, in a session with others.)
    fn mostra(&self, sdl: bool, sessao: bool) -> Vec<fora::Linha> {
        let linha = |opcao: &Opcao| {
            let texto = |parte: &str| i18n::lookup(&format!("own.{}.{parte}", opcao.chave)).unwrap_or(opcao.chave).to_owned();
            let diz = |palavra: &&str| match *palavra {
                "off" | "on" => i18n::text(&format!("menu.choice.{palavra}")).to_owned(),
                _ => texto(palavra),
            };
            fora::Linha {
                chave: opcao.chave.to_owned(),
                aba: "menu.tab.controle",
                secao: "look.section.input",
                rotulo: texto("label"),
                sobre: texto("about"),
                valores: opcao.palavras.iter().map(diz).collect(),
                agora: self.agora(opcao),
                padrao: Some(0),
                faz: false,
            }
        };
        OPCOES.iter().filter(|o| (sdl || o.chave != LETRAS) && !(sessao && o.chave == QUEDA)).map(linha).collect()
    }
}

impl fora::Parte for DaLeitura {
    fn linhas(&self) -> Vec<fora::Linha> {
        self.mostra(pads::by_sdl(), crate::online::ativo() || tequila_input::fastermp_keys())
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        let opcao = OPCOES.iter().find(|o| o.chave == chave)?;
        let at = valor.filter(|at| *at < opcao.palavras.len())?;
        vale(chave, at);
        acoes::escreve(&self.ajustes, chave, opcao.palavras[at])
    }
}

#[cfg(test)]
mod testes {
    use super::fora::Parte;
    use super::*;

    #[test]
    fn how_the_pads_are_read_is_kept_by_the_words_of_the_other_engine() {
        let _so = crate::settings::alone();
        let pasta = std::env::temp_dir().join(format!("favela-leitura-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("settings.ini");
        std::fs::write(&arquivo, "[menu]\npad_dead_left = 12\npad_source = Native\n").unwrap();
        let parte = DaLeitura { ajustes: pasta.join("settings-nativo.ini") };
        let agora = |chave: &str| parte.mostra(true, false).into_iter().find(|l| l.chave == chave).map(|l| (l.agora, l.padrao)).unwrap();
        assert_eq!((agora(FONTE), agora(LETRAS)), ((1, Some(0)), (0, Some(0))));
        parte.comeca();
        assert!(pads::native_source());
        assert_eq!((parte.escolhe(FONTE, Some(0)), parte.escolhe(LETRAS, Some(1))), (None, None));
        assert!(!pads::native_source());
        assert_eq!((agora(FONTE).0, agora(LETRAS).0), (0, 1));
        assert_eq!((parte.escolhe(FONTE, Some(2)), parte.escolhe("nada", Some(0)), parte.escolhe(FONTE, None)), (None, None, None));
        let texto = std::fs::read_to_string(&arquivo).unwrap();
        assert!(["pad_dead_left = 12", "pad_source = auto", "pad_label_swap = on"].iter().all(|l| texto.contains(l)), "{texto}");
        // Without SDL nobody can say what is written on a button.
        let chaves = |sdl, sessao| parte.mostra(sdl, sessao).into_iter().map(|l| l.chave).collect::<Vec<_>>();
        assert_eq!(chaves(false, false), [FONTE, QUEDA]);
        assert_eq!(chaves(true, true), [FONTE, LETRAS], "with others the game does not stop");
        assert_eq!(agora(QUEDA), (0, Some(0)), "off until the player wants it");
        // (The other tests of this process have the pads as they come.)
        std::fs::write(&arquivo, "").unwrap();
        parte.comeca();
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
