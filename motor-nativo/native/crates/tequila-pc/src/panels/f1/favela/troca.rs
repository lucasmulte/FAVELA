//! "Meu controle", the rows that change what the pad's buttons do: a ready-made map, one button (chosen in the list, on the drawing or by pressing it),
//! both sticks, back, and undone. They change the seat the drawing shows (on foot, driving, flying), are written at once and count at once. What is
//! written is the `[pad]` part of `bindings.ini` alone ([`tequila_input::favela_mapa`]), and what stood in the file before comes back letter by letter.
//! (From FAVELA's older engine, `larp-hle` `settings/menu/desenho.rs`, GPL-3.0-or-later.)
use super::super::*;
use super::{Nosso, desenho};
use crate::panels::f1::base::core::i18n;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tequila_input::OnFoot;
use tequila_input::favela_mapa::{self as mapa, CONTROLES, LUGARES, Mapa, PRONTOS};

/// One of the rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::panels) enum Linha {
    /// The ready-made map, in every seat.
    Pronto,
    /// The button the next rows are about.
    Botao,
    /// What it does.
    Faz,
    /// Chooses it by pressing it.
    Aperta,
    VoltaBotao,
    /// The two sticks changed over.
    Analogicos,
    Desfaz,
    /// The seat's buttons back.
    VoltaLugar,
    /// [`Linha::Desfaz`] among the keys, which are in the same file.
    DesfazTeclas,
}

/// The rows of the pad's tab, in order.
pub(super) const DO_CONTROLE: [Linha; 8] =
    [Linha::Pronto, Linha::Botao, Linha::Faz, Linha::Aperta, Linha::VoltaBotao, Linha::Analogicos, Linha::Desfaz, Linha::VoltaLugar];

/// How long a press is waited for, and how many changes can be undone.
const ESPERA: Duration = Duration::from_secs(8);
const DESFAZ: usize = 50;
/// A file read this long ago is read again.
const FRESCO: Duration = Duration::from_millis(250);

struct Escuta {
    desde: Instant,
    /// Everything was let go: what is held from now on is meant.
    solto: bool,
    peca: Option<&'static str>,
}

struct Estado {
    /// Among [`mapa::BOTOES`].
    botao: usize,
    /// What stood in the file before each change, the last one last (none: there was no file).
    antes: Vec<Option<String>>,
    /// The file as it was last seen, and when.
    visto: Option<(PathBuf, Option<String>, Instant)>,
    /// What a text says of the pad: every row and every button drawn asks, and it is the same text.
    lido: Option<(Option<String>, Mapa)>,
    /// What the button is to do, while it is asked whether both change over.
    pergunta: Option<usize>,
    escuta: Option<Escuta>,
}

static ESTADO: Mutex<Estado> = Mutex::new(Estado { botao: 0, antes: Vec::new(), visto: None, lido: None, pergunta: None, escuta: None });

fn estado() -> std::sync::MutexGuard<'static, Estado> {
    ESTADO.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The file of a test, whose player's own is never touched.
#[cfg(test)]
static DO_TESTE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// A test's file, and nothing left of the test before.
#[cfg(test)]
pub(super) fn no_teste(arquivo: Option<PathBuf>) {
    para();
    *estado() = Estado { botao: 0, antes: Vec::new(), visto: None, lido: None, pergunta: None, escuta: None };
    A_PE_NO_TESTE.set(OnFoot::Unread);
    *DO_TESTE.lock().unwrap_or_else(PoisonError::into_inner) = arquivo;
}

#[cfg(test)]
fn arquivo() -> Option<PathBuf> {
    DO_TESTE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

#[cfg(not(test))]
fn arquivo() -> Option<PathBuf> {
    Some(mapa::arquivo())
}

// ---------------------------------------------------------------- the file

impl Estado {
    /// The file is `texto` now. If it is not as it was left, somebody else wrote it: what was there before that is nobody's to bring back.
    fn olha(&mut self, path: &Path, texto: &Option<String>) {
        if self.visto.as_ref().is_some_and(|(p, t, _)| p != path || t != texto) {
            self.antes.clear();
        }
        self.visto = Some((path.to_owned(), texto.clone(), Instant::now()));
    }

    fn guarda(&mut self, antes: Option<String>) {
        self.antes.push(antes);
        if self.antes.len() > DESFAZ {
            self.antes.remove(0);
        }
    }

    /// Reads the file. An error is what to say.
    fn le(&mut self) -> Result<(PathBuf, Option<String>), String> {
        let path = arquivo().ok_or_else(nao_lido)?;
        match mapa::le(&path) {
            Ok(texto) => {
                self.olha(&path, &texto);
                Ok((path, texto))
            }
            Err(e) => {
                tracing::warn!("menu: {}: {e}", path.display());
                self.visto = None;
                self.antes.clear();
                Err(nao_lido())
            }
        }
    }
}

fn nao_lido() -> String {
    t("my_pad.unread").to_owned()
}

/// The map there is, for the rows and the drawing; none: the file cannot be read.
fn agora() -> Option<Mapa> {
    let mut e = estado();
    let fresco = !cfg!(test) && e.visto.as_ref().is_some_and(|(.., quando)| quando.elapsed() < FRESCO);
    if !fresco {
        e.le().ok()?;
    }
    let Estado { visto, lido, .. } = &mut *e;
    let (_, texto, _) = visto.as_ref()?;
    if let Some((de, mapa)) = lido
        && de == texto
    {
        return Some(mapa.clone());
    }
    let mapa = Mapa::le(texto.as_deref().unwrap_or(mapa::NOVO));
    *lido = Some((texto.clone(), mapa.clone()));
    Some(mapa)
}

/// A change of the map, written at once; what to say of it, if anything.
fn muda(dito: Option<&str>, faz: impl FnOnce(&mut Mapa) -> Result<(), String>) -> Option<String> {
    let mut e = estado();
    let (path, antes) = match e.le() {
        Ok(lido) => lido,
        Err(por_que) => return Some(por_que),
    };
    // (There is no file: one as the engine begins it.)
    let base = antes.as_deref().unwrap_or(mapa::NOVO);
    let era = Mapa::le(base);
    let mut novo = era.clone();
    if let Err(por_que) = faz(&mut novo) {
        return Some(por_que);
    }
    if novo.igual(&era) {
        return None;
    }
    // (In every seat, not only the one shown: the vehicles have what on foot has.)
    if let Some((lugar, controle)) = mapa::perde_em_algum(&era, &novo) {
        return Some(i18n::format("my_pad.lost_button", &[&faz_no_jogo(0, controle), &nome_do_lugar(lugar)]));
    }
    let escrito = novo.no_texto(base).and_then(|texto| mapa::grava(&path, antes.as_deref(), Some(&texto)).map(|()| texto));
    match escrito {
        Ok(texto) => {
            e.visto = Some((path, Some(texto), Instant::now()));
            e.guarda(antes);
            dito.map(str::to_owned)
        }
        Err(por_que) => Some(i18n::format("my_pad.unsaved", &[&por_que])),
    }
}

/// The last change undone; what to say of it.
fn desfaz() -> String {
    let mut e = estado();
    let (path, agora) = match e.le() {
        Ok(lido) => lido,
        Err(por_que) => return por_que,
    };
    let Some(antes) = e.antes.pop() else { return t("my_pad.undo.nothing").to_owned() };
    match mapa::grava(&path, agora.as_deref(), antes.as_deref()) {
        Ok(()) => {
            e.visto = Some((path, antes, Instant::now()));
            t("my_pad.undone").to_owned()
        }
        Err(por_que) => {
            e.antes.push(antes);
            i18n::format("my_pad.unsaved", &[&por_que])
        }
    }
}

/// A change of the keys, which are in the same file: it can be undone with the others.
pub(in crate::panels::f1) fn com_as_teclas<T, E>(faz: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let antes = estado().le();
    let feito = faz();
    let Ok((path, antes)) = antes else { return feito };
    if let Ok(depois) = mapa::le(&path)
        && depois != antes
    {
        let mut e = estado();
        e.visto = Some((path, depois, Instant::now()));
        e.guarda(antes);
    }
    feito
}

// ---------------------------------------------------------------- the names

fn nome_do_lugar(lugar: usize) -> String {
    t(&format!("my_pad.seat.{}", desenho::LUGARES[lugar.min(LUGARES - 1)])).to_owned()
}

#[cfg(test)]
thread_local! {
    pub(super) static A_PE_NO_TESTE: std::cell::Cell<OnFoot> = const { std::cell::Cell::new(OnFoot::Unread) };
}

/// What A, B, X and the left stick's click do on foot, as it was read in the game.
fn a_pe() -> OnFoot {
    #[cfg(test)]
    return A_PE_NO_TESTE.get();
    #[cfg(not(test))]
    tequila_input::on_foot_buttons()
}

/// The game's name of what a control does in a seat, as far as it is known. The game has more than one setting for four of those on foot: until it is known
/// which the player has, only what they do in every one of them is said.
pub(super) fn no_jogo(lugar: usize, controle: usize) -> Option<&'static str> {
    let peca = mapa::BOTOES[controle].to_ascii_lowercase();
    let peca = match a_pe() {
        _ if lugar != 0 || !matches!(peca.as_str(), "a" | "b" | "x" | "ls") => peca,
        OnFoot::Standard => peca,
        OnFoot::Classic => format!("{peca}.classic"),
        OnFoot::Unread | OnFoot::Other => format!("{peca}.menus"),
    };
    desenho::faz_no_jogo(desenho::LUGARES[lugar], &peca)
}

/// What a control of the game's does in a seat.
fn faz_no_jogo(lugar: usize, controle: usize) -> String {
    no_jogo(lugar, controle).map(str::to_owned).unwrap_or_else(|| i18n::format("my_pad.original", &[&nome_do_botao(controle)]))
}

fn nome_do_botao(botao: usize) -> String {
    desenho::nome_da_peca(mapa::BOTOES[botao]).unwrap_or_else(|| mapa::BOTOES[botao].to_owned())
}

fn faz_o_que(mapa: &Mapa, lugar: usize, botao: usize) -> String {
    let faz: Vec<String> = mapa.faz(lugar, botao).into_iter().map(|c| faz_no_jogo(lugar, c)).collect();
    if faz.is_empty() { t("my_pad.free").to_owned() } else { faz.join(", ") }
}

/// What a button of the drawing (by its part's name) does in the seat shown; none: it is none of those that can be changed, or the file is not to be read.
pub(super) fn da_peca(mapa: Option<&Mapa>, peca: &str) -> Option<String> {
    Some(faz_o_que(mapa?, desenho::lugar(), a_peca(peca)?))
}

/// The same in each seat, as far as the game has a name for it.
pub(super) fn em_cada_lugar(peca: &str) -> Vec<String> {
    let (Some(mapa), Some(botao)) = (agora(), a_peca(peca)) else { return Vec::new() };
    let diz = |lugar: usize| {
        let nomes: Vec<&str> = mapa.faz(lugar, botao).into_iter().filter_map(|c| no_jogo(lugar, c)).collect();
        (!nomes.is_empty()).then(|| format!("{}: {}.", nome_do_lugar(lugar), nomes.join(", ")))
    };
    (0..LUGARES).filter_map(diz).collect()
}

pub(super) fn a_peca(peca: &str) -> Option<usize> {
    mapa::BOTOES.iter().position(|b| *b == peca)
}

/// The map as the drawing says it.
pub(super) fn do_desenho() -> Option<Mapa> {
    agora()
}

/// The part that is lit while `linha` is picked.
pub(super) fn acesa(linha: Linha) -> Option<&'static str> {
    matches!(linha, Linha::Botao | Linha::Faz | Linha::Aperta | Linha::VoltaBotao).then(|| mapa::BOTOES[estado().botao])
}

// ---------------------------------------------------------------- the rows

/// The buttons that can be chosen: those the pad drawn has.
fn botoes() -> Vec<usize> {
    let ha = desenho::pecas_que_ha();
    (0..mapa::BOTOES.len()).filter(|n| ha.as_ref().map_or(*n < CONTROLES, |ha| ha.iter().any(|p| p == mapa::BOTOES[*n]))).collect()
}

fn ligado(sim: bool) -> String {
    t(if sim { "menu.choice.on" } else { "menu.choice.off" }).to_owned()
}

/// A row's values, which of them it has (`usize::MAX`: none), and what stands beside its name if that is something else. None: it is something done.
fn os_valores(linha: Linha) -> Option<(Vec<String>, usize, Option<String>)> {
    let lugar = desenho::lugar();
    let botao = estado().botao;
    if linha == Linha::Botao {
        let todos = botoes();
        let em = todos.iter().position(|b| *b == botao).unwrap_or(usize::MAX);
        return Some((todos.into_iter().map(nome_do_botao).collect(), em, Some(nome_do_botao(botao))));
    }
    if !matches!(linha, Linha::Pronto | Linha::Faz | Linha::Analogicos) {
        return None;
    }
    let Some(mapa) = agora() else { return Some((Vec::new(), 0, Some(String::new()))) };
    Some(match linha {
        Linha::Pronto => {
            let mut nomes: Vec<String> = PRONTOS.iter().map(|p| t(&format!("my_pad.ready.{p}")).to_owned()).collect();
            let em = mapa.qual_pronto().unwrap_or(PRONTOS.len());
            if em == PRONTOS.len() {
                nomes.push(t("my_pad.ready.own").to_owned());
            }
            (nomes, em, None)
        }
        Linha::Analogicos => (vec![ligado(false), ligado(true)], usize::from(mapa.trocados(lugar)), None),
        _ if estado().pergunta.is_some() => {
            (["my_pad.swap", "my_pad.both", "my_pad.cancel"].map(|k| t(k).to_owned()).to_vec(), usize::MAX, Some(faz_o_que(&mapa, lugar, botao)))
        }
        _ => {
            let mut nomes: Vec<String> = (0..CONTROLES).map(|c| faz_no_jogo(lugar, c)).collect();
            let faz = mapa.faz(lugar, botao);
            if faz.is_empty() {
                nomes.push(t("my_pad.free").to_owned());
            }
            (nomes, faz.first().copied().unwrap_or(CONTROLES), Some(faz_o_que(&mapa, lugar, botao)))
        }
    })
}

pub(super) fn valores(linha: Linha) -> Option<(usize, usize)> {
    let (nomes, em, _) = os_valores(linha)?;
    (!nomes.is_empty()).then(|| (nomes.len(), if em < nomes.len() { em } else { 0 }))
}

pub(super) fn rotulo(linha: Linha) -> String {
    let chave = match linha {
        Linha::Pronto => "my_pad.ready",
        Linha::Botao => "my_pad.button",
        Linha::Faz => "my_pad.does",
        Linha::Aperta => "my_pad.press_button",
        Linha::VoltaBotao => return i18n::format("my_pad.part_back", &[&nome_do_botao(estado().botao)]),
        Linha::Analogicos => "my_pad.sticks",
        Linha::Desfaz | Linha::DesfazTeclas => "my_pad.undo",
        Linha::VoltaLugar => return i18n::format("my_pad.seat_back", &[&nome_do_lugar(desenho::lugar())]),
    };
    t(chave).to_owned()
}

/// The row's values and the one shown; whether there is nothing for it to do.
pub(super) fn linha(linha: Linha) -> (Vec<String>, String, bool) {
    if let Some((nomes, em, mostra)) = os_valores(linha) {
        let mostra = mostra.or_else(|| nomes.get(em).cloned()).unwrap_or_default();
        return (if nomes.is_empty() { vec![mostra.clone()] } else { nomes }, mostra, false);
    }
    let (faz, lugar) = (t("menu.hint.do").to_owned(), desenho::lugar());
    let nada = match linha {
        Linha::Aperta if estado().escuta.is_some() => {
            let espera = t("my_pad.press.now").to_owned();
            return (vec![espera.clone()], espera, false);
        }
        Linha::VoltaBotao => {
            let botao = estado().botao;
            !agora().is_some_and(|m| m.mudou_o_botao(lugar, botao))
        }
        Linha::VoltaLugar => !agora().is_some_and(|m| m.mudou_o_lugar(lugar)),
        Linha::Desfaz | Linha::DesfazTeclas => estado().antes.is_empty(),
        _ => false,
    };
    (vec![faz.clone()], faz, nada)
}

/// What the row is about, and its values with the ones it has.
pub(super) fn ajuda(linha: Linha) -> (String, Vec<(String, bool)>) {
    let lugar = desenho::lugar();
    let mapa = agora();
    let em_todos = |chave: &str| {
        let sobre = i18n::format(chave, &[&nome_do_lugar(lugar)]);
        // (The game's own menus have the buttons of on foot.)
        if lugar == 0 { sobre } else { format!("{sobre} {}", t("my_pad.seat.menus")) }
    };
    let sobre = match linha {
        _ if mapa.is_none() && !matches!(linha, Linha::Botao | Linha::Aperta) => nao_lido(),
        Linha::Pronto => {
            let qual = mapa.as_ref().and_then(Mapa::qual_pronto).map_or("own", |n| PRONTOS[n]);
            format!("{} {}", t(&format!("my_pad.ready.{qual}.about")), t("my_pad.ready.everywhere"))
        }
        Linha::Botao => t("my_pad.button.pick").to_owned(),
        Linha::Faz => pergunta(mapa.as_ref()).unwrap_or_else(|| em_todos("my_pad.does.about")),
        Linha::Aperta => t("my_pad.press_button.about").to_owned(),
        Linha::VoltaBotao => t("my_pad.part_back.about").to_owned(),
        Linha::Analogicos => i18n::format("my_pad.sticks.about", &[&nome_do_lugar(lugar)]),
        Linha::Desfaz | Linha::DesfazTeclas => t("my_pad.undo.about").to_owned(),
        Linha::VoltaLugar => t(if lugar == 0 { "my_pad.seat_back.foot" } else { "my_pad.seat_back.vehicle" }).to_owned(),
    };
    let botao = estado().botao;
    let perguntando = estado().pergunta.is_some();
    let valores = match os_valores(linha) {
        Some((nomes, em, _)) => {
            let faz = mapa.filter(|_| linha == Linha::Faz && !perguntando).map(|m| m.faz(lugar, botao)).unwrap_or_default();
            nomes.into_iter().enumerate().map(|(n, nome)| (nome, n == em || faz.contains(&n))).collect()
        }
        None => Vec::new(),
    };
    (sobre, valores)
}

/// Whether the row has a value to go back to with its tab.
pub(super) fn tem_padrao(linha: Linha) -> bool {
    // (The first says it, if the file cannot be read.)
    linha == Linha::Pronto || matches!(linha, Linha::Faz | Linha::Analogicos) && agora().is_some()
}

/// Whether it is something done, not set.
pub(super) fn se_faz(linha: Linha) -> bool {
    !matches!(linha, Linha::Pronto | Linha::Botao | Linha::Faz | Linha::Analogicos)
}

/// What is asked while it is open whether both change over.
fn pergunta(mapa: Option<&Mapa>) -> Option<String> {
    let (botao, controle) = {
        let e = estado();
        (e.botao, e.pergunta?)
    };
    let (mapa, lugar) = (mapa?, desenho::lugar());
    let (nome, faz, quer) = (nome_do_botao(botao), faz_o_que(mapa, lugar, botao), faz_no_jogo(lugar, controle));
    let outros: Vec<String> = (0..mapa::BOTOES.len()).filter(|b| *b != botao && mapa.faz(lugar, *b).contains(&controle)).map(nome_do_botao).collect();
    Some(if outros.is_empty() { i18n::format("my_pad.taken_free", &[&nome, &faz, &quer]) } else { i18n::format("my_pad.taken", &[&quer, &outros.join(", "), &nome, &faz]) })
}

// ---------------------------------------------------------------- what is done

/// The button chosen does `controle` from now on, in the seat shown.
fn da(controle: usize, troca: bool) -> Option<String> {
    let (botao, lugar) = (estado().botao, desenho::lugar());
    muda(None, |m| {
        let era = m.lugar(lugar);
        let novo = mapa::da(&era, botao, controle, troca);
        if let Some(perdido) = mapa::perde(lugar, &era, &novo) {
            return Err(i18n::format("my_pad.no_button", &[&faz_no_jogo(0, perdido)]));
        }
        m.poe(lugar, &novo);
        Ok(())
    })
}

/// A row gets its value `to`.
pub(super) fn poe(s: &mut State, linha: Linha, to: usize) {
    match linha {
        Linha::Pronto => {
            if let Some(nome) = PRONTOS.get(to) {
                s.menu.note = muda(Some(t(&format!("my_pad.ready.{nome}.about"))), |m| {
                    *m = Mapa::pronto(nome);
                    Ok(())
                });
            }
        }
        Linha::Botao => {
            if let Some(&botao) = botoes().get(to) {
                estado().botao = botao;
                s.menu.note = None;
            }
        }
        Linha::Analogicos => {
            s.menu.note = muda(None, |m| {
                m.troca_analogicos(desenho::lugar(), to == 1);
                Ok(())
            });
        }
        Linha::Faz => {
            let perguntado = estado().pergunta.take();
            if let Some(controle) = perguntado {
                s.menu.note = if to < 2 { da(controle, to == 0) } else { None };
                return;
            }
            let Some(mapa) = agora() else { return s.menu.note = Some(nao_lido()) };
            let faz = mapa.faz(desenho::lugar(), estado().botao);
            if to >= CONTROLES || faz == [to] {
                return s.menu.note = None;
            }
            // (Nothing else is touched: done at once.)
            if faz.is_empty() {
                return s.menu.note = da(to, false);
            }
            estado().pergunta = Some(to);
            s.menu.note = pergunta(Some(&mapa));
            s.menu.look.choosing = Some(0);
        }
        _ => {}
    }
}

/// An action on a row.
pub(super) fn age(s: &mut State, linha: Linha, act: u32) {
    let lugar = desenho::lugar();
    if act & RESET != 0 {
        match linha {
            Linha::Pronto => poe(s, linha, 0),
            Linha::Faz | Linha::VoltaBotao => volta_o_botao(s),
            Linha::Analogicos => {
                // (In a vehicle: as on foot.)
                s.menu.note = muda(None, |m| {
                    let a_pe = lugar != 0 && m.trocados(0);
                    m.troca_analogicos(lugar, a_pe);
                    Ok(())
                });
            }
            _ => {}
        }
        return;
    }
    if matches!(linha, Linha::Pronto | Linha::Faz | Linha::Analogicos) && agora().is_none() {
        return s.menu.note = Some(nao_lido());
    }
    match linha {
        // (A whole map, and what a button does: chosen from the list, not gone through one by one.)
        Linha::Pronto | Linha::Faz => s.menu.look.choosing = valores(linha).map(|(_, em)| em),
        Linha::Botao | Linha::Analogicos => {
            if let Some((n, em)) = valores(linha) {
                poe(s, linha, if act & LEFT != 0 { (em + n - 1) % n } else { (em + 1) % n });
            }
        }
        _ if act & CONFIRM == 0 => {}
        Linha::Aperta => comeca(s),
        Linha::VoltaBotao => volta_o_botao(s),
        Linha::Desfaz | Linha::DesfazTeclas => s.menu.note = Some(desfaz()),
        Linha::VoltaLugar => {
            let feito = muda(Some(t("my_pad.restored")), |m| {
                m.volta_o_lugar(lugar);
                Ok(())
            });
            s.menu.note = Some(feito.unwrap_or_else(|| t("my_pad.already").to_owned()));
        }
    }
}

fn volta_o_botao(s: &mut State) {
    let (botao, lugar) = (estado().botao, desenho::lugar());
    let feito = muda(Some(t("my_pad.restored")), |m| {
        m.volta_o_botao(lugar, botao);
        Ok(())
    });
    s.menu.note = Some(feito.unwrap_or_else(|| t("my_pad.already").to_owned()));
}

/// The question is over without an answer.
pub(super) fn larga(s: &mut State) {
    if estado().pergunta.take().is_some() {
        s.menu.note = None;
    }
}

/// A button of the drawing among the places a click can be on, past every row's: which of [`mapa::BOTOES`].
pub(super) const DO_DESENHO: usize = 1 << 16;

pub(in crate::panels::f1) fn no_desenho(hit: Option<dmenu::Hit>) -> Option<usize> {
    match hit {
        Some(dmenu::Hit::Row { row, .. }) if row >= DO_DESENHO => Some(row - DO_DESENHO),
        _ => None,
    }
}

/// A button is chosen, and what it may do is opened.
pub(super) fn escolhe(s: &mut State, botao: usize) {
    if !botoes().contains(&botao) {
        return s.menu.note = Some(t("my_pad.not_one").to_owned());
    }
    {
        let mut e = estado();
        (e.botao, e.pergunta) = (botao, None);
    }
    s.menu.note = None;
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    if let Some(n) = rows(&tabs[tab]).iter().position(|i| *i == Item::Favela(Nosso::Troca(Linha::Faz))) {
        s.menu.look.row.resize(tabs.len().max(s.menu.look.row.len()), 0);
        s.menu.look.row[tab] = n;
        age(s, Linha::Faz, CONFIRM);
    }
}

// ---------------------------------------------------------------- what is pressed

pub(super) fn comeca(s: &mut State) {
    estado().escuta = Some(Escuta { desde: Instant::now(), solto: false, peca: None });
    bindings::finding(true);
    tequila_input::favela_chord::set_recording(true);
    s.menu.note = Some(t("my_pad.press_button.now").to_owned());
}

/// Nothing is waited for and nothing is asked any more (the menu closed).
pub(in crate::panels::f1) fn para() {
    let mut e = estado();
    e.pergunta = None;
    if e.escuta.take().is_some() {
        bindings::finding(false);
        tequila_input::favela_chord::set_recording(false);
    }
}

/// A look at the pad while a press is waited for: none when it is not, else whether the menu is to be painted again.
pub(in crate::panels::f1) fn escuta(s: &mut State, keys: &[u8], now: Instant) -> Option<bool> {
    let desde = estado().escuta.as_ref()?.desde;
    ouve(s, bindings::raw_held(), keys, now.saturating_duration_since(desde))
}

/// [`escuta`] for the buttons held (as `bindings::BUTTONS` has them) that long after it began.
pub(super) fn ouve(s: &mut State, botoes: u32, keys: &[u8], passou: Duration) -> Option<bool> {
    let fim = {
        let mut e = estado();
        let escuta = e.escuta.as_mut()?;
        // (One button may be two of them: View and a Sony pad's Create.)
        let mut pecas: Vec<&'static str> = bindings::BUTTONS.iter().filter(|b| b.bit & botoes != 0).filter_map(|b| desenho::peca_do_controle(b.key)).collect();
        pecas.sort_unstable();
        pecas.dedup();
        // (Esc, and the menu's own key.)
        if keys.iter().any(|k| matches!(k, 0x1B | 0x79)) || escuta.solto && (pecas.len() > 1 || escuta.peca.is_some_and(|p| pecas.first().is_some_and(|q| *q != p))) {
            Err("my_pad.cancelled")
        } else if passou >= ESPERA {
            Err("my_pad.not_heard")
        } else if !escuta.solto {
            escuta.solto = pecas.is_empty() && keys.is_empty();
            return Some(false);
        } else if let Some(peca) = pecas.first() {
            escuta.peca = Some(*peca);
            return Some(false);
        } else {
            match escuta.peca {
                None => return Some(false),
                Some(peca) => a_peca(peca).ok_or("my_pad.not_one"),
            }
        }
    };
    para();
    match fim {
        Ok(botao) => escolhe(s, botao),
        Err(dito) => s.menu.note = Some(t(dito).to_owned()),
    }
    Some(true)
}
