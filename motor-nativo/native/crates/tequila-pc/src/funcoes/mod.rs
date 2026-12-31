//! FAVELA's own functions in this renderer, taken over from its other engine: which mods run and what became of them, the mods' files, the
//! achievements' files for the launcher, the photo of each save, and the language chosen in the launcher.
//!
//! Each reads the same variables and writes the same files as there (`larp-hle`, `larp-gpu` of the FAVELA engine, GPL-3.0-or-later), so the launcher
//! needs no other version of them. What is slow (files, pictures) runs on threads of its own.
pub(crate) mod bench;
pub(crate) mod campo_visao;
pub(crate) mod conquistas;
pub(crate) mod foto;
pub(crate) mod idioma;
pub(crate) mod desenho;
pub(crate) mod instalados;
mod jpeg;
pub(crate) mod json;
pub(crate) mod marca;
pub(crate) mod mod_overlay;
pub(crate) mod mods_codigo;
pub(crate) mod mods_gente;
pub(crate) mod mods_result;
pub(crate) mod previas;
mod recorte;
pub(crate) mod mods_mundo;
pub(crate) mod nativas;
pub(crate) mod saveinfo;
pub(crate) mod saves;

/// Before any mod is loaded: the list of the mods' files is read.
pub(crate) fn antes_dos_mods() {
    idioma::entrada_direta();
    mod_overlay::load_from_env();
}
