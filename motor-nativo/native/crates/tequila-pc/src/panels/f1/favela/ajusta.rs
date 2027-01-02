//! Three things that are done from this menu: the card's memory is given back now ([`crate::render::flush`]), Streamline is used again where two starts
//! that ended early had it left out (nothing but the player brings it back: [`crate::render::streamline::kept_out`]), and the settings that reach a frame rate on
//! this PC are looked for (Tequila 2.0.0's "Tune my PC", from Xiaohu v4.3.0, GPL-3.0-or-later; all of it but the rows is
//! `panels/tequila/tune_page.rs`).
use super::fora;
use crate::panels::f1::base::core::i18n;
use crate::panels::tequila::ajusta as busca;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const LIBERA: &str = "libera_placa";
const STREAMLINE: &str = "streamline_de_novo";
const META: &str = "ajusta_meta";
const TUDO: &str = "ajusta_tudo";
const COMECA: &str = "ajusta_comeca";
const RESULTADO: &str = "ajusta_resultado";
const VOLTA: &str = "ajusta_volta";
const APLICA: &str = "ajusta_aplica";

const DESEMPENHO: &str = "menu.tab.speed";
const SECAO: &str = "favela.section.tune";

/// What is chosen for the next search, until the game ends: nothing of the player's.
static QUAL: AtomicUsize = AtomicUsize::new(0);
static MUDA_TUDO: AtomicBool = AtomicBool::new(false);

pub(super) struct Ajusta;

/// A result that waits is taken, once. (Whichever menu this is, its keys are heard here.)
pub(in crate::panels::f1) fn toma(s: &mut crate::panels::f1::State) {
    if super::on() && busca::toma() {
        crate::panels::f1::renew(s);
    }
}

fn texto(chave: &str) -> String {
    i18n::lookup(chave).unwrap_or(chave).to_owned()
}

fn linha(chave: &str, rotulo: &str, sobre: String, valores: Vec<String>, agora: usize, faz: bool) -> fora::Linha {
    fora::Linha { chave: chave.to_owned(), aba: DESEMPENHO, secao: SECAO, rotulo: texto(rotulo), sobre, valores, agora, padrao: None, faz }
}

impl fora::Parte for Ajusta {
    fn linhas(&self) -> Vec<fora::Linha> {
        let fazer = || vec![texto("menu.hint.do")];
        let mut linhas = vec![fora::Linha {
            aba: "menu.tab.textures",
            secao: "menu.section.video_memory",
            ..linha(LIBERA, "favela.flush.label", texto("favela.flush.about"), fazer(), 0, true)
        }];
        if let Some(volta) = crate::render::streamline::kept_out() {
            let sobre = format!("{} {}", i18n::text("menu.f10.sl.about"), i18n::text(if volta { "menu.f10.sl.on" } else { "menu.f10.sl.off" }));
            let valor = texto(if volta { "menu.choice.on" } else { "menu.choice.off" });
            linhas.push(fora::Linha {
                aba: "menu.tab.nvidia",
                secao: "menu.section.frame_generation",
                ..linha(STREAMLINE, "favela.streamline.label", sobre, vec![valor], 0, true)
            });
        }
        if busca::desligado() {
            return linhas;
        }
        let metas = busca::metas();
        let qual = QUAL.load(Relaxed).min(metas.len().saturating_sub(1));
        let sobre = i18n::format("favela.tune.start.about", &[&busca::minutos()]);
        linhas.extend([
            linha(META, "menu.f10.tune.goal.label", texto("favela.tune.goal.about"), metas.into_iter().map(|(_, nome)| nome).collect(), qual, false),
            linha(
                TUDO,
                "menu.f10.tune.hand.label",
                texto("menu.f10.tune.hand.about"),
                ["menu.choice.off", "menu.choice.on"].map(texto).to_vec(),
                usize::from(MUDA_TUDO.load(Relaxed)),
                false,
            ),
            linha(COMECA, "favela.tune.start.label", sobre, fazer(), 0, true),
        ]);
        if let Some(ultimo) = busca::ultimo() {
            linhas.push(linha(RESULTADO, "menu.f10.tune.last", ultimo.detalhes, vec![ultimo.veredito], 0, false));
            if ultimo.volta {
                linhas.push(linha(VOLTA, "menu.f10.tune.restore", texto("favela.tune.restore.about"), fazer(), 0, true));
            }
            if ultimo.oferta {
                linhas.push(linha(APLICA, "menu.f10.tune.offer", texto("favela.tune.offer.about"), fazer(), 0, true));
            }
        }
        linhas
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        match chave {
            LIBERA => Some(texto(if crate::render::flush::ask() { "favela.flush.begins" } else { "favela.flush.already" })),
            STREAMLINE => {
                crate::render::streamline::picked();
                Some(texto("menu.f10.sl.on"))
            }
            META => {
                QUAL.store(valor?, Relaxed);
                None
            }
            TUDO => {
                MUDA_TUDO.store(valor? == 1, Relaxed);
                None
            }
            COMECA => {
                let metas = busca::metas();
                let (fps, _) = metas.get(QUAL.load(Relaxed)).or(metas.first())?;
                Some(busca::comeca(*fps, MUDA_TUDO.load(Relaxed)))
            }
            VOLTA | APLICA => busca::poe(chave == VOLTA),
            _ => None,
        }
    }
}

#[cfg(test)]
mod testes {
    use super::fora::Parte;
    use super::*;

    #[test]
    fn every_row_has_its_words_and_what_is_chosen_is_shown() {
        let _so = crate::settings::alone();
        super::super::LIGADO.set(true);
        i18n::set_extra(super::super::textos::extra);
        for lingua in ["pt-BR", "en"] {
            i18n::set_language(Some(lingua));
            for l in Ajusta.linhas() {
                let chave = |t: &str| ["favela.", "menu."].iter().any(|de| t.starts_with(de));
                assert!(!chave(&l.rotulo) && !chave(&l.sobre) && !l.valores.iter().any(|v| chave(v)) && l.agora < l.valores.len(), "{lingua}: {}", l.chave);
            }
        }
        let agora = |qual: &str| Ajusta.linhas().into_iter().find(|l| l.chave == qual).map(|l| l.agora);
        assert_eq!((agora(META), agora(TUDO)), (Some(0), Some(0)));
        assert_eq!((Ajusta.escolhe(META, Some(1)), Ajusta.escolhe(TUDO, Some(1))), (None, None));
        assert_eq!((agora(META), agora(TUDO)), (Some(1), Some(1)));
        Ajusta.escolhe(META, Some(0));
        Ajusta.escolhe(TUDO, Some(0));
        i18n::set_language(Some("en"));
        super::super::LIGADO.set(false);
    }
}
