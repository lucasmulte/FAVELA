//! FAVELA (22/12): the data a title left under the id zero, brought to its
//! own id by copy. Design and tests only: nothing calls [`recover`] yet.
//!
//! The title's id comes from `MicrosoftGame.config` beside its executable
//! (`runtime::Title::from_manifest`); with the file missing, not readable at
//! that moment, or without a `Game/TitleId` in hexadecimal, the id is 0 and
//! the saves, the settings and the storage of that run go under
//! `<data>\00000000`. A later run that reads the id sees none of it. Taking
//! the id from somewhere else (the known build) without bringing that folder
//! along would hide the saves of who plays so today.
//!
//! What [`recover`] does, once the id is known and not zero:
//!
//! - nothing under `00000000` is ever written, moved, renamed or removed: its
//!   files are only opened to be read;
//! - `saves` is brought only where the title's own id has no save at all (no
//!   file under its `saves`); with saves on both sides nothing is merged, and
//!   the answer says so, for the launcher to tell the player;
//! - the copy is made in a folder of its own beside the place (`saves.zero-new`),
//!   every file then read again and compared with its original, and only a
//!   whole, equal copy takes the name `saves`, by one rename: a run killed in
//!   the middle leaves no half-made `saves`, and the next run starts over;
//! - an empty `saves` already there is kept, under another name
//!   (`saves.zero-empty`), not removed;
//! - links and junctions are not followed, on either side;
//! - `settings.ini` and `storage` come too, each only where the title's own
//!   id has none (no file is ever written over);
//! - a note (`zero-recovered.json`) beside the saves says where they came
//!   from, how many files and bytes, and when.
//!
//! The idea of bringing the zero folder along is skuza-oss/vodka's (14ba971,
//! GPL-3.0); the staged, compared copy and the rules above are ours.

use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

/// The folder of the id zero under the data folder.
const ZERO: &str = "00000000";
/// The copy while it is made and compared, beside the place it is for.
const STAGED: &str = "zero-new";
/// What an empty folder found in the place is renamed to.
const EMPTY: &str = "zero-empty";
/// The note left beside the saves brought.
const NOTE: &str = "zero-recovered.json";

/// What became of the data under the id zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to bring: the id is zero, or there is no save under the id zero.
    Nothing,
    /// The saves were brought (so many files and bytes), with what else came.
    Brought { files: u64, bytes: u64, settings: bool, storage: bool },
    /// Saves under both ids: nothing was touched; the player is to be told.
    Both { zero_files: u64 },
}

/// What a path is, links and junctions told apart (never followed).
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Missing,
    File,
    Folder,
    Link,
}

fn kind(path: &Path) -> io::Result<Kind> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Kind::Missing),
        Err(e) => return Err(e),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        // A junction or any other reparse point, which need not be a symbolic link.
        if meta.file_attributes() & 0x400 != 0 {
            return Ok(Kind::Link);
        }
    }
    Ok(if meta.file_type().is_symlink() {
        Kind::Link
    } else if meta.is_dir() {
        Kind::Folder
    } else {
        Kind::File
    })
}

/// The files under `dir`, each as its path from there, sorted; links are left out.
fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    fn walk(dir: &Path, from: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            match kind(&path)? {
                Kind::File => out.push(path.strip_prefix(from).unwrap_or(&path).to_owned()),
                Kind::Folder => walk(&path, from, out)?,
                Kind::Link | Kind::Missing => {}
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    if kind(dir)? == Kind::Folder {
        walk(dir, dir, &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// Copies `from` to `to`, which must not exist, flushed; the bytes copied.
fn copy_new(from: &Path, to: &Path) -> io::Result<u64> {
    let mut input = std::fs::File::open(from)?;
    let mut output = std::fs::File::create_new(to)?;
    let bytes = io::copy(&mut input, &mut output)?;
    output.flush()?;
    output.sync_all()?;
    Ok(bytes)
}

/// Whether the two files hold the same bytes.
fn same(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let n = a.read(&mut left)?;
        if n == 0 {
            return Ok(b.read(&mut right)? == 0);
        }
        b.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

/// `name` with `.suffix` (and `-2`, `-3`... if taken) beside `place`: a path not in use.
fn beside(place: &Path, suffix: &str) -> io::Result<PathBuf> {
    let name = place.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for n in 1..1000 {
        let tried = place.with_file_name(if n == 1 { format!("{name}.{suffix}") } else { format!("{name}.{suffix}-{n}") });
        if kind(&tried)? == Kind::Missing {
            return Ok(tried);
        }
    }
    Err(io::Error::other("no free name beside the place"))
}

/// Brings the folder `from` to `place`, which holds no file: copied in a
/// folder of its own beside it, compared file by file, then renamed into
/// place. The files and bytes brought. `from` is only read.
fn bring_folder(from: &Path, place: &Path) -> io::Result<(u64, u64)> {
    let list = files(from)?;
    // What an earlier run left half made is ours: started over.
    let staged = place.with_file_name(format!("{}.{STAGED}", place.file_name().unwrap_or_default().to_string_lossy()));
    match kind(&staged)? {
        Kind::Missing => {}
        Kind::Folder => std::fs::remove_dir_all(&staged)?,
        _ => return Err(io::Error::other("the copy's own name is taken by something that is not a folder")),
    }
    std::fs::create_dir_all(&staged)?;
    let mut bytes = 0;
    for file in &list {
        let to = staged.join(file);
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        bytes += copy_new(&from.join(file), &to)?;
    }
    // Read again, each against its original; and nothing more, nothing less.
    for file in &list {
        if !same(&from.join(file), &staged.join(file))? {
            return Err(io::Error::other(format!("{} is not equal to its original after the copy", file.display())));
        }
    }
    if files(&staged)? != list {
        return Err(io::Error::other("the copy does not hold the same files as the original"));
    }
    match kind(place)? {
        Kind::Missing => {}
        // Empty (no file under it): kept under another name, not removed.
        Kind::Folder if files(place)?.is_empty() => std::fs::rename(place, beside(place, EMPTY)?)?,
        _ => return Err(io::Error::other("the place is taken")),
    }
    std::fs::rename(&staged, place)?;
    Ok((list.len() as u64, bytes))
}

/// The files under `dir`, none if it is not a folder (or is a link).
fn count(dir: &Path) -> io::Result<u64> {
    Ok(files(dir)?.len() as u64)
}

/// Brings what the title left under the id zero in `data` to `title_id`, as
/// the module's notes say. `now` (seconds since 1970) goes into the note.
pub fn recover(data: &Path, title_id: u32, now: u64) -> io::Result<Outcome> {
    if title_id == 0 {
        return Ok(Outcome::Nothing);
    }
    let (zero, own) = (data.join(ZERO), data.join(format!("{title_id:08X}")));
    if kind(&zero)? != Kind::Folder {
        return Ok(Outcome::Nothing);
    }
    let zero_files = count(&zero.join("saves"))?;
    if zero_files == 0 {
        return Ok(Outcome::Nothing);
    }
    match kind(&own)? {
        Kind::Missing => std::fs::create_dir_all(&own)?,
        Kind::Folder => {}
        _ => return Err(io::Error::other("the title's own folder is not a folder")),
    }
    let saves = own.join("saves");
    if matches!(kind(&saves)?, Kind::File | Kind::Link) {
        return Err(io::Error::other("the title's own saves are not a folder"));
    }
    if count(&saves)? > 0 {
        return Ok(Outcome::Both { zero_files });
    }
    let (files, bytes) = bring_folder(&zero.join("saves"), &saves)?;
    // The rest only where the title's own id has none; a failure there leaves the saves brought.
    let storage = count(&zero.join("storage"))? > 0
        && matches!(kind(&own.join("storage"))?, Kind::Missing | Kind::Folder)
        && count(&own.join("storage"))? == 0
        && bring_folder(&zero.join("storage"), &own.join("storage")).is_ok();
    let settings = kind(&zero.join("settings.ini"))? == Kind::File
        && kind(&own.join("settings.ini"))? == Kind::Missing
        && copy_new(&zero.join("settings.ini"), &own.join("settings.ini")).is_ok();
    let note = format!(
        "{{\"from\": \"{ZERO}\", \"to\": \"{title_id:08X}\", \"files\": {files}, \"bytes\": {bytes}, \"settings\": {settings}, \"storage\": {storage}, \"unix\": {now}, \"original_kept\": true}}\n"
    );
    // Beside the saves; one already there (an earlier time) is not written over.
    let _ = std::fs::File::create_new(own.join(NOTE)).and_then(|mut f| f.write_all(note.as_bytes()));
    Ok(Outcome::Brought { files, bytes, settings, storage })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: u32 = 0x7952_987A;

    /// A data folder of the test's own under the temp folder.
    fn data(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-zero-{name}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(root: &Path, path: &str, bytes: &[u8]) {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    /// Every file under `dir` with its bytes and the time it was last written.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        files(dir)
            .unwrap()
            .into_iter()
            .map(|f| {
                let path = dir.join(&f);
                (f, std::fs::read(&path).unwrap(), std::fs::metadata(&path).unwrap().modified().unwrap())
            })
            .collect()
    }

    /// Saves as the engine lays them out, under the id zero.
    fn zero_with_saves(root: &Path) {
        put(root, "00000000/saves/0009000000000001/cfg/SARC0015~f3ad/v2/0", &vec![7u8; 200_000]);
        put(root, "00000000/saves/0009000000000001/cfg/SARC0015~f3ad/v2/1", b"header");
        put(root, "00000000/saves/0009000000000001/cfg/SARC0015~f3ad/v2/manifest", b"m");
        put(root, "00000000/saves/0009000000000001/cfg/SARC0015~f3ad/.antigas/v1-20261220-1010/0", b"older");
        put(root, "00000000/saves/0009000000000001/cfg/Player~aa/v121/0", b"player");
        put(root, "00000000/storage/folder/file", b"data");
        put(root, "00000000/settings.ini", b"[layer]\r\nfps_counter=simple\r\n");
    }

    #[test]
    fn the_saves_under_zero_come_to_the_titles_id_and_the_original_is_untouched() {
        let root = data("brought");
        zero_with_saves(&root);
        let before = snapshot(&root.join(ZERO));
        let outcome = recover(&root, ID, 1_797_900_000).unwrap();
        assert_eq!(outcome, Outcome::Brought { files: 5, bytes: 200_000 + 6 + 1 + 5 + 6, settings: true, storage: true });
        // The original: the same files, bytes and times, nothing more and nothing less.
        assert_eq!(snapshot(&root.join(ZERO)), before);
        // The copy: file by file equal, under the title's id.
        let own = root.join("7952987A");
        let copied = snapshot(&own.join("saves"));
        let original = snapshot(&root.join(ZERO).join("saves"));
        assert_eq!(copied.len(), 5);
        for ((path, bytes, _), (was, had, _)) in copied.iter().zip(&original) {
            assert_eq!((path, bytes), (was, had));
        }
        assert_eq!(std::fs::read(own.join("storage/folder/file")).unwrap(), b"data");
        assert_eq!(std::fs::read(own.join("settings.ini")).unwrap(), b"[layer]\r\nfps_counter=simple\r\n");
        let note = std::fs::read_to_string(own.join(NOTE)).unwrap();
        assert!(note.contains("\"files\": 5") && note.contains("\"original_kept\": true"), "{note}");
        assert!(!own.join("saves.zero-new").exists(), "no copy left half made");
        // A second run: saves on both sides now, nothing touched.
        let after = snapshot(&own);
        assert_eq!(recover(&root, ID, 1_797_900_100).unwrap(), Outcome::Both { zero_files: 5 });
        assert_eq!(snapshot(&own), after);
        assert_eq!(snapshot(&root.join(ZERO)), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn with_saves_on_both_sides_nothing_is_merged() {
        let root = data("both");
        zero_with_saves(&root);
        put(&root, "7952987A/saves/0009000000000001/cfg/SARC0000~bb/v11/0", b"the player's own");
        put(&root, "7952987A/settings.ini", b"own settings");
        let before = (snapshot(&root.join(ZERO)), snapshot(&root.join("7952987A")));
        assert_eq!(recover(&root, ID, 0).unwrap(), Outcome::Both { zero_files: 5 });
        assert_eq!((snapshot(&root.join(ZERO)), snapshot(&root.join("7952987A"))), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn nothing_is_done_without_an_id_or_without_saves_under_zero() {
        let root = data("nothing");
        assert_eq!(recover(&root, ID, 0).unwrap(), Outcome::Nothing, "no folder of the id zero");
        put(&root, "00000000/settings.ini", b"only settings");
        std::fs::create_dir_all(root.join("00000000/saves/user")).unwrap();
        assert_eq!(recover(&root, ID, 0).unwrap(), Outcome::Nothing, "folders with no file are no save");
        assert!(!root.join("7952987A").exists(), "nothing made for nothing");
        zero_with_saves(&root);
        let before = snapshot(&root);
        assert_eq!(recover(&root, 0, 0).unwrap(), Outcome::Nothing, "the id is still zero: its folder is the one in use");
        assert_eq!(snapshot(&root), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_empty_saves_folder_in_the_place_is_kept_aside_and_settings_are_never_written_over() {
        let root = data("empty");
        zero_with_saves(&root);
        // The title's id was used once with the manifest read and nothing saved: empty folders, its own settings.
        std::fs::create_dir_all(root.join("7952987A/saves/0009000000000001/cfg")).unwrap();
        put(&root, "7952987A/settings.ini", b"own settings");
        put(&root, "7952987A/storage/kept", b"own storage");
        let outcome = recover(&root, ID, 0).unwrap();
        assert_eq!(outcome, Outcome::Brought { files: 5, bytes: 200_018, settings: false, storage: false });
        let own = root.join("7952987A");
        assert!(own.join("saves.zero-empty/0009000000000001/cfg").is_dir(), "the empty one kept, under another name");
        assert_eq!(std::fs::read(own.join("settings.ini")).unwrap(), b"own settings");
        assert_eq!(std::fs::read(own.join("storage/kept")).unwrap(), b"own storage");
        assert!(!own.join("storage/folder").exists());
        assert_eq!(count(&own.join("saves")).unwrap(), 5);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_copy_cut_in_the_middle_is_started_over_and_never_passes_for_the_saves() {
        let root = data("cut");
        zero_with_saves(&root);
        // An earlier run was killed with half the copy made: it is under the copy's own name, not `saves`.
        put(&root, "7952987A/saves.zero-new/0009000000000001/cfg/SARC0015~f3ad/v2/0", b"half");
        assert!(!root.join("7952987A/saves").exists(), "a half-made copy is never under the name of the saves");
        let before = snapshot(&root.join(ZERO));
        assert!(matches!(recover(&root, ID, 0).unwrap(), Outcome::Brought { files: 5, .. }));
        let own = root.join("7952987A");
        assert_eq!(std::fs::read(own.join("saves/0009000000000001/cfg/SARC0015~f3ad/v2/0")).unwrap(), vec![7u8; 200_000]);
        assert!(!own.join("saves.zero-new").exists());
        assert_eq!(snapshot(&root.join(ZERO)), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_copy_that_differs_from_its_original_is_refused() {
        let root = data("differs");
        put(&root, "a/one", b"same bytes");
        put(&root, "b/one", b"same bytes");
        put(&root, "b/two", b"same bytex");
        put(&root, "b/three", b"same byte");
        assert!(same(&root.join("a/one"), &root.join("b/one")).unwrap());
        assert!(!same(&root.join("a/one"), &root.join("b/two")).unwrap(), "one byte off");
        assert!(!same(&root.join("a/one"), &root.join("b/three")).unwrap(), "shorter");
        // A file where the saves should be: refused, nothing written over.
        zero_with_saves(&root);
        put(&root, "7952987A/saves", b"not a folder");
        assert!(recover(&root, ID, 0).is_err());
        assert_eq!(std::fs::read(root.join("7952987A/saves")).unwrap(), b"not a folder");
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_under_zero_is_not_followed() {
        let root = data("junction");
        zero_with_saves(&root);
        put(&root, "elsewhere/secret", b"not a save");
        // `mklink /J` needs no privilege; where it cannot be made the test has nothing to check.
        let link = root.join("00000000/saves/link");
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(root.join("elsewhere")).output();
        if !made.is_ok_and(|o| o.status.success()) {
            let _ = std::fs::remove_dir_all(root);
            return;
        }
        assert_eq!(kind(&link).unwrap(), Kind::Link);
        assert!(matches!(recover(&root, ID, 0).unwrap(), Outcome::Brought { files: 5, .. }));
        assert!(!root.join("7952987A/saves/link").exists(), "what the junction points at is not brought");
        assert_eq!(std::fs::read(root.join("elsewhere/secret")).unwrap(), b"not a save");
        // (The junction is removed as a folder, its target untouched, before the rest.)
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(root);
    }
}
