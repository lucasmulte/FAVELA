use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};

use crate::Converter;

/// Identifies one conversion result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(blake3::Hash);

impl CacheKey {
    pub fn new(converter: &dyn Converter, input: &[u8]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(converter.id().as_bytes());
        h.update(&[0]);
        h.update(&converter.version().to_le_bytes());
        h.update(input);
        CacheKey(h.finalize())
    }

    pub fn to_hex(&self) -> String {
        self.0.to_hex().to_string()
    }
}

/// Content-addressed store under the user's cache directory.
///
/// The keys ([`CacheKey`]) and the entries' bytes do not depend on how an
/// entry is written: with `LARP_TRANSLATION_WRITE_BG=1` ([`Cache::open`])
/// only the flush of an entry to the disk (`sync_all`) is left to a thread
/// of its own ([`syncer`]), after the rename; the entry is whole and
/// readable at once (a process killed keeps what the system was given;
/// only a power cut can leave one unflushed, which a reader finds empty or
/// unreadable and converts again).
#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
    background_sync: bool,
}

impl Cache {
    /// Opens (creating) a cache at `root`. Refuses locations inside the repo.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        larp_core::ensure_outside_repo(&root)?;
        std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Cache { root, background_sync: background_sync_asked() })
    }

    /// The same cache, its entries flushed to the disk by a thread of its
    /// own (`on`) or before their rename (as by default).
    pub fn with_background_sync(mut self, on: bool) -> Self {
        self.background_sync = on;
        self
    }

    pub fn path_for(&self, key: &CacheKey) -> PathBuf {
        let hex = key.to_hex();
        self.root.join(&hex[..2]).join(&hex[2..])
    }

    /// Returns the cached output for `input`, converting it first if needed.
    pub fn get_or_convert(&self, converter: &dyn Converter, input: &[u8]) -> Result<PathBuf> {
        let looking = larp_tracy::zone!("cache: look up");
        let key = CacheKey::new(converter, input);
        let path = self.path_for(&key);
        let found = is_usable(&path);
        drop(looking);
        if found {
            tracing::trace!(converter = converter.id(), key = %key.to_hex(), "cache: hit");
            return Ok(path);
        }
        // Skip the registry on hits; coalesce only concurrent misses for this path.
        let flight = Flight::new(&path);
        let _guard = flight.lock().lock().unwrap_or_else(|e| e.into_inner());
        if is_usable(&path) {
            return Ok(path.clone());
        }
        // A zero-length entry can only be torn: converter output is renamed
        // into place after a full write, and is never empty (the shader
        // cache's fall-back marker, `VSHW`, has its bytes too). Drop it so the
        // rename below publishes fresh output instead of the empty file
        // serving as a hit forever. (Porte de larpcity/larp 15e1720, #4355.)
        if is_empty_file(&path) {
            let _ = std::fs::remove_file(&path);
        }
        let output = converter
            .convert(input)
            .with_context(|| format!("converter {} v{}", converter.id(), converter.version()))?;
        let _zone = larp_tracy::zone!("cache: write");
        let dir = path.parent().expect("hashed path has a parent");
        std::fs::create_dir_all(dir)?;
        // Write-then-rename so readers never see partial output. A stale
        // `.tmp-*` leftover from a previously crashed process must not
        // poison the conversion: retry with a fresh name on AlreadyExists.
        let tmp;
        let mut file = loop {
            let candidate = tempfile_in(dir);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    tmp = candidate;
                    break file;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        };
        // Sync before publishing so a crash cannot leave a renamed entry
        // whose contents never reached disk; with the flush in the
        // background, after it (the entry is whole for every reader at once).
        let written = if self.background_sync {
            file.write_all(&output)
        } else {
            file.write_all(&output).and_then(|()| file.sync_all())
        };
        drop(file);
        let published = written.and_then(|()| std::fs::rename(&tmp, &path));
        if published.is_err() {
            let _ = std::fs::remove_file(&tmp);
            // A concurrent process may have published the same key while we
            // converted. If the destination now exists, treat it as a hit.
            if is_usable(&path) {
                return Ok(path.clone());
            }
        }
        published?;
        if self.background_sync {
            syncer().push(&path, output.len() as u64);
        }
        Ok(path.clone())
    }
}

/// `LARP_TRANSLATION_WRITE_BG=1`: entries are flushed to the disk by a
/// thread of their own (default off until an opening shows the gain).
fn background_sync_asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_TRANSLATION_WRITE_BG").is_ok_and(|v| v.trim() == "1"))
}

/// The bytes waiting for the background flush at most: past them an entry
/// is flushed on the thread that wrote it, as without the switch.
const SYNC_QUEUE_MAX: u64 = 64 << 20;

/// The entries renamed and not flushed yet, and their bytes.
#[derive(Debug)]
pub(crate) struct Syncer {
    queue: Mutex<(std::collections::VecDeque<(PathBuf, u64)>, u64)>,
    ready: std::sync::Condvar,
    max: u64,
}

impl Syncer {
    const fn new(max: u64) -> Syncer {
        Syncer { queue: Mutex::new((std::collections::VecDeque::new(), 0)), ready: std::sync::Condvar::new(), max }
    }

    /// Whether `len` more bytes fit in the queue now (taken if so).
    fn admit(&self, path: &Path, len: u64) -> bool {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.1.saturating_add(len) > self.max && !q.0.is_empty() {
            return false;
        }
        q.0.push_back((path.to_path_buf(), len));
        q.1 += len;
        self.ready.notify_one();
        true
    }

    /// Flushes the entry at `path` later, or now if the queue is full.
    fn push(&'static self, path: &Path, len: u64) {
        static STARTED: std::sync::Once = std::sync::Once::new();
        let mut running = true;
        STARTED.call_once(|| {
            running = std::thread::Builder::new()
                .name("larp-translation-sync".into())
                .spawn(move || self.run())
                .is_ok();
        });
        if !running || !self.admit(path, len) {
            flush(path);
        }
    }

    /// The thread's work: each entry flushed in turn.
    fn run(&self) {
        loop {
            let (path, len) = {
                let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(next) = q.0.pop_front() {
                        break next;
                    }
                    q = self.ready.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            };
            flush(&path);
            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            q.1 = q.1.saturating_sub(len);
            self.ready.notify_all();
        }
    }

    /// Entries and bytes waiting for their flush.
    pub(crate) fn pending(&self) -> (usize, u64) {
        let q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        (q.0.len(), q.1)
    }
}

fn syncer() -> &'static Syncer {
    static SYNCER: Syncer = Syncer::new(SYNC_QUEUE_MAX);
    &SYNCER
}

/// Flushes the file at `path` to the disk (one replaced or gone meanwhile
/// is nothing to flush).
fn flush(path: &Path) {
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = file.sync_all();
    }
}

/// Entries written with the background flush that wait for it (none
/// without `LARP_TRANSLATION_WRITE_BG=1`), for a line of proof.
pub fn background_sync_pending() -> (usize, u64) {
    syncer().pending()
}

/// Whether `path` holds usable cache output: an existing non-empty file.
/// A zero-length file is torn output (entries are published by renaming a
/// fully written temp file, and converter output is never empty), so it
/// must not satisfy a hit.
fn is_usable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn is_empty_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == 0)
}

type FlightMap = HashMap<PathBuf, Arc<Mutex<()>>>;

fn flights() -> &'static Mutex<FlightMap> {
    static FLIGHTS: OnceLock<Mutex<FlightMap>> = OnceLock::new();
    FLIGHTS.get_or_init(Mutex::default)
}

struct Flight<'a> {
    path: &'a Path,
    lock: Option<Arc<Mutex<()>>>,
}

impl<'a> Flight<'a> {
    fn new(path: &'a Path) -> Self {
        let mut active = flights().lock().unwrap_or_else(|e| e.into_inner());
        let lock = match active.get(path) {
            Some(lock) => Arc::clone(lock),
            None => Arc::clone(active.entry(path.to_path_buf()).or_default()),
        };
        Self {
            path,
            lock: Some(lock),
        }
    }

    fn lock(&self) -> &Mutex<()> {
        self.lock.as_deref().expect("live flight")
    }
}

impl Drop for Flight<'_> {
    fn drop(&mut self) {
        let mut active = flights().lock().unwrap_or_else(|e| e.into_inner());
        // Release our Arc under the registry lock, otherwise two departing callers
        // could both see a remaining caller and neither remove the entry.
        drop(self.lock.take());
        if active
            .get(self.path)
            .is_some_and(|lock| Arc::strong_count(lock) == 1)
        {
            active.remove(self.path);
        }
    }
}

static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn tempfile_in(dir: &Path) -> PathBuf {
    use std::sync::atomic::Ordering;
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Barrier, Condvar};
    use std::time::Duration;

    struct TestDir(Cache);

    impl TestDir {
        fn new() -> Self {
            let root = tempfile_in(&std::env::temp_dir());
            std::fs::create_dir(&root).unwrap();
            Self(Cache { root, background_sync: false })
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.root);
        }
    }

    struct TestConverter<F>(F);

    impl<F: Fn(&[u8]) -> Result<Vec<u8>> + Send + Sync> Converter for TestConverter<F> {
        fn id(&self) -> &'static str {
            "test.cache"
        }
        fn version(&self) -> u32 {
            1
        }
        fn convert(&self, input: &[u8]) -> Result<Vec<u8>> {
            (self.0)(input)
        }
    }

    #[test]
    fn one_cold_conversion_for_concurrent_requests() {
        const WORKERS: usize = 16;
        let dir = TestDir::new();
        let cache = &dir.0;
        let start = Barrier::new(WORKERS);
        let calls = AtomicUsize::new(0);
        let converter = TestConverter(|input: &[u8]| {
            calls.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(50));
            Ok(input.iter().rev().copied().collect())
        });
        std::thread::scope(|scope| {
            for _ in 0..WORKERS {
                let (start, converter) = (&start, &converter);
                scope.spawn(move || {
                    start.wait();
                    let path = cache.get_or_convert(converter, b"test").unwrap();
                    assert_eq!(std::fs::read(path).unwrap(), b"tset");
                });
            }
        });
        let warm = cache.get_or_convert(&converter, b"test").unwrap();
        assert_eq!(std::fs::read(&warm).unwrap(), b"tset");
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(!flights().lock().unwrap().contains_key(&warm));
    }

    #[test]
    fn different_keys_can_convert_in_parallel() {
        let dir = TestDir::new();
        let cache = &dir.0;
        let entered = (Mutex::new(0usize), Condvar::new());
        let converter = TestConverter(|input: &[u8]| {
            let (count, ready) = &entered;
            let mut count = count.lock().unwrap();
            *count += 1;
            ready.notify_all();
            let (_count, deadline) = ready
                .wait_timeout_while(count, Duration::from_secs(3), |n| *n < 2)
                .unwrap();
            assert!(!deadline.timed_out(), "independent keys were serialized");
            Ok(input.to_vec())
        });
        std::thread::scope(|scope| {
            for input in [b"one", b"two"] {
                let converter = &converter;
                scope.spawn(move || {
                    let path = cache.get_or_convert(converter, input).unwrap();
                    assert_eq!(std::fs::read(path).unwrap(), input);
                });
            }
        });
    }

    struct KeyHelper;

    impl Converter for KeyHelper {
        fn id(&self) -> &'static str {
            "test.cache"
        }
        fn version(&self) -> u32 {
            1
        }
        fn convert(&self, _input: &[u8]) -> Result<Vec<u8>> {
            unreachable!("KeyHelper only computes cache keys")
        }
    }

    #[test]
    fn concurrent_publisher_final_file_is_accepted() {
        let dir = TestDir::new();
        let cache = &dir.0;
        let published = b"published-by-concurrent-process".to_vec();
        let published_for_closure = published.clone();
        // Stands in for a concurrent process that published the same key and
        // still holds the file open without sharing, so our rename cannot
        // replace it and fails even though the destination exists.
        let holder: Arc<Mutex<Option<std::fs::File>>> = Arc::new(Mutex::new(None));
        #[cfg(windows)]
        let holder_for_closure = Arc::clone(&holder);
        let converter = TestConverter(move |input: &[u8]| {
            let key = CacheKey::new(&KeyHelper, input);
            let dest = cache.path_for(&key);
            std::fs::create_dir_all(dest.parent().expect("hashed path has a parent")).unwrap();
            std::fs::write(&dest, &published_for_closure).unwrap();
            // Compile-time gate: `std::os::windows` does not exist on other
            // targets, so a runtime `cfg!(windows)` would not compile there.
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .share_mode(0)
                    .open(&dest)
                    .unwrap();
                *holder_for_closure.lock().unwrap() = Some(file);
            }
            Ok(published_for_closure.clone())
        });
        let path = cache.get_or_convert(&converter, b"race").unwrap();
        drop(holder.lock().unwrap().take());
        assert_eq!(std::fs::read(&path).unwrap(), published);
    }

    #[test]
    fn stale_tmp_file_does_not_poison_conversion() {
        let dir = TestDir::new();
        let cache = &dir.0;
        let converter = TestConverter(|input: &[u8]| Ok(input.to_vec()));
        let key = CacheKey::new(&converter, b"stale-tmp");
        let path = cache.path_for(&key);
        let out_dir = path.parent().unwrap();
        std::fs::create_dir_all(out_dir).unwrap();
        // Occupy the next batch of temp names this process would generate so
        // the write path is guaranteed to hit a stale `.tmp-*` file.
        let base = TMP_COUNTER.load(Ordering::Relaxed);
        for i in base..base + 64 {
            let stale = out_dir.join(format!(".tmp-{}-{i}", std::process::id()));
            std::fs::write(&stale, b"junk").unwrap();
        }
        let published = cache
            .get_or_convert(&converter, b"stale-tmp")
            .expect("stale .tmp file must not fail the conversion");
        assert_eq!(std::fs::read(&published).unwrap(), b"stale-tmp");
    }

    #[test]
    fn failed_conversion_can_be_retried() {
        let dir = TestDir::new();
        let calls = AtomicUsize::new(0);
        let converter = TestConverter(|input: &[u8]| {
            anyhow::ensure!(calls.fetch_add(1, Ordering::Relaxed) != 0, "first attempt");
            Ok(input.to_vec())
        });
        assert!(dir.0.get_or_convert(&converter, b"retry").is_err());
        let path = dir.0.get_or_convert(&converter, b"retry").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"retry");
        assert!(!flights().lock().unwrap().contains_key(&path));
    }

    #[test]
    fn zero_length_entry_is_reconverted() {
        let dir = TestDir::new();
        let cache = &dir.0;
        let calls = AtomicUsize::new(0);
        let converter = TestConverter(|input: &[u8]| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(input.iter().rev().copied().collect())
        });
        let key = CacheKey::new(&converter, b"torn");
        let path = cache.path_for(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
        let published = cache.get_or_convert(&converter, b"torn").unwrap();
        assert_eq!(std::fs::read(&published).unwrap(), b"nrot");
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "empty entry must reconvert"
        );
        // The repaired entry now hits without reconverting again.
        let warm = cache.get_or_convert(&converter, b"torn").unwrap();
        assert_eq!(std::fs::read(&warm).unwrap(), b"nrot");
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn put_async_roundtrip_and_kill_safe() {
        let dir = TestDir::new();
        let cache = dir.0.clone().with_background_sync(true);
        let calls = AtomicUsize::new(0);
        let converter = TestConverter(|input: &[u8]| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(input.iter().rev().copied().collect())
        });
        // Read back at once, before any flush: whole, and keyed as without the switch.
        let path = cache.get_or_convert(&converter, b"async").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"cnysa");
        assert_eq!(path, dir.0.path_for(&CacheKey::new(&converter, b"async")));
        // A hit afterwards converts nothing, with or without the switch.
        assert_eq!(dir.0.get_or_convert(&converter, b"async").unwrap(), path);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        // A writer killed mid-write leaves its temporary: never an entry.
        let other = cache.path_for(&CacheKey::new(&converter, b"killed"));
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(other.parent().unwrap().join(format!(".tmp-{}-999999", std::process::id())), b"torn").unwrap();
        assert_eq!(std::fs::read(cache.get_or_convert(&converter, b"killed").unwrap()).unwrap(), b"dellik");
        // One flushed by nobody (a power cut before it): empty is converted again.
        std::fs::write(&other, b"").unwrap();
        assert_eq!(std::fs::read(cache.get_or_convert(&converter, b"killed").unwrap()).unwrap(), b"dellik");
        // The flushes run out.
        let began = std::time::Instant::now();
        while background_sync_pending().0 != 0 {
            assert!(began.elapsed() < Duration::from_secs(10), "the background flush never ran");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_background_flush_has_a_cap_in_bytes() {
        let s = Syncer::new(100);
        let p = Path::new("x");
        assert!(s.admit(p, 60));
        assert!(!s.admit(p, 60), "past the cap: flushed by the writer");
        assert!(s.admit(p, 40));
        assert_eq!(s.pending(), (2, 100));
        // One larger than the cap alone in the queue still goes to the thread.
        let s = Syncer::new(10);
        assert!(s.admit(p, 500));
    }
}
