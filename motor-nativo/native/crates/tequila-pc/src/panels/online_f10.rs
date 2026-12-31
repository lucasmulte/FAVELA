//! As abas "Online" e "Rede" do F10: as linhas de [`crate::online`] no encaixe do menu ([`super::f1::fora`]). As mesmas do painel do F6
//! ([`super::online_page`]), que fica como atalho. Sem sessão não há linha, e as abas não aparecem.
//! O menu aberto pede as linhas de novo a cada segundo.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::f1::fora::{self, Linha, Parte};
use super::online_page::{SAIR, SAIR_VALE, botoes};
use crate::online::{self, Estado, Modo, com, texto};

const ABA: &str = "menu.tab.online";
const REDE: &str = "menu.tab.rede";
/// Os títulos que há dentro das duas abas, e o nome de cada um nos textos do menu.
const SECOES: &[(&str, &str, &str)] = &[
    (ABA, "online.sessao", "favela.online.session"),
    (ABA, "online.jogadores", "favela.online.players"),
    (ABA, "online.teclas", "favela.online.keys"),
    (ABA, "online.comandos", "favela.online.commands"),
    (ABA, "online.acoes", "favela.online.actions"),
    (REDE, "online.rede.servidor", "favela.online.server"),
    (REDE, "online.rede.linha", "favela.online.line"),
    (REDE, "online.rede.voce", "favela.online.you"),
    (REDE, "online.rede.tela", "favela.online.screen"),
];

struct DaSessao;

/// Até quando vale o primeiro "Sair".
static SAIR_ATE: Mutex<Option<Instant>> = Mutex::new(None);

fn da_aba(aba: &'static str, modo: Modo, e: &Estado) -> Vec<Linha> {
    // (Um título já vem com as palavras; aqui se sabe de que chave elas são.)
    let ditos: RefCell<HashMap<String, String>> = RefCell::default();
    let t = |k: &str| {
        let dito = texto(k);
        ditos.borrow_mut().insert(k.to_owned(), dito.clone());
        dito
    };
    let f = |k: &str, a: &[&str]| {
        let dito = com(k, a);
        ditos.borrow_mut().insert(k.to_owned(), dito.clone());
        dito
    };
    let linhas = if aba == REDE { online::linhas_rede(e, &t, &f) } else { online::linhas(modo, e, &t, &f) };
    let ditos = ditos.into_inner();
    let mut secao = SECOES.iter().find(|s| s.0 == aba).map_or(aba, |s| s.2);
    let mut feitas: Vec<Linha> = Vec::new();
    for l in linhas {
        if l.cabecalho {
            let nome = SECOES.iter().find(|(de, chave, _)| *de == aba && ditos.get(*chave) == Some(&l.titulo));
            secao = nome.map_or(secao, |s| s.2);
            continue;
        }
        // A chave é o comando, ou o nome do que a linha conta: a mesma enquanto a linha existir, esteja onde estiver.
        let mut chave = format!("{aba}|{}", l.acao.as_deref().unwrap_or(&l.titulo));
        while feitas.iter().any(|x| x.chave == chave) {
            chave.push('\n');
        }
        let ping = l.acao.as_deref() == Some(online::ACAO_PING_NA_TELA);
        let ligado = online::PING_NA_TELA.load(std::sync::atomic::Ordering::Relaxed);
        feitas.push(Linha {
            chave,
            aba,
            secao,
            rotulo: l.titulo,
            sobre: l.sobre,
            valores: if ping { vec![texto("menu.choice.off"), texto("menu.choice.on")] } else { vec![l.valor] },
            agora: usize::from(ping && ligado),
            padrao: ping.then_some(0),
            faz: l.acao.is_some() && !ping,
        });
    }
    feitas
}

/// Uma linha foi escolhida, às `agora`. O que o menu diz disso.
fn faz(chave: &str, valor: Option<usize>, agora: Instant) -> Option<String> {
    let acao = chave.split_once('|')?.1.trim_end_matches('\n');
    let mut sair = SAIR_ATE.lock().unwrap_or_else(PoisonError::into_inner);
    let pedido = sair.take();
    match acao {
        online::ACAO_PING_NA_TELA => {
            if valor.is_some_and(|v| (v == 1) != online::PING_NA_TELA.load(std::sync::atomic::Ordering::Relaxed)) {
                online::muda_ping_na_tela();
            }
            None
        }
        online::ACAO_MOSTRAR_IP => {
            online::MOSTRAR_IP.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
            None
        }
        // (Sair pede um segundo toque, como no painel do F6: um só não tira ninguém da sessão.)
        SAIR if pedido.is_none_or(|ate| agora >= ate) => {
            *sair = Some(agora + SAIR_VALE);
            Some(botoes(&texto("online.note.quit_ask")))
        }
        _ if online::comando_permitido(acao) => Some(match online::enviar(acao) {
            Ok(()) => com("online.note.sent", &[acao]),
            Err(por_que) => com("online.note.not_sent", &[&por_que]),
        }),
        _ => Some(texto("online.note.info")),
    }
}

impl Parte for DaSessao {
    fn linhas(&self) -> Vec<Linha> {
        let Some(modo) = online::modo() else { return Vec::new() };
        let e = online::estado();
        [ABA, REDE].into_iter().flat_map(|aba| da_aba(aba, modo, &e)).collect()
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        faz(chave, valor, Instant::now())
    }
}

/// Uma vez, antes de o menu abrir: só quando o lançador abriu uma sessão.
pub(crate) fn registra() {
    fora::registra(Box::new(DaSessao));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sessao() -> Estado {
        Estado {
            lido: true,
            servidor: Some("Casa".into()),
            eu: Some((1, "eu".into())),
            jogadores: vec![(2, "Ana".into()), (3, "Ana".into())],
            teclas: vec![("menu".into(), "F8".into(), "menu".into()), ("chat".into(), "T".into(), "chat".into())],
            recursos: vec!["base".into()],
            comandos: vec![("base".into(), "carro".into(), false, String::new()), ("outro".into(), "carro".into(), false, String::new()), ("base".into(), "ban".into(), true, String::new())],
            ping: Some((34.0, 30.0, 35.0, 40.0, 2.0)),
            remoto: Some(("127.0.0.1".into(), 7777)),
            ..Default::default()
        }
    }

    #[test]
    fn cada_linha_tem_a_sua_chave_e_a_sua_secao() {
        for e in [sessao(), Estado::default()] {
            let linhas: Vec<Linha> = [ABA, REDE].into_iter().flat_map(|aba| da_aba(aba, Modo::Coop, &e)).collect();
            for (n, l) in linhas.iter().enumerate() {
                assert!(!linhas[..n].iter().any(|x| x.chave == l.chave), "{:?} duas vezes", l.chave);
                assert!(SECOES.iter().any(|s| s.0 == l.aba && s.2 == l.secao) && !l.rotulo.is_empty() && l.agora < l.valores.len(), "{}", l.rotulo);
            }
        }
        let linhas = da_aba(ABA, Modo::Coop, &sessao());
        let de = |secao: &str| linhas.iter().filter(|l| l.secao == secao).count();
        assert_eq!([de("favela.online.session"), de("favela.online.players"), de("favela.online.keys"), de("favela.online.commands"), de("favela.online.actions")], [3, 2, 2, 3, 1]);
        let rede = da_aba(REDE, Modo::Coop, &sessao());
        assert!(SECOES.iter().filter(|s| s.0 == REDE).all(|s| rede.iter().any(|l| l.secao == s.2)));
        // Quem entra antes não muda a chave de quem já estava.
        let mut mais = sessao();
        mais.jogadores.insert(0, (9, "Bia".into()));
        let depois = da_aba(ABA, Modo::Coop, &mais);
        assert!(linhas.iter().filter(|l| l.faz).all(|l| depois.iter().any(|x| x.chave == l.chave)));
    }

    #[test]
    fn as_secoes_tem_nome_em_portugues_e_em_ingles() {
        let textos = [include_str!("f1/favela/textos/pt-BR.txt"), include_str!("f1/favela/textos/en.txt")];
        for (_, _, nome) in SECOES {
            assert!(textos.iter().all(|t| t.lines().any(|l| l.starts_with(&format!("{nome} = ")))), "{nome}");
        }
    }

    #[test]
    fn sair_pede_dois_toques_e_outra_linha_desfaz_o_primeiro() {
        let t = Instant::now();
        let sair = format!("{ABA}|{SAIR}");
        let pergunta = botoes(&texto("online.note.quit_ask"));
        assert_eq!(faz(&sair, None, t).as_deref(), Some(&*pergunta));
        assert_eq!(faz(&sair, None, t + SAIR_VALE).as_deref(), Some(&*pergunta), "tarde demais");
        assert_eq!(faz(&format!("{ABA}|Modo"), None, t).as_deref(), Some(&*texto("online.note.info")));
        assert_eq!(faz(&sair, None, t + SAIR_VALE).as_deref(), Some(&*pergunta), "outra linha no meio");
        assert_ne!(faz(&sair, None, t + SAIR_VALE + SAIR_VALE / 2).as_deref(), Some(&*pergunta), "o segundo vai (aqui sem arquivo de controle)");
    }
}
