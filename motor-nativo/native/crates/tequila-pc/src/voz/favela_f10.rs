//! The reader's rows in the F10 menu, under "Controle": [`super::menu`]'s, as that menu takes the rows of another part of the program
//! (`panels::f1::fora`).
use super::menu;
use crate::panels::f1::fora::{self, Linha, Parte};

struct Leitor;

impl Parte for Leitor {
    fn linhas(&self) -> Vec<Linha> {
        let nossa = |l: menu::Linha| Linha {
            chave: l.chave.to_owned(),
            aba: "menu.tab.controle",
            secao: "favela.section.reader",
            rotulo: l.rotulo,
            sobre: l.sobre,
            valores: l.valores,
            agora: l.agora,
            padrao: l.padrao,
            faz: l.faz,
        };
        menu::linhas().into_iter().map(nossa).collect()
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        menu::escolhe(chave, valor)
    }
}

/// Once, before the menu is first opened.
pub(super) fn registra() {
    fora::registra(Box::new(Leitor));
}
