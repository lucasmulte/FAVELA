//! Rows that another part of the program puts in this menu (who reads the subtitles aloud, the online session): each part says what its rows are
//! now, and is told what was chosen. A part is added with [`registra`]; without one nothing of it is here.
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A row as it is now.
#[derive(Clone, Default)]
pub(crate) struct Linha {
    /// What the part knows it by.
    pub(crate) chave: String,
    /// The tab ("menu.tab.controle") and the heading in it, both keys of the texts. A heading of its own begins a section.
    pub(crate) aba: &'static str,
    pub(crate) secao: &'static str,
    pub(crate) rotulo: String,
    pub(crate) sobre: String,
    /// Its values and the one it has; one value alone is only shown.
    pub(crate) valores: Vec<String>,
    pub(crate) agora: usize,
    /// The value of a new player, for the way back to the defaults.
    pub(crate) padrao: Option<usize>,
    /// Enter does something. With more than one value, left and right choose what it is done with.
    pub(crate) faz: bool,
}

pub(crate) trait Parte: Send + Sync {
    /// The rows it has now, in order; none while it is not in use.
    fn linhas(&self) -> Vec<Linha>;
    /// A value was chosen (`Some`) or the row was done (`None`). What the menu says of it, if anything.
    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String>;
}

/// The rows, each with its number and its part.
type Linhas = Arc<Vec<(usize, usize, Linha)>>;
static PARTES: Mutex<Vec<Box<dyn Parte>>> = Mutex::new(Vec::new());
static AGORA: Mutex<Option<(Instant, Linhas)>> = Mutex::new(None);
/// Every row there ever was, by its part and what the part knows it by: its place here is its number, whatever rows come and go around it.
static NOMES: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());
/// How long what a part said is good for: a part may read a file to say it.
const VALE: Duration = Duration::from_millis(500);

/// A part's rows are in the menu from now on.
pub(crate) fn registra(parte: Box<dyn Parte>) {
    PARTES.lock().unwrap_or_else(PoisonError::into_inner).push(parte);
    *AGORA.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

fn numero(parte: usize, chave: &str) -> usize {
    let mut nomes = NOMES.lock().unwrap_or_else(PoisonError::into_inner);
    nomes.iter().position(|(p, c)| *p == parte && c == chave).unwrap_or_else(|| {
        nomes.push((parte, chave.to_owned()));
        nomes.len() - 1
    })
}

/// Every part's rows as they are now.
pub(super) fn linhas() -> Linhas {
    let mut agora = AGORA.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((quando, linhas)) = &*agora
        && quando.elapsed() < VALE
    {
        return linhas.clone();
    }
    let partes = PARTES.lock().unwrap_or_else(PoisonError::into_inner);
    let linhas: Linhas = Arc::new(partes.iter().enumerate().flat_map(|(p, parte)| parte.linhas().into_iter().map(move |l| (numero(p, &l.chave), p, l))).collect());
    *agora = Some((Instant::now(), linhas.clone()));
    linhas
}

/// What `f` says of row `n`, without a copy of its values.
pub(in crate::panels) fn com<R>(n: usize, f: impl FnOnce(&Linha) -> R) -> Option<R> {
    linhas().iter().find(|l| l.0 == n).map(|(.., l)| f(l))
}

/// The rows that are mods, for the small window: each with its number and its heading.
pub(in crate::panels) fn mods() -> Vec<(usize, &'static str)> {
    linhas().iter().filter(|(.., l)| crate::funcoes::mods_gente::e_mod(&l.chave)).map(|(n, _, l)| (*n, l.secao)).collect()
}

/// The row that is the mod `chave`, while it is there.
pub(in crate::panels) fn o_mod(chave: &str) -> Option<usize> {
    linhas().iter().find(|(.., l)| l.chave == chave && crate::funcoes::mods_gente::e_mod(chave)).map(|l| l.0)
}

/// The row that is the setting `chave` of some part, while it is there.
pub(super) fn a_opcao(chave: &str) -> Option<usize> {
    linhas().iter().find(|(.., l)| l.chave == chave && l.padrao.is_some()).map(|l| l.0)
}

pub(super) fn linha(n: usize) -> Option<Linha> {
    linhas().iter().find(|l| l.0 == n).map(|(.., l)| l.clone())
}

/// The row `n` gets a value, or is done; one that is gone does nothing.
pub(in crate::panels) fn escolhe(n: usize, valor: Option<usize>) -> Option<String> {
    let (parte, chave) = linhas().iter().find(|l| l.0 == n).map(|(_, p, l)| (*p, l.chave.clone()))?;
    let dito = PARTES.lock().unwrap_or_else(PoisonError::into_inner).get(parte)?.escolhe(&chave, valor);
    *AGORA.lock().unwrap_or_else(PoisonError::into_inner) = None;
    dito
}

/// The parts are asked again: what they read is another one.
pub(super) fn muda() {
    *AGORA.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

#[cfg(test)]
pub(super) fn de_novo() {
    muda();
}

#[cfg(test)]
pub(in crate::panels) fn esvazia() {
    // (Their numbers are other rows' from now on.)
    super::super::RECENT.lock().unwrap_or_else(PoisonError::into_inner).retain(|i| !matches!(i, super::super::Item::Favela(super::Nosso::Fora(_))));
    PARTES.lock().unwrap_or_else(PoisonError::into_inner).clear();
    NOMES.lock().unwrap_or_else(PoisonError::into_inner).clear();
    *AGORA.lock().unwrap_or_else(PoisonError::into_inner) = None;
}
