//! The launcher's part of loading the players' mods ([`crate::mods`] loads them): only its own folder if it says so (`LARP_MODS_DIR_ONLY=1`), the order
//! of its list (`ordem-mods.txt` in that folder), and what became of each file, for its badges ([`super::mods_result`]).
//!
//! From the FAVELA engine's `apps/larp/src/mods.rs` (GPL-3.0-or-later).
use std::path::{Path, PathBuf};

use super::mods_result::{self, CodeResult};

/// The launcher's order file: one file name a line.
const ORDER_FILE: &str = "ordem-mods.txt";
/// A larger one is not read.
const ORDER_MOST: u64 = 1 << 20;

fn on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v.trim() == "1")
}

/// The launcher's folder, if it names one.
pub(crate) fn pasta() -> Option<PathBuf> {
    let named = std::env::var_os("LARP_MODS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from)?;
    if !named.is_absolute() {
        tracing::warn!("mods: LARP_MODS_DIR refused, it is not an absolute path: {}", named.display());
        return None;
    }
    Some(crate::mods::absolute_dir(named))
}

/// Of the folders `dirs` only the launcher's, if it wants no other to be read.
pub(crate) fn so_a_nossa(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    only(dirs, pasta().as_deref(), so_a_do_lancador())
}

/// Whether the launcher wants no folder of mods read but its own.
pub(crate) fn so_a_do_lancador() -> bool {
    on("LARP_MODS_DIR_ONLY")
}

fn only(mut dirs: Vec<PathBuf>, named: Option<&Path>, only: bool) -> Vec<PathBuf> {
    if only {
        dirs.retain(|dir| Some(dir.as_path()) == named);
    }
    dirs
}

/// The launcher's order for the folder `dir`; `usual` (the folder's own `load-order.txt`) where it gives none.
pub(crate) fn ordem(dir: &Path, usual: Vec<String>) -> Vec<String> {
    let file = dir.join(ORDER_FILE);
    if !std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= ORDER_MOST) {
        return usual;
    }
    let order = names(&std::fs::read_to_string(&file).unwrap_or_default());
    tracing::info!("mods: {} files in the launcher's order, in {}", order.len(), dir.display());
    if order.is_empty() { usual } else { order }
}

/// The file names of an order file in small letters: no path, no blank line or note.
fn names(text: &str) -> Vec<String> {
    let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    lines.filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains(['\\', '/', ':'])).map(str::to_ascii_lowercase).collect()
}

pub(crate) fn comeca() {
    mods_result::codigo_inicio();
}

pub(crate) fn desligado() {
    mods_result::codigo_desligado();
}

/// `path` is loaded now: if the game ends in it, the launcher knows which one it was (`LARP_MODS_MARK=1`).
pub(crate) fn carregando(path: &Path) {
    if on("LARP_MODS_MARK") {
        mods_result::codigo_carregando(path);
    }
}

pub(crate) fn carregado(path: &Path) {
    mods_result::codigo_arquivo(path, CodeResult::Carregado);
}

pub(crate) fn falhou(path: &Path, code: u32) {
    mods_result::codigo_arquivo(path, CodeResult::Falhou(code));
}

pub(crate) fn deixado(path: &Path) {
    mods_result::codigo_arquivo(path, CodeResult::DeixadoAoHost);
}

pub(crate) fn duplicado(path: &Path) {
    mods_result::codigo_arquivo(path, CodeResult::Duplicado);
}

/// All that load at the start have.
pub(crate) fn fim() {
    mods_result::codigo_fim();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_launchers_folder_if_it_says_so() {
        let dirs = || vec![PathBuf::from(r"C:\F\camada"), PathBuf::from(r"C:\F\mods")];
        assert_eq!(only(dirs(), Some(Path::new(r"C:\F\camada")), true), [PathBuf::from(r"C:\F\camada")]);
        assert_eq!(only(dirs(), Some(Path::new(r"C:\F\camada")), false), dirs());
        assert!(only(dirs(), None, true).is_empty());
    }

    #[test]
    fn the_launchers_order_comes_before_the_folders_own() {
        let dir = std::env::temp_dir().join(format!("favela-ordem-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(ordem(&dir, vec!["a.dll".into()]), ["a.dll"]);
        std::fs::write(dir.join(ORDER_FILE), "\u{feff}ViceHook.dll\r\n# nota\r\n\r\nsub\\x.dll\r\nB.asi\r\n").unwrap();
        assert_eq!(ordem(&dir, vec!["a.dll".into()]), ["vicehook.dll", "b.asi"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
