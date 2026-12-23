//! Native mod DLL/ASI loader for `larp`.
//!
//! - Built-in `mods\` loader: loads every `.dll` / `.asi` in `<larp-root>\mods`, `<exe-dir>\mods`,
//!   and `%LOCALAPPDATA%\larp\mods` (deduplicated by filename). Set `LARP_NO_MODS=1` to disable.
//!   The `.asi` files beside `ViceHook.dll` are left to ViceHook, which loads them itself,
//!   once it has loaded; if it fails to load, larp loads them as without it.
//!   (Ported from larpcity/larp 95974ea7, #2741, by VicO, 08/12, GPL-3.0-or-later.)
//! - Every file the loader sees gets one line under `larp_gpu::host`: loaded, failed (with the
//!   Windows error), left to its plugin host, or skipped as a file name already seen in an
//!   earlier folder.
//! - FAVELA (17/12): the same, per file, goes to the launcher's result file (`FAVELA_MODS_RESULT`,
//!   section `codigo`, `larp_hle::modules::mods_result`) for its "last game" badges; with
//!   `LARP_NO_MODS=1` the section says `desligado`. The log lines did not change.
//! - FAVELA (22/12), all off by default: `LARP_MODS_DIR` adds one more folder, read first (the
//!   launcher's own layer, so that nothing goes into the engine's or the game's folders);
//!   `LARP_MODS_DIR_ONLY=1` reads only that one; [`ORDER_FILE`] in it gives the load order;
//!   `LARP_MODS_MARK=1` names the file being loaded in the result file, so that a mod that takes
//!   the engine down while loading is known by name.
//!
//! FAVELA: the inherited MFG Unlocker loader (`LARP_MFG_UNLOCKER`, `LARP_MFG_UNLOCKER_DLL`) is
//! gone from here. Since 13/12 `LARP_MFG_UNLOCKER` is read only by `larp_gpu`'s `extras` module: the
//! unofficial MFG-Unlocker the player installed in the launcher ("Extras não oficiais", off by
//! default, never bundled), its SHA-256 checked, loaded on RTX 20/30/40 only (as skuza-oss/vodka does).
//! The `winmm.dll` proxy loader went with it, so larpcity/larp c3a4c820 (#2209) and 2cc0c6f9
//! (#3316), both inside that loader, have nothing to apply to here.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use larp_hle::modules::mods_result::{self, CodeResult};

/// In the `LARP_MODS_DIR` folder: file names, one a line, in the order they load.
/// The files it does not name come after, by name.
const ORDER_FILE: &str = "ordem-mods.txt";
/// A larger order file is not read.
const ORDER_MOST: u64 = 1 << 20;

/// The log target of the loader's lines: the product filter shows it.
const LOG: &str = "larp_gpu::host";

#[cfg(windows)]
fn load_library(path: &Path) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated UTF-16 path.
    let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
    if handle.is_null() {
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn load_library(_path: &Path) -> Result<(), u32> {
    Err(0)
}

/// Plugin hosts that load every `.asi` in their own folder themselves (lowercase
/// file names). ViceHook's `loadPlugins` loads each `*.asi` beside `ViceHook.dll`
/// from a copy in `%TEMP%`, so that Insert can reload them.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

/// What happened to one mod file in [`load_folders`].
#[derive(Debug, PartialEq, Eq)]
enum ModEvent {
    /// larp loaded it.
    Loaded(PathBuf),
    /// larp's `LoadLibraryW` failed with this Windows error.
    Failed(PathBuf, u32),
    /// An `.asi` beside a plugin host ([`ASI_HOSTS`]) that larp loaded: the
    /// host loads it. Loaded by larp as well, it would run twice (once from the
    /// mods folder, once from the host's copy), or fail with error 126 when it
    /// sorts before the host DLL it imports.
    LeftToHost { asi: PathBuf, host: PathBuf },
    /// A file whose name (case aside) was already seen in an earlier mods
    /// folder: not loaded, the earlier one wins.
    Duplicate { path: PathBuf, first: PathBuf },
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Loads the mods of `folders` (each one's `.dll` and `.asi` files, the
/// folders in search order) with `load`, by file name within a folder, a file
/// name already seen in an earlier folder skipped, and tells `event` what
/// happened to each. In a folder with a plugin host larp loads (one that is
/// not a duplicate of a host in an earlier folder), the `.asi` files wait for
/// the host's result: left to the host once it has loaded, else loaded by
/// larp after it, as without a host.
fn load_folders(
    folders: Vec<Vec<PathBuf>>,
    load: impl FnMut(&Path) -> Result<(), u32>,
    event: impl FnMut(ModEvent),
) {
    load_folders_in_order(folders, &[], load, event);
}

/// [`load_folders`], the first folder's files in `order` (lowercase file names)
/// before its other ones.
fn load_folders_in_order(
    folders: Vec<Vec<PathBuf>>,
    order: &[String],
    mut load: impl FnMut(&Path) -> Result<(), u32>,
    mut event: impl FnMut(ModEvent),
) {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
    // Lowercase file name -> the path that took it first.
    let mut seen: HashMap<String, PathBuf> = HashMap::new();
    let mut load_one = |path: PathBuf, event: &mut dyn FnMut(ModEvent)| -> bool {
        match load(&path) {
            Ok(()) => {
                event(ModEvent::Loaded(path));
                true
            }
            Err(code) => {
                event(ModEvent::Failed(path, code));
                false
            }
        }
    };
    for (index, mut files) in folders.into_iter().enumerate() {
        files.sort();
        if index == 0 && !order.is_empty() {
            // Stable: the files not in the list keep their name order, after.
            files.sort_by_key(|p| lower(p).and_then(|n| order.iter().position(|o| *o == n)).unwrap_or(usize::MAX));
        }
        let host = files
            .iter()
            .find(|p| lower(p).is_some_and(|n| ASI_HOSTS.contains(&n.as_str()) && !seen.contains_key(&n)))
            .cloned();
        let mut waiting: Vec<PathBuf> = Vec::new();
        let mut host_loaded = false;
        for path in files {
            let Some(name) = lower(&path) else { continue };
            if let Some(first) = seen.get(&name) {
                event(ModEvent::Duplicate { first: first.clone(), path });
                continue;
            }
            seen.insert(name, path.clone());
            if host.is_some() && has_ext(&path, "asi") {
                waiting.push(path);
            } else if host.as_ref() == Some(&path) {
                host_loaded = load_one(path, &mut event);
            } else {
                load_one(path, &mut event);
            }
        }
        for asi in waiting {
            match &host {
                Some(host) if host_loaded => event(ModEvent::LeftToHost { asi, host: host.clone() }),
                _ => {
                    load_one(asi, &mut event);
                }
            }
        }
    }
}

/// Reports one [`ModEvent`]: a line under [`LOG`] with the reason, and one on stderr.
fn report(event: ModEvent) {
    match event {
        ModEvent::Loaded(dll) => {
            let name = file_stem(&dll);
            tracing::info!(target: LOG, mod_name = %name, path = %dll.display(), "mods: loaded");
            eprintln!("Mod {name} loaded ({}).", dll.display());
        }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            tracing::warn!(
                target: LOG,
                mod_name = %name,
                path = %dll.display(),
                error = code,
                "mods: not loaded: LoadLibraryW failed with Windows error {code}"
            );
            eprintln!("Mod {name} did not load (Windows error {code}): running without it.");
        }
        ModEvent::LeftToHost { asi, host } => {
            let name = file_stem(&asi);
            let host_file = host.file_name().unwrap_or_default().to_string_lossy().into_owned();
            tracing::info!(
                target: LOG,
                mod_name = %name,
                path = %asi.display(),
                host = %host.display(),
                "mods: skipped: left to its plugin host {host_file}, which loads the .asi files beside it"
            );
            eprintln!("Mod {name}: left to {host_file}, which loads the .asi files beside it.");
        }
        ModEvent::Duplicate { path, first } => {
            let name = file_stem(&path);
            tracing::info!(
                target: LOG,
                mod_name = %name,
                path = %path.display(),
                first = %first.display(),
                "mods: skipped: the same file name was already taken from an earlier mods folder"
            );
            eprintln!("Mod {name}: skipped ({}), {} comes first.", path.display(), first.display());
        }
    }
}

/// The result file's word for one [`ModEvent`]: the file and what became of it.
fn code_result(event: &ModEvent) -> (&Path, CodeResult) {
    match event {
        ModEvent::Loaded(path) => (path.as_path(), CodeResult::Carregado),
        ModEvent::Failed(path, code) => (path.as_path(), CodeResult::Falhou(*code)),
        ModEvent::LeftToHost { asi, .. } => (asi.as_path(), CodeResult::DeixadoAoHost),
        ModEvent::Duplicate { path, .. } => (path.as_path(), CodeResult::Duplicado),
    }
}

/// Puts one [`ModEvent`] in the result file (nothing without `FAVELA_MODS_RESULT`).
fn registrar(event: &ModEvent) {
    let (path, result) = code_result(event);
    mods_result::codigo_arquivo(path, result);
}

/// A mods folder's identity for reading it once: its components, lowercase
/// (Windows file names ignore case; `C:\x\mods` and `c:\X\mods\` are one folder).
fn folder_key(dir: &Path) -> Vec<String> {
    dir.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect()
}

/// The mods folders to read, in order, from the variables' values: `extra` (`LARP_MODS_DIR`)
/// first, then `usual` unless `only` (`LARP_MODS_DIR_ONLY=1`). The flag says that `extra` is
/// the first folder. A relative `extra` is refused (`Err`), and with `only` nothing is read
/// then: the caller asked that the usual folders be left alone.
fn mod_dirs(extra: Option<PathBuf>, only: bool, usual: Vec<PathBuf>) -> (Vec<PathBuf>, bool, Result<(), PathBuf>) {
    let extra = extra.filter(|d| !d.as_os_str().is_empty());
    let (mut dirs, first, told) = match extra {
        Some(d) if d.is_absolute() => (vec![d], true, Ok(())),
        Some(d) => (Vec::new(), false, Err(d)),
        None => (Vec::new(), false, Ok(())),
    };
    if !only {
        dirs.extend(usual);
    }
    (dirs, first, told)
}

/// The lowercase file names of an order file's text: no path, no blank or `#` line.
fn read_order(text: &str) -> Vec<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains(['\\', '/', ':']))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Loads `.dll` and `.asi` mods from `<larp-root>\mods`, `<exe-dir>\mods`, and
/// `%LOCALAPPDATA%\larp\mods` ([`load_folders`]).
pub fn load_mods() {
    if std::env::var("LARP_NO_MODS").is_ok_and(|v| v.trim() == "1") {
        tracing::info!(target: LOG, "mods: LARP_NO_MODS=1, no native mod is loaded");
        mods_result::codigo_desligado();
        return;
    }
    mods_result::codigo_inicio();
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bin_dir) = exe.parent() {
            if let Some(root) = bin_dir.parent() {
                dirs.push(root.join("mods"));
            }
            dirs.push(bin_dir.join("mods"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("larp").join("mods"));
    }

    let on = |name: &str| std::env::var(name).is_ok_and(|v| v.trim() == "1");
    let only = on("LARP_MODS_DIR_ONLY");
    let (dirs, layer, told) = mod_dirs(std::env::var_os("LARP_MODS_DIR").map(PathBuf::from), only, dirs);
    if let Err(dir) = told {
        tracing::warn!(target: LOG, path = %dir.display(), "mods: LARP_MODS_DIR refused: not an absolute path");
    }
    let mut order = Vec::new();
    if layer {
        let file = dirs[0].join(ORDER_FILE);
        if std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= ORDER_MOST) {
            order = read_order(&std::fs::read_to_string(&file).unwrap_or_default());
        }
        tracing::info!(target: LOG, path = %dirs[0].display(), only, in_order = order.len(), "mods: own mods folder (LARP_MODS_DIR)");
    }
    let mark = on("LARP_MODS_MARK");

    // The same folder reached twice (the engine installed in `%LOCALAPPDATA%\larp\<dir>`, so its
    // root's `mods` is the user's folder too) is read once, case aside, as Windows names it.
    let mut read: HashSet<Vec<String>> = HashSet::new();
    let folders: Vec<Vec<PathBuf>> = dirs
        .iter()
        .filter(|dir| read.insert(folder_key(dir)))
        // (A folder that cannot be read keeps its place, empty: the order is the first one's.)
        .map(|dir| std::fs::read_dir(dir).ok())
        .map(|entries| {
            entries
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && (has_ext(p, "dll") || has_ext(p, "asi")))
                .collect()
        })
        .collect();

    let order: &[String] = if layer { &order } else { &[] };
    let load = |path: &Path| {
        if mark {
            mods_result::codigo_carregando(path);
        }
        load_library(path)
    };
    load_folders_in_order(folders, order, load, |e| {
        // FAVELA: a network mod makes this an online session (`LARP_RAIN_FIX` stays out of one).
        if let ModEvent::Loaded(path) = &e {
            larp_hle::rainfix::mod_loaded(&path.file_name().unwrap_or_default().to_string_lossy());
        }
        registrar(&e);
        report(e)
    });
    // The result file's files come in batches after the first few: the rest now.
    mods_result::codigo_fim();
}

#[cfg(test)]
mod load_folders_tests {
    // larpcity/larp 95974ea7 (#2741, VicO): the first eight tests; the
    // duplicate events are FAVELA's.
    use super::*;

    fn folder(dir: &str, files: &[&str]) -> Vec<PathBuf> {
        files.iter().map(|f| Path::new(dir).join(f)).collect()
    }

    /// Runs [`load_folders`] with a stand-in loader that fails with error 126
    /// for the file names in `failing`: the paths it was asked to load, in
    /// order, and the events.
    fn run(folders: Vec<Vec<PathBuf>>, failing: &[&str]) -> (Vec<PathBuf>, Vec<ModEvent>) {
        let mut asked = Vec::new();
        let mut events = Vec::new();
        load_folders(
            folders,
            |path| {
                asked.push(path.to_path_buf());
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if failing.iter().any(|f| f.eq_ignore_ascii_case(&name)) { Err(126) } else { Ok(()) }
            },
            |event| events.push(event),
        );
        (asked, events)
    }

    fn loaded(path: &str) -> ModEvent {
        ModEvent::Loaded(PathBuf::from(path))
    }

    fn left(asi: &str, host: &str) -> ModEvent {
        ModEvent::LeftToHost { asi: PathBuf::from(asi), host: PathBuf::from(host) }
    }

    fn duplicate(path: &str, first: &str) -> ModEvent {
        ModEvent::Duplicate { path: PathBuf::from(path), first: PathBuf::from(first) }
    }

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn the_order_file_orders_the_first_folder_only() {
        let layer = folder(r"C:\F\mods-camada", &["a.dll", "b.dll", "ViceHook.dll", "z.asi", "c.dll"]);
        let other = folder(r"C:\Larp\mods", &["y.dll", "x.dll"]);
        let order = read_order("\u{feff}vicehook.DLL\r\n# note\r\n\r\nC.dll\r\n..\\evil.dll\r\nx.dll\r\nmissing.dll\r\nb.dll\r\n");
        assert_eq!(order, ["vicehook.dll", "c.dll", "x.dll", "missing.dll", "b.dll"]);
        let mut asked = Vec::new();
        load_folders_in_order(
            vec![layer, other],
            &order,
            |p| {
                asked.push(p.to_path_buf());
                Ok(())
            },
            |_| {},
        );
        assert_eq!(
            asked,
            paths(&[
                r"C:\F\mods-camada\ViceHook.dll",
                r"C:\F\mods-camada\c.dll",
                r"C:\F\mods-camada\b.dll",
                r"C:\F\mods-camada\a.dll",
                r"C:\Larp\mods\x.dll",
                r"C:\Larp\mods\y.dll",
            ])
        );
    }

    #[test]
    fn without_the_new_variables_the_folders_are_the_usual_ones() {
        let usual = paths(&[r"C:\Larp\mods", r"C:\Larp\bin\mods"]);
        assert_eq!(mod_dirs(None, false, usual.clone()), (usual.clone(), false, Ok(())));
        assert_eq!(mod_dirs(Some(PathBuf::new()), false, usual.clone()), (usual.clone(), false, Ok(())));
        let layer = PathBuf::from(r"C:\F\mods-camada");
        assert_eq!(
            mod_dirs(Some(layer.clone()), false, usual.clone()),
            (vec![layer.clone(), usual[0].clone(), usual[1].clone()], true, Ok(()))
        );
        assert_eq!(mod_dirs(Some(layer.clone()), true, usual.clone()), (vec![layer], true, Ok(())));
        // Refused or missing with ONLY: nothing is loaded, never the usual folders.
        let relative = PathBuf::from("mods-camada");
        assert_eq!(mod_dirs(Some(relative.clone()), true, usual.clone()), (vec![], false, Err(relative.clone())));
        assert_eq!(mod_dirs(None, true, usual.clone()), (vec![], false, Ok(())));
        assert_eq!(mod_dirs(Some(relative.clone()), false, usual.clone()), (usual, false, Err(relative)));
    }

    #[test]
    fn asi_beside_a_loaded_vicehook_are_left_to_it_whatever_their_name_sorts_as() {
        // Kerosene.asi sorts before ViceHook.dll (it failed with 126); ViceMenu.asi,
        // which ships with ViceHook, sorts after it (it was loaded twice).
        let mods = folder(r"C:\Larp\mods", &["ViceMenu.asi", "ViceHook.dll", "Kerosene.asi"]);
        let (asked, events) = run(vec![mods], &[]);
        assert_eq!(asked, paths(&[r"C:\Larp\mods\ViceHook.dll"]));
        assert_eq!(
            events,
            [
                loaded(r"C:\Larp\mods\ViceHook.dll"),
                left(r"C:\Larp\mods\Kerosene.asi", r"C:\Larp\mods\ViceHook.dll"),
                left(r"C:\Larp\mods\ViceMenu.asi", r"C:\Larp\mods\ViceHook.dll"),
            ]
        );
    }

    #[test]
    fn when_vicehook_fails_to_load_larp_loads_the_asi_itself_as_before() {
        // ViceHook.dll missing a dependency (126): nothing will load its folder's
        // .asi, so larp tries each, after the host, as it did without a host.
        let mods = folder(r"C:\Larp\mods", &["ViceMenu.asi", "ViceHook.dll", "Trainer.asi"]);
        let (asked, events) = run(vec![mods], &["ViceHook.dll"]);
        assert_eq!(
            asked,
            paths(&[r"C:\Larp\mods\ViceHook.dll", r"C:\Larp\mods\Trainer.asi", r"C:\Larp\mods\ViceMenu.asi"])
        );
        assert_eq!(
            events,
            [
                ModEvent::Failed(PathBuf::from(r"C:\Larp\mods\ViceHook.dll"), 126),
                loaded(r"C:\Larp\mods\Trainer.asi"),
                loaded(r"C:\Larp\mods\ViceMenu.asi"),
            ]
        );
    }

    #[test]
    fn the_dlls_of_a_host_folder_still_load_in_name_order() {
        let mods = folder(r"C:\Larp\mods", &["zeta.dll", "Kerosene.asi", "ViceHook.dll", "alpha.dll"]);
        let (asked, _) = run(vec![mods], &[]);
        // Byte order, as before: upper case sorts before lower case.
        assert_eq!(
            asked,
            paths(&[r"C:\Larp\mods\ViceHook.dll", r"C:\Larp\mods\alpha.dll", r"C:\Larp\mods\zeta.dll"])
        );
    }

    #[test]
    fn the_host_is_found_whatever_its_case() {
        let mods = folder(r"C:\Larp\mods", &["vicehook.DLL", "Kerosene.ASI"]);
        let (_, events) = run(vec![mods], &[]);
        assert_eq!(
            events,
            [loaded(r"C:\Larp\mods\vicehook.DLL"), left(r"C:\Larp\mods\Kerosene.ASI", r"C:\Larp\mods\vicehook.DLL")]
        );
    }

    #[test]
    fn without_a_host_every_dll_and_asi_is_loaded_as_before() {
        let mods = folder(r"C:\Larp\mods", &["worldsmith.dll", "Trainer.asi"]);
        let (asked, events) = run(vec![mods], &["worldsmith.dll"]);
        assert_eq!(asked, paths(&[r"C:\Larp\mods\Trainer.asi", r"C:\Larp\mods\worldsmith.dll"]));
        assert_eq!(
            events,
            [loaded(r"C:\Larp\mods\Trainer.asi"), ModEvent::Failed(PathBuf::from(r"C:\Larp\mods\worldsmith.dll"), 126)]
        );
    }

    #[test]
    fn a_host_leaves_only_the_asi_of_its_own_folder() {
        // ViceHook loads the .asi beside it, not those of the other mods folders.
        let root = folder(r"C:\Larp\mods", &["ViceHook.dll", "Kerosene.asi", "helper.dll"]);
        let local = folder(r"C:\Users\me\AppData\Local\larp\mods", &["Other.asi"]);
        let (_, events) = run(vec![root, local], &[]);
        assert_eq!(
            events,
            [
                loaded(r"C:\Larp\mods\ViceHook.dll"),
                loaded(r"C:\Larp\mods\helper.dll"),
                left(r"C:\Larp\mods\Kerosene.asi", r"C:\Larp\mods\ViceHook.dll"),
                loaded(r"C:\Users\me\AppData\Local\larp\mods\Other.asi"),
            ]
        );
    }

    #[test]
    fn a_duplicate_host_larp_skips_does_not_leave_its_folders_asi() {
        // The second ViceHook.dll is skipped as a duplicate, so it loads nothing:
        // the .asi beside it is loaded by larp.
        let root = folder(r"C:\Larp\mods", &["ViceHook.dll"]);
        let bin = folder(r"C:\Larp\bin\mods", &["ViceHook.dll", "Plugin.asi"]);
        let (asked, events) = run(vec![root, bin], &[]);
        assert_eq!(asked, paths(&[r"C:\Larp\mods\ViceHook.dll", r"C:\Larp\bin\mods\Plugin.asi"]));
        assert_eq!(
            events,
            [
                loaded(r"C:\Larp\mods\ViceHook.dll"),
                loaded(r"C:\Larp\bin\mods\Plugin.asi"),
                duplicate(r"C:\Larp\bin\mods\ViceHook.dll", r"C:\Larp\mods\ViceHook.dll"),
            ]
        );
    }

    #[test]
    fn a_file_name_seen_in_an_earlier_folder_is_skipped() {
        let root = folder(r"C:\Larp\mods", &["ViceHook.dll", "Kerosene.asi"]);
        let local = folder(r"C:\Users\me\AppData\Local\larp\mods", &["kerosene.asi", "worldsmith.dll"]);
        let (asked, events) = run(vec![root, local], &[]);
        assert_eq!(
            asked,
            paths(&[r"C:\Larp\mods\ViceHook.dll", r"C:\Users\me\AppData\Local\larp\mods\worldsmith.dll"])
        );
        // The order of the events: the root folder's (host, then its .asi), then the local one's.
        assert_eq!(
            events,
            [
                loaded(r"C:\Larp\mods\ViceHook.dll"),
                left(r"C:\Larp\mods\Kerosene.asi", r"C:\Larp\mods\ViceHook.dll"),
                duplicate(r"C:\Users\me\AppData\Local\larp\mods\kerosene.asi", r"C:\Larp\mods\Kerosene.asi"),
                loaded(r"C:\Users\me\AppData\Local\larp\mods\worldsmith.dll"),
            ]
        );
    }

    #[test]
    fn every_file_seen_gets_exactly_one_event() {
        // The launcher's <engine>\mods with ViceHook, the bin folder with a copy
        // and a standalone trainer, and the user's folder: nothing goes unreported.
        let root = folder(r"C:\Larp\mods", &["ViceHook.dll", "ViceMenu.asi", "Kerosene.asi", "worldsmith.dll"]);
        let bin = folder(r"C:\Larp\bin\mods", &["VICEMENU.asi", "Trainer.asi"]);
        let local = folder(r"C:\Users\me\AppData\Local\larp\mods", &["worldsmith.dll", "broken.dll"]);
        let total = root.len() + bin.len() + local.len();
        let (asked, events) = run(vec![root, bin, local], &["broken.dll"]);
        assert_eq!(events.len(), total);
        assert_eq!(
            asked,
            paths(&[
                r"C:\Larp\mods\ViceHook.dll",
                r"C:\Larp\mods\worldsmith.dll",
                r"C:\Larp\bin\mods\Trainer.asi",
                r"C:\Users\me\AppData\Local\larp\mods\broken.dll",
            ])
        );
        let skipped = events
            .iter()
            .filter(|e| matches!(e, ModEvent::Duplicate { .. } | ModEvent::LeftToHost { .. }))
            .count();
        assert_eq!(skipped, 4);
    }

    /// The loader before 95974ea7 (favela/0615): every folder's files sorted,
    /// a file name (case aside) taken by the first folder that has it, all
    /// loaded in that order.
    fn old_order(folders: &[Vec<PathBuf>]) -> Vec<PathBuf> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        for files in folders {
            let mut found = files.clone();
            found.sort();
            for path in found {
                if let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()) {
                    if seen.insert(name) {
                        out.push(path);
                    }
                }
            }
        }
        out
    }

    #[test]
    fn without_a_host_the_loads_are_the_old_loaders() {
        // FAVELA: no ViceHook.dll in a folder (names that only look like it
        // included), so nothing may change from favela/0615: the same files
        // asked in the same order, and nothing left to a host.
        let cases: Vec<Vec<Vec<PathBuf>>> = vec![
            vec![],
            vec![folder(r"C:\Larp\mods", &[])],
            vec![folder(r"C:\Larp\mods", &["b.asi", "A.dll", "a.asi", "Z.ASI", "c.DLL"])],
            vec![
                folder(r"C:\Larp\mods", &["Trainer.asi", "worldsmith.dll"]),
                folder(r"C:\Larp\bin\mods", &["TRAINER.ASI", "extra.asi", "ViceHook.asi"]),
                folder(r"C:\Users\me\AppData\Local\larp\mods", &["Worldsmith.DLL", "ViceHook64.dll", "late.dll"]),
            ],
            vec![
                folder(r"C:\Larp\bin\mods", &["ViceHooks.dll", "vicehook.dl", "ViceMenu.asi"]),
                folder(r"C:\Users\me\AppData\Local\larp\mods", &["vicemenu.asi", "Kerosene.asi"]),
            ],
        ];
        for folders in cases {
            let expected = old_order(&folders);
            let (asked, events) = run(folders.clone(), &["late.dll"]);
            assert_eq!(asked, expected, "{folders:?}");
            assert!(!events.iter().any(|e| matches!(e, ModEvent::LeftToHost { .. })), "{events:?}");
            let tried = events.iter().filter(|e| matches!(e, ModEvent::Loaded(_) | ModEvent::Failed(..))).count();
            assert_eq!(tried, expected.len());
        }
    }

    #[test]
    fn with_a_loaded_host_larp_loads_no_file_name_twice_and_none_of_its_asi() {
        // FAVELA: the launcher's ViceHook folder between two others: larp asks
        // for each file name once at most, and never for an .asi beside the host.
        let root = folder(r"C:\Larp\mods", &["Trainer.asi", "helper.dll"]);
        let bin = folder(r"C:\Larp\bin\mods", &["ViceMenu.asi", "ViceHook.dll", "Kerosene.asi", "TRAINER.asi", "x.dll"]);
        let local = folder(r"C:\Users\me\AppData\Local\larp\mods", &["kerosene.ASI", "Own.asi"]);
        let (asked, _) = run(vec![root, bin, local], &[]);
        let mut names: Vec<String> =
            asked.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_ascii_lowercase()).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count, "{asked:?}");
        assert!(!asked.iter().any(|p| p.starts_with(r"C:\Larp\bin\mods") && has_ext(p, "asi")), "{asked:?}");
        assert_eq!(
            asked,
            paths(&[
                r"C:\Larp\mods\Trainer.asi",
                r"C:\Larp\mods\helper.dll",
                r"C:\Larp\bin\mods\ViceHook.dll",
                r"C:\Larp\bin\mods\x.dll",
                r"C:\Users\me\AppData\Local\larp\mods\Own.asi",
            ])
        );
    }

    #[test]
    fn cada_evento_vira_uma_linha() {
        // Every file the loader sees, whatever became of it, is one entry of
        // the result file, with the same path and the matching word.
        let root = folder(r"C:\Larp\mods", &["ViceHook.dll", "Kerosene.asi", "broken.dll"]);
        let local = folder(r"C:\Users\me\AppData\Local\larp\mods", &["kerosene.asi", "own.dll"]);
        let total = root.len() + local.len();
        let mut lines: Vec<(PathBuf, CodeResult)> = Vec::new();
        load_folders(
            vec![root, local],
            |path| if path.ends_with("broken.dll") { Err(126) } else { Ok(()) },
            |event| {
                let (path, result) = code_result(&event);
                lines.push((path.to_path_buf(), result));
            },
        );
        assert_eq!(lines.len(), total);
        assert_eq!(
            lines,
            [
                (PathBuf::from(r"C:\Larp\mods\ViceHook.dll"), CodeResult::Carregado),
                (PathBuf::from(r"C:\Larp\mods\broken.dll"), CodeResult::Falhou(126)),
                (PathBuf::from(r"C:\Larp\mods\Kerosene.asi"), CodeResult::DeixadoAoHost),
                (PathBuf::from(r"C:\Users\me\AppData\Local\larp\mods\kerosene.asi"), CodeResult::Duplicado),
                (PathBuf::from(r"C:\Users\me\AppData\Local\larp\mods\own.dll"), CodeResult::Carregado),
            ]
        );
    }

    #[test]
    fn no_mods_grava_desligado() {
        let dir = std::env::temp_dir().join(format!("favela-mods-desligado-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let result = dir.join("favela.log.mods.json");
        let _env = mods_result::TEST_ENV.lock().unwrap_or_else(|p| p.into_inner());
        mods_result::reset_for_tests();
        // SAFETY: the tests that set these two variables hold `TEST_ENV`; only
        // this test sets them here, and it unsets them.
        unsafe {
            std::env::set_var("LARP_NO_MODS", "1");
            std::env::set_var(mods_result::ENV, &result);
        }
        load_mods();
        unsafe {
            std::env::remove_var("LARP_NO_MODS");
            std::env::remove_var(mods_result::ENV);
        }
        mods_result::reset_for_tests();
        let text = std::fs::read_to_string(&result).expect("the result file is written");
        assert!(text.starts_with("{\"formato\":1"), "{text}");
        assert!(text.contains(r#""codigo":{"estado":"desligado","arquivos":[]}"#), "{text}");
        assert!(!text.contains("\"dados\""), "the list is the overlay's to report: {text}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no .tmp left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_igual_ao_de_antes() {
        // The launcher's older versions and the tools read these lines: they
        // stay word for word.
        let source = include_str!("mods.rs").split("#[cfg(test)]").next().unwrap();
        for text in [
            r#"tracing::info!(target: LOG, mod_name = %name, path = %dll.display(), "mods: loaded");"#,
            r#"eprintln!("Mod {name} loaded ({}).", dll.display());"#,
            r#""mods: not loaded: LoadLibraryW failed with Windows error {code}""#,
            r#"eprintln!("Mod {name} did not load (Windows error {code}): running without it.");"#,
            r#""mods: skipped: left to its plugin host {host_file}, which loads the .asi files beside it""#,
            r#"eprintln!("Mod {name}: left to {host_file}, which loads the .asi files beside it.");"#,
            r#""mods: skipped: the same file name was already taken from an earlier mods folder""#,
            r#"eprintln!("Mod {name}: skipped ({}), {} comes first.", path.display(), first.display());"#,
            r#"tracing::info!(target: LOG, "mods: LARP_NO_MODS=1, no native mod is loaded");"#,
        ] {
            assert_eq!(source.matches(text).count(), 1, "{text}");
        }
        // Each event is still reported, after it is put in the result file,
        // and what waits of the result file is written once the loader is done.
        let source = source.replace("\r\n", "\n");
        assert_eq!(source.matches("registrar(&e);\n        report(e)\n    });\n").count(), 1);
        assert_eq!(source.matches("mods_result::codigo_fim();").count(), 1);
    }

    #[test]
    fn a_folder_is_one_folder_whatever_its_case_or_trailing_separator() {
        assert_eq!(folder_key(Path::new(r"C:\Users\Me\AppData\Local\larp\mods")), folder_key(Path::new(r"c:\users\me\appdata\local\LARP\mods\")));
        assert_ne!(folder_key(Path::new(r"C:\Larp\mods")), folder_key(Path::new(r"C:\Larp\bin\mods")));
    }
}
