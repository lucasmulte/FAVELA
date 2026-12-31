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

use super::json::{self, Value};

use super::mods_result::{self, ModCount};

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
        Ok(Parsed { files, names: mods, counts }) => {
            mods_result::dados_usada(counts);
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
            mods_result::dados_recusada(&why);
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

/// The mod's file for a path as the title spells it to Windows (`G:\\…`, `\\\\?\\G:\\…`), with its end. Only for reads.
pub(crate) fn for_reading(path: &[u16]) -> Option<Vec<u16>> {
    if !ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    const PREFIXES: [&str; 3] = ["\\??\\", "\\\\?\\", "\\?\\"];
    let bare = PREFIXES.iter().find_map(|p| path.strip_prefix(&p.encode_utf16().collect::<Vec<_>>()[..])).unwrap_or(path);
    match bare {
        [letter, colon, tail @ ..] if (*letter == u16::from(b'g') || *letter == u16::from(b'G')) && *colon == u16::from(b':') => lookup(tail),
        _ => None,
    }
}

/// A list read and checked.
struct Parsed {
    /// Game path key -> the mod's file.
    files: HashMap<Vec<u16>, Entry>,
    /// `nome versao` of each mod, for the log.
    names: Vec<String>,
    /// Per mod, in the list's order: files kept and skipped (the result file).
    counts: Vec<ModCount>,
}

/// Reasons a file of the list is skipped (the result file; the log keeps its
/// own English lines).
const WHY_OUTSIDE: &str = "fora da pasta do mod";
const WHY_BAD_GAME_PATH: &str = "caminho do jogo inválido";
const WHY_GONE: &str = "o arquivo do mod sumiu";

/// The list's map, checked: each key a clean relative path, each value an
/// existing file inside the folder of a mod the list names.
fn read_list(list: &Path) -> Result<Parsed, String> {
    let size = std::fs::metadata(list).map_err(|e| format!("cannot read it ({e})"))?.len();
    if size > MOST_LIST_BYTES {
        return Err(format!("too large ({size} bytes)"));
    }
    let text = std::fs::read_to_string(list).map_err(|e| format!("cannot read it ({e})"))?;
    parse_list(text.trim_start_matches('\u{feff}'), |p| p.is_file())
}

/// [`read_list`] on the text; `exists` says whether a mod's file is there
/// (a test answers it without files).
fn parse_list(text: &str, exists: impl Fn(&Path) -> bool) -> Result<Parsed, String> {
    let root = json::parse(text).ok_or("not JSON")?;
    match root.get("formato").and_then(Value::as_f64) {
        Some(f) if f <= FORMAT => {}
        Some(f) => return Err(format!("format {f} is newer than this engine reads ({FORMAT})")),
        None => return Err("no format".into()),
    }
    // The folders of the mods that are on: a file outside them is refused.
    let mut roots = Vec::new();
    let mut names = Vec::new();
    // Per mod: its root as written (folded, `..` kept) to tell whose a file is.
    let mut owners: Vec<Option<String>> = Vec::new();
    let mut counts = Vec::new();
    if let Some(Value::Arr(mods)) = root.get("mods") {
        for m in mods {
            let raiz = m.get("raiz").and_then(Value::as_str);
            if let Some(r) = raiz
                && let Some(folded) = folder_key(r)
            {
                roots.push(folded);
            }
            owners.push(raiz.map(owner_key));
            let name = m.get("nome").and_then(Value::as_str).unwrap_or("?");
            let version = m.get("versao").and_then(Value::as_str).unwrap_or("");
            names.push(if version.is_empty() { name.to_owned() } else { format!("{name} {version}") });
            counts.push(ModCount {
                id: m.get("id").and_then(Value::as_str).unwrap_or("").to_owned(),
                nome: name.to_owned(),
                ..ModCount::default()
            });
        }
    }
    let Some(Value::Obj(members)) = root.get("arquivos") else {
        return Err("no file map".into());
    };
    let mut files = HashMap::with_capacity(members.len());
    // Key -> the mod counted for it (the result file's counts only).
    let mut counted_for: HashMap<Vec<u16>, usize> = HashMap::new();
    for (game, value) in members {
        let host = value.as_str();
        let owner = host.and_then(|h| owner_of(&owners, h));
        let mut skip = |why: &str| {
            if let Some(i) = owner {
                counts[i].skip(format!("{game}: {why}"));
            }
        };
        let Some(key) = clean_list_key(game) else {
            tracing::warn!(file = %game, "mods: a game path in the list is not a clean relative path; skipped");
            skip(WHY_BAD_GAME_PATH);
            continue;
        };
        let Some(host) = host else { continue };
        let host_path = PathBuf::from(host);
        let inside = folder_key(host).is_some_and(|h| roots.iter().any(|r| h.starts_with(r.as_str())));
        if !host_path.is_absolute() || !inside {
            tracing::warn!(file = %game, mod_file = %host, "mods: the mod's file is not inside a mod that is on; skipped");
            skip(WHY_OUTSIDE);
            continue;
        }
        if !exists(&host_path) {
            tracing::warn!(file = %game, mod_file = %host, "mods: the mod's file is gone; the game's own is read");
            skip(WHY_GONE);
            continue;
        }
        if let Some(i) = owner {
            counts[i].aceitos = counts[i].aceitos.saturating_add(1);
        }
        // Two game paths that fold to one key (`X64\a.rpf`, `x64\a.rpf`): the
        // later one is read, so the earlier one's mod no longer counts it.
        let replaced = match owner {
            Some(i) => counted_for.insert(key.clone(), i),
            None => counted_for.remove(&key),
        };
        if let Some(j) = replaced {
            counts[j].aceitos = counts[j].aceitos.saturating_sub(1);
        }
        files.insert(key, Entry { host: host_wide(host), game: game.clone(), told: AtomicBool::new(false) });
    }
    Ok(Parsed { files, names, counts })
}

/// A host path folded to tell which mod a file of the list came from: as
/// [`folder_key`], but `..` kept (a file that climbs out of its mod is still
/// that mod's, and is counted against it).
fn owner_key(path: &str) -> String {
    let p = path.strip_prefix(r"\\?\").unwrap_or(path).replace('/', "\\").to_lowercase();
    if p.ends_with('\\') { p } else { p + "\\" }
}

/// The mod (index in the list) a file of the list came from, for the result
/// file's counts only (what the game reads is decided by `roots` alone): the
/// mod whose `raiz` is the longest prefix of the file's path; else the one
/// whose own folder (the parent of `raiz`) is; else, with one mod on, that
/// mod (the launcher puts only files of mods that are on in the list).
fn owner_of(owners: &[Option<String>], host: &str) -> Option<usize> {
    let file = owner_key(host);
    let file = file.trim_end_matches('\\');
    longest_owner(owners, file, |r| Some(r.to_owned()))
        .or_else(|| {
            longest_owner(owners, file, |r| {
                let parent = r.trim_end_matches('\\').rsplit_once('\\')?.0;
                (!parent.is_empty()).then(|| format!("{parent}\\"))
            })
        })
        .or_else(|| (owners.len() == 1).then_some(0))
}

/// The mod whose prefix (`prefix_of` its folded `raiz`) is the longest one
/// `file` starts with.
fn longest_owner(owners: &[Option<String>], file: &str, prefix_of: impl Fn(&str) -> Option<String>) -> Option<usize> {
    owners
        .iter()
        .enumerate()
        .filter_map(|(i, o)| Some((i, prefix_of(o.as_deref()?)?)))
        .filter(|(_, p)| file.starts_with(p.as_str()))
        .max_by_key(|(_, p)| p.len())
        .map(|(i, _)| i)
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
        parse_list(LIST, |p| !p.to_string_lossy().contains("sumiu")).expect("list").files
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
        let Parsed { files, names, counts } =
            parse_list(r#"{"formato": 1, "mods": [], "arquivos": {}}"#, |_| true).expect("empty list");
        assert!(files.is_empty() && names.is_empty() && counts.is_empty());
    }

    const TWO: &str = r#"{
      "formato": 1,
      "mods": [
        { "id": "carro", "nome": "Carro novo", "versao": "1.0", "raiz": "C:\\FAVELA\\mods\\carro\\files" },
        { "id": "carro-extra", "nome": "Carro extra", "raiz": "C:\\FAVELA\\mods\\carro-extra\\files" },
        { "nome": "Sem id", "raiz": "C:\\FAVELA\\mods\\semid\\files" }
      ],
      "arquivos": {
        "x64\\a.rpf": "C:\\FAVELA\\mods\\carro\\files\\x64\\a.rpf",
        "x64\\b.rpf": "C:\\FAVELA\\mods\\carro\\files\\x64\\b.rpf",
        "x64\\c.rpf": "C:\\FAVELA\\mods\\carro-extra\\files\\x64\\c.rpf",
        "data\\fora.dat": "C:\\FAVELA\\mods\\carro-extra\\fora.dat",
        "data\\escapa.dat": "C:\\FAVELA\\mods\\carro\\files\\..\\..\\segredo.dat",
        "..\\sobe.dat": "C:\\FAVELA\\mods\\carro-extra\\files\\sobe.dat",
        "data\\sumiu.dat": "C:\\FAVELA\\mods\\carro\\files\\data\\sumiu.dat",
        "data\\ninguem.dat": "C:\\Windows\\system32\\ninguem.dat"
      }
    }"#;

    fn two() -> Parsed {
        parse_list(TWO, |p| !p.to_string_lossy().contains("sumiu")).expect("list")
    }

    #[test]
    fn conta_por_mod_aceitos_e_pulados() {
        let p = two();
        assert_eq!(p.files.len(), 3);
        assert_eq!(p.counts.len(), 3, "one count per mod, in the list's order");
        let carro = &p.counts[0];
        assert_eq!((carro.aceitos, carro.pulados), (2, 2));
        let mut why = carro.motivos.clone();
        why.sort();
        assert_eq!(why, [r"data\escapa.dat: fora da pasta do mod", r"data\sumiu.dat: o arquivo do mod sumiu"]);
        let extra = &p.counts[1];
        assert_eq!((extra.aceitos, extra.pulados), (1, 2));
        let mut why = extra.motivos.clone();
        why.sort();
        assert_eq!(why, [r"..\sobe.dat: caminho do jogo inválido", r"data\fora.dat: fora da pasta do mod"]);
        // A file of nobody's (system32, with three mods on) is counted against none.
        let sem_id = &p.counts[2];
        assert_eq!((sem_id.aceitos, sem_id.pulados), (0, 0));
        let total: u32 = p.counts.iter().map(|c| c.aceitos + c.pulados).sum();
        assert_eq!(total, 7);
    }

    #[test]
    fn id_lido_da_lista() {
        let p = two();
        let ids: Vec<&str> = p.counts.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["carro", "carro-extra", ""]);
        let nomes: Vec<&str> = p.counts.iter().map(|c| c.nome.as_str()).collect();
        assert_eq!(nomes, ["Carro novo", "Carro extra", "Sem id"]);
        assert_eq!(p.names, ["Carro novo 1.0", "Carro extra", "Sem id"], "the log's names did not change");
    }

    #[test]
    fn one_mod_on_owns_the_files_it_cannot_place() {
        let p = parse_list(LIST, |p| !p.to_string_lossy().contains("sumiu")).expect("list");
        assert_eq!(p.counts.len(), 1);
        assert_eq!(p.counts[0].id, "carro");
        assert_eq!((p.counts[0].aceitos, p.counts[0].pulados), (1, 4));
    }

    #[test]
    fn chave_repetida_conta_uma_vez() {
        let text = r#"{"formato":1,
          "mods":[{"id":"a","nome":"A","raiz":"C:\\m\\a\\files"},{"id":"b","nome":"B","raiz":"C:\\m\\b\\files"}],
          "arquivos":{"X64\\a.rpf":"C:\\m\\a\\files\\x64\\a.rpf","x64\\A.RPF":"C:\\m\\b\\files\\x64\\a.rpf"}}"#;
        let p = parse_list(text, |_| true).expect("list");
        assert_eq!(p.files.len(), 1, "one key");
        let kept: Vec<(u32, u32)> = p.counts.iter().map(|c| (c.aceitos, c.pulados)).collect();
        assert_eq!(kept, [(0, 0), (1, 0)], "the later one is read and only it counts");
    }

    #[test]
    fn many_reasons_are_cut_but_counted() {
        let mut text = String::from(r#"{"formato":1,"mods":[{"id":"m","nome":"M","raiz":"C:\\m\\files"}],"arquivos":{"#);
        for i in 0..30 {
            if i > 0 {
                text.push(',');
            }
            text.push_str(&format!(r#""d\\{i}.dat":"C:\\m\\files\\d\\{i}.dat""#));
        }
        text.push_str("}}");
        let p = parse_list(&text, |_| false).expect("list");
        assert_eq!(p.counts[0].pulados, 30);
        assert_eq!(p.counts[0].motivos.len(), mods_result::MOST_REASONS);
    }

    /// Sets the two variables, runs [`load_from_env`] on a refused list and
    /// gives back the result file's text. Only with a list that is refused, so
    /// the overlay of this test process stays empty.
    fn refused_run(name: &str, list_text: &str) -> String {
        let dir = std::env::temp_dir().join(format!("favela-overlay-result-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let list = dir.join("mods-ativos.json");
        let result = dir.join("favela.log.mods.json");
        std::fs::write(&list, list_text).unwrap();
        let _env = mods_result::TEST_ENV.lock().unwrap_or_else(|p| p.into_inner());
        mods_result::reset_for_tests();
        // SAFETY: the tests that set these two variables (or report to the
        // result file) hold `TEST_ENV`, and this one unsets them.
        unsafe {
            std::env::set_var(ENV, &list);
            std::env::set_var(mods_result::ENV, &result);
        }
        let n = load_from_env();
        unsafe {
            std::env::remove_var(ENV);
            std::env::remove_var(mods_result::ENV);
        }
        mods_result::reset_for_tests();
        assert_eq!(n, 0);
        let text = std::fs::read_to_string(&result).expect("the result file is written");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 2, "no .tmp left: {left:?}");
        let _ = std::fs::remove_dir_all(&dir);
        text
    }

    #[test]
    fn lista_recusada_vira_estado_recusada() {
        for (name, list, why) in [
            ("nojson", "not json", "not JSON"),
            ("format2", r#"{"formato": 2, "arquivos": {}}"#, "format 2 is newer than this engine reads (1)"),
        ] {
            let text = refused_run(name, list);
            let v = json::parse(&text).expect("JSON");
            let d = v.get("dados").expect("dados");
            assert_eq!(d.get("estado").and_then(Value::as_str), Some("recusada"), "{text}");
            assert_eq!(d.get("motivo").and_then(Value::as_str), Some(why), "{text}");
            assert!(v.get("codigo").is_none(), "the native loader is not the overlay's to report");
        }
        assert!(!ACTIVE.load(Ordering::Acquire) && OVERLAY.get().is_none());
    }

    #[test]
    fn log_igual_ao_de_antes() {
        // The launcher's older versions and the tools read these lines: they
        // stay word for word.
        let source = include_str!("mod_overlay.rs").split("#[cfg(test)]").next().unwrap();
        for line in [
            r#"tracing::info!(name = %name, "mods: on");"#,
            r#"tracing::info!(files = n, mods = mods.len(), "mods: the game reads these files from the mods");"#,
            r#"tracing::warn!(list = %Path::new(&list).display(), %why, "mods: the list is not used; the game reads only its own files");"#,
            r#"tracing::info!(file = %entry.game, "mods: the game reads a mod's file");"#,
            r#"tracing::warn!(file = %game, "mods: a game path in the list is not a clean relative path; skipped");"#,
            r#"tracing::warn!(file = %game, mod_file = %host, "mods: the mod's file is not inside a mod that is on; skipped");"#,
            r#"tracing::warn!(file = %game, mod_file = %host, "mods: the mod's file is gone; the game's own is read");"#,
        ] {
            assert_eq!(source.matches(line).count(), 1, "{line}");
        }
        // The names in the log: `nome versao`, as before.
        assert_eq!(two().names[0], "Carro novo 1.0");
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
