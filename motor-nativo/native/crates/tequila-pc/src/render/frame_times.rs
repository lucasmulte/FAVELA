//! Opt-in per-present frame times (`LARP_FRAME_TIMES_CSV=<path>`), for route benchmarks.
//!
//! The file has one row for each present after the first:
//! `TimeInSeconds,MsBetweenPresents,Zone` — the first two columns are PresentMon's names (the time in UNIX seconds,
//! the interval since the present before in milliseconds), so readers that take them work; the third is the bench
//! route's current zone or phase (empty outside a route).
//!
//! The row is recorded where the window presents (`screen.rs`), which covers frame generation off and on. Rows are
//! kept in a preallocated lock-free buffer (`CAP` slots, 16 MiB when the switch is set) and written to the file when a
//! route zone ends and when the game ends (`system/ending.rs`), so no disk write happens during a zone's flight.
//! With `LARP_FRAME_TIMES_CSV` unset nothing is allocated and the present path does one `OnceLock` check.
//!
//! After CoinTosser's `larp-gpu/src/host.rs` `note_present_time` (Hustler, by CoinTosser, GPL-3.0-or-later), with a
//! lock-free buffer and the zone column for Golden Hour's bench route on LarpSandwich Native (MishuMocha,
//! GPL-3.0-or-later).
use std::ffi::OsString;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{
    AtomicU32, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Rows kept in memory before new ones are dropped (1,048,576: over an hour at 240 presents a second).
const CAP: usize = 1 << 20;

struct Slot {
    /// UNIX time of the present, seconds (`f64` bits).
    time: AtomicU64,
    /// Time since the present before, milliseconds (`f32` bits).
    ms: AtomicU32,
    /// Index into `Times::zones`.
    zone: AtomicU32,
}

impl Slot {
    fn new() -> Slot {
        Slot { time: AtomicU64::new(0), ms: AtomicU32::new(0), zone: AtomicU32::new(0) }
    }
}

struct Writer {
    file: Option<std::io::BufWriter<std::fs::File>>,
    /// Rows already written to the file.
    flushed: usize,
    reported_dropped: bool,
}

struct Times {
    /// Rows written by the presenter and ready to be flushed (`slots.len()` at most).
    ///
    /// Ordering invariant: `Out::present` holds `screen::State::turn`, serializing all calls to
    /// [`Times::record`] (single producer). Each slot `i` is written once and then published with
    /// `ready.store(i + 1, Release)`; [`Times::flush_rows`] reads `ready.load(Acquire)` before
    /// reading slots `start..ready`.
    ready: AtomicUsize,
    /// Presents that asked for a slot, to count those past capacity.
    next: AtomicUsize,
    slots: Box<[Slot]>,
    began: Instant,
    /// Time since `began` of the last present, nanoseconds; `u64::MAX` before the first.
    last: AtomicU64,
    /// Interned zone names; index 0 is always `""`.
    zones: Mutex<Vec<String>>,
    /// Index into `zones` for the current route phase.
    ///
    /// Ordering invariant: stored with `Release` after `zones` is unlocked, and loaded with
    /// `Acquire` in [`Times::record`] before publishing `ready` with `Release`, so any zone index
    /// observed in a flushed slot is guaranteed to be present when [`Times::flush_rows`] locks
    /// `zones` after `ready.load(Acquire)`.
    current: AtomicU32,
    writer: Mutex<Writer>,
}

static TIMES: OnceLock<Option<Times>> = OnceLock::new();

impl Times {
    fn init_from(path: Option<OsString>, cap: usize) -> Option<Times> {
        let path = path.filter(|p| !p.is_empty())?;
        let file_path = Path::new(&path);
        if let Some(parent) = file_path.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::File::create(file_path) {
            Ok(file) => {
                let mut file = std::io::BufWriter::new(file);
                let _ = writeln!(file, "TimeInSeconds,MsBetweenPresents,Zone");
                let _ = file.flush();
                tracing::info!(path = %file_path.display(), "frame times: each present's interval written (LARP_FRAME_TIMES_CSV)");
                let slots = (0..cap).map(|_| Slot::new()).collect::<Vec<_>>().into_boxed_slice();
                Some(Times {
                    ready: AtomicUsize::new(0),
                    next: AtomicUsize::new(0),
                    slots,
                    began: Instant::now(),
                    last: AtomicU64::new(u64::MAX),
                    zones: Mutex::new(vec![String::new()]),
                    current: AtomicU32::new(0),
                    writer: Mutex::new(Writer { file: Some(file), flushed: 0, reported_dropped: false }),
                })
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %file_path.display(), "frame times: the file named by LARP_FRAME_TIMES_CSV could not be made");
                None
            }
        }
    }

    fn set_phase(&self, name: &str) {
        let clean: String = name.chars().map(|c| if matches!(c, ',' | '\n' | '\r') { '_' } else { c }).collect();
        let id = {
            let mut zones = self.zones.lock().unwrap_or_else(PoisonError::into_inner);
            if zones.is_empty() {
                zones.push(String::new());
            }
            match zones.iter().position(|z| *z == clean) {
                Some(i) => i,
                None => {
                    zones.push(clean);
                    zones.len() - 1
                }
            }
        };
        self.current.store(id as u32, Release);
    }

    #[inline]
    fn record(&self) {
        let now = Instant::now();
        let stamp = now.duration_since(self.began).as_nanos() as u64;
        let prev = self.last.swap(stamp, Relaxed);
        if prev == u64::MAX {
            return;
        }
        let ms = stamp.saturating_sub(prev) as f64 / 1_000_000.0;
        let unix = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        // Single producer (serialized by `screen::State::turn`); each slot is written once and published by `ready`.
        let i = self.next.fetch_add(1, Relaxed);
        if i >= self.slots.len() {
            return;
        }
        let zone = self.current.load(Acquire);
        let slot = &self.slots[i];
        slot.time.store(unix.to_bits(), Relaxed);
        slot.ms.store((ms as f32).to_bits(), Relaxed);
        slot.zone.store(zone, Relaxed);
        self.ready.store(i + 1, Release);
    }

    fn flush_rows(&self) {
        let cap = self.slots.len();
        let ready = self.ready.load(Acquire).min(cap);
        let zones = self.zones.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut w = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let start = w.flushed;
        if ready > start
            && let Some(file) = w.file.as_mut()
        {
            for i in start..ready {
                let slot = &self.slots[i];
                let unix = f64::from_bits(slot.time.load(Relaxed));
                let ms = f32::from_bits(slot.ms.load(Relaxed));
                let zone = zones.get(slot.zone.load(Relaxed) as usize).map_or("", String::as_str);
                let _ = writeln!(file, "{unix:.4},{ms:.3},{zone}");
            }
            let _ = file.flush();
            w.flushed = ready;
        }
        let total = self.next.load(Relaxed);
        if total > cap && !w.reported_dropped {
            w.reported_dropped = true;
            tracing::warn!("frame times: {} presents did not fit the {cap}-row buffer and are not in the CSV", total - cap);
        }
    }
}

#[inline]
fn times() -> Option<&'static Times> {
    TIMES.get_or_init(|| Times::init_from(std::env::var_os("LARP_FRAME_TIMES_CSV"), CAP)).as_ref()
}

/// Says which zone or phase the bench route is in; later presents carry it in the CSV's `Zone` column.
/// Does nothing (and allocates nothing) when `LARP_FRAME_TIMES_CSV` is not set.
pub(crate) fn phase(name: &str) {
    let Some(t) = times() else { return };
    t.set_phase(name);
}

/// One successful present: its UNIX time and the interval since the one before. Called where the swap chain
/// presents, for frame generation off and on alike.
#[inline]
pub(crate) fn presented() {
    let Some(t) = times() else { return };
    t.record();
}

/// Writes the rows recorded since the last flush to the CSV. Called at each route zone's end and when the game ends.
pub(crate) fn flush() {
    // Use `get()` rather than `get_or_init()` so exit/crash cleanup never allocates or creates files when never active.
    let Some(t) = TIMES.get().and_then(Option::as_ref) else { return };
    t.flush_rows();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Relaxed);
        std::env::temp_dir().join(format!("tequila-frame-times-{label}-{}-{n}", std::process::id()))
    }

    #[test]
    fn unset_or_empty_env_is_inactive_with_zero_writes() {
        assert!(Times::init_from(None, 16).is_none());
        assert!(Times::init_from(Some(OsString::new()), 16).is_none());
    }

    #[test]
    fn records_samples_zone_transitions_and_flushes_csv() {
        let dir = unique_temp_dir("zones");
        let csv_path = dir.join("nested").join("frames.csv");
        let t = Times::init_from(Some(csv_path.as_os_str().to_os_string()), 64).expect("recorder created");

        // Header is created immediately, before any presents.
        let initial = std::fs::read_to_string(&csv_path).expect("read header");
        assert_eq!(initial.trim(), "TimeInSeconds,MsBetweenPresents,Zone");

        // First present sets the baseline timestamp and produces no row.
        t.record();
        t.flush_rows();
        assert_eq!(std::fs::read_to_string(&csv_path).unwrap().lines().count(), 1);

        // Second present produces a row with the default empty zone.
        std::thread::sleep(std::time::Duration::from_millis(2));
        t.record();

        // CSV-unsafe characters in zone names are sanitized to underscores.
        t.set_phase("zone_1,bad\nname\r");
        t.record();
        t.record();
        t.flush_rows();

        // A second flush after transitioning zones appends only new rows.
        t.set_phase("zone_2");
        t.record();
        t.flush_rows();
        // Repeated flush with no new rows is a no-op.
        t.flush_rows();

        let text = std::fs::read_to_string(&csv_path).expect("read csv");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 5, "header + 4 sample rows: {lines:?}");
        assert_eq!(lines[0], "TimeInSeconds,MsBetweenPresents,Zone");

        let zones: Vec<&str> = lines[1..]
            .iter()
            .map(|line| {
                let parts: Vec<&str> = line.split(',').collect();
                assert_eq!(parts.len(), 3, "expected 3 CSV columns in `{line}`");
                let unix: f64 = parts[0].parse().expect("valid UNIX timestamp");
                let ms: f32 = parts[1].parse().expect("valid frame time ms");
                assert!(unix > 0.0 && ms >= 0.0);
                parts[2]
            })
            .collect();
        assert_eq!(zones, vec!["", "zone_1_bad_name_", "zone_1_bad_name_", "zone_2"]);

        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drops_samples_past_capacity_cleanly() {
        let dir = unique_temp_dir("cap");
        let csv_path = dir.join("cap.csv");
        let t = Times::init_from(Some(csv_path.as_os_str().to_os_string()), 3).expect("recorder created");

        // 1 baseline + 5 measured presents into a 3-slot ring: 3 written, 2 dropped.
        for _ in 0..6 {
            t.record();
        }
        t.flush_rows();

        assert_eq!(t.next.load(Relaxed), 5);
        assert_eq!(t.ready.load(Acquire), 3);
        let text = std::fs::read_to_string(&csv_path).expect("read csv");
        assert_eq!(text.lines().count(), 4, "header + 3 capped rows");

        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
