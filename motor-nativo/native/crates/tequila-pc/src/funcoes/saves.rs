//! Between the saves on disk ([`crate::system`]'s `saves.rs`) and what FAVELA makes of them: the line in the log, the photo, `saves-estado.json` for the
//! launcher ([`super::saveinfo`]), and the achievements that count saves.
//!
//! A thread of ours does all of it, in turn with the game's own reading and writing; only the first look is made while the game opens its saves. Nothing
//! here runs until the game has opened them once.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use super::conquistas::{self, Note};
use super::saveinfo::{self, Listed};
use crate::system;

enum Said {
    Written(String),
    Deleted(String),
}

static WORKER: OnceLock<Mutex<Sender<Said>>> = OnceLock::new();

fn say(said: Said) {
    if let Some(worker) = WORKER.get() {
        let _ = worker.lock().unwrap_or_else(PoisonError::into_inner).send(said);
    }
}

/// The game opens its saves, whose folder is `saves` (`<data>\<title>\saves`), and has read none: they are listed. (The caller has the turn.)
pub(crate) fn opened(saves: &Path) {
    if WORKER.get().is_some() {
        return;
    }
    let listed = system::saves_listed(saves);
    saveinfo::opened(saves, &listed);
    let (say, says) = channel();
    let saves = saves.to_owned();
    let worker = move || {
        for said in says {
            // (With the turn nobody writes or removes a version while its files are looked at.)
            system::saves_in_turn(|| {
                let listed = system::saves_listed(&saves);
                match &said {
                    Said::Written(name) => {
                        let number = listed.iter().find(|l| l.name == *name).map_or(0, |l| l.number);
                        if saveinfo::saved(&saves, &listed, name, number) {
                            conquistas::note(Note::ManualSave);
                        }
                        if saveinfo::is_save_slot(name) {
                            conquistas::save_written();
                        }
                    }
                    Said::Deleted(name) => saveinfo::deleted(&saves, &listed, name),
                }
            });
        }
    };
    match std::thread::Builder::new().name("favela-saves".into()).spawn(worker) {
        Ok(_) => drop(WORKER.set(Mutex::new(say))),
        Err(e) => tracing::warn!("saves: no thread for their photos: {e}"),
    }
}

/// A version of the slot `name` is on disk.
pub(crate) fn escrito(name: &str) {
    say(Said::Written(name.to_owned()));
}

/// The game removed the slot `name`.
pub(crate) fn apagado(name: &str) {
    say(Said::Deleted(name.to_owned()));
}

/// The game was given the contents of the slot `name`.
pub(crate) fn lido(name: &str) {
    if WORKER.get().is_some() && saveinfo::is_save_slot(name) {
        conquistas::save_read();
    }
}

/// What a listing needs of a version, for the slot's folder in `<saves>/<user>/<config>`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn listado(slot: &Path, dir: PathBuf, name: String, display: String, number: u64, bytes: u64, blobs: usize) -> Option<Listed> {
    let part = |path: Option<&Path>| path?.file_name().map(|name| name.to_string_lossy().into_owned());
    let config = slot.parent();
    let modified = std::fs::metadata(dir.join("manifest")).and_then(|m| m.modified()).ok()?;
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(dir.join("0")) {
        let _ = std::io::Read::read_to_end(&mut std::io::Read::take(file, saveinfo::HEAD as u64), &mut head);
    }
    Some(Listed {
        user: part(config.and_then(Path::parent))?,
        config: part(config)?,
        folder: part(Some(slot))?,
        name,
        display,
        number,
        dir,
        bytes,
        modified: modified.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
        blobs,
        head,
    })
}
