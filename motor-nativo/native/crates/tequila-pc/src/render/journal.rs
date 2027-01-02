//! Background shader cache hygiene for Windows `D3DSCache`.
//!
//! **Passive `D3DSCache` SQLite WAL checkpointer** (GPL-3.0-or-later):
//! Windows' Direct3D shader cache (`D3DSCache\<hash>\*.dxcache`) is a WAL-mode SQLite database
//! whose lookups also update timestamps. When the WAL reaches 1,000 pages, `D3DSCache.dll` runs
//! a synchronous auto-checkpoint under its cache lock, stalling pipeline lookups for 80-105 ms.
//! This module spawns a `THREAD_PRIORITY_BELOW_NORMAL` background thread that locates the exact
//! mapped `.dxcache` database, opens it read-write without creating new files
//! (`SQLITE_OPEN_READWRITE | SQLITE_OPEN_NOMUTEX`), polls the read-only `-shm` WAL index, and
//! runs `SQLITE_CHECKPOINT_PASSIVE` once pending pages reach 100. If `winsqlite3.dll` is absent
//! or lacks expected exports, it logs and exits cleanly as a no-op.
//! Opt out with `LARP_JOURNAL_WAL=0` (default ON).

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, Once, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use windows::core::{PCWSTR, s, w};

use super::driver::{self, Place};

/// Pending WAL page count at which this thread runs a passive checkpoint.
const CHECKPOINT_PAGES: u32 = 100;
/// Page count at which Windows' own connection triggers a blocking auto-checkpoint.
const OS_AUTO_CHECKPOINT_PAGES: u32 = 1000;
/// Polling interval for the shared-memory WAL index.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Discovery polling interval while waiting for D3D12 to open `D3DSCache`.
const DISCOVERY_INTERVAL: Duration = Duration::from_millis(500);
/// Maximum discovery attempts (~2 minutes) before giving up cleanly.
const DISCOVERY_TRIES: usize = 240;
/// Maximum time engine shutdown waits for the WAL checkpointer thread to close its handles and exit.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(500);

const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
const SQLITE_OPEN_NOMUTEX: c_int = 0x0000_8000;
/// Open an existing database read-write without internal mutexes; never creates a file.
const SQLITE_OPEN_READWRITE_NOMUTEX: c_int = SQLITE_OPEN_READWRITE | SQLITE_OPEN_NOMUTEX;
const SQLITE_CHECKPOINT_PASSIVE: c_int = 0;

const D3DS_CACHE_PREFIX: &str = r"D3DSCache\";

#[cfg(test)]
fn parse_opt_out(raw: Option<&str>) -> bool {
    larp_core::fps::eval(None, None, raw, larp_core::fps::Tier::Tier0, true)
}

fn wal_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| larp_core::fps::enabled("LARP_JOURNAL_WAL", larp_core::fps::Tier::Tier0, true))
}

fn set_below_normal_priority() {
    // SAFETY: lowers priority of the current background thread only so it never preempts title/render threads.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

type OpenFn = unsafe extern "system" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type ExecFn = unsafe extern "system" fn(*mut c_void, *const c_char, *const c_void, *mut c_void, *mut *mut c_char) -> c_int;
type CheckpointFn = unsafe extern "system" fn(*mut c_void, *const c_char, c_int, *mut c_int, *mut c_int) -> c_int;
type CloseFn = unsafe extern "system" fn(*mut c_void) -> c_int;
type RawProc = unsafe extern "system" fn() -> isize;

/// Dynamically loaded System32 `winsqlite3.dll` entry points.
#[derive(Clone, Copy)]
struct SqliteLib {
    open: OpenFn,
    exec: ExecFn,
    checkpoint: CheckpointFn,
    close: CloseFn,
}

impl SqliteLib {
    fn load() -> Result<Self, String> {
        Self::load_named(w!("winsqlite3.dll"))
    }

    fn load_named(dll: PCWSTR) -> Result<Self, String> {
        // SAFETY: loads strictly from System32 and resolves documented sqlite3 C ABI exports.
        unsafe {
            let module = LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| format!("winsqlite3.dll: {e}"))?;
            let get = |name| GetProcAddress(module, name).ok_or_else(|| "winsqlite3.dll lacks an expected export".to_owned());
            Ok(Self {
                open: std::mem::transmute::<RawProc, OpenFn>(get(s!("sqlite3_open_v2"))?),
                exec: std::mem::transmute::<RawProc, ExecFn>(get(s!("sqlite3_exec"))?),
                checkpoint: std::mem::transmute::<RawProc, CheckpointFn>(get(s!("sqlite3_wal_checkpoint_v2"))?),
                close: std::mem::transmute::<RawProc, CloseFn>(get(s!("sqlite3_close_v2"))?),
            })
        }
    }
}

/// Owned `sqlite3*` database handle.
struct Database {
    lib: SqliteLib,
    handle: *mut c_void,
}

impl Database {
    fn open(lib: SqliteLib, file: &Path, flags: c_int) -> Result<Self, String> {
        let name = file.to_str().and_then(|s| CString::new(s).ok()).ok_or_else(|| "cache path is not valid UTF-8 for sqlite".to_owned())?;
        let mut handle = null_mut();
        // SAFETY: valid NUL-terminated UTF-8 path string and output handle pointer.
        let rc = unsafe { (lib.open)(name.as_ptr(), &mut handle, flags, null()) };
        // sqlite3_open_v2 may allocate a handle even on error; `Drop` closes it if non-null.
        let db = Self { lib, handle };
        if rc == 0 && !db.handle.is_null() {
            Ok(db)
        } else {
            Err(format!("{}: sqlite3_open_v2 failed with code {rc}", file.display()))
        }
    }

    fn exec(&self, sql: &CStr) -> Result<(), String> {
        // SAFETY: open sqlite3 connection and NUL-terminated SQL statement.
        let rc = unsafe { (self.lib.exec)(self.handle, sql.as_ptr(), null(), null_mut(), null_mut()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("{}: sqlite3_exec failed with code {rc}", sql.to_string_lossy()))
        }
    }

    /// Runs `SQLITE_CHECKPOINT_PASSIVE` without blocking other readers or writers.
    /// Returns the updated number of backfilled WAL frames.
    fn checkpoint_passive(&self) -> Result<u32, c_int> {
        let (mut log_frames, mut checkpointed) = (0, 0);
        // SAFETY: open sqlite3 connection and valid output pointers.
        let rc = unsafe { (self.lib.checkpoint)(self.handle, null(), SQLITE_CHECKPOINT_PASSIVE, &mut log_frames, &mut checkpointed) };
        if rc == 0 { Ok(checkpointed.max(0) as u32) } else { Err(rc) }
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: handle returned by `sqlite3_open_v2`, closed once here.
            unsafe {
                let _ = (self.lib.close)(self.handle);
            }
        }
    }
}

/// Read-only mapping of the SQLite WAL shared-memory index (`-shm`) header.
struct WalIndex(MEMORY_MAPPED_VIEW_ADDRESS);

impl WalIndex {
    const HEADER_WORDS: usize = 34;

    fn open(path: &Path) -> Result<Self, String> {
        let label = |e: String| format!("{}: {e}", path.display());
        let file = File::open(path).map_err(|e| label(e.to_string()))?;
        let len = file.metadata().map_err(|e| label(e.to_string()))?.len();
        if len < (4 * Self::HEADER_WORDS) as u64 {
            return Err(label("too short for a WAL index header".into()));
        }
        // SAFETY: read-only mapping of the first 34 `u32` words; the mapped view retains a file reference.
        unsafe {
            let mapping = CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, None).map_err(|e| label(e.to_string()))?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 4 * Self::HEADER_WORDS);
            let why = windows::core::Error::from_thread();
            let _ = CloseHandle(mapping);
            if view.Value.is_null() { Err(label(why.to_string())) } else { Ok(Self(view)) }
        }
    }

    /// Returns `(mx_frame, backfilled)` from the WAL index header, or `None` if uninitialized or mid-update.
    fn pages(&self) -> Option<(u32, u32)> {
        const WAL_INDEX_VERSION: u32 = 3_007_000;
        // SAFETY: the mapped view covers at least `HEADER_WORDS` aligned 32-bit words for `self`'s lifetime.
        let words = unsafe { &*self.0.Value.cast::<[AtomicU32; Self::HEADER_WORDS]>() };
        // SQLite writes WAL-index header copy 0 then copy 12 (at word offsets 0 and 12);
        // read copy 12 before copy 0 once each so a concurrent update cannot tear `mx_frame`.
        let read_head = |offset: usize| [0, 2, 3, 4, 8].map(|i| words[offset + i].load(Acquire));
        let head12 = read_head(12);
        let head0 = read_head(0);
        let [version, _, is_init, mx_frame, _] = head0;
        (head0 == head12 && version == WAL_INDEX_VERSION && is_init & 0xFF == 1).then(|| (mx_frame, words[24].load(Acquire)))
    }
}

impl Drop for WalIndex {
    fn drop(&mut self) {
        // SAFETY: unmaps the view created in `WalIndex::open` once.
        let _ = unsafe { UnmapViewOfFile(self.0) };
    }
}

struct WalStats {
    checkpoints: AtomicU64,
    pages: AtomicU64,
    micros: AtomicU64,
    longest_micros: AtomicU64,
    peak_pending: AtomicU32,
}

static WAL_STATS: WalStats = WalStats {
    checkpoints: AtomicU64::new(0),
    pages: AtomicU64::new(0),
    micros: AtomicU64::new(0),
    longest_micros: AtomicU64::new(0),
    peak_pending: AtomicU32::new(0),
};

struct Keeper {
    // Drop `WalIndex` (`UnmapViewOfFile`) before `Database` (`sqlite3_close_v2`) so our `-shm`
    // mapping is released before SQLite closes the connection.
    index: WalIndex,
    db: Database,
}

fn shm_path(db_path: &Path) -> PathBuf {
    let mut shm = db_path.as_os_str().to_owned();
    shm.push("-shm");
    PathBuf::from(shm)
}

impl Keeper {
    fn open(lib: SqliteLib, db_path: &Path) -> Result<Self, String> {
        let db = Database::open(lib, db_path, SQLITE_OPEN_READWRITE_NOMUTEX)?;
        // A freshly opened SQLite connection must read schema metadata before observing the WAL.
        db.exec(c"PRAGMA busy_timeout=2000; PRAGMA wal_autocheckpoint=0; SELECT count(*) FROM sqlite_master;")?;
        let index = WalIndex::open(&shm_path(db_path))?;
        Ok(Self { index, db })
    }

    fn poll(&self) {
        let Some((mx_frame, backfilled)) = self.index.pages() else {
            return;
        };
        let pending = mx_frame.saturating_sub(backfilled);
        WAL_STATS.peak_pending.fetch_max(pending, Relaxed);
        if pending < CHECKPOINT_PAGES {
            return;
        }
        let started = Instant::now();
        if let Ok(now_backfilled) = self.db.checkpoint_passive() {
            let elapsed_us = started.elapsed().as_micros() as u64;
            WAL_STATS.checkpoints.fetch_add(1, Relaxed);
            WAL_STATS.pages.fetch_add(now_backfilled.saturating_sub(backfilled).into(), Relaxed);
            WAL_STATS.micros.fetch_add(elapsed_us, Relaxed);
            WAL_STATS.longest_micros.fetch_max(elapsed_us, Relaxed);
        }
    }
}

fn is_hex_folder(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Extracts `(hex_folder, db_filename)` from a mapped adapter-specific `D3DSCache` path (full
/// NT/DOS path or relative path). Requires `_VEN_` (case-insensitive) so Direct3D's generic
/// non-adapter `.dxcache` DB cannot hijack discovery. Strips `-shm` and `-wal` suffixes so callers
/// resolve the exact underlying `.dxcache` database file.
fn extract_d3dscache_entry(mapped_path: &str) -> Option<(&str, &str)> {
    const NEEDLE: &str = r"\d3dscache\";
    const PREFIX: &str = r"d3dscache\";
    let lower = mapped_path.to_ascii_lowercase();
    let after = if let Some(pos) = lower.rfind(NEEDLE) {
        &mapped_path[pos + NEEDLE.len()..]
    } else if lower.starts_with(PREFIX) {
        &mapped_path[PREFIX.len()..]
    } else {
        return None;
    };
    let (folder, file) = after.split_once('\\')?;
    if !is_hex_folder(folder) || file.is_empty() || file.contains('\\') || file.contains('/') {
        return None;
    }
    let file_lower = file.to_ascii_lowercase();
    if !file_lower.contains("_ven_") {
        return None;
    }
    let db_file = if file_lower.ends_with(".dxcache-shm") || file_lower.ends_with(".dxcache-wal") {
        &file[..file.len() - 4]
    } else if file_lower.ends_with(".dxcache") {
        file
    } else {
        return None;
    };
    if db_file.len() <= ".dxcache".len() {
        return None;
    }
    Some((folder, db_file))
}

/// Resolves the exact mapped `.dxcache` database path under `local_app_data`, falling back to
/// the largest adapter-specific `.dxcache` file in `folder` only if the exact file is absent.
/// Requires the accompanying `-shm` WAL index file to exist on disk so `Keeper::open()` does not
/// fail prematurely before `-shm` is created.
fn resolve_d3dscache_db(local_app_data: &Path, folder: &str, db_file: &str) -> Option<PathBuf> {
    if !is_hex_folder(folder) || db_file.is_empty() || db_file.contains('\\') || db_file.contains('/') {
        return None;
    }
    let exact = local_app_data.join(D3DS_CACHE_PREFIX).join(folder).join(db_file);
    let candidate = if exact.is_file() {
        exact
    } else {
        Place::adapter_db_in(local_app_data, folder)?
    };
    shm_path(&candidate).is_file().then_some(candidate)
}

fn find_open_d3dscache_db() -> Option<PathBuf> {
    let local = driver::local()?;
    driver::find_mapped_file(|mapped_path| {
        let (folder, db_file) = extract_d3dscache_entry(mapped_path)?;
        resolve_d3dscache_db(&local, folder, db_file)
    })
}

const fn wal_disabled_message(all_disabled: bool) -> &'static str {
    if all_disabled {
        "PC renderer: D3DSCache passive WAL checkpointer disabled (TEQUILA_FPS_ALL=0)"
    } else {
        "PC renderer: D3DSCache passive WAL checkpointer disabled (LARP_JOURNAL_WAL=0)"
    }
}

fn log_wal_disabled_for(all_disabled: bool) {
    let msg = wal_disabled_message(all_disabled);
    tracing::info!("{msg}");
}

fn log_wal_disabled() {
    log_wal_disabled_for(larp_core::fps::all_disabled());
}

fn log_wal_no_open_db() {
    tracing::info!("PC renderer: D3DSCache WAL checkpointer inactive (no open cache database found)");
}

fn load_sqlite_logged(lib: Result<SqliteLib, String>) -> Option<SqliteLib> {
    match lib {
        Ok(lib) => Some(lib),
        Err(why) => {
            tracing::info!(why, "PC renderer: D3DSCache WAL checkpointer inactive; OS default remains");
            None
        }
    }
}

fn open_keeper_logged(lib: SqliteLib, db_path: &Path) -> Option<Keeper> {
    match Keeper::open(lib, db_path) {
        Ok(keeper) => {
            tracing::info!(
                threshold_pages = CHECKPOINT_PAGES,
                os_auto_pages = OS_AUTO_CHECKPOINT_PAGES,
                "PC renderer: D3DSCache passive WAL checkpointer active (LARP_JOURNAL_WAL=0 disables)"
            );
            Some(keeper)
        }
        Err(why) => {
            tracing::info!(why, "PC renderer: D3DSCache WAL checkpointer inactive; OS default remains");
            None
        }
    }
}

struct WalSignalState {
    stop: bool,
    exited: bool,
}

/// Coordinates clean shutdown and bounded exit completion for the background WAL thread.
struct WalSignal {
    stop: AtomicBool,
    state: Mutex<WalSignalState>,
    wake: Condvar,
}

impl WalSignal {
    fn new() -> Self {
        Self {
            stop: AtomicBool::new(false),
            state: Mutex::new(WalSignalState { stop: false, exited: false }),
            wake: Condvar::new(),
        }
    }

    fn is_stopped(&self) -> bool {
        self.stop.load(Acquire)
    }

    /// Sleeps up to `duration`, returning `true` immediately when shutdown is requested.
    fn sleep_until_stop(&self, duration: Duration) -> bool {
        if self.stop.load(Acquire) {
            return true;
        }
        let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, _) = self
            .wake
            .wait_timeout_while(guard, duration, |s| !s.stop)
            .unwrap_or_else(PoisonError::into_inner);
        guard.stop || self.stop.load(Acquire)
    }

    fn mark_exited(&self) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.exited = true;
        self.wake.notify_all();
    }

    /// Signals stop and waits up to `timeout` for the worker to drop its resources and exit.
    fn stop_and_wait(&self, timeout: Duration) -> bool {
        self.stop.store(true, Release);
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.stop = true;
        self.wake.notify_all();
        let (guard, _) = self
            .wake
            .wait_timeout_while(guard, timeout, |s| !s.exited)
            .unwrap_or_else(PoisonError::into_inner);
        guard.exited
    }
}

/// Marks the worker exited only after all local handles (`Keeper`, `WalIndex`, `Database`) drop.
struct ExitGuard {
    signal: Arc<WalSignal>,
}

impl Drop for ExitGuard {
    fn drop(&mut self) {
        self.signal.mark_exited();
    }
}

struct WalWorker {
    signal: Arc<WalSignal>,
    handle: JoinHandle<()>,
}

impl WalWorker {
    fn spawn<F>(name: &str, f: F) -> std::io::Result<Self>
    where
        F: FnOnce(&WalSignal) + Send + 'static,
    {
        let signal = Arc::new(WalSignal::new());
        let worker_signal = Arc::clone(&signal);
        let handle = std::thread::Builder::new().name(name.into()).spawn(move || {
            let _exit_guard = ExitGuard { signal: Arc::clone(&worker_signal) };
            f(&worker_signal);
        })?;
        Ok(Self { signal, handle })
    }

    fn stop_and_join(self, timeout: Duration) -> bool {
        if self.signal.stop_and_wait(timeout) {
            let _ = self.handle.join();
            true
        } else {
            // Detach rather than block past the shutdown timeout so process exit cannot hang.
            false
        }
    }
}

struct WalSlot {
    stopped: bool,
    worker: Option<WalWorker>,
}

static WAL_SLOT: Mutex<WalSlot> = Mutex::new(WalSlot { stopped: false, worker: None });

fn run_poll_loop<T>(signal: &WalSignal, resource: T, interval: Duration, mut step: impl FnMut(&T)) {
    while !signal.sleep_until_stop(interval) {
        step(&resource);
    }
    // `resource` drops here before `ExitGuard` marks the worker exited.
}

fn run_wal(signal: &WalSignal) {
    if crate::panels::f1::base::rig::on_wine() || signal.is_stopped() {
        return;
    }
    set_below_normal_priority();
    let Some(lib) = load_sqlite_logged(SqliteLib::load()) else {
        return;
    };
    let mut found = None;
    for _ in 0..DISCOVERY_TRIES {
        if signal.sleep_until_stop(DISCOVERY_INTERVAL) {
            return;
        }
        if let Some(db_path) = find_open_d3dscache_db() {
            found = Some(db_path);
            break;
        }
    }
    if signal.is_stopped() {
        return;
    }
    let Some(db_path) = found else {
        log_wal_no_open_db();
        return;
    };
    let Some(keeper) = open_keeper_logged(lib, &db_path) else {
        return;
    };
    run_poll_loop(signal, keeper, POLL_INTERVAL, Keeper::poll);
}

/// Starts the passive `D3DSCache` WAL checkpointer once per process.
pub(super) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let on_wine = crate::panels::f1::base::rig::on_wine();
        if !on_wine {
            if wal_enabled() {
                let already_stopped = WAL_SLOT.lock().unwrap_or_else(PoisonError::into_inner).stopped;
                if !already_stopped {
                    match WalWorker::spawn("pc-journal", run_wal) {
                        Ok(worker) => {
                            let raced_with_shutdown = {
                                let mut slot = WAL_SLOT.lock().unwrap_or_else(PoisonError::into_inner);
                                if slot.stopped {
                                    Some(worker)
                                } else {
                                    slot.worker = Some(worker);
                                    None
                                }
                            };
                            if let Some(worker) = raced_with_shutdown {
                                let _ = worker.stop_and_join(SHUTDOWN_TIMEOUT);
                            }
                        }
                        Err(e) => {
                            tracing::warn!("PC renderer: could not start D3DSCache WAL checkpointer thread: {e}");
                        }
                    }
                }
            } else {
                log_wal_disabled();
            }
        }
    });
}

fn log_wal_summary() {
    if let Some(line) = summary_line() {
        tracing::info!("PC renderer: {line}");
    }
}

/// Signals the passive `D3DSCache` WAL checkpointer thread to exit cleanly and waits up to
/// [`SHUTDOWN_TIMEOUT`] for `WalIndex::drop` and `Database::drop` to complete. Idempotent.
pub(super) fn shutdown() {
    let worker = {
        let mut slot = WAL_SLOT.lock().unwrap_or_else(PoisonError::into_inner);
        slot.stopped = true;
        slot.worker.take()
    };
    if let Some(worker) = worker {
        if !worker.stop_and_join(SHUTDOWN_TIMEOUT) {
            tracing::warn!(
                timeout_ms = SHUTDOWN_TIMEOUT.as_millis() as u64,
                "PC renderer: D3DSCache WAL checkpointer did not stop within shutdown timeout"
            );
        }
        log_wal_summary();
    }
}

/// Summary of passive WAL checkpoint activity so far, for diagnostics.
pub(super) fn summary_line() -> Option<String> {
    let [checkpoints, pages, micros, longest] =
        [&WAL_STATS.checkpoints, &WAL_STATS.pages, &WAL_STATS.micros, &WAL_STATS.longest_micros].map(|n| n.load(Relaxed));
    let ms = |us: u64| us as f64 / 1000.0;
    (checkpoints > 0).then(|| {
        format!(
            "D3DSCache WAL checkpointed {checkpoints} times ({pages} pages, {:.1} ms avg, {:.1} ms max; peak pending {} pages vs OS auto-checkpoint at {OS_AUTO_CHECKPOINT_PAGES})",
            ms(micros / checkpoints),
            ms(longest),
            WAL_STATS.peak_pending.load(Relaxed),
        )
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    const SQLITE_OPEN_CREATE: c_int = 0x0000_0004;

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("tequila-journal-{tag}-{}-{nonce}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn query_text(db: &Database, sql: &CStr) -> String {
        type ExecCallback = unsafe extern "system" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int;
        unsafe extern "system" fn collect(out: *mut c_void, _: c_int, values: *mut *mut c_char, _: *mut *mut c_char) -> c_int {
            // SAFETY: `out` points to the local `String` below; `values` points to the first column C string.
            unsafe {
                if !values.is_null() && !(*values).is_null() {
                    (*out.cast::<String>()).push_str(&CStr::from_ptr(*values).to_string_lossy());
                }
            }
            0
        }
        let mut out = String::new();
        // SAFETY: valid open connection, SQL string, callback, and mutable output pointer.
        let rc = unsafe { (db.lib.exec)(db.handle, sql.as_ptr(), collect as ExecCallback as *const c_void, (&raw mut out).cast(), null_mut()) };
        assert_eq!(rc, 0);
        out
    }

    #[test]
    fn wal_toggle_defaults_on_and_opts_out_on_zero() {
        assert!(parse_opt_out(None));
        assert!(parse_opt_out(Some("1")));
        assert!(parse_opt_out(Some("")));
        assert!(parse_opt_out(Some("on")));
        for off in ["0", " 0 ", "off", "OFF", "false", "False", "no", "NO"] {
            assert!(!parse_opt_out(Some(off)), "{off:?}");
        }
        if std::env::var_os("LARP_JOURNAL_WAL").is_none() {
            assert!(wal_enabled());
        }
    }

    #[test]
    fn missing_winsqlite3_dll_fails_gracefully() {
        assert!(SqliteLib::load_named(w!("no_such_winsqlite3_9999.dll")).is_err());
    }

    #[test]
    fn d3dscache_path_extraction_and_exact_db_resolution() {
        assert_eq!(
            extract_d3dscache_entry(
                r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\5b2c7ac7e4c6900b\6F75_VEN_1002&DEV_7550.dxcache-shm"
            ),
            Some(("5b2c7ac7e4c6900b", "6F75_VEN_1002&DEV_7550.dxcache"))
        );
        assert_eq!(
            extract_d3dscache_entry(
                r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\5b2c7ac7e4c6900b\6F75_VEN_1002&DEV_7550.DXCACHE-WAL"
            ),
            Some(("5b2c7ac7e4c6900b", "6F75_VEN_1002&DEV_7550.DXCACHE"))
        );
        assert_eq!(
            extract_d3dscache_entry(r"\Device\HarddiskVolume3\Cache\D3DSCache\abc123\a_ven_10de&dev_2684.dxcache"),
            Some(("abc123", "a_ven_10de&dev_2684.dxcache"))
        );
        assert_eq!(
            extract_d3dscache_entry(r"D3DSCache\5b2c7ac7e4c6900b\6F75_Ven_10DE&DEV_2684.dxcache-shm"),
            Some(("5b2c7ac7e4c6900b", "6F75_Ven_10DE&DEV_2684.dxcache"))
        );
        for invalid in [
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\NVIDIA\DXCache\a.nvph",
            r"\Device\HarddiskVolume3\Cache\D3DSCache\abc123\a.dxcache",
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\5b2c7ac7e4c6900b\6F75_generic.dxcache-shm",
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\5b2c7ac7e4c6900b\6F75_generic.dxcache-wal",
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\..\a_VEN_10DE.dxcache",
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\abc123\sub\a_VEN_10DE.dxcache",
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\abc123\.dxcache",
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\abc123\notes_VEN_10DE.txt",
            r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\nothex!\a_VEN_10DE.dxcache",
        ] {
            assert_eq!(extract_d3dscache_entry(invalid), None, "{invalid}");
        }

        let local = unique_temp_dir("exact-db");
        let folder = "5b2c7ac7e4c6900b";
        let cache_dir = local.join("D3DSCache").join(folder);
        std::fs::create_dir_all(&cache_dir).unwrap();
        let active_gpu = cache_dir.join("active_VEN_10DE&DEV_2684.dxcache");
        let larger_igpu = cache_dir.join("bigger_VEN_8086&DEV_A780.dxcache");
        std::fs::write(&active_gpu, vec![1u8; 256]).unwrap();
        std::fs::write(&larger_igpu, vec![2u8; 4096]).unwrap();

        // Neither DB has `-shm` yet: must return `None` until `-shm` exists.
        assert_eq!(resolve_d3dscache_db(&local, folder, "active_VEN_10DE&DEV_2684.dxcache"), None);
        assert_eq!(resolve_d3dscache_db(&local, folder, "missing_VEN_0000.dxcache"), None);

        // Creating `-shm` only for `larger_igpu` enables fallback for missing exact files,
        // but must NOT hijack `active_gpu` before `active_gpu-shm` exists.
        std::fs::write(shm_path(&larger_igpu), vec![0u8; 32]).unwrap();
        assert_eq!(resolve_d3dscache_db(&local, folder, "active_VEN_10DE&DEV_2684.dxcache"), None);
        assert_eq!(resolve_d3dscache_db(&local, folder, "missing_VEN_0000.dxcache"), Some(larger_igpu));

        // Once `active_gpu-shm` exists, exact resolution succeeds.
        std::fs::write(shm_path(&active_gpu), vec![0u8; 32]).unwrap();
        assert_eq!(resolve_d3dscache_db(&local, folder, "active_VEN_10DE&DEV_2684.dxcache"), Some(active_gpu));
        assert_eq!(resolve_d3dscache_db(&local, "..", "active_VEN_10DE&DEV_2684.dxcache"), None);
        let _ = std::fs::remove_dir_all(&local);
    }

    #[test]
    fn wal_index_pages_requires_matching_header_copies() {
        let dir = unique_temp_dir("wal-index-hdr");
        let shm = dir.join("test_VEN_10DE.dxcache-shm");
        let write_words = |words: &[u32; WalIndex::HEADER_WORDS]| {
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
            std::fs::write(&shm, bytes).unwrap();
        };

        let mut words = [0u32; WalIndex::HEADER_WORDS];
        for offset in [0usize, 12] {
            words[offset] = 3_007_000;
            words[offset + 2] = 4096;
            words[offset + 3] = 1;
            words[offset + 4] = 123;
            words[offset + 8] = 0x1122_3344;
        }
        words[24] = 42;
        write_words(&words);
        let index = WalIndex::open(&shm).unwrap();
        assert_eq!(index.pages(), Some((123, 42)));
        drop(index);

        // Divergent header copy 12 simulates an in-progress writer update and must return `None`.
        words[12 + 4] = 124;
        write_words(&words);
        let index = WalIndex::open(&shm).unwrap();
        assert_eq!(index.pages(), None);
        drop(index);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wal_passive_checkpoint_keeps_journal_below_os_threshold() {
        let Ok(lib) = SqliteLib::load() else {
            return;
        };
        let dir = unique_temp_dir("wal-passive");
        let missing = dir.join("does_not_exist.dxcache");
        // Production open flags must never create a database file.
        assert!(Database::open(lib, &missing, SQLITE_OPEN_READWRITE_NOMUTEX).is_err());
        assert!(!missing.exists());

        let db_path = dir.join("test_VEN_10DE.dxcache");
        let writer = Database::open(lib, &db_path, SQLITE_OPEN_READWRITE_NOMUTEX | SQLITE_OPEN_CREATE).unwrap();
        writer.exec(c"PRAGMA journal_mode=WAL; CREATE TABLE programs(id INTEGER PRIMARY KEY, data BLOB);").unwrap();

        let keeper = Keeper::open(lib, &db_path).unwrap();
        let mut peak_frames = 0u32;
        for i in 0..600 {
            let sql = CString::new(format!("INSERT INTO programs VALUES({i}, randomblob(9000));")).unwrap();
            writer.exec(&sql).unwrap();
            keeper.poll();
            if let Some((mx_frame, _)) = keeper.index.pages() {
                peak_frames = peak_frames.max(mx_frame);
            }
        }
        assert!(peak_frames < 2 * CHECKPOINT_PAGES, "WAL grew to {peak_frames} frames");
        assert_eq!(query_text(&writer, c"PRAGMA integrity_check"), "ok");
        assert_eq!(query_text(&writer, c"SELECT count(*) FROM programs"), "600");
        assert!(summary_line().is_some_and(|line| line.contains("checkpointed")));

        // Verify WalIndex rejects short/non-WAL files cleanly.
        let non_wal = dir.join("zeroed.dxcache-shm");
        std::fs::write(&non_wal, vec![0u8; 32 << 10]).unwrap();
        assert_eq!(WalIndex::open(&non_wal).unwrap().pages(), None);
        let tiny = dir.join("tiny.dxcache-shm");
        std::fs::write(&tiny, [0u8; 16]).unwrap();
        assert!(WalIndex::open(&tiny).is_err());

        drop(keeper);
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn logging_paths_emit_events_under_active_tracing_subscriber() {
        use tracing::{Event, Level, Metadata, Subscriber, span};

        struct Capture(Arc<Mutex<Vec<(Level, String)>>>);
        impl Subscriber for Capture {
            fn enabled(&self, meta: &Metadata<'_>) -> bool {
                matches!(*meta.level(), Level::INFO | Level::WARN)
            }
            fn event(&self, event: &Event<'_>) {
                let mut msg = String::new();
                event.record(&mut |field: &tracing::field::Field, value: &dyn std::fmt::Debug| {
                    if field.name() == "message" {
                        msg = format!("{value:?}");
                    }
                });
                self.0.lock().unwrap().push((*event.metadata().level(), msg));
            }
            fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
                span::Id::from_u64(1)
            }
            fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
            fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
            fn enter(&self, _: &span::Id) {}
            fn exit(&self, _: &span::Id) {}
        }

        let captured = Arc::new(Mutex::new(Vec::new()));
        // Keep a second Dispatch alive so tracing's global callsite interest cache cannot suppress events across parallel test threads.
        let _second = tracing::Dispatch::new(Capture(Arc::default()));
        let _guard = tracing::subscriber::set_default(Capture(captured.clone()));

        let dir = unique_temp_dir("logging");

        log_wal_disabled_for(false);
        log_wal_disabled_for(true);
        log_wal_no_open_db();
        assert!(load_sqlite_logged(SqliteLib::load_named(w!("no_such_winsqlite3_9999.dll"))).is_none());

        let has_sqlite = if let Ok(lib) = SqliteLib::load() {
            assert!(open_keeper_logged(lib, &dir.join("missing.dxcache")).is_none());
            let db_path = dir.join("active_VEN_10DE.dxcache");
            let writer = Database::open(lib, &db_path, SQLITE_OPEN_READWRITE_NOMUTEX | SQLITE_OPEN_CREATE).unwrap();
            writer.exec(c"PRAGMA journal_mode=WAL; CREATE TABLE t(x INT);").unwrap();
            let keeper = open_keeper_logged(lib, &db_path);
            assert!(keeper.is_some());
            drop(keeper);
            drop(writer);
            true
        } else {
            false
        };

        let events = captured.lock().unwrap();
        assert!(
            events.iter().any(|(lvl, msg)| *lvl == Level::INFO && msg.contains("LARP_JOURNAL_WAL=0") && !msg.contains("TEQUILA_FPS_ALL=0")),
            "{events:?}"
        );
        assert!(
            events.iter().any(|(lvl, msg)| *lvl == Level::INFO && msg.contains("TEQUILA_FPS_ALL=0") && !msg.contains("LARP_JOURNAL_WAL=0")),
            "{events:?}"
        );
        assert!(events.iter().any(|(lvl, msg)| *lvl == Level::INFO && msg.contains("no open cache database found")), "{events:?}");
        assert!(events.iter().any(|(lvl, msg)| *lvl == Level::INFO && msg.contains("WAL checkpointer inactive; OS default remains")), "{events:?}");
        if has_sqlite {
            assert!(events.iter().any(|(lvl, msg)| *lvl == Level::INFO && msg.contains("WAL checkpointer active")), "{events:?}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wal_shutdown_wakes_and_drops_resource_cleanly_before_join() {
        struct DropTracker {
            dropped: Arc<AtomicBool>,
        }
        impl Drop for DropTracker {
            fn drop(&mut self) {
                self.dropped.store(true, Release);
            }
        }

        let ready = Arc::new(Barrier::new(2));
        let dropped = Arc::new(AtomicBool::new(false));
        let ready_worker = Arc::clone(&ready);
        let dropped_worker = Arc::clone(&dropped);

        let worker = WalWorker::spawn("test-wal-clean", move |signal| {
            let resource = DropTracker { dropped: dropped_worker };
            ready_worker.wait();
            // Use a 30-second interval so shutdown must actively wake the worker rather than wait out the sleep.
            run_poll_loop(signal, resource, Duration::from_secs(30), |_| {});
        })
        .unwrap();

        ready.wait();
        assert!(!dropped.load(Acquire));

        let started = Instant::now();
        let stopped = worker.stop_and_join(SHUTDOWN_TIMEOUT);
        let elapsed = started.elapsed();

        assert!(stopped, "worker should shut down cleanly within budget");
        assert!(dropped.load(Acquire), "resource Drop must complete before stop_and_join returns");
        assert!(elapsed < SHUTDOWN_TIMEOUT, "clean shutdown took too long: {elapsed:?}");
    }

    #[test]
    fn wal_shutdown_bounds_slow_worker_without_hanging() {
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Release);
            }
        }

        let in_step = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let dropped = Arc::new(AtomicBool::new(false));

        let in_step_worker = Arc::clone(&in_step);
        let release_worker = Arc::clone(&release);
        let dropped_worker = Arc::clone(&dropped);

        let worker = WalWorker::spawn("test-wal-slow", move |signal| {
            let resource = DropFlag(dropped_worker);
            run_poll_loop(signal, resource, Duration::from_millis(1), |_| {
                in_step_worker.wait();
                release_worker.wait();
            });
        })
        .unwrap();

        in_step.wait();

        let started = Instant::now();
        let stopped = worker.stop_and_join(Duration::from_millis(60));
        let elapsed = started.elapsed();

        assert!(!stopped, "wedged worker must time out rather than hang");
        assert!(elapsed < SHUTDOWN_TIMEOUT, "bounded shutdown exceeded 500ms: {elapsed:?}");
        assert!(!dropped.load(Acquire), "resource is still held while worker is blocked in step");

        // Unblock the worker so it exits cleanly after observing the stop signal.
        release.wait();
    }

    #[test]
    fn wal_shutdown_drops_real_keeper_handles_before_join() {
        let Ok(lib) = SqliteLib::load() else {
            return;
        };
        let dir = unique_temp_dir("wal-shutdown-keeper");
        let db_path = dir.join("active_VEN_10DE.dxcache");
        let writer = Database::open(lib, &db_path, SQLITE_OPEN_READWRITE_NOMUTEX | SQLITE_OPEN_CREATE).unwrap();
        writer.exec(c"PRAGMA journal_mode=WAL; CREATE TABLE t(id INTEGER PRIMARY KEY); INSERT INTO t VALUES(1);").unwrap();

        let opened = Arc::new(Barrier::new(2));
        let opened_worker = Arc::clone(&opened);
        let worker_path = db_path.clone();

        let worker = WalWorker::spawn("test-wal-keeper", move |signal| {
            let keeper = Keeper::open(lib, &worker_path).unwrap();
            opened_worker.wait();
            run_poll_loop(signal, keeper, Duration::from_secs(30), Keeper::poll);
        })
        .unwrap();

        opened.wait();
        // Drop the test writer so the worker's `Keeper` is the sole holder of the SQLite connection and `-shm` mapping.
        drop(writer);

        let started = Instant::now();
        let stopped = worker.stop_and_join(SHUTDOWN_TIMEOUT);
        let elapsed = started.elapsed();

        assert!(stopped, "keeper worker should shut down cleanly within budget");
        assert!(elapsed < SHUTDOWN_TIMEOUT, "keeper shutdown took too long: {elapsed:?}");
        // Removing the directory on Windows succeeds only if both `WalIndex` (`UnmapViewOfFile`)
        // and `Database` (`sqlite3_close_v2`) have already been dropped.
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn wal_shutdown_is_idempotent_when_unstarted_or_repeated() {
        shutdown();
        shutdown();
    }
}
