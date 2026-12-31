//! The reader's settings: the lines `subtitle_reader*` of the settings' file (whichever [`crate::settings::path`] says), which the launcher writes
//! and the FAVELA engine has too. `settings` leaves them as they are, for they are none of its options; so they are read here, and looked at again by the reader's thread ([`rele`]): what
//! the launcher or a menu writes while the game runs counts within a second or two.
//!
//! For a menu: [`OPCOES`] are the options with their values, [`valor`] what one has, [`escolhe`] a change of the player's, which counts at once and
//! is kept by a thread of its own. The rows made of them are [`super::menu`]'s.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::SystemTime;

use super::leitor;

/// An option of the reader's.
pub(crate) struct Opcao {
    pub chave: &'static str,
    /// What a menu offers; the file may have another number between them.
    pub valores: &'static [&'static str],
    pub padrao: &'static str,
    poe: fn(Option<&str>),
}

/// In the order of a menu.
pub(crate) const OPCOES: [Opcao; 7] = [
    Opcao { chave: leitor::CHAVE, valores: leitor::VOZES, padrao: "off", poe: leitor::poe_voz },
    Opcao { chave: "subtitle_reader_speed", valores: leitor::VELOCIDADES, padrao: "110", poe: leitor::poe_velocidade },
    Opcao { chave: "subtitle_reader_volume", valores: leitor::VOLUMES, padrao: "100", poe: leitor::poe_volume },
    Opcao { chave: "subtitle_reader_duck", valores: leitor::SOBRAS, padrao: "40", poe: leitor::poe_sobra },
    Opcao { chave: "subtitle_reader_voices", valores: leitor::QUEM, padrao: "each", poe: leitor::poe_quem },
    Opcao { chave: "subtitle_reader_what", valores: leitor::O_QUE, padrao: "speech", poe: leitor::poe_o_que },
    Opcao { chave: "subtitle_reader_key", valores: leitor::TECLAS, padrao: "f7", poe: leitor::poe_tecla },
];

/// The reader's keys for the launcher's list (`settings.ini` under `[menu]`).
pub(crate) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    OPCOES.iter().map(|o| crate::settings::chaves::Chave { chave: o.chave, valores: o.valores.to_vec(), variavel: None, funciona: true }).collect()
}

/// When a file was written, and how long it is.
type Quando = (SystemTime, u64);

struct Lido {
    arquivo: Option<PathBuf>,
    quando: Option<Quando>,
    /// As they stand in the file, or were chosen since; none: at the default.
    valores: [Option<String>; OPCOES.len()],
    /// Chosen, and not in the file yet: what the file says of it is older.
    guardando: [bool; OPCOES.len()],
    /// Goes on with every choice and every one kept: a look at the file that began before is not taken.
    vez: u64,
}

impl Lido {
    const fn novo() -> Lido {
        Lido { arquivo: None, quando: None, valores: [const { None }; OPCOES.len()], guardando: [false; OPCOES.len()], vez: 0 }
    }
}

static LIDO: Mutex<Lido> = Mutex::new(Lido::novo());
/// The language of the title's texts, once the file was read; none: as Windows says.
static IDIOMA: OnceLock<Option<&'static str>> = OnceLock::new();

fn lido() -> MutexGuard<'static, Lido> {
    LIDO.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The value of a key in the file's text: its last line that says something; `default` is none.
pub(super) fn no_texto<'a>(texto: &'a str, chave: &str) -> Option<&'a str> {
    let linhas = texto.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.starts_with([';', '#', '[']));
    let valor = linhas.filter_map(|l| l.split_once('=')).filter(|(c, _)| c.trim() == chave).last()?.1;
    Some(valor.split([';', '#']).next().unwrap_or("").trim()).filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("default"))
}

/// The languages the title has, by the settings' word for each and by Windows' (the FAVELA engine's `settings::title_locale`).
const IDIOMAS: [(&str, &str); 8] = [
    ("en", "en-US"),
    ("pt-BR", "pt-BR"),
    ("de", "de-DE"),
    ("fr", "fr-FR"),
    ("pl", "pl-PL"),
    ("tr", "tr-TR"),
    ("zh-CN", "zh-CN"),
    ("zh-TW", "zh-TW"),
];

fn idioma_de(palavra: &str) -> Option<&'static str> {
    let palavra = palavra.trim().replace('_', "-");
    IDIOMAS.iter().find(|(de, windows)| de.eq_ignore_ascii_case(&palavra) || windows.eq_ignore_ascii_case(&palavra)).map(|i| i.1)
}

/// The language the player chose for the title's texts, as Windows names it: `LARP_LANGUAGE` or `language` in the settings, which the launcher
/// writes. `system::title` tells the title so, and the reader speaks it. None: nobody said, and the title goes by Windows' own.
pub(crate) fn idioma() -> Option<&'static str> {
    IDIOMA.get().copied().flatten()
}

fn idioma_no_inicio(texto: &str) {
    let dito = std::env::var("LARP_LANGUAGE").ok().filter(|v| !v.trim().is_empty());
    let _ = IDIOMA.set(dito.as_deref().or_else(|| no_texto(texto, "language")).and_then(idioma_de));
}

/// The file, if it is another than at the last look. (On the disk: with no lock held.)
fn olha(arquivo: &Path, antes: Option<Quando>) -> Option<(Quando, String)> {
    let m = std::fs::metadata(arquivo).ok()?;
    let quando = (m.modified().ok()?, m.len());
    // (One that somebody is just writing is there at the next look.)
    if Some(quando) == antes { None } else { Some((quando, larp_core::text::read(arquivo).ok()?)) }
}

/// Takes what the file says. The keys that say something else now.
fn toma(l: &mut Lido, quando: Quando, texto: &str) -> Vec<usize> {
    l.quando = Some(quando);
    let mut mudou = Vec::new();
    for (i, o) in OPCOES.iter().enumerate().filter(|(i, _)| !l.guardando[*i]).collect::<Vec<_>>() {
        let novo = no_texto(texto, o.chave);
        if l.valores[i].as_deref() != novo {
            l.valores[i] = novo.map(str::to_owned);
            mudou.push(i);
        }
    }
    mudou
}

/// At the start, once the settings' file is known: what the player chose counts from here on.
pub(super) fn comeca() {
    let arquivo = crate::settings::path();
    let achado = arquivo.as_deref().and_then(|a| olha(a, None));
    // (`LARP_LANGUAGE` counts without a file too.)
    idioma_no_inicio(achado.as_ref().map_or("", |(_, texto)| texto));
    let valores = {
        let mut l = lido();
        l.arquivo = arquivo;
        if let Some((quando, texto)) = achado {
            toma(&mut l, quando, &texto);
        }
        l.valores.clone()
    };
    for (o, v) in OPCOES.iter().zip(&valores) {
        (o.poe)(v.as_deref());
    }
}

/// Another look at the file, at most every second and a half. On the reader's thread.
pub(super) fn rele(ms: u64) {
    static QUANDO: AtomicU64 = AtomicU64::new(0);
    if ms.saturating_sub(QUANDO.load(Relaxed)) < 1_500 {
        return;
    }
    QUANDO.store(ms, Relaxed);
    let (arquivo, antes, vez) = {
        let l = lido();
        (l.arquivo.clone(), l.quando, l.vez)
    };
    let Some((quando, texto)) = arquivo.as_deref().and_then(|a| olha(a, antes)) else { return };
    let mut l = lido();
    // (Something was chosen, or kept, since: this may be the file as it was. The next look sees it as it is.)
    if l.vez != vez {
        return;
    }
    for i in toma(&mut l, quando, &texto) {
        // (With the lock held, so that no choice of the player's comes in between.)
        (OPCOES[i].poe)(l.valores[i].as_deref());
        tracing::info!("leitor de legendas: {} = {}", OPCOES[i].chave, l.valores[i].as_deref().unwrap_or("default"));
    }
}

/// Whether a line of the settings' file is one of the reader's.
pub(crate) fn nossa(chave: &str) -> bool {
    OPCOES.iter().any(|o| o.chave == chave)
}

/// What the file has for `chave`.
pub(super) fn escrito(chave: &str) -> Option<String> {
    let i = OPCOES.iter().position(|o| o.chave == chave)?;
    lido().valores[i].clone()
}

/// What an option has now: a value of the file's, or its default. None: it is no option of the reader's.
pub(crate) fn valor(chave: &str) -> Option<String> {
    let o = OPCOES.iter().find(|o| o.chave == chave)?;
    Some(escrito(chave).unwrap_or_else(|| o.padrao.to_owned()))
}

/// The player chose this for `chave`: it counts at once (the voice itself, where none was chosen at the start, with the next one) and the file
/// keeps it. False: no such option or value.
pub(crate) fn escolhe(chave: &str, valor: &str) -> bool {
    let Some((i, o)) = OPCOES.iter().enumerate().find(|(_, o)| o.chave == chave) else { return false };
    let numero = || o.valores[0].bytes().all(|b| b.is_ascii_digit()) && valor.parse::<u32>().is_ok_and(|n| n <= 250);
    if !o.valores.contains(&valor) && !numero() {
        return false;
    }
    {
        let mut l = lido();
        l.valores[i] = Some(valor.to_owned());
        l.guardando[i] = true;
        l.vez += 1;
        (o.poe)(Some(valor));
    }
    // (Whoever chooses draws a menu, and a disk may take its time.)
    if let Err(e) = std::thread::Builder::new().name("favela-leitor-guarda".into()).spawn(move || guarda(i)) {
        tracing::warn!("leitor de legendas: a escolha nao foi guardada: {e}");
    }
    true
}

/// Writes what option `i` has by the time nobody else writes: whichever of two quick choices' threads is the later, the later choice stays.
fn guarda(i: usize) {
    let chave = OPCOES[i].chave;
    let agora = || {
        let l = lido();
        l.valores[i].clone().filter(|_| l.guardando[i])
    };
    match crate::settings::keep_beside(chave, agora, "menu") {
        Ok(Some(escrito)) => {
            let mut l = lido();
            // (One chosen meanwhile has a thread of its own.)
            l.guardando[i] = l.valores[i].as_ref() != Some(&escrito);
            l.vez += 1;
        }
        // (The other thread wrote it.)
        Ok(None) => {}
        Err(e) => tracing::warn!("leitor de legendas: {chave} conta como escolhido ate o jogo fechar; nao foi guardado: {e}"),
    }
}

#[cfg(test)]
pub(super) mod prova {
    //! For [`super::super::tests_encaixe`].
    use super::*;
    /// What a file at `arquivo` changes, by the options' places, for one that was read before or not.
    pub struct Olha(Lido);
    impl Olha {
        pub fn novo(arquivo: PathBuf) -> Olha {
            Olha(Lido { arquivo: Some(arquivo), ..Lido::novo() })
        }
        pub fn mudou(&mut self) -> Vec<(&'static str, Option<String>)> {
            let Some((quando, texto)) = olha(self.0.arquivo.as_deref().unwrap(), self.0.quando) else { return Vec::new() };
            toma(&mut self.0, quando, &texto).into_iter().map(|i| (OPCOES[i].chave, self.0.valores[i].clone())).collect()
        }
        /// The player chose `valor` for `chave`, and it is not in the file yet.
        pub fn escolhido(&mut self, chave: &str, valor: &str) {
            let i = OPCOES.iter().position(|o| o.chave == chave).unwrap();
            (self.0.valores[i], self.0.guardando[i]) = (Some(valor.into()), true);
        }
    }
    pub fn tudo_guardado() -> bool {
        !lido().guardando.contains(&true)
    }
    pub fn idioma_escrito(palavra: &str) -> Option<&'static str> {
        idioma_de(palavra)
    }
}
