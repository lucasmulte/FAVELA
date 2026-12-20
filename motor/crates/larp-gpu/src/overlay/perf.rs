//! The performance panel, in the output's top left corner
//! ([`super::show_in_corner`]): the title's frame rate and frame time over
//! the last second (with the rate frame generation presents at, while it
//! runs, in brackets after the title's) and a graph of the last frames'
//! times, the same pair
//! for the slowest hundredth and thousandth of the last minute's frames and
//! for its longest frame, what limits the frame rate (`Limit`), the
//! process's share of the processor and the milliseconds a frame's
//! submissions took to prepare (`CPU`), how busy the card is and what a
//! frame copies, the
//! process's and the card's memory (the card's as use / the limit of the
//! kept textures / budget), what of the card's memory each of the layer's
//! pools holds (`crate::hostmem`), the streamed pool's budget (`Stream`),
//! and the host pipelines made and being
//! made. F9 (`larp_hle`'s gameinput) goes from the small panel (the rate and
//! the frame time alone) to the whole one, to none, for this run alone (no
//! file keeps it). Nothing else shows the whole one: `LARP_PERF_OVERLAY` and
//! the settings' `fps_counter` show the small one or none from the start,
//! and an old `full` of theirs is read as the small one. The
//! settings menu, in the middle, shows beside it.
//!
//! Hidden, a present reads one atomic here. Shown, each of the title's
//! frames at the host's present notes its time ([`frame`]), and four times a
//! second the panel is made anew from counts kept elsewhere: atomics, the
//! frame line's per-second figures ([`second`]) and the system's memory
//! and process-time queries; no lock of the submission path is taken.
//!
//! The `Limit`, `CPU` and `Stream` rows: porte de Androtim/MiniXS 49aed73
//! (PR #502) e 20fa26a (PR #497, de CaullenOmdahl PR #495/#496),
//! GPL-3.0-or-later; adapted to FAVELA ([`sampler::classify_bottleneck`]).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Presses of the panel's key so far, as if it had been hidden at first: the
/// remainder by [`VIEWS`] is what shows; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// What shows: nothing, the small panel, the whole one.
const HIDDEN: u32 = 0;
const SMALL: u32 = 1;
const WHOLE: u32 = 2;
const VIEWS: u32 = 3;

/// What `LARP_PERF_OVERLAY` shows from the start: none, or the small panel
/// (`1`; `full` and `2`, the whole one's words before, too). The whole
/// one never shows by itself: only F9 shows it ([`toggle`]).
fn at_start(value: Option<&str>) -> u32 {
    match value.map(str::trim) {
        None | Some("" | "0") => HIDDEN,
        Some(_) => SMALL,
    }
}

/// What a choice of the settings shows ([`set`]): `view` (0 none, 1 the
/// small panel; 2, the whole one's before, is the small one), else what
/// `env` (`LARP_PERF_OVERLAY`) asks for, else the small one.
fn chosen(view: Option<u32>, env: Option<&str>) -> u32 {
    match view.filter(|&v| v < VIEWS) {
        Some(v) => v.min(SMALL),
        None => env.map_or(SMALL, |v| at_start(Some(v))),
    }
}

/// What F9 shows after `view`: the small panel, the whole one, none (one
/// more press in [`TOGGLES`]).
const fn after_key(view: u32) -> u32 {
    match view {
        HIDDEN => SMALL,
        SMALL => WHOLE,
        _ => HIDDEN,
    }
}

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = at_start(std::env::var("LARP_PERF_OVERLAY").ok().as_deref());
    let _ = TOGGLES.compare_exchange(UNREAD, start, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// Goes on to the next of what can show ([`after_key`]): the small panel,
/// the whole one, none. F9's: for this run alone, nothing writes it down,
/// and the next start shows what the settings ask for.
pub fn toggle() {
    toggles();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let _sampler = sampler::lock();
    let was = TOGGLES.fetch_add(1, Ordering::AcqRel);
    if after_key(was % VIEWS) == HIDDEN {
        super::hide_corner();
    }
}

/// Shows what the settings' choice `view` comes to from now on
/// ([`chosen`]: none or the small panel, never the whole one, which is
/// F9's alone); none: what `LARP_PERF_OVERLAY` asks for, the small one
/// without it.
pub fn set(view: Option<u32>) {
    let view = chosen(view, std::env::var("LARP_PERF_OVERLAY").ok().as_deref());
    let _sampler = sampler::lock();
    TOGGLES.store(view, Ordering::Release);
    if view == HIDDEN {
        super::hide_corner();
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// FAVELA: what the fps counter shows under itself in an online session (`larp_hle::online::ping_na_tela`: the ping to the server,
/// coloured; none with the switch off or no session). Set once by the runtime; called when the panel is made.
static PING_SOURCE: std::sync::OnceLock<fn() -> Option<(String, super::Tone)>> = std::sync::OnceLock::new();

pub fn set_ping_source(source: fn() -> Option<(String, super::Tone)>) {
    let _ = PING_SOURCE.set(source);
}

fn ping_row() -> Option<(String, super::Tone)> {
    PING_SOURCE.get().and_then(|f| f())
}

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent, the megabytes of title
/// memory a frame copied, and the milliseconds a frame's submissions took
/// to prepare.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);
static PREP_MS: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
/// Whether the whole panel (F9) is what shows: the only view that reads
/// the card's busy share ([`second`]; the small one stops at the rate).
/// FAVELA (17/12, vodka-async G2): the card's clock runs only for it.
pub(crate) fn whole_shown() -> bool {
    toggles() % VIEWS == WHOLE && super::shown()
}

pub(crate) fn second(busy_percent: f64, copied_mb: f64, prep_ms: f64) {
    BUSY.store((busy_percent as f32).to_bits(), Ordering::Relaxed);
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
    PREP_MS.store((prep_ms as f32).to_bits(), Ordering::Relaxed);
}

pub(crate) use sampler::frame;

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, COPIED, HIDDEN, Ordering, PREP_MS, PRESENTS, SMALL, TOGGLES, VIEWS, toggles};

    /// The panel's width in characters. The graph has a bar for each three
    /// pixels of it before scaling ([`GRAPH`] frames).
    const COLUMNS: u16 = 30;
    const GRAPH: usize = COLUMNS as usize * 4;
    /// How often the panel is made anew.
    const REFRESH: Duration = Duration::from_millis(250);
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows and the longest frame are of: the last minute's.
    const LOWS_OVER_MS: f32 = 60_000.0;
    /// The lows have a figure from this many frames on.
    const LOWS_LEAST: usize = 100;
    /// The samples of the presents' count the presented rate is over (the
    /// last second's, at [`REFRESH`]).
    const PRESENT_SAMPLES: usize = 5;

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// How often the panel had been hidden as it was started: shown again
        /// after that, it starts anew.
        hidden: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f32,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, u64)>,
        cpu: CpuMeter,
        waits: WaitMeter,
    }

    /// The process's share of the processor: its kernel and user time
    /// (`GetProcessTimes`) over the wall-clock time between two samples, of
    /// all logical processors; a sample about once a second.
    struct CpuMeter {
        last: Option<(Instant, u64)>,
        percent: Option<f32>,
        cores: usize,
    }

    impl CpuMeter {
        fn new() -> Self {
            Self {
                last: None,
                percent: None,
                cores: std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
            }
        }

        fn sample(&mut self, now: Instant) -> Option<f32> {
            const FIRST_INTERVAL: Duration = Duration::from_millis(200);
            const STEADY_INTERVAL: Duration = Duration::from_millis(950);
            let least = if self.percent.is_none() { FIRST_INTERVAL } else { STEADY_INTERVAL };
            if let Some((at, _)) = self.last
                && now.duration_since(at) < least
            {
                return self.percent;
            }
            let total = process_cpu_100ns()?;
            if let Some((at, before)) = self.last
                && let Some(pct) = cpu_percent(total.saturating_sub(before), now.duration_since(at), self.cores)
            {
                self.percent = Some(pct);
            }
            self.last = Some((now, total));
            self.percent
        }
    }

    /// A `GetProcessTimes` kernel and user time (100 ns units) over
    /// `wall_elapsed` on `logical_cores`, as a share in `0..=100` %.
    fn cpu_percent(delta_100ns: u64, wall_elapsed: Duration, logical_cores: usize) -> Option<f32> {
        let wall_secs = wall_elapsed.as_secs_f64();
        if !wall_secs.is_finite() || wall_secs <= 0.0 || logical_cores == 0 {
            return None;
        }
        let cpu_secs = delta_100ns as f64 * 1e-7;
        let pct = (cpu_secs / (wall_secs * logical_cores as f64)) * 100.0;
        pct.is_finite().then(|| (pct as f32).clamp(0.0, 100.0))
    }

    fn process_cpu_100ns() -> Option<u64> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: our own process, four valid out pointers.
        let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
        if ok == 0 {
            return None;
        }
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Some(ticks(kernel).saturating_add(ticks(user)))
    }

    /// FAVELA: the share of the wall-clock time title threads waited for
    /// pipelines not made yet (`crate::pipeline::title_wait_us`, all threads
    /// together, so it can pass 1), over about the last second.
    struct WaitMeter {
        last: Option<(Instant, u64)>,
        share: f32,
    }

    impl WaitMeter {
        fn new() -> Self {
            Self { last: None, share: 0.0 }
        }

        fn sample(&mut self, now: Instant) -> f32 {
            let waited = crate::pipeline::title_wait_us();
            match self.last {
                Some((at, _)) if now.duration_since(at) < Duration::from_millis(950) => {}
                Some((at, before)) => {
                    let wall = now.duration_since(at).as_secs_f64() * 1e6;
                    self.share = (waited.saturating_sub(before) as f64 / wall.max(1.0)) as f32;
                    self.last = Some((now, waited));
                }
                None => self.last = Some((now, waited)),
            }
            self.share
        }
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One of the title's frames reached the host's present (on either
    /// path).
    pub(crate) fn frame() {
        if toggles() % VIEWS == HIDDEN {
            return;
        }
        let mut held = lock();
        let t = TOGGLES.load(Ordering::Acquire);
        if t % VIEWS == HIDDEN {
            return;
        }
        let now = Instant::now();
        if held.as_ref().is_none_or(|s| s.hidden != t / VIEWS) {
            *held = Some(Sampler {
                hidden: t / VIEWS,
                last: now,
                times: VecDeque::with_capacity(GRAPH + 1),
                minute: VecDeque::new(),
                minute_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
                cpu: CpuMeter::new(),
                waits: WaitMeter::new(),
            });
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            s.times.push_back(ms);
            if s.times.len() > GRAPH {
                s.times.pop_front();
            }
            s.minute.push_back(ms);
            s.minute_ms += ms;
            while s.minute.len() > 1 && s.minute_ms - s.minute[0] >= LOWS_OVER_MS {
                s.minute_ms -= s.minute.pop_front().unwrap_or(0.0);
            }
        }
        s.last = now;
        if s.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) {
            return;
        }
        s.refreshed = Some(now);
        s.presents.push_back((now, PRESENTS.load(Ordering::Relaxed)));
        if s.presents.len() > PRESENT_SAMPLES {
            s.presents.pop_front();
        }
        // FAVELA: the small view is its numbers alone over the game
        // (`LARP_FPS_BACKDROP=1`: on its ground, as before); the whole one
        // keeps its panel.
        super::super::corner_bare(t % VIEWS == SMALL);
        super::super::show_in_corner(s.panel(t % VIEWS == SMALL, now));
    }

    fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
        Span {
            column,
            text: text.into(),
            tone,
        }
    }

    /// A span that ends at the panel's right edge.
    fn right(text: impl Into<String>, tone: Tone) -> Span {
        let text = text.into();
        span(COLUMNS.saturating_sub(larp_core::i18n::display_width(&text) as u16), text, tone)
    }

    /// A row of a label at the left and its value at the right.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            band: Band::Plain,
            spans: vec![span(0, label, Tone::Dim), right(value, tone)],
        }
    }

    /// A frame time as the rate it makes and itself, in the columns every
    /// such row shares: "<rate> fps  <time> ms", the time with a decimal
    /// under 100 ms.
    fn rate_and_time(ms: f32) -> String {
        let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
    }

    fn gb(bytes: u64) -> f64 {
        bytes as f64 / f64::from(1u32 << 30)
    }

    /// A size as the pools' rows give it: GB with a decimal from 1 GB on,
    /// else MB.
    fn size(bytes: u64) -> String {
        if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
    }

    /// A pool's colour, distinct from the others' on the panel's dark
    /// ground.
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed => [86, 156, 255],
            Pool::Textures => [255, 146, 72],
            Pool::Copies => [96, 206, 124],
            Pool::FedHeap => [236, 206, 76],
            Pool::Geometry => [184, 124, 255],
            Pool::RayTracing => [255, 98, 124],
            Pool::Bind => [80, 214, 214],
            Pool::FrameGen => [244, 124, 206],
            Pool::Sharpen => [140, 232, 176],
            Pool::RayReconstruction => [120, 220, 60],
            Pool::Upload => [168, 196, 92],
            Pool::ReadBack => [204, 164, 126],
            Pool::Diagnostics => [164, 164, 196],
            Pool::AliasPool => [226, 232, 120],
        }
    }

    /// The rate frame generation presents at, in the head.
    const GENERATED: [u8; 3] = [132, 204, 148];

    /// The free space of the layer's heaps, what is under [`ROW_LEAST`]
    /// together, and the card's memory no pool names.
    const FREE: [u8; 3] = [112, 132, 162];
    const OTHER: [u8; 3] = [136, 140, 150];
    const UNNAMED: [u8; 3] = [84, 92, 110];

    /// A pool with less than this on the card has no row of its own.
    const ROW_LEAST: u64 = 64 << 20;

    /// The card's memory by the layer's pools, under the `VRAM` row: a bar
    /// of the pools and the free space of the layer's heaps stacked,
    /// largest first, and the memory no pool names after them, on a scale
    /// whose whole width is the larger of `budget` and `used` (or of what
    /// the pools hold), with a mark at the budget; then, largest first, a
    /// row for each of these of [`ROW_LEAST`] or more, its name in its
    /// colour and its size, with a bar of its share of the same scale
    /// under it; the smaller ones, whatever they are, in one row.
    fn memory(rows: &mut Vec<Row>, budget: u64, used: u64) {
        let a = crate::hostmem::now();
        let mut parts: Vec<(&str, u64, [u8; 3])> =
            a.largest(Place::Card).into_iter().map(|(p, bytes)| (p.name(), bytes, colour(p))).collect();
        if a.free[Place::Card as usize] > 0 {
            parts.push((larp_core::i18n::text("perf.heaps_free"), a.free[Place::Card as usize], FREE));
        }
        parts.sort_by_key(|&(_, bytes, _)| std::cmp::Reverse(bytes));
        let named = a.total(Place::Card);
        let unnamed = used.saturating_sub(named);
        let scale = budget.max(used).max(named).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;
        let meter = |parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8| Row {
            band: Band::Meter { parts, mark, thick },
            spans: Vec::new(),
        };
        let stacked = parts.iter().map(|&(_, bytes, c)| (share(bytes), c)).chain([(share(unnamed), UNNAMED)]).collect();
        rows.push(meter(stacked, Some(share(budget)), 4));
        if unnamed > 0 {
            let at = parts.iter().position(|p| p.1 < unnamed).unwrap_or(parts.len());
            parts.insert(at, (larp_core::i18n::text("perf.unnamed_vram"), unnamed, UNNAMED));
        }
        let small: u64 = parts.iter().filter(|p| p.1 < ROW_LEAST).map(|p| p.1).sum();
        parts.retain(|p| p.1 >= ROW_LEAST);
        if small > 0 {
            parts.push((larp_core::i18n::text("perf.smaller_pools"), small, OTHER));
        }
        for (name, bytes, c) in parts {
            // The remainder's name in the panel's dim tone: its colour is
            // dimmer, as its bar's place is.
            let tone = if c == UNNAMED { Tone::Dim } else { Tone::Rgb(c) };
            let spans = vec![span(0, name, tone), right(size(bytes), Tone::Text)];
            rows.push(Row { band: Band::Plain, spans });
            rows.push(meter(vec![(share(bytes), c)], None, 2));
        }
    }

    /// What [`classify_bottleneck`] is given.
    #[derive(Debug, Clone, Copy, Default)]
    struct BottleneckInput {
        /// The card's memory: in use, the layer's target, the budget; and
        /// the PC's memory shared with the card in use.
        vram_used: u64,
        vram_target: u64,
        vram_budget: u64,
        shared_used: u64,
        /// The share of the time title threads waited for pipelines
        /// ([`WaitMeter`]).
        pipeline_wait: f32,
        /// The title's rate over the last second, and the rate its clock
        /// ticks at (`crate::frame::cap_fps`).
        fps: Option<f32>,
        cap_fps: Option<f32>,
        /// The card's busy share, percent (NaN before the first second).
        gpu_busy: f32,
    }

    /// FAVELA's calibration. "Shaders" only when draws waited for their
    /// pipelines for a tenth of the time or more: with every pipeline waited
    /// for (`waits_for_all`) the workers make pipelines no draw waits for
    /// (catalogue, quad variants) through much of play, and those do not
    /// hold a frame. GPU from 90 % busy, CPU under 85 %: our measured case,
    /// the card at 7-9 ms of a 31-37 ms frame, is 19-29 % busy, far from
    /// both (tested below).
    const SHADER_WAIT_SHARE: f32 = 0.10;
    const GPU_BUSY: f32 = 90.0;
    const CPU_BUSY: f32 = 85.0;

    /// What limits the frame rate, the clearest cause first: the card's
    /// memory, pipelines being waited for, the title's clock, then the card
    /// against the processor by how busy the card is.
    fn classify_bottleneck(input: BottleneckInput) -> (&'static str, Tone) {
        const TWO_GIB: u64 = 2 << 30;
        let vram_over_budget = input.vram_budget > 0 && input.vram_used > input.vram_budget;
        let vram_spilling =
            input.vram_target > 0 && input.shared_used >= TWO_GIB && input.vram_used >= input.vram_target;
        if vram_over_budget || vram_spilling {
            return ("VRAM!", Tone::Rgb([255, 110, 96]));
        }
        if input.pipeline_wait.is_finite() && input.pipeline_wait >= SHADER_WAIT_SHARE {
            return ("Shaders", Tone::Fixed);
        }
        if let (Some(fps), Some(cap)) = (input.fps, input.cap_fps)
            && fps.is_finite()
            && cap.is_finite()
            && cap > 0.0
            && fps >= (cap - 2.0).max(0.5)
        {
            return ("FPS cap", Tone::Dim);
        }
        if !input.gpu_busy.is_finite() {
            return ("--", Tone::Dim);
        }
        if input.gpu_busy >= GPU_BUSY {
            ("GPU", Tone::Now)
        } else if input.gpu_busy < CPU_BUSY {
            ("CPU", Tone::Value)
        } else {
            ("GPU/CPU", Tone::Text)
        }
    }

    /// The `CPU` row: the process's share of the processor and the
    /// milliseconds a frame's submissions took to prepare, either alone.
    fn format_cpu_value(cpu_percent: Option<f32>, prep_ms: f32) -> Option<String> {
        let prep_ok = prep_ms.is_finite() && prep_ms >= 0.0;
        match (cpu_percent.filter(|p| p.is_finite()), prep_ok) {
            (Some(cpu), true) => Some(format!("{cpu:.0}%  {prep_ms:.1} ms/frame")),
            (None, true) => Some(format!("{prep_ms:.1} ms/frame")),
            (Some(cpu), false) => Some(format!("{cpu:.0}%")),
            (None, false) => None,
        }
    }

    /// FAVELA: the textures' mip drop asked for (`crate::cardmem::texture_drop`),
    /// as a tag after the budget; none at 0.
    fn stage_tag(stage: u32) -> Option<String> {
        (stage > 0).then(|| format!("[-{stage} mip]"))
    }

    /// The `Stream` row: the streamed pool's budget in effect and whose it
    /// is, with the stage tag after it ([`stage_tag`]).
    fn append_stream_row_with_stage(
        rows: &mut Vec<Row>,
        budget: Option<(u64, crate::pager::BudgetSource)>,
        stage: u32,
    ) {
        match (budget, stage_tag(stage)) {
            (Some((bytes, source)), None) => {
                rows.push(line("Stream", crate::pager::format_stream_budget(bytes, source), Tone::Value));
            }
            (Some((bytes, source)), Some(tag)) => {
                let base = crate::pager::format_stream_budget(bytes, source);
                let text = if base.len() + 1 + tag.len() < usize::from(COLUMNS) - "Stream".len() {
                    format!("{base} {tag}")
                } else {
                    format!("{base}{tag}")
                };
                rows.push(line("Stream", text, Tone::Fixed));
            }
            (None, None) => {}
            (None, Some(tag)) => rows.push(line("Stream", tag, Tone::Fixed)),
        }
    }

    impl Sampler {
        fn panel(&mut self, small: bool, now: Instant) -> Panel {
            // The title's frames: the last second's rate, large, and its
            // frame time; after the rate, in brackets, what the swap chain
            // was given while frame generation runs.
            let each = crate::dlssfg::generated_each();
            let shown = match (self.presents.front(), self.presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1))) if each > 0 && t1 > t0 => {
                    let rate = (c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64();
                    // Under AMD's swap chain only the title's own pictures are presented by the
                    // layer; the swap chain shows the generated ones besides (`crate::fsrfg::proxy`,
                    // larp-amd 72e34e07).
                    let amd = crate::fsrfg::proxy() && crate::dlssfg::running() == Some(crate::dlssfg::Generator::Fsr);
                    Some(if amd { rate * f64::from(each + 1) } else { rate })
                }
                _ => None,
            };
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.times.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            // FAVELA: with Streamline's frame generation (`crate::slfg`) our
            // presents are the title's only; DLSS-G says how many it showed
            // for each (1 without Streamline: nothing changes).
            let streamline = crate::slfg::shown_per_frame();
            let shown = shown.or_else(|| {
                (streamline > 1 && n > 0).then(|| f64::from(n as f32 * 1000.0 / sum) * f64::from(streamline))
            });
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let mut head = Vec::new();
            let mut columns = COLUMNS;
            if n > 0 {
                // FAVELA 10/12 (the user's choice): with frame generation the
                // large number is what the screen shows, and the title's own
                // frames follow in brackets, in green.
                let real = format!("{:.0}", n as f32 * 1000.0 / sum);
                let (big, bracket) = match shown {
                    Some(shown) => (format!("{shown:.0}"), Some(format!("({real})"))),
                    None => (real, None),
                };
                let mut after = big.chars().count() as u16 * 2 + 1;
                head.push(span(0, big, Tone::Heading));
                if let Some(bracket) = bracket {
                    let width = bracket.chars().count() as u16;
                    head.push(span(after, bracket, Tone::Rgb(GENERATED)));
                    after += width + 1;
                }
                head.push(span(after, "fps", Tone::Dim));
                let time = format!("{:.1} ms", sum / n as f32);
                if small {
                    // (the rate, "fps", the time, with a column or two between)
                    let at = after + 5;
                    columns = at + time.chars().count() as u16;
                    head.push(span(at, time, Tone::Value));
                } else {
                    head.push(right(time, Tone::Value));
                }
            } else {
                head.push(span(0, "-", Tone::Dim));
                head.push(span(3, "fps", Tone::Dim));
                if small {
                    columns = 6;
                }
            }
            let mut rows = vec![Row { band: Band::Head, spans: head }];
            // FAVELA: the ping to the server, under the rate, in an online session with the switch on.
            if let Some((ping, tone)) = super::ping_row() {
                columns = columns.max(larp_core::i18n::display_width(&ping) as u16);
                rows.push(Row { band: Band::Plain, spans: vec![span(0, ping, tone)] });
            }
            if small {
                return Panel { columns, rows };
            }
            // The frames' times, a bar each, the top of the graph the
            // longest (at least 33.3 ms, a frame at 30 fps); one more than
            // half again as long as the median is a hitch.
            let mut sorted: Vec<f32> = self.times.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            let top = longest.max(1000.0 / 30.0);
            let bars = self
                .times
                .iter()
                .map(|&ms| {
                    let tone = if ms > 1.5 * median { Tone::Fixed } else { Tone::Value };
                    ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
                })
                .collect();
            rows.push(Row {
                band: Band::Bars(bars),
                spans: Vec::new(),
            });
            // The last minute's frames: the slowest hundredth and the
            // slowest thousandth of them, each as the mean of those
            // frames' times (at least one frame), and the longest.
            let mut slowest: Vec<f32> = self.minute.iter().copied().collect();
            slowest.sort_by(|a, b| b.total_cmp(a));
            let low = |share: f32| {
                let k = ((slowest.len() as f32 * share).ceil() as usize).max(1);
                slowest[..k].iter().sum::<f32>() / k as f32
            };
            if slowest.len() >= LOWS_LEAST {
                rows.push(line(larp_core::i18n::text("perf.1pct_low"), rate_and_time(low(0.01)), Tone::Value));
                rows.push(line(larp_core::i18n::text("perf.01pct_low"), rate_and_time(low(0.001)), Tone::Value));
                rows.push(line(larp_core::i18n::text("perf.longest"), rate_and_time(slowest[0]), Tone::Dim));
            } else {
                for key in ["perf.1pct_low", "perf.01pct_low", "perf.longest"] {
                    rows.push(line(larp_core::i18n::text(key), "-", Tone::Dim));
                }
            }
            // What limits the frame rate, the processor (the process's share,
            // the preparing of a frame's submissions) and the card's last
            // second, from the frame line.
            let [busy, copied, prep_ms] =
                [&BUSY, &COPIED, &PREP_MS].map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            let vram = crate::host::host().and_then(|h| h.video_memory_groups());
            let target = vram.map(|g| crate::cardmem::figures().map_or(g[0][0], |f| f.target()));
            let (limit, limit_tone) = classify_bottleneck(BottleneckInput {
                vram_used: vram.map_or(0, |g| g[0][1]),
                vram_target: target.unwrap_or(0),
                vram_budget: vram.map_or(0, |g| g[0][0]),
                shared_used: vram.map_or(0, |g| g[1][1]),
                pipeline_wait: self.waits.sample(now),
                fps: (n > 0 && sum > 0.0).then(|| n as f32 * 1000.0 / sum),
                cap_fps: crate::frame::cap_fps(),
                gpu_busy: busy,
            });
            rows.push(line("Limit", limit, limit_tone));
            // FAVELA: DRED turned on by the mark of the last removal (`LARP_D3D12_DRED=auto`)
            // names every draw; a run measured so is not comparable (`crate::host::dred_by_mark`).
            if crate::host::dred_by_mark() {
                rows.push(line("DRED", "on (mark)", Tone::Fixed));
            }
            if let Some(text) = format_cpu_value(self.cpu.sample(now), prep_ms) {
                rows.push(line("CPU", text, Tone::Value));
            }
            if !busy.is_nan() {
                rows.push(line("GPU", format!("{busy:.0}%  {copied:.0} MB/frame"), Tone::Value));
            }
            // Memory: the process's private memory in the PC's physical
            // memory (`crate::host::private_resident`); the card's own memory in
            // use, the target the layer aims to stay under
            // (`crate::cardmem`) and the budget, then that memory by the
            // layer's pools ([`memory`]); and the PC's memory shared with
            // the card once it is used.
            rows.push(line("RAM", format!("{:.1} GB", gb(crate::host::private_resident())), Tone::Value));
            if let (Some(g), Some(target)) = (vram, target) {
                let over = |group: [u64; 4]| if group[1] > group[0] { Tone::Fixed } else { Tone::Value };
                rows.push(line("VRAM", format!("{:.1} / {:.1} / {:.1} GB", gb(g[0][1]), gb(target), gb(g[0][0])), over(g[0])));
                memory(&mut rows, g[0][0], g[0][1]);
                if g[1][1] >= 1 << 29 {
                    rows.push(line(
                        larp_core::i18n::text("perf.shared"),
                        format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])),
                        over(g[1]),
                    ));
                }
            }
            append_stream_row_with_stage(&mut rows, crate::pager::effective_budget(), crate::cardmem::texture_drop());
            // Host pipelines made and loaded so far; and, while any is being
            // made, those being made now and those queued behind them (the
            // queue's count holds both).
            let [made, loaded, making, waiting] = crate::pipeline::host_counts();
            rows.push(line(larp_core::i18n::text("perf.pipelines"), format!("{}", made + loaded), Tone::Value));
            if waiting > 0 {
                let queued = waiting.saturating_sub(making);
                rows.push(line(
                    larp_core::i18n::text("perf.compiling"),
                    larp_core::i18n::format("perf.compiling_detail", &[&making, &queued]),
                    Tone::Fixed,
                ));
            }
            Panel { columns, rows }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::pager::{BudgetSource, format_stream_budget};

        /// Our measured case: the card at 7-9 ms of a 31-37 ms frame, as the
        /// busy share the frame line gives (the card's time over the frame's).
        #[test]
        fn our_case_card_7_to_9_ms_of_a_31_to_37_ms_frame_is_cpu() {
            const GB: u64 = 1 << 30;
            for gpu_ms in [7.0f32, 8.0, 9.0] {
                for frame_ms in [31.0f32, 34.0, 37.0] {
                    let input = BottleneckInput {
                        // A 5090 Laptop: 24 GB, well under budget.
                        vram_used: 15 * GB,
                        vram_target: 20 * GB,
                        vram_budget: 22 * GB,
                        shared_used: GB,
                        // Workers busy with pipelines no draw waits for.
                        pipeline_wait: 0.01,
                        fps: Some(1000.0 / frame_ms),
                        // The title's clock: 16.667 ms.
                        cap_fps: Some(1_000_000.0 / 16_667.0),
                        gpu_busy: 100.0 * gpu_ms / frame_ms,
                    };
                    assert_eq!(classify_bottleneck(input), ("CPU", Tone::Value), "{gpu_ms} ms of {frame_ms} ms");
                }
            }
            // Even counted generously (the card's queue holding work that
            // stands at a wait counts as busy), well under the GPU's mark.
            let generous = BottleneckInput {
                fps: Some(1000.0 / 34.0),
                cap_fps: Some(60.0),
                gpu_busy: 84.9,
                ..BottleneckInput::default()
            };
            assert_eq!(classify_bottleneck(generous).0, "CPU");
        }

        #[test]
        fn classify_bottleneck_prioritizes_vram_shaders_cap_and_compute_balance() {
            const GB: u64 = 1 << 30;
            let base = BottleneckInput {
                vram_used: 6 * GB,
                vram_target: 7 * GB,
                vram_budget: 8 * GB,
                shared_used: 0,
                pipeline_wait: 0.0,
                fps: Some(45.0),
                cap_fps: Some(60.0),
                gpu_busy: 95.0,
            };

            // The card's memory: over budget, or 2 GiB or more shared with
            // the card at the target.
            let over_budget = BottleneckInput { vram_used: 8 * GB + 1, pipeline_wait: 0.5, fps: Some(60.0), ..base };
            assert_eq!(classify_bottleneck(over_budget).0, "VRAM!");
            let shared_spill = BottleneckInput { vram_used: 7 * GB, shared_used: 2 * GB, pipeline_wait: 0.5, ..base };
            assert_eq!(classify_bottleneck(shared_spill).0, "VRAM!");
            let shared_under_target = BottleneckInput { vram_used: 7 * GB - 1, shared_used: 2 * GB, ..base };
            assert_eq!(classify_bottleneck(shared_under_target).0, "GPU");

            // Draws waiting for pipelines, before the clock and the card;
            // workers making pipelines no draw waits for are not "Shaders".
            let shaders = BottleneckInput { pipeline_wait: 0.10, fps: Some(60.0), gpu_busy: 50.0, ..base };
            assert_eq!(classify_bottleneck(shaders), ("Shaders", Tone::Fixed));
            let background = BottleneckInput { pipeline_wait: 0.099, gpu_busy: 50.0, ..base };
            assert_eq!(classify_bottleneck(background).0, "CPU");
            let nan_wait = BottleneckInput { pipeline_wait: f32::NAN, gpu_busy: 50.0, ..base };
            assert_eq!(classify_bottleneck(nan_wait).0, "CPU");

            // Within 2 fps of the title's clock.
            let capped = BottleneckInput { fps: Some(58.5), cap_fps: Some(60.0), gpu_busy: 40.0, ..base };
            assert_eq!(classify_bottleneck(capped), ("FPS cap", Tone::Dim));
            let no_cap = BottleneckInput { fps: Some(58.5), cap_fps: None, gpu_busy: 40.0, ..base };
            assert_eq!(classify_bottleneck(no_cap).0, "CPU");

            // The card against the processor.
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 90.0, ..base }), ("GPU", Tone::Now));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 84.9, ..base }), ("CPU", Tone::Value));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 85.0, ..base }), ("GPU/CPU", Tone::Text));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 89.9, ..base }), ("GPU/CPU", Tone::Text));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: f32::NAN, ..base }), ("--", Tone::Dim));

            for label in ["VRAM!", "Shaders", "FPS cap", "GPU", "CPU", "GPU/CPU", "--"] {
                let row = line("Limit", label, Tone::Dim);
                assert!(row.spans[1].column > row.spans[0].text.len() as u16);
                assert_eq!(row.spans[1].column as usize + row.spans[1].text.len(), COLUMNS as usize);
            }
        }

        #[test]
        fn cpu_row_formats_and_fits_panel_columns() {
            assert_eq!(cpu_percent(40_000_000, Duration::from_secs(1), 8), Some(50.0));
            assert_eq!(cpu_percent(100_000_000, Duration::from_secs(1), 4), Some(100.0));
            assert_eq!(cpu_percent(10_000_000, Duration::ZERO, 8), None);
            assert_eq!(cpu_percent(10_000_000, Duration::from_secs(1), 0), None);

            assert_eq!(format_cpu_value(Some(42.4), 6.42), Some("42%  6.4 ms/frame".to_owned()));
            assert_eq!(format_cpu_value(None, 6.42), Some("6.4 ms/frame".to_owned()));
            assert_eq!(format_cpu_value(Some(18.2), f32::NAN), Some("18%".to_owned()));
            assert_eq!(format_cpu_value(None, f32::NAN), None);

            for value in [
                format_cpu_value(Some(42.0), 6.4).unwrap(),
                format_cpu_value(Some(100.0), 999.9).unwrap(),
                format_cpu_value(None, 12.3).unwrap(),
            ] {
                let row = line("CPU", value, Tone::Value);
                assert!(row.spans[1].column > row.spans[0].text.len() as u16);
                assert_eq!(row.spans[1].column as usize + row.spans[1].text.len(), COLUMNS as usize);
            }
        }

        #[test]
        fn stream_row_formats_sources_and_stage_and_fits_panel_columns() {
            assert_eq!(format_stream_budget(1536 << 20, BudgetSource::Auto), "1.5 GB (auto)");
            assert_eq!(format_stream_budget(768 << 20, BudgetSource::Auto), "768 MB (auto)");
            assert_eq!(format_stream_budget(2500 << 20, BudgetSource::Set), "2.4 GB (set)");
            assert_eq!(format_stream_budget(5 << 30, BudgetSource::Title), "5.0 GB (title)");
            assert_eq!(format_stream_budget(800 << 20, BudgetSource::Title), "800 MB (title)");

            let mut rows = Vec::new();
            append_stream_row_with_stage(&mut rows, None, 0);
            assert!(rows.is_empty());

            for (sample, stage, expected) in [
                (Some((1536 << 20, BudgetSource::Auto)), 0, "1.5 GB (auto)"),
                (Some((12 << 30, BudgetSource::Title)), 0, "12.0 GB (title)"),
                (Some((1536 << 20, BudgetSource::Auto)), 1, "1.5 GB (auto) [-1 mip]"),
                (Some((2500 << 20, BudgetSource::Set)), 2, "2.4 GB (set) [-2 mip]"),
                (Some((12 << 30, BudgetSource::Title)), 2, "12.0 GB (title)[-2 mip]"),
                (None, 1, "[-1 mip]"),
            ] {
                rows.clear();
                append_stream_row_with_stage(&mut rows, sample, stage);
                assert_eq!(rows.len(), 1);
                let spans = &rows[0].spans;
                assert_eq!(spans.len(), 2);
                assert_eq!(spans[0].text, "Stream");
                assert_eq!(spans[1].text, expected);
                assert!(spans[1].column > spans[0].text.len() as u16, "{expected}");
                assert_eq!(spans[1].column as usize + spans[1].text.len(), COLUMNS as usize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_starts_the_small_panel_or_none_never_the_whole_one() {
        assert_eq!(at_start(None), HIDDEN);
        assert_eq!(at_start(Some("")), HIDDEN);
        assert_eq!(at_start(Some("0")), HIDDEN);
        assert_eq!(at_start(Some("1")), SMALL);
        // The whole one's words before: the small one now.
        assert_eq!(at_start(Some(" full ")), SMALL);
        assert_eq!(at_start(Some("2")), SMALL);
    }

    #[test]
    fn the_settings_choice_shows_the_small_panel_or_none_never_the_whole_one() {
        // The file's (or the menu's) off, small, and an old full.
        assert_eq!(chosen(Some(0), None), HIDDEN);
        assert_eq!(chosen(Some(1), None), SMALL);
        assert_eq!(chosen(Some(2), None), SMALL, "full read as small");
        assert_eq!(chosen(Some(2), Some("full")), SMALL);
        // No choice (the default): the environment's, else the small one.
        assert_eq!(chosen(None, None), SMALL);
        assert_eq!(chosen(None, Some("0")), HIDDEN);
        assert_eq!(chosen(None, Some("1")), SMALL);
        assert_eq!(chosen(None, Some("full")), SMALL);
        // (no number out of the views)
        assert_eq!(chosen(Some(7), Some("0")), HIDDEN);
        // Whatever the file and the environment say, the start is never the whole one.
        for view in [None, Some(0), Some(1), Some(2), Some(3)] {
            for env in [None, Some(""), Some("0"), Some("1"), Some("2"), Some("full")] {
                assert_ne!(chosen(view, env), WHOLE, "{view:?} {env:?}");
            }
        }
    }

    #[test]
    fn f9_goes_small_whole_none_and_its_whole_panel_is_not_kept_for_the_next_start() {
        // The key's order: small, whole, none, small; one more press each
        // (the remainder by the views is what shows).
        assert_eq!([HIDDEN, SMALL, WHOLE].map(after_key), [SMALL, WHOLE, HIDDEN]);
        for v in [HIDDEN, SMALL, WHOLE] {
            assert_eq!(after_key(v), (v + 1) % VIEWS);
        }
        // In this run: the settings' small panel, then F9 to the whole one.
        set(Some(SMALL));
        assert_eq!(toggles() % VIEWS, SMALL);
        toggle();
        assert_eq!(toggles() % VIEWS, WHOLE, "F9: the whole panel");
        // The next start reads the settings again, which F9 never wrote:
        // still small (and an old `full` in them is small too).
        assert_eq!(chosen(Some(SMALL), None), SMALL);
        assert_eq!(chosen(Some(WHOLE), None), SMALL);
        toggle();
        assert_eq!(toggles() % VIEWS, HIDDEN, "F9 again: none");
        toggle();
        assert_eq!(toggles() % VIEWS, SMALL, "and the small one again");
    }
}
