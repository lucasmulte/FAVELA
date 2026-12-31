//! While the game runs: the launcher's changes to `[menu]` of `settings.ini` count without a new start. A thread of its own looks once a second at when
//! the file was written; the file is read only when it is another one, and what it says counts once two looks in a row find the same text, for somebody
//! may be half way through writing it. (The rule of FAVELA's older engine, `settings/watch.rs`, GPL-3.0-or-later.)
//!
//! What this menu writes itself is in the file at once, so there is nothing here that could be older than the player's last choice for longer than a
//! look: a change is found by comparing with what was read before, and only the keys that say something else are given to their parts again.
use super::{acoes, antigas, aparencia, controle, entradas, fora, janela, leitura};
use crate::panels::f1::State;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const CADA: Duration = Duration::from_secs(1);
/// (A settings file is some kilobytes.)
const MAIOR: u64 = 4 << 20;

/// When the file was written, and how long it is.
type Quando = (SystemTime, u64);
type Linhas = BTreeMap<String, String>;

#[derive(Default)]
struct Vigia {
    visto: Option<Quando>,
    /// Read once and not yet a second time.
    espera: Option<String>,
    linhas: Linhas,
}

/// Every line, as [`acoes::lida`] reads one: the last of a key counts, whatever section it is in.
fn linhas_de(texto: &str) -> Linhas {
    let linha = |l: &str| {
        let (k, v) = l.split_once('=')?;
        let v = v.split([';', '#']).next().unwrap_or_default().trim();
        (!v.is_empty()).then(|| (k.trim().to_ascii_lowercase(), v.to_owned()))
    };
    texto.trim_start_matches('\u{feff}').lines().filter(|l| !l.trim_start().starts_with([';', '#'])).filter_map(linha).collect()
}

impl Vigia {
    fn novo(texto: &str) -> Vigia {
        Vigia { linhas: linhas_de(texto), ..Vigia::default() }
    }

    /// One look: the keys that say something else since the last time they counted. `le` is asked only for a file that is another one.
    fn olha(&mut self, quando: Option<Quando>, le: impl FnOnce() -> Option<String>) -> Vec<String> {
        // (No file for a moment: somebody puts another in its place.)
        let Some(quando) = quando.filter(|q| Some(*q) != self.visto) else { return Vec::new() };
        let Some(texto) = le().filter(|t| !t.trim().is_empty()) else {
            self.espera = None;
            return Vec::new();
        };
        if self.espera.as_ref() != Some(&texto) {
            self.espera = Some(texto);
            return Vec::new();
        }
        (self.visto, self.espera) = (Some(quando), None);
        let antes = std::mem::replace(&mut self.linhas, linhas_de(&texto));
        let outra = |k: &&String| antes.get(*k) != self.linhas.get(*k);
        let mut mudaram: Vec<String> = antes.keys().chain(self.linhas.keys()).filter(outra).cloned().collect();
        mudaram.sort_unstable();
        mudaram.dedup();
        mudaram
    }
}

fn quando(arquivo: &Path) -> Option<Quando> {
    let m = std::fs::metadata(arquivo).ok().filter(|m| m.len() <= MAIOR)?;
    Some((m.modified().ok()?, m.len()))
}

/// As everybody else reads that file: one in an old Windows program's letters, or in UTF-16, has changes too.
fn le(arquivo: &Path) -> Option<String> {
    larp_core::text::read(arquivo).ok()
}

/// Begins to look, with what the file says now as what counts already.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn comeca(ajustes: &Path) {
    let arquivo = ajustes.with_file_name("settings.ini");
    let ajustes = ajustes.to_owned();
    let mut vigia = Vigia::novo(&le(&arquivo).unwrap_or_default());
    let laco = move || {
        loop {
            std::thread::sleep(CADA);
            let mudaram = vigia.olha(quando(&arquivo), || le(&arquivo));
            if !mudaram.is_empty() {
                conta(&ajustes, &mudaram);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("favela-menu-vigia".into()).spawn(laco) {
        tracing::warn!("menu: what the launcher changes while the game runs counts at the next start: {e}");
    }
}

/// These keys count from now on as the file has them; `false`: none of them is this menu's.
fn conta(ajustes: &Path, mudaram: &[String]) -> bool {
    // (The places are written by the mods while the game runs, and read at its start.)
    let nossas: Vec<_> = super::chaves().into_iter().filter(|c| c.chave != crate::trainer::PLACES_KEY).collect();
    let quais: Vec<&str> = mudaram.iter().map(String::as_str).filter(|m| nossas.iter().any(|c| c.chave == *m)).collect();
    if quais.is_empty() {
        return false;
    }
    tracing::info!("menu: changed in settings.ini while the game runs: {}", quais.join(", "));
    le_de_novo(ajustes, &|chave| quais.iter().any(|q| *q == chave), None);
    true
}

/// What the file says of `quais` counts from now on. Also after an import, which writes there and has the menu's state (`com`) in its hand.
pub(super) fn le_de_novo(ajustes: &Path, quais: &dyn Fn(&str) -> bool, com: Option<&mut State>) {
    let ajustes_: PathBuf = ajustes.to_owned();
    if acoes::DA_COMBINACAO.iter().any(|c| quais(c)) {
        acoes::le_combinacao(ajustes);
    }
    controle::DoControle { ajustes: ajustes_.clone() }.vale_de(quais);
    leitura::DaLeitura { ajustes: ajustes_.clone() }.vale_de(quais);
    entradas::Entradas { ajustes: ajustes_.clone() }.vale_de(quais);
    janela::DaJanela { ajustes: ajustes_.clone() }.vale_de(quais);
    aparencia::DaAparencia { ajustes: ajustes_ }.vale(quais);
    if antigas::CHAVES.iter().any(|c| quais(c)) {
        match com {
            Some(s) => antigas::toma_agora(ajustes, s),
            None => {
                if let Some(s) = crate::panels::f1::state().as_mut() {
                    antigas::toma_agora(ajustes, s);
                }
            }
        }
    }
    fora::muda();
}

#[cfg(test)]
mod testes {
    use super::*;

    fn em(s: u64) -> Option<Quando> {
        Some((SystemTime::UNIX_EPOCH + Duration::from_secs(s), 10))
    }

    #[test]
    fn a_file_of_an_old_windows_program_has_changes_too() {
        let arquivo = std::env::temp_dir().join(format!("favela-vigia-{}.ini", std::process::id()));
        std::fs::write(&arquivo, b"[menu]\n; opc\xe3o\nmark_key = f11\n").unwrap();
        let mut v = Vigia::novo(&le(&arquivo).unwrap());
        std::fs::write(&arquivo, b"[menu]\n; opc\xe3o\nmark_key = f3\n").unwrap();
        assert!(v.olha(em(1), || le(&arquivo)).is_empty());
        assert_eq!(v.olha(em(1), || le(&arquivo)), ["mark_key"]);
        std::fs::remove_file(arquivo).unwrap();
    }

    #[test]
    fn a_change_counts_once_it_was_read_the_same_twice() {
        let mut v = Vigia::novo("\u{feff}[menu]\nmark_key = f11\npad_invert_y = off ; not now\n");
        let texto = |t: &'static str| move || Some(t.to_owned());
        // The first two looks read it, and there is nothing new; then it is not read again.
        for _ in 0..2 {
            assert!(v.olha(em(1), texto("[menu]\nmark_key = f11\npad_invert_y = off\n")).is_empty());
        }
        assert!(v.olha(em(1), || panic!("read again")).is_empty());
        // Half a file, then a whole one: the half never counts.
        assert!(v.olha(em(2), texto("[menu]\nmark_")).is_empty());
        assert!(v.olha(em(3), texto("[menu]\nMark_Key = f3\nmenu_scale = 125\n")).is_empty());
        assert_eq!(v.olha(em(3), texto("[menu]\nMark_Key = f3\nmenu_scale = 125\n")), ["mark_key", "menu_scale", "pad_invert_y"]);
        assert!(v.olha(em(3), || panic!("read again")).is_empty());
        // An empty file, or none, is somebody's writing.
        assert!(v.olha(em(4), texto("  \n")).is_empty() && v.olha(None, || panic!("no file")).is_empty());
        for _ in 0..2 {
            assert!(v.olha(em(5), texto("[menu]\nmark_key = f3\nmenu_scale = 125\n")).is_empty(), "as it was before");
        }
    }

    #[test]
    fn only_the_keys_that_changed_are_taken_again() {
        use tequila_input::favela_chord as combinacao;
        let _so = crate::settings::alone();
        let pasta = std::env::temp_dir().join(format!("favela-vigia-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let ajustes = pasta.join("settings-nativo.ini");
        std::fs::write(pasta.join("settings.ini"), "[picture]\nreflex = on\n\n[menu]\nmenu_chord = y+up\nmenu_scale = 125\n").unwrap();
        assert!(!conta(&ajustes, &["reflex".to_owned()]), "an option of the picture is not this menu's");
        combinacao::set(combinacao::DEFAULT, combinacao::DEFAULT_HOLD_MS);
        assert!(conta(&ajustes, &["menu_scale".to_owned(), "reflex".to_owned()]));
        assert_eq!((aparencia::tamanho(100), combinacao::chord()), (125, combinacao::DEFAULT), "the other key was not taken");
        assert!(conta(&ajustes, &["menu_chord".to_owned()]));
        assert_eq!(combinacao::chord(), combinacao::parse("y+up").unwrap());
        // How the pads are read counts too; a place that the mods kept is nothing to take again.
        std::fs::write(pasta.join("settings.ini"), "[menu]\npad_source = native\nmods_places = 1,2,3;-;-;-;-\n").unwrap();
        assert!(!conta(&ajustes, &["mods_places".to_owned()]) && !tequila_input::pads::native_source());
        assert!(conta(&ajustes, &["pad_source".to_owned()]) && tequila_input::pads::native_source());
        // Gone from the file: back to the usual.
        std::fs::write(pasta.join("settings.ini"), "[menu]\n").unwrap();
        assert!(conta(&ajustes, &["menu_chord".to_owned(), "menu_scale".to_owned(), "pad_source".to_owned()]) && !tequila_input::pads::native_source());
        assert_eq!((aparencia::tamanho(100), combinacao::chord()), (100, combinacao::DEFAULT));
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
