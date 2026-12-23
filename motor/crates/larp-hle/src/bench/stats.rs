//! The benchmark's numbers, always from the frames themselves, never from
//! averages of averages (FAVELA 14/12; the measuring rules of
//! `codex/respostas/033-benchmark/PROPOSTA-PARA-CLAUDE.md`). Pure: tested
//! below.
//!
//! - real FPS = real frames / seconds between the scene's marks;
//! - shown FPS = (real + generated) / seconds (generated: counted, without
//!   times of their own);
//! - percentiles of the real frames' times by nearest rank (element
//!   ceil(p·N) of the sorted times);
//! - the share of frames within the target (1000 / target ms, and the same
//!   with a tolerance);
//! - the lowest and highest FPS over the scene's whole seconds;
//! - 1% and 0.1% low: the slowest ceil(1%·N) (ceil(0.1%·N)) frames, as a
//!   rate (their count over the sum of their times), only with N of 300
//!   (1,000) or more, else unavailable with the sample's size; `confianca`
//!   says whether the sample is large enough to trust it (1,000 and 10,000);
//! - draws per real frame (median, P90, mean, least, most): whether two runs
//!   drew the same scene at all;
//! - hitches: frames longer than twice the median, with when and how long.
//!
//! What a scene's frames make of it ([`verdict`]) and the flags a moment's
//! state gives ([`flags_of`]) are here too.

use larp_gpu::bench::{ANCHOR, CAMERA, ENDING, FOCUS_LOST, Frame, PAUSED, PIPELINES};

/// The most hitches listed one by one (all are counted).
const MOST_HITCHES_LISTED: usize = 200;
/// The fewest frames for a P90.
pub const FOR_P90: usize = 10;
/// The fewest frames for a P99, a P99.9, a 1% low and a 0.1% low.
pub const FOR_P99: usize = 100;
pub const FOR_P999: usize = 1_000;
pub const FOR_LOW_1: usize = 300;
pub const FOR_LOW_01: usize = 1_000;
/// The fewest for a 1% low and a 0.1% low to be trusted.
pub const SURE_LOW_1: usize = 1_000;
pub const SURE_LOW_01: usize = 10_000;

/// Draws per real frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Draws {
    pub median: u32,
    pub p90: u32,
    pub mean: f64,
    pub min: u32,
    pub max: u32,
}

/// A low ("1% low"): the rate of the slowest frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Low {
    pub fps: f64,
    /// How many frames it is of.
    pub frames: usize,
}

/// A hitch: when (microseconds, the recorder's clock) and how long (ms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hitch {
    pub t_us: u64,
    pub ms: f64,
}

/// The numbers of a set of real frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub frames: usize,
    pub seconds: f64,
    pub fps_real: f64,
    pub generated: u64,
    pub fps_shown: f64,
    /// The seconds over the frames.
    pub mean_ms: f64,
    pub median_ms: f64,
    pub p90_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub p999_ms: Option<f64>,
    pub min_ms: f64,
    pub max_ms: f64,
    /// The target's frame time and the share of frames within it, in %;
    /// the same with the tolerance.
    pub target: Option<Target>,
    /// The lowest and highest frame counts over whole seconds, and how many
    /// whole seconds there were.
    pub min_fps_s: Option<u32>,
    pub max_fps_s: Option<u32>,
    pub whole_seconds: u32,
    pub low_1: Option<Low>,
    pub low_01: Option<Low>,
    pub hitch_over_ms: f64,
    pub hitch_count: usize,
    pub hitches: Vec<Hitch>,
    pub draws: Option<Draws>,
}

/// Against a target frame rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub fps: f64,
    pub limit_ms: f64,
    pub within_pct: f64,
    pub tolerance: f64,
    pub within_tolerant_pct: f64,
}

/// Element ceil(`p`·N) (1-based) of `sorted`: the nearest rank.
pub fn nearest_rank(sorted: &[u32], p: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let n = sorted.len();
    let rank = (p * n as f64).ceil().clamp(1.0, n as f64) as usize;
    sorted[rank - 1]
}

/// The rate of the slowest `share` of `sorted` (ascending, µs), if there are
/// `fewest` frames or more.
fn low(sorted: &[u32], share: f64, fewest: usize) -> Option<Low> {
    let n = sorted.len();
    if n < fewest || n == 0 {
        return None;
    }
    let k = ((share * n as f64).ceil() as usize).clamp(1, n);
    let sum: u64 = sorted[n - k..].iter().map(|&x| u64::from(x)).sum();
    (sum > 0).then(|| Low { fps: k as f64 * 1e6 / sum as f64, frames: k })
}

/// The numbers of `frames` (each real frame once) over `seconds`, which
/// began at `begin_us` (for the whole seconds; several scenes joined give
/// `None`: no whole seconds of their own), against `target_fps` with
/// `tolerance` (1.05: 5% more time allowed).
pub fn compute(frames: &[Frame], seconds: f64, begin_us: Option<u64>, target_fps: Option<f64>, tolerance: f64) -> Stats {
    let n = frames.len();
    let mut times: Vec<u32> = frames.iter().map(|f| f.interval_us).collect();
    times.sort_unstable();
    let generated: u64 = frames.iter().map(|f| u64::from(f.generated)).sum();
    let ms = |us: u32| f64::from(us) / 1000.0;
    let median_us = nearest_rank(&times, 0.5);
    let fps = |count: f64| if seconds > 0.0 { count / seconds } else { 0.0 };
    let target = target_fps.filter(|f| *f > 0.0 && n > 0).map(|fps| {
        let limit_ms = 1000.0 / fps;
        let share = |limit: f64| 100.0 * times.iter().filter(|&&t| ms(t) <= limit + 1e-9).count() as f64 / n as f64;
        Target { fps, limit_ms, within_pct: share(limit_ms), tolerance, within_tolerant_pct: share(limit_ms * tolerance) }
    });
    let whole_seconds = if begin_us.is_some() { seconds.floor().max(0.0) as u32 } else { 0 };
    let (min_fps_s, max_fps_s) = match begin_us {
        Some(begin) if whole_seconds > 0 => {
            let mut bins = vec![0u32; whole_seconds as usize];
            for f in frames {
                let s = (f.t_us.saturating_sub(begin) / 1_000_000) as usize;
                if f.t_us >= begin && s < bins.len() {
                    bins[s] += 1;
                }
            }
            (bins.iter().copied().min(), bins.iter().copied().max())
        }
        _ => (None, None),
    };
    let mut counts: Vec<u32> = frames.iter().map(|f| f.draws).collect();
    counts.sort_unstable();
    let draws = (n > 0).then(|| Draws {
        median: nearest_rank(&counts, 0.5),
        p90: nearest_rank(&counts, 0.9),
        mean: counts.iter().map(|&c| f64::from(c)).sum::<f64>() / n as f64,
        min: counts[0],
        max: counts[n - 1],
    });
    let hitch_over_ms = 2.0 * ms(median_us);
    let mut hitches = Vec::new();
    let mut hitch_count = 0;
    for f in frames {
        if n > 0 && ms(f.interval_us) > hitch_over_ms {
            hitch_count += 1;
            if hitches.len() < MOST_HITCHES_LISTED {
                hitches.push(Hitch { t_us: f.t_us, ms: ms(f.interval_us) });
            }
        }
    }
    Stats {
        frames: n,
        seconds,
        fps_real: fps(n as f64),
        generated,
        fps_shown: fps(n as f64 + generated as f64),
        mean_ms: if n > 0 { seconds * 1000.0 / n as f64 } else { 0.0 },
        median_ms: ms(median_us),
        p90_ms: (n >= FOR_P90).then(|| ms(nearest_rank(&times, 0.9))),
        p99_ms: (n >= FOR_P99).then(|| ms(nearest_rank(&times, 0.99))),
        p999_ms: (n >= FOR_P999).then(|| ms(nearest_rank(&times, 0.999))),
        min_ms: times.first().map_or(0.0, |&t| ms(t)),
        max_ms: times.last().map_or(0.0, |&t| ms(t)),
        target,
        min_fps_s,
        max_fps_s,
        whole_seconds,
        low_1: low(&times, 0.01, FOR_LOW_1),
        low_01: low(&times, 0.001, FOR_LOW_01),
        hitch_over_ms,
        hitch_count,
        hitches,
        draws,
    }
}

fn num(x: f64) -> String {
    if x.is_finite() { format!("{x:.3}") } else { "null".into() }
}

fn opt(x: Option<f64>) -> String {
    x.map_or("null".into(), num)
}

impl Stats {
    /// As JSON (the result file's `estatisticas`).
    pub fn to_json(&self) -> String {
        let low = |l: Option<Low>, share: &str, fewest: usize, sure: usize| match l {
            Some(l) => format!(
                "{{\"fps\":{},\"quadros\":{},\"amostra\":{},\"confianca\":\"{}\",\"metodo\":\"media dos ceil({share}*N) quadros mais lentos: quantidade / soma dos seus tempos\"}}",
                num(l.fps),
                l.frames,
                self.frames,
                if self.frames >= sure { "boa" } else { "baixa" }
            ),
            None => format!("{{\"fps\":null,\"amostra\":{},\"indisponivel\":\"amostra de {} quadros (precisa de {fewest} ou mais)\"}}", self.frames, self.frames),
        };
        let target = match self.target {
            Some(t) => format!(
                "{{\"fps\":{},\"limite_ms\":{},\"dentro_pct\":{},\"tolerancia\":{},\"limite_tolerante_ms\":{},\"dentro_tolerante_pct\":{}}}",
                num(t.fps),
                num(t.limit_ms),
                num(t.within_pct),
                num(t.tolerance),
                num(t.limit_ms * t.tolerance),
                num(t.within_tolerant_pct)
            ),
            None => "null".into(),
        };
        let draws = self.draws.map_or("null".into(), |d| {
            format!("{{\"mediana\":{},\"p90\":{},\"media\":{},\"min\":{},\"max\":{}}}", d.median, d.p90, num(d.mean), d.min, d.max)
        });
        let hitches: Vec<String> = self.hitches.iter().map(|h| format!("{{\"t_us\":{},\"ms\":{}}}", h.t_us, num(h.ms))).collect();
        format!(
            "{{\"quadros_reais\":{},\"segundos\":{},\"fps_reais\":{},\"quadros_gerados\":{},\"fps_mostrados\":{},\
             \"tempo_quadro_ms\":{{\"media\":{},\"mediana\":{},\"p90\":{},\"p99\":{},\"p99_9\":{},\"min\":{},\"max\":{},\
             \"metodo\":\"posto mais proximo: elemento ceil(p*N) dos tempos reais ordenados; p99 com N>={FOR_P99}, p99.9 com N>={FOR_P999}\"}},\
             \"desenhos_por_quadro\":{draws},\"meta\":{target},\"fps_por_segundo\":{{\"min\":{},\"max\":{},\"segundos_inteiros\":{}}},\
             \"low_1pct\":{},\"low_0_1pct\":{},\
             \"engasgos\":{{\"criterio\":\"tempo > 2x a mediana\",\"limite_ms\":{},\"quantidade\":{},\"lista\":[{}],\"lista_cortada\":{}}}}}",
            self.frames,
            num(self.seconds),
            num(self.fps_real),
            self.generated,
            num(self.fps_shown),
            num(self.mean_ms),
            num(self.median_ms),
            opt(self.p90_ms),
            opt(self.p99_ms),
            opt(self.p999_ms),
            num(self.min_ms),
            num(self.max_ms),
            self.min_fps_s.map_or("null".into(), |v| v.to_string()),
            self.max_fps_s.map_or("null".into(), |v| v.to_string()),
            self.whole_seconds,
            low(self.low_1, "0.01", FOR_LOW_1, SURE_LOW_1),
            low(self.low_01, "0.001", FOR_LOW_01, SURE_LOW_01),
            num(self.hitch_over_ms),
            self.hitch_count,
            hitches.join(","),
            self.hitch_count > self.hitches.len()
        )
    }
}

/// A moment's state, as the runner samples it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    /// The window in front is one of ours, and not minimised.
    pub ours_in_front: bool,
    pub minimized: bool,
    /// Why the title is out of play, if it is.
    pub pause: Option<&'static str>,
    pub ending: bool,
    /// The camera renders where it was asked to (or the fallback runs).
    pub camera_ok: bool,
    /// The player is held where the scene's anchor says (or the scene has none).
    pub anchor_ok: bool,
}

/// The recorder's flags of `s`.
pub fn flags_of(s: &Sample) -> u8 {
    let mut f = 0;
    if !s.ours_in_front || s.minimized {
        f |= FOCUS_LOST;
    }
    if s.pause.is_some() {
        f |= PAUSED;
    }
    if s.ending {
        f |= ENDING;
    }
    if !s.camera_ok {
        f |= CAMERA;
    }
    if !s.anchor_ok {
        f |= ANCHOR;
    }
    f
}

/// What a scene's measuring was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Valid,
    /// Not measured (the world was not ready): why.
    Unmeasured(String),
    /// Measured but not to be counted: why.
    Invalid(String),
}

impl Verdict {
    pub fn word(&self) -> &'static str {
        match self {
            Verdict::Valid => "valida",
            Verdict::Unmeasured(_) => "nao_medida",
            Verdict::Invalid(_) => "invalida",
        }
    }

    pub fn why(&self) -> &str {
        match self {
            Verdict::Valid => "",
            Verdict::Unmeasured(w) | Verdict::Invalid(w) => w,
        }
    }
}

/// The result's word for what spoilt a scene, by what was seen in it (`flags`, the recorder's and
/// the runner's together), the first that says why the others happened.
pub fn code_of(flags: u8, lost: u32) -> &'static str {
    match flags {
        f if f & FOCUS_LOST != 0 => "foco",
        f if f & ENDING != 0 => "pausa",
        f if f & PAUSED != 0 => "pausa",
        f if f & CAMERA != 0 => "camera",
        f if f & ANCHOR != 0 => "ancora",
        f if f & PIPELINES != 0 => "pipelines",
        _ if lost > 0 => "registro_cheio",
        _ => "nao_assentou",
    }
}

/// How many of `frames` carry each flag: focus lost, paused, pipelines,
/// ending, camera, anchor.
pub fn flag_counts(frames: &[Frame]) -> [usize; 6] {
    let mut c = [0; 6];
    for f in frames {
        for (i, bit) in [FOCUS_LOST, PAUSED, PIPELINES, ENDING, CAMERA, ANCHOR].into_iter().enumerate() {
            if f.flags & bit != 0 {
                c[i] += 1;
            }
        }
    }
    c
}

/// The verdict of a scene: `settled` (its settling ended in time),
/// `cut_short` (it was stopped before its time), its frames' flags (also
/// `sampled`, the flags the runner saw between frames), and frames lost by
/// the recorder.
pub fn verdict(settled: bool, cut_short: bool, frames: &[Frame], sampled: u8, lost: u32) -> Verdict {
    if !settled {
        return Verdict::Unmeasured("nao assentou no tempo maximo (chao, pipelines ou camera)".into());
    }
    let c = flag_counts(frames);
    let seen = |i: usize, bit: u8| c[i] > 0 || sampled & bit != 0;
    let mut why = Vec::new();
    if seen(0, FOCUS_LOST) {
        why.push(format!("foco perdido ({} quadros)", c[0]));
    }
    if seen(1, PAUSED) {
        why.push(format!("pausa ou menu ({} quadros)", c[1]));
    }
    if seen(3, ENDING) {
        why.push("titulo encerrando".to_owned());
    }
    if seen(4, CAMERA) {
        why.push(format!("camera fora do trilho ({} quadros)", c[4]));
    }
    if seen(5, ANCHOR) {
        why.push(format!("personagem fora da ancora ({} quadros)", c[5]));
    }
    if cut_short {
        why.push("cena incompleta".to_owned());
    }
    if lost > 0 {
        why.push(format!("{lost} quadros nao gravados"));
    }
    if frames.is_empty() {
        why.push("nenhum quadro".to_owned());
    }
    if !why.is_empty() {
        return Verdict::Invalid(why.join("; "));
    }
    if c[2] > 0 {
        return Verdict::Unmeasured(format!("pipelines na fila em {} quadros", c[2]));
    }
    Verdict::Valid
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(times_ms: &[f64]) -> Vec<Frame> {
        let mut t = 1_000_000u64;
        times_ms
            .iter()
            .map(|&ms| {
                let us = (ms * 1000.0) as u32;
                t += u64::from(us);
                Frame { t_us: t, interval_us: us, generated: 0, flags: 0, pipelines: 0, draws: 0, ..Frame::default() }
            })
            .collect()
    }

    #[test]
    fn percentiles_are_nearest_ranks_of_the_frames() {
        let sorted: Vec<u32> = (1..=100).collect();
        assert_eq!(nearest_rank(&sorted, 0.5), 50);
        assert_eq!(nearest_rank(&sorted, 0.99), 99);
        assert_eq!(nearest_rank(&sorted, 0.999), 100);
        assert_eq!(nearest_rank(&sorted, 0.0), 1);
        assert_eq!(nearest_rank(&[7], 0.99), 7);
        assert_eq!(nearest_rank(&[], 0.5), 0);
        let sorted: Vec<u32> = (1..=1000).collect();
        assert_eq!(nearest_rank(&sorted, 0.999), 999);
    }

    #[test]
    fn a_steady_30_with_a_few_hitches_gives_its_numbers() {
        // 1200 frames of 33.3 ms, 10 of them 100 ms: 40 s or so.
        let mut ms = vec![33.3; 1200];
        for i in 0..10 {
            ms[100 * i + 50] = 100.0;
        }
        let f = frames(&ms);
        let seconds = ms.iter().sum::<f64>() / 1000.0;
        let s = compute(&f, seconds, Some(1_000_000), Some(30.0), 1.05);
        assert_eq!(s.frames, 1200);
        assert!((s.fps_real - 1200.0 / seconds).abs() < 1e-9);
        assert_eq!(s.fps_shown, s.fps_real);
        assert!((s.median_ms - 33.3).abs() < 1e-9);
        assert!((s.p99_ms.unwrap() - 33.3).abs() < 1e-9, "10 of 1200 is under 1%");
        assert_eq!(s.p999_ms, Some(100.0));
        let t = s.target.unwrap();
        assert!((t.within_pct - 100.0 * 1190.0 / 1200.0).abs() < 1e-9);
        assert!((t.within_tolerant_pct - t.within_pct).abs() < 1e-9);
        assert_eq!(s.hitch_count, 10);
        assert_eq!(s.hitches[0].ms, 100.0);
        // 1% low: the 12 slowest = 10 × 100 + 2 × 33.3 ms.
        let low = s.low_1.unwrap();
        assert_eq!(low.frames, 12);
        assert!((low.fps - 12.0 * 1000.0 / (1000.0 + 66.6)).abs() < 1e-6);
        // 0.1% low: the 2 slowest, from 1,000 frames on, not to be trusted under 10,000.
        assert!((s.low_01.unwrap().fps - 10.0).abs() < 1e-9);
        assert!((s.mean_ms - seconds * 1000.0 / 1200.0).abs() < 1e-9);
        assert_eq!(s.whole_seconds, seconds.floor() as u32);
        assert!(s.min_fps_s.unwrap() <= s.max_fps_s.unwrap());
        assert!(s.max_fps_s.unwrap() <= 31);
        let json = s.to_json();
        assert!(json.contains("\"quadros_reais\":1200") && json.contains("\"confianca\":\"boa\"") && json.contains("\"confianca\":\"baixa\""));
        let few = compute(&f[..999], 33.3, None, None, 1.05);
        assert!(few.low_01.is_none() && few.to_json().contains("indisponivel"), "0.1% low needs 1,000 frames");
        assert!(compute(&f[..299], 10.0, None, None, 1.05).low_1.is_none() && compute(&f[..300], 10.0, None, None, 1.05).low_1.is_some());
        assert!(larp_gpu::achievements::json::parse(&json).is_some(), "{json}");
    }

    #[test]
    fn generated_frames_count_apart_and_small_samples_say_so() {
        let mut f = frames(&[20.0; 50]);
        for x in &mut f {
            x.generated = 1;
        }
        let s = compute(&f, 1.0, None, None, 1.05);
        assert_eq!(s.fps_real, 50.0);
        assert_eq!(s.generated, 50);
        assert_eq!(s.fps_shown, 100.0);
        assert_eq!(s.p99_ms, None);
        assert_eq!(s.low_1, None);
        assert_eq!(s.target, None);
        assert_eq!(s.min_fps_s, None, "joined scenes have no whole seconds of their own");
        let json = s.to_json();
        assert!(larp_gpu::achievements::json::parse(&json).is_some(), "{json}");
        let empty = compute(&[], 0.0, Some(0), Some(30.0), 1.05);
        assert_eq!(empty.frames, 0);
        assert!(larp_gpu::achievements::json::parse(&empty.to_json()).is_some());
    }

    #[test]
    fn a_moments_state_gives_its_flags() {
        let fine = Sample { ours_in_front: true, minimized: false, pause: None, ending: false, camera_ok: true, anchor_ok: true };
        assert_eq!(flags_of(&fine), 0);
        assert_eq!(flags_of(&Sample { ours_in_front: false, ..fine }), FOCUS_LOST);
        assert_eq!(flags_of(&Sample { minimized: true, ..fine }), FOCUS_LOST);
        assert_eq!(flags_of(&Sample { pause: Some("user_pause"), ..fine }), PAUSED);
        assert_eq!(flags_of(&Sample { ending: true, camera_ok: false, ..fine }), ENDING | CAMERA);
        assert_eq!(flags_of(&Sample { anchor_ok: false, ..fine }), ANCHOR);
    }

    #[test]
    fn draws_per_frame_say_which_scene_it_was() {
        let mut f = frames(&[33.3; 10]);
        for (i, x) in f.iter_mut().enumerate() {
            x.draws = 6400 + i as u32;
        }
        let s = compute(&f, 0.333, None, None, 1.05);
        let d = s.draws.unwrap();
        assert_eq!((d.median, d.p90, d.min, d.max), (6404, 6408, 6400, 6409));
        assert!((d.mean - 6404.5).abs() < 1e-9);
        assert!((s.p90_ms.unwrap() - 33.3).abs() < 1e-9);
        let v = larp_gpu::achievements::json::parse(&s.to_json()).expect("JSON");
        assert_eq!(v.get("desenhos_por_quadro").and_then(|d| d.get("mediana")).and_then(|m| m.as_f64()), Some(6404.0));
        assert_eq!(compute(&[], 0.0, None, None, 1.05).draws, None);
    }

    #[test]
    fn what_spoilt_a_scene_has_one_word() {
        assert_eq!(code_of(FOCUS_LOST | CAMERA | ANCHOR, 0), "foco", "the window behind is why the rest failed");
        assert_eq!(code_of(CAMERA | ANCHOR, 0), "camera");
        assert_eq!(code_of(ANCHOR, 3), "ancora");
        assert_eq!(code_of(PIPELINES, 0), "pipelines");
        assert_eq!(code_of(0, 2), "registro_cheio");
        assert_eq!(code_of(0, 0), "nao_assentou");
    }

    #[test]
    fn a_scene_counts_only_when_nothing_spoilt_it() {
        let good = frames(&[33.3; 10]);
        assert_eq!(verdict(true, false, &good, 0, 0), Verdict::Valid);
        assert_eq!(verdict(false, false, &good, 0, 0).word(), "nao_medida");
        let mut paused = good.clone();
        paused[3].flags = PAUSED;
        let v = verdict(true, false, &paused, 0, 0);
        assert_eq!(v.word(), "invalida");
        assert!(v.why().contains("pausa"));
        // A flag seen between frames (a pause with no frame at all) counts too.
        assert_eq!(verdict(true, false, &good, FOCUS_LOST, 0).word(), "invalida");
        assert!(verdict(true, true, &good, 0, 0).why().contains("incompleta"));
        assert!(verdict(true, false, &good, 0, 3).why().contains("nao gravados"));
        assert!(verdict(true, false, &good, ANCHOR, 0).why().contains("ancora"));
        assert_eq!(verdict(true, false, &[], 0, 0).word(), "invalida");
        let mut queued = good.clone();
        queued[0].flags = PIPELINES;
        let v = verdict(true, false, &queued, 0, 0);
        assert_eq!(v.word(), "nao_medida");
        assert!(v.why().contains("pipelines"));
        assert_eq!(flag_counts(&queued), [0, 0, 1, 0, 0, 0]);
    }
}
