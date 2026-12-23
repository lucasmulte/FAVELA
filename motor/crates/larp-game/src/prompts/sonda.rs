//! `LARP_TELA_CONTROLE=sonda` (off unless given): what the title's own
//! controls page is made of. It reads and never changes what the title gets.
//!
//! Nothing at hand says which UI movie draws the page with the pad and what
//! each button does (Configurações), whether the pad is a shape or a
//! picture, or which texts go on it. Every movie the UI runtime loads
//! passes through [`super::hook`], every class a movie looks up too, and
//! every text through the lookup `larp_hle` wraps: this writes them down, in
//! the order and at the time they come, in a folder of the player's own:
//!
//! * `filmes.txt`: each request for a movie (its kind, the name asked for,
//!   the answer) and the file its bytes were kept in;
//! * `NNN-<hash>.gfx`: each distinct movie handed over in memory;
//! * `classes.txt`: each class looked up; `textos.txt`: each text asked for
//!   (its key and the text), again when it is asked for after a rest.
//!
//! What is kept is the title's: it stays on the player's disk, to be read
//! there and thrown away. So the folder (`LARP_TELA_CONTROLE_PASTA`) must be
//! given, be a full path and lie in no git repository; else the probe does
//! not start. Texts and movies never go to the log.
//!
//! The title's threads only copy and hand over: a thread of ours writes.

use std::collections::HashMap;
use std::ffi::{CStr, OsStr, c_char};
use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// The largest movie kept: a movie with its pictures inside may be large.
pub(super) const LARGEST_KEPT_BYTES: usize = 32 << 20;
/// The most bytes of movies that wait for the disk; past it a movie is
/// written down without its bytes, so the probe never eats the memory.
const MOST_WAITING_BYTES: usize = 128 << 20;
/// The most bytes of movies one run keeps on disk.
const MOST_KEPT_BYTES: usize = 1 << 30;
/// A text or a class asked for again after this long is written again: a
/// page opened a second time shows its texts a second time.
const REST_MS: u64 = 1_500;
/// The longest text or name written, bytes.
const LONGEST_TEXT_BYTES: usize = 1_024;

/// One thing seen, for the thread that writes.
enum Note {
    Movie {
        at: u64,
        kind: u32,
        name: String,
        answer: String,
        bytes: Option<Box<[u8]>>,
    },
    Class {
        at: u64,
        name: Vec<u8>,
    },
    Text {
        at: u64,
        key: u32,
        text: Vec<u8>,
    },
}

/// The probe while it runs.
struct Probe {
    notes: Sender<Note>,
    start: Instant,
    /// Bytes of movies handed over and not written yet.
    waiting: AtomicUsize,
    /// When each text (by its key) and class (by its name's hash) was asked
    /// for last.
    texts: Mutex<HashMap<u32, u64>>,
    classes: Mutex<HashMap<u64, u64>>,
}

static PROBE: OnceLock<Probe> = OnceLock::new();

/// Whether the probe runs: one load.
#[must_use]
pub fn on() -> bool {
    PROBE.get().is_some()
}

/// Why the probe does not start.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum NoFolder {
    #[error("LARP_TELA_CONTROLE_PASTA names no folder")]
    NotGiven,
    #[error("LARP_TELA_CONTROLE_PASTA is not a full path")]
    NotFull,
    #[error("LARP_TELA_CONTROLE_PASTA lies in a git repository: the title's files do not go there")]
    InARepository,
}

/// The folder `given` names, when the title's files may be kept there.
fn folder(given: Option<&OsStr>) -> Result<PathBuf, NoFolder> {
    let folder = PathBuf::from(given.filter(|v| !v.is_empty()).ok_or(NoFolder::NotGiven)?);
    // `..` could lead into a repository its own ancestors do not show.
    if !folder.is_absolute() || folder.components().any(|part| part.as_os_str() == "..") {
        return Err(NoFolder::NotFull);
    }
    if folder.ancestors().any(|above| above.join(".git").exists()) {
        return Err(NoFolder::InARepository);
    }
    Ok(folder)
}

/// Starts the probe when `LARP_TELA_CONTROLE=sonda` asks for it. Called once,
/// before any title thread runs. The line for the console, if any.
pub fn start() -> Option<String> {
    if !std::env::var("LARP_TELA_CONTROLE").is_ok_and(|v| v.trim().eq_ignore_ascii_case("sonda")) {
        return None;
    }
    let folder = match folder(std::env::var_os("LARP_TELA_CONTROLE_PASTA").as_deref()) {
        Ok(folder) => folder,
        Err(why) => return Some(format!("off: {why}")),
    };
    let (notes, seen) = channel();
    let started = Keeper::open(&folder).and_then(|keeper| {
        std::thread::Builder::new().name("tela-controle-sonda".into()).spawn(move || keeper.run(&seen))
    });
    if let Err(error) = started {
        return Some(format!("off: {error}"));
    }
    let probe = Probe {
        notes,
        start: Instant::now(),
        waiting: AtomicUsize::new(0),
        texts: Mutex::default(),
        classes: Mutex::default(),
    };
    if PROBE.set(probe).is_err() {
        return None;
    }
    Some(format!("probe: movies, classes and texts are written to {} (nothing of the title's changes)", folder.display()))
}

impl Probe {
    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Whether `key` is new in `seen` or was asked for last over [`REST_MS`]
/// ago; it was asked for `now`.
fn fresh<K: Eq + Hash>(seen: &Mutex<HashMap<K, u64>>, key: K, now: u64) -> bool {
    let before = seen.lock().unwrap_or_else(PoisonError::into_inner).insert(key, now);
    before.is_none_or(|before| now.saturating_sub(before) > REST_MS)
}

/// `text` cut to [`LONGEST_TEXT_BYTES`].
fn cut(text: &[u8]) -> Vec<u8> {
    text.get(..LONGEST_TEXT_BYTES).unwrap_or(text).to_vec()
}

/// A movie was asked for: the request's `kind`, the `name` and the `answer`
/// given, and its bytes when the store has just put them in memory.
pub(super) fn movie(kind: u32, name: &str, answer: &str, bytes: impl FnOnce() -> Option<Box<[u8]>>) {
    let Some(probe) = PROBE.get() else {
        return;
    };
    let bytes = if probe.waiting.load(Ordering::Relaxed) < MOST_WAITING_BYTES { bytes() } else { None };
    probe.waiting.fetch_add(bytes.as_ref().map_or(0, |b| b.len()), Ordering::Relaxed);
    let note = Note::Movie { at: probe.now(), kind, name: name.to_owned(), answer: answer.to_owned(), bytes };
    // The writer gone (a full disk): the title goes on as it was.
    let _ = probe.notes.send(note);
}

/// A movie looked up the class `name`.
pub(super) fn class(name: &[u8]) {
    let Some(probe) = PROBE.get() else {
        return;
    };
    let mut hash = DefaultHasher::new();
    name.hash(&mut hash);
    let at = probe.now();
    if fresh(&probe.classes, hash.finish(), at) {
        let _ = probe.notes.send(Note::Class { at, name: cut(name) });
    }
}

/// The title was given its own text `found` for `key`
/// (`larp_hle::menu_jogo`).
///
/// # Safety
/// `found` is a text ending in a zero, alive for the call.
pub unsafe fn text(key: u32, found: *const c_char) {
    let Some(probe) = PROBE.get() else {
        return;
    };
    let at = probe.now();
    if found.is_null() || !fresh(&probe.texts, key, at) {
        return;
    }
    // SAFETY: the caller's.
    let text = cut(unsafe { CStr::from_ptr(found) }.to_bytes());
    let _ = probe.notes.send(Note::Text { at, key, text });
}

/// `text` on one line of one field: no tab and no line break.
fn field(text: &[u8]) -> String {
    String::from_utf8_lossy(text).chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The files of a run.
struct Keeper {
    folder: PathBuf,
    movies: File,
    classes: File,
    texts: File,
    /// The file each distinct movie was kept in, by its bytes' hash.
    kept: HashMap<u64, String>,
    kept_bytes: usize,
}

impl Keeper {
    fn open(folder: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let open = |name: &str, heading: &str| {
            let mut file = OpenOptions::new().create(true).append(true).open(folder.join(name))?;
            let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
            writeln!(file, "# corrida: ms 0 = {since} (ms desde 1970, UTC)\n# {heading}")?;
            Ok::<File, std::io::Error>(file)
        };
        Ok(Self {
            movies: open("filmes.txt", "ms\ttipo\tnome\tresposta\tarquivo")?,
            classes: open("classes.txt", "ms\tclasse")?,
            texts: open("textos.txt", "ms\tchave\ttexto")?,
            folder: folder.to_owned(),
            kept: HashMap::new(),
            kept_bytes: 0,
        })
    }

    fn run(mut self, seen: &Receiver<Note>) {
        while let Ok(note) = seen.recv() {
            let waited = match &note {
                Note::Movie { bytes: Some(bytes), .. } => bytes.len(),
                _ => 0,
            };
            let written = self.write(&note);
            drop(note);
            if let Some(probe) = PROBE.get() {
                probe.waiting.fetch_sub(waited, Ordering::Relaxed);
            }
            if let Err(error) = written {
                tracing::warn!(%error, "controls page probe: cannot write any more; it stops here");
                return;
            }
        }
    }

    fn write(&mut self, note: &Note) -> std::io::Result<()> {
        match note {
            Note::Movie { at, kind, name, answer, bytes } => {
                let file = match bytes {
                    Some(bytes) => self.keep(bytes)?,
                    None => String::from("-"),
                };
                writeln!(self.movies, "{at}\t{kind}\t{}\t{}\t{file}", field(name.as_bytes()), field(answer.as_bytes()))
            }
            Note::Class { at, name } => writeln!(self.classes, "{at}\t{}", field(name)),
            Note::Text { at, key, text } => writeln!(self.texts, "{at}\t{key:08x}\t{}", field(text)),
        }
    }

    /// The name of the file `bytes` are kept in, written once for each
    /// distinct movie.
    fn keep(&mut self, bytes: &[u8]) -> std::io::Result<String> {
        let mut hash = DefaultHasher::new();
        bytes.hash(&mut hash);
        let hash = hash.finish();
        if let Some(file) = self.kept.get(&hash) {
            return Ok(file.clone());
        }
        if self.kept_bytes.saturating_add(bytes.len()) > MOST_KEPT_BYTES {
            return Ok(String::from("(sem espaço reservado)"));
        }
        let file = format!("{:03}-{hash:016x}.gfx", self.kept.len());
        std::fs::write(self.folder.join(&file), bytes)?;
        self.kept_bytes += bytes.len();
        self.kept.insert(hash, file.clone());
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::{Keeper, NoFolder, Note, REST_MS, folder, fresh};
    use std::collections::HashMap;
    use std::ffi::OsStr;
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("favela-sonda-tela-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_folder_is_a_full_path_outside_any_repository() {
        assert_eq!(folder(None), Err(NoFolder::NotGiven));
        assert_eq!(folder(Some(OsStr::new(""))), Err(NoFolder::NotGiven));
        assert_eq!(folder(Some(OsStr::new("filmes"))), Err(NoFolder::NotFull));

        let root = scratch("repo");
        let inside = root.join("a").join("b");
        assert_eq!(folder(Some(inside.join("..").join("c").as_os_str())), Err(NoFolder::NotFull));
        assert_eq!(folder(Some(inside.as_os_str())), Ok(inside.clone()));
        // A worktree's `.git` is a file, a repository's is a folder.
        std::fs::write(root.join(".git"), "gitdir: x").unwrap();
        assert_eq!(folder(Some(inside.as_os_str())), Err(NoFolder::InARepository));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_is_asked_for_every_frame_is_written_once_until_it_rests() {
        let seen = Mutex::new(HashMap::new());
        assert!(fresh(&seen, 1u32, 0));
        for now in (16..5_000).step_by(16) {
            assert!(!fresh(&seen, 1, now), "{now}");
        }
        assert!(fresh(&seen, 2, 5_000));
        assert!(fresh(&seen, 1, 5_000 + REST_MS + 1));
    }

    #[test]
    fn each_distinct_movie_is_kept_once_and_every_request_is_written() {
        let folder = scratch("filmes");
        let mut keeper = Keeper::open(&folder).unwrap();
        let movie = |at, bytes: Option<&[u8]>| Note::Movie {
            at,
            kind: 0,
            name: "a\tb\n.gfx".into(),
            answer: "memory:x".into(),
            bytes: bytes.map(Into::into),
        };
        for note in [movie(1, Some(b"um")), movie(2, Some(b"dois")), movie(3, Some(b"um")), movie(4, None)] {
            keeper.write(&note).unwrap();
        }
        keeper.write(&Note::Class { at: 5, name: b"pacote.Classe".to_vec() }).unwrap();
        keeper.write(&Note::Text { at: 6, key: 0xAB, text: "linha\num".into() }).unwrap();
        drop(keeper);

        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        let rows: Vec<Vec<String>> = read("filmes.txt")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect();
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|row| row.len() == 5 && row[2] == "a b .gfx"), "{rows:?}");
        assert_eq!(rows[0][4], rows[2][4]);
        assert_ne!(rows[0][4], rows[1][4]);
        assert_eq!(rows[3][4], "-");
        assert_eq!(std::fs::read(folder.join(&rows[1][4])).unwrap(), b"dois");
        assert!(read("classes.txt").ends_with("5\tpacote.Classe\n"));
        assert!(read("textos.txt").ends_with("6\t000000ab\tlinha um\n"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
