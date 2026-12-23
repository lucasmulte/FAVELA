//! The engine's own file of the achievements, kept between runs: read and
//! written so that nothing unlocked is lost.
//!
//! FAVELA (20/12/2026), our own code (GPL-3.0-or-later, as the rest of the
//! engine).
//!
//! - What cannot be read is never taken for "nothing yet": a file that is
//!   locked or on a disk that fails is tried again later, and nothing is
//!   written over it before it was read; one that is damaged is put aside
//!   and the copy of before it (`.bak`) is used.
//! - Two games at the same time write the same file: each writing takes the
//!   file's lock, reads what is there, adds its own to it and writes that.
//! - A writing is whole on the disk before it takes the file's name.

use std::fs::{File, TryLockError};
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::State;

/// A file's time and size: whether it changed.
pub(super) type Mark = Option<(SystemTime, u64)>;

pub(super) fn mark(path: &Path) -> Mark {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// `path` with `more` after its whole name.
fn beside(path: &Path, more: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(more);
    path.with_file_name(name)
}

/// `text` in a new file beside `path`, on the disk.
fn written_beside(path: &Path, text: &str) -> std::io::Result<PathBuf> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = beside(path, &format!(".{}.tmp", std::process::id()));
    let written = File::create(&tmp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(tmp)
}

/// Writes `text` to a file beside `path`, then renames it over `path`.
pub(crate) fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = written_beside(path, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The state's file and what of it this run has already in.
pub(super) struct Keeper {
    path: PathBuf,
    /// The seconds and the saves as last read or written: what is over them
    /// in the state is this run's own, not yet in the file.
    base: (u64, u64),
    seen: Mark,
    /// The file was read (or there is none): the state may be written.
    read: bool,
}

impl Keeper {
    /// The keeper of `path` and the state there, tried for a moment if the
    /// file cannot be read.
    pub(super) fn open(path: PathBuf) -> (Keeper, State) {
        let mut keeper = Keeper { path, base: (0, 0), seen: None, read: false };
        let mut state = State::default();
        for again in 0..5 {
            match keeper.sync(&mut state) {
                Ok(()) => break,
                Err(e) if again == 4 => tracing::warn!(error = %e, "achievements: the engine's file cannot be read now; kept as it is and tried again"),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        (keeper, state)
    }

    /// Whether the file was read (or there is none).
    pub(super) fn was_read(&self) -> bool {
        self.read
    }

    /// Takes in what the file has and the state does not, if another game
    /// wrote it since (or it could not be read before). Whether it did.
    pub(super) fn refresh(&mut self, state: &mut State) -> bool {
        if self.read && mark(&self.path) == self.seen {
            return false;
        }
        let before = state.clone();
        self.sync(state).is_ok() && *state != before
    }

    fn sync(&mut self, state: &mut State) -> std::io::Result<()> {
        let seen = mark(&self.path);
        if let Some(kept) = read(&self.path)? {
            // This run's own, over what it read or wrote last.
            let (seconds, saves) = (state.seconds - self.base.0.min(state.seconds), state.saves - self.base.1.min(state.saves));
            self.base = (kept.seconds.max(self.base.0), kept.saves.max(self.base.1));
            state.take_in(&kept);
            (state.seconds, state.saves) = (self.base.0 + seconds, self.base.1 + saves);
        }
        (self.seen, self.read) = (seen, true);
        Ok(())
    }

    /// Writes the state, with what another game wrote meanwhile in it. On an
    /// error the file stays as it was: try again later.
    pub(super) fn save(&mut self, state: &mut State) -> std::io::Result<()> {
        let _lock = lock(&beside(&self.path, ".lock"))?;
        self.sync(state)?;
        let tmp = written_beside(&self.path, &state.to_engine())?;
        let copy = beside(&self.path, ".bak");
        let had = std::fs::rename(&self.path, &copy).is_ok();
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            if had {
                let _ = std::fs::rename(&copy, &self.path);
            }
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        self.base = (state.seconds, state.saves);
        self.seen = mark(&self.path);
        Ok(())
    }
}

/// The state in `path`, else in the copy of before it; none if there is
/// neither. An error: there is a file and it could not be read now.
fn read(path: &Path) -> std::io::Result<Option<State>> {
    let one = |path: &Path| -> std::io::Result<Option<State>> {
        match std::fs::read(path) {
            Ok(bytes) => match String::from_utf8(bytes).ok().and_then(|t| State::from_engine(&t)) {
                Some(state) => Ok(Some(state)),
                None => {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    let aside = beside(path, &format!(".corrompido-{now}"));
                    // (Not moved: it would be written over. Tried again later.)
                    std::fs::rename(path, &aside)?;
                    tracing::warn!(file = %aside.display(), "achievements: the engine's file was damaged; put aside");
                    Ok(None)
                }
            },
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    };
    if let Some(state) = one(path)? {
        return Ok(Some(state));
    }
    let back = one(&beside(path, ".bak"))?;
    if back.is_some() {
        tracing::warn!("achievements: the engine's file came from the copy of before it");
    }
    Ok(back)
}

/// The lock at `path`, waited for at most a second.
fn lock(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::options().create(true).truncate(false).write(true).open(path)?;
    for _ in 0..50 {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
    Err(Error::new(ErrorKind::WouldBlock, "another game is writing it"))
}
