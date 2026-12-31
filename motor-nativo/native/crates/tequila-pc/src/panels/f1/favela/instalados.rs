//! At the end of the mods' tab: the mods installed in the launcher and what became of each in this run ([`crate::funcoes::instalados`]). Only to read.
use super::fora;
use crate::funcoes::instalados::{self as lidos, Became, Installed};
use crate::panels::f1::base::core::i18n;

pub(super) struct Instalados;

fn linha(n: usize, m: &Installed) -> fora::Linha {
    let texto = |chave: &str| i18n::text(chave).to_owned();
    let (valor, porque) = match &m.became {
        Became::Off => ("mods.installed.off", String::new()),
        Became::Loaded(0) => ("mods.installed.loaded", String::new()),
        Became::Loaded(fora) => ("mods.installed.loaded", i18n::format("mods.installed.left_out", &[fora])),
        Became::Handed => ("mods.installed.handed", texto("mods.installed.handed_why")),
        Became::Refused(porque) => ("mods.installed.refused", porque.clone()),
        Became::Failed(erro) => ("mods.installed.failed", i18n::format("mods.installed.error", &[erro])),
        Became::Repeated => ("mods.installed.refused", texto("mods.installed.repeated")),
        Became::Silent => ("mods.installed.silent", texto("mods.installed.silent_why")),
    };
    let sobre = i18n::text("mods.installed.about");
    fora::Linha {
        chave: format!("instalado {n} {}", m.name),
        aba: super::abas::MODS,
        secao: "mods.installed.title",
        rotulo: m.name.clone(),
        sobre: if porque.is_empty() { sobre.to_owned() } else { format!("{porque} {sobre}") },
        valores: vec![texto(valor)],
        ..fora::Linha::default()
    }
}

impl fora::Parte for Instalados {
    fn linhas(&self) -> Vec<fora::Linha> {
        lidos::read().iter().enumerate().map(|(n, m)| linha(n, m)).collect()
    }

    fn escolhe(&self, _: &str, _: Option<usize>) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn each_result_has_its_words_and_nothing_can_be_done_with_it() {
        let _so = crate::settings::alone();
        super::super::LIGADO.set(true);
        i18n::set_extra(super::super::textos::extra);
        for lingua in ["pt-BR", "en"] {
            i18n::set_language(Some(lingua));
            let casos = [Became::Off, Became::Loaded(0), Became::Loaded(3), Became::Handed, Became::Refused("sem assinatura".into()), Became::Failed(126), Became::Repeated, Became::Silent];
            for (n, became) in casos.into_iter().enumerate() {
                let l = linha(n, &Installed { name: "Carro novo".into(), became });
                assert!(l.valores.len() == 1 && !l.faz && l.padrao.is_none() && l.rotulo == "Carro novo");
                assert!(!l.valores[0].starts_with("mods.") && !l.sobre.contains("mods.installed"), "{lingua}: {:?} {}", l.valores, l.sobre);
            }
            let falhou = linha(0, &Installed { name: "x".into(), became: Became::Failed(126) });
            assert!(falhou.sobre.contains("126"));
        }
        assert!(!crate::funcoes::mods_gente::e_mod("instalado 0 fast_run"));
        i18n::set_language(Some("en"));
        super::super::LIGADO.set(false);
    }
}
