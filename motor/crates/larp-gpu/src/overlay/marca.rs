//! FAVELA (20/12/2026): a moment marked in the log by the player ("it
//! stuttered here", "this flickered"): one line with the time of day, the
//! time since the start and what the counters say, so that a report points
//! at the place of the log to read. The key is the menu's own option
//! (`mark_key`, F11 unless chosen otherwise; never F12, which is the
//! restart's and Steam's), and F10's first page has it for a pad.
//!
//! [`tick`] is called at each poll of the input and keeps four samples a
//! second of the frame counters ([`super::perf::counts`]) for the last
//! [`KEPT`]: the rate just before the mark is known with the F9 panel closed
//! too.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_millis(250);
const KEPT: Duration = Duration::from_secs(5);

/// When, the title's frames and the presents until then.
type Sample = (Instant, u64, u64);

struct Marks {
    first: Option<Instant>,
    samples: VecDeque<Sample>,
    count: u32,
}

static MARKS: Mutex<Marks> = Mutex::new(Marks { first: None, samples: VecDeque::new(), count: 0 });

/// The rates of the samples: what the title made over the last second and
/// over all of them, the least of a quarter of a second, and what the screen
/// showed over the last second (with the frames made between).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rates {
    pub now: f32,
    pub all: f32,
    pub least: f32,
    pub shown: f32,
}

fn rates(samples: &VecDeque<Sample>) -> Option<Rates> {
    let (&last, &first) = (samples.back()?, samples.front()?);
    let per = |a: Sample, b: Sample, of: fn(&Sample) -> u64| {
        let s = b.0.duration_since(a.0).as_secs_f32();
        if s > 0.0 { of(&b).saturating_sub(of(&a)) as f32 / s } else { 0.0 }
    };
    if last.0 <= first.0 {
        return None;
    }
    let second = *samples.iter().rev().find(|s| last.0.duration_since(s.0) >= Duration::from_millis(950)).unwrap_or(&first);
    let least = samples.iter().zip(samples.iter().skip(1)).map(|(&a, &b)| per(a, b, |s| s.1)).fold(f32::MAX, f32::min);
    Some(Rates { now: per(second, last, |s| s.1), all: per(first, last, |s| s.1), least, shown: per(second, last, |s| s.2) })
}

fn keep(m: &mut Marks, now: Instant, (frames, presents): (u64, u64)) {
    m.first.get_or_insert(now);
    // (After a pause of the polls, the old samples say nothing of now.)
    if m.samples.back().is_some_and(|s| now.duration_since(s.0) > KEPT) {
        m.samples.clear();
    }
    if m.samples.back().is_none_or(|s| now.duration_since(s.0) >= EVERY) {
        m.samples.push_back((now, frames, presents));
    }
    while m.samples.front().is_some_and(|s| now.duration_since(s.0) > KEPT) {
        m.samples.pop_front();
    }
}

/// One poll of the input: a sample, if it is time for one.
pub fn tick() {
    let mut m = MARKS.lock().unwrap_or_else(|e| e.into_inner());
    keep(&mut m, Instant::now(), super::perf::counts());
}

/// The rates now; none before there are two samples.
pub fn now() -> Option<Rates> {
    rates(&MARKS.lock().unwrap_or_else(|e| e.into_inner()).samples)
}

/// Marks this moment (`from`: what asked for it, for the log): writes its
/// line and gives its number, from 1 at each start.
pub fn mark(from: &str) -> u32 {
    let (number, since, rates) = {
        let mut m = MARKS.lock().unwrap_or_else(|e| e.into_inner());
        m.count += 1;
        (m.count, m.first.map_or(0.0, |f| f.elapsed().as_secs_f32()), rates(&m.samples))
    };
    let (frames, _) = super::perf::counts();
    let vram = crate::host::host().and_then(|h| h.video_memory_groups()).map(|g| (g[0][1], g[0][0]));
    let line = line(number, &clock(), since, frames, rates, super::perf::last_second(), vram, crate::pipeline::host_counts()[3], from);
    tracing::warn!(target: "larp_gpu::host", "{line}");
    number
}

/// The line of a mark. What is not known is left out, never a zero.
#[allow(clippy::too_many_arguments)]
fn line(
    number: u32,
    clock: &str,
    since: f32,
    frames: u64,
    rates: Option<Rates>,
    [busy, prep]: [Option<f32>; 2],
    vram: Option<(u64, u64)>,
    making: u64,
    from: &str,
) -> String {
    let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
    let mut out = format!("MARCA {number} do jogador: {clock}, {since:.1} s de jogo, quadro {frames}");
    if let Some(r) = rates {
        out += &format!(", fps {:.1} (na tela {:.1}), ultimos 5 s {:.1}, pior quarto de segundo {:.1}", r.now, r.shown, r.all, r.least);
    }
    if let Some(b) = busy {
        out += &format!(", placa {b:.0}%");
    }
    if let Some(p) = prep {
        out += &format!(", preparo {p:.1} ms por quadro");
    }
    if let Some((used, budget)) = vram {
        out += &format!(", VRAM {:.1} de {:.1} GB", gb(used), gb(budget));
    }
    if making > 0 {
        out += &format!(", {making} pipelines na fila");
    }
    out + &format!(" ({from})")
}

/// The time of day, as the player's clock has it.
fn clock() -> String {
    let mut t = windows_sys::Win32::Foundation::SYSTEMTIME { wYear: 0, wMonth: 0, wDayOfWeek: 0, wDay: 0, wHour: 0, wMinute: 0, wSecond: 0, wMilliseconds: 0 };
    // SAFETY: a structure of ours for it to fill.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rates_are_of_the_last_seconds_and_show_a_hitch() {
        let t0 = Instant::now();
        let mut m = Marks { first: None, samples: VecDeque::new(), count: 0 };
        let (mut frames, mut presents) = (0u64, 0u64);
        // 40 fps, twice that on the screen; a quarter of a second with one frame at 8 s.
        for quarter in 0..48u64 {
            let made = if quarter == 32 { 1 } else { 10 };
            frames += made;
            presents += 2 * made;
            keep(&mut m, t0 + EVERY * quarter as u32, (frames, presents));
        }
        assert!(m.samples.len() <= 21, "only the last five seconds: {}", m.samples.len());
        let r = rates(&m.samples).unwrap();
        assert!((r.now - 40.0).abs() < 0.5 && (r.shown - 80.0).abs() < 1.0, "{r:?}");
        assert!((r.least - 4.0).abs() < 0.5 && r.all < 40.0, "{r:?}");
        // The polls stopped for a while: what was before is not now's.
        keep(&mut m, t0 + Duration::from_secs(60), (frames, presents));
        assert_eq!(rates(&m.samples), None);
    }

    #[test]
    fn the_line_says_what_is_known_and_nothing_else() {
        let r = Rates { now: 31.96, all: 30.0, least: 12.0, shown: 63.9 };
        let all = line(2, "2026-12-20 12:00:00.000", 61.24, 1900, Some(r), [Some(97.2), Some(5.44)], Some((6 << 30, 8 << 30)), 3, "F11");
        for want in ["MARCA 2 ", "12:00:00", "61.2 s", "quadro 1900", "fps 32.0 (na tela 63.9)", "12.0", "placa 97%", "5.4 ms", "VRAM 6.0 de 8.0 GB", "3 pipelines", "(F11)"] {
            assert!(all.contains(want), "{want} in {all}");
        }
        let little = line(1, "x", 0.0, 0, None, [None, None], None, 0, "F10");
        assert!(!little.contains("fps") && !little.contains("VRAM") && !little.contains("placa") && !little.contains("fila"), "{little}");
    }
}
