//! XGameSave: the user's game saves, kept on the host under the title's
//! data directory, next to persistent local storage (`runtime::Title::
//! saves`), never in the cache. A provider is a folder per user and
//! service configuration, a container a folder in it.
//!
//! An update is all or nothing, as documented: each one writes a complete
//! new version of the container (`v<N>.new/`, unchanged blobs hard-linked
//! from the previous version), flushed to disk, and one directory rename
//! commits it (`v<N>`); the highest committed version is the container.
//! A crash leaves the old version or the new one, never a mix; leftovers
//! are removed on sight. Deleting a container renames it away first.
//!
//! Names are exact: a version's `manifest` holds the container's name, its
//! display name and the blob names (blob `i` is the file `i`), so case,
//! characters the host forbids, reserved device names and length never
//! reach a file name. Beside it, `blobs` holds the number of blob names
//! (u32 LE): a manifest that lost its tail can still parse, with fewer
//! names, and the count tells it from a whole one. Versions written before
//! the count have no `blobs` file and are read as before. A container's
//! folder is its name made safe (and shortened) plus a hash of the exact
//! name, so names differing only in case get different folders. Offline there is no cloud copy, so nothing
//! ever needs a sync.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::BTreeSet;
use std::ffi::{CString, c_char, c_void};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::xasync::{self, AsyncBlock, E_INVALIDARG};
use super::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, text,
};
use super::saveinfo::{self, Listed};
use super::{storage, xuser};
use crate::runtime;

pub const PROVIDER: Guid = Guid::new(
    0x704c_3f58,
    0xe629,
    0x4cc2,
    [0xb1, 0x97, 0x30, 0x51, 0x1b, 0x99, 0x6f, 0xe2],
);
/// As the title (2026) asks for it; every slot it calls takes
/// the public API's arguments in the same order as under the provider's
/// own id (older titles).
pub const IID_2026: Guid = Guid::new(
    0x1bff_f3af,
    0xf14a,
    0x40a3,
    [0x8e, 0x35, 0x9a, 0xda, 0x90, 0x65, 0x93, 0xf9],
);

pub static OBJECT: Object = Object::new("game save", &VTABLE);
pub const INTERFACES: &[Interface] =
    &[(PROVIDER, PROVIDER, &OBJECT), (PROVIDER, IID_2026, &OBJECT)];

// The public API's error codes.
pub const INVALID_CONTAINER_NAME: HRESULT = 0x8083_0001_u32 as i32;
pub const NO_ACCESS: HRESULT = 0x8083_0002_u32 as i32;
pub const OUT_OF_LOCAL_STORAGE: HRESULT = 0x8083_0003_u32 as i32;
pub const UPDATE_TOO_BIG: HRESULT = 0x8083_0005_u32 as i32;
pub const QUOTA_EXCEEDED: HRESULT = 0x8083_0006_u32 as i32;
pub const BUFFER_TOO_SMALL: HRESULT = 0x8083_0007_u32 as i32;
pub const BLOB_NOT_FOUND: HRESULT = 0x8083_0008_u32 as i32;

/// Per user and title, as documented.
const QUOTA: u64 = 256 << 20;
/// What one update may write in all, as documented.
const MAX_UPDATE: usize = 16 << 20;
const MANIFEST: &str = "manifest";
/// The number of blob names in the version's manifest (u32 LE). Not a
/// number, so no blob file can have this name.
const BLOB_COUNT: &str = "blobs";
/// Readable part of a container's folder name, at most.
const READABLE: usize = 100;

/// Every save operation, so none sees another's half-made version.
static SAVES: Mutex<()> = Mutex::new(());

/// The lock of a save operation, taken once every update handed to a thread
/// of ours before this was asked for is written ([`LINE`]): an operation
/// never runs ahead of a save the title submitted before it. (Nothing waits
/// there without `LARP_SAVE_ASYNC`.)
fn saves_lock() -> std::sync::MutexGuard<'static, ()> {
    LINE.settle();
    saves_lock_now()
}

/// The lock alone: for the thread that writes an update whose turn it is.
fn saves_lock_now() -> std::sync::MutexGuard<'static, ()> {
    SAVES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether no save operation runs now (`lifecycle` waits for this before it
/// ends the title: a save being written is not cut), and none handed to a
/// thread of ours still waits to be written.
pub(crate) fn idle() -> bool {
    LINE.idle() && !matches!(SAVES.try_lock(), Err(std::sync::TryLockError::WouldBlock))
}

/// FAVELA (30/12, `LARP_SAVE_ON_CARD_LOSS`, on by default): before the process is ended at once with
/// the title's threads running (a lost graphics card), the save another thread is writing is
/// finished, with those already handed to a thread of ours, and no new one begins: the lock is kept
/// to the end of the process. A save takes effect with its last step, so one cut off leaves the save
/// before it whole, but what was played since was lost. For [`AT_THE_END`] at most: the thread may
/// wait for something that never comes. After LarpCity's fdcc2f0 (found by iTwiixZ and Sinkleberg;
/// GPL-3.0-or-later); the code is ours.
pub(crate) fn finish_before_the_end() {
    if larp_core::switch::asked("LARP_SAVE_ON_CARD_LOSS") == Some(false) {
        return;
    }
    if !last_turn(&SAVES, || LINE.idle(), std::time::Instant::now() + AT_THE_END) {
        tracing::warn!(target: "larp_gpu::host", "game save: one was still being written after 2 s; the save before it stays (LARP_SAVE_ON_CARD_LOSS)");
    }
}

const AT_THE_END: std::time::Duration = std::time::Duration::from_secs(2);

/// Takes `saves` for good once nobody holds it and `idle` says that nothing waits before it; false
/// if that is not so by `end`.
fn last_turn(saves: &'static Mutex<()>, idle: impl Fn() -> bool, end: std::time::Instant) -> bool {
    loop {
        if idle() {
            let held = match saves.try_lock() {
                Ok(held) => Some(held),
                Err(std::sync::TryLockError::Poisoned(held)) => Some(held.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            if let Some(held) = held {
                std::mem::forget(held);
                return true;
            }
        }
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// FAVELA (22/12, `LARP_SAVE_ASYNC`, off by default): the title's
/// `XGameSaveSubmitUpdateAsync` returns at once and the update is written by
/// a thread of ours ([`deferred`]), the call completing when its files are
/// flushed and in place, as the console's does. Without it the whole update
/// is applied on the title's thread that called. Read once.
fn later() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = later_in(std::env::var_os("LARP_SAVE_ASYNC").as_deref());
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_SAVE_ASYNC=1: a save is written by a thread of ours, in the order the title asked; the title's call \
                 returns at once and completes when the save's files are flushed and in place"
            );
        }
        on
    })
}

/// [`later`] of the variable's value: on only for an on word.
fn later_in(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::asked_in("LARP_SAVE_ASYNC", value).unwrap_or(false)
}

/// The order of the updates handed to threads of ours ([`deferred`]): each
/// takes a number when the title submits it, on the title's thread, and is
/// written when every one before it has ended (written, failed, or let go
/// unwritten). What is not such an update waits for those numbered before
/// it came ([`Line::settle`]).
struct Line {
    state: Mutex<Order>,
    moved: std::sync::Condvar,
}

struct Order {
    /// The numbers given out so far (the first is 1).
    issued: u64,
    /// Every number up to this one has ended.
    ended: u64,
    /// Numbers past `ended` that ended ahead of one before them (let go unwritten).
    ahead: std::collections::BTreeSet<u64>,
}

static LINE: Line = Line::new();

impl Line {
    const fn new() -> Line {
        Line { state: Mutex::new(Order { issued: 0, ended: 0, ahead: std::collections::BTreeSet::new() }), moved: std::sync::Condvar::new() }
    }

    fn order(&self) -> std::sync::MutexGuard<'_, Order> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next number: its holder's turn comes when all before it ended.
    fn issue(&'static self) -> Turn {
        let mut order = self.order();
        order.issued += 1;
        Turn { line: self, number: order.issued }
    }

    /// Returns when every number before `number` has ended.
    fn wait_for(&self, number: u64) {
        let mut order = self.order();
        while order.ended + 1 < number {
            order = self.moved.wait(order).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// `number` has ended.
    fn end(&self, number: u64) {
        let mut order = self.order();
        order.ahead.insert(number);
        loop {
            let next = order.ended + 1;
            if !order.ahead.remove(&next) {
                break;
            }
            order.ended = next;
        }
        drop(order);
        self.moved.notify_all();
    }

    /// Returns when every number given out before this call has ended.
    fn settle(&self) {
        let mut order = self.order();
        let before = order.issued;
        while order.ended < before {
            order = self.moved.wait(order).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Whether every number given out has ended.
    fn idle(&self) -> bool {
        let order = self.order();
        order.ended == order.issued
    }
}

/// A number of [`Line`]: ended when dropped, written or not, so that one let
/// go (a call refused, a thread that never ran) holds no one behind it.
struct Turn {
    line: &'static Line,
    number: u64,
}

impl Turn {
    fn wait(&self) {
        self.line.wait_for(self.number);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.line.end(self.number);
    }
}

/// `update` as work for a thread of ours (`LARP_SAVE_ASYNC`): a copy of it
/// (the title may close its handle once its call returns) with its place in
/// the order of the saves, taken here, on the title's thread. The work waits
/// for its turn, applies the update exactly as [`Update::submit`] does (the
/// same files, flushes and rename, the old version put away, the same
/// result) and only then returns. Let go without being run, it writes
/// nothing and gives its turn up.
fn deferred(update: &Update) -> impl FnOnce() -> HRESULT + Send + 'static + use<> {
    let owned = Update { name: update.name.clone(), dir: update.dir.clone(), display: update.display.clone(), changes: update.changes.clone() };
    let turn = LINE.issue();
    let asked = std::time::Instant::now();
    move || {
        turn.wait();
        let waited = asked.elapsed();
        let hr = owned.submit_under(saves_lock_now());
        tracing::info!(
            target: "larp_gpu::host",
            container = %owned.name,
            result = hr,
            waited_us = waited.as_micros() as u64,
            took_us = asked.elapsed().saturating_sub(waited).as_micros() as u64,
            "game save: written off the title's thread (LARP_SAVE_ASYNC=1)"
        );
        // The turn ends here, the save whole on the disk: what waited for it goes on.
        drop(turn);
        hr
    }
}

/// `name` as a file name: letters, digits, `-` and `_` stay, every other
/// byte becomes `%XX`. The result never contains a dot.
fn file_name(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The name behind a file name from [`file_name`]; `None` for other files.
fn decode(file: &str) -> Option<String> {
    if file.contains('.') {
        return None;
    }
    let mut out = Vec::new();
    let mut bytes = file.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

// The old layout's reading and moving (`linked`, `legacy_name`, `legacy_contents`, `legacy_dir`,
// `migrate`) are adapted from Vodka (skuza-oss/vodka, GPL-3.0-or-later),
// crates/larp-hle/src/modules/xgamesave.rs and xgamesave/layout.rs, read on 20/12/2026.
/// Whether `meta` is of a link or a junction (a reparse point): never followed into a save of the
/// old layout, whose files are removed once moved.
fn linked(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

/// The name of a container or blob of the old layout: only what [`file_name`] writes, so that a
/// folder of somebody's (`my notes`) is not taken for a save.
fn legacy_name(file: &str) -> Option<String> {
    let name = decode(file)?;
    (!name.is_empty() && file_name(&name).eq_ignore_ascii_case(file)).then_some(name)
}

/// The container's folder: its name made safe, cut short, then `~` and a
/// hash of the exact name (64-bit FNV-1a, stable across builds).
fn container_dir(root: &Path, name: &str) -> PathBuf {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let mut readable = file_name(name);
    readable.truncate(READABLE); // ASCII only
    root.join(format!("{readable}~{hash:016x}"))
}

/// Documented: the path part (up to the last `/`) letters, digits, `_` and
/// `/`; the file part letters, digits, `_`, `.` and `-`, not empty, not
/// ending in `.`, no `..`; 256 characters at most.
fn valid_container(name: &str) -> bool {
    let (path, file) = name.rsplit_once('/').unwrap_or(("", name));
    name.len() <= 256
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'/')
        && !file.is_empty()
        && !file.ends_with('.')
        && !file.contains("..")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A committed version of a container.
struct Version {
    dir: PathBuf,
    /// Includes occupied newer numbers whose version could not be read.
    highest: u64,
    name: String,
    display: String,
    /// Blob names; blob `i` is the file `i`.
    blobs: Vec<String>,
}

impl Version {
    fn blob(&self, i: usize) -> PathBuf {
        self.dir.join(i.to_string())
    }

    fn sizes(&self) -> Vec<(String, u64)> {
        let size = |i| std::fs::metadata(self.blob(i)).map_or(0, |m| m.len());
        let blobs = self.blobs.iter().enumerate();
        blobs.map(|(i, n)| (n.clone(), size(i))).collect()
    }
}

/// The manifest: length-prefixed strings (u32 LE): container name, display
/// name, then each blob name.
fn manifest(name: &str, display: &str, blobs: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in [name, display].into_iter().chain(blobs.iter().copied()) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out
}

fn parse_manifest(bytes: &[u8]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = u32::from_le_bytes(*len) as usize;
        out.push(String::from_utf8(tail.get(..len)?.to_vec()).ok()?);
        rest = &tail[len..];
    }
    (out.len() >= 2).then_some(out)
}

fn version_number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix('v')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

// Ported from Androtim/MiniXS b33d725 (PR #501), crates/larp-hle/src/modules/xgamesave.rs
// (GPL-3.0-or-later): transient sharing/AV-scan errors are retried on the idempotent steps.
/// Backoff schedule (~290 ms total) for transient Windows sharing/AV-scan errors
/// (`ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`)
/// during save version staging, commit renames, and reads.
const TRANSIENT_FS_BACKOFFS_MS: [u64; 8] = [10, 20, 30, 40, 50, 50, 50, 50];

fn is_transient_fs_error(e: &std::io::Error) -> bool {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    e.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(
            e.raw_os_error(),
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
        )
}

/// Runs `op` (an idempotent step: a read, a directory create/remove, a whole-folder rename)
/// again after each transient error, up to [`TRANSIENT_FS_BACKOFFS_MS`]; any other error,
/// or the last transient one, is returned.
fn retry_transient_fs_with<T>(
    mut op: impl FnMut() -> std::io::Result<T>,
    mut sleep: impl FnMut(std::time::Duration),
) -> std::io::Result<T> {
    let mut backoff_ms = TRANSIENT_FS_BACKOFFS_MS.iter().copied();
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) if is_transient_fs_error(&e) => {
                let Some(ms) = backoff_ms.next() else {
                    return Err(e);
                };
                sleep(std::time::Duration::from_millis(ms));
            }
            Err(e) => return Err(e),
        }
    }
}

fn retry_transient_fs<T>(op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    retry_transient_fs_with(op, std::thread::sleep)
}

/// VIctory's recovery rule: establish a readable version before pruning
/// any older one. A broken newer directory keeps its number, not its priority.
fn current(dir: &Path) -> std::io::Result<Option<Version>> {
    let mut committed = Vec::new();
    let mut highest = 0;
    for entry in retry_transient_fs(|| std::fs::read_dir(dir))? {
        let entry = entry?;
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if let Some(n) = version_number(&file) {
            highest = highest.max(n);
            if entry.file_type()?.is_dir() { committed.push(n); }
        } else if file.strip_suffix(".new").and_then(version_number).is_some() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    committed.sort_unstable_by(|a, b| b.cmp(a));
    for (i, number) in committed.iter().enumerate() {
        let path = dir.join(format!("v{number}"));
        let manifest = match retry_transient_fs(|| std::fs::read(path.join(MANIFEST))) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let Some(mut names) = parse_manifest(&manifest) else { continue };
        let blobs = names.split_off(2);
        let Ok([name, display]) = <[String; 2]>::try_from(names) else { continue };
        // A manifest cut at a string boundary parses with fewer blob names
        // whose files are here; the count, written before it, tells. None:
        // a version written before the count.
        match retry_transient_fs(|| std::fs::read(path.join(BLOB_COUNT))) {
            Ok(count) if count == (blobs.len() as u32).to_le_bytes() => {}
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let expected = container_dir(Path::new(""), &name);
        if !dir.file_name().zip(expected.file_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)) {
            continue;
        }
        let complete = (0..blobs.len()).try_fold(true, |ok, b| -> std::io::Result<bool> {
            match retry_transient_fs(|| std::fs::metadata(path.join(b.to_string()))) {
                Ok(m) => Ok(ok && m.is_file()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        })?;
        if !complete { continue; }
        // FAVELA: an older version is put away, never removed: two lines of saves in one
        // container (v326 of one day beside v264 of the next) keep the one not taken. It is
        // kept apart ([`OTHER_LINE`]), never among the replaced ones that are pruned: else
        // ten saves on the line taken would remove the other.
        for old in &committed[i + 1..] {
            put_away(
                &dir.join(format!("v{old}")),
                &format!("older than v{number}, the newest complete version"),
                OTHER_LINE,
            );
        }
        return Ok(Some(Version { dir: path, highest, name, display, blobs }));
    }
    if highest == 0 { Ok(None) } else {
        Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "no complete committed save version"))
    }
}

/// FAVELA: the folder in each container where the versions a newer one replaced are kept.
const OLD_VERSIONS: &str = ".antigas";
/// How many of them are kept there, the newest.
const OLD_KEPT: usize = 10;
/// FAVELA: the name's start, in [`OLD_VERSIONS`], of a version older than the one read
/// ([`current`]): another line of saves, never pruned ([`beyond_kept`] does not count it).
const OTHER_LINE: &str = "outra-linha-";
/// FAVELA: the folder under a provider's root where the containers the title deleted are kept
/// ([`delete`]); [`containers`] never lists it (its name has a dot).
const DELETED: &str = ".apagadas";
/// How many of them are kept there, the newest.
const DELETED_KEPT: usize = 10;

/// FAVELA: moves the committed `version` (`<container>/v<N>`) to
/// `<container>/.antigas/<prefix>v<N>-<yyyymmdd-hhmm>` (the local time it was
/// saved), with a log line saying `why`; then keeps the [`OLD_KEPT`]
/// newest there (of those without a prefix: [`OTHER_LINE`]'s always stay).
/// A version that cannot be moved stays where it is.
fn put_away(version: &Path, why: &str, prefix: &str) {
    let (Some(container), Some(name)) = (version.parent(), version.file_name()) else { return };
    let name = name.to_string_lossy();
    let saved = std::fs::metadata(version.join(MANIFEST))
        .or_else(|_| std::fs::metadata(version))
        .and_then(|m| m.modified())
        .unwrap_or_else(|_| std::time::SystemTime::now());
    let old = container.join(OLD_VERSIONS);
    if let Err(e) = std::fs::create_dir_all(&old) {
        tracing::warn!(container = %container.display(), %e, "game save: {name} left in place ({why}): no {OLD_VERSIONS} folder");
        return;
    }
    let stamp = local_stamp(saved);
    let mut to = old.join(format!("{prefix}{name}-{stamp}"));
    let mut n = 2;
    while to.exists() {
        to = old.join(format!("{prefix}{name}-{stamp}-{n}"));
        n += 1;
    }
    match retry_transient_fs(|| std::fs::rename(version, &to)) {
        Ok(()) => tracing::info!(
            container = %container.display(),
            "game save: {name} moved to {OLD_VERSIONS}/{} ({why})",
            to.file_name().unwrap_or_default().to_string_lossy()
        ),
        Err(e) => {
            tracing::warn!(container = %container.display(), %e, "game save: {name} left in place ({why}): not moved");
            return;
        }
    }
    for gone in beyond_kept(&old) {
        match std::fs::remove_dir_all(old.join(&gone)) {
            Ok(()) => tracing::info!(
                container = %container.display(),
                "game save: {OLD_VERSIONS}/{gone} removed (the {OLD_KEPT} newest are kept)"
            ),
            Err(e) => tracing::warn!(container = %container.display(), %e, "game save: {OLD_VERSIONS}/{gone} not removed"),
        }
    }
}

/// The folders of `old` ([`OLD_VERSIONS`]) past the [`OLD_KEPT`] newest: by
/// the time in their names, then by version number. Folders named otherwise
/// are not counted and stay.
fn beyond_kept(old: &Path) -> Vec<String> {
    let mut kept: Vec<(String, u64, String)> = std::fs::read_dir(old)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let (version, stamp) = file.split_once('-')?;
            let number = version_number(version)?;
            (stamp.len() >= 13 && stamp.as_bytes()[8] == b'-').then(|| (stamp.to_owned(), number, file.clone()))
        })
        .collect();
    kept.sort_unstable_by(|a, b| (&b.0, b.1).cmp(&(&a.0, a.1)));
    kept.into_iter().skip(OLD_KEPT).map(|(_, _, file)| file).collect()
}

/// FAVELA: the title's delete of container `dir` (under `root`) takes it out of the
/// title's sight, not off the disk: the folder, with the version it had and its
/// [`OLD_VERSIONS`], goes to `<root>/.apagadas/<folder>-<yyyymmdd-hhmm>` (the local time
/// of the delete), where the [`DELETED_KEPT`] newest stay. False where it could not be
/// moved.
fn keep_deleted(root: &Path, dir: &Path) -> bool {
    let Some(folder) = dir.file_name() else { return false };
    let folder = folder.to_string_lossy();
    let deleted = root.join(DELETED);
    if let Err(e) = std::fs::create_dir_all(&deleted) {
        tracing::warn!(container = %dir.display(), %e, "game save: no {DELETED} folder for a deleted container");
        return false;
    }
    // Numbered past the highest of the same minute, not the first free name: a name the
    // pruning freed would otherwise sort as the oldest and go at once.
    let base = format!("{folder}-{}", local_stamp(std::time::SystemTime::now()));
    let highest = std::fs::read_dir(&deleted)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            match file.strip_prefix(base.as_str())? {
                "" => Some(1),
                more => more.strip_prefix('-')?.parse::<u64>().ok(),
            }
        })
        .max();
    let to = match highest {
        None => deleted.join(&base),
        Some(n) => deleted.join(format!("{base}-{}", n + 1)),
    };
    if let Err(e) = retry_transient_fs(|| std::fs::rename(dir, &to)) {
        tracing::warn!(container = %dir.display(), %e, "game save: a deleted container could not be moved to {DELETED}");
        return false;
    }
    tracing::info!(
        container = %dir.display(),
        "game save: container deleted by the game, kept in {DELETED}/{}",
        to.file_name().unwrap_or_default().to_string_lossy()
    );
    for gone in deleted_beyond_kept(&deleted) {
        match std::fs::remove_dir_all(deleted.join(&gone)) {
            Ok(()) => tracing::info!("game save: {DELETED}/{gone} removed (the {DELETED_KEPT} newest are kept)"),
            Err(e) => tracing::warn!(%e, "game save: {DELETED}/{gone} not removed"),
        }
    }
    true
}

/// The folders of `deleted` ([`DELETED`]) past the [`DELETED_KEPT`] newest: by the time in
/// their names (`<folder>~<hash>-<yyyymmdd-hhmm>[-<n>]`), then `n` as a number. Folders
/// named otherwise are not counted and stay.
fn deleted_beyond_kept(deleted: &Path) -> Vec<String> {
    let mut kept: Vec<((String, u64), String)> = std::fs::read_dir(deleted)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let key = deleted_key(&file)?;
            Some((key, file))
        })
        .collect();
    kept.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    kept.into_iter().skip(DELETED_KEPT).map(|(_, file)| file).collect()
}

/// The time and the number of a name in [`DELETED`]: `(yyyymmdd-hhmm, n)`, `n` 1 without one.
fn deleted_key(file: &str) -> Option<(String, u64)> {
    let (_, after) = file.rsplit_once('~')?;
    let hash = after.get(..16)?;
    if !hash.bytes().all(|b| b.is_ascii_hexdigit()) || after.as_bytes().get(16) != Some(&b'-') {
        return None;
    }
    let rest = &after[17..];
    let stamp = rest.get(..13)?;
    if stamp.as_bytes()[8] != b'-' || !stamp.bytes().enumerate().all(|(i, b)| i == 8 || b.is_ascii_digit()) {
        return None;
    }
    let n = match &rest[13..] {
        "" => 1,
        more => more.strip_prefix('-')?.parse().ok()?,
    };
    Some((stamp.to_owned(), n))
}

/// `yyyymmdd-hhmm` of `time` in the PC's time zone (as it is now).
fn local_stamp(time: std::time::SystemTime) -> String {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    /// 100 ns ticks from 1601 to 1970.
    const UNIX_AT: u64 = 116_444_736_000_000_000;
    let since = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ticks = UNIX_AT + since.as_secs() * 10_000_000 + u64::from(since.subsec_nanos() / 100);
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: two valid FILETIMEs.
    let ok = unsafe { FileTimeToLocalFileTime(&utc, &mut local) } != 0;
    let ticks = if ok { u64::from(local.dwHighDateTime) << 32 | u64::from(local.dwLowDateTime) } else { ticks };
    stamp_of(ticks.saturating_sub(UNIX_AT) / 10_000_000)
}

/// `yyyymmdd-hhmm` of `seconds` since 1970-01-01 00:00 (a proleptic Gregorian calendar).
fn stamp_of(seconds: u64) -> String {
    let (days, rest) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}", rest / 3_600, rest % 3_600 / 60)
}

/// The version of container `name` in `dir`; none for a missing container
/// or another name that hashes alike.
fn current_named(dir: &Path, name: &str) -> std::io::Result<Option<Version>> {
    match current(dir) {
        Ok(v) => Ok(v.filter(|v| v.name == name)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Where a crash test stops the process (test builds only).
fn step() {
    #[cfg(test)]
    crash_tests::crash_point();
}

/// A blob of a new version: new data, or the previous version's file.
enum Source<'a> {
    Data(&'a [u8]),
    Kept(PathBuf),
}

/// Writes version `number` of the container in `dir` and commits it.
fn commit(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
) -> std::io::Result<()> {
    let staged = dir.join(format!("v{number}.new"));
    if staged.exists() {
        match retry_transient_fs(|| std::fs::remove_dir_all(&staged)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    retry_transient_fs(|| std::fs::create_dir_all(&staged))?;
    let write = |path: PathBuf, data: &[u8]| -> std::io::Result<()> {
        #[cfg(test)]
        later_tests::write_fails()?;
        let mut file = std::fs::File::create(path)?;
        file.write_all(data)?;
        file.sync_all()
    };
    for (i, (_, source)) in blobs.iter().enumerate() {
        let path = staged.join(i.to_string());
        match source {
            Source::Data(data) => write(path, data)?,
            // Files are never changed in place, so sharing one is safe.
            Source::Kept(from) => std::fs::hard_link(from, &path)
                .or_else(|_| std::fs::copy(from, &path).map(drop))?,
        }
        step();
    }
    let names: Vec<&str> = blobs.iter().map(|(n, _)| *n).collect();
    write(staged.join(BLOB_COUNT), &(names.len() as u32).to_le_bytes())?;
    write(staged.join(MANIFEST), &manifest(name, display, &names))?;
    step();
    let committed_dir = dir.join(format!("v{number}"));
    retry_transient_fs(|| std::fs::rename(&staged, &committed_dir))?;
    step();
    Ok(())
}

/// The containers under a provider's root, by exact name; containers in
/// the old one-file-per-blob layout are converted first.
fn containers(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        if !path.is_dir() {
            continue;
        }
        if file.ends_with(".gone") {
            let _ = std::fs::remove_dir_all(&path);
        } else if file.contains('~') {
            if let Ok(Some(v)) = current(&path) {
                out.push((v.name, path));
            }
        } else if let Some(name) = legacy_name(&file) {
            match migrate(root, &name, &path) {
                Ok(Some(dir)) => out.push((name, dir)),
                Ok(None) => {}
                Err(e) => left_as_it_is(&path, &e),
            }
        }
    }
    out.sort();
    out.dedup(); // one moved now can be listed too
    out
}

/// Says, once a run for each folder, that a save of the old layout was not moved.
fn left_as_it_is(old: &Path, e: &std::io::Error) {
    static SAID: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    if SAID.lock().unwrap_or_else(|e| e.into_inner()).insert(old.to_owned()) {
        tracing::warn!(folder = %old.display(), %e, "game save: a save of the old layout could not be read whole: left as it is, nothing removed");
    }
}

/// A container of the old layout, read whole.
struct Legacy {
    display: Option<String>,
    /// Each blob's name, its file and its bytes.
    blobs: Vec<(String, PathBuf, Vec<u8>)>,
}

/// The container of the old layout in `old`: an error if any of its blobs, or its display name,
/// cannot be read whole. Files with other names are not counted.
fn legacy_contents(old: &Path) -> std::io::Result<Legacy> {
    use std::io::{Error, ErrorKind::InvalidData};
    let bad = |what: &str| Error::new(InvalidData, what.to_owned());
    if linked(&std::fs::symlink_metadata(old)?) {
        return Err(bad("the folder is a link"));
    }
    let mut blobs = Vec::new();
    let mut left = QUOTA;
    for entry in std::fs::read_dir(old)? {
        let entry = entry?;
        let Some(blob) = entry.file_name().to_str().and_then(legacy_name) else { continue };
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if !meta.is_file() || linked(&meta) || meta.len() > left {
            return Err(bad("a blob that is no file of a save"));
        }
        left -= meta.len();
        let data = std::fs::read(&path)?;
        if data.len() as u64 != meta.len() {
            return Err(bad("a blob changed while it was read"));
        }
        blobs.push((blob, path, data));
    }
    blobs.sort_by(|a, b| a.0.cmp(&b.0));
    if blobs.windows(2).any(|two| two[0].0 == two[1].0) {
        return Err(bad("two blobs of one name"));
    }
    let display = old.join(".display");
    let display = match std::fs::symlink_metadata(&display) {
        Ok(m) if m.is_file() && !linked(&m) => Some(std::fs::read_to_string(&display)?),
        Ok(_) => return Err(bad("a display name that is no file")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    Ok(Legacy { display, blobs })
}

/// The folder of the old layout of container `name` under `root`, if there is one. Looked for by
/// its exact name: the file system would answer for another that differs in case.
fn legacy_dir(root: &Path, name: &str) -> std::io::Result<Option<PathBuf>> {
    let entries = match std::fs::read_dir(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() && entry.file_name().to_str().and_then(legacy_name).as_deref() == Some(name) {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Moves a container of the old layout (blob files named by encoded name,
/// a `.display` file) into a committed version, and only then removes its
/// files. All of it or nothing: where a part cannot be read, an error, and
/// the folder stays as it is. `None`: it has no blob, or the container is
/// already there in the versioned layout (which is then the one read, the
/// old folder kept beside it). Files that are not of the save always stay.
fn migrate(root: &Path, name: &str, old: &Path) -> std::io::Result<Option<PathBuf>> {
    let dir = container_dir(root, name);
    if dir.try_exists()? && current(&dir)?.is_some() {
        return Ok(None);
    }
    let Legacy { display, blobs } = legacy_contents(old)?;
    if blobs.is_empty() {
        return Ok(None);
    }
    let saved = blobs.iter().filter_map(|(_, path, _)| std::fs::metadata(path).ok()?.modified().ok()).max();
    let sources: Vec<_> = blobs.iter().map(|(n, _, d)| (n.as_str(), Source::Data(d))).collect();
    commit(&dir, 1, name, display.as_deref().unwrap_or(""), &sources)?;
    // The title shows the manifest's time: the save's own, not the move's.
    if let Some(saved) = saved {
        let _ = std::fs::File::options().write(true).open(dir.join("v1").join(MANIFEST)).and_then(|f| f.set_modified(saved));
    }
    for (_, path, data) in &blobs {
        if std::fs::read(path).is_ok_and(|now| now == *data) {
            let _ = std::fs::remove_file(path);
        }
    }
    if display.is_some() {
        let _ = std::fs::remove_file(old.join(".display"));
    }
    let _ = std::fs::remove_dir(old); // only if nothing is left in it
    tracing::info!(container = name, blobs = blobs.len(), "game save: a save of the old layout moved to the versioned one");
    Ok(Some(dir))
}

fn used_bytes(root: &Path) -> u64 {
    containers(root)
        .iter()
        .filter_map(|(name, dir)| current_named(dir, name).ok().flatten())
        .map(|v| v.sizes().iter().map(|(_, size)| size).sum::<u64>())
        .sum()
}

struct Provider {
    root: PathBuf,
}
struct Container {
    name: String,
    dir: PathBuf,
}
struct Update {
    name: String,
    dir: PathBuf,
    display: Option<String>,
    /// Blob writes (`Some`) and deletions (`None`), in order.
    changes: Vec<(String, Option<Vec<u8>>)>,
}

/// A handle we gave out.
fn get<'a, T>(handle: *const T) -> Option<&'a T> {
    // SAFETY: handles are boxes we created and the title has not closed.
    unsafe { handle.as_ref() }
}
fn give<T>(value: T) -> *mut T {
    Box::into_raw(Box::new(value))
}
fn take<T>(handle: *mut T) {
    if !handle.is_null() {
        // SAFETY: as in `get`; closing ends the handle.
        drop(unsafe { Box::from_raw(handle) });
    }
}

impl Provider {
    /// The provider for the only user and `config` (the service
    /// configuration id), under `saves`. An empty id names no
    /// configuration, like none: as a folder name it would be the user's
    /// folder itself, where the other configurations' folders are.
    fn open(saves: &Path, config: Option<&str>) -> Result<Provider, HRESULT> {
        let config = config.filter(|c| !c.is_empty()).unwrap_or("default");
        let root = saves
            .join(format!("{:016X}", xuser::XUID))
            .join(file_name(config));
        std::fs::create_dir_all(&root).map_err(|_| NO_ACCESS)?;
        let _saves = saves_lock();
        containers(&root); // converts old containers now
        // FAVELA: the folder in use, said, and the state file (`saveinfo`).
        saveinfo::opened(saves, &snapshot(saves));
        Ok(Provider { root })
    }

    fn remaining(&self) -> u64 {
        let _saves = saves_lock();
        remaining(&self.root)
    }

    fn container(&self, name: &str) -> Container {
        Container {
            name: name.to_owned(),
            dir: container_dir(&self.root, name),
        }
    }
}

/// Quota left under a provider's root, or less if the host disk is fuller.
fn remaining(root: &Path) -> u64 {
    QUOTA
        .saturating_sub(used_bytes(root))
        .min(storage::disk_free(root))
}

/// Why an update writing `written` bytes, `replaced` of them over blobs it
/// replaces, does not fit: past the per-user quota (`used` bytes kept), or
/// past the host disk's `free` bytes, which is not the user's quota (the
/// new version is written before the old one goes, so nothing it replaces
/// counts there).
fn no_room(written: u64, replaced: u64, used: u64, free: u64) -> Option<HRESULT> {
    if written > QUOTA.saturating_sub(used) + replaced {
        Some(QUOTA_EXCEEDED)
    } else if written > free {
        Some(OUT_OF_LOCAL_STORAGE)
    } else {
        None
    }
}

fn io_error(dir: &Path, e: &std::io::Error) -> HRESULT {
    tracing::warn!(dir = %dir.display(), %e, "game save: failed");
    if e.kind() == std::io::ErrorKind::StorageFull {
        OUT_OF_LOCAL_STORAGE
    } else {
        NO_ACCESS
    }
}

impl Update {
    /// Applies the update as one new version of the container.
    fn submit(&self) -> HRESULT {
        self.submit_under(saves_lock())
    }

    /// [`Update::submit`] with the saves' lock in hand.
    fn submit_under(&self, _saves: std::sync::MutexGuard<'static, ()>) -> HRESULT {
        let mut current = match current(&self.dir) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return io_error(&self.dir, &e),
        };
        // A save of the old layout that was busy when the provider opened is moved now; still
        // busy, the update is refused rather than take its place. One that does not read as a
        // save (it never will) stops nothing: it stays on the disk, beside the new one.
        if current.is_none() && let Some(root) = self.dir.parent() {
            let moved = retry_transient_fs(|| match legacy_dir(root, &self.name)? {
                Some(old) => migrate(root, &self.name, &old),
                None => Ok(None),
            });
            match moved {
                Ok(Some(dir)) => current = current_named(&dir, &self.name).ok().flatten(),
                Ok(None) => {}
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {}
                Err(e) => return io_error(&self.dir, &e),
            }
        }
        if current.as_ref().is_some_and(|v| v.name != self.name) {
            // Another container's name hashes alike: never mix the two.
            return NO_ACCESS;
        }
        // The blobs after the update: name → new data or the kept file.
        let mut blobs: Vec<(&str, Source<'_>)> = current
            .iter()
            .flat_map(|v| {
                let kept = v.blobs.iter().enumerate();
                kept.map(|(i, n)| (n.as_str(), Source::Kept(v.blob(i))))
            })
            .collect();
        for (name, data) in &self.changes {
            blobs.retain(|(n, _)| n != name);
            if let Some(data) = data {
                blobs.push((name, Source::Data(data)));
            }
        }
        blobs.sort_by(|a, b| a.0.cmp(b.0));
        let written: usize = blobs
            .iter()
            .map(|(_, s)| match s {
                Source::Data(d) => d.len(),
                Source::Kept(_) => 0,
            })
            .sum();
        if written > MAX_UPDATE {
            return UPDATE_TOO_BIG;
        }
        let replaced: u64 = current.as_ref().map_or(0, |v| {
            let sizes = v.sizes();
            let changed = sizes.iter().filter(|(n, _)| self.changes.iter().any(|(c, _)| c == n));
            changed.map(|(_, size)| size).sum()
        });
        let root = self.dir.parent().unwrap_or(&self.dir);
        let free = storage::disk_free(root);
        if let Some(hr) = no_room(written as u64, replaced, used_bytes(root), free) {
            return hr;
        }
        let display = self.display.as_deref();
        let display = display.or(current.as_ref().map(|v| v.display.as_str()));
        let Some(number) = current.as_ref().map_or(Some(1), |v| v.highest.checked_add(1)) else { return NO_ACCESS };
        // FAVELA (22/12): the stages' times, for the line below.
        let from = std::time::Instant::now();
        if let Err(e) = commit(&self.dir, number, &self.name, display.unwrap_or(""), &blobs) {
            return io_error(&self.dir, &e);
        }
        let committed = from.elapsed();
        // The old version is put away (FAVELA: never removed); a crash here leaves it for later.
        if let Some(old) = &current {
            put_away(&old.dir, &format!("replaced by v{number}"), "");
            step();
        }
        // FAVELA: said, photographed, in the state file and in the restore points (`saveinfo`).
        if let Some(saves) = saves_of(&self.dir) {
            let by_hand = saveinfo::saved(saves, &snapshot(saves), &self.name, number);
            // The achievement of ten saves by hand (`larp_gpu::achievements`).
            #[cfg(not(test))]
            if saveinfo::is_save_slot(&self.name) {
                larp_gpu::achievements::save_written();
            }
            #[cfg(not(test))]
            if by_hand {
                larp_gpu::achievements::note(larp_gpu::achievements::Note::ManualSave);
            }
            #[cfg(test)]
            let _ = by_hand;
        }
        tracing::info!(
            container = %self.name,
            version = number,
            commit_us = committed.as_micros() as u64,
            after_us = from.elapsed().saturating_sub(committed).as_micros() as u64,
            "game save: the update's stages (written and flushed; then put away, said, state file, restore point)"
        );
        S_OK
    }
}

/// FAVELA: the title's `saves` folder `path` is inside (a container's or a provider's folder),
/// if it is inside one: tests with a temporary folder have none, and tell nothing outside.
fn saves_of(path: &Path) -> Option<&Path> {
    path.ancestors().skip(1).find(|a| a.file_name().is_some_and(|n| n == "saves"))
}

/// FAVELA: the committed version of every container under the `saves` folder, as `saveinfo` lists
/// them (with the lock held).
fn snapshot(saves: &Path) -> Vec<Listed> {
    let folders = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
        v.sort();
        v
    };
    let last = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = Vec::new();
    for user in folders(saves) {
        for config in folders(&user) {
            for (name, dir) in containers(&config) {
                let Ok(Some(v)) = current_named(&dir, &name) else { continue };
                let number = v.dir.file_name().and_then(|n| version_number(&n.to_string_lossy())).unwrap_or(v.highest);
                let modified = std::fs::metadata(v.dir.join(MANIFEST))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                let head = std::fs::File::open(v.blob(0))
                    .map(|f| {
                        use std::io::Read as _;
                        let mut head = Vec::new();
                        let _ = f.take(saveinfo::HEAD as u64).read_to_end(&mut head);
                        head
                    })
                    .unwrap_or_default();
                out.push(Listed {
                    user: last(&user),
                    config: last(&config),
                    folder: last(&dir),
                    bytes: v.sizes().iter().map(|(_, s)| s).sum(),
                    blobs: v.blobs.len(),
                    name,
                    display: v.display.clone(),
                    number,
                    dir: v.dir,
                    modified,
                    head,
                });
            }
        }
    }
    out
}

/// `name` as the folder name of a container's photos.
pub(super) fn file_name_of(name: &str) -> String {
    file_name(name)
}

/// The clock of the restore points: a point if a save is new since the last and five minutes have gone.
pub(super) fn tick() {
    let saves = runtime::title().saves();
    if saves.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        return;
    }
    let _saves = saves_lock();
    saveinfo::tick(&saves, &snapshot(&saves));
}

/// The title ends: a point of the last saves, if any is new.
pub(crate) fn finish() {
    let saves = runtime::title().saves();
    if saves.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        return;
    }
    let _saves = saves_lock();
    saveinfo::finish(&saves, &snapshot(&saves));
}

/// The end waits for the save being written and for those in line, takes the lock for good, and gives
/// up at its time.
#[test]
fn the_end_waits_for_the_save_being_written_and_begins_no_other() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    static ONE: Mutex<()> = Mutex::new(());
    static WRITTEN: AtomicBool = AtomicBool::new(false);
    let held = ONE.lock().unwrap();
    assert!(!last_turn(&ONE, || true, Instant::now() + Duration::from_millis(20)), "not cut");
    let end = std::thread::spawn(|| {
        let whole = last_turn(&ONE, || true, Instant::now() + Duration::from_secs(60));
        (whole, WRITTEN.load(Ordering::SeqCst))
    });
    std::thread::sleep(Duration::from_millis(30));
    WRITTEN.store(true, Ordering::SeqCst);
    drop(held);
    assert_eq!(end.join().unwrap(), (true, true));
    assert!(ONE.try_lock().is_err(), "kept to the end");
    // One handed to a thread of ours and not written yet.
    static OTHER: Mutex<()> = Mutex::new(());
    assert!(!last_turn(&OTHER, || false, Instant::now() + Duration::from_millis(20)));
    assert!(OTHER.try_lock().is_ok());
}

#[cfg(test)]
fn test_root(what: &str) -> PathBuf {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("larp-{what}-{}-{unique}", std::process::id()))
}

#[cfg(test)]
fn put_away_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join(OLD_VERSIONS))
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

/// FAVELA, the case of 09/12: v326 (an older line of saves) beside v264 (the newer one), both
/// complete. The highest complete is still the one read, and the other is put away, not removed.
#[cfg(test)]
#[test]
fn two_lines_of_saves_keep_the_one_not_taken() {
    let root = test_root("two-lines");
    let dir = container_dir(&root, "SARC0015");
    commit(&dir, 326, "SARC0015", "", &[("data", Source::Data(b"07/12"))]).unwrap();
    commit(&dir, 264, "SARC0015", "", &[("data", Source::Data(b"08/12"))]).unwrap();
    std::fs::create_dir_all(dir.join("v327.new")).unwrap();
    let c = Container { dir: dir.clone(), name: "SARC0015".into() };
    assert_eq!(read(&c, None).unwrap()[0].1, b"07/12");
    assert!(dir.join("v326").is_dir());
    assert!(!dir.join("v264").exists());
    assert!(!dir.join("v327.new").exists(), "a leftover staged version is still removed");
    let away = put_away_names(&dir);
    assert_eq!(away.len(), 1, "{away:?}");
    assert!(away[0].starts_with("outra-linha-v264-"), "{away:?}");
    let kept = dir.join(OLD_VERSIONS).join(&away[0]);
    assert_eq!(std::fs::read(kept.join("0")).unwrap(), b"08/12");
    assert!(kept.join(MANIFEST).is_file());
    // Revisão: twelve saves on the line taken prune the replaced versions, never the other line.
    for i in 0..12u32 {
        let update = Update { dir: dir.clone(), name: "SARC0015".into(), display: None,
            changes: vec![("data".into(), Some(i.to_string().into_bytes()))] };
        assert_eq!(update.submit(), S_OK);
    }
    let away = put_away_names(&dir);
    assert_eq!(away.len(), OLD_KEPT + 1, "{away:?}");
    let other: Vec<_> = away.iter().filter(|n| n.starts_with(OTHER_LINE)).collect();
    assert_eq!(other.len(), 1, "{away:?}");
    assert_eq!(std::fs::read(dir.join(OLD_VERSIONS).join(other[0]).join("0")).unwrap(), b"08/12");
    assert!(!away.iter().any(|n| n.starts_with("v326-")), "v326 is the oldest replaced one: {away:?}");
    std::fs::remove_dir_all(root).unwrap();
}

/// Revisão: the title's delete keeps the container (its version and its put-away ones) in
/// `.apagadas`, out of the title's sight; the ten newest deletes stay there.
#[cfg(test)]
#[test]
fn a_deleted_container_is_kept_out_of_sight() {
    let root = test_root("deleted");
    let dir = container_dir(&root, "slot");
    commit(&dir, 1, "slot", "", &[("data", Source::Data(b"1"))]).unwrap();
    let update = Update { dir: dir.clone(), name: "slot".into(), display: None,
        changes: vec![("data".into(), Some(b"2".to_vec()))] };
    assert_eq!(update.submit(), S_OK);
    assert_eq!(delete(&root, "slot"), S_OK);
    assert!(!dir.exists());
    assert!(containers(&root).is_empty(), "the title no longer sees it");
    let names = |d: &Path| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    let kept = names(&root.join(DELETED));
    assert_eq!(kept.len(), 1, "{kept:?}");
    let folder = dir.file_name().unwrap().to_string_lossy().into_owned();
    assert!(kept[0].starts_with(&format!("{folder}-")), "{kept:?}");
    let slot = root.join(DELETED).join(&kept[0]);
    assert_eq!(std::fs::read(slot.join("v2").join("0")).unwrap(), b"2");
    assert_eq!(put_away_names(&slot).len(), 1);
    // Eleven more deletes of the same slot, in the same minute or not: the ten newest stay.
    for i in 2..=12u32 {
        commit(&dir, 1, "slot", "", &[("data", Source::Data(i.to_string().as_bytes()))]).unwrap();
        assert_eq!(delete(&root, "slot"), S_OK);
    }
    let kept = names(&root.join(DELETED));
    assert_eq!(kept.len(), DELETED_KEPT, "{kept:?}");
    let data: std::collections::BTreeSet<u32> = kept.iter()
        .map(|k| String::from_utf8(std::fs::read(root.join(DELETED).join(k).join("v1").join("0")).unwrap()).unwrap().parse().unwrap())
        .collect();
    assert_eq!(data, (3..=12).collect(), "the two oldest deletes went: {kept:?}");
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(test)]
#[test]
fn deleted_names_sort_by_time_then_number() {
    assert_eq!(deleted_key("slot~0123456789abcdef-20261209-1200"), Some(("20261209-1200".into(), 1)));
    assert_eq!(deleted_key("a-b~0123456789abcdef-20261209-1200-12"), Some(("20261209-1200".into(), 12)));
    assert_eq!(deleted_key("slot~0123456789abcdef"), None);
    assert_eq!(deleted_key("notes"), None);
    assert!(deleted_key("s~0123456789abcdef-20261209-1200-12") > deleted_key("s~0123456789abcdef-20261209-1200-2"));
}

/// Each update puts the version it replaces away; only the 10 newest stay there.
#[cfg(test)]
#[test]
fn updates_keep_the_ten_newest_replaced_versions() {
    let root = test_root("ten-newest");
    let dir = container_dir(&root, "slot");
    commit(&dir, 1, "slot", "", &[("data", Source::Data(b"1"))]).unwrap();
    for i in 2..=13u32 {
        let update = Update { dir: dir.clone(), name: "slot".into(), display: None,
            changes: vec![("data".into(), Some(i.to_string().into_bytes()))] };
        assert_eq!(update.submit(), S_OK);
    }
    assert!(dir.join("v13").is_dir());
    let away = put_away_names(&dir);
    assert_eq!(away.len(), OLD_KEPT, "{away:?}");
    let numbers: std::collections::BTreeSet<u64> =
        away.iter().filter_map(|n| version_number(n.split_once('-').unwrap().0)).collect();
    assert_eq!(numbers, (3..=12).collect(), "the oldest two (v1, v2) went: {away:?}");
    let c = Container { dir: dir.clone(), name: "slot".into() };
    assert_eq!(read(&c, None).unwrap()[0].1, b"13");
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(test)]
#[test]
fn stamps_are_the_calendars() {
    assert_eq!(stamp_of(0), "19700101-0000");
    // 2026-12-08 16:39:59 UTC
    assert_eq!(stamp_of(1_796_747_999), "20261208-1639");
    // 2000-02-29 23:59
    assert_eq!(stamp_of(951_868_740), "20000229-2359");
}

#[cfg(test)]
#[test]
fn a_bad_newer_version_does_not_displace_the_last_complete_save() {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("larp-recover-{}-{unique}", std::process::id()));
    let dir = container_dir(&root, "test");
    commit(&dir, 1, "test", "", &[("checkpoint", Source::Data(b"last good"))]).unwrap();
    std::fs::create_dir(dir.join("v2")).unwrap();
    std::fs::write(dir.join("v2/manifest"), b"torn").unwrap();
    std::fs::create_dir(dir.join("v3")).unwrap();
    std::fs::write(dir.join("v3/manifest"), manifest("test", "", &["missing"])).unwrap();
    commit(&dir, 4, "another slot", "", &[("checkpoint", Source::Data(b"wrong slot"))]).unwrap();
    std::fs::create_dir(dir.join("v09")).unwrap();
    let c = Container { dir: dir.clone(), name: "test".into() };
    assert_eq!(read(&c, None).unwrap()[0].1, b"last good");
    let update = Update { dir: dir.clone(), name: "test".into(), display: None,
        changes: vec![("checkpoint".into(), Some(b"next".to_vec()))] };
    assert_eq!(update.submit(), S_OK);
    assert!(dir.join("v5/manifest").is_file());
    assert_eq!(read(&c, None).unwrap()[0].1, b"next");
    assert!(dir.join("v09").is_dir());
    std::fs::remove_dir_all(root).unwrap();
}

/// A newer version whose manifest lost its tail (#5210) does not displace
/// the last complete save. Cut at a string boundary, the manifest still
/// parses, with fewer blob names (or none) whose files the version holds,
/// and before the count it was read as the whole save, pruning the older one.
#[cfg(test)]
#[test]
fn a_newer_version_with_a_torn_manifest_does_not_displace_the_last_complete_save() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("larp-torn-{}-{unique}", std::process::id()));
    let full = manifest("slot", "Slot", &["a", "b", "c"]);
    let mut displaced = Vec::new();
    for cut in 0..full.len() {
        let root = base.join(cut.to_string());
        let dir = container_dir(&root, "slot");
        let old = [
            ("a", Source::Data(b"old a")),
            ("b", Source::Data(b"old b")),
            ("c", Source::Data(b"old c")),
        ];
        commit(&dir, 1, "slot", "Slot", &old).unwrap();
        let new = [
            ("a", Source::Data(b"new a")),
            ("b", Source::Data(b"new b")),
            ("c", Source::Data(b"new c")),
        ];
        commit(&dir, 2, "slot", "Slot", &new).unwrap();
        std::fs::write(dir.join("v2").join(MANIFEST), &full[..cut]).unwrap();
        let c = Container {
            dir: dir.clone(),
            name: "slot".into(),
        };
        let read = read(&c, None);
        if !dir.join("v1").is_dir()
            || read
                .as_ref()
                .map_or(true, |b| b.len() != 3 || b[0].1 != b"old a")
        {
            displaced.push(cut);
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(
        displaced,
        [0_usize; 0],
        "cuts of {} bytes that displaced v1",
        full.len()
    );
}

/// The count sits beside the manifest, which keeps its bytes, so a build
/// without the count still reads the saves this one writes. A version from
/// before the count (no `blobs` file) and an empty save still load; a count
/// that does not match, or was itself cut short, is skipped.
#[cfg(test)]
#[test]
fn the_blob_count_keeps_old_and_empty_saves_readable() {
    assert_eq!(
        manifest("s", "", &["ab"]),
        b"\x01\0\0\0s\0\0\0\0\x02\0\0\0ab"
    );
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("larp-count-{}-{unique}", std::process::id()));
    let names = |dir: &Path, name: &str| {
        let c = Container {
            dir: dir.to_owned(),
            name: name.into(),
        };
        read(&c, None)
            .unwrap()
            .into_iter()
            .map(|(n, d)| (n, String::from_utf8(d).unwrap()))
            .collect::<Vec<_>>()
    };

    // Written before the count.
    let dir = container_dir(&root, "old");
    commit(&dir, 1, "old", "", &[("a", Source::Data(b"kept"))]).unwrap();
    assert_eq!(
        std::fs::read(dir.join("v1").join(BLOB_COUNT)).unwrap(),
        1_u32.to_le_bytes()
    );
    std::fs::remove_file(dir.join("v1").join(BLOB_COUNT)).unwrap();
    assert_eq!(names(&dir, "old"), [("a".to_owned(), "kept".to_owned())]);

    // An empty save is a whole one. FAVELA: the older version is put away
    // (`.antigas`), not removed; either way it leaves the container.
    let dir = container_dir(&root, "empty");
    commit(&dir, 1, "empty", "", &[("a", Source::Data(b"first"))]).unwrap();
    commit(&dir, 2, "empty", "", &[]).unwrap();
    assert!(names(&dir, "empty").is_empty());
    assert!(!dir.join("v1").exists());

    // A count that does not match the manifest, or is cut short.
    for count in [&2_u32.to_le_bytes()[..], &[1, 0][..], &[][..]] {
        let dir = container_dir(&root.join(count.len().to_string()), "bad");
        commit(&dir, 1, "bad", "", &[("a", Source::Data(b"good"))]).unwrap();
        commit(&dir, 2, "bad", "", &[("a", Source::Data(b"newer"))]).unwrap();
        std::fs::write(dir.join("v2").join(BLOB_COUNT), count).unwrap();
        assert_eq!(
            names(&dir, "bad"),
            [("a".to_owned(), "good".to_owned())],
            "count {count:?}"
        );
        assert!(dir.join("v1").is_dir());
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Deletes a container: renamed away (one step), then removed.
fn delete(root: &Path, name: &str) -> HRESULT {
    let _saves = saves_lock();
    let dir = container_dir(root, name);
    let committed = match current_named(&dir, name) {
        Ok(v) => v.is_some(),
        Err(e) => return io_error(&dir, &e),
    };
    // What is left of the old layout would come back as the save: kept in `.apagadas` too, first.
    match legacy_dir(root, name) {
        Ok(Some(old)) if !keep_deleted(root, &old) => return NO_ACCESS,
        Ok(_) => {}
        Err(e) => return io_error(&dir, &e),
    }
    if !committed {
        return S_OK;
    }
    // FAVELA (revisão): kept in `.apagadas`, out of the title's sight, not removed.
    step();
    if keep_deleted(root, &dir) {
        step();
        told_deleted(root, name);
        return S_OK;
    }
    let gone = dir.with_extension("gone");
    let _ = std::fs::remove_dir_all(&gone);
    step();
    if let Err(e) = retry_transient_fs(|| std::fs::rename(&dir, &gone)) {
        return io_error(&dir, &e);
    }
    step();
    // Only where it could not be kept: removed as before, with its put-away versions; said.
    tracing::warn!(container = %dir.display(), "game save: container deleted by the game and removed (with its {OLD_VERSIONS} folder)");
    let _ = std::fs::remove_dir_all(&gone);
    told_deleted(root, name);
    S_OK
}

/// FAVELA: the delete of container `name` under provider root `root` is said and written in the state (`saveinfo`).
fn told_deleted(root: &Path, name: &str) {
    if let Some(saves) = saves_of(root) {
        saveinfo::deleted(saves, &snapshot(saves), name);
    }
}

/// Saves as other engines of the family leave them, and the old layout: trees made up here, like
/// theirs (never a real save).
#[cfg(test)]
mod import_tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(what: &str) -> Folder {
            let root = test_root(what);
            std::fs::create_dir_all(&root).unwrap();
            Folder(root)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const DATA: &str = "Save Game Data";
    const HEADER: &str = "Save Game Header";

    /// A version as a fork writes it: `0`, `1`, `manifest` and, by some, `blobs`.
    fn version(root: &Path, name: &str, number: u64, data: &[u8], count: bool) -> PathBuf {
        let v = container_dir(root, name).join(format!("v{number}"));
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join("0"), data).unwrap();
        std::fs::write(v.join("1"), [7; 296]).unwrap();
        std::fs::write(v.join(MANIFEST), manifest(name, "Invented", &[DATA, HEADER])).unwrap();
        if count {
            std::fs::write(v.join(BLOB_COUNT), 2_u32.to_le_bytes()).unwrap();
        }
        v
    }

    /// A container of the old layout: each blob a file, the display name apart.
    fn old(root: &Path, name: &str, data: &[u8]) -> PathBuf {
        let dir = root.join(file_name(name));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file_name(DATA)), data).unwrap();
        std::fs::write(dir.join(file_name(HEADER)), b"header").unwrap();
        std::fs::write(dir.join(".display"), "Invented").unwrap();
        dir
    }

    fn data_of(root: &Path, name: &str) -> Option<Vec<u8>> {
        let c = Container { name: name.into(), dir: container_dir(root, name) };
        read(&c, Some(vec![DATA.into()])).ok().map(|mut b| b.remove(0).1)
    }

    fn save(root: &Path, name: &str, changes: &[(&str, &[u8])]) -> HRESULT {
        let changes = changes.iter().map(|(n, d)| ((*n).to_owned(), Some(d.to_vec()))).collect();
        Update { name: name.into(), dir: container_dir(root, name), display: None, changes }.submit()
    }

    fn listed(root: &Path) -> Vec<String> {
        containers(root).into_iter().map(|c| c.0).collect()
    }

    #[test]
    fn saves_of_every_fork_open_and_are_saved_over() {
        // With the count (Vodka from 0.7.0, tequila, Cal), and without (before it, Darner, VIctory).
        for count in [true, false] {
            let root = Folder::new("fork");
            for name in ["SARC0000", "SARC0015", "Player", "SettingsProfileSettings"] {
                version(&root.0, name, 14, name.as_bytes(), count);
            }
            assert_eq!(listed(&root.0), ["Player", "SARC0000", "SARC0015", "SettingsProfileSettings"]);
            assert_eq!(data_of(&root.0, "SARC0015").unwrap(), b"SARC0015");
            assert_eq!(save(&root.0, "SARC0015", &[(DATA, b"ours")]), S_OK);
            let dir = container_dir(&root.0, "SARC0015");
            let v = current_named(&dir, "SARC0015").unwrap().unwrap();
            assert_eq!((v.highest, v.display.as_str(), v.blobs.len()), (15, "Invented", 2));
            assert_eq!(data_of(&root.0, "SARC0015").unwrap(), b"ours");
            assert_eq!(std::fs::read(v.blob(1)).unwrap(), [7; 296], "the header kept");
            assert!(v.dir.join(BLOB_COUNT).is_file(), "what Vodka reads from 0.7.0 on");
        }
    }

    #[test]
    fn a_torn_newest_version_of_a_fork_gives_way_to_the_one_before() {
        for count in [true, false] {
            let root = Folder::new("torn");
            version(&root.0, "SARC0015", 3, b"whole", count);
            let torn = version(&root.0, "SARC0015", 4, b"torn", count);
            std::fs::remove_file(torn.join("1")).unwrap();
            let cut = version(&root.0, "SARC0015", 5, b"cut", count);
            let bytes = std::fs::read(cut.join(MANIFEST)).unwrap();
            std::fs::write(cut.join(MANIFEST), &bytes[..bytes.len() - 3]).unwrap();
            assert_eq!(data_of(&root.0, "SARC0015").unwrap(), b"whole");
            assert_eq!(save(&root.0, "SARC0015", &[(DATA, b"next")]), S_OK);
            assert!(container_dir(&root.0, "SARC0015").join("v6").is_dir());
            assert_eq!(data_of(&root.0, "SARC0015").unwrap(), b"next");
        }
    }

    #[test]
    fn an_old_layout_is_moved_whole_and_what_is_not_of_it_stays() {
        let root = Folder::new("old-layout");
        let dir = old(&root.0, "SARC0003", b"legacy");
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000);
        for file in [DATA, HEADER] {
            std::fs::File::options().write(true).open(dir.join(file_name(file))).unwrap().set_modified(when).unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        let clean = old(&root.0, "SARC0004", b"clean");
        assert_eq!(listed(&root.0), ["SARC0003", "SARC0004"]);
        assert_eq!(data_of(&root.0, "SARC0003").unwrap(), b"legacy");
        let v = current_named(&container_dir(&root.0, "SARC0003"), "SARC0003").unwrap().unwrap();
        assert_eq!(v.display, "Invented");
        assert_eq!(std::fs::metadata(v.dir.join(MANIFEST)).unwrap().modified().unwrap(), when);
        assert!(!clean.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(std::fs::read_to_string(dir.join("notes.txt")).unwrap(), "mine");
        // The folder left has no blob: no save of its own, now or after a delete.
        assert_eq!(delete(&root.0, "SARC0003"), S_OK);
        assert_eq!(listed(&root.0), ["SARC0004"]);
    }

    #[test]
    fn a_folder_that_is_no_save_is_left_alone() {
        let root = Folder::new("alien");
        for (folder, file) in [("my notes", "page"), ("backup", "save.bak")] {
            std::fs::create_dir_all(root.0.join(folder)).unwrap();
            std::fs::write(root.0.join(folder).join(file), "x").unwrap();
        }
        assert!(listed(&root.0).is_empty());
        assert!(root.0.join("my notes").join("page").is_file() && root.0.join("backup").join("save.bak").is_file());
        assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 2);
    }

    /// A blob that is no file: before 20/12 the rest was moved without it and the folder removed.
    #[test]
    fn an_old_layout_with_a_bad_blob_loses_nothing() {
        let root = Folder::new("bad-blob");
        let dir = old(&root.0, "SARC0003", b"legacy");
        let header = dir.join(file_name(HEADER));
        std::fs::remove_file(&header).unwrap();
        std::fs::create_dir(&header).unwrap();
        assert!(listed(&root.0).is_empty());
        assert_eq!(std::fs::read(dir.join(file_name(DATA))).unwrap(), b"legacy");
        assert!(!container_dir(&root.0, "SARC0003").exists());
        // It stops no new save in its slot, and stays.
        assert_eq!(save(&root.0, "SARC0003", &[(DATA, b"new")]), S_OK);
        assert_eq!(data_of(&root.0, "SARC0003").unwrap(), b"new");
        assert_eq!(std::fs::read(dir.join(file_name(DATA))).unwrap(), b"legacy");
        // Deleted by the title: neither comes back, both are kept.
        assert_eq!(delete(&root.0, "SARC0003"), S_OK);
        assert!(listed(&root.0).is_empty() && !dir.exists());
        assert_eq!(std::fs::read_dir(root.0.join(DELETED)).unwrap().count(), 2);
    }

    /// A blob another program holds: nothing is moved until all of it can be read, and a save
    /// meanwhile is refused, not put in its place.
    #[cfg(windows)]
    #[test]
    fn an_old_layout_held_open_waits_for_all_of_it() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let root = Folder::new("held");
        let dir = old(&root.0, "SARC0003", b"legacy");
        let held = std::fs::File::options().read(true).share_mode(0).open(dir.join(file_name(HEADER))).unwrap();
        assert!(listed(&root.0).is_empty());
        assert_eq!(save(&root.0, "SARC0003", &[(DATA, b"new")]), NO_ACCESS);
        assert_eq!(std::fs::read(dir.join(file_name(DATA))).unwrap(), b"legacy");
        drop(held);
        // Moved first, then saved over: the blob not written is the old one's.
        assert_eq!(save(&root.0, "SARC0003", &[(DATA, b"new")]), S_OK);
        let c = Container { name: "SARC0003".into(), dir: container_dir(&root.0, "SARC0003") };
        assert_eq!(read(&c, None).unwrap(), [(DATA.to_owned(), b"new".to_vec()), (HEADER.to_owned(), b"header".to_vec())]);
        assert!(!dir.exists());
    }

    #[test]
    fn both_layouts_of_one_save_the_versioned_one_is_read_and_the_old_kept() {
        let root = Folder::new("both");
        let dir = old(&root.0, "SARC0003", b"legacy");
        version(&root.0, "SARC0003", 2, b"versioned", false);
        assert_eq!(listed(&root.0), ["SARC0003"], "once");
        assert_eq!(data_of(&root.0, "SARC0003").unwrap(), b"versioned");
        assert_eq!(std::fs::read(dir.join(file_name(DATA))).unwrap(), b"legacy");
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_not_moved_nor_emptied() {
        let root = Folder::new("junction");
        let elsewhere = Folder::new("junction-target");
        let dir = old(&elsewhere.0, "SARC0003", b"theirs");
        let link = root.0.join("SARC0003");
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&dir).output().unwrap();
        assert!(made.status.success());
        assert!(listed(&root.0).is_empty());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        let _ = std::fs::remove_dir(&link);
    }

    /// By hand, on copies of real saves (a provider's folders, one for each fork, in
    /// `XGAMESAVE_TEST_REAL`): each container is read whole and saved over, on a copy of the copy.
    #[test]
    #[ignore = "needs copies of real saves in XGAMESAVE_TEST_REAL"]
    fn copies_of_real_saves_open_and_are_saved_over() {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap().flatten() {
                let to = to.join(e.file_name());
                if e.path().is_dir() { copy(&e.path(), &to) } else { drop(std::fs::copy(e.path(), to).unwrap()) }
            }
        }
        let real = PathBuf::from(std::env::var_os("XGAMESAVE_TEST_REAL").expect("XGAMESAVE_TEST_REAL"));
        for fork in std::fs::read_dir(real).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("fork-")) {
            let root = Folder::new("real");
            copy(&fork.path(), &root.0);
            let found = containers(&root.0);
            let folders = std::fs::read_dir(&root.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains('~')).count();
            assert!(!found.is_empty() && found.len() == folders, "{:?}", fork.file_name());
            for (name, dir) in found {
                let before = current_named(&dir, &name).unwrap().unwrap();
                let c = Container { name: name.clone(), dir: dir.clone() };
                let blobs = read(&c, None).unwrap();
                let (first, data) = &blobs[0];
                assert_eq!(save(&root.0, &name, &[(first, data)]), S_OK);
                let after = current_named(&dir, &name).unwrap().unwrap();
                assert_eq!((after.highest, &after.display), (before.highest + 1, &before.display));
                assert_eq!(read(&c, None).unwrap(), blobs);
                println!("{:?} {name} v{} -> v{}, {} blobs the same", fork.file_name(), before.highest, after.highest, blobs.len());
            }
        }
    }
}

/// Reads the named blobs (all of them for `None`) of a container.
fn read(c: &Container, names: Option<Vec<String>>) -> Result<Vec<(String, Vec<u8>)>, HRESULT> {
    let _saves = saves_lock();
    let version = current_named(&c.dir, &c.name)
        .map_err(|e| io_error(&c.dir, &e))?
        .ok_or(BLOB_NOT_FOUND)?;
    // The achievements a loaded save brings are told together (`larp_gpu::achievements`).
    #[cfg(not(test))]
    if saveinfo::is_save_slot(&c.name) {
        larp_gpu::achievements::save_read();
    }
    let names = names.unwrap_or_else(|| version.blobs.clone());
    names
        .into_iter()
        .map(|name| {
            let i = version.blobs.iter().position(|b| *b == name).ok_or(BLOB_NOT_FOUND)?;
            let data = retry_transient_fs(|| std::fs::read(version.blob(i)))
                .map_err(|e| io_error(&c.dir, &e))?;
            Ok((name, data))
        })
        .collect()
}

/// One blob as the public API lays it out: name, size, data.
const BLOB: usize = 24;

/// Blobs laid out as the title reads them: the blob array, then each name
/// (NUL-terminated) and its data, with pointers `base` plus offset.
fn layout(blobs: &[(String, Vec<u8>)], base: usize) -> Vec<u8> {
    let mut out = vec![0u8; blobs.len() * BLOB];
    for (i, (name, data)) in blobs.iter().enumerate() {
        let name_at = base + out.len();
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        let data_at = base + out.len();
        out.extend_from_slice(data);
        let entry = &mut out[i * BLOB..(i + 1) * BLOB];
        entry[..8].copy_from_slice(&name_at.to_le_bytes());
        entry[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        entry[16..].copy_from_slice(&data_at.to_le_bytes());
    }
    out
}

/// The names a title passes (`count` strings, or all blobs if null).
fn names(names: *const *const c_char, count: u32) -> Option<Vec<String>> {
    if names.is_null() {
        return None;
    }
    // SAFETY: the title passes `count` strings.
    let names = unsafe { std::slice::from_raw_parts(names, count as usize) };
    Some(names.iter().map(|&n| text(n).unwrap_or_default()).collect())
}

type This = *const Object;
type ContainerCallback = extern "system" fn(*const ContainerInfo, *mut c_void) -> bool;
type BlobCallback = extern "system" fn(*const BlobInfo, *mut c_void) -> bool;

#[repr(C)]
pub struct ContainerInfo {
    pub name: *const c_char,
    pub display_name: *const c_char,
    pub blob_count: u32,
    pub total_size: u64,
    pub last_modified: i64,
    pub needs_sync: bool,
}

#[repr(C)]
pub struct BlobInfo {
    pub name: *const c_char,
    pub size: u32,
}

/// Calls `callback` with the information of each container that passes
/// `keep` until it returns false; never under our lock (it may call us).
fn report(root: &Path, keep: impl Fn(&str) -> bool, context: *mut c_void, callback: ContainerCallback) {
    let infos: Vec<(CString, CString, u32, u64, i64)> = {
        let _saves = saves_lock();
        containers(root)
            .into_iter()
            .filter(|(name, _)| keep(name))
            .filter_map(|(name, dir)| current_named(&dir, &name).ok().flatten())
            .map(|v| {
                let modified = std::fs::metadata(v.dir.join(MANIFEST))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                let size = v.sizes().iter().map(|(_, s)| s).sum();
                let count = v.blobs.len() as u32;
                (cstring(&v.name), cstring(&v.display), count, size, modified)
            })
            .collect()
    };
    for (name, display, blob_count, total_size, last_modified) in &infos {
        let info = ContainerInfo {
            name: name.as_ptr(),
            display_name: display.as_ptr(),
            blob_count: *blob_count,
            total_size: *total_size,
            last_modified: *last_modified,
            needs_sync: false,
        };
        if !callback(&info, context) {
            break;
        }
    }
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

static INIT: u8 = 0;
static QUOTA_CALL: u8 = 0;
static DELETE: u8 = 0;
static READ: u8 = 0;
static SUBMIT: u8 = 0;

extern "system" fn initialize_async(
    _: This,
    _user: *const c_void,
    config: *const c_char,
    _sync_on_demand: bool,
    block: *mut AsyncBlock,
) -> HRESULT {
    let saves = runtime::title().saves();
    let result = if saves.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        Err(NO_ACCESS)
    } else {
        Provider::open(&saves, text(config).as_deref()).map(|p| xasync::bytes(give(p)))
    };
    xasync::finished_with(block, (&raw const INIT).cast(), result)
}
extern "system" fn initialize_result(
    _: This,
    block: *mut AsyncBlock,
    out: *mut *mut Provider,
) -> HRESULT {
    xasync::result(block, (&raw const INIT).cast(), out)
}
extern "system" fn close_provider(_: This, provider: *mut Provider) {
    take(provider);
}

extern "system" fn quota_async(
    _: This,
    provider: *const Provider,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = get(provider)
        .ok_or(E_INVALIDARG)
        .map(|p| xasync::bytes(p.remaining() as i64));
    xasync::finished_with(block, (&raw const QUOTA_CALL).cast(), result)
}
extern "system" fn quota_result(_: This, block: *mut AsyncBlock, out: *mut i64) -> HRESULT {
    xasync::result(block, (&raw const QUOTA_CALL).cast(), out)
}

extern "system" fn delete_async(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    let hr = match (get(provider), text(name)) {
        (Some(p), Some(name)) if valid_container(&name) => delete(&p.root, &name),
        (Some(_), Some(_)) => INVALID_CONTAINER_NAME,
        _ => E_INVALIDARG,
    };
    xasync::finished(block, (&raw const DELETE).cast(), hr)
}
extern "system" fn delete_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const DELETE).cast(), 0, none, none.cast())
}

/// Reports the container if it exists; a missing one is no error, the
/// callback just does not run.
extern "system" fn container_info(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(name), Some(callback)) = (get(provider), text(name), callback) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    report(&p.root, |n| n == name, context, callback);
    S_OK
}

extern "system" fn enumerate_containers(
    _: This,
    provider: *const Provider,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(callback)) = (get(provider), callback) else {
        return E_INVALIDARG;
    };
    report(&p.root, |_| true, context, callback);
    // FAVELA: said once for each listing (`saveinfo`).
    if let Some(saves) = saves_of(&p.root) {
        let _saves = saves_lock();
        saveinfo::enumerated(&snapshot(saves));
    }
    S_OK
}

/// The container exists once an update to it is submitted.
extern "system" fn create_container(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    out: *mut *mut Container,
) -> HRESULT {
    let (Some(p), Some(name)) = (get(provider), text(name)) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    put(out, give(p.container(&name)))
}
extern "system" fn close_container(_: This, container: *mut Container) {
    take(container);
}

extern "system" fn enumerate_blobs(
    _: This,
    container: *const Container,
    prefix: *const c_char,
    context: *mut c_void,
    callback: Option<BlobCallback>,
) -> HRESULT {
    let (Some(c), Some(callback)) = (get(container), callback) else {
        return E_INVALIDARG;
    };
    let prefix = text(prefix).unwrap_or_default();
    let blobs = {
        let _saves = saves_lock();
        let version = current_named(&c.dir, &c.name).ok().flatten();
        version.map(|v| v.sizes()).unwrap_or_default()
    };
    for (name, size) in blobs.into_iter().filter(|(n, _)| n.starts_with(&prefix)) {
        let name = cstring(&name);
        let info = BlobInfo {
            name: name.as_ptr(),
            size: size as u32,
        };
        if !callback(&info, context) {
            break;
        }
    }
    S_OK
}

extern "system" fn read_blobs(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: *mut u32,
    size: usize,
    out: *mut u8,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    // SAFETY: the title passes its count.
    let wanted = unsafe { count.as_ref() }.copied().unwrap_or(0);
    let blobs = match read(c, names(blob_names, wanted)) {
        Ok(blobs) => blobs,
        Err(hr) => return hr,
    };
    let bytes = layout(&blobs, out as usize);
    if out.is_null() || size < bytes.len() {
        return BUFFER_TOO_SMALL;
    }
    // SAFETY: the buffer holds `size` bytes, checked above.
    unsafe { out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    put(count, blobs.len() as u32)
}

/// Read at once; the result holds the layout with pointers relative to the
/// title's buffer, fixed up when the title takes it.
extern "system" fn read_async(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: u32,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = match get(container) {
        Some(c) => read(c, names(blob_names, count)).map(|blobs| layout(&blobs, 0)),
        None => Err(E_INVALIDARG),
    };
    xasync::finished_with(block, (&raw const READ).cast(), result)
}
extern "system" fn read_result(
    _: This,
    block: *mut AsyncBlock,
    size: usize,
    out: *mut u8,
    count: *mut u32,
) -> HRESULT {
    let mut used = 0;
    let hr = xasync::XAsyncGetResult(block, (&raw const READ).cast(), size, out.cast(), &mut used);
    // The documented error for a small buffer; the result stays for a
    // retry with a larger one.
    if hr == xasync::E_NOT_SUFFICIENT_BUFFER {
        return BUFFER_TOO_SMALL;
    }
    if hr < 0 {
        return hr;
    }
    // The first name follows the blob array, so its offset gives the count.
    let blobs = if used == 0 {
        0
    } else {
        // SAFETY: the result holds at least one blob entry.
        unsafe { out.cast::<usize>().read_unaligned() / BLOB }
    };
    for i in 0..blobs {
        for field in [0, 16] {
            // SAFETY: within the blob array just written.
            unsafe {
                let p = out.add(i * BLOB + field).cast::<usize>();
                p.write_unaligned(p.read_unaligned() + out as usize);
            }
        }
    }
    put(count, blobs as u32)
}

extern "system" fn create_update(
    _: This,
    container: *const Container,
    display: *const c_char,
    out: *mut *mut Update,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    put(
        out,
        give(Update {
            name: c.name.clone(),
            dir: c.dir.clone(),
            display: text(display),
            changes: Vec::new(),
        }),
    )
}
extern "system" fn close_update(_: This, update: *mut Update) {
    take(update);
}

extern "system" fn write_blob(
    _: This,
    update: *mut Update,
    name: *const c_char,
    data: *const u8,
    size: usize,
) -> HRESULT {
    // SAFETY: a handle we gave out; the title does not use it concurrently.
    let (Some(update), Some(name)) = (unsafe { update.as_mut() }, text(name)) else {
        return E_INVALIDARG;
    };
    if name.is_empty() || (data.is_null() && size > 0) {
        return E_INVALIDARG;
    }
    if size > MAX_UPDATE {
        return UPDATE_TOO_BIG;
    }
    let data = if size == 0 {
        Vec::new()
    } else {
        // SAFETY: the title passes `size` bytes.
        unsafe { std::slice::from_raw_parts(data, size) }.to_vec()
    };
    update.changes.push((name, Some(data)));
    S_OK
}

extern "system" fn delete_blob(_: This, update: *mut Update, name: *const c_char) -> HRESULT {
    // SAFETY: as in `write_blob`.
    match (unsafe { update.as_mut() }, text(name)) {
        (Some(update), Some(name)) if !name.is_empty() => {
            update.changes.push((name, None));
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

extern "system" fn submit_async(_: This, update: *const Update, block: *mut AsyncBlock) -> HRESULT {
    // FAVELA (22/12, the long frame at a save): the whole update is applied
    // here, on the title's thread that called; how long it held that thread
    // is said, apart from what the completion took (the title's own callback,
    // where the block's port runs it at once).
    let from = std::time::Instant::now();
    // FAVELA (22/12, `LARP_SAVE_ASYNC=1`): written by a thread of ours, the
    // call pending until the save is whole on the disk ([`deferred`]).
    if later() && let Some(update) = get(update) {
        let work = std::sync::Arc::new(Mutex::new(Some(deferred(update))));
        let theirs = work.clone();
        let taken = move || theirs.lock().unwrap_or_else(|e| e.into_inner()).take();
        let done = xasync::pending_with(block, (&raw const SUBMIT).cast(), {
            let taken = taken.clone();
            move || match taken().map(|work| work()) {
                Some(hr) if hr >= 0 => Ok(Vec::new()),
                Some(hr) => Err(hr),
                None => Err(xasync::E_ABORT),
            }
        });
        // The call refused before it began (no thread of ours will run):
        // the update is applied here all the same, as without the switch.
        if done < 0 && let Some(work) = taken() {
            let _ = work();
        }
        tracing::info!(
            ours_us = from.elapsed().as_micros() as u64,
            thread = ?std::thread::current().id(),
            "game save: the title's call to submit an update returned (the save is written by a thread of ours)"
        );
        return done;
    }
    let hr = get(update).map_or(E_INVALIDARG, Update::submit);
    let ours = from.elapsed();
    let done = xasync::finished(block, (&raw const SUBMIT).cast(), hr);
    tracing::info!(
        ours_us = ours.as_micros() as u64,
        completion_us = from.elapsed().saturating_sub(ours).as_micros() as u64,
        thread = ?std::thread::current().id(),
        "game save: the title's call to submit an update returned"
    );
    done
}
extern "system" fn submit_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const SUBMIT).cast(), 0, none, none.cast())
}

static VTABLE: Methods<30> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),         // 0x18 initialize (blocking)
    initialize_async as *const (),     // 0x20
    initialize_result as *const (),    // 0x28
    close_provider as *const (),       // 0x30
    missing::<7> as *const (),         // 0x38 remaining quota (blocking)
    quota_async as *const (),          // 0x40
    quota_result as *const (),         // 0x48
    missing::<10> as *const (),        // 0x50 delete (blocking)
    delete_async as *const (),         // 0x58
    delete_result as *const (),        // 0x60
    container_info as *const (),       // 0x68
    enumerate_containers as *const (), // 0x70
    missing::<15> as *const (),        // 0x78 by name prefix
    create_container as *const (),     // 0x80
    close_container as *const (),      // 0x88
    missing::<18> as *const (),        // 0x90 all blob info
    enumerate_blobs as *const (),      // 0x98 by name prefix
    read_blobs as *const (),           // 0xa0
    read_async as *const (),           // 0xa8
    read_result as *const (),          // 0xb0
    create_update as *const (),        // 0xb8
    close_update as *const (),         // 0xc0
    write_blob as *const (),           // 0xc8
    delete_blob as *const (),          // 0xd0
    missing::<27> as *const (),        // 0xd8 submit (blocking)
    submit_async as *const (),         // 0xe0
    submit_result as *const (),        // 0xe8
]);

// Tests ported from Androtim/MiniXS b33d725 (PR #501), plus one of ours on a real file
// held open in a temp folder (never the user's saves).
#[cfg(test)]
mod retry_tests {
    use std::io;
    use std::time::Duration;

    use super::{TRANSIENT_FS_BACKOFFS_MS, is_transient_fs_error, retry_transient_fs, retry_transient_fs_with};

    #[test]
    fn retries_transient_errors_with_backoff_and_succeeds() {
        let mut attempts = 0usize;
        let mut sleeps = Vec::new();
        let out = retry_transient_fs_with(
            || {
                attempts += 1;
                if attempts <= 3 {
                    let err = match attempts {
                        1 => io::Error::new(io::ErrorKind::PermissionDenied, "AV scan lock"),
                        2 => io::Error::from_raw_os_error(32), // ERROR_SHARING_VIOLATION
                        _ => io::Error::from_raw_os_error(5),  // ERROR_ACCESS_DENIED
                    };
                    Err(err)
                } else {
                    Ok(42usize)
                }
            },
            |d| sleeps.push(d),
        );
        assert_eq!(out.unwrap(), 42);
        assert_eq!(attempts, 4);
        assert_eq!(
            sleeps,
            vec![
                Duration::from_millis(10),
                Duration::from_millis(20),
                Duration::from_millis(30),
            ]
        );

        assert!(is_transient_fs_error(&io::Error::from_raw_os_error(33)));
    }

    #[test]
    fn exhausts_budget_when_transient_error_persists() {
        let mut attempts = 0usize;
        let mut sleeps = Vec::new();
        let err = retry_transient_fs_with(
            || -> io::Result<()> {
                attempts += 1;
                Err(io::Error::from_raw_os_error(32))
            },
            |d| sleeps.push(d),
        )
        .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(32));
        assert_eq!(attempts, TRANSIENT_FS_BACKOFFS_MS.len() + 1);
        let expected: Vec<Duration> = TRANSIENT_FS_BACKOFFS_MS
            .iter()
            .map(|&ms| Duration::from_millis(ms))
            .collect();
        assert_eq!(sleeps, expected);
    }

    #[test]
    fn non_transient_errors_propagate_immediately_without_sleep() {
        for kind in [io::ErrorKind::NotFound, io::ErrorKind::StorageFull] {
            let mut attempts = 0usize;
            let mut sleeps = 0usize;
            let err = retry_transient_fs_with(
                || -> io::Result<()> {
                    attempts += 1;
                    Err(io::Error::new(kind, "permanent failure"))
                },
                |_| sleeps += 1,
            )
            .unwrap_err();
            assert_eq!(err.kind(), kind);
            assert_eq!(attempts, 1);
            assert_eq!(sleeps, 0);
        }
    }

    /// FAVELA: a blob held open with no sharing (as an AV scan or a sync client does) is read
    /// once the holder lets go inside the budget. Only a temp folder is touched.
    #[test]
    fn a_blob_held_open_is_read_once_released() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let root = super::test_root("held-open");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("0");
        std::fs::write(&path, b"save").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap_err().raw_os_error(), Some(32));
        let holder = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(held);
        });
        assert_eq!(retry_transient_fs(|| std::fs::read(&path)).unwrap(), b"save");
        holder.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// A process killed in the middle of a save leaves the old container or
/// the new one, whole. The test runs the save in a child process (this test
/// binary, `crash_child`) that stops for good at the n-th step ([`step`]),
/// for every n until the save finishes, and reads what is left.
/// (Ported from VIctory, GPL-3.0-or-later; larpcity/larp 9213ef4, #5133.)
/// FAVELA: an update puts the old version away (`.antigas`) and a delete keeps
/// the container in `.apagadas`; both are out of the title's sight, as removed.
#[cfg(test)]
mod crash_tests {
    use std::io::BufRead as _;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    static STEPS: AtomicU32 = AtomicU32::new(0);

    /// In a child process of the crash test, stops for good at the step
    /// `XGAMESAVE_TEST_STOP` names and says so.
    pub(super) fn crash_point() {
        let Ok(stop) = std::env::var("XGAMESAVE_TEST_STOP") else {
            return;
        };
        if stop.parse() == Ok(STEPS.fetch_add(1, Ordering::SeqCst) + 1) {
            println!("STOPPED");
            let _ = std::io::stdout().flush();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        }
    }

    /// A folder of its own under the temp folder.
    fn scratch(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-save-{name}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn update(root: &Path, display: &str, changes: &[(&str, Option<&str>)]) -> HRESULT {
        Update {
            name: "Slot".into(),
            dir: container_dir(root, "Slot"),
            display: Some(display.into()),
            changes: changes
                .iter()
                .map(|(n, d)| (n.to_string(), d.map(|d| d.as_bytes().to_vec())))
                .collect(),
        }
        .submit()
    }

    /// The container `Slot`: display name and blobs.
    fn state(root: &Path) -> Option<(String, Vec<(String, String)>)> {
        let c = Provider { root: root.into() }.container("Slot");
        let display = current_named(&c.dir, "Slot").unwrap()?.display;
        let blobs = read(&c, None).unwrap();
        let text = |(n, d): (String, Vec<u8>)| (n, String::from_utf8(d).unwrap());
        Some((display, blobs.into_iter().map(text).collect()))
    }

    fn old_state() -> Option<(String, Vec<(String, String)>)> {
        Some(("one".into(), vec![("a".into(), "old a".into()), ("b".into(), "old b".into())]))
    }

    /// Run by the crash test in a child process; does nothing otherwise.
    #[test]
    fn crash_child() {
        let (Ok(root), Ok(op)) = (std::env::var("XGAMESAVE_TEST_CHILD"), std::env::var("XGAMESAVE_TEST_OP")) else {
            return;
        };
        let root = PathBuf::from(root);
        let hr = if op == "update" {
            update(&root, "two", &[("a", Some("new a")), ("b", None), ("c", Some("new c"))])
        } else if op == "update-later" {
            // FAVELA (`LARP_SAVE_ASYNC`): the same update, written by another thread ([`deferred`]).
            let change = |n: &str, d: Option<&str>| (n.to_string(), d.map(|d| d.as_bytes().to_vec()));
            let update = Update {
                name: "Slot".into(),
                dir: container_dir(&root, "Slot"),
                display: Some("two".into()),
                changes: vec![change("a", Some("new a")), change("b", None), change("c", Some("new c"))],
            };
            let work = deferred(&update);
            drop(update);
            std::thread::spawn(work).join().unwrap()
        } else if op == "row-later" {
            // FAVELA: three saves submitted one after another, their threads started last to first.
            let works: Vec<_> = (1..=3)
                .map(|i| {
                    deferred(&Update {
                        name: "Slot".into(),
                        dir: container_dir(&root, "Slot"),
                        display: Some(format!("row {i}")),
                        changes: vec![("a".into(), Some(format!("row a {i}").into_bytes())), ("b".into(), Some(format!("row b {i}").into_bytes()))],
                    })
                })
                .collect();
            let threads: Vec<_> = works.into_iter().rev().map(std::thread::spawn).collect();
            threads.into_iter().map(|t| t.join().unwrap()).fold(S_OK, |all, hr| if hr < 0 { hr } else { all })
        } else {
            delete(&root, "Slot")
        };
        assert_eq!(hr, S_OK);
        println!("FINISHED");
    }

    /// Kills a process in the middle of an update (and of a deletion) at
    /// every step: what is left is the whole old container or the whole
    /// new one.
    #[test]
    fn a_kill_at_any_step_leaves_old_or_new() {
        let new = Some(("two".into(), vec![("a".into(), "new a".into()), ("c".into(), "new c".into())]));
        for (op, after) in [("update", new.clone()), ("update-later", new), ("delete", None)] {
            let mut seen = (0, 0);
            for stop in 1.. {
                assert!(stop < 100, "{op}: never finished");
                let root = scratch("crash");
                assert_eq!(update(&root, "one", &[("a", Some("old a")), ("b", Some("old b"))]), S_OK);
                let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "modules::xgamesave::crash_tests::crash_child", "--nocapture"])
                    .args(["--test-threads=1"])
                    .env("XGAMESAVE_TEST_CHILD", &root)
                    .env("XGAMESAVE_TEST_OP", op)
                    .env("XGAMESAVE_TEST_STOP", stop.to_string())
                    .stdout(std::process::Stdio::piped())
                    .spawn()
                    .unwrap();
                let out = std::io::BufReader::new(child.stdout.take().unwrap());
                let mut finished = false;
                for line in out.lines() {
                    let line = line.unwrap();
                    if line.contains("STOPPED") {
                        break;
                    }
                    finished |= line.contains("FINISHED");
                }
                let _ = child.kill();
                child.wait().unwrap();
                let left = state(&root);
                let _ = std::fs::remove_dir_all(&root);
                if left == old_state() {
                    seen.0 += 1;
                } else {
                    assert_eq!(left, after, "{op}, killed at step {stop}");
                    seen.1 += 1;
                }
                if finished {
                    break;
                }
            }
            assert!(seen.0 > 0 && seen.1 > 1, "{op}: {seen:?}");
        }
    }

    /// FAVELA (`LARP_SAVE_ASYNC`): kills a process at every step of three
    /// saves submitted in a row and written by threads of ours: what is left
    /// is one whole save, the old one or one of the three, and never an
    /// earlier one after a later one was reached.
    #[test]
    fn a_kill_in_a_row_of_saves_written_later_leaves_one_whole_save_in_order() {
        let row = |i: usize| Some((format!("row {i}"), vec![("a".to_string(), format!("row a {i}")), ("b".to_string(), format!("row b {i}"))]));
        let (mut reached, mut seen) = (0, [0; 4]);
        for stop in 1.. {
            assert!(stop < 200, "never finished");
            let root = scratch("crash-row");
            assert_eq!(update(&root, "one", &[("a", Some("old a")), ("b", Some("old b"))]), S_OK);
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "modules::xgamesave::crash_tests::crash_child", "--nocapture"])
                .args(["--test-threads=1"])
                .env("XGAMESAVE_TEST_CHILD", &root)
                .env("XGAMESAVE_TEST_OP", "row-later")
                .env("XGAMESAVE_TEST_STOP", stop.to_string())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let out = std::io::BufReader::new(child.stdout.take().unwrap());
            let mut finished = false;
            for line in out.lines() {
                let line = line.unwrap();
                if line.contains("STOPPED") {
                    break;
                }
                finished |= line.contains("FINISHED");
            }
            let _ = child.kill();
            child.wait().unwrap();
            let left = state(&root);
            let _ = std::fs::remove_dir_all(&root);
            let at = if left == old_state() {
                0
            } else {
                (1..=3).find(|&i| left == row(i)).unwrap_or_else(|| panic!("killed at step {stop}: not a whole save: {left:?}"))
            };
            assert!(at >= reached, "killed at step {stop}: save {at} left after save {reached} was reached at an earlier step");
            reached = at;
            seen[at] += 1;
            if finished {
                assert_eq!(at, 3, "all three written when the calls completed");
                break;
            }
        }
        assert!(seen.iter().all(|&n| n > 0), "every stage seen: {seen:?}");
    }

    /// A kept blob that cannot be hard-linked (NTFS allows 1024 links to a
    /// file) is copied into the new version with its exact bytes.
    #[cfg(windows)]
    #[test]
    fn a_kept_blob_past_the_link_limit_is_copied() {
        let root = scratch("links-root");
        let links = scratch("links");
        assert_eq!(update(&root, "one", &[("a", Some("old a")), ("b", Some("old b"))]), S_OK);
        const NTFS: &str = "the temp folder must be on NTFS, which allows 1024 links to a file";
        let old_b = container_dir(&root, "Slot").join("v1").join("1");
        for i in 0..1023 {
            std::fs::hard_link(&old_b, links.join(i.to_string())).expect(NTFS);
        }
        let full = std::fs::hard_link(&old_b, links.join("full")).expect_err(NTFS);
        assert_eq!(full.kind(), std::io::ErrorKind::TooManyLinks, "{NTFS}");

        assert_eq!(update(&root, "two", &[("a", Some("new a"))]), S_OK);

        let new = ("two".into(), vec![("a".into(), "new a".into()), ("b".into(), "old b".into())]);
        let left = state(&root);
        // FAVELA: v1 is put away in `.antigas`, so its path is gone as upstream's removal.
        let old_gone = !old_b.exists();
        let kept = std::fs::read(links.join("0")).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&links);
        assert_eq!(left, Some(new));
        assert!(old_gone);
        assert_eq!(kept, b"old b");
    }
}

/// FAVELA (22/12, `LARP_SAVE_ASYNC`): an update written by a thread of ours
/// ([`deferred`]) against the same update applied by the call itself. Every
/// folder is one of the test's own under the temp folder.
#[cfg(test)]
mod later_tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};
    use std::time::Duration;

    use super::*;

    thread_local! {
        /// A failure for this thread's writes of a version's files: the kind,
        /// and how many writes go through before it.
        static FAILS: Cell<Option<(std::io::ErrorKind, u32)>> = const { Cell::new(None) };
    }

    /// The kind that stands for the death of the thread that writes (a panic), not an error.
    const PANIC: std::io::ErrorKind = std::io::ErrorKind::Interrupted;

    /// Called at each write of a version's file ([`commit`]).
    pub(super) fn write_fails() -> std::io::Result<()> {
        FAILS.with(|f| match f.get() {
            Some((kind, 0)) => {
                f.set(None);
                assert!(kind != PANIC, "the writer dies here, as the test asked");
                Err(std::io::Error::new(kind, "a failure the test asked for"))
            }
            Some((kind, n)) => {
                f.set(Some((kind, n - 1)));
                Ok(())
            }
            None => Ok(()),
        })
    }

    fn scratch(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-save-later-{name}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn update(root: &Path, display: &str, changes: &[(&str, Option<&str>)]) -> Update {
        Update {
            name: "Slot".into(),
            dir: container_dir(root, "Slot"),
            display: Some(display.into()),
            changes: changes.iter().map(|(n, d)| (n.to_string(), d.map(|d| d.as_bytes().to_vec()))).collect(),
        }
    }

    /// The update written as the switch writes it: handed over on this
    /// thread, written by another.
    fn later_now(update: Update) -> HRESULT {
        let work = deferred(&update);
        // The title may close its handle as soon as its call returns.
        drop(update);
        std::thread::spawn(work).join().unwrap()
    }

    /// The container `Slot`: display name and blobs, none if it has no
    /// version. One operation, as the title's reads are: under the saves'
    /// lock, behind every save submitted before it.
    fn state(root: &Path) -> Option<(String, Vec<(String, String)>)> {
        let _saves = saves_lock();
        let version = current_named(&container_dir(root, "Slot"), "Slot").unwrap()?;
        let blobs = version.blobs.iter().enumerate().map(|(i, name)| (name.clone(), String::from_utf8(std::fs::read(version.blob(i)).unwrap()).unwrap()));
        Some((version.display.clone(), blobs.collect()))
    }

    fn blobs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(n, d)| (n.to_string(), d.to_string())).collect()
    }

    /// Every file under `root`: its path from there (the minute an old
    /// version was put away at left out of its folder's name) and its bytes.
    fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, root, out);
                } else {
                    let parts: Vec<String> = path
                        .strip_prefix(root)
                        .unwrap()
                        .components()
                        .map(|c| {
                            let part = c.as_os_str().to_string_lossy().into_owned();
                            // `v3-20261222-0735` (and one more put away in the same minute, `...-2`).
                            match part.split_once('-') {
                                Some((version, _)) if version.starts_with('v') => version.to_owned(),
                                _ => part,
                            }
                        })
                        .collect();
                    out.push((parts.join("/"), std::fs::read(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn the_switch_is_off_unless_asked_for() {
        use std::ffi::OsStr;
        assert!(!later_in(None), "off by default");
        assert!(!later_in(Some(OsStr::new(""))));
        assert!(!later_in(Some(OsStr::new("0"))));
        assert!(later_in(Some(OsStr::new("1"))));
    }

    /// A line of the test's own (the saves' own is every test's).
    fn line() -> &'static Line {
        Box::leak(Box::new(Line::new()))
    }

    #[test]
    fn turns_come_in_the_order_they_were_given_whatever_thread_runs_first() {
        let line = line();
        let served = Arc::new(StdMutex::new(Vec::new()));
        let turns: Vec<Turn> = (0..8).map(|_| line.issue()).collect();
        assert!(!line.idle());
        // Started last to first, the later ones well ahead.
        let threads: Vec<_> = turns
            .into_iter()
            .rev()
            .map(|turn| {
                let served = served.clone();
                let thread = std::thread::spawn(move || {
                    turn.wait();
                    served.lock().unwrap().push(turn.number);
                });
                std::thread::sleep(Duration::from_millis(5));
                thread
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(*served.lock().unwrap(), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(line.idle());
    }

    #[test]
    fn a_turn_let_go_unwritten_holds_no_one_behind_it() {
        let line = line();
        let (first, second, third) = (line.issue(), line.issue(), line.issue());
        // The second is let go while the first has not ended: the third still waits for the first.
        drop(second);
        let reached = Arc::new(AtomicBool::new(false));
        let thread = {
            let reached = reached.clone();
            std::thread::spawn(move || {
                third.wait();
                reached.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(Duration::from_millis(60));
        assert!(!reached.load(Ordering::SeqCst), "the first has not ended");
        assert!(!line.idle());
        drop(first);
        thread.join().unwrap();
        assert!(reached.load(Ordering::SeqCst));
        assert!(line.idle());
    }

    #[test]
    fn what_comes_after_a_save_waits_for_it_and_not_for_a_later_one() {
        let line = line();
        line.settle(); // nothing given out: returns at once
        let before = line.issue();
        let settled = Arc::new(AtomicBool::new(false));
        let thread = {
            let settled = settled.clone();
            std::thread::spawn(move || {
                line.settle();
                settled.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(Duration::from_millis(60));
        assert!(!settled.load(Ordering::SeqCst), "the save before it is not written yet");
        // A save submitted after it came does not hold it.
        let after = line.issue();
        drop(before);
        thread.join().unwrap();
        assert!(settled.load(Ordering::SeqCst));
        assert!(!line.idle(), "the later save still waits");
        drop(after);
        assert!(line.idle());
    }

    #[test]
    fn the_same_updates_leave_the_same_files_either_way() {
        let (here, there) = (scratch("same-here"), scratch("same-there"));
        let large = "d4".repeat(40_000);
        let steps: [(&str, Vec<(&str, Option<&str>)>); 4] = [
            ("one", vec![("a", Some("a1")), ("b", Some("b1"))]),
            ("two", vec![("a", Some("a2")), ("c", Some("c2"))]),
            ("two", vec![("b", None)]),
            ("three", vec![("d", Some(&large))]),
        ];
        for (display, changes) in &steps {
            assert_eq!(update(&here, display, changes).submit(), S_OK);
            assert_eq!(later_now(update(&there, display, changes)), S_OK);
            assert_eq!(state(&here), state(&there));
        }
        // File by file: the versions, their blobs, counts and manifests, and the old versions put away.
        let (here_files, there_files) = (tree(&here), tree(&there));
        assert!(here_files.len() >= 12, "{}", here_files.len());
        assert_eq!(here_files, there_files);
        let _ = (std::fs::remove_dir_all(here), std::fs::remove_dir_all(there));
    }

    #[test]
    fn saves_in_a_row_are_written_in_the_order_they_were_asked() {
        let root = scratch("row");
        // Handed over in order, on this thread, as the title's calls are.
        const ROW: usize = 9; // (v1 to v8 put away: within the ten old versions kept)
        let works: Vec<_> = (1..=ROW).map(|i| deferred(&update(&root, &format!("save {i}"), &[("a", Some(&format!("data {i}")))]))).collect();
        // Their threads start last to first.
        let threads: Vec<_> = works
            .into_iter()
            .rev()
            .map(|work| {
                let thread = std::thread::spawn(work);
                std::thread::sleep(Duration::from_millis(3));
                thread
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), S_OK);
        }
        assert_eq!(state(&root), Some(("save 9".into(), blobs(&[("a", "data 9")]))));
        // Each save is the version of its number: v9 current, v1 to v8 put away with their own data.
        let files = tree(&root);
        for i in 1..=ROW {
            let wanted = format!("v{i}/0");
            let data: Vec<&Vec<u8>> = files.iter().filter(|(path, _)| path.ends_with(&wanted)).map(|(_, d)| d).collect();
            assert_eq!(data, [&format!("data {i}").into_bytes()], "version {i}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_read_right_after_the_call_sees_the_save() {
        let root = scratch("read");
        assert_eq!(update(&root, "one", &[("a", Some("old"))]).submit(), S_OK);
        let work = deferred(&update(&root, "two", &[("a", Some("new"))]));
        // The call has returned; the thread that writes is slow to start.
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            work()
        });
        // What the title does next waits for the save and sees it: never the old one.
        assert_eq!(state(&root), Some(("two".into(), blobs(&[("a", "new")]))));
        assert_eq!(writer.join().unwrap(), S_OK);
        // A deletion asked right after a save does not run ahead of it either.
        let work = deferred(&update(&root, "three", &[("a", Some("newer"))]));
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            work()
        });
        assert_eq!(delete(&root, "Slot"), S_OK);
        assert_eq!(writer.join().unwrap(), S_OK);
        assert_eq!(state(&root), None, "saved, then deleted: not deleted, then saved");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_work_returns_only_with_the_save_whole_on_the_disk() {
        let root = scratch("whole");
        assert_eq!(update(&root, "one", &[("a", Some("old"))]).submit(), S_OK);
        let dir = container_dir(&root, "Slot");
        let work = deferred(&update(&root, "two", &[("a", Some("new")), ("b", Some("more"))]));
        let done = Arc::new(AtomicBool::new(false));
        // Another operation is under way: the save can be neither written nor said done.
        let held = saves_lock_now();
        let writer = {
            let done = done.clone();
            std::thread::spawn(move || {
                let hr = work();
                done.store(true, Ordering::SeqCst);
                hr
            })
        };
        std::thread::sleep(Duration::from_millis(80));
        assert!(!done.load(Ordering::SeqCst), "not said done before it is written");
        assert!(!idle(), "the end of the title waits for it");
        assert!(dir.join("v1").is_dir() && !dir.join("v2").exists());
        drop(held);
        assert_eq!(writer.join().unwrap(), S_OK);
        // Done: the version in place under its final name, every file of it there, the old one put away.
        let v2 = dir.join("v2");
        assert_eq!(std::fs::read(v2.join("0")).unwrap(), b"new");
        assert_eq!(std::fs::read(v2.join("1")).unwrap(), b"more");
        assert!(v2.join(MANIFEST).is_file() && v2.join(BLOB_COUNT).is_file());
        assert!(!dir.join("v2.new").exists() && !dir.join("v1").exists());
        assert_eq!(state(&root), Some(("two".into(), blobs(&[("a", "new"), ("b", "more")]))));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_save_let_go_unwritten_writes_nothing_and_the_next_goes_through() {
        let root = scratch("let-go");
        assert_eq!(update(&root, "one", &[("a", Some("old"))]).submit(), S_OK);
        // Handed over and never run (the title ended, or its call was refused).
        let never = deferred(&update(&root, "lost", &[("a", Some("lost"))]));
        let next = deferred(&update(&root, "two", &[("a", Some("new"))]));
        drop(never);
        assert_eq!(std::thread::spawn(next).join().unwrap(), S_OK);
        assert_eq!(state(&root), Some(("two".into(), blobs(&[("a", "new")]))));
        let files = tree(&root);
        assert!(!files.iter().any(|(_, data)| data == b"lost"), "nothing of the save let go");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The update of the test with a write that fails `after` writes with
    /// `kind`: by the call itself and by a thread of ours. What each
    /// returned and what each left.
    #[allow(clippy::type_complexity)]
    fn failing(kind: std::io::ErrorKind, after: u32) -> [(HRESULT, Option<(String, Vec<(String, String)>)>, PathBuf); 2] {
        [false, true].map(|later| {
            let root = scratch("fails");
            assert_eq!(update(&root, "one", &[("a", Some("old a")), ("b", Some("old b"))]).submit(), S_OK);
            let new = update(&root, "two", &[("a", Some("new a")), ("c", Some("new c"))]);
            let hr = if later {
                let work = deferred(&new);
                std::thread::spawn(move || {
                    FAILS.with(|f| f.set(Some((kind, after))));
                    work()
                })
                .join()
                .unwrap()
            } else {
                FAILS.with(|f| f.set(Some((kind, after))));
                let hr = new.submit();
                FAILS.with(|f| f.set(None));
                hr
            };
            (hr, state(&root), root)
        })
    }

    #[test]
    fn a_full_disk_reaches_the_title_as_before_and_the_old_save_stays() {
        // At the first file of the new version, and with one of its files already written.
        for after in [0, 1, 3] {
            let [(here, left_here, root_here), (there, left_there, root_there)] = failing(std::io::ErrorKind::StorageFull, after);
            assert_eq!(here, OUT_OF_LOCAL_STORAGE);
            assert_eq!(there, here, "the same result to the title");
            let old = Some(("one".into(), blobs(&[("a", "old a"), ("b", "old b")])));
            assert_eq!(left_here, old);
            assert_eq!(left_there, old, "the save before it whole");
            // With room again the same save goes through, over what the failed one left.
            assert_eq!(later_now(update(&root_there, "two", &[("a", Some("new a"))])), S_OK);
            assert_eq!(state(&root_there), Some(("two".into(), blobs(&[("a", "new a"), ("b", "old b")]))));
            let _ = (std::fs::remove_dir_all(root_here), std::fs::remove_dir_all(root_there));
        }
    }

    #[test]
    fn a_write_error_reaches_the_title_as_before_and_the_old_save_stays() {
        for after in [0, 2] {
            let [(here, left_here, root_here), (there, left_there, root_there)] = failing(std::io::ErrorKind::PermissionDenied, after);
            assert_eq!(here, NO_ACCESS);
            assert_eq!(there, here, "the same result to the title");
            let old = Some(("one".into(), blobs(&[("a", "old a"), ("b", "old b")])));
            assert_eq!(left_here, old);
            assert_eq!(left_there, old, "the save before it whole");
            let _ = (std::fs::remove_dir_all(root_here), std::fs::remove_dir_all(root_there));
        }
        // An update too large is refused the same way, nothing written.
        let root = scratch("too-big");
        let big = "x".repeat(MAX_UPDATE + 1);
        assert_eq!(update(&root, "big", &[("a", Some(&big))]).submit(), UPDATE_TOO_BIG);
        assert_eq!(later_now(update(&root, "big", &[("a", Some(&big))])), UPDATE_TOO_BIG);
        assert_eq!(state(&root), None);
        let _ = std::fs::remove_dir_all(root);
    }

    // ---- Attempts to make the new path lose or spoil a save (22/12).

    #[test]
    fn attack_the_title_changes_or_closes_its_update_after_the_call() {
        let root = scratch("attack-handle");
        let mut mine = update(&root, "one", &[("a", Some("as submitted"))]);
        let work = deferred(&mine);
        // The title writes more into the handle, then closes it, before our thread runs.
        mine.changes.push(("a".into(), Some(b"written after the call".to_vec())));
        mine.display = Some("changed".into());
        drop(mine);
        assert_eq!(std::thread::spawn(work).join().unwrap(), S_OK);
        assert_eq!(state(&root), Some(("one".into(), blobs(&[("a", "as submitted")]))));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn attack_a_writer_that_dies_in_the_middle_of_a_save() {
        let root = scratch("attack-panic");
        assert_eq!(update(&root, "one", &[("a", Some("old a")), ("b", Some("old b"))]).submit(), S_OK);
        // The thread that writes panics with one file of the new version written, the lock in hand.
        let work = deferred(&update(&root, "two", &[("a", Some("new a")), ("c", Some("new c"))]));
        let next = deferred(&update(&root, "three", &[("a", Some("newest a"))]));
        let died = std::thread::spawn(move || {
            FAILS.with(|f| f.set(Some((PANIC, 1))));
            work()
        })
        .join();
        assert!(died.is_err(), "the writer died");
        // The save before it is whole; what was submitted after it is written, in its turn, over the old one.
        assert_eq!(std::thread::spawn(next).join().unwrap(), S_OK);
        assert_eq!(state(&root), Some(("three".into(), blobs(&[("a", "newest a"), ("b", "old b")]))));
        let files = tree(&root);
        assert!(!files.iter().any(|(_, data)| data == b"new a" || data == b"new c"), "nothing of the half-written save is left");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn attack_many_threads_save_read_and_delete_at_once() {
        let root = scratch("attack-race");
        let issue = Arc::new(StdMutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        // Readers: every read is one whole save (its two blobs carry the same mark), never a mix.
        let readers: Vec<_> = (0..3)
            .map(|_| {
                let (root, stop) = (root.clone(), stop.clone());
                std::thread::spawn(move || {
                    let mut seen = 0u32;
                    while !stop.load(Ordering::SeqCst) {
                        if let Some((display, blobs)) = state(&root) {
                            assert_eq!(blobs.len(), 2, "{display}: {blobs:?}");
                            assert_eq!(blobs[0].1, blobs[1].1, "a mix of two saves under {display}");
                            assert_eq!(blobs[0].1, display);
                            seen += 1;
                        }
                    }
                    seen
                })
            })
            .collect();
        // Four of the title's threads submit at once; each call's place in the order is the one it took.
        let writers: Vec<_> = (0..4)
            .map(|t| {
                let (root, issue) = (root.clone(), issue.clone());
                std::thread::spawn(move || {
                    let mut threads = Vec::new();
                    for i in 0..25 {
                        let mark = format!("t{t}-{i}");
                        let work = {
                            // (The order of the calls, as the title's own lock would give it.)
                            let mut order = issue.lock().unwrap();
                            let work = deferred(&update(&root, &mark, &[("a", Some(&mark)), ("b", Some(&mark))]));
                            order.push(mark);
                            work
                        };
                        threads.push(std::thread::spawn(work));
                        if i % 7 == 3 {
                            // A deletion now and then, between two saves.
                            let mut order = issue.lock().unwrap();
                            let hr = delete(&root, "Slot");
                            assert!(hr == S_OK || hr < 0, "{hr:#x}");
                            order.push(String::new());
                        }
                    }
                    for thread in threads {
                        assert_eq!(thread.join().unwrap(), S_OK);
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        stop.store(true, Ordering::SeqCst);
        let read: u32 = readers.into_iter().map(|r| r.join().unwrap()).sum();
        assert!(read > 0);
        // What is left is the last thing asked for: the last save, or nothing after a last deletion.
        let order = issue.lock().unwrap();
        let last = order.last().unwrap();
        let left = state(&root);
        if last.is_empty() {
            assert_eq!(left, None);
        } else {
            assert_eq!(left, Some((last.clone(), blobs(&[("a", last), ("b", last)]))));
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
