//! The launcher's file mods (its "Mods" tab): a mod's file is read in place
//! of the game's own, and the game's files are never changed.
//!
//! The launcher writes the list of what is on (`mods-ativos.json`, contract
//! in the launcher's `docs\mods.md`) and names it in `FAVELA_MODS_LIST`
//! (or `VICTORY_MODS_LIST`, the older name). The list is already resolved:
//! `arquivos` maps a path inside the game folder (lower case, `\`) to the
//! file of the mod that wins it. With no variable, nothing here does
//! anything and the game reads only its own files.
//!
//! Only reads go to a mod: a title path on `G:` (the game folder) opened to
//! read, or asked for its attributes, is given the mod's file. Anything that
//! writes, deletes, renames or lists goes to the game folder as before, so a
//! mod's file is never written through the game. Nothing of a mod is run:
//! its files are data the game reads.
//!
//! Limits of this first version: a mod replaces (or adds) whole files; a
//! folder listing still shows the game's own files and sizes.
//!
//! FAVELA (09/12/2026), our own code (GPL-3.0-or-later, as the rest of the
//! engine).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use larp_gpu::achievements::json::{self, Value};

/// The variable the launcher sets to the list's path (with mods on only).
pub const ENV: &str = "FAVELA_MODS_LIST";
/// The older name of [`ENV`] (the launcher's first contract).
pub const ENV_OLD: &str = "VICTORY_MODS_LIST";

/// The list format this engine reads; a newer one is refused, said once.
const FORMAT: f64 = 1.0;
/// A larger list is refused (20 000 files of long paths fit well below).
const MOST_LIST_BYTES: u64 = 32 << 20;
/// Paths this long or longer get the `\\?\` prefix (as the virtual drives).
const LONG: usize = 248;

struct Entry {
    /// The mod's file, NUL-terminated UTF-16 host path.
    host: Vec<u16>,
    /// The game path, for the log.
    game: String,
    /// Said in the log the first time the game reads it.
    told: AtomicBool,
}

struct Overlay {
    files: HashMap<Vec<u16>, Entry>,
}

static OVERLAY: OnceLock<Overlay> = OnceLock::new();
/// Checked before anything else: with no mod on, a read costs one load.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Reads the list named by [`ENV`] (or [`ENV_OLD`]) once, at start. Returns
/// how many game files a mod replaces (0 with no list, or a list refused).
pub fn load_from_env() -> usize {
    let Some(list) = std::env::var_os(ENV)
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os(ENV_OLD).filter(|v| !v.is_empty()))
    else {
        return 0;
    };
    match read_list(Path::new(&list)) {
        Ok((files, mods)) => {
            let n = files.len();
            for name in &mods {
                tracing::info!(name = %name, "mods: on");
            }
            tracing::info!(files = n, mods = mods.len(), "mods: the game reads these files from the mods");
            if OVERLAY.set(Overlay { files }).is_ok() && n > 0 {
                ACTIVE.store(true, Ordering::Release);
            }
            n
        }
        Err(why) => {
            tracing::warn!(list = %Path::new(&list).display(), %why, "mods: the list is not used; the game reads only its own files");
            0
        }
    }
}

/// The mod's file for a title path on `G:` (`tail`: what follows `G:`), if a
/// mod that is on has it. Only for reads.
pub(crate) fn lookup(tail: &[u16]) -> Option<Vec<u16>> {
    if !ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    let overlay = OVERLAY.get()?;
    let entry = overlay.files.get(&key_of_title_path(tail)?)?;
    if !entry.told.swap(true, Ordering::Relaxed) {
        tracing::info!(file = %entry.game, "mods: the game reads a mod's file");
    }
    Some(entry.host.clone())
}

/// The list's map, checked: each key a clean relative path, each value an
/// existing file inside the folder of a mod the list names.
fn read_list(list: &Path) -> Result<(HashMap<Vec<u16>, Entry>, Vec<String>), String> {
    let size = std::fs::metadata(list).map_err(|e| format!("cannot read it ({e})"))?.len();
    if size > MOST_LIST_BYTES {
        return Err(format!("too large ({size} bytes)"));
    }
    let text = std::fs::read_to_string(list).map_err(|e| format!("cannot read it ({e})"))?;
    parse_list(text.trim_start_matches('\u{feff}'), |p| p.is_file())
}

/// [`read_list`] on the text; `exists` says whether a mod's file is there
/// (a test answers it without files).
fn parse_list(
    text: &str,
    exists: impl Fn(&Path) -> bool,
) -> Result<(HashMap<Vec<u16>, Entry>, Vec<String>), String> {
    let root = json::parse(text).ok_or("not JSON")?;
    match root.get("formato").and_then(Value::as_f64) {
        Some(f) if f <= FORMAT => {}
        Some(f) => return Err(format!("format {f} is newer than this engine reads ({FORMAT})")),
        None => return Err("no format".into()),
    }
    // The folders of the mods that are on: a file outside them is refused.
    let mut roots = Vec::new();
    let mut names = Vec::new();
    if let Some(Value::Arr(mods)) = root.get("mods") {
        for m in mods {
            if let Some(r) = m.get("raiz").and_then(Value::as_str)
                && let Some(folded) = folder_key(r)
            {
                roots.push(folded);
            }
            let name = m.get("nome").and_then(Value::as_str).unwrap_or("?");
            let version = m.get("versao").and_then(Value::as_str).unwrap_or("");
            names.push(if version.is_empty() { name.to_owned() } else { format!("{name} {version}") });
        }
    }
    let Some(Value::Obj(members)) = root.get("arquivos") else {
        return Err("no file map".into());
    };
    let mut files = HashMap::with_capacity(members.len());
    for (game, value) in members {
        let Some(key) = clean_list_key(game) else {
            tracing::warn!(file = %game, "mods: a game path in the list is not a clean relative path; skipped");
            continue;
        };
        let Some(host) = value.as_str() else { continue };
        let host_path = PathBuf::from(host);
        let inside = folder_key(host).is_some_and(|h| roots.iter().any(|r| h.starts_with(r.as_str())));
        if !host_path.is_absolute() || !inside {
            tracing::warn!(file = %game, mod_file = %host, "mods: the mod's file is not inside a mod that is on; skipped");
            continue;
        }
        if !exists(&host_path) {
            tracing::warn!(file = %game, mod_file = %host, "mods: the mod's file is gone; the game's own is read");
            continue;
        }
        files.insert(key, Entry { host: host_wide(host), game: game.clone(), told: AtomicBool::new(false) });
    }
    Ok((files, names))
}

/// A list key: relative, no drive, no `..` or `.`, no empty part. Folded as
/// [`key_of_title_path`] folds a title path, so the two meet.
fn clean_list_key(raw: &str) -> Option<Vec<u16>> {
    if raw.contains(':') || raw.starts_with(['\\', '/']) {
        return None;
    }
    let parts: Vec<&str> = raw.split(['\\', '/']).collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return None;
    }
    Some(fold(&parts.join("\\")))
}

/// The key of a title path after `G:`: separators as `\`, `.` dropped, `..`
/// going up (never above the game folder, as the drive itself resolves it),
/// case folded. `None` for what no key can be (a stream, a device, bad UTF-16).
fn key_of_title_path(tail: &[u16]) -> Option<Vec<u16>> {
    let text = String::from_utf16(tail).ok()?;
    if text.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(fold(&parts.join("\\")))
}

/// Lower case, as UTF-16 (the launcher writes its keys with
/// `ToLowerInvariant`; both fold the letters a game path has the same way).
fn fold(text: &str) -> Vec<u16> {
    text.to_lowercase().encode_utf16().collect()
}

/// A host folder or file path, folded for a prefix test: `\` separators,
/// lower case, no `\\?\`, a folder ending in `\`.
fn folder_key(path: &str) -> Option<String> {
    let p = path.strip_prefix(r"\\?\").unwrap_or(path).replace('/', "\\").to_lowercase();
    if p.split('\\').any(|part| part == "..") {
        return None;
    }
    Some(if p.ends_with('\\') { p } else { p + "\\" })
}

/// A host path as NUL-terminated UTF-16; a long one gets `\\?\` (`\\?\UNC\`
/// for a share).
fn host_wide(path: &str) -> Vec<u16> {
    let plain = path.replace('/', "\\");
    let text = if plain.len() >= LONG && !plain.starts_with(r"\\?\") {
        match plain.strip_prefix(r"\\") {
            Some(share) => format!(r"\\?\UNC\{share}"),
            None => format!(r"\\?\{plain}"),
        }
    } else {
        plain
    };
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    const LIST: &str = r#"{
      "formato": 1,
      "gerado": "2026-12-09T09:00:00",
      "mods": [
        { "id": "carro", "nome": "Carro novo", "versao": "1.0", "raiz": "C:\\Users\\x\\FAVELA\\mods\\carro\\files" }
      ],
      "arquivos": {
        "x64\\vehicles.rpf": "C:\\Users\\x\\FAVELA\\mods\\carro\\files\\x64\\vehicles.rpf",
        "data\\fora.dat": "C:\\Windows\\system32\\fora.dat",
        "..\\sobe.dat": "C:\\Users\\x\\FAVELA\\mods\\carro\\files\\sobe.dat",
        "data\\sumiu.dat": "C:\\Users\\x\\FAVELA\\mods\\carro\\files\\data\\sumiu.dat",
        "data\\escapa.dat": "C:\\Users\\x\\FAVELA\\mods\\carro\\files\\..\\..\\..\\segredo.dat"
      }
    }"#;

    fn parsed() -> HashMap<Vec<u16>, Entry> {
        parse_list(LIST, |p| !p.to_string_lossy().contains("sumiu")).expect("list").0
    }

    #[test]
    fn only_clean_files_inside_a_mod_folder_are_kept() {
        let files = parsed();
        assert_eq!(files.len(), 1, "only vehicles.rpf survives");
        let e = files.get(&fold(r"x64\vehicles.rpf")).expect("kept");
        assert_eq!(String::from_utf16_lossy(&e.host[..e.host.len() - 1]), r"C:\Users\x\FAVELA\mods\carro\files\x64\vehicles.rpf");
        assert_eq!(e.host.last(), Some(&0));
    }

    #[test]
    fn title_paths_meet_the_keys() {
        let key = fold(r"x64\vehicles.rpf");
        for tail in [r"\x64\vehicles.rpf", r"x64/Vehicles.RPF", r"\\x64\.\vehicles.rpf", r"\data\..\x64\vehicles.rpf", r"\..\x64\vehicles.rpf"] {
            assert_eq!(key_of_title_path(&w(tail)), Some(key.clone()), "{tail}");
        }
        assert_eq!(key_of_title_path(&w(r"\x64\vehicles.rpf:stream")), None);
        assert_eq!(key_of_title_path(&w(r"\")), None);
        assert_ne!(key_of_title_path(&w(r"\x64\vehicles.rpf.bak")), Some(key));
    }

    #[test]
    fn list_keys_must_be_clean() {
        assert!(clean_list_key(r"data\a.dat").is_some());
        for bad in [r"..\a.dat", r"\a.dat", r"C:\a.dat", r"data\\a.dat", r"data\.\a.dat", "", r"a:b"] {
            assert!(clean_list_key(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn newer_or_broken_lists_are_refused() {
        assert!(parse_list(r#"{"formato": 2, "arquivos": {}}"#, |_| true).is_err());
        assert!(parse_list(r#"{"arquivos": {}}"#, |_| true).is_err());
        assert!(parse_list("not json", |_| true).is_err());
        assert!(parse_list(r#"{"formato": 1}"#, |_| true).is_err());
        let (files, mods) = parse_list(r#"{"formato": 1, "mods": [], "arquivos": {}}"#, |_| true).expect("empty list");
        assert!(files.is_empty() && mods.is_empty());
    }

    #[test]
    fn long_host_paths_get_the_verbatim_prefix() {
        let long = format!(r"C:\{}\a.dat", "m".repeat(300));
        let h = host_wide(&long);
        assert!(String::from_utf16_lossy(&h).starts_with(r"\\?\C:\"));
        let share = format!(r"\\server\share\{}\a.dat", "m".repeat(300));
        assert!(String::from_utf16_lossy(&host_wide(&share)).starts_with(r"\\?\UNC\server\share\"));
        assert_eq!(String::from_utf16_lossy(&host_wide(r"C:\a.dat")), "C:\\a.dat\0");
    }
}
