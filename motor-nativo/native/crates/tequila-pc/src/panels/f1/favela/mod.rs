//! The menu of F10 as the FAVELA has it, over the rows and the actions of the menu around it (`look`): its groups and tabs and their order
//! ([`abas`]), its words in every language the program has ([`textos`]), its look and its pictures ([`pintura`], [`arte`]) and what its keys and
//! buttons do ([`acoes`]).
//!
//! It is the menu there is, unless `LARP_F1_MENU=1` or `FAVELA_F10=0` ask for another (for a comparison).
pub(super) mod abas;
pub(in crate::panels::f1) mod ajusta;
pub(in crate::panels) mod acoes;
mod arte;
pub(in crate::panels::f1) mod busca;
mod antigas;
pub(in crate::panels::f1) mod aparencia;
mod controle;
pub(in crate::panels::f1) mod copia;
mod desenho;
mod entradas;
pub(crate) mod fora;
mod fotos;
pub(in crate::panels::f1) mod grava;
mod instalados;
mod janela;
mod leitura;
mod letras;
pub(super) mod pintura;
pub(in crate::panels::f1) mod textos;
pub(in crate::panels::f1) mod troca;
mod vigia;
#[cfg(test)]
mod testes;

use std::path::Path;

pub(in crate::panels::f1) use textos::valor;

/// The F9 panel gets the menu's letters, and what it says that the figures' sampler does not know.
pub(in crate::panels) fn f9() {
    use tequila_overlay::overlay::favela_f9;
    if arte::letras() {
        favela_f9::has_type();
    }
    favela_f9::asks(|| favela_f9::Own {
        version: pintura::versao().to_owned(),
        preset: crate::panels::f1::picture::in_use().map(str::to_owned),
        dynamic: crate::render::fgdynamic::follows(),
        prep_ms: crate::funcoes::marca::preparo_ms(),
    });
}

/// The rows that only this menu has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::panels) enum Nosso {
    /// Goes to a tab.
    Aba(&'static str),
    /// The name of a group of mods, by its section's: it opens and closes it.
    Grupo(&'static str),
    /// Opens the search.
    Busca,
    /// Puts the tab's rows back to their defaults (asked first).
    Padrao,
    /// The pad's buttons that open the menu.
    Combinacao,
    /// How long they are held.
    Tempo,
    /// Records others from the pad.
    Gravar,
    /// A setting of the engine that the menu around this one has no row for, by its key.
    Ajuste(&'static str),
    /// A row that changes what the pad's buttons do.
    Troca(troca::Linha),
    /// A row of another part of the program ([`fora`]), by the number its name got there.
    Fora(usize),
}

#[cfg(test)]
thread_local!(pub(in crate::panels) static LIGADO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Whether this is the menu there is. (In a test: where the test says so.)
#[cfg(test)]
pub(in crate::panels) fn on() -> bool {
    LIGADO.get()
}

/// For a test on this thread of what is painted elsewhere: the menu's words are there, or no more.
#[cfg(test)]
pub(in crate::panels) fn com_os_textos(sim: bool) {
    LIGADO.set(sim);
    crate::panels::f1::base::core::i18n::set_extra(textos::extra);
}

/// Whether this is the menu there is.
#[cfg(not(test))]
pub(in crate::panels) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let is = |var: &str, value: &str| std::env::var(var).is_ok_and(|v| v.trim() == value);
        !is("LARP_F1_MENU", "1") && !is("FAVELA_F10", "0")
    })
}

/// The keys of `settings.ini` under `[menu]` that this program reads, for the launcher's list.
pub(in crate::panels::f1) fn chaves() -> Vec<crate::settings::chaves::Chave> {
    [acoes::chaves(), aparencia::chaves(), entradas::chaves(), controle::chaves(), leitura::chaves(), janela::chaves(), antigas::chaves()].concat()
}

/// The reader's, which are under `[menu]` of the settings this engine reads (`crate::voz::ajustes`), not of the launcher's file beside them.
pub(in crate::panels::f1) fn chaves_do_leitor() -> Vec<crate::settings::chaves::Chave> {
    crate::voz::ajustes::chaves()
}

/// Before the settings in `path` are read: the menu's words, and the buttons that open it.
pub(in crate::panels::f1) fn instala(path: &Path) {
    if !on() {
        return;
    }
    crate::panels::f1::base::core::i18n::set_extra(textos::extra);
    acoes::le_combinacao(path);
    #[cfg(not(test))]
    {
        let controle = controle::DoControle { ajustes: path.to_owned() };
        controle.comeca();
        fora::registra(Box::new(controle));
        // (Before the pads are looked for: `tequila_input::install` comes after.)
        fora::registra(Box::new(desenho::DoDesenho));
        let leitura = leitura::DaLeitura { ajustes: path.to_owned() };
        leitura.comeca();
        fora::registra(Box::new(leitura));
        crate::funcoes::mods_gente::registra(path);
        antigas::toma(path);
        let entradas = entradas::Entradas { ajustes: path.to_owned() };
        entradas.comeca();
        fora::registra(Box::new(entradas));
        let janela = janela::DaJanela { ajustes: path.to_owned() };
        janela.comeca();
        fora::registra(Box::new(janela));
        let aparencia = aparencia::DaAparencia { ajustes: path.to_owned() };
        aparencia.vale(&|_| true);
        fora::registra(Box::new(aparencia));
        fora::registra(Box::new(instalados::Instalados));
        fora::registra(Box::new(ajusta::Ajusta));
        vigia::comeca(path);
    }
    // (The letters and the pictures come from the disk: read once, away from the game.)
    #[cfg(not(test))]
    let _ = std::thread::Builder::new().name("favela-menu-arte".into()).spawn(arte::prepara);
}
