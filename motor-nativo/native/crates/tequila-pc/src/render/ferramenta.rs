//! What the benchmark's recorder asks of the renderer ([`crate::funcoes::bench::rec`]): the picture as it is made, what is in use, and what holds the
//! frames back.
//!
//! The words and the decision of [`limited_by`] are the FAVELA engine's that translates the title (`larp-gpu`, `bench` and `overlay/perf.rs`,
//! GPL-3.0-or-later), so that a result of this engine is read by the same launcher and the same page.
use super::{card, dlss, facts, figures, frames, generate, limit, refresh, slow, upscaler};
use crate::funcoes::bench::rec::{Facts, Use};

/// Generated pictures shown with each of the engine's now.
pub(crate) fn generated_now() -> u8 {
    // (On, but nothing between two frames: the map, a menu.)
    if frames::with_generated().is_none() {
        return 0;
    }
    generate::wanted().unwrap_or(0).min(u32::from(u8::MAX)) as u8
}

/// Pipelines somebody waits for or that are being made.
pub(crate) fn pipelines_wanted() -> u64 {
    super::pipelines_waiting()
}

/// All draws since the start, up to the frame that ended last.
pub(crate) fn draws() -> u64 {
    frames::drawn()
}

/// Microseconds the engine's threads waited for pipelines, all together.
pub(crate) fn waited_us() -> u64 {
    slow::sums()[slow::On::Programs as usize] / 1000
}

/// The model of DLSS that runs, by its letter.
pub(crate) fn dlss_model() -> Option<String> {
    (upscaler::who() == upscaler::Who::Dlss).then(dlss::model_letter).flatten()
}

pub(crate) fn facts() -> Facts {
    let output = crate::panels::picture();
    let now = facts::now(output, None);
    let made = figures::made(output);
    let ids = figures::card_ids().map_or([0; 2], |(vendor, device, _)| [vendor, device]);
    Facts {
        card: now.card,
        ids,
        card_memory: now.card_memory,
        output: (output[0], output[1]),
        render: now.drawn_for.map(|[w, h, ..]| (w, h)),
        hdr: now.hdr,
        rays: if made.rays { "on" } else { "off" },
        upscaler: match now.upscaler {
            tequila_overlay::DLSS => "dlss",
            tequila_overlay::FSR => "fsr",
            tequila_overlay::XESS => "xess",
            _ => "game",
        },
        reconstruction: now.ray_reconstruction,
        generator: (now.generated_each > 0).then(|| match now.generator.unwrap_or_default().to_ascii_lowercase() {
            by if by.contains("xe") => "xess",
            by if by.contains("fsr") => "fsr",
            _ => "dlss",
        }),
        sync: refresh::interval(),
        pipelines_made: now.pipelines[0],
    }
}

pub(crate) fn in_use() -> Use {
    Use { card: super::card_busy(), memory: resident(), video: card::groups().map(|[[budget, used], [_, shared]]| [used, budget, shared]) }
}

/// The process's memory that is in the PC's.
fn resident() -> Option<u64> {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: this process, and a structure of ours with its size in it.
    let filled = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) }.as_bool();
    (filled && c.WorkingSetSize != 0).then_some(c.WorkingSetSize as u64)
}

/// What limits the frame now (`cpu`, `gpu`, `misto`, `ritmo`, `shaders`, `vram`; none: not known), at `fps` real frames a second, with the engine's
/// threads waiting for pipelines `waited` of the time and the pictures held at `pace` a second, if they are.
pub(crate) fn limited_by(fps: f64, waited: f64, pace: Option<f64>) -> Option<&'static str> {
    let memory = card::groups();
    let cap = [frames::most().map(f64::from), pace].into_iter().flatten().reduce(f64::min);
    decide(&Standing {
        used: memory.map_or(0, |g| g[0][1]),
        target: memory.and_then(|[[budget, _], _]| limit::target(budget, limit::of(budget), limit::beside())).unwrap_or(0),
        budget: memory.map_or(0, |g| g[0][0]),
        shared: memory.map_or(0, |g| g[1][1]),
        waited,
        fps,
        cap,
        busy: super::card_busy(),
    })
}

#[derive(Clone, Copy, Default)]
struct Standing {
    used: u64,
    target: u64,
    budget: u64,
    shared: u64,
    waited: f64,
    fps: f64,
    cap: Option<f64>,
    busy: Option<f32>,
}

/// The clearest cause first: the card's memory, pipelines waited for (a tenth of the time or more), the rate held, then the card against the
/// processor by how busy the card is.
fn decide(s: &Standing) -> Option<&'static str> {
    const TWO_GIB: u64 = 2 << 30;
    if s.budget > 0 && s.used > s.budget || s.target > 0 && s.shared >= TWO_GIB && s.used >= s.target {
        return Some("vram");
    }
    if s.waited >= 0.10 {
        return Some("shaders");
    }
    if s.cap.is_some_and(|cap| cap > 0.0 && s.fps >= (cap - 2.0).max(0.5)) {
        return Some("ritmo");
    }
    Some(match s.busy? {
        busy if busy >= 90.0 => "gpu",
        busy if busy < 85.0 => "cpu",
        _ => "misto",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_limits_is_decided_as_the_other_engine_does() {
        const GB: u64 = 1 << 30;
        let base = Standing { used: 6 * GB, target: 7 * GB, budget: 8 * GB, fps: 45.0, cap: Some(60.0), busy: Some(95.0), ..Standing::default() };
        let of = |s: Standing| decide(&s);
        assert_eq!(of(base), Some("gpu"));
        assert_eq!(of(Standing { used: 8 * GB + 1, waited: 0.5, fps: 60.0, ..base }), Some("vram"));
        assert_eq!(of(Standing { used: 7 * GB, shared: 2 * GB, ..base }), Some("vram"));
        assert_eq!(of(Standing { used: 7 * GB - 1, shared: 2 * GB, ..base }), Some("gpu"));
        assert_eq!(of(Standing { waited: 0.10, fps: 60.0, busy: Some(50.0), ..base }), Some("shaders"));
        assert_eq!(of(Standing { waited: f64::NAN, busy: Some(50.0), ..base }), Some("cpu"));
        assert_eq!(of(Standing { fps: 58.5, busy: Some(40.0), ..base }), Some("ritmo"));
        assert_eq!(of(Standing { fps: 58.5, cap: None, busy: Some(40.0), ..base }), Some("cpu"));
        assert_eq!([85.0, 89.9].map(|busy| of(Standing { busy: Some(busy), ..base })), [Some("misto"); 2]);
        assert_eq!(of(Standing { busy: None, ..base }), None);
    }
}
