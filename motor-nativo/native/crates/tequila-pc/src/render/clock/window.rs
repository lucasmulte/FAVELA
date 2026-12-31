//! Full reporting windows. No additional GPU queries. A single worker owns
//! the sweep and file I/O. Drop a window rather than wait for a busy worker.
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};

const LIMIT: usize = 1 << 20;
type Key = (usize, u64);
#[derive(Default)]
pub(super) struct Window {
    spans: Vec<(u64, u64, Key)>,
    dropped: usize,
    saturated: usize,
}
impl Window {
    pub(super) fn add(&mut self, queue: usize, marks: &[u64], times: &[u64], saturated: bool) {
        self.saturated += usize::from(saturated);
        if marks.len() > LIMIT - self.spans.len()
            || times.len() != marks.len() + 1
            || times.windows(2).any(|p| p[0] > p[1])
        {
            self.dropped += 1;
            return;
        }
        self.spans.extend(
            marks
                .iter()
                .zip(times.windows(2))
                .filter(|(_, t)| t[0] < t[1])
                .map(|(&k, t)| (t[0], t[1], (queue, k))),
        );
    }

    fn sweep(&self) -> (HashMap<Key, [u64; 2]>, u64) {
        let mut totals = HashMap::new();
        let mut edges = Vec::with_capacity(self.spans.len() * 2);
        for (i, &(a, b, key)) in self.spans.iter().enumerate() {
            totals.entry(key).or_insert([0, 0])[0] += b - a;
            edges.push((a, i * 2));
            edges.push((b, i * 2 + 1));
        }
        edges.sort_unstable();
        // XOR identifies the only remaining interval whenever depth is one.
        let (mut depth, mut id, mut prev, mut shared) = (0usize, 0usize, 0u64, 0u64);
        for (t, edge) in edges {
            if t > prev && depth == 1 {
                let key = self.spans[id].2;
                totals.get_mut(&key).unwrap()[1] += t - prev;
            } else if depth > 1 {
                shared += t - prev;
            }
            id ^= edge / 2;
            if edge % 2 == 0 {
                depth += 1
            } else {
                depth -= 1
            }
            prev = t;
        }
        (totals, shared)
    }
}
pub(super) struct Report {
    pub window: Window,
    pub frames: u64,
    pub missing: u64,
    pub rate: f64,
    pub names: HashMap<u64, String>,
    pub file: PathBuf,
}
impl Report {
    fn save(self) -> std::io::Result<()> {
        let (totals, shared) = self.window.sweep();
        let mut rows: Vec<_> = totals.into_iter().collect();
        rows.sort_unstable_by_key(|&(key, [g, s])| (std::cmp::Reverse((s, g)), key));
        let tmp = self.file.with_extension("tmp");
        let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        writeln!(
            w,
            "frames={} missing={} saturated={} dropped={} ticks_per_ms={} shared_ticks={}",
            self.frames,
            self.missing,
            self.window.saturated,
            self.window.dropped,
            self.rate,
            shared
        )?;
        writeln!(w, "queue\tkind\tgross_ticks\tsolo_ticks\tname")?;
        for ((q, k), [g, s]) in rows {
            let name = self.names.get(&k).map_or("?", String::as_str);
            writeln!(
                w,
                "{q}\t{k}\t{g}\t{s}\t{}",
                name.replace(['\n', '\r', '\t'], " ")
            )?;
        }
        w.flush()?;
        drop(w);
        std::fs::rename(tmp, self.file)
    }
}

pub(super) fn worker() -> std::io::Result<SyncSender<Report>> {
    let (tx, rx) = sync_channel::<Report>(0);
    std::thread::Builder::new()
        .name("gpu-window".into())
        .spawn(move || {
            for report in rx {
                if let Err(e) = report.save() {
                    eprintln!("GPU window write failed: {e}");
                }
            }
        })?;
    Ok(tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_lists_and_counts_saturation() {
        let mut w = Window::default();
        w.add(0, &[1], &[7, 6], true);
        w.add(1, &[1], &[5], false);
        w.add(2, &[5], &[8, 8], false);
        assert_eq!((w.dropped, w.saturated, w.spans.len()), (2, 1, 0));
    }
    #[test]
    fn compare_to_tick_oracle() {
        let mut seed = 431u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as u64
        };
        for _ in 0..2500 {
            let mut w = Window::default();
            for _ in 0..rand() % 22 {
                let a = rand() % 50;
                w.add(
                    (rand() % 4) as usize,
                    &[rand() % 3],
                    &[a, a + rand() % 12],
                    false,
                );
            }
            let (mut totals, mut shared) = w.sweep();
            for t in 0..62 {
                let mut live = w.spans.iter().filter(|(a, b, _)| *a <= t && t < *b);
                let n = live.clone().count();
                if n > 1 {
                    shared -= 1;
                }
                for (_, _, k) in &mut live {
                    let v = totals.get_mut(k).unwrap();
                    v[0] -= 1;
                    if n == 1 {
                        v[1] -= 1;
                    }
                }
            }
            assert!(totals.values().all(|v| *v == [0, 0]));
            assert_eq!(shared, 0);
        }
    }
}
