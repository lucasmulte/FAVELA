//! O painel "Online" do FAVELA (F6 numa sessão que o lançador abriu): a sessão, os jogadores, as teclas e os comandos do servidor numa aba, e a linha até
//! o servidor na outra. As linhas são de [`crate::online`]; aqui é o que se escolhe nelas, e como se desenham. E o ping na tela, embaixo dos números.
//!
//! Tudo na linha dos painéis ([`super::Panels`]), que nada do jogo espera. Sem sessão nada disto existe: F6 é do jogo.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::page::{self, How, Page, Side};
use super::{Event, f1, paint, teclas, tell};
use crate::online::{self, Linha, Tone, com, texto};

const F6: usize = 0x75;
/// Quanto tempo vale o primeiro "Sair".
pub(super) const SAIR_VALE: Duration = Duration::from_secs(3);
pub(super) const SAIR: &str = "disconnect";
/// Linhas que se veem de uma vez.
const LINHAS: usize = 16;
/// De quanto em quanto tempo a nota da sessão é lida de novo.
const A_CADA: Duration = Duration::from_secs(1);

static ABERTO: AtomicBool = AtomicBool::new(false);

pub(super) fn is_open() -> bool {
    ABERTO.load(Relaxed)
}

/// F6 numa sessão: abre ou fecha. Verdade: a tecla foi do painel.
pub(super) fn tecla(vk: usize, desce: bool, de_novo: bool) -> bool {
    if vk != F6 || !online::ativo() {
        return false;
    }
    if desce && !de_novo {
        ABERTO.fetch_xor(true, Relaxed);
        tell(Event::Changed);
    }
    true
}

#[derive(Default)]
pub(super) struct Painel {
    aba: usize,
    linha: [usize; 2],
    sair_ate: Option<Instant>,
    nota: Option<String>,
    linhas: Vec<Linha>,
    rodape: Option<(String, Tone)>,
    ping: Option<(String, Tone)>,
    lido: Option<Instant>,
    /// O que estava apertado.
    antes: u32,
    visto: bool,
}

impl Painel {
    /// Quando há algo a olhar de novo.
    pub(super) fn ate(&self) -> Option<Instant> {
        (online::ativo() && (is_open() || online::PING_NA_TELA.load(Relaxed))).then(|| self.lido.map_or_else(Instant::now, |t| t + A_CADA))
    }

    /// O que está apertado agora e o que mudou na sessão. Verdade: há outra coisa a desenhar.
    pub(super) fn vez(&mut self, apertado: u32, agora: Instant) -> bool {
        if !online::ativo() {
            return false;
        }
        let aberto = is_open();
        let abriu = aberto && !self.visto;
        let mudou = aberto != std::mem::replace(&mut self.visto, aberto);
        // (O que abriu o painel ainda está apertado, e não escolhe nada nele.)
        let novo = if abriu || !aberto { 0 } else { apertado & !self.antes };
        self.antes = apertado;
        if abriu {
            (self.nota, self.sair_ate) = (None, None);
        }
        if novo != 0 {
            self.faz(novo, agora);
        }
        if !mudou && novo == 0 && self.lido.is_some_and(|t| agora < t + A_CADA) {
            return false;
        }
        self.lido = Some(agora);
        self.le(aberto) || mudou || novo != 0
    }

    fn le(&mut self, aberto: bool) -> bool {
        let t = |k: &str| texto(k);
        let ping = online::ping_na_tela();
        let (linhas, rodape) = match online::modo().filter(|_| aberto) {
            Some(modo) => {
                let e = online::estado();
                let linhas = if self.aba == 1 { online::linhas_rede(&e, &t, &com) } else { online::linhas(modo, &e, &t, &com) };
                (linhas, Some(online::rodape(&e, &t, &com)))
            }
            None => (Vec::new(), None),
        };
        let mudou = (&linhas, &rodape, &ping) != (&self.linhas, &self.rodape, &self.ping);
        (self.linhas, self.rodape, self.ping) = (linhas, rodape, ping);
        self.acerta();
        mudou
    }

    /// A linha escolhida nunca é um título nem fica fora da lista.
    fn acerta(&mut self) {
        let n = self.linhas.len();
        let at = &mut self.linha[self.aba];
        *at = (*at).min(n.saturating_sub(1));
        if self.linhas.get(*at).is_some_and(|l| l.cabecalho) {
            *at = proxima(&self.linhas, *at, true);
        }
    }

    fn faz(&mut self, novo: u32, agora: Instant) {
        if novo & (f1::BACK | f1::TOGGLE) != 0 {
            return ABERTO.store(false, Relaxed);
        }
        if novo & (f1::PREV_PAGE | f1::NEXT_PAGE) != 0 {
            (self.aba, self.nota, self.sair_ate) = (1 - self.aba, None, None);
            return;
        }
        if novo & (f1::UP | f1::DOWN) != 0 {
            self.linha[self.aba] = proxima(&self.linhas, self.linha[self.aba], novo & f1::DOWN != 0);
            self.sair_ate = None;
            return;
        }
        let Some(linha) = self.linhas.get(self.linha[self.aba]).filter(|l| !l.cabecalho).cloned() else { return };
        let chave = matches!(linha.acao.as_deref(), Some(online::ACAO_PING_NA_TELA | online::ACAO_MOSTRAR_IP));
        if novo & f1::CONFIRM == 0 && !(chave && novo & (f1::LEFT | f1::RIGHT) != 0) {
            return;
        }
        self.nota = match linha.acao.as_deref() {
            None => Some(texto("online.note.info")),
            Some(online::ACAO_PING_NA_TELA) => {
                online::muda_ping_na_tela();
                None
            }
            Some(online::ACAO_MOSTRAR_IP) => {
                online::MOSTRAR_IP.fetch_xor(true, Relaxed);
                None
            }
            // (Sair pede um segundo Enter: um toque só não tira ninguém da sessão.)
            Some(SAIR) if self.sair_ate.take().is_none_or(|ate| agora >= ate) => {
                self.sair_ate = Some(agora + SAIR_VALE);
                Some(botoes(&texto("online.note.quit_ask")))
            }
            Some(comando) => Some(match online::enviar(comando) {
                Ok(()) => com("online.note.sent", &[&linha.titulo]),
                Err(why) => com("online.note.not_sent", &[&why]),
            }),
        };
    }

    /// O painel, se está aberto.
    pub(super) fn pagina(&self) -> Option<Page> {
        self.visto.then(|| {
            const LADO: f32 = 1.2;
            const LARGO: f32 = 46.0;
            let dentro = LARGO - 2.0 * LADO;
            let mut p = Page::wide(LARGO);
            let y = p.more(2.6);
            p.fill([0.0, y], [LARGO, 2.6], page::HEAD);
            p.fill([0.0, y + 2.56], [LARGO, 0.06], page::LINE);
            for (i, nome) in ["menu.tab.online", "menu.tab.rede"].into_iter().enumerate() {
                let x = LADO + 9.0 * i as f32;
                let how = How::of(if i == self.aba { page::TEXT } else { page::QUIET }).em(1.1).bold();
                p.words([x, y], [8.6, 2.6], texto(nome), how);
                if i == self.aba {
                    p.round([x, y + 2.3], [5.0, 0.22], 0.11, page::ACCENT);
                }
            }
            if let Some((texto, tom)) = &self.rodape {
                p.words([LADO + 18.0, y], [dentro - 18.0, 2.6], texto.as_str(), How::of(cor(*tom)).em(0.85).at(Side::Right));
            }
            p.more(0.4);
            let (at, n) = (self.linha[self.aba], self.linhas.len());
            // (A escolhida perto do meio, sem vazio no fim.)
            let de = at.saturating_sub(LINHAS / 2).min(n.saturating_sub(LINHAS));
            for (i, l) in self.linhas.iter().enumerate().skip(de).take(LINHAS) {
                let y = p.more(1.6);
                if l.cabecalho {
                    p.words([LADO, y], [dentro, 1.6], l.titulo.as_str(), How::of(page::VALUE).em(0.85).bold());
                    continue;
                }
                if i == at {
                    p.round([LADO / 2.0, y], [LARGO - LADO, 1.6], 0.45, page::CHOSEN);
                    p.ring([LADO / 2.0, y], [LARGO - LADO, 1.6], 0.45, 0.11, page::FOCUS);
                }
                p.words([LADO + 0.6, y], [26.0, 1.6], l.titulo.as_str(), How::of(page::TEXT));
                let valor = if l.acao.is_some() { page::GOOD } else { page::QUIET };
                p.words([LADO + 27.0, y], [dentro - 27.6, 1.6], l.valor.as_str(), How::of(valor).at(Side::Right));
            }
            p.more(0.4);
            p.rule(LADO);
            let sobre = self.nota.clone().or_else(|| self.linhas.get(at).map(|l| l.sobre.clone())).unwrap_or_default();
            let y = p.more(2.6);
            let how = How::of(if self.nota.is_some() { page::WARN } else { page::QUIET }).em(0.85).wrap();
            p.words([LADO, y + 0.2], [dentro, 2.4], sobre, how);
            // (O texto do painel tem 15 pontos de altura; o tamanho das letras em texels nao se sabe aqui, e as larguras vao com ele.)
            const PONTOS: f32 = 15.0;
            let larga = |texto: &str, altura: f32| paint::width(texto, 2.0 * altura, false) / 2.0 + 0.5;
            let (pecas, alto) = teclas::rodape(teclas::grupos(&texto("menu.hints.online"), &BOTOES), dentro * PONTOS, &larga);
            let y = p.more(alto / PONTOS + 0.5);
            teclas::poe(&mut p, pecas, [LADO, y], 1.0 / PONTOS);
            p
        })
    }

    /// O ping na tela, se o jogador o ligou.
    pub(super) fn ping(&self) -> Option<Page> {
        let (texto, tom) = self.ping.as_ref()?;
        let largo = 0.6 * texto.chars().count() as f32 + 1.0;
        let mut p = Page::wide(largo);
        let y = p.more(1.5);
        p.words([0.5, y], [largo - 1.0, 1.5], texto.as_str(), How::of(cor(*tom)).em(0.85).bold());
        Some(p)
    }
}

/// A próxima linha que não é título, para baixo ou para cima.
fn proxima(linhas: &[Linha], at: usize, baixo: bool) -> usize {
    let n = linhas.len();
    let mut i = at;
    for _ in 0..n {
        i = (i + if baixo { 1 } else { n - 1 }) % n;
        if !linhas[i].cabecalho {
            return i;
        }
    }
    at
}

fn cor(tom: Tone) -> page::Colour {
    match tom {
        Tone::Now => page::GOOD,
        Tone::Dim => page::QUIET,
        Tone::Rgb(cor) => cor,
    }
}

/// Os botões que um texto nomeia, do teclado e do controle.
const BOTOES: [(&str, &str); 3] = [("confirm", "Enter / A"), ("tabs", "Q E / LB RB"), ("back", "F6 / Esc / B")];

/// O texto com eles por extenso.
pub(super) fn botoes(texto: &str) -> String {
    BOTOES.into_iter().fold(texto.to_owned(), |t, (nome, botao)| t.replace(&format!("{{{nome}}}"), botao))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linha(titulo: &str, acao: Option<&str>, cabecalho: bool) -> Linha {
        Linha { titulo: titulo.into(), valor: String::new(), sobre: "sobre".into(), acao: acao.map(str::to_owned), cabecalho }
    }

    #[test]
    fn a_escolha_pula_os_titulos_e_da_a_volta() {
        let linhas = [linha("t", None, true), linha("a", None, false), linha("t", None, true), linha("b", None, false)];
        assert_eq!([proxima(&linhas, 1, true), proxima(&linhas, 3, true), proxima(&linhas, 1, false)], [3, 1, 3]);
        assert_eq!((proxima(&[], 0, true), proxima(&linhas[..1], 0, true)), (0, 0));
    }

    #[test]
    fn sair_pede_duas_vezes_e_so_um_comando_nosso_sai_daqui() {
        let mut p = Painel { linhas: vec![linha("Ações", None, true), linha("Sair", Some(SAIR), false), linha("x", None, false)], ..Default::default() };
        let t = Instant::now();
        p.acerta();
        p.faz(f1::CONFIRM, t);
        assert!(p.sair_ate.is_some() && p.nota.as_deref().is_some_and(|n| !n.contains('{')), "{:?}", p.nota);
        // Tarde demais: pergunta de novo.
        p.faz(f1::CONFIRM, t + SAIR_VALE);
        assert!(p.sair_ate.is_some());
        p.faz(f1::CONFIRM, t + SAIR_VALE + SAIR_VALE / 2);
        assert!(p.sair_ate.is_none(), "o segundo vai (aqui sem arquivo de controle)");
        // Noutra linha o primeiro não vale mais.
        p.faz(f1::CONFIRM, t);
        p.faz(f1::DOWN, t);
        assert!(p.sair_ate.is_none() && p.linha[0] == 2);
        // Esquerda e direita não fazem nada numa linha comum.
        p.nota = None;
        p.faz(f1::LEFT, t);
        assert!(p.nota.is_none());
        p.faz(f1::NEXT_PAGE, t);
        assert_eq!(p.aba, 1);
    }

    #[test]
    fn o_painel_diz_a_escolhida_e_cabe() {
        let mut linhas: Vec<Linha> = (0..60).map(|i| linha(&format!("linha {i}"), None, i % 10 == 0)).collect();
        linhas[57].acao = Some("menu".into());
        let mut p = Painel { linhas, visto: true, linha: [57, 0], rodape: Some(("Ping 34 ms".into(), Tone::Now)), ..Default::default() };
        p.acerta();
        let pagina = p.pagina().unwrap();
        let ditas = pagina.text().into_iter().filter(|t| t.starts_with("linha ")).count();
        assert_eq!(ditas, LINHAS);
        assert!(pagina.text().contains(&"linha 57") && pagina.text().contains(&"Ping 34 ms") && pagina.text().contains(&"sobre"));
        super::super::paint::paint(&pagina, 20.0).unwrap();
        p.ping = Some(("ping 34 ms".into(), Tone::Rgb([236, 206, 76])));
        super::super::paint::paint(&p.ping().unwrap(), 14.0).unwrap();
        p.visto = false;
        assert!(p.pagina().is_none());
    }

    #[test]
    fn retrato_do_online() {
        use crate::panels::retratos::{TELAS, de_pagina, grava, nas_duas, no_meio};
        nas_duas(|lingua| {
            let l = |titulo: &str, valor: &str, acao: Option<&str>, cabecalho: bool| Linha { valor: valor.into(), sobre: "Fala com todos da sessão. T abre a conversa, Enter envia.".into(), ..linha(titulo, acao, cabecalho) };
            let linhas = vec![
                l("Sessão", "", None, true),
                l("Servidor", "FAVELA Brasil #1", None, false),
                l("Jogadores", "12 / 32", None, false),
                l("Conversa", "T", Some("menu"), false),
                l("Voz", "N", Some("menu"), false),
                l("Ações", "", None, true),
                l("Lista de jogadores", "F7", Some("menu"), false),
                l("Sair da sessão", "", Some(SAIR), false),
            ];
            let mut p = Painel { linhas, visto: true, linha: [3, 0], rodape: Some(("Ping 34 ms · 60 Hz".into(), Tone::Now)), ..Default::default() };
            p.acerta();
            let pagina = p.pagina().unwrap();
            for picture in TELAS {
                let em = (picture[1] as f32 / 64.0).min(0.94 * picture[0] as f32 / pagina.size[0]).min(0.94 * picture[1] as f32 / pagina.size[1]);
                grava(&format!("online-{lingua}"), picture, &[&de_pagina(&pagina, em, no_meio(picture))]);
            }
            p.ping = Some(("ping 34 ms".into(), Tone::Now));
            grava(&format!("online-ping-{lingua}"), TELAS[0], &[&de_pagina(&p.ping().unwrap(), 14.0, |s| [TELAS[0][0] - s[0] - 17, 17])]);
        });
    }
}
